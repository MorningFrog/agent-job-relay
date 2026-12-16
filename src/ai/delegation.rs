use super::*;
use crate::{
    config::Config,
    core::{CommandSpec, Job, StartSpec},
    storage::{Store, insert_event},
};
use anyhow::{Context, bail};
use rmcp::schemars;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

#[derive(
    Clone,
    Copy,
    Debug,
    Serialize,
    Deserialize,
    PartialEq,
    Eq,
    Default,
    schemars::JsonSchema,
    clap::ValueEnum,
)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    #[default]
    ReadOnly,
    WorkspaceEdit,
    Isolated,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub tool: String,
    pub instance: Option<String>,
    #[serde(default)]
    pub model: String,
    pub effort: Option<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Task {
    /// Only attest an explicit user request for this target, context and permissions.
    pub user_authorized: bool,
    #[serde(default)]
    pub target: Target,
    /// For a pinned follow-up, omit target and provide the previous completed AJR job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_job: Option<String>,
    /// Ordered user-approved alternatives, considered only before admission.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<Target>,
    /// Use the configured model for this task name instead of specifying a model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preference: Option<String>,
    pub prompt: String,
    #[serde(default)]
    pub mode: Mode,
    pub context: Option<String>,
    pub base_commit: Option<String>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub write_paths: Vec<String>,
    #[serde(default)]
    pub git_commit: bool,
    pub request_id: Option<String>,
    pub job_limit: Option<u32>,
}
impl Task {
    pub(crate) fn validate(&self, spec: &StartSpec) -> Result<()> {
        ensure!(
            self.user_authorized,
            "explicit user authorization required for delegation"
        );
        ensure!(
            std::env::var_os("AJR_AI_CHILD").is_none(),
            "nested AI delegation is disabled"
        );
        ensure!(
            spec.env.is_empty() && spec.monitor_rules.is_empty(),
            "AI tasks cannot override environment or install output rules"
        );
        ensure!(
            spec.idempotency_key.is_some() && spec.timeout_seconds.is_some(),
            "AI delegation requires idempotency_key and timeout_seconds"
        );
        ensure!(
            !self.prompt.trim().is_empty()
                && self.prompt.len() <= 32768
                && !self.prompt.contains('\0'),
            "invalid AI prompt"
        );
        ensure!(
            self.context.as_ref().is_none_or(|s| s.len() <= 16384)
                && self.files.len() + self.write_paths.len() <= 64,
            "handoff too large"
        );
        ensure!(
            self.mode != Mode::ReadOnly || (!self.git_commit && self.write_paths.is_empty()),
            "read-only tasks cannot authorize edits"
        );
        ensure!(
            self.alternatives.len() <= 7,
            "at most eight authorized candidates"
        );
        if let Some(job) = &self.previous_job {
            crate::core::validate_id(job)?;
            ensure!(
                self.target == Target::default()
                    && self.alternatives.is_empty()
                    && self.preference.is_none(),
                "follow-ups cannot replace the target"
            );
        } else {
            ensure!(
                !self.target.tool.is_empty()
                    && (self.preference.is_some() == self.target.model.is_empty()),
                "specify a tool and either model or preference"
            );
        }
        if let Some(id) = &self.request_id {
            allowed_name(id)?;
        }
        ensure!(
            (1..=64).contains(&self.job_limit.unwrap_or(1))
                && (self.job_limit.is_none() || self.request_id.is_some()),
            "job_limit requires a request_id and must be 1..64"
        );
        if let Some(base) = &self.base_commit {
            ensure!(
                matches!(base.len(), 40 | 64) && base.bytes().all(|b| b.is_ascii_hexdigit()),
                "base_commit must be a full Git object ID"
            );
        }
        for path in self.files.iter().chain(&self.write_paths) {
            ensure!(
                !path.is_empty()
                    && path.len() <= 1024
                    && !path.contains(['\0', '\n', '\r', '\\'])
                    && std::path::Path::new(path)
                        .components()
                        .all(|p| matches!(p, std::path::Component::Normal(_))),
                "use repository-relative file paths"
            );
        }
        Ok(())
    }
    pub fn spec(self, cwd: PathBuf, key: String, seconds: u64) -> StartSpec {
        StartSpec {
            command: CommandSpec::Agent {
                task: Box::new(self),
            },
            cwd,
            env: Default::default(),
            timeout_seconds: Some(seconds),
            queue_timeout_seconds: None,
            session: None,
            idempotency_key: Some(key),
            monitor_rules: vec![],
            title: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Plan {
    pub binary: Instance,
    pub model: String,
    pub effort: Option<String>,
    pub version: String,
    pub concurrency: u32,
    pub mode: Mode,
    pub session_id: Option<String>,
    pub worktree: Option<PathBuf>,
}
impl Plan {
    pub fn verify(&self, config: &Config) -> Result<()> {
        let policy = catalog::settings(config, &self.binary.tool)?;
        ensure!(
            !policy.disabled && (policy.allow.is_empty() || policy.allow.contains(&self.model)),
            "AI tool or model disabled"
        );
        let file = std::fs::File::open(&self.binary.path)?;
        ensure!(
            crate::platform::file_identity(&file)?.stamp == self.binary.stamp
                && catalog::profile(&self.binary.tool) == self.binary.profile,
            "tool executable or profile changed; refusing launch"
        );
        Ok(())
    }
}
async fn resolve(config: &Config, target: &Target, mode: Mode) -> Result<Plan> {
    let policy = catalog::settings(config, &target.tool)?;
    ensure!(!policy.disabled, "tool disabled");
    let installed = catalog::instances(&target.tool, &policy)?;
    let binary = if let Some(id) = &target.instance {
        installed.into_iter().find(|i| i.instance == *id)
    } else {
        installed
            .into_iter()
            .next()
            .filter(|i| policy.path.as_ref().is_none_or(|p| p == &i.path))
    }
    .context("selected AI CLI instance unavailable")?;
    let listing = catalog::fetch(config, &binary, false).await?;
    let matches: Vec<_> = listing
        .models
        .iter()
        .filter(|m| m.matches(&target.model, target.effort.as_deref()))
        .collect();
    let [m] = matches.as_slice() else {
        bail!("unknown or ambiguous model/effort; select one native ID from ai_models")
    };
    let plan = Plan {
        model: m.id.clone(),
        effort: target
            .effort
            .clone()
            .or_else(|| (m.efforts.len() == 1).then(|| m.efforts[0].clone())),
        binary,
        version: listing.version,
        concurrency: policy.concurrency.unwrap_or(2),
        mode,
        session_id: None,
        worktree: None,
    };
    plan.verify(config)?;
    Ok(plan)
}

// Never probe while holding the admission transaction. The authoritative key and scope
// checks still run inside it, including when two new submissions race.
pub(crate) async fn prepare(store: &Store, spec: &StartSpec) -> Result<Option<Plan>> {
    let CommandSpec::Agent { task } = &spec.command else {
        return Ok(None);
    };
    let key = spec.idempotency_key.clone();
    if store.read(move|db|Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE idem=?1 UNION ALL SELECT 1 FROM archive_jobs WHERE idem=?1)",[key],|r|r.get::<_,bool>(0))?)).await?{return Ok(None)}
    if let Some(id) = &task.previous_job {
        let prev = store.status(id.clone()).await?;
        ensure!(
            prev.status == crate::core::JobState::Completed
                && prev.cwd == spec.cwd
                && prev.session == spec.session,
            "follow-up requires the same origin and workspace and a completed AI run"
        );
        let mut plan = pinned(&prev)?;
        ensure!(
            plan.mode == task.mode,
            "follow-up workspace mode must match the previous job"
        );
        let session = prev.ai.as_ref().unwrap()["result"]["session_id"]
            .as_str()
            .context("no verified target session")?;
        validate_session(&plan.binary.tool, session)?;
        plan.session_id = Some(session.to_owned());
        plan.verify(&store.config)?;
        let policy = catalog::settings(&store.config, &plan.binary.tool)?;
        ensure!(
            catalog::instances(&plan.binary.tool, &policy)?.contains(&plan.binary),
            "original CLI installation unavailable"
        );
        plan.concurrency = policy.concurrency.unwrap_or(2);
        return Ok(Some(plan));
    }
    let mut primary = task.target.clone();
    if let Some(preference) = &task.preference {
        primary.model = catalog::settings(&store.config, &primary.tool)?
            .preferences
            .get(preference)
            .context("unknown task preference")?
            .clone();
    }
    let mut reasons = Vec::new();
    for target in std::iter::once(&primary).chain(&task.alternatives) {
        match resolve(&store.config, target, task.mode).await {
            Ok(plan) => return Ok(Some(plan)),
            Err(e) => reasons.push(e.to_string()),
        }
    }
    bail!("no authorized candidate available: {}", reasons.join(", "))
}
pub(crate) fn admit(
    tx: &Connection,
    spec: &StartSpec,
    plan: Option<Plan>,
    j: &str,
    r: &str,
) -> Result<()> {
    let CommandSpec::Agent { task } = &spec.command else {
        return Ok(());
    };
    let mut plan = plan.context("missing pinned AI plan")?;
    if task.mode == Mode::Isolated && plan.worktree.is_none() {
        plan.worktree = Some(
            spec.cwd
                .parent()
                .context("workspace has no parent")?
                .join(format!("ajr-worktree-{r}")),
        );
    }
    if let Some(id) = &task.request_id {
        let limit = task.job_limit.unwrap_or(1);
        let scope = serde_json::to_string(&(&spec.session, &spec.cwd, limit))?;
        ensure!(tx.execute("INSERT INTO ai_requests VALUES(?,?,1) ON CONFLICT(id) DO UPDATE SET used=used+1 WHERE scope=excluded.scope AND used<?",params![id,scope,limit])?==1,"AI request scope changed or job budget exhausted");
    }
    let mut count = 0;
    let mut q=tx.prepare("SELECT j.spec,e.payload FROM jobs j JOIN events e ON e.run_id=j.run_id AND e.kind='ai_target' WHERE j.status IN ('queued','launching','running')")?;
    let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (raw, p) = row?;
        let active: StartSpec = serde_json::from_str(&raw)?;
        let other: Plan = serde_json::from_str(&p)?;
        if plan.session_id.is_some()
            && plan.session_id == other.session_id
            && plan.binary == other.binary
        {
            bail!("target session already has an active continuation");
        }
        if plan.binary.tool == other.binary.tool {
            count += 1;
        }
        let cwd = plan.worktree.as_ref().unwrap_or(&spec.cwd);
        let other_cwd = other.worktree.as_ref().unwrap_or(&active.cwd);
        if (cwd.starts_with(other_cwd) || other_cwd.starts_with(cwd))
            && (task.mode != Mode::ReadOnly || other.mode != Mode::ReadOnly)
        {
            bail!("overlapping workspace has an active AI task; use separate worktrees or wait");
        }
    }
    ensure!(count < plan.concurrency, "AI concurrency limit reached");
    insert_event(tx, j, r, "ai_target", json!(plan))?;
    Ok(())
}
pub(crate) fn record(db: &Connection, run: &str) -> Result<Value> {
    let mut data = json!({"untrusted_output":true});
    let mut stmt = db.prepare(
        "SELECT kind,payload FROM events WHERE run_id=? AND kind IN ('ai_target','ai_result')",
    )?;
    for row in stmt.query_map([run], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (kind, p) = row?;
        data[&kind[3..]] = serde_json::from_str(&p)?;
    }
    Ok(data)
}
pub(crate) fn pinned(job: &Job) -> Result<Plan> {
    Ok(serde_json::from_value(
        job.ai.as_ref().context("missing AI record")?["target"].clone(),
    )?)
}

fn validate_session(tool: &str, id: &str) -> Result<()> {
    if tool == "opencode" {
        ensure!(
            id.starts_with("ses_")
                && id.len() > 4
                && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
            "invalid OpenCode session"
        );
    } else {
        ensure!(
            uuid::Uuid::parse_str(id)?.to_string() == id,
            "expected a canonical session UUID"
        );
    }
    Ok(())
}
