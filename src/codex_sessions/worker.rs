//! Event-driven discovery, shared account quota monitoring and ownership-routed
//! resume scheduling. Detection and execution are separate: the scheduler only
//! submits after a fenced preflight, and unknown outcomes are reconciled from
//! events/history instead of being resubmitted.
use super::{Observed, QuotaView, SessionState, client::Client, store};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{collections::HashMap, path::Path, time::Duration};
use tokio::sync::watch;

const SCAN_INTERVAL: i64 = 60_000;
const TICK_INTERVAL: i64 = 5_000;
const QUOTA_OK_INTERVAL: i64 = 300_000;
const VERIFY_DEADLINE: i64 = 120_000;

struct Runtime {
    /// Live interrupt evidence: thread -> turn id observed interrupted.
    interrupts: HashMap<String, String>,
    last_quota: Option<QuotaView>,
    quota_backoff: i64,
    next_scan: i64,
    next_quota: i64,
    next_tick: i64,
    verify_deadline: HashMap<String, i64>,
}

pub async fn run(store: crate::storage::Store, mut stopped: watch::Receiver<bool>) {
    let mut backoff = 1u64;
    loop {
        if *stopped.borrow() {
            return;
        }
        match session_loop(&store, &mut stopped).await {
            Ok(()) => return,
            Err(error) => {
                let detail = format!("{error:#}");
                let bounded: String = detail.chars().take(256).collect();
                let now = crate::core::now();
                let _ = store
                    .call(move |db| store::set_connection(db, "disconnected", &bounded, now))
                    .await;
                tracing::warn!(error = %detail, "Codex session manager reconnecting");
                tokio::select! {
                    _ = stopped.changed() => return,
                    _ = tokio::time::sleep(Duration::from_secs(backoff)) => {}
                }
                backoff = (backoff * 2).min(60);
            }
        }
    }
}

async fn session_loop(
    store: &crate::storage::Store,
    stopped: &mut watch::Receiver<bool>,
) -> Result<()> {
    let executable = super::client::resolve_executable().context(
        "no Codex executable found; install codex on PATH or set CODEX_APP_RUNTIME_CLI_PATH",
    )?;
    let mut client = tokio::select! {
        _ = stopped.changed() => return Ok(()),
        connected = Client::connect(&executable) => connected?,
    };
    let agent = client.user_agent.clone();
    let now = crate::core::now();
    store
        .call(move |db| {
            store::ensure_settings(db, now)?;
            store::reconcile_boot(db, now)?;
            store::set_connection(db, "connected", &agent, now)
        })
        .await?;
    let mut rt = Runtime {
        interrupts: HashMap::new(),
        last_quota: None,
        quota_backoff: 30_000,
        next_scan: 0,
        next_quota: 0,
        next_tick: 0,
        verify_deadline: HashMap::new(),
    };
    loop {
        if *stopped.borrow_and_update() {
            client.close().await;
            return Ok(());
        }
        let now = crate::core::now();
        if now >= rt.next_scan {
            scan(store, &client, &mut rt).await?;
            rt.next_scan = crate::core::now() + SCAN_INTERVAL;
        }
        if now >= rt.next_quota {
            refresh_quota(store, &client, &mut rt).await;
        }
        if now >= rt.next_tick {
            scheduler_tick(store, &client, &mut rt).await?;
            rt.next_tick = crate::core::now() + TICK_INTERVAL;
        }
        let deadline = rt.next_scan.min(rt.next_quota).min(rt.next_tick);
        let wait = Duration::from_millis((deadline - crate::core::now()).max(0) as u64);
        tokio::select! {
            _ = stopped.changed() => {
                client.close().await;
                return Ok(());
            }
            _ = store.codex_refresh.notified() => {
                rt.next_scan = 0;
                rt.next_quota = 0;
                rt.next_tick = 0;
            }
            note = client.notifications.recv() => match note {
                None => bail!("Codex app-server disconnected"),
                Some(value) => {
                    if let Err(error) = handle_notification(store, &client, &mut rt, &value).await {
                        tracing::debug!(error = %error, "Codex notification handling skipped");
                    }
                }
            },
            _ = tokio::time::sleep(wait) => {}
        }
    }
}

async fn scan(store: &crate::storage::Store, client: &Client, rt: &mut Runtime) -> Result<()> {
    let mut cursor: Option<String> = None;
    for _ in 0..3 {
        let response = client
            .rpc(
                "thread/list",
                json!({"limit":100,"sortKey":"updated_at","sortDirection":"desc","cursor":cursor}),
                Duration::from_secs(20),
            )
            .await?;
        for thread in response["data"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            if super::is_excluded(thread) {
                continue;
            }
            if let Err(error) = observe(store, client, rt, thread).await {
                tracing::debug!(error = %error, "Codex session observation skipped");
            }
        }
        cursor = response["nextCursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    Ok(())
}

/// Enrich a thread summary with its last turn and native goal, classify it and
/// persist the registry row. Desktop-held threads report empty turns through a
/// foreign app-server, so turn/goal enrichment is required for correct state.
async fn observe(
    store: &crate::storage::Store,
    client: &Client,
    rt: &mut Runtime,
    thread: &Value,
) -> Result<Observed> {
    let thread_id = thread["id"]
        .as_str()
        .context("thread without id")?
        .to_owned();
    crate::core::validate_id(&thread_id)?;
    let mut full = thread.clone();
    if full["turns"]
        .as_array()
        .is_none_or(|turns| turns.is_empty())
    {
        let turns = client
            .rpc(
                "thread/turns/list",
                json!({"threadId":thread_id,"limit":1,"sortDirection":"desc"}),
                Duration::from_secs(10),
            )
            .await?;
        full["turns"] = turns["data"].clone();
    }
    let goal_value = client
        .rpc(
            "thread/goal/get",
            json!({"threadId":thread_id}),
            Duration::from_secs(10),
        )
        .await?;
    let goal = if goal_value["goal"].is_null() {
        None
    } else {
        Some(goal_value["goal"].clone())
    };
    let last_turn_id = full["turns"]
        .as_array()
        .and_then(|turns| turns.last())
        .and_then(|turn| turn["id"].as_str())
        .map(str::to_owned);
    let observed = Observed {
        thread_id: thread_id.clone(),
        session_id: thread["sessionId"].as_str().unwrap_or("").into(),
        name: thread["name"].as_str().unwrap_or("").into(),
        cwd: thread["cwd"].as_str().unwrap_or("").into(),
        originator: thread["originator"].as_str().unwrap_or("").into(),
        source: thread["source"]
            .as_str()
            .or_else(|| thread["threadSource"].as_str())
            .unwrap_or("unknown")
            .into(),
        created_at: thread["createdAt"]
            .as_i64()
            .map(super::wire_millis)
            .unwrap_or(0),
        updated_at: thread["updatedAt"]
            .as_i64()
            .map(super::wire_millis)
            .unwrap_or(0),
        thread: full,
        goal,
        observed_interrupt: last_turn_id
            .as_deref()
            .is_some_and(|turn| rt.interrupts.get(&thread_id).map(String::as_str) == Some(turn)),
    };
    let (state, basis, kind) = super::classify(&observed);
    let row = observed.summary(state, &basis, kind.as_deref());
    let interruption = super::interruption_id(&observed);
    let account = rt.last_quota.as_ref().and_then(|q| q.account_id.clone());
    let earliest = rt.last_quota.as_ref().and_then(|q| q.earliest_reset_at);
    let mode = observed.mode();
    let cwd = observed.cwd.clone();
    let interrupted_at = observed.goal_updated_at().unwrap_or(observed.updated_at);
    let now = crate::core::now();
    store
        .call(move |db| {
            let enabled = store::upsert(db, &row, now)?;
            if state == SessionState::UsageLimited && enabled {
                store::enqueue(
                    db,
                    store::NewTask {
                        thread_id: &thread_id,
                        interruption_id: &interruption,
                        mode,
                        account_id: account.as_deref(),
                        cwd: &cwd,
                        interrupted_at,
                        earliest_resume_at: earliest,
                    },
                    now,
                )?;
            }
            Ok(())
        })
        .await?;
    Ok(observed)
}

async fn refresh_thread(
    store: &crate::storage::Store,
    client: &Client,
    rt: &mut Runtime,
    thread_id: &str,
) -> Result<Observed> {
    let response = client
        .rpc(
            "thread/read",
            json!({"threadId":thread_id,"includeTurns":true}),
            Duration::from_secs(15),
        )
        .await?;
    let thread = response["thread"].clone();
    ensure!(
        thread["id"].as_str() == Some(thread_id),
        "thread/read returned a different thread"
    );
    observe(store, client, rt, &thread).await
}

async fn handle_notification(
    store: &crate::storage::Store,
    client: &Client,
    rt: &mut Runtime,
    note: &Value,
) -> Result<()> {
    let params = &note["params"];
    match note["method"].as_str().unwrap_or("") {
        "account/rateLimits/updated" | "account/updated" => rt.next_quota = 0,
        "thread/deleted" | "thread/archived" => {
            if let Some(id) = params["threadId"].as_str() {
                let id = id.to_owned();
                let now = crate::core::now();
                store
                    .call(move |db| store::delete_session(db, &id, now))
                    .await?;
            }
        }
        "turn/completed" => {
            let turn = &params["turn"];
            if let (Some(id), Some(turn_id)) = (params["threadId"].as_str(), turn["id"].as_str())
                && turn["status"].as_str() == Some("interrupted")
            {
                rt.interrupts.insert(id.into(), turn_id.into());
            }
            if let Some(id) = params["threadId"].as_str() {
                refresh_thread(store, client, rt, id).await?;
            }
            rt.next_tick = 0;
        }
        "thread/status/changed"
        | "thread/started"
        | "turn/started"
        | "thread/goal/updated"
        | "thread/name/updated"
        | "thread/goal/cleared" => {
            if let Some(id) = params["threadId"].as_str() {
                refresh_thread(store, client, rt, id).await?;
            }
            rt.next_tick = 0;
        }
        _ => {}
    }
    Ok(())
}

/// One shared quota query per account; never per-session and never via inference.
async fn refresh_quota(store: &crate::storage::Store, client: &Client, rt: &mut Runtime) {
    let now = crate::core::now();
    match client
        .rpc(
            "account/rateLimits/read",
            json!({"excludeResetCreditDetails":true,"supportsLunaReserve":false}),
            Duration::from_secs(15),
        )
        .await
    {
        Ok(response) => {
            let view = super::parse_quota(&response);
            let account_changed = rt
                .last_quota
                .as_ref()
                .and_then(|q| q.account_id.as_deref())
                .zip(view.account_id.as_deref())
                .is_some_and(|(old, new)| old != new);
            let (status, detail) = if account_changed {
                (
                    "account_changed",
                    "account changed; waiting tasks keep their recorded account",
                )
            } else {
                ("ok", "")
            };
            let saved = view.clone();
            let _ = store
                .call(move |db| store::save_quota(db, &saved, status, detail, now))
                .await;
            rt.quota_backoff = 30_000;
            rt.next_quota = now
                + if view.available {
                    QUOTA_OK_INTERVAL
                } else {
                    view.earliest_reset_at
                        .map(|at| (at - now + 5_000).clamp(30_000, 3_600_000))
                        .unwrap_or(60_000)
                };
            rt.last_quota = Some(view);
        }
        Err(error) => {
            let detail: String = format!("{error:#}").chars().take(256).collect();
            if let Some(view) = rt.last_quota.clone() {
                let _ = store
                    .call(move |db| store::save_quota(db, &view, "error", &detail, now))
                    .await;
            }
            rt.next_quota = now + rt.quota_backoff;
            rt.quota_backoff = (rt.quota_backoff * 2).min(300_000);
        }
    }
}

async fn scheduler_tick(
    store: &crate::storage::Store,
    client: &Client,
    rt: &mut Runtime,
) -> Result<()> {
    let verifying = store.read(|db| store::verifying(db)).await?;
    for task in verifying {
        reconcile(store, client, rt, &task).await;
    }
    let Some(quota) = rt.last_quota.clone() else {
        return Ok(());
    };
    if !quota.available {
        return Ok(());
    }
    let now = crate::core::now();
    let (concurrency, due) = store
        .read(move |db| Ok((store::resume_concurrency(db)?, store::due(db, now, 16)?)))
        .await?;
    for task in due {
        let account = task.account_id.clone();
        let thread = task.thread_id.clone();
        let (inflight, thread_busy) = store
            .read(move |db| {
                Ok((
                    store::inflight(db, account.as_deref())?,
                    store::thread_inflight(db, &thread)?,
                ))
            })
            .await?;
        if inflight >= concurrency || thread_busy > 0 {
            continue;
        }
        execute(store, client, rt, &task, &quota).await;
    }
    Ok(())
}

fn unknown_outcome(error: &anyhow::Error) -> bool {
    let text = format!("{error:#}");
    text.contains("outcome unknown") || text.contains("deadline exceeded")
}

async fn transition(
    store: &crate::storage::Store,
    task: &store::TaskRow,
    expected: &[&str],
    to: &str,
    detail: &str,
    resume_turn_id: Option<&str>,
) -> bool {
    let id = task.id.clone();
    let expected: Vec<String> = expected.iter().map(|s| (*s).to_owned()).collect();
    let to = to.to_owned();
    let detail = detail.chars().take(512).collect::<String>();
    let turn = resume_turn_id.map(str::to_owned);
    let now = crate::core::now();
    store
        .call(move |db| {
            let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
            store::transition(db, &id, &expected, &to, &detail, turn.as_deref(), now)
        })
        .await
        .unwrap_or(false)
}

async fn record(
    store: &crate::storage::Store,
    task: &store::TaskRow,
    action: &str,
    outcome: &str,
    evidence: &str,
) {
    let id = task.id.clone();
    let action = action.to_owned();
    let outcome = outcome.to_owned();
    let evidence = evidence.chars().take(512).collect::<String>();
    let now = crate::core::now();
    let _ = store
        .call(move |db| store::attempt(db, &id, &action, &outcome, &evidence, now))
        .await;
}

async fn back_to_waiting(
    store: &crate::storage::Store,
    task: &store::TaskRow,
    detail: &str,
    earliest: Option<i64>,
) {
    let id = task.id.clone();
    let bounded = detail.chars().take(512).collect::<String>();
    let evidence = bounded.clone();
    let now = crate::core::now();
    let _ = store
        .call(move |db| {
            store::transition(db, &id, &["submitting"], "waiting", &bounded, None, now)?;
            db.execute(
                "UPDATE codex_resume_tasks SET earliest_resume_at=?2 WHERE id=?1",
                rusqlite::params![id, earliest],
            )?;
            Ok(())
        })
        .await;
    record(store, task, "preflight", "deferred", &evidence).await;
}

async fn execute(
    store: &crate::storage::Store,
    client: &Client,
    rt: &mut Runtime,
    task: &store::TaskRow,
    quota: &QuotaView,
) {
    let now = crate::core::now();
    if !transition(store, task, &["waiting"], "submitting", "preflight", None).await {
        return;
    }
    let observed = match refresh_thread(store, client, rt, &task.thread_id).await {
        Ok(observed) => observed,
        Err(error) => {
            back_to_waiting(
                store,
                task,
                &format!("preflight read failed: {error:#}"),
                Some(now + 60_000),
            )
            .await;
            return;
        }
    };
    let (state, _, _) = super::classify(&observed);
    if state != SessionState::UsageLimited {
        transition(
            store,
            task,
            &["submitting"],
            "cancelled",
            "session left the usage-limited state before resume",
            None,
        )
        .await;
        return;
    }
    if super::interruption_id(&observed) != task.interruption_id {
        transition(
            store,
            task,
            &["submitting"],
            "cancelled",
            "interruption identity changed before resume",
            None,
        )
        .await;
        return;
    }
    let thread = task.thread_id.clone();
    let enabled = store
        .read(move |db| store::session_policy(db, &thread))
        .await
        .unwrap_or(None);
    if enabled != Some(true) {
        transition(
            store,
            task,
            &["submitting"],
            "cancelled",
            "auto resume disabled before submission",
            None,
        )
        .await;
        return;
    }
    if observed.cwd != task.cwd {
        transition(
            store,
            task,
            &["submitting"],
            "cancelled",
            "workspace changed before resume",
            None,
        )
        .await;
        return;
    }
    if let (Some(recorded), Some(current)) =
        (task.account_id.as_deref(), quota.account_id.as_deref())
        && recorded != current
    {
        back_to_waiting(
            store,
            task,
            "account changed; waiting for the recorded account",
            Some(now + 300_000),
        )
        .await;
        return;
    }
    if !super::resume_window_open(task.earliest_resume_at, quota, now) {
        back_to_waiting(
            store,
            task,
            "quota not yet verified available",
            quota.earliest_reset_at,
        )
        .await;
        return;
    }
    record(
        store,
        task,
        "preflight",
        "passed",
        &format!("state={}", state.as_str()),
    )
    .await;
    if task.mode == "goal" {
        execute_goal(store, client, rt, task).await;
    } else {
        execute_normal(store, client, rt, task).await;
    }
}

/// Native goal lifecycle restore: status-only `thread/goal/set` through the
/// app-server write path. Objective, budget and usage are never sent. Success
/// additionally requires observed executor wake, verified in `reconcile`.
async fn execute_goal(
    store: &crate::storage::Store,
    client: &Client,
    rt: &mut Runtime,
    task: &store::TaskRow,
) {
    let now = crate::core::now();
    let result = client
        .rpc(
            "thread/goal/set",
            json!({"threadId":task.thread_id,"status":"active","origin":"automatic"}),
            Duration::from_secs(10),
        )
        .await;
    match result {
        Ok(value) => {
            let status = value["goal"]["status"].as_str().unwrap_or("unknown");
            transition(
                store,
                task,
                &["submitting"],
                "verifying",
                "goal restored; verifying executor wake",
                None,
            )
            .await;
            rt.verify_deadline
                .insert(task.id.clone(), now + VERIFY_DEADLINE);
            record(
                store,
                task,
                "goal_set",
                "accepted",
                &format!("goal status {status}"),
            )
            .await;
        }
        Err(error) if unknown_outcome(&error) => {
            transition(
                store,
                task,
                &["submitting"],
                "verifying",
                "goal set outcome unknown; reconciling without replay",
                None,
            )
            .await;
            rt.verify_deadline
                .insert(task.id.clone(), now + VERIFY_DEADLINE);
            record(store, task, "goal_set", "unknown", &format!("{error:#}")).await;
        }
        Err(error) => {
            back_to_waiting(
                store,
                task,
                &format!("goal restore rejected: {error:#}"),
                Some(now + 120_000),
            )
            .await;
        }
    }
}

enum DesktopProbe {
    Owner,
    NotOwner,
    Unreachable,
    Absent,
}

fn desktop_socket(codex_home: &Path) -> Option<std::path::PathBuf> {
    if cfg!(windows) {
        // The Windows Desktop IPC endpoint is not yet verified; the app-server
        // route remains available and writer locks prevent competing writers.
        return None;
    }
    let path = codex_home.join("ipc").join("ipc.sock");
    path.exists().then_some(path)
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

/// Experimental Desktop ownership probe through the IpcRouter tools envelope.
/// The target thread doubles as the caller context; a rejection that names an
/// unknown thread means Desktop does not hold it.
async fn desktop_probe(codex_home: &Path, thread_id: &str) -> DesktopProbe {
    let Some(path) = desktop_socket(codex_home) else {
        return DesktopProbe::Absent;
    };
    let outcome = tokio::time::timeout(Duration::from_secs(3), async {
        let mut stream = crate::platform::connect_host(&path).await?;
        let tools = desktop_rpc(&mut stream, 1, "tools/list", json!({"threadStartKind":"all"})).await?;
        let list = tools["tools"]
            .as_array()
            .or_else(|| tools["toolsList"].as_array())
            .context("malformed Desktop tools catalog")?;
        ensure!(
            list.iter().any(|t| t["name"] == "read_thread" || t["name"] == "codex_app/read_thread"),
            "Desktop does not advertise read_thread"
        );
        let call_id = crate::core::id();
        let result = desktop_rpc(
            &mut stream,
            2,
            "tools/call",
            json!({"callerSource":"codex","namespace":"codex_app","tool":"read_thread","threadId":thread_id,"callId":call_id,"turnId":call_id,"arguments":{"threadId":thread_id,"turnLimit":1,"includeOutputs":false,"maxOutputCharsPerItem":0}}),
        )
        .await?;
        Ok::<bool, anyhow::Error>(result["success"].as_bool() == Some(true))
    })
    .await;
    match outcome {
        Ok(Ok(true)) => DesktopProbe::Owner,
        Ok(Ok(false)) => DesktopProbe::NotOwner,
        Ok(Err(error)) => {
            let text = format!("{error:#}").to_lowercase();
            if text.contains("not found")
                || text.contains("unknown thread")
                || text.contains("no thread")
            {
                DesktopProbe::NotOwner
            } else {
                DesktopProbe::Unreachable
            }
        }
        Err(_) => DesktopProbe::Unreachable,
    }
}

async fn desktop_send(codex_home: &Path, thread_id: &str) -> Result<()> {
    let path = desktop_socket(codex_home).context("Desktop socket disappeared")?;
    tokio::time::timeout(Duration::from_secs(3), async {
        let mut stream = crate::platform::connect_host(&path).await?;
        let call_id = crate::core::id();
        let result = desktop_rpc(
            &mut stream,
            1,
            "tools/call",
            json!({"callerSource":"codex","namespace":"codex_app","tool":"send_message_to_thread","threadId":thread_id,"callId":call_id,"turnId":call_id,"arguments":{"threadId":thread_id,"prompt":super::CONTINUE_INSTRUCTION}}),
        )
        .await?;
        ensure!(result["success"].as_bool() == Some(true), "Desktop did not acknowledge the continue message");
        Ok(())
    })
    .await
    .map_err(|_| anyhow::anyhow!("Desktop send deadline exceeded; outcome unknown"))?
}

/// Normal session resume routed by ownership. Desktop-held threads use the
/// IpcRouter continue message; unowned threads use official thread/resume plus
/// turn/start on our own app-server. Writer locks are never forced.
async fn execute_normal(
    store: &crate::storage::Store,
    client: &Client,
    rt: &mut Runtime,
    task: &store::TaskRow,
) {
    let now = crate::core::now();
    match desktop_probe(&client.codex_home, &task.thread_id).await {
        DesktopProbe::Owner => match desktop_send(&client.codex_home, &task.thread_id).await {
            Ok(()) => {
                transition(
                    store,
                    task,
                    &["submitting"],
                    "verifying",
                    "Desktop accepted the continue message; verifying a new turn",
                    None,
                )
                .await;
                rt.verify_deadline
                    .insert(task.id.clone(), now + VERIFY_DEADLINE);
                record(
                    store,
                    task,
                    "desktop_send",
                    "accepted",
                    "continue message acknowledged",
                )
                .await;
            }
            Err(error) if unknown_outcome(&error) => {
                transition(
                    store,
                    task,
                    &["submitting"],
                    "verifying",
                    "Desktop send outcome unknown; reconciling without replay",
                    None,
                )
                .await;
                rt.verify_deadline
                    .insert(task.id.clone(), now + VERIFY_DEADLINE);
                record(
                    store,
                    task,
                    "desktop_send",
                    "unknown",
                    &format!("{error:#}"),
                )
                .await;
            }
            Err(error) => {
                back_to_waiting(
                    store,
                    task,
                    &format!("Desktop continue rejected: {error:#}"),
                    Some(now + 120_000),
                )
                .await;
            }
        },
        DesktopProbe::NotOwner | DesktopProbe::Absent => {
            match client
                .rpc("thread/resume", json!({"threadId":task.thread_id}), Duration::from_secs(15))
                .await
            {
                Ok(_) => {
                    match client
                        .rpc(
                            "turn/start",
                            json!({"threadId":task.thread_id,"input":[{"type":"text","text":super::CONTINUE_INSTRUCTION}]}),
                            Duration::from_secs(15),
                        )
                        .await
                    {
                        Ok(response) => {
                            let turn_id = response["turn"]["id"].as_str().map(str::to_owned);
                            transition(store, task, &["submitting"], "verifying", "continue turn started; verifying execution", turn_id.as_deref()).await;
                            rt.verify_deadline.insert(task.id.clone(), now + VERIFY_DEADLINE);
                            record(store, task, "turn_start", "accepted", turn_id.as_deref().unwrap_or("turn id unavailable")).await;
                        }
                        Err(error) if unknown_outcome(&error) => {
                            transition(store, task, &["submitting"], "verifying", "turn start outcome unknown; reconciling without replay", None).await;
                            rt.verify_deadline.insert(task.id.clone(), now + VERIFY_DEADLINE);
                            record(store, task, "turn_start", "unknown", &format!("{error:#}")).await;
                        }
                        Err(error) => {
                            back_to_waiting(store, task, &format!("turn start rejected: {error:#}"), Some(now + 120_000)).await;
                        }
                    }
                }
                Err(error) if unknown_outcome(&error) => {
                    transition(store, task, &["submitting"], "verifying", "resume outcome unknown; reconciling without replay", None).await;
                    rt.verify_deadline.insert(task.id.clone(), now + VERIFY_DEADLINE);
                    record(store, task, "thread_resume", "unknown", &format!("{error:#}")).await;
                }
                Err(error) => {
                    back_to_waiting(store, task, &format!("blocked: {error:#}"), Some(now + 120_000)).await;
                }
            }
        }
        DesktopProbe::Unreachable => {
            back_to_waiting(
                store,
                task,
                "Desktop owner unreachable; keeping wait without a competing writer",
                Some(now + 120_000),
            )
            .await;
        }
    }
}

async fn mark_succeeded(
    store: &crate::storage::Store,
    task: &store::TaskRow,
    rt: &mut Runtime,
    detail: &str,
    turn: Option<&str>,
) {
    transition(store, task, &["verifying"], "succeeded", detail, turn).await;
    record(store, task, "verify", "succeeded", detail).await;
    rt.verify_deadline.remove(&task.id);
}

fn interrupted_turn(task: &store::TaskRow) -> Option<&str> {
    task.interruption_id.split(":turn:").nth(1)
}

/// Reconcile a submitted or unknown-outcome resume from observed state. A new
/// turn in the original thread is the success evidence; goals additionally need
/// their native lifecycle active with executor activity.
async fn reconcile(
    store: &crate::storage::Store,
    client: &Client,
    rt: &mut Runtime,
    task: &store::TaskRow,
) {
    let now = crate::core::now();
    let deadline = *rt
        .verify_deadline
        .entry(task.id.clone())
        .or_insert(now + VERIFY_DEADLINE);
    let observed = match refresh_thread(store, client, rt, &task.thread_id).await {
        Ok(observed) => observed,
        Err(_) => {
            if now >= deadline {
                transition(
                    store,
                    task,
                    &["verifying"],
                    "attention",
                    "verification failed; inspect the session before an explicit retry",
                    None,
                )
                .await;
                rt.verify_deadline.remove(&task.id);
            }
            return;
        }
    };
    let (state, _, _) = super::classify(&observed);
    let last_turn = observed.last_turn_id();
    let new_turn = last_turn.is_some() && last_turn.as_deref() != interrupted_turn(task);
    let current_interruption = super::interruption_id(&observed);
    if task.mode == "goal" {
        let goal_status = observed
            .goal
            .as_ref()
            .and_then(|g| g["status"].as_str())
            .unwrap_or("");
        let woke = new_turn || state == SessionState::Running;
        if matches!(goal_status, "active" | "complete") && woke {
            mark_succeeded(
                store,
                task,
                rt,
                "native goal lifecycle resumed and executor activity observed",
                last_turn.as_deref(),
            )
            .await;
        } else if state == SessionState::UsageLimited
            && current_interruption != task.interruption_id
        {
            transition(
                store,
                task,
                &["verifying"],
                "superseded",
                "a newer usage interruption was recorded",
                None,
            )
            .await;
            rt.verify_deadline.remove(&task.id);
        } else if now >= deadline {
            transition(
                store,
                task,
                &["verifying"],
                "attention",
                "goal state changed but no executor wake observed; manual review required",
                None,
            )
            .await;
            record(store, task, "verify", "attention", "no executor wake").await;
            rt.verify_deadline.remove(&task.id);
        }
    } else if new_turn {
        mark_succeeded(
            store,
            task,
            rt,
            "a new turn was observed in the original thread",
            last_turn.as_deref(),
        )
        .await;
    } else if current_interruption != task.interruption_id {
        if matches!(state, SessionState::Running | SessionState::Completed) {
            mark_succeeded(
                store,
                task,
                rt,
                "session progressed after the resume request",
                last_turn.as_deref(),
            )
            .await;
        } else {
            transition(
                store,
                task,
                &["verifying"],
                "superseded",
                "interruption identity changed during verification",
                None,
            )
            .await;
            rt.verify_deadline.remove(&task.id);
        }
    } else if now >= deadline {
        transition(
            store,
            task,
            &["verifying"],
            "attention",
            "no new turn after the resume request; explicit retry required",
            None,
        )
        .await;
        record(store, task, "verify", "attention", "no new turn").await;
        rt.verify_deadline.remove(&task.id);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// Simulated app-server peer: answers the verified protocol methods from
    /// mutable state and records every write call for assertions.
    struct Fake {
        thread: Value,
        goal: Option<Value>,
        quota: Result<Value, String>,
        hang_turn_start: bool,
        calls: Vec<(String, Value)>,
    }

    fn usage_thread(id: &str) -> Value {
        json!({
            "id": id, "sessionId": "s", "name": "task", "cwd": "/w",
            "originator": "Codex Desktop", "source": "vscode",
            "createdAt": 1_795_939_730_i64, "updatedAt": 1_796_111_954_i64,
            "status": {"type": "notLoaded"},
            "turns": [{"id": "turn-old", "status": "failed",
                "error": {"codexErrorInfo": "usageLimitExceeded"}}],
        })
    }

    fn quota_response(account: &str, exhausted: bool, reset_secs: i64) -> Value {
        json!({
            "accountId": account,
            "ordinaryUsageAllowed": !exhausted,
            "rateLimits": {
                "limitId": "default",
                "rateLimitReachedType": if exhausted { json!("primary") } else { Value::Null },
                "primary": {"usedPercent": if exhausted { 100 } else { 10 },
                    "resetsAt": reset_secs, "windowDurationMins": 300},
                "secondary": {"usedPercent": if exhausted { 100 } else { 20 },
                    "resetsAt": reset_secs + 3600, "windowDurationMins": 10080},
            },
        })
    }

    async fn fake_server(stream: tokio::io::DuplexStream, fake: Arc<Mutex<Fake>>) {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let (read, mut write) = tokio::io::split(stream);
        let mut lines = BufReader::new(read).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(request) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let method = request["method"].as_str().unwrap_or("").to_owned();
            let params = request["params"].clone();
            let id = request["id"].clone();
            let result = {
                let mut f = fake.lock().unwrap();
                match method.as_str() {
                    "thread/list" => {
                        let mut summary = f.thread.clone();
                        summary["turns"] = json!([]);
                        Ok(json!({"data": [summary], "nextCursor": Value::Null}))
                    }
                    "thread/turns/list" => Ok(json!({"data": f.thread["turns"]})),
                    "thread/goal/get" => Ok(json!({"goal": f.goal.clone().unwrap_or(Value::Null)})),
                    "thread/read" => Ok(json!({"thread": f.thread.clone()})),
                    "account/rateLimits/read" => f.quota.clone(),
                    "thread/resume" | "turn/start" | "thread/goal/set" => {
                        f.calls.push((method.clone(), params.clone()));
                        match method.as_str() {
                            "turn/start" => {
                                if f.hang_turn_start {
                                    continue;
                                }
                                Ok(json!({"turn": {"id": "turn-new"}}))
                            }
                            "thread/goal/set" => Ok(json!({"goal": {"status": "active"}})),
                            _ => Ok(json!({})),
                        }
                    }
                    _ => Ok(json!({})),
                }
            };
            let frame = match result {
                Ok(value) => json!({"id": id, "result": value}),
                Err(message) => json!({"id": id, "error": {"message": message}}),
            };
            let mut bytes = serde_json::to_vec(&frame).unwrap();
            bytes.push(b'\n');
            if write.write_all(&bytes).await.is_err() {
                return;
            }
        }
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        store: crate::storage::Store,
        client: Client,
        fake: Arc<Mutex<Fake>>,
        rt: Runtime,
    }

    async fn fixture(thread: Value, goal: Option<Value>) -> Fixture {
        crate::platform::initialize();
        let root = std::path::Path::new(
            &std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo test workspace"),
        )
        .join(".tmp/codex-worker");
        std::fs::create_dir_all(&root).unwrap();
        let dir = tempfile::tempdir_in(root).unwrap();
        let config = crate::config::Config::new(Some(dir.path().join("state"))).unwrap();
        config.prepare().unwrap();
        let store = crate::storage::Store::new(config);
        store.init().await.unwrap();
        let codex_home = dir.path().join("codex-home");
        std::fs::create_dir_all(&codex_home).unwrap();
        let fake = Arc::new(Mutex::new(Fake {
            thread,
            goal,
            quota: Ok(quota_response(
                "acct",
                true,
                crate::core::now() / 1000 + 3600,
            )),
            hang_turn_start: false,
            calls: Vec::new(),
        }));
        let (client_end, server_end) = tokio::io::duplex(1_048_576);
        tokio::spawn(fake_server(server_end, fake.clone()));
        let client = Client::simulated(client_end, codex_home).await;
        store
            .call(move |db| {
                // Install and default recorded before the fixture thread's
                // createdAt so it inherits the enabled default rather than the
                // historical-session default.
                store::ensure_settings(db, 0)?;
                store::set_default(db, true, 1)
            })
            .await
            .unwrap();
        let rt = Runtime {
            interrupts: HashMap::new(),
            last_quota: None,
            quota_backoff: 30_000,
            next_scan: 0,
            next_quota: 0,
            next_tick: 0,
            verify_deadline: HashMap::new(),
        };
        Fixture {
            _dir: dir,
            store,
            client,
            fake,
            rt,
        }
    }

    impl Fixture {
        async fn observe(&mut self) -> Observed {
            let summary = self.fake.lock().unwrap().thread.clone();
            observe(&self.store, &self.client, &mut self.rt, &summary)
                .await
                .unwrap()
        }
        async fn latest(&self) -> store::TaskRow {
            let thread = self.fake.lock().unwrap().thread["id"]
                .as_str()
                .unwrap()
                .to_owned();
            self.store
                .read(move |db| store::latest_task(db, &thread))
                .await
                .unwrap()
                .expect("resume task")
        }
        fn writes(&self, method: &str) -> Vec<Value> {
            self.fake
                .lock()
                .unwrap()
                .calls
                .iter()
                .filter(|(m, _)| m == method)
                .map(|(_, p)| p.clone())
                .collect()
        }
        fn set_quota(&mut self, account: &str, exhausted: bool) {
            let reset = crate::core::now() / 1000 + if exhausted { 3600 } else { -3600 };
            let response = quota_response(account, exhausted, reset);
            self.fake.lock().unwrap().quota = Ok(response.clone());
            self.rt.last_quota = Some(super::super::parse_quota(&response));
        }
    }

    #[tokio::test]
    async fn usage_limited_discovery_enqueues_and_quota_gates_until_reset_and_new_turn() {
        let mut f = fixture(usage_thread("11111111-1111-7111-8111-111111111111"), None).await;
        f.set_quota("acct", true);
        f.observe().await;
        let task = f.latest().await;
        assert_eq!(task.status, "waiting");
        assert_eq!(
            task.interruption_id,
            "11111111-1111-7111-8111-111111111111:turn:turn-old"
        );
        assert_eq!(task.mode, "normal");
        // Exhausted quota: nothing submits even after the recorded reset time.
        f.store
            .call(|db| {
                db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
                Ok(())
            })
            .await
            .unwrap();
        scheduler_tick(&f.store, &f.client, &mut f.rt)
            .await
            .unwrap();
        assert_eq!(f.latest().await.status, "waiting");
        assert!(f.writes("turn/start").is_empty());
        // Quota recovered but the interruption's own reset time is still ahead.
        f.set_quota("acct", false);
        let future = crate::core::now() + 3_600_000;
        f.store
            .call(move |db| {
                db.execute(
                    "UPDATE codex_resume_tasks SET earliest_resume_at=?1",
                    [future],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        scheduler_tick(&f.store, &f.client, &mut f.rt)
            .await
            .unwrap();
        assert_eq!(f.latest().await.status, "waiting");
        assert!(f.writes("turn/start").is_empty());
        // Both gates open: official resume plus a continue turn in the same thread.
        f.store
            .call(|db| {
                db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
                Ok(())
            })
            .await
            .unwrap();
        scheduler_tick(&f.store, &f.client, &mut f.rt)
            .await
            .unwrap();
        let task = f.latest().await;
        assert_eq!(task.status, "verifying");
        assert_eq!(task.resume_turn_id.as_deref(), Some("turn-new"));
        let starts = f.writes("turn/start");
        assert_eq!(starts.len(), 1);
        assert_eq!(
            starts[0]["threadId"],
            "11111111-1111-7111-8111-111111111111"
        );
        assert_eq!(
            starts[0]["input"][0]["text"],
            super::super::CONTINUE_INSTRUCTION
        );
        assert_eq!(
            f.writes("thread/resume")[0]["threadId"],
            "11111111-1111-7111-8111-111111111111"
        );
        // Success requires an observed new turn, not the submission itself.
        scheduler_tick(&f.store, &f.client, &mut f.rt)
            .await
            .unwrap();
        assert_eq!(f.latest().await.status, "verifying");
        {
            let mut fake = f.fake.lock().unwrap();
            fake.thread["status"] = json!({"type": "active", "activeFlags": []});
            fake.thread["turns"] = json!([
                {"id": "turn-old", "status": "failed", "error": {"codexErrorInfo": "usageLimitExceeded"}},
                {"id": "turn-new", "status": "inProgress"},
            ]);
        }
        scheduler_tick(&f.store, &f.client, &mut f.rt)
            .await
            .unwrap();
        assert_eq!(f.latest().await.status, "succeeded");
        assert_eq!(f.writes("turn/start").len(), 1);
    }

    #[tokio::test]
    async fn goal_resume_restores_native_lifecycle_and_reschedules_reexhaustion() {
        let goal = json!({"status": "usageLimited", "objective": "keep", "tokenBudget": 500,
            "tokensUsed": 400, "updatedAt": 1_796_111_954_i64});
        let mut thread = usage_thread("22222222-2222-7222-8222-222222222222");
        thread["turns"] = json!([]);
        let mut f = fixture(thread, Some(goal)).await;
        f.set_quota("acct", false);
        f.observe().await;
        let task = f.latest().await;
        assert_eq!(task.mode, "goal");
        assert_eq!(
            task.interruption_id,
            "22222222-2222-7222-8222-222222222222:goal:1796111954000"
        );
        f.store
            .call(|db| {
                db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
                Ok(())
            })
            .await
            .unwrap();
        scheduler_tick(&f.store, &f.client, &mut f.rt)
            .await
            .unwrap();
        assert_eq!(f.latest().await.status, "verifying");
        let sets = f.writes("thread/goal/set");
        assert_eq!(sets.len(), 1);
        // Status-only restore: objective, budget and usage are never sent.
        assert_eq!(
            sets[0],
            json!({"threadId": "22222222-2222-7222-8222-222222222222", "status": "active", "origin": "automatic"})
        );
        assert!(f.writes("turn/start").is_empty());
        // Goal active without executor activity is not success.
        f.fake.lock().unwrap().goal =
            Some(json!({"status": "active", "updatedAt": 1_796_111_960_i64}));
        scheduler_tick(&f.store, &f.client, &mut f.rt)
            .await
            .unwrap();
        assert_eq!(f.latest().await.status, "verifying");
        // Native lifecycle active plus a new turn: verified success.
        {
            let mut fake = f.fake.lock().unwrap();
            fake.thread["status"] = json!({"type": "active", "activeFlags": []});
            fake.thread["turns"] = json!([{"id": "turn-goal", "status": "inProgress"}]);
        }
        scheduler_tick(&f.store, &f.client, &mut f.rt)
            .await
            .unwrap();
        assert_eq!(f.latest().await.status, "succeeded");
        // A later exhaustion is a new interruption with its own waiting task.
        f.fake.lock().unwrap().goal =
            Some(json!({"status": "usageLimited", "updatedAt": 1_796_200_000_i64}));
        f.set_quota("acct", true);
        f.observe().await;
        let again = f.latest().await;
        assert_eq!(again.status, "waiting");
        assert_eq!(
            again.interruption_id,
            "22222222-2222-7222-8222-222222222222:goal:1796200000000"
        );
        assert_ne!(again.id, task.id);
    }

    #[tokio::test(start_paused = true)]
    async fn unknown_turn_start_outcome_reconciles_without_resubmitting() {
        let mut f = fixture(usage_thread("11111111-1111-7111-8111-111111111111"), None).await;
        f.set_quota("acct", false);
        f.observe().await;
        f.store
            .call(|db| {
                db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
                Ok(())
            })
            .await
            .unwrap();
        f.fake.lock().unwrap().hang_turn_start = true;
        scheduler_tick(&f.store, &f.client, &mut f.rt)
            .await
            .unwrap();
        let task = f.latest().await;
        assert_eq!(task.status, "verifying");
        assert!(task.detail.contains("unknown"));
        assert_eq!(f.writes("turn/start").len(), 1);
        // Reconciliation never replays the uncertain request; once the verify
        // deadline (epoch-based) has passed without a new turn the task needs
        // explicit human retry.
        f.rt.verify_deadline
            .insert(task.id.clone(), crate::core::now() - 1);
        scheduler_tick(&f.store, &f.client, &mut f.rt)
            .await
            .unwrap();
        assert_eq!(f.latest().await.status, "attention");
        assert_eq!(f.writes("turn/start").len(), 1);
        assert_eq!(f.writes("thread/resume").len(), 1);
    }

    #[tokio::test]
    async fn account_and_workspace_changes_fence_submission() {
        let mut f = fixture(usage_thread("11111111-1111-7111-8111-111111111111"), None).await;
        f.set_quota("acct", true);
        f.observe().await;
        f.store
            .call(|db| {
                db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
                Ok(())
            })
            .await
            .unwrap();
        // A different account keeps the recorded account's task waiting.
        f.set_quota("acct-other", false);
        scheduler_tick(&f.store, &f.client, &mut f.rt)
            .await
            .unwrap();
        let task = f.latest().await;
        assert_eq!(task.status, "waiting");
        assert!(task.detail.contains("account changed"));
        assert!(f.writes("turn/start").is_empty());
        // Matching account but a moved workspace cancels instead of resuming.
        f.set_quota("acct", false);
        f.store
            .call(|db| {
                db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
                Ok(())
            })
            .await
            .unwrap();
        f.fake.lock().unwrap().thread["cwd"] = json!("/elsewhere");
        scheduler_tick(&f.store, &f.client, &mut f.rt)
            .await
            .unwrap();
        let task = f.latest().await;
        assert_eq!(task.status, "cancelled");
        assert!(task.detail.contains("workspace changed"));
        assert!(f.writes("turn/start").is_empty());
    }

    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    async fn unreachable_desktop_owner_keeps_waiting_without_a_competing_writer() {
        let mut f = fixture(usage_thread("11111111-1111-7111-8111-111111111111"), None).await;
        let ipc = f.client.codex_home.join("ipc");
        std::fs::create_dir_all(&ipc).unwrap();
        let listener = tokio::net::UnixListener::bind(ipc.join("ipc.sock")).unwrap();
        tokio::spawn(async move {
            // Accept but never answer: the probe must time out, not take over.
            let mut held = Vec::new();
            while let Ok((stream, _)) = listener.accept().await {
                held.push(stream);
            }
        });
        f.set_quota("acct", false);
        f.observe().await;
        f.store
            .call(|db| {
                db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
                Ok(())
            })
            .await
            .unwrap();
        scheduler_tick(&f.store, &f.client, &mut f.rt)
            .await
            .unwrap();
        let task = f.latest().await;
        assert_eq!(task.status, "waiting");
        assert!(task.detail.contains("unreachable"));
        assert!(f.writes("thread/resume").is_empty());
        assert!(f.writes("turn/start").is_empty());
    }

    #[tokio::test]
    async fn manual_pause_completion_and_unknown_interrupts_never_enqueue() {
        let mut f = fixture(usage_thread("11111111-1111-7111-8111-111111111111"), None).await;
        f.set_quota("acct", true);
        f.fake.lock().unwrap().thread["turns"] = json!([{"id": "turn-old", "status": "completed"}]);
        f.observe().await;
        assert!(
            f.store
                .read(|db| store::latest_task(db, "11111111-1111-7111-8111-111111111111"))
                .await
                .unwrap()
                .is_none()
        );
        f.fake.lock().unwrap().thread["turns"] =
            json!([{"id": "turn-old", "status": "interrupted"}]);
        f.observe().await;
        assert!(
            f.store
                .read(|db| store::latest_task(db, "11111111-1111-7111-8111-111111111111"))
                .await
                .unwrap()
                .is_none()
        );
        f.fake.lock().unwrap().goal =
            Some(json!({"status": "paused", "updatedAt": 1_796_111_954_i64}));
        f.observe().await;
        assert!(
            f.store
                .read(|db| store::latest_task(db, "11111111-1111-7111-8111-111111111111"))
                .await
                .unwrap()
                .is_none()
        );
        f.fake.lock().unwrap().goal =
            Some(json!({"status": "budgetLimited", "updatedAt": 1_796_111_954_i64}));
        f.observe().await;
        assert!(
            f.store
                .read(|db| store::latest_task(db, "11111111-1111-7111-8111-111111111111"))
                .await
                .unwrap()
                .is_none()
        );
        assert!(f.writes("turn/start").is_empty());
    }

    #[tokio::test]
    async fn quota_failures_keep_the_snapshot_and_back_off_while_account_changes_fence() {
        let mut f = fixture(usage_thread("11111111-1111-7111-8111-111111111111"), None).await;
        f.set_quota("acct", true);
        let before = crate::core::now();
        f.fake.lock().unwrap().quota = Err("network unreachable".into());
        refresh_quota(&f.store, &f.client, &mut f.rt).await;
        assert!(f.rt.next_quota >= before + 30_000);
        assert_eq!(f.rt.quota_backoff, 60_000);
        let saved = f.store.read(|db| store::quota(db)).await.unwrap().unwrap();
        assert_eq!(saved["query_status"], "error");
        assert_eq!(saved["ordinary_usage_allowed"], false);
        assert!(f.rt.last_quota.as_ref().unwrap().windows.len() >= 2);
        // A new account is recorded as changed; waiting tasks keep their account.
        f.fake.lock().unwrap().quota = Ok(quota_response(
            "acct-new",
            true,
            crate::core::now() / 1000 + 3600,
        ));
        refresh_quota(&f.store, &f.client, &mut f.rt).await;
        let saved = f.store.read(|db| store::quota(db)).await.unwrap().unwrap();
        assert_eq!(saved["query_status"], "account_changed");
        assert_eq!(f.rt.quota_backoff, 30_000);
    }
}
