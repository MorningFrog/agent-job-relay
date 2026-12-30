//! Multi-predecessor DAG dependencies and lightweight workflow groups.
//! Every job stays an independent Job/Run with its own queue, logs, timeout and
//! stop semantics; DAG resolution and workflow completion commit inside `finish_tx`.
use crate::{
    core::{Job, JobState, StartSpec, id, now, validate_id},
    storage::{insert_event, read_job},
};
use anyhow::{Context, Result, bail, ensure};
use rmcp::schemars;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

pub const MAX_DEPTH: u32 = 16;
pub const MAX_DEPS: usize = 16;
const DETAIL_LIMIT: usize = 512;
const DOWNSTREAM_LIMIT: usize = 64;

#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[schemars(rename = "ChainTrigger")]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    #[default]
    Completed,
    Failed,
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
            _ => bail!("unknown trigger '{value}'; expected completed, failed or terminal"),
        }
    }
}

#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum JoinMode {
    #[default]
    All,
    Any,
}
impl JoinMode {
    pub fn is_default(&self) -> bool {
        matches!(self, Self::All)
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Any => "any",
        }
    }
}
impl std::str::FromStr for JoinMode {
    type Err = anyhow::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "all" => Ok(Self::All),
            "any" => Ok(Self::Any),
            _ => bail!("unknown join mode '{value}'; expected all or any"),
        }
    }
}

#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum NotifyMode {
    #[default]
    Workflow,
    Job,
}
impl NotifyMode {
    pub fn is_default(&self) -> bool {
        matches!(self, Self::Workflow)
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Workflow => "workflow",
            Self::Job => "job",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, schemars::JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct WorkflowSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 80))]
    pub title: Option<String>,
    /// Stop remaining active/waiting workflow steps if any step fails, times out or orphans.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fail_fast: bool,
    /// `workflow` (default: one merged wake at completion) or `job` (per-job).
    #[serde(default, skip_serializing_if = "NotifyMode::is_default")]
    pub notify: NotifyMode,
}
impl WorkflowSpec {
    pub fn validate(&self) -> Result<()> {
        if let Some(title) = &self.title {
            ensure!(
                !title.is_empty()
                    && title.trim() == title
                    && title.chars().count() <= 80
                    && !title.chars().any(char::is_control),
                "workflow title must be 1..80 characters without surrounding whitespace or control characters"
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DepSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 128))]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Trigger::is_default")]
    pub on: Trigger,
}
impl DepSpec {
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

/// Accept `after` as an array `[...]`, a single object `{...}`, or `null`.
pub fn de_deps<'de, D>(deserializer: D) -> std::result::Result<Vec<DepSpec>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        Many(Vec<DepSpec>),
        One(DepSpec),
    }
    match Option::<OneOrMany>::deserialize(deserializer)? {
        None => Ok(Vec::new()),
        Some(OneOrMany::Many(items)) => Ok(items),
        Some(OneOrMany::One(item)) => Ok(vec![item]),
    }
}

pub fn validate_deps(deps: &[DepSpec], join: JoinMode, allow_batch_key: bool) -> Result<()> {
    ensure!(
        deps.len() <= MAX_DEPS,
        "at most {MAX_DEPS} after dependencies"
    );
    ensure!(
        !deps.is_empty() || join == JoinMode::All,
        "after_join requires at least one after dependency"
    );
    let mut seen_jobs = HashSet::new();
    let mut seen_keys = HashSet::new();
    for dep in deps {
        dep.validate(allow_batch_key)?;
        if let Some(job_id) = &dep.job_id {
            ensure!(
                seen_jobs.insert(job_id.as_str()),
                "duplicate after dependency on job {job_id}"
            );
        }
        if let Some(key) = &dep.key {
            ensure!(
                seen_keys.insert(key.as_str()),
                "duplicate after dependency on key '{key}'"
            );
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeState {
    Ready,
    Waiting,
    Satisfied,
    Skipped,
    Cancelled,
}
impl NodeState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Waiting => "waiting",
            Self::Satisfied => "satisfied",
            Self::Skipped => "skipped",
            Self::Cancelled => "cancelled",
        }
    }
}
impl std::str::FromStr for NodeState {
    type Err = anyhow::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "ready" => Ok(Self::Ready),
            "waiting" => Ok(Self::Waiting),
            "satisfied" => Ok(Self::Satisfied),
            "skipped" => Ok(Self::Skipped),
            "cancelled" => Ok(Self::Cancelled),
            _ => bail!("unknown workflow node state: {value}"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EdgeState {
    Waiting,
    Matched,
    Mismatched,
}
impl EdgeState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Matched => "matched",
            Self::Mismatched => "mismatched",
        }
    }
}
impl std::str::FromStr for EdgeState {
    type Err = anyhow::Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "waiting" => Ok(Self::Waiting),
            "matched" => Ok(Self::Matched),
            "mismatched" => Ok(Self::Mismatched),
            _ => bail!("unknown workflow edge state: {value}"),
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
pub struct EdgeInfo {
    pub after_job_id: String,
    pub after_run_id: String,
    pub on: Trigger,
    pub state: EdgeState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<FailureCause>,
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema, PartialEq)]
pub struct DepsInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "JoinMode::is_default")]
    pub join: JoinMode,
    pub depth: u32,
    pub state: NodeState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<EdgeInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_cause: Option<FailureCause>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct SkipInfo {
    pub state: NodeState,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required: Option<Trigger>,
    pub upstream: FailureCause,
    pub root_cause: FailureCause,
}

#[derive(Clone, Debug)]
pub(crate) struct NodeContext {
    pub workflow_id: String,
    pub key: Option<String>,
}

pub(crate) struct AdmissionPlan {
    workflow_id: Option<String>,
    node_key: Option<String>,
    join: JoinMode,
    depth: u32,
    state: NodeState,
    ready_at: Option<i64>,
    edges: Vec<EdgeInfo>,
}

fn evaluate(join: JoinMode, states: &[EdgeState]) -> (bool, bool) {
    let ready = match join {
        JoinMode::All => states.iter().all(|s| *s == EdgeState::Matched),
        JoinMode::Any => states.contains(&EdgeState::Matched),
    };
    let impossible = match join {
        JoinMode::All => states.contains(&EdgeState::Mismatched),
        JoinMode::Any => !states.is_empty() && states.iter().all(|s| *s == EdgeState::Mismatched),
    };
    (ready, impossible)
}

impl AdmissionPlan {
    pub(crate) fn record_tx(self, tx: &Connection, job_id: &str, run_id: &str) -> Result<()> {
        tx.execute(
            "INSERT INTO workflow_nodes(job_id,run_id,workflow_id,node_key,join_mode,depth,state,ready_at,root_cause)
             VALUES(?,?,?,?,?,?,?,?,NULL)",
            params![
                job_id,
                run_id,
                self.workflow_id,
                self.node_key,
                self.join.as_str(),
                self.depth,
                self.state.as_str(),
                self.ready_at,
            ],
        )?;
        for edge in &self.edges {
            let outcome = edge
                .outcome
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?;
            tx.execute(
                "INSERT INTO workflow_edges(job_id,after_job_id,after_run_id,trigger_on,state,outcome)
                 VALUES(?,?,?,?,?,?)",
                params![
                    job_id,
                    edge.after_job_id,
                    edge.after_run_id,
                    edge.on.as_str(),
                    edge.state.as_str(),
                    outcome,
                ],
            )?;
        }
        if self.state == NodeState::Satisfied && !self.edges.is_empty() {
            let satisfied: Vec<_> = self
                .edges
                .iter()
                .filter(|e| e.state == EdgeState::Matched)
                .collect();
            insert_event(
                tx,
                job_id,
                run_id,
                "chain_ready",
                json!({
                    "join": self.join,
                    "edges": satisfied,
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
    wf: Option<NodeContext>,
) -> Result<Option<AdmissionPlan>> {
    if spec.after.is_empty() {
        return Ok(wf.map(|ctx| AdmissionPlan {
            workflow_id: Some(ctx.workflow_id),
            node_key: ctx.key,
            join: JoinMode::All,
            depth: 0,
            state: NodeState::Ready,
            ready_at: Some(at),
            edges: Vec::new(),
        }));
    }
    validate_deps(&spec.after, spec.after_join, false)?;
    let mut depth = 0u32;
    let mut edges = Vec::with_capacity(spec.after.len());
    let mut first_mismatch: Option<(Trigger, FailureCause, Option<FailureCause>)> = None;

    for dep in &spec.after {
        let (after_job_id, after_run_id) = dep.pinned()?;
        let upstream = read_job(tx, after_job_id)
            .with_context(|| format!("upstream job {after_job_id} not found"))?;
        ensure!(
            upstream.run_id == after_run_id,
            "upstream run_id {} does not match job {} (current run {})",
            after_run_id,
            after_job_id,
            upstream.run_id
        );
        let parent_depth = read_depth(tx, &upstream.job_id)?;
        depth = depth.max(parent_depth + 1);
        ensure!(
            depth <= MAX_DEPTH,
            "workflow dependency depth limit ({MAX_DEPTH}) reached"
        );
        let (edge_state, outcome) = if !upstream.status.is_terminal() {
            (EdgeState::Waiting, None)
        } else {
            let cause = FailureCause::from_job(&upstream);
            if dep.on.matches(upstream.status) {
                (EdgeState::Matched, Some(cause))
            } else {
                if first_mismatch.is_none() {
                    let root = upstream.deps.as_ref().and_then(|d| d.root_cause.clone());
                    first_mismatch = Some((dep.on, cause.clone(), root));
                }
                (EdgeState::Mismatched, Some(cause))
            }
        };
        edges.push(EdgeInfo {
            after_job_id: upstream.job_id,
            after_run_id: upstream.run_id,
            on: dep.on,
            state: edge_state,
            outcome,
        });
    }

    let states: Vec<_> = edges.iter().map(|e| e.state).collect();
    let (ready, impossible) = evaluate(spec.after_join, &states);
    if impossible {
        if let Some((required, outcome, Some(root))) = first_mismatch {
            bail!(
                "upstream job {} already ended as {} (root cause: job {} {}); required {}",
                outcome.job_id,
                outcome.status,
                root.job_id,
                root.summary_phrase(),
                required
            );
        }
        if let Some((required, outcome, None)) = first_mismatch {
            bail!(
                "upstream job {} already ended as {}; required {}",
                outcome.job_id,
                outcome.summary_phrase(),
                required
            );
        }
        bail!("upstream dependencies cannot be satisfied");
    }
    let (state, ready_at) = if ready {
        (NodeState::Satisfied, Some(at))
    } else {
        ensure!(
            queue_timeout > 0,
            "dependent jobs waiting on an active upstream cannot disable queueing (queue_timeout_seconds=0)"
        );
        (NodeState::Waiting, None)
    };
    Ok(Some(AdmissionPlan {
        workflow_id: wf.as_ref().map(|c| c.workflow_id.clone()),
        node_key: wf.and_then(|c| c.key),
        join: spec.after_join,
        depth,
        state,
        ready_at,
        edges,
    }))
}

pub(crate) fn create_workflow_tx(
    tx: &Connection,
    spec: &WorkflowSpec,
    session_key: Option<&str>,
    at: i64,
) -> Result<String> {
    spec.validate()?;
    let wf_id = id();
    tx.execute(
        "INSERT INTO workflows(id,title,session_key,fail_fast,notify,status,created,updated,ended)
         VALUES(?,?,?,?,?,'running',?,?,NULL)",
        params![
            wf_id,
            spec.title,
            session_key,
            i64::from(spec.fail_fast),
            spec.notify.as_str(),
            at,
            at,
        ],
    )?;
    Ok(wf_id)
}

pub(crate) fn existing_workflow_tx(
    tx: &Connection,
    first_key: &str,
    spec: &WorkflowSpec,
) -> Result<Option<String>> {
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 21 {
        return Ok(None);
    }
    let row = tx
        .query_row(
            "SELECT w.id,w.title,w.fail_fast,w.notify
             FROM workflow_nodes n
             JOIN workflows w ON w.id=n.workflow_id
             WHERE n.job_id IN (
                 SELECT id FROM jobs WHERE idem=?1
                 UNION ALL
                 SELECT id FROM archive_jobs WHERE idem=?1
             )
             LIMIT 1",
            [first_key],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, i64>(2)? != 0,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((wf_id, title, fail_fast, notify)) = row else {
        return Ok(None);
    };
    ensure!(
        title == spec.title
            && fail_fast == spec.fail_fast
            && (notify == spec.notify.as_str() || notify == "none"),
        "idempotency key already belongs to a workflow with different settings"
    );
    Ok(Some(wf_id))
}

fn read_depth(db: &Connection, job_id: &str) -> Result<u32> {
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 21 {
        return Ok(0);
    }
    Ok(db
        .query_row(
            "SELECT depth FROM workflow_nodes WHERE job_id=?",
            [job_id],
            |r| r.get::<_, u32>(0),
        )
        .optional()?
        .unwrap_or(0))
}

pub(crate) fn read(db: &Connection, job_id: &str) -> Result<Option<DepsInfo>> {
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 21 {
        return Ok(None);
    }
    let row = db
        .query_row(
            "SELECT workflow_id,node_key,join_mode,depth,state,ready_at,root_cause
             FROM workflow_nodes WHERE job_id=?",
            [job_id],
            |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, u32>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                ))
            },
        )
        .optional()?;
    let Some((workflow_id, key, join_mode, depth, state, ready_at, root_cause)) = row else {
        return Ok(None);
    };
    let mut q = db.prepare(
        "SELECT after_job_id,after_run_id,trigger_on,state,outcome
         FROM workflow_edges WHERE job_id=? ORDER BY rowid",
    )?;
    let edges = q
        .query_map([job_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .map(|(after_job_id, after_run_id, on, st, outcome)| {
            Ok(EdgeInfo {
                after_job_id,
                after_run_id,
                on: on.parse()?,
                state: st.parse()?,
                outcome: outcome.map(|raw| serde_json::from_str(&raw)).transpose()?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Some(DepsInfo {
        workflow_id,
        key,
        join: join_mode.parse()?,
        depth,
        state: state.parse()?,
        ready_at,
        edges,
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
        "SELECT e.job_id,n.run_id,e.trigger_on,n.depth,n.state,n.ready_at,n.root_cause,n.node_key
         FROM workflow_edges e
         JOIN workflow_nodes n ON n.job_id=e.job_id
         LEFT JOIN jobs j ON j.id=e.job_id
         WHERE e.after_job_id=?
         ORDER BY coalesce(j.rowid,n.rowid) LIMIT ?",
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
                r.get::<_, Option<String>>(7)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    let mut items = Vec::with_capacity(rows.len());
    for (child_id, run_id, on, depth, state, ready_at, root_cause, key) in rows {
        let child = read_job(db, &child_id).ok();
        let root_cause: Option<FailureCause> = root_cause
            .map(|raw| serde_json::from_str(&raw))
            .transpose()?;
        let mut entry = json!({
            "job_id": child_id,
            "run_id": run_id,
            "on": on,
            "depth": depth,
            "state": state,
        });
        if let Some(key) = key {
            entry["key"] = json!(key);
        }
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

/// Inspect a workflow group in one bounded read transaction.
pub(crate) fn inspect_tx(db: &Connection, workflow_id: &str) -> Result<Value> {
    validate_id(workflow_id)?;
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    ensure!(version >= 21, "workflow not found");
    let row = db
        .query_row(
            "SELECT title,session_key,fail_fast,notify,status,created,updated,ended
             FROM workflows WHERE id=?",
            [workflow_id],
            |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, i64>(2)? != 0,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, Option<i64>>(7)?,
                ))
            },
        )
        .optional()?
        .with_context(|| format!("workflow {workflow_id} not found"))?;
    let (title, session_key, fail_fast, notify, status, created, updated, ended) = row;
    let mut q = db.prepare(
        "SELECT job_id,run_id,node_key,join_mode,depth,state,ready_at,root_cause
         FROM workflow_nodes WHERE workflow_id=? ORDER BY rowid",
    )?;
    let nodes = q
        .query_map([workflow_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, u32>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<i64>>(6)?,
                r.get::<_, Option<String>>(7)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);

    let mut counts = HashMap::<&'static str, u64>::new();
    let mut steps = Vec::with_capacity(nodes.len());
    let mut first_failed: Option<(String, Option<String>, Option<i32>)> = None;

    for (job_id, run_id, key, join_mode, depth, node_state, ready_at, root_cause) in nodes {
        let job = read_job(db, &job_id)?;
        let skipped = node_state == "skipped";
        if skipped {
            *counts.entry("skipped").or_insert(0) += 1;
        } else if node_state == "waiting" && job.status == JobState::Queued {
            *counts.entry("waiting").or_insert(0) += 1;
        } else {
            *counts.entry(job.status.as_str()).or_insert(0) += 1;
        }
        if first_failed.is_none()
            && matches!(
                job.status,
                JobState::Failed | JobState::Timeout | JobState::Orphaned
            )
        {
            first_failed = Some((job_id.clone(), key.clone(), job.exit_code));
        }
        let mut step = json!({
            "job_id": job_id,
            "run_id": run_id,
            "status": job.status,
            "task_type": job.task_type(),
            "depth": depth,
            "state": node_state,
        });
        if let Some(key) = key {
            step["key"] = json!(key);
        }
        if let Some(title) = job.title {
            step["title"] = json!(title);
        }
        if join_mode != "all" {
            step["join"] = json!(join_mode);
        }
        if let Some(code) = job.exit_code {
            step["exit_code"] = json!(code);
        }
        if let Some(sig) = job.signal {
            step["signal"] = json!(sig);
        }
        if let Some((s, e)) = job.run.started_at.zip(job.run.ended_at) {
            step["elapsed_seconds"] = json!(e.saturating_sub(s).max(0) / 1000);
        }
        if let Some(ready_at) = ready_at {
            step["ready_at"] = json!(ready_at);
        }
        if let Some(cause) = root_cause
            .map(|raw| serde_json::from_str::<FailureCause>(&raw))
            .transpose()?
        {
            step["root_cause"] = json!(cause);
        } else if !skipped
            && job.status != JobState::Completed
            && let Some(detail) = job.detail
        {
            step["detail"] = json!(truncate_str(&detail, 256));
        }
        let mut eq = db.prepare(
            "SELECT after_job_id,trigger_on,state FROM workflow_edges WHERE job_id=? ORDER BY rowid",
        )?;
        let dep_rows: Vec<Value> = eq
            .query_map([&job_id], |r| {
                Ok(json!({
                    "after_job_id": r.get::<_, String>(0)?,
                    "on": r.get::<_, String>(1)?,
                    "state": r.get::<_, String>(2)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if !dep_rows.is_empty() {
            step["edges"] = json!(dep_rows);
        }
        steps.push(step);
    }

    let mut counts_obj = serde_json::Map::new();
    counts_obj.insert("total".into(), json!(steps.len()));
    for name in [
        "completed",
        "running",
        "launching",
        "queued",
        "waiting",
        "failed",
        "timeout",
        "orphaned",
        "skipped",
        "cancelled",
    ] {
        if let Some(n) = counts.get(name).copied().filter(|n| *n > 0) {
            counts_obj.insert(name.into(), json!(n));
        }
    }

    let elapsed_seconds = ended.unwrap_or_else(now).saturating_sub(created).max(0) / 1000;
    let mut wf = json!({
        "workflow_id": workflow_id,
        "status": status,
        "notify": notify,
        "fail_fast": fail_fast,
        "counts": Value::Object(counts_obj),
        "created_at": created,
        "updated_at": updated,
        "elapsed_seconds": elapsed_seconds,
    });
    if let Some(title) = title {
        wf["title"] = json!(title);
    }
    if let Some(session_key) = session_key {
        wf["session"] = json!(session_key);
    }
    if let Some(ended) = ended {
        wf["ended_at"] = json!(ended);
    }
    let next_step = match status.as_str() {
        "completed" => "Workflow completed (all steps exit 0). Exit status is sufficient unless specific output was requested; do not read logs.".to_owned(),
        "running" => "Workflow is still running; await its completion notification without polling.".to_owned(),
        _ => {
            if let Some((jid, key, code)) = first_failed {
                let label = key.as_deref().unwrap_or(jid.as_str());
                match code {
                    Some(c) => format!("Workflow {status} at {label} ({jid}, exit {c}). Use job_inspect, job_search_logs or job_logs(tail=true) on the failed job only."),
                    None => format!("Workflow {status} at {label} ({jid}). Use job_inspect, job_search_logs or job_logs(tail=true) on the failed job only."),
                }
            } else {
                format!("Workflow {status}. Inspect individual jobs only if extra evidence is needed.")
            }
        }
    };
    Ok(json!({
        "workflow": wf,
        "steps": steps,
        "next_step": next_step,
    }))
}

/// Compact workflow metadata attached to a single job's inspect view.
pub(crate) fn brief_for_job(db: &Connection, job_id: &str) -> Result<Option<Value>> {
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 21 {
        return Ok(None);
    }
    let wf_id: Option<String> = db
        .query_row(
            "SELECT workflow_id FROM workflow_nodes WHERE job_id=?",
            [job_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let Some(wf_id) = wf_id else {
        return Ok(None);
    };
    let full = inspect_tx(db, &wf_id)?;
    Ok(Some(full["workflow"].clone()))
}

/// Summary attached by `delivery::claim` when delivering a workflow-level completion wake.
pub(crate) fn delivery_summary_tx(db: &Connection, job_id: &str) -> Result<Option<Value>> {
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 21 {
        return Ok(None);
    }
    let row = db
        .query_row(
            "SELECT w.id,w.title,w.status,w.notify,w.created,w.ended
             FROM workflow_nodes n
             JOIN workflows w ON w.id=n.workflow_id
             WHERE n.job_id=?",
            [job_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                ))
            },
        )
        .optional()?;
    let Some((wf_id, title, status, notify, created, ended)) = row else {
        return Ok(None);
    };
    if notify != "workflow" || status == "running" {
        return Ok(None);
    }
    let mut q = db.prepare(
        "SELECT job_id,run_id,node_key FROM workflow_nodes WHERE workflow_id=? ORDER BY rowid",
    )?;
    let members: Vec<Value> = q
        .query_map([&wf_id], |r| {
            let mut m = json!({
                "job_id": r.get::<_, String>(0)?,
                "run_id": r.get::<_, String>(1)?,
            });
            if let Some(key) = r.get::<_, Option<String>>(2)? {
                m["key"] = json!(key);
            }
            Ok(m)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let duration_seconds = ended.map(|e| e.saturating_sub(created).max(0) / 1000);
    let mut wf = json!({
        "workflow_id": wf_id,
        "status": status,
        "total": members.len(),
    });
    if let Some(title) = title {
        wf["title"] = json!(title);
    }
    if let Some(d) = duration_seconds {
        wf["duration_seconds"] = json!(d);
    }
    Ok(Some(json!({
        "workflow": wf,
        "members": members,
    })))
}

/// Stop every unfinished member of a workflow in one transaction, cancelling
/// waiting nodes first so explicit workflow abort does not fire fallback handlers.
pub(crate) fn stop_tx(
    tx: &Connection,
    workflow_id: &str,
    grace: u32,
    notify: bool,
) -> Result<Value> {
    validate_id(workflow_id)?;
    ensure!(grace <= 300, "grace_seconds must be 0..300");
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    ensure!(version >= 21, "workflow not found");
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM workflows WHERE id=?)",
        [workflow_id],
        |r| r.get(0),
    )?;
    ensure!(exists, "workflow {workflow_id} not found");
    if !notify {
        tx.execute(
            "UPDATE workflows SET notify='none' WHERE id=? AND status='running'",
            [workflow_id],
        )?;
    }
    // Fence waiting nodes before stopping running/queued members so `on: failed`
    // or `on: terminal` handlers cannot launch after an explicit workflow stop.
    tx.execute(
        "UPDATE workflow_nodes SET state='cancelled' WHERE workflow_id=? AND state='waiting'",
        [workflow_id],
    )?;
    let mut q =
        tx.prepare("SELECT job_id,run_id FROM workflow_nodes WHERE workflow_id=? ORDER BY rowid")?;
    let members: Vec<(String, String)> = q
        .query_map([workflow_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    if !notify {
        for (job_id, _) in &members {
            let job = read_job(tx, job_id)?;
            if !job.status.is_terminal() {
                crate::monitor::silence_job_tx(tx, job_id)?;
            }
        }
    }
    let mut results = Vec::with_capacity(members.len());
    for (job_id, _) in members {
        let mut job = read_job(tx, &job_id)?;
        let outcome = if job.status.is_terminal() {
            "already_terminal"
        } else {
            crate::monitor::stop_tx(tx, &job_id, grace, "workflow_stop", false)?;
            job = read_job(tx, &job_id)?;
            if job.status.is_terminal() {
                "terminal_observed"
            } else {
                "requested"
            }
        };
        results.push(json!({
            "job_id": job.job_id,
            "run_id": job.run_id,
            "status": job.status,
            "stop_outcome": outcome,
            "observation_only": job.command.observation_only(),
        }));
    }
    let status: String = tx.query_row(
        "SELECT status FROM workflows WHERE id=?",
        [workflow_id],
        |r| r.get(0),
    )?;
    Ok(json!({
        "workflow_id": workflow_id,
        "status": status,
        "results": results,
    }))
}

/// Information about a job's workflow membership checked during `finish_tx`.
pub(crate) struct JobWorkflowMeta {
    pub workflow_id: String,
    pub fail_fast: bool,
    pub notify: String,
}

pub(crate) fn job_workflow_tx(tx: &Connection, job_id: &str) -> Result<Option<JobWorkflowMeta>> {
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 21 {
        return Ok(None);
    }
    tx.query_row(
        "SELECT w.id,w.fail_fast,w.notify
         FROM workflow_nodes n
         JOIN workflows w ON w.id=n.workflow_id
         WHERE n.job_id=?",
        [job_id],
        |r| {
            Ok(JobWorkflowMeta {
                workflow_id: r.get(0)?,
                fail_fast: r.get::<_, i64>(1)? != 0,
                notify: r.get(2)?,
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

pub(crate) fn on_finish_self_tx(
    tx: &Connection,
    job_id: &str,
    skip: Option<&SkipInfo>,
) -> Result<()> {
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 21 {
        return Ok(());
    }
    if let Some(skip) = skip {
        tx.execute(
            "UPDATE workflow_nodes SET state='skipped',root_cause=? WHERE job_id=? AND state IN ('waiting','ready')",
            params![serde_json::to_string(&skip.root_cause)?, job_id],
        )?;
    } else {
        tx.execute(
            "UPDATE workflow_nodes SET state='cancelled' WHERE job_id=? AND state='waiting'",
            [job_id],
        )?;
    }
    Ok(())
}

pub(crate) struct ChildSkip {
    pub job_id: String,
    pub detail: String,
    pub skip: SkipInfo,
}

/// Resolve all outgoing waiting edges from `(job_id, run_id)`. Ready children are
/// marked `satisfied` with `chain_ready`; impossible children are returned for
/// iterative atomic skip in `finish_tx`.
pub(crate) fn resolve_outgoing_tx(
    tx: &Connection,
    job_id: &str,
    run_id: &str,
    state: JobState,
    this_outcome: &FailureCause,
    propagated_root: &FailureCause,
    at: i64,
) -> Result<Vec<ChildSkip>> {
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 21 {
        return Ok(vec![]);
    }
    let mut q = tx.prepare(
        "SELECT e.job_id,e.trigger_on
         FROM workflow_edges e
         WHERE e.after_job_id=? AND e.after_run_id=? AND e.state='waiting'
         ORDER BY e.rowid",
    )?;
    let outgoing: Vec<(String, String)> = q
        .query_map(params![job_id, run_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    if outgoing.is_empty() {
        return Ok(vec![]);
    }
    let outcome_json = serde_json::to_string(this_outcome)?;
    let mut skips = Vec::new();
    for (child_id, trigger_str) in outgoing {
        let trigger: Trigger = trigger_str.parse()?;
        let edge_state = if trigger.matches(state) {
            EdgeState::Matched
        } else {
            EdgeState::Mismatched
        };
        tx.execute(
            "UPDATE workflow_edges SET state=?,outcome=? WHERE job_id=? AND after_job_id=? AND state='waiting'",
            params![edge_state.as_str(), outcome_json, child_id, job_id],
        )?;
        let node = tx
            .query_row(
                "SELECT n.run_id,n.join_mode,n.state,j.status
                 FROM workflow_nodes n JOIN jobs j ON j.id=n.job_id
                 WHERE n.job_id=?",
                [&child_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((child_run_id, join_str, node_state, job_status)) = node else {
            continue;
        };
        if node_state != "waiting" || job_status != "queued" {
            continue;
        }
        let join: JoinMode = join_str.parse()?;
        let mut eq = tx.prepare("SELECT state FROM workflow_edges WHERE job_id=?")?;
        let states: Vec<EdgeState> = eq
            .query_map([&child_id], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .map(|s| s.parse())
            .collect::<Result<Vec<_>>>()?;
        drop(eq);
        let (ready, impossible) = evaluate(join, &states);
        if ready {
            let changed = tx.execute(
                "UPDATE workflow_nodes SET state='satisfied',ready_at=? WHERE job_id=? AND state='waiting'",
                params![at, child_id],
            )?;
            if changed == 1 {
                insert_event(
                    tx,
                    &child_id,
                    &child_run_id,
                    "chain_ready",
                    json!({
                        "join": join,
                        "upstream_job_id": job_id,
                        "upstream_run_id": run_id,
                        "upstream_status": state,
                        "on": trigger,
                        "upstream_outcome": this_outcome,
                    }),
                )?;
            }
        } else if impossible {
            let detail = skip_detail(this_outcome, propagated_root, trigger);
            skips.push(ChildSkip {
                job_id: child_id,
                detail,
                skip: SkipInfo {
                    state: NodeState::Skipped,
                    reason: "upstream_mismatch".into(),
                    required: Some(trigger),
                    upstream: this_outcome.clone(),
                    root_cause: propagated_root.clone(),
                },
            });
        }
    }
    Ok(skips)
}

/// Apply workflow `fail_fast`: cancel queued sibling steps that are not explicit
/// failure/terminal handlers and request graceful stop on running siblings.
pub(crate) fn fail_fast_siblings_tx(
    tx: &Connection,
    workflow_id: &str,
    failed_job_id: &str,
    cause: &FailureCause,
) -> Result<Vec<ChildSkip>> {
    let mut q = tx.prepare(
        "SELECT n.job_id,j.status
         FROM workflow_nodes n
         JOIN jobs j ON j.id=n.job_id
         WHERE n.workflow_id=? AND n.job_id<>?
           AND j.status IN ('queued','launching','running')
           AND NOT EXISTS(
               SELECT 1 FROM workflow_edges e
               WHERE e.job_id=n.job_id AND e.trigger_on IN ('failed','terminal')
           )
         ORDER BY n.rowid",
    )?;
    let siblings: Vec<(String, String)> = q
        .query_map(params![workflow_id, failed_job_id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(q);
    let mut skips = Vec::new();
    for (sib_id, status) in siblings {
        if status == "queued" {
            let detail = format!(
                "workflow fail_fast triggered by job {} {}; sibling command was not started",
                cause.job_id,
                cause.summary_phrase()
            );
            skips.push(ChildSkip {
                job_id: sib_id,
                detail,
                skip: SkipInfo {
                    state: NodeState::Skipped,
                    reason: "fail_fast".into(),
                    required: None,
                    upstream: cause.clone(),
                    root_cause: cause.clone(),
                },
            });
        } else {
            // Launching/running sibling: mark cancel_requested cleanly; its runner owns teardown.
            crate::monitor::stop_tx(tx, &sib_id, 5, "workflow_fail_fast", false)?;
        }
    }
    Ok(skips)
}

/// Finalize a workflow once all its members reach terminal states, and enqueue
/// one merged notification delivery when `notify == 'workflow'`.
pub(crate) fn settle_workflow_tx(
    tx: &Connection,
    workflow_id: &str,
    finishing_job_id: &str,
    finishing_run_id: &str,
    finishing_state: JobState,
    at: i64,
) -> Result<()> {
    let row = tx
        .query_row(
            "SELECT status,notify FROM workflows WHERE id=?",
            [workflow_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?;
    let Some((wf_status, notify)) = row else {
        return Ok(());
    };
    if wf_status != "running" {
        return Ok(());
    }
    let mut q = tx.prepare(
        "SELECT j.status
         FROM workflow_nodes n
         JOIN jobs j ON j.id=n.job_id
         WHERE n.workflow_id=?",
    )?;
    let statuses: Vec<JobState> = q
        .query_map([workflow_id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .map(|s| s.parse())
        .collect::<Result<Vec<_>>>()?;
    drop(q);
    if statuses.is_empty() || statuses.iter().any(|s| !s.is_terminal()) {
        return Ok(());
    }
    let final_status = if statuses.iter().all(|s| *s == JobState::Completed) {
        "completed"
    } else if statuses
        .iter()
        .any(|s| matches!(s, JobState::Failed | JobState::Timeout | JobState::Orphaned))
    {
        "failed"
    } else if statuses.iter().all(|s| *s == JobState::Cancelled) {
        "cancelled"
    } else {
        "mixed"
    };
    let changed = tx.execute(
        "UPDATE workflows SET status=?,updated=?,ended=? WHERE id=? AND status='running'",
        params![final_status, at, at, workflow_id],
    )?;
    if changed == 1 && notify == "workflow" {
        // Pair each delivery with a terminal event on the SAME job as its active
        // target so `t.job_id = e.job_id` always holds across delivery & recovery.
        let mut tq = tx.prepare(
            "SELECT t.id,t.session_key,e.id
             FROM targets t
             JOIN events e ON e.job_id=t.job_id AND e.run_id=?2 AND e.kind=?3
             WHERE t.job_id=?1 AND t.active=1
             ORDER BY e.seq DESC,t.rowid",
        )?;
        let mut pairs: Vec<(String, String, String)> = tq
            .query_map(
                params![finishing_job_id, finishing_run_id, finishing_state.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(tq);
        if pairs.is_empty() {
            let mut fq = tx.prepare(
                "SELECT t.id,t.session_key,e.id
                 FROM workflow_nodes n
                 JOIN jobs j ON j.id=n.job_id
                 JOIN targets t ON t.job_id=n.job_id AND t.active=1
                 JOIN events e ON e.job_id=n.job_id AND e.run_id=j.run_id AND e.kind=j.status
                 WHERE n.workflow_id=?
                 ORDER BY n.rowid DESC,e.seq DESC,t.rowid",
            )?;
            pairs = fq
                .query_map([workflow_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
        }
        let mut seen_sessions = HashSet::new();
        for (target_id, session_key, event_id) in pairs {
            if seen_sessions.insert(session_key) {
                crate::session::enqueue(tx, &event_id, &target_id, at)?;
            }
        }
    }
    Ok(())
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

/// Fence waiting nodes and active workflows during backup restore before orphaning
/// unfinished jobs so restore never releases downstream commands or fires wakes.
pub(crate) fn restore_fence(tx: &Connection) -> Result<()> {
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 21 {
        return Ok(());
    }
    let t = now();
    tx.execute(
        "UPDATE workflows SET status='cancelled',notify='none',updated=?,ended=? WHERE status='running'",
        params![t, t],
    )?;
    tx.execute(
        "UPDATE workflow_nodes SET state='cancelled' WHERE state='waiting'",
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
