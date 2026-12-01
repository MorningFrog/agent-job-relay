//! Desktop endpoint discovery and owner-routed continuation.
use super::*;

#[derive(Debug)]
pub(super) enum DesktopProbe {
    /// Writer lock held by another process and a live Desktop owner endpoint
    /// is reachable: continue through Desktop instead of competing for writes.
    Owner(std::path::PathBuf),
    /// No active writer lock: our own app-server may safely resume the thread.
    NotOwner,
    /// Writer lock held but no reachable Desktop owner: keep waiting.
    Unreachable,
}

/// Authoritative ownership signal: the per-thread writer lock under
/// $CODEX_HOME/thread-writer-locks. The file is not removed when its holder
/// exits, so existence alone is meaningless; a non-blocking exclusive flock
/// that fails means another process holds it. Acquiring it momentarily and
/// releasing immediately only proves the thread is free — it never forces or
/// clears a held lock.
#[cfg(unix)]
pub(super) fn writer_lock_held(codex_home: &Path, thread_id: &str) -> bool {
    use std::os::unix::io::AsRawFd;
    if thread_id.contains('/') || thread_id.contains('\\') || thread_id.contains("..") {
        return true;
    }
    let path = codex_home
        .join("thread-writer-locks")
        .join(format!("{thread_id}.lock"));
    let file = match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return false,
        // Cannot inspect the lock: fail closed rather than risk a competing writer.
        Err(_) => return true,
    };
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_UN) };
        false
    } else {
        true
    }
}

#[cfg(not(unix))]
pub(super) fn writer_lock_held(_codex_home: &Path, _thread_id: &str) -> bool {
    // Windows writer-lock probing is not yet verified; the app-server route
    // stays available and active-writer conflicts are handled downstream.
    false
}

/// Candidate Desktop IpcRouter endpoints. Current Desktop builds listen on
/// per-user sockets under the system temp directory; older builds used
/// $CODEX_HOME/ipc/ipc.sock. Files are only candidates: a stale socket file
/// without a listener is skipped while probing.
#[cfg_attr(not(unix), allow(unused_variables))]
pub(super) fn desktop_socket_candidates(
    codex_home: &Path,
    temp_root: &Path,
) -> Vec<std::path::PathBuf> {
    if cfg!(windows) {
        // The Windows Desktop IPC endpoint is not yet verified; the app-server
        // route remains available and writer locks prevent competing writers.
        return Vec::new();
    }
    let mut paths = Vec::new();
    #[cfg(unix)]
    {
        let dir = temp_root.join(format!("codex-app-tools-{}", unsafe { libc::getuid() }));
        if let Ok(entries) = std::fs::read_dir(&dir) {
            let mut sockets: Vec<_> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "sock"))
                .collect();
            sockets.sort();
            paths.extend(sockets);
        }
    }
    paths.push(codex_home.join("ipc").join("ipc.sock"));
    paths.retain(|path| path.exists());
    paths
}

async fn desktop_rpc(
    stream: &mut crate::platform::ClientStream,
    id: u32,
    method: &str,
    params: Value,
) -> Result<Value> {
    crate::ipc::write_frame(
        stream,
        &json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
    )
    .await?;
    for _ in 0..64 {
        let value = crate::ipc::read_frame(stream, 1_048_576).await?;
        if value["id"] != id {
            continue;
        }
        if let Some(error) = value.get("error") {
            bail!(
                "Desktop RPC rejected: {}",
                error["message"]
                    .as_str()
                    .unwrap_or("unknown error")
                    .chars()
                    .take(256)
                    .collect::<String>()
            );
        }
        return value
            .get("result")
            .cloned()
            .context("Desktop response has no result");
    }
    bail!("too many unrelated Desktop frames")
}

/// Older tool catalogs used bare names; current ones may qualify the namespace.
async fn open_tools(path: &Path, required: &[&str]) -> Result<crate::platform::ClientStream> {
    let mut stream = crate::platform::connect_host(path).await?;
    let catalog = desktop_rpc(
        &mut stream,
        1,
        "tools/list",
        json!({"threadStartKind":"all"}),
    )
    .await?;
    let tools = catalog["tools"]
        .as_array()
        .or_else(|| catalog["toolsList"].as_array())
        .context("malformed Desktop tools catalog")?;
    for name in required {
        ensure!(
            tools.iter().any(|tool| {
                (tool["name"] == *name
                    && tool["namespace"]
                        .as_str()
                        .is_none_or(|ns| ns == "codex_app"))
                    || tool["name"] == format!("codex_app/{name}")
            }),
            "Desktop does not advertise {name}"
        );
    }
    Ok(stream)
}

/// Skip stale sockets and incompatible tools; a held writer stays untouched.
pub(super) async fn desktop_endpoint(
    codex_home: &Path,
    temp_root: &Path,
) -> Option<std::path::PathBuf> {
    for path in desktop_socket_candidates(codex_home, temp_root) {
        if matches!(
            tokio::time::timeout(
                Duration::from_secs(3),
                open_tools(&path, &["send_message_to_thread"])
            )
            .await,
            Ok(Ok(_))
        ) {
            return Some(path);
        }
    }
    None
}

/// Ownership-routed probe. Reading a thread never establishes ownership
/// (Desktop can read any local thread from shared history), so the writer lock
/// is the only authority: a free thread resumes through our own app-server,
/// while a held thread may only continue through a reachable Desktop owner.
pub(super) async fn desktop_probe(
    codex_home: &Path,
    temp_root: &Path,
    thread_id: &str,
) -> DesktopProbe {
    if !writer_lock_held(codex_home, thread_id) {
        return DesktopProbe::NotOwner;
    }
    match desktop_endpoint(codex_home, temp_root).await {
        Some(path) => DesktopProbe::Owner(path),
        None => DesktopProbe::Unreachable,
    }
}

/// Keep the verified stream open across Goal activation and wake. An endpoint
/// can read unloaded chats from shared history, so require a loaded, idle chat
/// and its exact terminal turn before routing a message through that endpoint.
pub(super) struct GoalOwner {
    stream: crate::platform::ClientStream,
}

impl GoalOwner {
    pub(super) async fn find(home: &Path, temp: &Path, before: &Observed) -> Option<Self> {
        for path in desktop_socket_candidates(home, temp) {
            let found = tokio::time::timeout(Duration::from_secs(3), async {
                let stream = open_tools(&path, &["read_thread", "send_message_to_thread"]).await?;
                let mut owner = Self { stream };
                owner.check_idle(before).await?;
                Ok::<_, anyhow::Error>(owner)
            })
            .await;
            if let Ok(Ok(owner)) = found {
                return Some(owner);
            }
        }
        None
    }

    pub(super) async fn check_idle(&mut self, before: &Observed) -> Result<()> {
        let turn = before.last_turn_id().context("no previous turn")?;
        let id = crate::core::id();
        let params = json!({
            "callerSource": "codex", "namespace": "codex_app", "tool": "read_thread",
            "threadId": before.thread_id, "callId": id, "turnId": id,
            "arguments": { "threadId": before.thread_id, "turnLimit": 1,
                "includeOutputs": false, "maxOutputCharsPerItem": 0 }
        });
        let read = desktop_rpc(&mut self.stream, 2, "tools/call", params);
        let result = tokio::time::timeout(Duration::from_secs(3), read).await??;
        let snapshot = crate::adapters::desktop_activity_snapshot(&result)?;
        let thread = &snapshot["thread"];
        let turns = snapshot["turns"]
            .as_array()
            .context("missing Desktop turns")?;
        ensure!(
            snapshot["schemaVersion"] == 1
                && thread["id"] == before.thread_id
                && thread["cwd"] == before.cwd
                && (thread["status"]["type"] == "idle"
                    || (thread["status"]["type"] == "systemError"
                        && before.quota_failed_turn()
                        && turns.first().is_some_and(|turn| turn["status"] == "failed")))
                && turns.len() == 1
                && turns[0]["id"] == turn
                && matches!(turns[0]["status"].as_str(), Some("failed" | "completed")),
            "Desktop did not confirm the original idle chat and terminal turn"
        );
        Ok(())
    }

    pub(super) async fn wake(&mut self, task: &store::TaskRow) -> Result<()> {
        send_on_stream(&mut self.stream, &task.thread_id, &task.id).await
    }
}

pub(super) async fn desktop_send(path: &Path, thread_id: &str) -> Result<()> {
    let mut stream =
        tokio::time::timeout(Duration::from_secs(3), crate::platform::connect_host(path)).await??;
    send_on_stream(&mut stream, thread_id, &crate::core::id()).await
}

async fn send_on_stream(
    stream: &mut crate::platform::ClientStream,
    thread_id: &str,
    call_id: &str,
) -> Result<()> {
    // After starting the call, EOF, malformed results and timeout can all
    // follow a successful append. Reconcile the original turn without replay.
    let response = tokio::time::timeout(Duration::from_secs(15), desktop_rpc(
        stream, 3, "tools/call",
        json!({"callerSource":"codex","namespace":"codex_app","tool":"send_message_to_thread","threadId":thread_id,"callId":call_id,"turnId":call_id,"arguments":{"threadId":thread_id,"prompt":crate::codex_sessions::CONTINUE_INSTRUCTION}}),
    )).await.context("Desktop send deadline exceeded; outcome unknown")?;
    let result = match response {
        Err(error) if error.to_string().starts_with("Desktop RPC rejected:") => return Err(error),
        other => other.context("Desktop send receipt unavailable; outcome unknown")?,
    };
    ensure!(
        result["success"] != false && result["isError"] != true,
        "Desktop explicitly declined the continue message"
    );
    if result["success"] == true {
        return Ok(());
    }
    let payload = result["contentItems"]
        .as_array()
        .or_else(|| result["content"].as_array())
        .and_then(|items| items.first())
        .and_then(|item| item["text"].as_str())
        .and_then(|text| serde_json::from_str::<Value>(text).ok());
    ensure!(
        payload.is_some_and(|ack| ack["ok"] == true || ack["success"] == true),
        "unrecognized Desktop send receipt; outcome unknown"
    );
    Ok(())
}
