use crate::{config::Config, core::*, storage::Store};
#[cfg(any(unix, windows))]
use anyhow::Context;
#[cfg(not(any(unix, windows)))]
use anyhow::bail;
use anyhow::{Result, ensure};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

/// Preserve the authenticated peer when an older daemon rejects shutdown.
/// This is not inferred from a PID file or a process-name search.
#[derive(Debug)]
pub(crate) struct RemoteError {
    pub message: String,
    pub shutdown_peer: Option<(u32, String)>,
}
impl std::fmt::Display for RemoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for RemoteError {}
#[derive(Debug, Serialize, Deserialize, rmcp::schemars::JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// Internal binding-aware admission; exposed through the ordinary start tools.
    StartGoal {
        spec: StartSpec,
        goal_wait_id: String,
    },
    StartGoalBatch {
        specs: Vec<StartSpec>,
        goal_wait_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workflow: Option<crate::workflow::WorkflowSpec>,
    },
    PrepareGoalWait {
        session_key: String,
        controller: crate::goal_control::Controller,
        expected: serde_json::Value,
        #[serde(default)]
        consent_id: Option<String>,
    },
    PrepareGoalConsent {
        session_key: String,
        controller: crate::goal_control::Controller,
        expected: serde_json::Value,
        cwd: std::path::PathBuf,
        request_id: Option<String>,
        label: Option<String>,
        job_limit: Option<u32>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        persistent: bool,
        #[serde(default)]
        user_authorized: bool,
    },
    /// Inspect or resolve scoped consent; native questions are handled by MCP.
    GoalConsent {
        request_id: String,
        session_key: String,
        #[serde(default)]
        decision: crate::goal_consent::Decision,
        expected_revision: Option<i64>,
    },
    ReconcileGoalDelivery {
        goal_wait_id: String,
        delivery_id: String,
        expected_revision: i64,
        turn_id: Option<String>,
        #[serde(default)]
        check_only: bool,
    },
    RecoverGoalPause {
        goal_wait_id: String,
        expected_revision: i64,
        turn_id: String,
        proof: Option<String>,
        caller_snapshot: Option<String>,
    },
    GoalWait {
        goal_wait_id: String,
        #[serde(default)]
        cancel: bool,
        #[serde(default)]
        confirm_paused: bool,
        expected_revision: Option<i64>,
    },
    Start {
        spec: StartSpec,
    },
    StartBatch {
        #[schemars(length(min = 1, max = 16))]
        specs: Vec<StartSpec>,
        /// Optional workflow group: validates and admits the whole DAG atomically with one merged wake by default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workflow: Option<crate::workflow::WorkflowSpec>,
    },
    Status {
        job_id: String,
    },
    Search {
        #[serde(default)]
        query: crate::search::TaskQuery,
        before: Option<i64>,
        #[schemars(range(min = 1, max = 100))]
        #[serde(default = "default_limit")]
        limit: u32,
    },
    SearchLogs {
        job_id: String,
        text: String,
        #[serde(default = "default_stream")]
        stream: String,
        #[serde(default)]
        cursor: u64,
        end: Option<u64>,
        #[serde(default = "default_limit")]
        limit: u32,
    },
    List {
        /// Original binding.session_key, independent of notification recipients.
        #[serde(skip_serializing_if = "Option::is_none")]
        session_key: Option<String>,
        /// Include all registrations of the same agent, host and chat. Requires session_key.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        same_chat: bool,
        #[serde(default)]
        after: i64,
        #[serde(default = "default_limit")]
        limit: u32,
    },
    Stop {
        job_id: String,
        #[schemars(range(max = 300))]
        #[serde(default = "crate::monitor::default_grace")]
        grace_seconds: u32,
        #[schemars(range(max = 30))]
        #[serde(default)]
        wait_seconds: u32,
        /// Send stop notifications to bound sessions (default: true). Set false to stop without messaging the session.
        #[serde(default = "default_notify", skip_serializing_if = "is_true")]
        notify: bool,
    },
    StopBatch {
        /// Exact local Job/Run pairs from the reviewed search results.
        #[schemars(length(min = 1, max = 100))]
        runs: Vec<crate::batch::SelectedRun>,
        #[serde(default = "crate::monitor::default_grace")]
        #[schemars(range(max = 300))]
        grace_seconds: u32,
        /// Send stop notifications to bound sessions (default: true). Set false to stop without messaging bound sessions.
        #[serde(default = "default_notify", skip_serializing_if = "is_true")]
        notify: bool,
    },
    InspectWorkflow {
        workflow_id: String,
    },
    StopWorkflow {
        workflow_id: String,
        #[schemars(range(max = 300))]
        #[serde(default = "crate::monitor::default_grace")]
        grace_seconds: u32,
        #[serde(default = "default_notify", skip_serializing_if = "is_true")]
        notify: bool,
    },
    Inspect {
        #[serde(default)]
        job_id: Option<String>,
        #[serde(default)]
        before: Option<i64>,
        #[serde(default = "default_limit")]
        limit: u32,
    },
    Monitor {
        job_id: String,
        #[serde(default)]
        mutation: Option<crate::monitor::Mutation>,
    },
    Logs {
        job_id: String,
        #[serde(default = "default_stream")]
        stream: String,
        #[serde(default)]
        cursor: u64,
        #[serde(default = "default_bytes")]
        limit: u32,
        /// Read the last `limit` retained bytes instead of starting at `cursor`. Cannot be combined with a nonzero cursor.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        tail: bool,
    },
    Events {
        job_id: String,
        #[serde(default)]
        after: i64,
        #[serde(default = "default_limit")]
        limit: u32,
    },
    Wait {
        job_id: String,
        #[serde(default)]
        after: i64,
        #[schemars(range(min = 1, max = 30))]
        #[serde(default = "default_wait")]
        seconds: u32,
    },
    Doctor,
    #[schemars(skip)]
    Budgets {
        edit: Option<crate::budgets::Edit>,
    },
    UiInfo,
    Shutdown,
    Inbox {
        session_key: String,
        #[serde(default)]
        after: i64,
        #[serde(default = "default_limit")]
        limit: u32,
    },
    RegisterSession {
        registration: crate::session::Registration,
    },
    Sessions {
        #[serde(default)]
        after: i64,
        #[serde(default = "default_limit")]
        limit: u32,
    },
    InvalidateSession {
        session_key: String,
    },
    ProbeSession {
        session_key: String,
    },
    RecoverSession {
        session_key: String,
        #[serde(default)]
        apply: bool,
        #[serde(default)]
        after: i64,
        #[serde(default = "default_limit")]
        limit: u32,
    },
    AddWakeTarget {
        job_id: String,
        session_key: String,
        #[serde(default)]
        replay: bool,
    },
    RebindTarget {
        target_id: String,
        session_key: String,
    },
    Deliveries {
        job_id: Option<String>,
        #[serde(default)]
        after: i64,
        #[serde(default = "default_limit")]
        limit: u32,
    },
    RetryDelivery {
        delivery_id: String,
    },
    DeliveryAttempts {
        delivery_id: String,
        #[serde(default)]
        after: u32,
        #[serde(default = "default_limit")]
        limit: u32,
    },
    CodexSessions {
        #[serde(default)]
        state: Option<String>,
        #[serde(default)]
        source: Option<String>,
        #[serde(default)]
        workspace: Option<String>,
        #[serde(default)]
        mode: Option<String>,
        #[serde(default = "default_limit")]
        limit: u32,
    },
    CodexSession {
        thread_id: String,
    },
    CodexSessionPolicy {
        thread_id: String,
        enabled: bool,
    },
    CodexSessionsBulkPolicy {
        #[schemars(length(min = 1, max = 64))]
        thread_ids: Vec<String>,
        enabled: bool,
    },
    CodexSessionSettings {
        #[serde(default)]
        default_auto_resume: Option<bool>,
        #[serde(default)]
        resume_concurrency: Option<i64>,
    },
    CodexSessionRefresh,
    CodexResumeCancel {
        thread_id: String,
    },
    CodexResumeRetry {
        thread_id: String,
    },
    /// Internal IPC carrier for CLI workflow-insights operations.
    Insights {
        payload: Value,
    },
}
fn default_limit() -> u32 {
    20
}
fn default_notify() -> bool {
    true
}
fn is_true(v: &bool) -> bool {
    *v
}
fn default_bytes() -> u32 {
    4096
}
fn default_stream() -> String {
    "stdout".into()
}
fn default_wait() -> u32 {
    10
}
pub async fn dispatch(store: &Store, req: Request) -> Result<Value> {
    match req {
        Request::Insights { payload } => {
            let op: crate::insights::api::Operation = serde_json::from_value(payload)?;
            crate::insights::api::handle(store, op).await
        }
        Request::Shutdown => {
            Ok(json!({"daemon":"stopping","runners":"continue independently","data":"preserved"}))
        }
        Request::Inbox {
            session_key,
            after,
            limit,
        } => store.inbox(session_key, after, limit).await,
        Request::RegisterSession { registration } => {
            let s = store.register(registration).await?;
            Ok(
                json!({"capabilities":crate::session::capabilities(&s.registration.adapter),"session":s}),
            )
        }
        Request::Sessions { after, limit } => store.sessions(after, limit).await,
        Request::InvalidateSession { session_key } => store.invalidate(session_key).await,
        Request::ProbeSession { session_key } => {
            let s = store.session(session_key).await?;
            let probe = crate::adapters::probe(&s).await?;
            Ok(
                json!({"probe":probe,"lease_valid":s.connected&&s.expires_at>now(),"capabilities":crate::session::capabilities(&s.registration.adapter),"session":s}),
            )
        }
        Request::RecoverSession {
            session_key,
            apply,
            after,
            limit,
        } => {
            let s = store.session(session_key).await?;
            crate::adapters::probe(&s).await?;
            store.recover_session(s, apply, after, limit).await
        }
        Request::AddWakeTarget {
            job_id,
            session_key,
            replay,
        } => store.target(job_id, session_key, replay).await,
        Request::RebindTarget {
            target_id,
            session_key,
        } => store.rebind(target_id, session_key).await,
        Request::Deliveries {
            job_id,
            after,
            limit,
        } => store.deliveries(job_id, after, limit).await,
        Request::RetryDelivery { delivery_id } => store.retry_delivery(delivery_id).await,
        Request::DeliveryAttempts {
            delivery_id,
            after,
            limit,
        } => store.attempts(delivery_id, after, limit).await,
        Request::CodexSessions {
            state,
            source,
            workspace,
            mode,
            limit,
        } => {
            let sessions = store
                .read(move |db| {
                    crate::codex_sessions::store::list(
                        db,
                        state.as_deref(),
                        source.as_deref(),
                        workspace.as_deref(),
                        mode.as_deref(),
                        limit,
                    )
                })
                .await?;
            Ok(json!({"sessions":sessions}))
        }
        Request::CodexSession { thread_id } => {
            validate_id(&thread_id)?;
            let detail = store
                .read(move |db| crate::codex_sessions::store::detail(db, &thread_id))
                .await?;
            detail.context("unknown Codex session")
        }
        Request::CodexSessionPolicy { thread_id, enabled } => {
            validate_id(&thread_id)?;
            let now = now();
            let id = thread_id.clone();
            store
                .call(move |db| crate::codex_sessions::store::set_policy(db, &id, enabled, now))
                .await?;
            store.codex_refresh.notify_one();
            Ok(json!({"thread_id":thread_id,"auto_resume":enabled}))
        }
        Request::CodexSessionsBulkPolicy {
            thread_ids,
            enabled,
        } => {
            ensure!(
                !thread_ids.is_empty() && thread_ids.len() <= 64,
                "bulk policy accepts 1..=64 sessions"
            );
            for id in &thread_ids {
                validate_id(id)?;
            }
            let now = now();
            let updated = store
                .call(move |db| {
                    crate::codex_sessions::store::bulk_policy(db, &thread_ids, enabled, now)
                })
                .await?;
            store.codex_refresh.notify_one();
            Ok(json!({"updated":updated,"auto_resume":enabled}))
        }
        Request::CodexSessionSettings {
            default_auto_resume,
            resume_concurrency,
        } => {
            if default_auto_resume.is_some() || resume_concurrency.is_some() {
                let now = now();
                store
                    .call(move |db| {
                        if let Some(value) = default_auto_resume {
                            crate::codex_sessions::store::set_default(db, value, now)?;
                        }
                        if let Some(value) = resume_concurrency {
                            crate::codex_sessions::store::set_resume_concurrency(db, value, now)?;
                        }
                        Ok(())
                    })
                    .await?;
                store.codex_refresh.notify_one();
            }
            let settings = store
                .read(|db| crate::codex_sessions::store::settings_view(db))
                .await?;
            let quota = store
                .read(|db| crate::codex_sessions::store::quota(db))
                .await?;
            Ok(json!({"settings":settings,"quota":quota}))
        }
        Request::CodexSessionRefresh => {
            store.codex_refresh.notify_one();
            Ok(json!({"refresh":"requested"}))
        }
        Request::CodexResumeCancel { thread_id } => {
            validate_id(&thread_id)?;
            let now = now();
            let id = thread_id.clone();
            let cancelled = store
                .call(move |db| {
                    crate::codex_sessions::store::cancel_waiting(db, &id, now, "cancelled by user")
                })
                .await?;
            Ok(json!({"thread_id":thread_id,"cancelled":cancelled}))
        }
        Request::CodexResumeRetry { thread_id } => {
            validate_id(&thread_id)?;
            let now = now();
            let id = thread_id.clone();
            let retried = store
                .call(move |db| crate::codex_sessions::store::retry_attention(db, &id, now))
                .await?;
            ensure!(retried, "no attention-state resume task for this session");
            store.codex_refresh.notify_one();
            Ok(json!({"thread_id":thread_id,"retry":"scheduled"}))
        }
        Request::Start { spec } => {
            let j = store.start(spec).await?;
            Ok(start_result(store, j).await)
        }
        Request::PrepareGoalWait {
            session_key,
            controller,
            expected,
            consent_id,
        } => {
            store
                .prepare_goal_wait_scoped(
                    session_key,
                    controller,
                    serde_json::from_value(expected)?,
                    consent_id,
                )
                .await
        }
        Request::PrepareGoalConsent {
            session_key,
            controller,
            expected,
            cwd,
            request_id,
            label,
            job_limit,
            persistent,
            user_authorized,
        } => {
            anyhow::ensure!(
                !persistent || job_limit.is_none(),
                "persistent goal consent cannot specify a job limit"
            );
            // Older clients omitted job_limit to request a single-job approval.
            let job_limit = if !persistent && request_id.is_none() {
                Some(job_limit.unwrap_or(1))
            } else {
                job_limit
            };
            store
                .prepare_goal_consent(
                    session_key,
                    controller,
                    serde_json::from_value(expected)?,
                    cwd,
                    crate::goal_consent::Options {
                        request_id,
                        label,
                        job_limit,
                        user_authorized,
                    },
                )
                .await
        }
        Request::GoalConsent {
            request_id,
            session_key,
            decision,
            expected_revision,
        } => {
            if matches!(decision, crate::goal_consent::Decision::Ask) {
                return store.goal_consent_view(request_id, session_key).await;
            }
            store
                .decide_goal_consent(
                    request_id,
                    session_key,
                    expected_revision.context("consent decision requires expected_revision")?,
                    decision,
                    "Agent assertion of actual user reply",
                )
                .await
        }
        Request::ReconcileGoalDelivery {
            goal_wait_id,
            delivery_id,
            expected_revision,
            turn_id,
            check_only,
        } => {
            crate::goal_wait::receipts::reconcile(
                store,
                goal_wait_id,
                delivery_id,
                expected_revision,
                turn_id,
                if check_only {
                    crate::goal_wait::receipts::Check::Preview
                } else {
                    crate::goal_wait::receipts::Check::Record
                },
            )
            .await
        }
        Request::RecoverGoalPause {
            goal_wait_id,
            expected_revision,
            turn_id,
            proof,
            caller_snapshot,
        } => {
            crate::goal_wait::late_pause::recover(
                store,
                goal_wait_id,
                expected_revision,
                turn_id,
                proof,
                caller_snapshot,
            )
            .await
        }
        Request::GoalWait {
            goal_wait_id,
            cancel,
            confirm_paused,
            expected_revision,
        } => {
            ensure!(
                !(cancel && confirm_paused),
                "cancel and confirm_paused are exclusive"
            );
            if confirm_paused {
                return store
                    .confirm_goal_pause(goal_wait_id, expected_revision)
                    .await;
            }
            store
                .goal_wait(goal_wait_id, cancel, expected_revision)
                .await
        }
        Request::StartGoal {
            mut spec,
            goal_wait_id,
        } => {
            validate_id(&goal_wait_id)?;
            if spec.idempotency_key.is_none() {
                spec.idempotency_key = Some(format!("goal-wait/{goal_wait_id}/0"));
            }
            let job = store
                .start_for_goal(spec, Some(goal_wait_id.clone()))
                .await?;
            let mut value = start_result(store, job).await;
            value["goal_wait"] = match crate::goal_wait::seal(store, &goal_wait_id).await {
                Ok(value) => value,
                Err(error) => {
                    json!({"goal_wait_id":goal_wait_id,"status":"attention","detail":format!("work was admitted; goal control failed: {error:#}")})
                }
            };
            Ok(value)
        }
        Request::StartGoalBatch {
            specs,
            goal_wait_id,
            workflow,
        } => crate::batch::submit_for_goal(store, specs, Some(goal_wait_id), workflow).await,
        Request::StartBatch { specs, workflow } => {
            crate::batch::submit(store, specs, workflow).await
        }
        Request::Status { job_id } => {
            let mut result = serde_json::to_value(store.status(job_id.clone()).await?)?;
            let wait = store
                .read(move |db| crate::goal_wait::summary_for_job(db, &job_id))
                .await?;
            if let Some(wait) = wait {
                result["goal_wait"] = wait;
            }
            Ok(result)
        }
        Request::Search {
            query,
            before,
            limit,
        } => store.search_tasks(query, before, limit).await,
        Request::SearchLogs {
            job_id,
            text,
            stream,
            cursor,
            end,
            limit,
        } => {
            let job = store.status(job_id).await?;
            let mut result = crate::log_retention::search(
                store.config.clone(),
                job.run_id.clone(),
                stream,
                text,
                cursor,
                end,
                limit,
            )
            .await?;
            result["job_id"] = json!(job.job_id);
            result["run_id"] = json!(job.run_id);
            Ok(result)
        }
        Request::List {
            after,
            limit,
            session_key,
            same_chat,
        } => store.list_tasks(after, limit, session_key, same_chat).await,
        Request::InspectWorkflow { workflow_id } => store.inspect_workflow(workflow_id).await,
        Request::StopWorkflow {
            workflow_id,
            grace_seconds,
            notify,
        } => {
            store
                .stop_workflow(workflow_id, grace_seconds, notify)
                .await
        }
        Request::Inspect {
            job_id,
            before,
            limit,
        } => store.inspect(job_id, before, limit).await,
        Request::Monitor { job_id, mutation } => store.monitor(job_id, mutation).await,
        Request::StopBatch {
            runs,
            grace_seconds,
            notify,
        } => crate::batch::stop(store, runs, grace_seconds, notify).await,
        Request::Stop {
            job_id,
            grace_seconds,
            wait_seconds,
            notify,
        } => {
            ensure!(wait_seconds <= 30, "wait_seconds must be 0..30");
            let mut job = store
                .stop_with_options(job_id.clone(), grace_seconds, "manual".into(), notify)
                .await?;
            let until = tokio::time::Instant::now() + Duration::from_secs(wait_seconds as u64);
            while !job.status.is_terminal() && tokio::time::Instant::now() < until {
                tokio::time::sleep(Duration::from_millis(100)).await;
                job = store.status(job_id.clone()).await?;
            }
            let mut value = serde_json::to_value(&job)?;
            value["stop_outcome"] = json!(if job.status.is_terminal() {
                "terminal_observed"
            } else {
                "requested"
            });
            Ok(value)
        }
        Request::Events {
            job_id,
            after,
            limit,
        } => {
            let e = store.events(job_id, after, limit).await?;
            Ok(json!({"next_cursor":e.last().map_or(after,|e|e.seq),"events":e,"untrusted":true}))
        }
        Request::Wait {
            job_id,
            after,
            seconds,
        } => {
            ensure!((1..=30).contains(&seconds), "wait must be 1..30 seconds");
            let deadline = tokio::time::Instant::now() + Duration::from_secs(seconds as u64);
            loop {
                let e = store.events(job_id.clone(), after, 100).await?;
                let j = store.status(job_id.clone()).await?;
                if !e.is_empty()
                    || j.status.is_terminal()
                    || tokio::time::Instant::now() >= deadline
                {
                    return Ok(
                        json!({"job":j,"events":e,"next_cursor":e.last().map_or(after,|e|e.seq)}),
                    );
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        Request::Logs {
            job_id,
            stream,
            cursor,
            limit,
            tail,
        } => {
            ensure!(
                (1..=65536).contains(&limit),
                "log limit must be 1..65536 bytes"
            );
            ensure!(
                stream == "stdout" || stream == "stderr",
                "stream must be stdout or stderr"
            );
            ensure!(
                !tail || cursor == 0,
                "tail cannot be combined with a nonzero cursor"
            );
            let j = store.status(job_id).await?;
            crate::archive::logs_with_tail(
                store.config.clone(),
                j.run_id,
                stream,
                cursor,
                limit,
                tail,
            )
            .await
        }
        Request::UiInfo => Ok(store
            .web_info
            .lock()
            .map_err(|_| anyhow::anyhow!("UI state poisoned"))?
            .clone()),
        Request::Budgets { edit } => store.budgets(edit).await,
        Request::Doctor => {
            let mut value=store.read(|db|{let _:i64=db.query_row("PRAGMA schema_version",[],|r|r.get(0))?;
            let integrity="ok";
            let tx = db.transaction()?;
            let db = &tx;
            let snapshot = crate::budgets::Snapshot::load(db)?;
            let active:i64=db.query_row("SELECT count(*) FROM jobs WHERE status IN ('queued','launching','running')",[],|r|r.get(0))?;
            // The isolated upgrade fixture substitutes the package version bytes.
            // Keep the daemon reading those bytes even in optimized builds.
            let version = std::hint::black_box(env!("CARGO_PKG_VERSION"));
            Ok(json!({"daemon":"reachable","runner_launch_from_loaded_image":cfg!(target_os="linux")&&crate::platform::self_image().is_ok(),"runner_launch_path_matches_loaded_image":!cfg!(target_os="macos")||crate::platform::self_image().is_ok(),"protocol_version":1,"version":version,"store":integrity,"capacity":crate::maintenance::capacity(db)?,"store_check":"connection and schema; use data check for full integrity","active_jobs":active,"queued_jobs":snapshot.queued.len(),"bounded_queue":snapshot.report(),"orphaned_jobs":db.query_row("SELECT count(*) FROM jobs WHERE status='orphaned'",[],|r|r.get::<_,i64>(0))?,"delivery_recovery":true,"same_chat_recovery":true,"plugin_bridge":true,"delivery_time_renewal":true,"rebind_required":db.query_row("SELECT count(*) FROM deliveries WHERE status='retry_wait' AND failure_kind='rebind_required'",[],|r|r.get::<_,i64>(0))?,"retrying_deliveries":db.query_row("SELECT count(*) FROM deliveries WHERE status='retry_wait'",[],|r|r.get::<_,i64>(0))?,"sessions":db.query_row("SELECT count(*) FROM sessions WHERE connected=1 AND expires>?",[now()],|r|r.get::<_,i64>(0))?,"dead_letters":db.query_row("SELECT count(*) FROM deliveries WHERE status='dead_letter'",[],|r|r.get::<_,i64>(0))?,"runtime":std::env::consts::OS,"experimental_runtime":cfg!(all(target_os="macos",target_arch="aarch64")),"native_test_status":if cfg!(target_os="macos"){"not-run"}else{"see platform evidence"},"workload_containment":if cfg!(target_os="macos"){"process group only; escaped descendants and runner-loss cleanup are not guaranteed"}else{"platform native"},"daemon_launch_method":std::env::var("AJR_DAEMON_LAUNCH_METHOD").unwrap_or_else(|_| "foreground".into()),"auto_resume":"not verified","next_step":"Use start --wake or job_start with wake_me=true from the current Desktop host context; no service is installed."})) }).await?;
            value["runtime_monitoring"] = json!(true);
            value["capacity"]["disk_pressure"] = store.disk_pressure().await?;
            value["disk_pressure_admission"] = json!(true);
            value["history_search"] = json!(true);
            value["log_search"] = json!(true);
            value["structured_progress_v1"] = json!(true);
            value["remote_alert_feedback"] = json!(true);
            value["batch_submission"] = json!(true);
            value["batch_stop"] = json!(true);
            value["workflows"] = json!(true);
            value["job_chaining"] = json!(true);
            value["max_chain_depth"] = json!(crate::workflow::MAX_DEPTH);
            value["max_deps"] = json!(crate::workflow::MAX_DEPS);
            value["goal_waiting"] = json!(true);
            value["goal_wait_host_pause"] = json!(true);
            value["goal_wait_feedback"] = json!(true);
            value["goal_wait_recovery"] = json!(true);
            value["scoped_goal_consent"] = json!(true);
            value["persistent_goal_consent"] = json!(true);
            value["automatic_goal_pause_supported"] = json!(false);
            value["goal_pause_authorization_policy"] = json!("ask_once_per_request");
            value["automatic_goal_pause_reason"] = json!(
                "Native goal pause requires user consent. Ask once per request if absent; plugin messages cannot supply that consent."
            );
            value["goal_waits"] = store.read(|db|Ok(json!({"pending":db.query_row("SELECT count(*) FROM goal_waits WHERE status IN ('prepared','sealed','pausing','waiting','resuming')",[],|r|r.get::<_,i64>(0))?,"attention":db.query_row("SELECT count(*) FROM goal_waits WHERE status='attention'",[],|r|r.get::<_,i64>(0))?}))).await?;
            value["remote_execution"] = json!(true);
            value["github_actions_observation"] = json!(true);
            value["workflow_insights"] = json!(true);
            let mut ui = store
                .web_info
                .lock()
                .map_err(|_| anyhow::anyhow!("UI state poisoned"))?
                .clone();
            if let Some(object) = ui.as_object_mut() {
                object.remove("access_url");
            }
            value["web_ui"] = ui;
            Ok(value)
        }
    }
}
/// Once admitted, a job must remain visible even if wake diagnostics fail.
pub(crate) async fn start_result(store: &Store, mut job: Job) -> Value {
    let wake = if let Some(key) = &job.session {
        match store.session(key.clone()).await {
            Ok(session) => {
                json!({"session_key":key,"capabilities":crate::session::capabilities(&session.registration.adapter),"target_status":if !session.connected {"invalidated"} else if session.expires_at <= now() {"lease_expired"} else {"configured"},"live_e2e_verified":false,"warning":"Inbox requires explicit inspection; Desktop wake is experimental. Host acceptance does not confirm Agent execution. Avoid polling loops."})
            }
            Err(error) => {
                json!({"session_key":key,"can_resume":false,"warning":format!("job admitted; wake diagnostics unavailable: {error:#}")})
            }
        }
    } else {
        json!({"can_resume":false,"warning":"No wake target registered; use bounded job_wait for short jobs or inspect later. Do not poll in a loop."})
    };
    let feedback = store.feedback(job.job_id.clone()).await.unwrap_or_else(|error| {
        json!({"status":"unknown","reason":format!("job admitted; feedback diagnostics unavailable: {error:#}")})
    });
    // A fast run can finish between admission and the feedback snapshot.
    if feedback["status"] == "terminal"
        && !job.status.is_terminal()
        && let Ok(current) = store.status(job.job_id.clone()).await
        && current.run_id == job.run_id
    {
        job = current;
    }
    let storage = store.disk_pressure().await.unwrap_or_else(|error| json!({"status":"unavailable","reason":format!("job admitted; capacity diagnostics unavailable: {error:#}")}));
    json!({"job":job,"wake":wake,"feedback":feedback,"storage":storage})
}
pub async fn call(config: &Config, request: Request) -> Result<Value> {
    if std::env::var_os("AJR_AI_CHILD").is_some() {
        let nested = match &request {
            Request::Start { spec } | Request::StartGoal { spec, .. } => {
                matches!(spec.command, CommandSpec::Agent { .. })
            }
            Request::StartBatch { specs, .. } | Request::StartGoalBatch { specs, .. } => specs
                .iter()
                .any(|s| matches!(s.command, CommandSpec::Agent { .. })),
            _ => false,
        };
        ensure!(!nested, "nested AI delegation is disabled");
    }
    Ok(exchange(config, request, None).await?.0)
}
pub(crate) type Peer = (u32, String);
pub(crate) async fn doctor_peer(config: &Config) -> Result<(Value, Option<Peer>)> {
    exchange(config, Request::Doctor, None).await
}
pub(crate) async fn call_pinned(config: &Config, request: Request, peer: &Peer) -> Result<Value> {
    Ok(exchange(config, request, Some(peer)).await?.0)
}
async fn exchange(
    config: &Config,
    request: Request,
    expected_peer: Option<&Peer>,
) -> Result<(Value, Option<Peer>)> {
    crate::platform::require_runtime()?;
    #[cfg(any(unix, windows))]
    {
        let is_doctor = matches!(&request, Request::Doctor);
        let is_shutdown = matches!(&request, Request::Shutdown);
        tokio::time::timeout(Duration::from_secs(40), async {
            let mut stream = crate::platform::connect_host(&config.socket())
                .await
                .context(
                    "daemon unavailable; start/job_start auto-starts it, or run agent-job-relay --state-dir <same-path> daemon",
                )?;
            let peer = if is_shutdown || is_doctor || expected_peer.is_some() {
                crate::platform::peer_pid(&stream)?
                    .and_then(|pid| crate::platform::identity(pid).map(|identity| (pid, identity)))
            } else { None };
            if let Some(expected) = expected_peer {
                ensure!(peer.as_ref() == Some(expected), "daemon peer changed during upgrade; no shutdown was sent; retry for the same profile");
            }
            let image_path_available = if is_doctor {
                crate::platform::peer_pid(&stream).ok().flatten()
                    .and_then(crate::platform::process_image_path_available)
            } else { None };
            write_frame(
                &mut stream,
                &json!({"protocol_version":1,"request":request}),
            )
            .await?;
            let response = read_frame(&mut stream, 1048576).await?;
            ensure!(
                response["protocol_version"] == 1,
                "unsupported daemon protocol; restart daemon with this executable"
            );
            if response["ok"] == true {
                let mut result = response["result"].clone();
                if let Some(available) = image_path_available {
                    ensure!(result.is_object(), "malformed doctor result");
                    result["daemon_executable_path_available"] = json!(available);
                }
                Ok((result, peer))
            } else {
                Err(RemoteError {
                    message: response["error"].as_str().unwrap_or("invalid daemon response").into(),
                    shutdown_peer: if is_shutdown { peer } else { None },
                }.into())
            }
        })
        .await
        .context("daemon request timed out (40s)")?
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (config, request, expected_peer);
        bail!("native IPC unavailable")
    }
}
#[cfg(any(unix, windows))]
pub async fn handle(mut stream: crate::platform::ServerStream, store: Store) -> Result<bool> {
    crate::platform::verify_peer(&stream)?;
    let raw =
        tokio::time::timeout(Duration::from_secs(5), read_frame(&mut stream, 131072)).await??;
    let mut shutdown = false;
    let result = if raw["protocol_version"] != 1 {
        Err(anyhow::anyhow!(
            "unsupported IPC protocol_version; expected 1"
        ))
    } else {
        match serde_json::from_value::<Request>(raw["request"].clone()) {
            Ok(req) => {
                shutdown = matches!(req, Request::Shutdown);
                dispatch(&store, req).await
            }
            Err(e) => Err(e.into()),
        }
    };
    let envelope = match result {
        Ok(v) => json!({"protocol_version":1,"ok":true,"result":v}),
        Err(e) => json!({"protocol_version":1,"ok":false,"error":format!("{e:#}")}),
    };
    tokio::time::timeout(Duration::from_secs(5), write_frame(&mut stream, &envelope)).await??;
    Ok(shutdown)
}
pub async fn read_frame<S: tokio::io::AsyncRead + Unpin>(s: &mut S, max: usize) -> Result<Value> {
    use tokio::io::AsyncReadExt;
    let n = s.read_u32_le().await? as usize;
    ensure!(n > 0 && n <= max, "invalid frame size");
    let mut b = vec![0; n];
    s.read_exact(&mut b).await?;
    Ok(serde_json::from_slice(&b)?)
}
pub async fn write_frame<S: tokio::io::AsyncWrite + Unpin>(s: &mut S, v: &Value) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    let b = serde_json::to_vec(v)?;
    ensure!(b.len() <= 1048576, "response exceeds frame limit");
    s.write_u32_le(b.len() as u32).await?;
    s.write_all(&b).await?;
    s.flush().await?;
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod upgrade_tests {
    use super::*;
    #[tokio::test]
    async fn changed_peer_receives_no_shutdown_frame() {
        let root = std::path::Path::new(
            &std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo test workspace"),
        )
        .join(".tmp");
        std::fs::create_dir_all(&root).unwrap();
        let dir = tempfile::tempdir_in(root).unwrap();
        let config = Config::new(Some(dir.path().join("state"))).unwrap();
        config.prepare().unwrap();
        let listener = tokio::net::UnixListener::bind(config.socket()).unwrap();
        let receiver = tokio::spawn(async move {
            use tokio::io::AsyncReadExt;
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut frame = [0; 4];
            assert_eq!(stream.read(&mut frame).await.unwrap(), 0);
        });
        let error = call_pinned(
            &config,
            Request::Shutdown,
            &(std::process::id(), "stale-identity".into()),
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("peer changed"));
        receiver.await.unwrap();
    }
}
