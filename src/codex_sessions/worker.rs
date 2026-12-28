//! Event-driven discovery, shared account quota monitoring and ownership-routed
//! resume scheduling. Detection and execution are separate: the scheduler only
//! submits after a fenced preflight, and unknown outcomes are reconciled from
//! events/history instead of being resubmitted.
use super::{Observed, QuotaView, SessionState, client::Client, store};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{collections::HashMap, path::Path, time::Duration};
use tokio::sync::watch;

mod desktop;
mod resume;
use desktop::{DesktopProbe, desktop_probe, desktop_send};
use resume::{execute, reconcile};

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
    scan_cursor: Option<String>,
    next_quota: i64,
    next_tick: i64,
    verify_deadline: HashMap<String, i64>,
    desktop_temp_root: std::path::PathBuf,
}

enum LoopExit {
    Stopped,
    Reload,
}

fn executable_stamp(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    crate::platform::file_identity(&file)
        .ok()
        .map(|id| id.stamp)
}

fn executable_updated(current: &Path, initial_stamp: Option<&str>) -> bool {
    let Some(initial) = initial_stamp else {
        return false;
    };
    let Some(resolved) = super::client::resolve_executable() else {
        return false;
    };
    let Some(stamp) = executable_stamp(&resolved) else {
        return false;
    };
    resolved != current || stamp != initial
}

pub async fn run(store: crate::storage::Store, mut stopped: watch::Receiver<bool>) {
    let mut backoff = 1u64;
    loop {
        if *stopped.borrow() {
            return;
        }
        match session_loop(&store, &mut stopped).await {
            Ok(LoopExit::Stopped) => return,
            Ok(LoopExit::Reload) => {
                backoff = 1;
            }
            Err(error) => {
                store.quota.codex_error();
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
) -> Result<LoopExit> {
    let executable = super::client::resolve_executable().context(
        "no Codex executable found; install codex on PATH or set CODEX_APP_RUNTIME_CLI_PATH",
    )?;
    let initial_stamp = executable_stamp(&executable);
    let mut client = tokio::select! {
        _ = stopped.changed() => return Ok(LoopExit::Stopped),
        connected = Client::connect(&executable) => connected?,
    };
    let agent = client.user_agent.clone();
    if let Ok(mut guard) = store.codex_rpc.lock() {
        *guard = Some(client.handle());
    }
    struct RpcReset(
        std::sync::Arc<std::sync::Mutex<Option<crate::codex_sessions::client::RpcHandle>>>,
    );
    impl Drop for RpcReset {
        fn drop(&mut self) {
            if let Ok(mut guard) = self.0.lock() {
                *guard = None;
            }
        }
    }
    let _rpc_reset = RpcReset(store.codex_rpc.clone());
    let now = crate::core::now();
    store
        .call(move |db| {
            store::ensure_settings(db, now)?;
            store::reconcile_boot(db, now)?;
            super::messages::recover(db)?;
            store::set_connection(db, "connected", &agent, now)
        })
        .await?;
    let mut rt = Runtime {
        interrupts: HashMap::new(),
        last_quota: None,
        quota_backoff: 30_000,
        next_scan: 0,
        scan_cursor: None,
        next_quota: 0,
        next_tick: 0,
        verify_deadline: HashMap::new(),
        desktop_temp_root: std::env::temp_dir(),
    };
    let mut scan_saw_active = false;
    loop {
        if *stopped.borrow_and_update() {
            client.close().await;
            return Ok(LoopExit::Stopped);
        }
        let now = crate::core::now();
        if now >= rt.next_quota {
            refresh_quota(store, &client, &mut rt).await;
        }
        if now >= rt.next_scan {
            let started_at_beginning = rt.scan_cursor.is_none();
            if started_at_beginning {
                scan_saw_active = false;
            }
            match scan(store, &client, &mut rt).await {
                Ok(active) => {
                    scan_saw_active |= active;
                    if rt.scan_cursor.is_none()
                        && !scan_saw_active
                        && rt.verify_deadline.is_empty()
                        && executable_updated(&executable, initial_stamp.as_deref())
                        && can_reload_idle(store).await.unwrap_or(false)
                    {
                        tracing::info!(
                            "reloading Codex session manager after Codex executable update"
                        );
                        client.close().await;
                        return Ok(LoopExit::Reload);
                    }
                }
                Err(error) => {
                    // A failed discovery page must not kill the executor of an
                    // already submitted turn. The notification channel signals EOF.
                    tracing::warn!(%error, "Codex session scan deferred");
                }
            }
            rt.next_scan = crate::core::now() + SCAN_INTERVAL;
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
                return Ok(LoopExit::Stopped);
            }
            _ = store.codex_refresh.notified() => {
                rt.scan_cursor = None;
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

async fn can_reload_idle(store: &crate::storage::Store) -> Result<bool> {
    store
        .read(|db| {
            let busy_tasks: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM codex_resume_tasks WHERE status IN ('submitting','verifying'))",
                [],
                |r| r.get(0),
            )?;
            let busy_messages: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM codex_messages WHERE status='sending')",
                [],
                |r| r.get(0),
            )?;
            Ok(!busy_tasks && !busy_messages)
        })
        .await
}

async fn scan(store: &crate::storage::Store, client: &Client, rt: &mut Runtime) -> Result<bool> {
    let mut page_size = 64;
    let mut saw_active = false;
    for _ in 0..8 {
        let response = match client
            .rpc(
                "thread/list",
                json!({"limit":page_size,"sortKey":"updated_at","sortDirection":"desc","cursor":rt.scan_cursor}),
                Duration::from_secs(20),
            )
            .await {
                Ok(response) => response,
                // Several large first-message previews can exceed the frame cap
                // even on metadata pages. Retry only this read at a smaller size.
                Err(error) if page_size > 1 && error.to_string().contains("deadline exceeded") => {
                    page_size = (page_size / 4).max(1);
                    continue;
                }
                Err(error) => return Err(error),
            };
        for thread in response["data"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            if super::is_excluded(thread) {
                continue;
            }
            if thread["status"]["type"].as_str() == Some("active") {
                saw_active = true;
            }
            if let Err(error) = observe(store, client, rt, thread).await {
                tracing::debug!(error = %error, "Codex session observation skipped");
            }
        }
        rt.scan_cursor = response["nextCursor"].as_str().map(str::to_owned);
        if rt.scan_cursor.is_none() {
            break;
        }
    }
    Ok(saw_active)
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
                json!({"threadId":thread_id,"limit":1,"sortDirection":"desc","itemsView":"notLoaded"}),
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
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let enabled = store::upsert(&tx, &row, now)?;
            if state == SessionState::UsageLimited && enabled && account.is_some() {
                store::enqueue(
                    &tx,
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
            tx.commit()?;
            Ok(())
        })
        .await?;
    Ok(observed)
}

/// Read only thread metadata and the newest item-free turn. Hydrating the
/// transcript can exceed the transport bound on the very Goals we must recover.
async fn refresh_thread(
    store: &crate::storage::Store,
    client: &Client,
    rt: &mut Runtime,
    thread_id: &str,
) -> Result<Observed> {
    let response = client
        .rpc(
            "thread/read",
            json!({"threadId":thread_id,"includeTurns":false}),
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
            store.quota.codex(&view, status, now);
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
                        .map(|at| (at - now + 5_000).clamp(30_000, 60_000))
                        .unwrap_or(60_000)
                };
            rt.last_quota = Some(view);
        }
        Err(error) => {
            store.quota.codex_error();
            let detail: String = format!("{error:#}").chars().take(256).collect();
            if let Some(view) = rt.last_quota.clone() {
                let _ = store
                    .call(move |db| store::save_quota(db, &view, "error", &detail, now))
                    .await;
            }
            // Keep the last observation for diagnostics and account-change detection.
            // A failed refresh immediately closes the in-memory dispatch gate.
            if let Some(view) = &mut rt.last_quota {
                view.available = false;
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
    let Some(account) = quota.account_id.clone() else {
        return Ok(());
    };
    let now = crate::core::now();
    let checked = account.clone();
    let (concurrency, due, pending) = store
        .read(move |db| {
            Ok((
                store::resume_concurrency(db)?,
                store::due(db, now, &checked, 16)?,
                super::messages::waiting(db, &checked)?,
            ))
        })
        .await?;
    if due.is_empty() && !pending {
        return Ok(());
    }
    // The polling interval is a discovery aid. A write requires a successful
    // fresh account read even after sleep, account switches or a failed query.
    refresh_quota(store, client, rt).await;
    let Some(quota) = rt
        .last_quota
        .clone()
        .filter(|q| q.available && q.account_id.as_ref() == Some(&account))
    else {
        return Ok(());
    };
    if pending {
        super::messages::send_next(store, client, account).await?;
    }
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

#[cfg(test)]
mod tests;
