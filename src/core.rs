use anyhow::{Result, bail, ensure};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
mod state;
pub use state::JobState;

pub(crate) const RETIRED_OBSERVATION: &str =
    "workflow observation provider has been removed; external outcome unknown";

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
pub fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
pub fn terminal(s: &str) -> bool {
    s.parse::<JobState>().is_ok_and(JobState::is_terminal)
}

#[derive(Clone, Debug, Serialize, Deserialize, rmcp::schemars::JsonSchema, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CommandSpec {
    Agent {
        task: Box<crate::ai::Task>,
    },
    Exec {
        program: String,
        #[serde(default)]
        args: Vec<String>,
    },
    Shell {
        interpreter: String,
        script: String,
    },
    /// A pinned remote runtime owns execution; this process owns observation.
    Remote {
        remote: Box<crate::remote::RemoteSpec>,
    },
    /// Observe one immutable workflow attempt without dispatch/cancel authority.
    GithubActions {
        workflow: crate::remote::ActionsSpec,
    },
    /// Read preserved task records from the retired workflow observer.
    #[serde(alias = "woodpecker")]
    #[schemars(skip)]
    RetiredObservation {
        pipeline: serde_json::Value,
    },
}
impl CommandSpec {
    /// Submitted workload text for display/search, never a command to execute.
    pub(crate) fn display_text(&self) -> String {
        match self {
            Self::Agent { task } => format!("AI {} {}", task.target.tool, task.target.model),
            Self::Exec { program, args } => std::iter::once(program.as_str())
                .chain(args.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" "),
            Self::Shell { script, .. } => script.clone(),
            Self::Remote { remote } => match &remote.intent {
                crate::remote::Intent::Launch { spec } => format!(
                    "{} [remote {} (launch)]",
                    spec.command.display_text(),
                    remote.target_id
                ),
                crate::remote::Intent::Attach { .. } => {
                    format!("remote {} (attach; command unavailable)", remote.target_id)
                }
            },
            Self::GithubActions { workflow } => format!(
                "GitHub Actions {} run {} attempt {}",
                workflow.repository, workflow.run_id, workflow.attempt
            ),
            Self::RetiredObservation { pipeline } => format!(
                "Retired workflow observation {} {} pipeline {} (id {}) commit {}",
                pipeline["server_url"].as_str().unwrap_or_default(),
                pipeline["repository"].as_str().unwrap_or_default(),
                pipeline["pipeline_number"],
                pipeline["pipeline_id"],
                pipeline["commit"].as_str().unwrap_or_default(),
            ),
        }
    }

    pub(crate) fn validate_rule(&self, rule: &crate::monitor::RuleSpec) -> Result<()> {
        use crate::monitor::Condition;
        match self {
            Self::Remote { .. } => ensure!(
                !matches!(
                    rule.condition,
                    Condition::NoOutput { .. } | Condition::Progress { .. }
                ),
                "remote silence/progress rules must run on the remote runner; put them in remote.intent.spec.monitor_rules and use an origin remote_alert rule for notifications"
            ),
            Self::RetiredObservation { .. } => bail!(RETIRED_OBSERVATION),
            Self::GithubActions { .. } => ensure!(
                matches!(rule.condition, Condition::Elapsed { .. }),
                "workflow observation supports only elapsed rules; it has no workload output stream"
            ),
            _ => ensure!(
                !matches!(rule.condition, Condition::RemoteAlert { .. }),
                "remote_alert requires a pinned native remote command"
            ),
        }
        Ok(())
    }
    pub fn is_external(&self) -> bool {
        matches!(
            self,
            Self::Remote { .. } | Self::GithubActions { .. } | Self::RetiredObservation { .. }
        )
    }
    pub fn observation_only(&self) -> bool {
        match self {
            Self::Remote { remote } => !remote.can_stop(),
            Self::GithubActions { .. } | Self::RetiredObservation { .. } => true,
            _ => false,
        }
    }
    pub(crate) fn is_retired(&self) -> bool {
        matches!(self, Self::RetiredObservation { .. })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, rmcp::schemars::JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StartSpec {
    pub command: CommandSpec,
    /// Absolute working directory. A caller binding supplies it when omitted.
    pub cwd: PathBuf,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Execution limit from launch, excluding time in the queue.
    #[schemars(range(min = 1, max = 604800))]
    pub timeout_seconds: Option<u64>,
    /// Queue wait defaults to 24 hours. Zero rejects when full.
    #[schemars(range(max = 604800))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_timeout_seconds: Option<u64>,
    /// Original registration key. Omit when passing binding.
    pub session: Option<String>,
    /// Stable key of 1–128 bytes. Retry unchanged inputs only.
    #[schemars(length(min = 1, max = 128))]
    pub idempotency_key: Option<String>,
    #[schemars(length(max = 16))]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub monitor_rules: Vec<crate::monitor::RuleSpec>,
    /// Short task purpose for people reading the task manager (1..80 characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 80))]
    pub title: Option<String>,
    /// Label a local exec or shell task as a background server in the task manager.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub background_server: bool,
    /// Optional upstream dependencies (1..=16) that must resolve before this job starts.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::workflow::de_deps"
    )]
    #[schemars(length(max = 16))]
    pub after: Vec<crate::workflow::DepSpec>,
    /// How multiple `after` dependencies combine: `all` (default) or `any`.
    #[serde(default, skip_serializing_if = "crate::workflow::JoinMode::is_default")]
    pub after_join: crate::workflow::JoinMode,
    /// Notify bound sessions when this job reaches a terminal state (default: true).
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub notify_terminal: bool,
}
fn default_true() -> bool {
    true
}
fn is_true(value: &bool) -> bool {
    *value
}
impl StartSpec {
    pub fn validate(&mut self) -> Result<()> {
        self.validate_with_batch_keys(false)
    }
    pub(crate) fn validate_batch_item(&mut self) -> Result<()> {
        self.validate_with_batch_keys(true)
    }
    fn validate_with_batch_keys(&mut self, allow_batch_key: bool) -> Result<()> {
        ensure!(
            self.cwd.is_absolute(),
            "cwd must be an explicit absolute directory"
        );
        self.cwd = crate::platform::normalized_path(self.cwd.canonicalize()?);
        ensure!(self.cwd.is_dir(), "cwd must be a directory");
        self.validate_options_inner(allow_batch_key)
    }
    /// Validate a remote intent without resolving its cwd on the observing host.
    pub(crate) fn validate_options(&self) -> Result<()> {
        self.validate_options_inner(false)
    }
    fn validate_options_inner(&self, allow_batch_key: bool) -> Result<()> {
        ensure!(
            !self.background_server
                || matches!(
                    self.command,
                    CommandSpec::Exec { .. } | CommandSpec::Shell { .. }
                ),
            "background_server is only valid for local exec and shell tasks"
        );
        if let Some(seconds) = self.queue_timeout_seconds {
            ensure!(
                seconds <= 604800,
                "queue timeout must be 0..604800 seconds (0 disables waiting)"
            );
        }
        if let Some(title) = &self.title {
            ensure!(
                !title.is_empty()
                    && title.trim() == title
                    && title.chars().count() <= 80
                    && !title.chars().any(char::is_control),
                "title must be 1..80 characters, without surrounding whitespace or control characters"
            );
        }
        ensure!(self.monitor_rules.len() <= 16, "at most 16 monitor rules");
        for rule in &self.monitor_rules {
            rule.validate()?;
            self.command.validate_rule(rule)?;
        }
        let strings = match &self.command {
            CommandSpec::Agent { task } => {
                task.validate(self)?;
                vec![]
            }
            CommandSpec::Exec { program, args } => {
                ensure!(!program.is_empty(), "program is required");
                #[cfg(windows)]
                ensure!(
                    !std::path::Path::new(program)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd")
                            || ext.eq_ignore_ascii_case("bat")),
                    "batch files require an explicit shell command/interpreter"
                );
                ensure!(args.len() <= 256, "at most 256 arguments");
                let mut s = vec![program.as_str()];
                s.extend(args.iter().map(String::as_str));
                s
            }
            CommandSpec::Shell {
                interpreter,
                script,
            } => {
                ensure!(
                    !interpreter.is_empty() && !script.is_empty(),
                    "interpreter and script are required"
                );
                vec![interpreter.as_str(), script.as_str()]
            }
            CommandSpec::Remote { remote } => {
                remote.validate()?;
                ensure!(
                    self.env.is_empty(),
                    "put remote env in remote.intent.spec.env"
                );
                vec![]
            }
            CommandSpec::GithubActions { workflow } => {
                workflow.validate()?;
                ensure!(
                    self.env.is_empty(),
                    "workflow observation does not accept environment overrides"
                );
                vec![]
            }
            CommandSpec::RetiredObservation { .. } => bail!(RETIRED_OBSERVATION),
        };
        ensure!(
            strings
                .iter()
                .all(|s| !s.contains('\0') && s.len() <= 32768),
            "invalid or oversized command argument"
        );
        ensure!(self.env.len() <= 64, "at most 64 environment overrides");
        for (k, v) in &self.env {
            ensure!(
                !k.is_empty() && !k.contains(['=', '\0']) && !v.contains('\0') && v.len() <= 8192,
                "invalid environment override"
            );
        }
        if let Some(t) = self.timeout_seconds {
            ensure!(
                (1..=604800).contains(&t),
                "timeout must be 1..604800 seconds"
            );
        }
        crate::workflow::validate_deps(&self.after, self.after_join, allow_batch_key)?;
        if let Some(k) = &self.idempotency_key {
            ensure!(
                !k.is_empty() && k.len() <= 128,
                "idempotency key must be 1..128 bytes"
            );
        }
        ensure!(
            serde_json::to_vec(self)?.len() <= 65536,
            "execution specification exceeds 64 KiB"
        );
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Run {
    pub run_id: String,
    pub job_id: String,
    pub attempt: u32,
    pub status: JobState,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub runner_pid: Option<u32>,
    pub runner_identity: Option<String>,
    pub workload_pid: Option<u32>,
    pub workload_identity: Option<String>,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue: Option<QueueInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheduling: Option<crate::budgets::Placement>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reconnecting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub background_server: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deps: Option<crate::workflow::DepsInfo>,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub notify_terminal: bool,
    pub run: Run,
    pub sequence: i64,
    pub job_id: String,
    pub run_id: String,
    pub status: JobState,
    pub command: CommandSpec,
    pub cwd: PathBuf,
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<crate::session::JobOrigin>,
    pub created_at: i64,
    pub updated_at: i64,
    pub cancel_requested: bool,
    pub runner_pid: Option<u32>,
    pub runner_identity: Option<String>,
    pub workload_pid: Option<u32>,
    pub workload_identity: Option<String>,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub detail: Option<String>,
}

/// Stable task categories independent of execution state or delivery.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TaskType {
    Local,
    BackgroundServer,
    Remote,
    GithubActions,
    Ai,
    RetiredObservation,
}
impl Job {
    pub fn task_type(&self) -> TaskType {
        match &self.command {
            CommandSpec::Exec { .. } | CommandSpec::Shell { .. } if self.background_server => {
                TaskType::BackgroundServer
            }
            CommandSpec::Exec { .. } | CommandSpec::Shell { .. } => TaskType::Local,
            CommandSpec::Remote { .. } => TaskType::Remote,
            CommandSpec::GithubActions { .. } => TaskType::GithubActions,
            CommandSpec::Agent { .. } => TaskType::Ai,
            CommandSpec::RetiredObservation { .. } => TaskType::RetiredObservation,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QueueInfo {
    pub timeout_seconds: u64,
    pub expires_at: i64,
    /// One-based position within this budget; absent once launching or terminal.
    pub position: Option<u32>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub seq: i64,
    pub event_id: String,
    pub job_id: String,
    pub run_id: String,
    pub kind: String,
    pub at: i64,
    pub payload: serde_json::Value,
}
pub fn validate_id(value: &str) -> Result<()> {
    if uuid::Uuid::parse_str(value).is_err() {
        bail!("invalid ID: expected UUID");
    }
    Ok(())
}
