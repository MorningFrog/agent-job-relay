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

/// Interpret a tools/call result across Desktop builds: current versions
/// return MCP-style contentItems whose text carries the JSON payload, while
/// older versions returned a plain {success:true} object.
pub(super) fn desktop_tool_payload(result: &Value) -> Result<Value> {
    if let Some(success) = result["success"].as_bool() {
        ensure!(success, "Desktop tool reported failure");
        return Ok(result.clone());
    }
    let items = result["contentItems"]
        .as_array()
        .or_else(|| result["content"].as_array())
        .context("Desktop tool result has no content")?;
    let text = items
        .iter()
        .filter_map(|item| item["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let bounded: String = text.chars().take(256).collect();
    ensure!(
        result["isError"].as_bool() != Some(true),
        "Desktop tool error: {bounded}"
    );
    Ok(items
        .iter()
        .find_map(|item| item["text"].as_str())
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or(Value::Null))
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

/// Find a live Desktop owner endpoint that advertises the continue-message
/// tool. Stale socket files without a listener are skipped; a live but
/// unresponsive or incompatible endpoint yields no usable owner.
pub(super) async fn desktop_endpoint(
    codex_home: &Path,
    temp_root: &Path,
) -> Option<std::path::PathBuf> {
    for path in desktop_socket_candidates(codex_home, temp_root) {
        let outcome = tokio::time::timeout(Duration::from_secs(3), async {
            let mut stream = crate::platform::connect_host(&path).await?;
            let tools = desktop_rpc(
                &mut stream,
                1,
                "tools/list",
                json!({"threadStartKind":"all"}),
            )
            .await?;
            let list = tools["tools"]
                .as_array()
                .or_else(|| tools["toolsList"].as_array())
                .context("malformed Desktop tools catalog")?;
            ensure!(
                list.iter().any(|t| t["name"] == "send_message_to_thread"
                    || t["name"] == "codex_app/send_message_to_thread"),
                "Desktop does not advertise send_message_to_thread"
            );
            Ok::<(), anyhow::Error>(())
        })
        .await;
        match outcome {
            Ok(Ok(())) => return Some(path),
            // Stale socket files, incompatible catalogs and timeouts all skip
            // to the next candidate; a held lock with no usable owner waits.
            _ => continue,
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

pub(super) async fn desktop_send(path: &Path, thread_id: &str) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(3), async {
        let mut stream = crate::platform::connect_host(path).await?;
        let call_id = crate::core::id();
        let result = desktop_rpc(
            &mut stream,
            1,
            "tools/call",
            json!({"callerSource":"codex","namespace":"codex_app","tool":"send_message_to_thread","threadId":thread_id,"callId":call_id,"turnId":call_id,"arguments":{"threadId":thread_id,"prompt":crate::codex_sessions::CONTINUE_INSTRUCTION}}),
        )
        .await?;
        let payload = desktop_tool_payload(&result)?;
        ensure!(
            payload["success"].as_bool() != Some(false),
            "Desktop did not acknowledge the continue message"
        );
        Ok(())
    })
    .await
    .map_err(|_| anyhow::anyhow!("Desktop send deadline exceeded; outcome unknown"))?
}
