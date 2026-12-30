//! Single-predecessor task chains with nested propagation and exact-run pinning.
//! Every chained job stays an independent Job/Run with its own budget, logs,
//! timeout and stop semantics; resolution commits atomically inside `finish_tx`.
use crate::{
    core::{Job, JobState, StartSpec, validate_id},
    storage::{insert_event, read_job},
};
use anyhow::{Context, Result, bail, ensure};
use rmcp::schemars;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Maximum upstream hops from a root job (16 hops = 17 tasks in one chain, so
/// an entire 16-item `start_batch` can form one nested chain).
pub const MAX_DEPTH: u32 = 16;
const DETAIL_LIMIT: usize = 512;
const DOWNSTREAM_LIMIT: usize = 64;

#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[schemars(rename = "ChainTrigger")]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// Start only when the pinned upstream run finishes with status `completed`.
    #[default]
    Completed,
    /// Start only when the pinned upstream run finishes with status `failed`.
    Failed,
    /// Start when the pinned upstream run reaches any terminal state.
    Terminal,
}
impl Trigger {
    pub fn is_default(&self) -> bool {
        matches!(self, Self::Completed)
    }
    pub fn matches(self, state: JobState) -> bool {
        match self {
            Self::Completed => state == JobState::Completed,
            Self::Failed => state == JobState::Failed,
            Self::Terminal => state.is_terminal(),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Terminal => "terminal",
        }
    }
}
impl std::fmt::Display for Trigger {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}
impl std::str::FromStr for Trigger {
    type Err = anyhow::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "completed" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            "terminal" => Ok(Self::Terminal),
            _ => bail!("unknown chain trigger '{value}'; expected completed, failed or terminal"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AfterSpec {
    /// Exact upstream job UUID. Required unless `key` is set inside `start_batch`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_id: Option<String>,
    /// Exact upstream run UUID. Required whenever `job_id` is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    /// Earlier item's `idempotency_key` inside the same `start_batch` request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 128))]
    pub key: Option<String>,
    /// Upstream terminal condition required before this job starts (default: `completed`).
    #[serde(default, skip_serializing_if = "Trigger::is_default")]
    pub on: Trigger,
}
impl AfterSpec {
    pub fn pinned_run(job_id: String, run_id: String, on: Trigger) -> Self {
        Self {
            job_id: Some(job_id),
            run_id: Some(run_id),
            key: None,
            on,
        }
    }
    pub fn batch_key(key: String, on: Trigger) -> Self {
        Self {
            job_id: None,
            run_id: None,
            key: Some(key),
            on,
        }
    }
    pub fn validate(&self, allow_batch_key: bool) -> Result<()> {
        match (&self.job_id, &self.run_id, &self.key) {
            (Some(job_id), Some(run_id), None) => {
                validate_id(job_id).context("after.job_id")?;
                validate_id(run_id).context("after.run_id")?;
                Ok(())
            }
            (None, None, Some(key)) => {
                ensure!(
                    allow_batch_key,
                    "after.key is only valid inside start_batch; pass after.job_id and after.run_id"
                );
                ensure!(
                    !key.is_empty() && key.len() <= 128 && !key.contains('\0'),
                    "after.key must be 1..128 bytes without NUL"
                );
                Ok(())
            }
            (_, _, Some(_)) => {
                bail!("after.key cannot be combined with after.job_id or after.run_id")
            }
            _ => bail!("after requires both job_id and run_id (or key inside start_batch)"),
        }
    }
    pub fn pinned(&self) -> Result<(&str, &str)> {
        match (&self.job_id, &self.run_id) {
            (Some(job_id), Some(run_id)) => Ok((job_id.as_str(), run_id.as_str())),
            _ => bail!("after requires resolved job_id and run_id"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    /// Waiting for the pinned upstream run to finish.
    Waiting,
    /// Upstream run matched `on`; released into this job's execution queue.
    Satisfied,
    /// Upstream run ended without matching `on`; skipped without starting.
    Skipped,
    /// This job ended or was restored before its upstream resolved.
    Cancelled,
}
impl LinkState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Satisfied => "satisfied",
            Self::Skipped => "skipped",
            Self::Cancelled => "cancelled",
        }
    }
}
impl std::str::FromStr for LinkState {
    type Err = anyhow::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "waiting" => Ok(Self::Waiting),
            "satisfied" => Ok(Self::Satisfied),
            "skipped" => Ok(Self::Skipped),
            "cancelled" => Ok(Self::Cancelled),
            _ => bail!("unknown chain link state: {value}"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema, PartialEq)]
pub struct FailureCause {
    pub job_id: String,
    pub run_id: String,
    pub status: JobState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}
impl FailureCause {
    pub(crate) fn from_job(job: &Job) -> Self {
        Self::from_outcome(
            &job.job_id,
            &job.run_id,
            job.status,
            job.exit_code,
            job.signal,
            job.detail.as_deref().unwrap_or(""),
        )
    }
    pub(crate) fn from_outcome(
        job_id: &str,
        run_id: &str,
        status: JobState,
        exit_code: Option<i32>,
        signal: Option<i32>,
        detail: &str,
    ) -> Self {
        Self {
            job_id: job_id.to_owned(),
            run_id: run_id.to_owned(),
            status,
            exit_code,
            signal,
            detail: bounded_detail(detail),
        }
    }
    pub(crate) fn summary_phrase(&self) -> String {
        let mut extras = Vec::new();
        if let Some(code) = self.exit_code {
            extras.push(format!("exit code {code}"));
        }
        if let Some(sig) = self.signal {
            extras.push(format!("signal {sig}"));
        }
        if let Some(detail) = &self.detail {
            let duplicate_exit = self
                .exit_code
                .is_some_and(|code| detail == &format!("exit status {code}"));
            if !duplicate_exit {
                extras.push(truncate_str(detail, 160));
            }
        }
        if extras.is_empty() {
            self.status.as_str().to_owned()
        } else {
            format!("{} ({})", self.status, extras.join(": "))
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema, PartialEq)]
pub struct ChainInfo {
    pub after_job_id: String,
    pub after_run_id: String,
    pub on: Trigger,
    /// Upstream hops from the root task (1 for a direct child, 2 for a nested child, ...).
    pub depth: u32,
    pub root_job_id: String,
    pub root_run_id: String,
    pub state: LinkState,
    /// Timestamp (ms) when upstream matched and released this job to its execution queue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream_outcome: Option<FailureCause>,
    /// Originating non-matching upstream task when skipped, preserved across nested chains.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_cause: Option<FailureCause>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ChainSkip {
    pub state: LinkState,
    pub required: Trigger,
    pub upstream: FailureCause,
    pub root_cause: FailureCause,
}

pub(crate) struct AdmissionPlan {
    after_job_id: String,
    after_run_id: String,
    on: Trigger,
    depth: u32,
    root_job_id: String,
    root_run_id: String,
    state: LinkState,
    ready_at: Option<i64>,
    upstream_outcome: Option<FailureCause>,
}
impl AdmissionPlan {
    pub(crate) fn record_tx(self, tx: &Connection, job_id: &str, run_id: &str) -> Result<()> {
        let outcome_json = self
            .upstream_outcome
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        tx.execute(
            "INSERT INTO job_chains(job_id,run_id,after_job_id,after_run_id,trigger_on,depth,root_job_id,root_run_id,state,ready_at,upstream_outcome,root_cause)
             VALUES(?,?,?,?,?,?,?,?,?,?,?,NULL)",
            params![
                job_id,
                run_id,
                self.after_job_id,
                self.after_run_id,
                self.on.as_str(),
                self.depth,
                self.root_job_id,
                self.root_run_id,
                self.state.as_str(),
                self.ready_at,
                outcome_json,
            ],
        )?;
        if self.state == LinkState::Satisfied
            && let Some(outcome) = &self.upstream_outcome
        {
            insert_event(
                tx,
                job_id,
                run_id,
                "chain_ready",
                json!({
                    "upstream_job_id": self.after_job_id,
                    "upstream_run_id": self.after_run_id,
                    "upstream_status": outcome.status,
                    "on": self.on,
                    "upstream_outcome": outcome,
                }),
            )?;
        }
        Ok(())
    }
}

pub(crate) fn plan_admit(
    tx: &Connection,
    spec: &StartSpec,
    queue_timeout: u64,
    at: i64,
) -> Result<Option<AdmissionPlan>> {
    let Some(after) = &spec.after else {
        return Ok(None);
    };
    let (after_job_id, after_run_id) = after.pinned()?;
    let upstream = read_job(tx, after_job_id)
        .with_context(|| format!("upstream job {after_job_id} not found"))?;
    ensure!(
        upstream.run_id == after_run_id,
        "upstream run_id {} does not match job {} (current run {})",
        after_run_id,
        after_job_id,
        upstream.run_id
    );
    let (depth, root_job_id, root_run_id) = if let Some(parent) = read(tx, &upstream.job_id)? {
        (parent.depth + 1, parent.root_job_id, parent.root_run_id)
    } else {
        (1, upstream.job_id.clone(), upstream.run_id.clone())
    };
    ensure!(
        depth <= MAX_DEPTH,
        "task chain depth limit ({MAX_DEPTH}) reached"
    );
    if !upstream.status.is_terminal() {
        ensure!(
            queue_timeout > 0,
            "chained jobs waiting on an active upstream cannot disable queueing (queue_timeout_seconds=0)"
        );
        return Ok(Some(AdmissionPlan {
            after_job_id: upstream.job_id,
            after_run_id: upstream.run_id,
            on: after.on,
            depth,
            root_job_id,
            root_run_id,
            state: LinkState::Waiting,
            ready_at: None,
            upstream_outcome: None,
        }));
    }
    let outcome = FailureCause::from_job(&upstream);
    if after.on.matches(upstream.status) {
        return Ok(Some(AdmissionPlan {
            after_job_id: upstream.job_id,
            after_run_id: upstream.run_id,
            on: after.on,
            depth,
            root_job_id,
            root_run_id,
            state: LinkState::Satisfied,
            ready_at: Some(at),
            upstream_outcome: Some(outcome),
        }));
    }
    if let Some(root) = upstream.chain.as_ref().and_then(|c| c.root_cause.as_ref()) {
        bail!(
            "upstream job {} already ended as {} (root cause: job {} {}); required {}",
            upstream.job_id,
            upstream.status,
            root.job_id,
            root.summary_phrase(),
            after.on
        );
    }
    bail!(
        "upstream job {} already ended as {}; required {}",
        upstream.job_id,
        outcome.summary_phrase(),
        after.on
    );
}

pub(crate) fn read(db: &Connection, job_id: &str) -> Result<Option<ChainInfo>> {
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 21 {
        return Ok(None);
    }
    let row = db
        .query_row(
            "SELECT after_job_id,after_run_id,trigger_on,depth,root_job_id,root_run_id,state,ready_at,upstream_outcome,root_cause
             FROM job_chains WHERE job_id=?",
            [job_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, u32>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, Option<i64>>(7)?,
                    r.get::<_, Option<String>>(8)?,
                    r.get::<_, Option<String>>(9)?,
                ))
            },
        )
        .optional()?;
    let Some((
        after_job_id,
        after_run_id,
        trigger_on,
        depth,
        root_job_id,
        root_run_id,
        state,
        ready_at,
        upstream_outcome,
        root_cause,
    )) = row
    else {
        return Ok(None);
    };
    Ok(Some(ChainInfo {
        after_job_id,
        after_run_id,
        on: trigger_on.parse()?,
        depth,
        root_job_id,
        root_run_id,
        state: state.parse()?,
        ready_at,
        upstream_outcome: upstream_outcome
            .map(|raw| serde_json::from_str(&raw))
            .transpose()?,
        root_cause: root_cause
            .map(|raw| serde_json::from_str(&raw))
            .transpose()?,
    }))
}

pub(crate) fn downstream(db: &Connection, job_id: &str) -> Result<Vec<Value>> {
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 21 {
        return Ok(vec![]);
    }
    let mut q = db.prepare(
        "SELECT c.job_id,c.run_id,c.trigger_on,c.depth,c.state,c.ready_at,c.root_cause
         FROM job_chains c LEFT JOIN jobs j ON j.id=c.job_id
         WHERE c.after_job_id=?
         ORDER BY coalesce(j.rowid,c.rowid) LIMIT ?",
    )?;
    let rows = q
        .query_map(params![job_id, DOWNSTREAM_LIMIT as i64], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, u32>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<i64>>(5)?,
                r.get::<_, Option<String>>(6)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    let mut items = Vec::with_capacity(rows.len());
    for (child_id, run_id, trigger_on, depth, state, ready_at, root_cause) in rows {
        let child = read_job(db, &child_id).ok();
        let root_cause: Option<FailureCause> = root_cause
            .map(|raw| serde_json::from_str(&raw))
            .transpose()?;
        let mut entry = json!({
            "job_id": child_id,
            "run_id": run_id,
            "on": trigger_on,
            "depth": depth,
            "state": state,
        });
        if let Some(ready_at) = ready_at {
            entry["ready_at"] = json!(ready_at);
        }
        if let Some(cause) = root_cause {
            entry["root_cause"] = json!(cause);
        }
        if let Some(child) = child {
            entry["status"] = json!(child.status);
            entry["task_type"] = json!(child.task_type());
            if let Some(title) = child.title {
                entry["title"] = json!(title);
            }
            if let Some(exit_code) = child.exit_code {
                entry["exit_code"] = json!(exit_code);
            }
        }
        items.push(entry);
    }
    Ok(items)
}

pub(crate) fn on_finish_self_tx(
    tx: &Connection,
    job_id: &str,
    skip: Option<&ChainSkip>,
) -> Result<()> {
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 21 {
        return Ok(());
    }
    if let Some(skip) = skip {
        tx.execute(
            "UPDATE job_chains SET state='skipped',upstream_outcome=?,root_cause=? WHERE job_id=? AND state='waiting'",
            params![
                serde_json::to_string(&skip.upstream)?,
                serde_json::to_string(&skip.root_cause)?,
                job_id,
            ],
        )?;
    } else {
        tx.execute(
            "UPDATE job_chains SET state='cancelled' WHERE job_id=? AND state='waiting'",
            [job_id],
        )?;
    }
    Ok(())
}

pub(crate) fn waiting_children_tx(
    tx: &Connection,
    job_id: &str,
    run_id: &str,
) -> Result<Vec<(String, String, Trigger)>> {
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 21 {
        return Ok(vec![]);
    }
    let mut q = tx.prepare(
        "SELECT c.job_id,c.run_id,c.trigger_on
         FROM job_chains c JOIN jobs j ON j.id=c.job_id
         WHERE c.after_job_id=? AND c.after_run_id=? AND c.state='waiting' AND j.status='queued'
         ORDER BY j.rowid",
    )?;
    let rows = q
        .query_map(params![job_id, run_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    rows.into_iter()
        .map(|(job_id, run_id, on)| Ok((job_id, run_id, on.parse()?)))
        .collect()
}

pub(crate) fn satisfy_child_tx(
    tx: &Connection,
    child_job_id: &str,
    child_run_id: &str,
    on: Trigger,
    upstream: &FailureCause,
    at: i64,
) -> Result<bool> {
    let changed = tx.execute(
        "UPDATE job_chains SET state='satisfied',ready_at=?,upstream_outcome=? WHERE job_id=? AND run_id=? AND state='waiting'",
        params![
            at,
            serde_json::to_string(upstream)?,
            child_job_id,
            child_run_id
        ],
    )?;
    if changed == 1 {
        insert_event(
            tx,
            child_job_id,
            child_run_id,
            "chain_ready",
            json!({
                "upstream_job_id": upstream.job_id,
                "upstream_run_id": upstream.run_id,
                "upstream_status": upstream.status,
                "on": on,
                "upstream_outcome": upstream,
            }),
        )?;
        Ok(true)
    } else {
        Ok(false)
    }
}

pub(crate) fn skip_detail(
    upstream: &FailureCause,
    root_cause: &FailureCause,
    required: Trigger,
) -> String {
    if root_cause.job_id == upstream.job_id && root_cause.run_id == upstream.run_id {
        format!(
            "upstream job {} ended as {} (required {}); downstream command was not started",
            upstream.job_id,
            upstream.summary_phrase(),
            required
        )
    } else {
        format!(
            "upstream job {} ended as {} (root cause: job {} {}; required {}); downstream command was not started",
            upstream.job_id,
            upstream.status,
            root_cause.job_id,
            root_cause.summary_phrase(),
            required
        )
    }
}

/// Fence waiting chain links during backup restore before orphaning unfinished
/// jobs so restore never releases downstream commands or fabricates skips.
pub(crate) fn restore_fence(tx: &Connection) -> Result<()> {
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 21 {
        return Ok(());
    }
    tx.execute(
        "UPDATE job_chains SET state='cancelled' WHERE state='waiting'",
        [],
    )?;
    Ok(())
}

fn bounded_detail(detail: &str) -> Option<String> {
    let trimmed = detail.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(truncate_str(trimmed, DETAIL_LIMIT))
    }
}

fn truncate_str(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let mut end = max_bytes.saturating_sub(1);
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}
