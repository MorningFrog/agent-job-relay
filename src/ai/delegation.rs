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
    IsolatedReadOnly,
    /// Use the tool's saved permission in the current workspace only when authorized.
    Configured,
}
impl Mode {
    pub fn read_only(self) -> bool {
        matches!(self, Self::ReadOnly | Self::IsolatedReadOnly)
    }
}
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    Serialize,
    Deserialize,
    PartialEq,
    Eq,
    clap::ValueEnum,
    schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Permission {
    #[default]
    ReadOnly,
    Edit,
    SandboxEdit,
    FullAccess,
    Turbo,
}

impl Permission {
    pub(super) fn supported(tool: &str) -> &'static [Self] {
        use Permission::*;
        match tool {
            "agy" => &[ReadOnly, Edit, SandboxEdit, Turbo],
            "codex" => &[ReadOnly, Edit, FullAccess],
            _ => &[ReadOnly, Edit],
        }
    }

    fn for_mode(mode: Mode) -> Self {
        if mode.read_only() {
            Self::ReadOnly
        } else {
            Self::Edit
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub tool: String,
    pub instance: Option<String>,
    /// Omit with an explicit tool to use its configured model and effort.
    #[serde(default)]
    pub model: String,
    pub effort: Option<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Task {
    /// Only attest an explicit user request for this target, context and permissions.
    #[schemars(extend("const" = true))]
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
    /// Up to 32768 UTF-8 bytes. Refer to local files by path.
    pub prompt: String,
    #[serde(default)]
    pub mode: Mode,
    /// Must match mode. Turbo (agy) and full-access (Codex) require explicit user approval and an explicit value on every task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<Permission>,
    /// Up to 16384 UTF-8 bytes. Prefer files over pasting document contents.
    pub context: Option<String>,
    pub base_commit: Option<String>,
    #[serde(default)]
    pub files: Vec<String>,
    /// Exact repository-relative files, not directories. At most 64 entries across files and write_paths.
    #[serde(default)]
    pub write_paths: Vec<String>,
    #[serde(default)]
    pub git_commit: bool,
    /// Opt-in SHA-256 snapshot verification for non-Git directories (staging or non-Git doc roots).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub snapshot_audit: bool,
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
            "AI prompt must be nonempty, without NUL, and at most 32768 UTF-8 bytes (received {})",
            self.prompt.len()
        );
        let bytes = self.context.as_ref().map_or(0, String::len);
        ensure!(
            bytes <= 16384,
            "context is {bytes} UTF-8 bytes (limit 16384). Pass repository-relative paths in files instead of pasting contents"
        );
        ensure!(
            self.files.len() + self.write_paths.len() <= 64,
            "files and write_paths together allow at most 64 paths"
        );
        ensure!(
            self.mode == Mode::Configured
                || self
                    .permission
                    .is_none_or(|p| (p == Permission::ReadOnly) == self.mode.read_only()),
            "permission conflicts with workspace mode"
        );
        ensure!(
            self.mode != Mode::Configured
                || (self.previous_job.is_none() && self.alternatives.is_empty()),
            "follow-ups and alternatives require explicit permissions"
        );
        ensure!(
            !self.mode.read_only() || (!self.git_commit && self.write_paths.is_empty()),
            "read-only tasks cannot authorize edits"
        );
        if self.snapshot_audit {
            ensure!(
                !self.git_commit && !matches!(self.mode, Mode::Isolated | Mode::IsolatedReadOnly),
                "snapshot_audit cannot use git_commit or isolated worktrees"
            );
            ensure!(
                self.mode.read_only() || !self.write_paths.is_empty(),
                "writable snapshot_audit tasks require explicit write_paths"
            );
            ensure!(
                self.base_commit.is_none(),
                "snapshot_audit cannot pin base_commit"
            );
        }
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
                    && (self.preference.is_none() || self.target.model.is_empty()),
                "specify a tool and at most one of model or preference"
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
            background_server: false,
            after: vec![],
            after_join: Default::default(),
            notify_terminal: true,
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
    #[serde(default)]
    pub permission: Option<Permission>,
    pub session_id: Option<String>,
    pub worktree: Option<PathBuf>,
}
impl Plan {
    pub(super) fn permission(&self) -> Permission {
        self.permission
            .unwrap_or_else(|| Permission::for_mode(self.mode))
    }
    pub fn verify(&self, config: &Config) -> Result<()> {
        if self.binary.tool == "codex" {
            crate::tool_version::CODEX.check(&self.version)?;
        }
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
async fn resolve(config: &Config, target: &Target, task: &Task, primary: bool) -> Result<Plan> {
    let policy = catalog::settings(config, &target.tool)?;
    ensure!(!policy.disabled, "tool disabled");
    let permission = task.permission.unwrap_or_else(|| {
        if task.mode == Mode::Configured {
            policy.default_permission
        } else {
            Permission::for_mode(task.mode)
        }
    });
    ensure!(
        Permission::supported(&target.tool).contains(&permission),
        "unsupported permission for {}",
        target.tool
    );
    ensure!(
        !matches!(permission, Permission::FullAccess | Permission::Turbo)
            || task.permission.is_some(),
        "the saved permission removes sandbox protection. Explicitly authorize this task with permission=full-access (Codex) or permission=turbo (agy), or choose a lower level"
    );
    let mode = match task.mode {
        Mode::Configured if permission == Permission::ReadOnly => Mode::ReadOnly,
        Mode::Configured => Mode::WorkspaceEdit,
        mode => mode,
    };
    ensure!(
        !mode.read_only() || (!task.git_commit && task.write_paths.is_empty()),
        "read-only tasks cannot authorize edits"
    );
    let installed = catalog::instances(&target.tool, &policy)?;
    let mut target = target.clone();
    if primary && let Some(preference) = &task.preference {
        target.model = policy
            .preferences
            .get(preference)
            .context("unknown task preference")?
            .clone();
    } else if target.model.is_empty() {
        ensure!(primary, "alternatives require an explicit model");
        target.model = policy
            .default_model
            .context("no default model configured. Choose a model from ai_models")?;
        target.effort = target.effort.or(policy.default_effort);
    }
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
        permission: Some(permission),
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
            plan.mode == task.mode
                && plan.permission()
                    == task
                        .permission
                        .unwrap_or_else(|| Permission::for_mode(task.mode)),
            "follow-up workspace mode and command permission must match the previous job"
        );
        let session = prev.ai.as_ref().unwrap()["result"]["session_id"]
            .as_str()
            .context("no verified target session")?;
        validate_session(session)?;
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
    let mut reasons = Vec::new();
    for (index, target) in std::iter::once(&task.target)
        .chain(&task.alternatives)
        .enumerate()
    {
        match resolve(&store.config, target, task, index == 0).await {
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
    if matches!(plan.mode, Mode::Isolated | Mode::IsolatedReadOnly) && plan.worktree.is_none() {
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
            && (!plan.mode.read_only() || !other.mode.read_only())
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

fn validate_session(id: &str) -> Result<()> {
    ensure!(
        uuid::Uuid::parse_str(id)?.to_string() == id,
        "expected a canonical session UUID"
    );
    Ok(())
}
