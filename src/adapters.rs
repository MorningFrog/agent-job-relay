use crate::{
    config::Config,
    delivery::{Claim, DeliveryError, FailureKind},
    session::{Adapter, AgentSession},
};
#[cfg(any(unix, windows))]
use anyhow::Context;
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
#[cfg(any(unix, windows))]
use std::path::{Path, PathBuf};

/// Authenticated Desktop socket/pipe verified for one operation.
#[derive(Debug, Clone)]
pub(crate) struct VerifiedDesktopEndpoint {
    #[cfg(unix)]
    path: PathBuf,
    #[cfg(unix)]
    identity: String,
    pub(crate) relocated: bool,
}

impl VerifiedDesktopEndpoint {
    #[cfg(any(unix, windows))]
    fn new(path: PathBuf, identity: String, relocated: bool) -> Self {
        #[cfg(not(unix))]
        let _ = (path, identity);
        Self {
            #[cfg(unix)]
            path,
            #[cfg(unix)]
            identity,
            relocated,
        }
    }

    /// Non-consuming recheck before a Goal status mutation on Unix.
    pub(crate) fn still_matches(&self) -> Result<()> {
        #[cfg(unix)]
        {
            ensure!(
                crate::platform::endpoint_identity(&self.path)
                    .ok()
                    .as_deref()
                    == Some(self.identity.as_str()),
                "verified Desktop endpoint changed before Goal mutation"
            );
        }
        Ok(())
    }
}

#[cfg(unix)]
fn unix_tools_dir_name() -> String {
    format!("codex-app-tools-{}", unsafe { libc::geteuid() })
}

#[cfg(unix)]
fn is_unix_tools_socket(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()) == Some("sock")
        && path
            .parent()
            .and_then(Path::file_name)
            .and_then(|n| n.to_str())
            .is_some_and(|name| name == unix_tools_dir_name())
}

#[cfg(unix)]
fn is_legacy_ipc_socket(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()) == Some("ipc.sock")
        && path
            .parent()
            .and_then(Path::file_name)
            .and_then(|n| n.to_str())
            == Some("ipc")
}

#[cfg(unix)]
fn is_desktop_socket_layout(path: &Path) -> bool {
    is_unix_tools_socket(path) || is_legacy_ipc_socket(path)
}

#[cfg(windows)]
fn is_desktop_socket_layout(path: &Path) -> bool {
    let Some(text) = path.to_str() else {
        return false;
    };
    let Some(tail) = text.strip_prefix(r"\\.\pipe\") else {
        return false;
    };
    let lower = tail.to_ascii_lowercase();
    lower.starts_with("codex-app-tools-") || lower.starts_with("codex-ipc")
}

#[cfg(not(any(unix, windows)))]
fn is_desktop_socket_layout(_path: &std::path::Path) -> bool {
    false
}

/// Opted-in Desktop bindings using Desktop's own per-user socket layout may
/// follow a restarted Desktop host after verifying the exact original thread.
pub(crate) fn can_follow_desktop_restart(session: &AgentSession) -> bool {
    session.connected
        && session.registration.adapter == Adapter::DesktopExperimental
        && session.registration.renew_on_delivery
        && session.registration.caller_thread_id.as_deref()
            == Some(session.registration.session_id.as_str())
        && session
            .registration
            .endpoint
            .as_deref()
            .is_some_and(is_desktop_socket_layout)
}

pub(crate) fn same_restarted_desktop_chat(orig: &AgentSession, curr: &AgentSession) -> bool {
    if !can_follow_desktop_restart(orig) || !can_follow_desktop_restart(curr) {
        return false;
    }
    if orig.registration.agent_kind != curr.registration.agent_kind
        || orig.registration.session_id != curr.registration.session_id
        || orig.registration.host_id != curr.registration.host_id
    {
        return false;
    }
    desktop_endpoints_same_host_family(
        orig.registration.endpoint.as_deref(),
        curr.registration.endpoint.as_deref(),
    )
}

pub(crate) fn same_restarted_desktop_snapshot(orig: &AgentSession, caller_snapshot: &str) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(caller_snapshot) else {
        return false;
    };
    let Ok(registration) =
        serde_json::from_value::<crate::session::Registration>(value["registration"].clone())
    else {
        return false;
    };
    let endpoint_identity = value["endpoint_identity"].as_str().map(str::to_owned);
    let candidate = AgentSession {
        key: String::new(),
        endpoint_identity,
        registration,
        expires_at: i64::MAX,
        connected: true,
    };
    same_restarted_desktop_chat(orig, &candidate)
}

#[cfg(unix)]
fn desktop_endpoints_same_host_family(a: Option<&Path>, b: Option<&Path>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return false;
    };
    if is_unix_tools_socket(a) && is_unix_tools_socket(b) {
        return a.parent() == b.parent();
    }
    if is_legacy_ipc_socket(a) && is_legacy_ipc_socket(b) {
        return a == b;
    }
    let default_dir = std::env::temp_dir().join(unix_tools_dir_name());
    (is_legacy_ipc_socket(a)
        && is_unix_tools_socket(b)
        && b.parent() == Some(default_dir.as_path()))
        || (is_legacy_ipc_socket(b)
            && is_unix_tools_socket(a)
            && a.parent() == Some(default_dir.as_path()))
}

#[cfg(windows)]
fn desktop_endpoints_same_host_family(a: Option<&Path>, b: Option<&Path>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if is_desktop_socket_layout(a) && is_desktop_socket_layout(b))
}

#[cfg(not(any(unix, windows)))]
fn desktop_endpoints_same_host_family(
    _a: Option<&std::path::Path>,
    _b: Option<&std::path::Path>,
) -> bool {
    false
}

/// Capability adapters never select or discover a substitute session.
pub async fn probe(session: &AgentSession) -> Result<Value> {
    ensure!(
        session.connected && session.expires_at > crate::core::now(),
        DeliveryError(
            FailureKind::RebindRequired,
            "session lease expired/invalidated; refresh or explicitly rebind"
        )
    );
    match session.registration.adapter {
        Adapter::Inbox => {
            Ok(json!({"transport":"local inbox","available":true,"can_resume":false}))
        }
        Adapter::PluginBridge => {
            crate::plugin_bridge::exchange(session, None).await?;
            Ok(
                json!({"transport":"owned local plugin endpoint","available":true,"can_confirm_resume":false}),
            )
        }
        Adapter::DesktopExperimental => {
            desktop(session, DesktopOperation::Probe, false).await?;
            Ok(
                json!({"transport":"experimental local Desktop endpoint","available":true,"can_confirm_resume":false,"live_e2e":"not verified"}),
            )
        }
    }
}

/// Verify that either the original Desktop endpoint or a restarted Desktop
/// host owning/knowing the exact original thread is currently reachable.
/// Does not require a fresh registration lease so long-running Goal waits can
/// verify reachability before renewing under the actual delivery claim.
pub(crate) async fn verify_desktop_host(session: &AgentSession) -> Result<VerifiedDesktopEndpoint> {
    ensure!(
        session.connected && session.registration.adapter == Adapter::DesktopExperimental,
        "goal control requires an active Desktop registration"
    );
    let (_, verified) = desktop(session, DesktopOperation::Probe, true).await?;
    Ok(verified)
}

/// Probe before delivery renewal or Goal handoff. Opted-in Desktop bindings may
/// verify a restarted Desktop host on the exact original thread; other adapters
/// and non-Desktop endpoints keep strict original-endpoint matching.
pub(crate) async fn probe_for_delivery(session: &AgentSession) -> Result<bool> {
    ensure!(
        session.connected && session.expires_at > crate::core::now(),
        DeliveryError(
            FailureKind::RebindRequired,
            "session lease expired/invalidated; refresh or explicitly rebind"
        )
    );
    match session.registration.adapter {
        Adapter::DesktopExperimental => {
            let (_, verified) = desktop(session, DesktopOperation::Probe, true).await?;
            Ok(verified.relocated)
        }
        _ => {
            probe(session).await?;
            Ok(false)
        }
    }
}

pub async fn deliver(config: &Config, c: &Claim) -> Result<&'static str> {
    ensure!(
        c.session.connected && c.session.expires_at > crate::core::now(),
        DeliveryError(
            FailureKind::RebindRequired,
            "session lease expired/invalidated; refresh or explicitly rebind"
        )
    );
    match c.session.registration.adapter {
        Adapter::Inbox => {
            let dir = config.root.join("inbox").join(&c.session.key);
            crate::platform::secure_dir(&dir)?;
            let path = dir.join(format!("{}.json", c.delivery.id));
            let message = json!({"delivery_id":c.delivery.id,"session_key":c.session.key,"session_id":c.session.registration.session_id,"instance_id":c.session.registration.instance_id,"event":c.event,"can_resume":false});
            let raw = serde_json::to_vec(&message)?;
            let temp = dir.join(format!(".{}.tmp", crate::core::id()));
            let f = crate::platform::private_file(&temp)?;
            let mut file = tokio::fs::File::from_std(f);
            use tokio::io::AsyncWriteExt;
            file.write_all(&raw).await?;
            file.sync_all().await?;
            drop(file);
            crate::platform::publish_file(&temp, &path)?;
            crate::platform::sync_directory(&dir)?;
            Ok("notification_recorded")
        }
        Adapter::PluginBridge => {
            crate::plugin_bridge::exchange(&c.session, Some(c)).await?;
            Ok("accepted_by_host")
        }
        Adapter::DesktopExperimental => {
            desktop(&c.session, DesktopOperation::Deliver(c), true).await?;
            Ok("accepted_by_host")
        }
    }
}
enum DesktopOperation<'a> {
    Probe,
    Deliver(&'a Claim),
    ReadActivity,
    ReadReceipt,
}

pub(crate) struct DesktopReceipt {
    pub turn_id: String,
    pub item_id: String,
}

/// After an uncertain ordinary send, the delegation can be a steer deep in
/// the current turn. Only ask the authenticated destination for recent items.
pub(crate) async fn desktop_receipt(claim: &Claim) -> Result<Option<DesktopReceipt>> {
    let session = &claim.session;
    let r = &session.registration;
    ensure!(
        session.connected
            && session.expires_at > crate::core::now()
            && r.adapter == Adapter::DesktopExperimental
            && r.caller_thread_id.as_deref() == Some(r.session_id.as_str())
            && claim.event["goal_wait_id"].is_null(),
        "receipt lookup requires an ordinary, live same-chat Desktop binding"
    );
    let (snapshot, _) = desktop(session, DesktopOperation::ReadReceipt, true).await?;
    if snapshot.is_null() {
        return Ok(None); // The host only advertises sending.
    }
    let receipt = match_receipt(&snapshot, &r.session_id, &notification_prompt(&claim.event))?;
    // A steer accepted during inference may only enter history after the
    // current model response. An empty page while busy cannot justify a resend.
    ensure!(
        receipt.is_some() || snapshot_is_idle(&snapshot, &r.session_id, 2)?,
        "Desktop send still unconfirmed, waiting for the active turn's delegation record"
    );
    Ok(receipt)
}

fn match_receipt(snapshot: &Value, thread: &str, prompt: &str) -> Result<Option<DesktopReceipt>> {
    ensure!(
        snapshot["schemaVersion"] == 1 && snapshot["thread"]["id"] == thread,
        "Desktop receipt snapshot has an unsupported schema or different chat"
    );
    let turns = snapshot["turns"]
        .as_array()
        .context("missing receipt turns")?;
    ensure!(turns.len() <= 2, "too many receipt turns");
    let envelope = format!(
        "<codex_delegation>\n  <source_thread_id>{thread}</source_thread_id>\n  <input>{prompt}</input>\n</codex_delegation>"
    );
    for turn in turns {
        let items = turn["items"]
            .as_array()
            .context("missing Desktop receipt items")?;
        ensure!(items.len() <= 32, "too many receipt items");
        for item in items {
            if item["type"] == "functionCallOutput"
                && item["namespace"] == "codex_app"
                && item["name"] == "send_message_to_thread"
                && item["truncated"] != true
                && item["output"]["truncated"] == false
                && item["output"]["text"] == envelope
                && let Some(turn_id) = turn["id"]
                    .as_str()
                    .filter(|id| !id.is_empty() && id.len() <= 128)
                && let Some(item_id) = item["id"]
                    .as_str()
                    .filter(|id| !id.is_empty() && id.len() <= 128)
            {
                return Ok(Some(DesktopReceipt {
                    turn_id: turn_id.into(),
                    item_id: item_id.into(),
                }));
            }
        }
    }
    Ok(None)
}

/// Read the owning host, not a separate app-server's always-unloaded runtime.
/// A native pause acknowledgement does not mean its submitting turn has ended.
pub(crate) async fn desktop_idle(
    session: &AgentSession,
) -> Result<(bool, VerifiedDesktopEndpoint)> {
    ensure!(
        session.registration.adapter == Adapter::DesktopExperimental,
        "goal restoration requires the original Desktop host"
    );
    let (snapshot, endpoint) = desktop(session, DesktopOperation::ReadActivity, true).await?;
    let idle = snapshot_is_idle(&snapshot, &session.registration.session_id, 1)?;
    Ok((idle, endpoint))
}

fn snapshot_is_idle(snapshot: &Value, expected_thread: &str, turn_limit: usize) -> Result<bool> {
    ensure!(
        snapshot["schemaVersion"] == 1 && snapshot["thread"]["id"] == expected_thread,
        "Desktop activity snapshot has an unsupported schema or different chat"
    );
    let status = snapshot["thread"]["status"]["type"]
        .as_str()
        .context("Desktop activity snapshot has no runtime status")?;
    match status {
        "active" => Ok(false),
        "idle" | "notLoaded" => {
            let turns = snapshot["turns"]
                .as_array()
                .context("Desktop activity snapshot has no turn summaries")?;
            ensure!(
                turns.len() <= turn_limit,
                "Desktop returned too many turn summaries"
            );
            for turn in turns {
                match turn["status"].as_str() {
                    Some("inProgress") => return Ok(false),
                    Some("completed" | "interrupted" | "failed") => {}
                    _ => bail!("Desktop returned an unknown turn status"),
                }
            }
            Ok(true)
        }
        _ => bail!("Desktop returned an unknown runtime status"),
    }
}

/// Decode the bounded, versioned activity snapshot returned inside a Desktop
/// tool receipt. A positive envelope alone carries no thread or turn evidence.
pub(crate) fn desktop_activity_snapshot(result: &Value) -> Result<Value> {
    ensure!(
        result["success"] == true,
        "Desktop did not acknowledge activity read"
    );
    let content = result["contentItems"]
        .as_array()
        .context("Desktop activity read has no content")?;
    ensure!(
        content.len() == 1 && matches!(content[0]["type"].as_str(), Some("inputText" | "text")),
        "Desktop activity read has an unsupported content envelope"
    );
    serde_json::from_str(
        content[0]["text"]
            .as_str()
            .context("Desktop activity read has no snapshot")?,
    )
    .context("Desktop activity snapshot is not JSON")
}

async fn desktop(
    session: &AgentSession,
    operation: DesktopOperation<'_>,
    allow_restart_follow: bool,
) -> Result<(Value, VerifiedDesktopEndpoint)> {
    #[cfg(any(unix, windows))]
    {
        let endpoint = session
            .registration
            .endpoint
            .as_ref()
            .context("Desktop endpoint missing")?;
        ensure!(
            session.endpoint_identity.is_some(),
            DeliveryError(
                FailureKind::RebindRequired,
                "Desktop endpoint identity missing; explicitly refresh registration"
            )
        );
        let require_activity = matches!(operation, DesktopOperation::ReadActivity);
        let (mut stream, verified, preverified_snapshot, next_rpc_id) =
            match open_original_desktop(session, endpoint, require_activity).await {
                OriginalOpen::Connected {
                    stream,
                    endpoint,
                    can_read,
                } => {
                    if matches!(operation, DesktopOperation::ReadReceipt) && !can_read {
                        return Ok((Value::Null, endpoint));
                    }
                    (stream, endpoint, None, 2u32)
                }
                OriginalOpen::HostProtocolError(error) => return Err(error),
                OriginalOpen::Unavailable(original_error) => {
                    if allow_restart_follow && can_follow_desktop_restart(session) {
                        let matched = resolve_restarted_desktop(session, endpoint).await?;
                        (
                            matched.stream,
                            matched.endpoint,
                            Some(matched.snapshot),
                            3u32,
                        )
                    } else {
                        return Err(original_error);
                    }
                }
            };
        match operation {
            DesktopOperation::Probe => Ok((Value::Null, verified)),
            DesktopOperation::ReadReceipt => {
                let snapshot =
                    read_thread_snapshot(&mut stream, session, next_rpc_id, true).await?;
                ensure!(snapshot.is_object(), "invalid Desktop receipt snapshot");
                Ok((snapshot, verified))
            }
            DesktopOperation::ReadActivity => {
                let snapshot = if let Some(snapshot) = preverified_snapshot {
                    snapshot
                } else {
                    read_thread_snapshot(&mut stream, session, next_rpc_id, false).await?
                };
                Ok((snapshot, verified))
            }
            DesktopOperation::Deliver(c) => {
                // Rendering the delegation and appending it to the target chat can
                // take longer than endpoint discovery. Losing the response after
                // the write is an unknown outcome, including an EOF on shutdown.
                let args = json!({"callerSource":"codex","namespace":"codex_app","tool":"send_message_to_thread","threadId":session.registration.caller_thread_id,"callId":c.delivery.id,"turnId":c.delivery.id,"arguments":{"threadId":session.registration.session_id,"prompt":notification_prompt(&c.event)}});
                let response = tokio::time::timeout(
                    std::time::Duration::from_secs(15),
                    rpc(&mut stream, next_rpc_id, "tools/call", args),
                )
                .await;
                let unknown = || {
                    DeliveryError(
                        FailureKind::ReceiptUnknown,
                        "Desktop send outcome unknown; original receipt unavailable",
                    )
                };
                let result = match response {
                    Ok(Ok(value)) => value,
                    Ok(Err(error)) if error.is::<DesktopRejection>() => return Err(error),
                    _ => return Err(unknown().into()),
                };
                match result["success"].as_bool() {
                    Some(true) => Ok((Value::Null, verified)),
                    Some(false) => bail!("Desktop explicitly declined send_message_to_thread"),
                    None => Err(unknown().into()),
                }
            }
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (session, operation, allow_restart_follow);
        bail!("experimental Desktop transport requires a verified native platform implementation")
    }
}

#[cfg(any(unix, windows))]
enum OriginalOpen {
    Connected {
        stream: crate::platform::ClientStream,
        endpoint: VerifiedDesktopEndpoint,
        can_read: bool,
    },
    Unavailable(anyhow::Error),
    HostProtocolError(anyhow::Error),
}

#[cfg(any(unix, windows))]
async fn open_original_desktop(
    session: &AgentSession,
    endpoint: &Path,
    require_activity: bool,
) -> OriginalOpen {
    // Unix can inspect the socket without opening it. A Windows fingerprint
    // consumes a pipe instance; authenticate the actual connection below so
    // a temporarily busy instance gets the bounded asynchronous wait.
    #[cfg(unix)]
    {
        let current = match crate::platform::endpoint_identity(endpoint) {
            Ok(current) => current,
            Err(_) => {
                return OriginalOpen::Unavailable(anyhow::anyhow!(
                    "Desktop endpoint unavailable; refresh registration after host restart"
                ));
            }
        };
        if session.endpoint_identity.as_ref() != Some(&current) {
            return OriginalOpen::Unavailable(
                DeliveryError(
                    FailureKind::RebindRequired,
                    "Desktop endpoint instance changed; explicitly refresh registration or rebind",
                )
                .into(),
            );
        }
    }
    let connected = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        crate::platform::connect_host(endpoint),
    )
    .await;
    let mut stream = match connected {
        Ok(Ok(stream)) => stream,
        Ok(Err(error)) => {
            return OriginalOpen::Unavailable(error.context("Desktop connection unavailable"));
        }
        Err(_) => {
            return OriginalOpen::Unavailable(anyhow::anyhow!(
                "Desktop registration/capability deadline exceeded"
            ));
        }
    };
    let identity = match crate::platform::connected_endpoint_identity(&stream, endpoint) {
        Ok(identity) if session.endpoint_identity.as_ref() == Some(&identity) => identity,
        _ => {
            return OriginalOpen::Unavailable(
                DeliveryError(
                    FailureKind::RebindRequired,
                    "Desktop endpoint changed while connecting; refresh registration",
                )
                .into(),
            );
        }
    };
    match tokio::time::timeout(
        std::time::Duration::from_secs(3),
        check_desktop_catalog(&mut stream, require_activity),
    )
    .await
    {
        Ok(Ok(can_read)) => OriginalOpen::Connected {
            stream,
            endpoint: VerifiedDesktopEndpoint::new(endpoint.to_path_buf(), identity, false),
            can_read,
        },
        Ok(Err(error)) => OriginalOpen::HostProtocolError(error),
        Err(_) => OriginalOpen::HostProtocolError(anyhow::anyhow!(
            "Desktop registration/capability deadline exceeded"
        )),
    }
}

#[cfg(any(unix, windows))]
struct RestartMatch {
    stream: crate::platform::ClientStream,
    endpoint: VerifiedDesktopEndpoint,
    snapshot: Value,
    loaded: bool,
}

#[cfg(unix)]
fn collect_private_tools_sockets(dir: &Path, out: &mut Vec<(std::time::SystemTime, PathBuf)>) {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let Ok(meta) = std::fs::symlink_metadata(dir) else {
        return;
    };
    let uid = unsafe { libc::geteuid() };
    if !meta.is_dir()
        || meta.file_type().is_symlink()
        || meta.uid() != uid
        || meta.mode() & 0o077 != 0
    {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.take(128).flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("sock") {
            continue;
        }
        let Ok(m) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if m.file_type().is_socket() && !m.file_type().is_symlink() && m.uid() == uid {
            out.push((m.modified().unwrap_or(std::time::UNIX_EPOCH), path));
        }
    }
}

#[cfg(unix)]
fn desktop_restart_candidates(original: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    if is_unix_tools_socket(original) {
        if let Some(parent) = original.parent() {
            collect_private_tools_sockets(parent, &mut found);
        }
    } else if is_legacy_ipc_socket(original) {
        if let Ok(m) = std::fs::symlink_metadata(original) {
            use std::os::unix::fs::{FileTypeExt, MetadataExt};
            if m.file_type().is_socket()
                && !m.file_type().is_symlink()
                && m.uid() == unsafe { libc::geteuid() }
            {
                found.push((
                    m.modified().unwrap_or(std::time::UNIX_EPOCH),
                    original.to_path_buf(),
                ));
            }
        }
        collect_private_tools_sockets(
            &std::env::temp_dir().join(unix_tools_dir_name()),
            &mut found,
        );
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut paths = Vec::new();
    for (_, path) in found {
        if !paths.contains(&path) {
            paths.push(path);
            if paths.len() >= 64 {
                break;
            }
        }
    }
    paths
}

#[cfg(windows)]
fn desktop_restart_candidates(original: &Path) -> Vec<PathBuf> {
    if is_desktop_socket_layout(original) {
        vec![original.to_path_buf()]
    } else {
        Vec::new()
    }
}

/// Locate a live restarted Desktop host in the same owner-verified Desktop
/// socket layout and prove via `read_thread` that it owns or knows the exact
/// original thread. Ambiguous live hosts or missing threads fail closed.
#[cfg(any(unix, windows))]
async fn resolve_restarted_desktop(
    session: &AgentSession,
    original_endpoint: &Path,
) -> Result<RestartMatch> {
    let candidates = desktop_restart_candidates(original_endpoint);
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut matches: Vec<RestartMatch> = Vec::new();
    for candidate in candidates {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            break;
        }
        #[cfg(unix)]
        let pre_identity = match crate::platform::endpoint_identity(&candidate) {
            Ok(identity) => {
                if candidate == original_endpoint
                    && session.endpoint_identity.as_ref() == Some(&identity)
                {
                    continue;
                }
                Some(identity)
            }
            Err(_) => continue,
        };
        #[cfg(windows)]
        let pre_identity: Option<String> = None;
        let remaining = deadline.saturating_duration_since(now);
        let budget = remaining.min(std::time::Duration::from_secs(2));
        let verified = tokio::time::timeout(budget, async {
            let mut stream = crate::platform::connect_host(&candidate).await?;
            let identity = crate::platform::connected_endpoint_identity(&stream, &candidate)?;
            if let Some(expected) = &pre_identity {
                ensure!(&identity == expected, "candidate Desktop endpoint changed");
            } else if candidate == original_endpoint
                && session.endpoint_identity.as_ref() == Some(&identity)
            {
                bail!("original Desktop endpoint already failed");
            }
            check_desktop_catalog(&mut stream, true).await?;
            let snapshot = read_thread_snapshot(&mut stream, session, 2, false).await?;
            ensure!(
                snapshot["schemaVersion"] == 1
                    && snapshot["thread"]["id"] == session.registration.session_id,
                "candidate Desktop does not match the original thread"
            );
            let status = snapshot["thread"]["status"]["type"]
                .as_str()
                .context("candidate Desktop snapshot missing runtime status")?;
            ensure!(
                matches!(status, "idle" | "notLoaded" | "active" | "systemError"),
                "candidate Desktop returned an unsupported thread status"
            );
            Ok::<_, anyhow::Error>(RestartMatch {
                stream,
                endpoint: VerifiedDesktopEndpoint::new(candidate, identity, true),
                loaded: status != "notLoaded",
                snapshot,
            })
        })
        .await;
        if let Ok(Ok(matched)) = verified {
            matches.push(matched);
            if matches.iter().filter(|m| m.loaded).count() >= 2 {
                break;
            }
        }
    }
    match matches.len() {
        0 => Err(DeliveryError(
            FailureKind::Temporary,
            "Desktop endpoint unavailable; waiting for restarted Desktop host",
        )
        .into()),
        1 => Ok(matches.remove(0)),
        _ => {
            let loaded_count = matches.iter().filter(|m| m.loaded).count();
            if loaded_count == 1 {
                Ok(matches.into_iter().find(|m| m.loaded).unwrap())
            } else {
                Err(DeliveryError(
                    FailureKind::Temporary,
                    "multiple live Desktop endpoints match this chat; keep one Desktop instance running or explicitly recover",
                )
                .into())
            }
        }
    }
}

#[cfg(any(unix, windows))]
async fn read_thread_snapshot(
    stream: &mut crate::platform::ClientStream,
    session: &AgentSession,
    id: u32,
    receipt: bool,
) -> Result<Value> {
    let call_id = crate::core::id();
    let mut arguments = json!({
        "threadId": session.registration.session_id,
        "turnLimit": if receipt { 2 } else { 1 },
        "includeOutputs": receipt,
        "maxOutputCharsPerItem": if receipt { 1024 } else { 0 }
    });
    if receipt {
        arguments["itemLimit"] = json!(32);
    }
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        rpc(
            stream,
            id,
            "tools/call",
            json!({
                "callerSource": "codex",
                "namespace": "codex_app",
                "tool": "read_thread",
                "threadId": session.registration.caller_thread_id,
                "callId": call_id,
                "turnId": call_id,
                "arguments": arguments
            }),
        ),
    )
    .await
    .context("Desktop activity read timed out")??;
    desktop_activity_snapshot(&result)
}

#[cfg(any(unix, windows))]
async fn check_desktop_catalog(
    stream: &mut crate::platform::ClientStream,
    require_activity: bool,
) -> Result<bool> {
    let catalog = rpc(stream, 1, "tools/list", json!({"threadStartKind":"all"})).await?;
    let tools = catalog
        .get("tools")
        .or_else(|| catalog.get("toolsList"))
        .and_then(Value::as_array)
        .ok_or(DeliveryError(
            FailureKind::Permanent,
            "malformed Desktop tools catalog",
        ))?;
    let advertised = |name: &str| {
        tools.iter().any(|tool| {
            (tool["namespace"] == "codex_app" && tool["name"] == name)
                || tool["name"] == format!("codex_app/{name}")
        })
    };
    ensure!(
        advertised("send_message_to_thread"),
        DeliveryError(
            FailureKind::Permanent,
            "Desktop does not advertise send_message_to_thread; no fallback was attempted"
        )
    );
    ensure!(
        !require_activity || advertised("read_thread"),
        "Desktop does not advertise read_thread; goal restoration deferred without guessing turn completion"
    );
    Ok(advertised("read_thread"))
}

pub fn notification_prompt(event: &Value) -> String {
    format_notification_prompt(event, false)
}

pub(crate) fn notification_prompt_legacy(event: &Value) -> String {
    format_notification_prompt(event, true)
}

fn format_notification_prompt(event: &Value, legacy: bool) -> String {
    use std::fmt::Write;
    let job = event["job_id"].as_str().unwrap_or("unknown");
    let run = event["run_id"].as_str().unwrap_or("unknown");
    let wait = event["goal_wait_id"].as_str();
    if event["action"] == "report_then_pause" {
        let wait = wait.unwrap_or("unknown");
        let request = event["request_id"].as_str().unwrap_or("unscoped");
        let revision = &event["goal_wait_revision"];
        let coalesced = event["goal_wait_feedback"]["context"]["coalesced_count"]
            .as_u64()
            .unwrap_or(0);
        return format!(
            "AgentJobRelay goal feedback: job {job}, run {run}, request {request}, wait {wait}, revision {revision}. Report the alert ({} earlier combined); use job_goal_wait or job_inspect only for needed evidence. Native-pause this same Goal, then confirm with job_goal_wait(confirm_paused=true, expected_revision={revision}) even if jobs finished. Confirm an already acknowledged pause directly; preserve any uncertain handoff.",
            coalesced
        );
    }
    let ordinary_header = || {
        // Repeated alerts can share a Job/Run. Bind the visible reference to
        // this event and delivery without putting the transport call ID in chat.
        use sha2::{Digest, Sha256};
        let reference = Sha256::digest(format!("{}:{}", event["event_id"], event["delivery_id"]));
        let reference = format!("{reference:x}");
        format!("AgentJobRelay event {}.", &reference[..32])
    };
    if event["action"] == "report_feedback" {
        return format!(
            "{} Job {job}, run {run} emitted a monitor alert. Use job_inspect for the evidence, report requested feedback once and await the final result if still running.",
            ordinary_header()
        );
    }
    let mut prompt = if let Some(wait) = wait {
        let request = event["request_id"].as_str().unwrap_or("unscoped");
        let mut header =
            format!("AgentJobRelay goal wait: final results for request {request}, wait {wait}.");
        if let (Some(delivery), Some(event_id)) =
            (event["delivery_id"].as_str(), event["event_id"].as_str())
        {
            let _ = write!(header, " Delivery {delivery}, event {event_id}.");
        }
        header
    } else {
        ordinary_header()
    };
    let results = event["results"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if !legacy
        && wait.is_none()
        && let Some(wf) = event.get("workflow").filter(|w| w.is_object())
    {
        let wf_id = wf["workflow_id"].as_str().unwrap_or("unknown");
        let wf_status = wf["status"].as_str().unwrap_or("unknown");
        let total = wf["total"].as_u64().unwrap_or(results.len() as u64);
        let title = wf["title"]
            .as_str()
            .map(|t| format!(" ({t})"))
            .unwrap_or_default();
        let dur = wf["duration_seconds"]
            .as_u64()
            .map(|d| format!(", {d}s"))
            .unwrap_or_default();
        let has_ai = results.iter().any(|r| r["ai_task"] == true);
        if wf_status == "completed"
            && !results.is_empty()
            && !has_ai
            && results.iter().all(|r| {
                r["status"] == "completed" && r["exit_code"].as_i64().is_none_or(|c| c == 0)
            })
        {
            let _ = write!(
                prompt,
                " Workflow {wf_id}{title}: completed ({total}/{total} exit 0{dur}). Exit status is sufficient unless specific output was requested; do not read logs."
            );
            return prompt;
        }
        let completed = results
            .iter()
            .filter(|r| r["status"] == "completed")
            .count();
        let skipped = results
            .iter()
            .filter(|r| r["deps_state"] == "skipped")
            .count();
        let failed: Vec<&Value> = results
            .iter()
            .filter(|r| {
                matches!(
                    r["status"].as_str(),
                    Some("failed" | "timeout" | "orphaned")
                )
            })
            .collect();
        let _ = write!(
            prompt,
            " Workflow {wf_id}{title}: {wf_status} ({completed}/{total} completed"
        );
        if !failed.is_empty() {
            let _ = write!(prompt, ", {} failed", failed.len());
        }
        if skipped > 0 {
            let _ = write!(prompt, ", {skipped} skipped");
        }
        let _ = write!(prompt, "{dur}).");
        for r in failed.iter().take(4) {
            let jid = r["job_id"].as_str().unwrap_or("unknown");
            let st = r["status"].as_str().unwrap_or("failed");
            let key = r["key"]
                .as_str()
                .map(|k| format!(" [{k}]"))
                .unwrap_or_default();
            let _ = write!(prompt, " Failed: job {jid}{key} {st}");
            if let Some(code) = r["exit_code"].as_i64() {
                let _ = write!(prompt, ", exit {code}");
            }
            if let Some(sig) = r["signal"].as_i64() {
                let _ = write!(prompt, ", signal {sig}");
            }
            prompt.push('.');
        }
        if results.iter().any(|r| r["shared_read_only"] == true) {
            prompt.push_str(" Wait for all read-only tasks sharing this workspace to finish before editing or committing.");
        }
        if has_ai {
            prompt.push_str(" Review AI outputs with ai_transcript and job_inspect.");
        } else if !failed.is_empty() {
            prompt.push_str(
                " Use job_inspect, job_search_logs or job_logs(tail=true) on the failed job only.",
            );
        } else {
            prompt.push_str(" Use job_inspect(workflow_id) only if details are needed.");
        }
        return prompt;
    }
    for result in results {
        let job = result["job_id"].as_str().unwrap_or("unknown");
        let run = result["run_id"].as_str().unwrap_or("unknown");
        let status = result["status"].as_str().unwrap_or_else(|| {
            if wait.is_none() {
                event["kind"].as_str().unwrap_or("unknown")
            } else {
                "outcome unavailable"
            }
        });
        let separator = if wait.is_some() { "\n" } else { " " };
        let observation = if result["read_only_observation"] == true {
            " (read-only observation)"
        } else {
            ""
        };
        let _ = write!(
            prompt,
            "{separator}Job {job}, run {run}{observation}: {status}"
        );
        if let Some(code) = result["exit_code"].as_i64() {
            let _ = write!(prompt, ", exit {code}");
        }
        if let Some(signal) = result["signal"].as_i64() {
            let _ = write!(prompt, ", signal {signal}");
        }
        if let Some(duration) = result["duration_seconds"].as_u64() {
            let _ = write!(prompt, ", {duration}s");
        }
        if !legacy
            && result["deps_state"] == "skipped"
            && let Some(root) = result.get("root_cause").filter(|r| r.is_object())
        {
            let root_job = root["job_id"].as_str().unwrap_or("unknown");
            let root_status = root["status"].as_str().unwrap_or("unknown");
            let _ = write!(prompt, " (skipped; root cause job {root_job} {root_status}");
            if let Some(code) = root["exit_code"].as_i64() {
                let _ = write!(prompt, ", exit {code}");
            }
            if let Some(sig) = root["signal"].as_i64() {
                let _ = write!(prompt, ", signal {sig}");
            }
            prompt.push(')');
        }
        prompt.push('.');
    }
    if wait.is_none() && results.iter().any(|r| r["shared_read_only"] == true) {
        prompt.push_str(" Wait for all read-only tasks sharing this workspace to finish before editing or committing. Yield for outstanding notifications.");
    }
    if wait.is_none() && results.iter().any(|r| r["ai_task"] == true) {
        prompt.push_str(
            " Review the AI response and Git audit with job_inspect before accepting any changes.",
        );
    } else if legacy {
        prompt.push_str(" Summarize the outcome. Use job_inspect only for needed evidence.");
    } else if !results.is_empty()
        && !results.iter().any(|r| r["ai_task"] == true)
        && results
            .iter()
            .all(|r| r["status"] == "completed" && r["exit_code"].as_i64().is_none_or(|c| c == 0))
    {
        prompt.push_str(
            " Exit status is sufficient unless specific output was requested; do not read logs.",
        );
    } else {
        prompt.push_str(
            " Summarize the outcome. Use job_inspect, job_search_logs or job_logs(tail=true) only for needed evidence.",
        );
    }
    prompt
}

#[cfg(any(unix, windows))]
#[derive(Debug)]
struct DesktopRejection {
    method: String,
    code: Option<i64>,
}
#[cfg(any(unix, windows))]
impl std::fmt::Display for DesktopRejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Desktop rejected {} (JSON-RPC code {:?})",
            self.method, self.code
        )
    }
}
#[cfg(any(unix, windows))]
impl std::error::Error for DesktopRejection {}

#[cfg(any(unix, windows))]
async fn rpc(
    s: &mut crate::platform::ClientStream,
    id: u32,
    method: &str,
    params: Value,
) -> Result<Value> {
    crate::ipc::write_frame(
        s,
        &json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
    )
    .await?;
    for _ in 0..64 {
        let v = crate::ipc::read_frame(s, 1048576).await?;
        ensure!(v["jsonrpc"] == "2.0", "malformed Desktop JSON-RPC response");
        if v["id"] != id {
            continue;
        }
        if let Some(error) = v.get("error") {
            return Err(DesktopRejection {
                method: method.into(),
                code: error["code"].as_i64(),
            }
            .into());
        }
        return v
            .get("result")
            .cloned()
            .context("Desktop response has no result");
    }
    bail!("Desktop response correlation failed (too many unrelated frames)")
}

#[cfg(test)]
mod prompt_tests {
    use super::{notification_prompt, notification_prompt_legacy};
    use serde_json::json;

    #[test]
    fn notification_prompt_prefers_exit_status_on_success_and_propagates_skipped_root_cause() {
        let completed = json!({
            "event_id": "evt-1",
            "delivery_id": "del-1",
            "job_id": "job-1",
            "run_id": "run-1",
            "kind": "completed",
            "results": [{
                "job_id": "job-1",
                "run_id": "run-1",
                "status": "completed",
                "exit_code": 0,
                "duration_seconds": 3
            }]
        });
        let text = notification_prompt(&completed);
        assert!(text.contains("completed, exit 0, 3s."));
        assert!(text.contains(
            "Exit status is sufficient unless specific output was requested; do not read logs."
        ));

        let goal_ai = json!({
            "goal_wait_id": "wait-1",
            "request_id": "req-1",
            "delivery_id": "del-ai",
            "event_id": "evt-ai",
            "results": [{
                "job_id": "job-ai",
                "run_id": "run-ai",
                "status": "completed",
                "exit_code": 0,
                "ai_task": true
            }]
        });
        assert!(!notification_prompt(&goal_ai).contains("do not read logs"));

        let skipped = json!({
            "event_id": "evt-2",
            "delivery_id": "del-2",
            "job_id": "job-2",
            "run_id": "run-2",
            "kind": "cancelled",
            "results": [{
                "job_id": "job-2",
                "run_id": "run-2",
                "status": "cancelled",
                "deps_state": "skipped",
                "root_cause": {
                    "job_id": "upstream",
                    "run_id": "up-run",
                    "status": "failed",
                    "exit_code": 2
                }
            }]
        });
        let skipped_text = notification_prompt(&skipped);
        assert!(skipped_text.contains("(skipped; root cause job upstream failed, exit 2)."));
        assert!(skipped_text.contains(
            "Use job_inspect, job_search_logs or job_logs(tail=true) only for needed evidence."
        ));

        let legacy = notification_prompt_legacy(&skipped);
        assert!(!legacy.contains("root cause"));
        assert!(
            legacy.contains("Summarize the outcome. Use job_inspect only for needed evidence.")
        );

        let wf_ok = json!({
            "event_id": "evt-wf-ok",
            "delivery_id": "del-wf-ok",
            "job_id": "job-3",
            "run_id": "run-3",
            "kind": "completed",
            "workflow": {"workflow_id": "wf-1", "title": "Train & eval", "status": "completed", "total": 3, "duration_seconds": 19},
            "results": [
                {"job_id": "job-1", "run_id": "run-1", "key": "train", "status": "completed", "exit_code": 0},
                {"job_id": "job-2", "run_id": "run-2", "key": "pull", "status": "completed", "exit_code": 0},
                {"job_id": "job-3", "run_id": "run-3", "key": "eval", "status": "completed", "exit_code": 0}
            ]
        });
        let wf_ok_text = notification_prompt(&wf_ok);
        assert!(wf_ok_text.contains("Workflow wf-1 (Train & eval): completed (3/3 exit 0, 19s)."));
        assert!(wf_ok_text.contains(
            "Exit status is sufficient unless specific output was requested; do not read logs."
        ));

        let wf_fail = json!({
            "event_id": "evt-wf-fail",
            "delivery_id": "del-wf-fail",
            "job_id": "job-3",
            "run_id": "run-3",
            "kind": "cancelled",
            "workflow": {"workflow_id": "wf-2", "title": "Deploy", "status": "failed", "total": 3, "duration_seconds": 8},
            "results": [
                {"job_id": "job-1", "run_id": "run-1", "key": "build", "status": "completed", "exit_code": 0},
                {"job_id": "job-2", "run_id": "run-2", "key": "test", "status": "failed", "exit_code": 2},
                {"job_id": "job-3", "run_id": "run-3", "key": "ship", "status": "cancelled", "deps_state": "skipped"}
            ]
        });
        let wf_fail_text = notification_prompt(&wf_fail);
        assert!(
            wf_fail_text.contains(
                "Workflow wf-2 (Deploy): failed (1/3 completed, 1 failed, 1 skipped, 8s)."
            )
        );
        assert!(wf_fail_text.contains("Failed: job job-2 [test] failed, exit 2."));
        assert!(wf_fail_text.contains("on the failed job only."));
    }
}
