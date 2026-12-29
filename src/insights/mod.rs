//! Deterministic Codex workflow extraction, trigger policies, unified proposal
//! ledger, and AI-delegation-backed approval and worktree-merge workflows.
mod analysis;
pub mod api;
pub mod browse;
pub mod dispatch;
pub mod extractor;
pub mod merge;
pub mod staging;
pub mod store;
pub mod worker;

use crate::ai::Target as AiTarget;
use anyhow::{Context, Result, bail, ensure};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as Sha2Digest, Sha256};
use std::path::{Component, Path, PathBuf};

pub const MAX_PROPOSALS_PER_DISTILL: usize = 12;
pub const MAX_EVIDENCE_ITEMS: usize = 24;
pub const MAX_TARGET_PATHS_PER_PROPOSAL: usize = 8;
pub const MAX_STEERING_PATTERNS: usize = 16;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, clap::ValueEnum,
)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    SkillRoot,
    DocRoot,
    Project,
}

impl TargetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SkillRoot => "skill_root",
            Self::DocRoot => "doc_root",
            Self::Project => "project",
        }
    }
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "skill_root" => Ok(Self::SkillRoot),
            "doc_root" => Ok(Self::DocRoot),
            "project" => Ok(Self::Project),
            other => bail!("invalid insight target kind: {other}"),
        }
    }
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, clap::ValueEnum,
)]
#[serde(rename_all = "snake_case")]
pub enum ProposalTargetKind {
    Skill,
    ProjectDoc,
    WorkspaceDoc,
}

impl ProposalTargetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Skill => "skill",
            Self::ProjectDoc => "project_doc",
            Self::WorkspaceDoc => "workspace_doc",
        }
    }
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "skill" => Ok(Self::Skill),
            "project_doc" => Ok(Self::ProjectDoc),
            "workspace_doc" => Ok(Self::WorkspaceDoc),
            other => bail!("invalid proposal target kind: {other}"),
        }
    }
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, clap::ValueEnum,
)]
#[serde(rename_all = "snake_case")]
pub enum ProposalCategory {
    Guardrail,
    Planning,
    Dashboard,
    Convention,
    Friction,
    Operational,
}

impl ProposalCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Guardrail => "guardrail",
            Self::Planning => "planning",
            Self::Dashboard => "dashboard",
            Self::Convention => "convention",
            Self::Friction => "friction",
            Self::Operational => "operational",
        }
    }
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "guardrail" => Ok(Self::Guardrail),
            "planning" => Ok(Self::Planning),
            "dashboard" => Ok(Self::Dashboard),
            "convention" => Ok(Self::Convention),
            "friction" => Ok(Self::Friction),
            "operational" => Ok(Self::Operational),
            other => bail!("invalid proposal category: {other}"),
        }
    }
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
    clap::ValueEnum,
)]
#[serde(rename_all = "snake_case")]
pub enum ProposalSeverity {
    Low,
    #[default]
    Medium,
    High,
}

impl ProposalSeverity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "low" => Ok(Self::Low),
            "medium" => Ok(Self::Medium),
            "high" => Ok(Self::High),
            other => bail!("invalid proposal severity: {other}"),
        }
    }
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, clap::ValueEnum,
)]
#[serde(rename_all = "snake_case")]
pub enum ProposalStatus {
    Pending,
    Snoozed,
    Approved,
    Dispatched,
    AppliedInWorktree,
    Applied,
    Merged,
    Rejected,
    Superseded,
    ApplyFailed,
}

impl ProposalStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Snoozed => "snoozed",
            Self::Approved => "approved",
            Self::Dispatched => "dispatched",
            Self::AppliedInWorktree => "applied_in_worktree",
            Self::Applied => "applied",
            Self::Merged => "merged",
            Self::Rejected => "rejected",
            Self::Superseded => "superseded",
            Self::ApplyFailed => "apply_failed",
        }
    }
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "pending" => Ok(Self::Pending),
            "snoozed" => Ok(Self::Snoozed),
            "approved" => Ok(Self::Approved),
            "dispatched" => Ok(Self::Dispatched),
            "applied_in_worktree" => Ok(Self::AppliedInWorktree),
            "applied" => Ok(Self::Applied),
            "merged" => Ok(Self::Merged),
            "rejected" => Ok(Self::Rejected),
            "superseded" => Ok(Self::Superseded),
            "apply_failed" => Ok(Self::ApplyFailed),
            other => bail!("invalid proposal status: {other}"),
        }
    }
    pub fn is_open_for_dedupe(self) -> bool {
        matches!(self, Self::Pending | Self::Snoozed | Self::Approved)
    }
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
    clap::ValueEnum,
)]
#[serde(rename_all = "snake_case")]
pub enum PolicyScopeMode {
    #[default]
    Global,
    Allowlist,
    Denylist,
}

impl PolicyScopeMode {
    fn matches_folder(self, roots: &[String], cwd: &str) -> bool {
        let under_root = || roots.iter().any(|root| Path::new(cwd).starts_with(root));
        match self {
            Self::Global => true,
            Self::Allowlist => under_root(),
            Self::Denylist => !under_root(),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Allowlist => "allowlist",
            Self::Denylist => "denylist",
        }
    }
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "global" => Ok(Self::Global),
            "allowlist" => Ok(Self::Allowlist),
            "denylist" => Ok(Self::Denylist),
            other => bail!("invalid policy scope mode: {other}"),
        }
    }
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
    clap::ValueEnum,
)]
#[serde(rename_all = "snake_case")]
pub enum PolicyActionMode {
    #[default]
    DigestOnly,
    AutoDistill,
}

impl PolicyActionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DigestOnly => "digest_only",
            Self::AutoDistill => "auto_distill",
        }
    }
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "digest_only" => Ok(Self::DigestOnly),
            "auto_distill" => Ok(Self::AutoDistill),
            other => bail!("invalid policy action mode: {other}"),
        }
    }
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, clap::ValueEnum,
)]
#[serde(rename_all = "snake_case")]
pub enum DigestStatus {
    Created,
    Distilling,
    Distilled,
    DistillFailed,
    SkippedQuota,
    SkippedBudget,
}

impl DigestStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Distilling => "distilling",
            Self::Distilled => "distilled",
            Self::DistillFailed => "distill_failed",
            Self::SkippedQuota => "skipped_quota",
            Self::SkippedBudget => "skipped_budget",
        }
    }
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "created" => Ok(Self::Created),
            "distilling" => Ok(Self::Distilling),
            "distilled" => Ok(Self::Distilled),
            "distill_failed" => Ok(Self::DistillFailed),
            "skipped_quota" => Ok(Self::SkippedQuota),
            "skipped_budget" => Ok(Self::SkippedBudget),
            other => bail!("invalid digest status: {other}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DispatchKind {
    AiDelegation,
    CodexSessionMessage,
}

impl DispatchKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AiDelegation => "ai_delegation",
            Self::CodexSessionMessage => "codex_session_message",
        }
    }
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "ai_delegation" => Ok(Self::AiDelegation),
            "codex_session_message" => Ok(Self::CodexSessionMessage),
            other => bail!("invalid dispatch kind: {other}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DispatchStatus {
    Dispatched,
    Partial,
    Completed,
    Failed,
}

impl DispatchStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dispatched => "dispatched",
            Self::Partial => "partial",
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "dispatched" => Ok(Self::Dispatched),
            "partial" => Ok(Self::Partial),
            "completed" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            other => bail!("invalid dispatch status: {other}"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TriggerConfig {
    /// Periodic check interval in minutes (5..=10080). Fires only when new activity exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule_interval_min: Option<u32>,
    /// Minimum new turns since last digest before idle/schedule trigger fires.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_new_turns: Option<u32>,
    /// Minimum idle seconds after the newest activity before milestone firing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_idle_sec: Option<u32>,
    /// Fire after this many context compactions since last digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compaction_threshold: Option<u32>,
    /// Case-insensitive steering phrases/keywords in user messages (max 16).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steering_patterns: Vec<String>,
    /// Number of different user messages containing any of the phrases.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_steering_matches: Option<u32>,
    /// Fire when repeated non-zero command failures with the same prefix reach this count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeated_failure_threshold: Option<u32>,
    /// Fire when sleep/poll calls since last digest reach this count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleep_poll_threshold: Option<u32>,
    /// Fire when workspace TODO.md exceeds this byte size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub todo_max_bytes: Option<u64>,
    /// Fire when workspace TODO.md exceeds this count of completed `- [x]` items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub todo_max_checked: Option<u32>,
}

impl TriggerConfig {
    pub fn validate(&self) -> Result<()> {
        let has_any = self.schedule_interval_min.is_some()
            || self.min_new_turns.is_some()
            || self.min_idle_sec.is_some()
            || self.compaction_threshold.is_some()
            || !self.steering_patterns.is_empty()
            || self.repeated_failure_threshold.is_some()
            || self.sleep_poll_threshold.is_some()
            || self.todo_max_bytes.is_some()
            || self.todo_max_checked.is_some();
        ensure!(has_any, "policy must define at least one trigger condition");
        if let Some(v) = self.schedule_interval_min {
            ensure!(
                (5..=10_080).contains(&v),
                "schedule_interval_min must be 5..=10080"
            );
        }
        if let Some(v) = self.min_new_turns {
            ensure!((1..=500).contains(&v), "min_new_turns must be 1..=500");
        }
        if let Some(v) = self.min_idle_sec {
            ensure!(
                (60..=86_400).contains(&v),
                "min_idle_sec must be 60..=86400"
            );
        }
        if let Some(v) = self.compaction_threshold {
            ensure!(
                (1..=100).contains(&v),
                "compaction_threshold must be 1..=100"
            );
        }
        ensure!(
            self.steering_patterns.len() <= MAX_STEERING_PATTERNS,
            "at most {MAX_STEERING_PATTERNS} steering patterns allowed"
        );
        if let Some(n) = self.min_steering_matches {
            ensure!(
                (1..=12).contains(&n) && !self.steering_patterns.is_empty(),
                "choose keywords and a match count from 1 to 12"
            );
        }
        for pat in &self.steering_patterns {
            let trimmed = pat.trim();
            ensure!(
                (2..=120).contains(&trimmed.len()) && !trimmed.contains('\0'),
                "each steering pattern must be 2..=120 bytes"
            );
        }
        if let Some(v) = self.repeated_failure_threshold {
            ensure!(
                (2..=50).contains(&v),
                "repeated_failure_threshold must be 2..=50"
            );
        }
        if let Some(v) = self.sleep_poll_threshold {
            ensure!(
                (3..=500).contains(&v),
                "sleep_poll_threshold must be 3..=500"
            );
        }
        if let Some(v) = self.todo_max_bytes {
            ensure!(
                (4096..=10_485_760).contains(&v),
                "todo_max_bytes must be 4096..=10485760"
            );
        }
        if let Some(v) = self.todo_max_checked {
            ensure!(
                (10..=5000).contains(&v),
                "todo_max_checked must be 10..=5000"
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DistillTarget {
    #[serde(default)]
    pub target: AiTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preference: Option<String>,
    #[serde(default = "default_distill_timeout")]
    pub timeout_seconds: u64,
}

fn default_distill_timeout() -> u64 {
    300
}

// Show the recorded tool or audit failure before generic process details.
// Keep raw logs in the job viewer.
fn job_failure(job: &crate::core::Job) -> String {
    let result = job
        .ai
        .as_ref()
        .map(|a| &a["result"])
        .unwrap_or(&Value::Null);
    result["audit_error"]
        .as_str()
        .or_else(|| result["error"].as_str())
        .or(job.detail.as_deref())
        .unwrap_or("AI delegation failed")
        .chars()
        .take(1000)
        .collect()
}

impl DistillTarget {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.target.tool.trim().is_empty(),
            "distill_target.target.tool is required"
        );
        crate::ai::allowed_name(&self.target.tool)?;
        if !self.target.model.is_empty() {
            crate::ai::allowed_name(&self.target.model)?;
        }
        if let Some(pref) = &self.preference {
            ensure!(
                self.target.model.is_empty(),
                "specify at most one of model or preference on distill_target"
            );
            crate::ai::allowed_name(pref)?;
        }
        ensure!(
            (30..=1800).contains(&self.timeout_seconds),
            "distill_target.timeout_seconds must be 30..=1800"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InsightTarget {
    pub id: String,
    pub kind: TargetKind,
    pub name: String,
    pub root_path: String,
    pub is_git_repo: bool,
    pub auto_discovered: bool,
    pub include_globs: Vec<String>,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InsightPolicy {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub scope_mode: PolicyScopeMode,
    pub scope_paths: Vec<String>,
    pub target_ids: Vec<String>,
    pub triggers: TriggerConfig,
    pub action_mode: PolicyActionMode,
    pub distill_target: Option<DistillTarget>,
    pub policy_authorized_at: Option<i64>,
    pub cooldown_sec: i64,
    pub max_runs_per_day: u32,
    pub min_quota_pct: u32,
    pub last_triggered_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InsightWatermark {
    pub thread_id: String,
    pub cwd: String,
    pub last_turn_id: Option<String>,
    pub last_item_id: Option<String>,
    pub last_item_at_ms: i64,
    pub last_scanned_at: i64,
    pub turns_since_digest: u32,
    pub items_since_digest: u32,
    pub compactions_since_digest: u32,
    pub repeated_failures_since_digest: u32,
    pub sleep_poll_since_digest: u32,
    pub steering_matches_since_digest: u32,
    pub todo_bytes: u64,
    pub todo_checked: u32,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InsightDigest {
    pub id: String,
    pub policy_id: Option<String>,
    pub thread_id: String,
    pub cwd: String,
    pub trigger_reasons: Vec<String>,
    pub metrics: Value,
    pub digest: Value,
    pub status: DigestStatus,
    pub distill_job_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distill_tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distill_model: Option<String>,
    pub staging_dir: Option<String>,
    pub error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct EvidenceItem {
    pub digest_id: String,
    pub thread_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub item_ids: Vec<String>,
    pub excerpt: String,
    pub observed_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distill_tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distill_model: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InsightProposal {
    pub id: String,
    pub dedupe_key: String,
    pub status: ProposalStatus,
    pub target_id: Option<String>,
    pub target_kind: ProposalTargetKind,
    pub target_root: String,
    pub target_paths: Vec<String>,
    pub category: ProposalCategory,
    pub severity: ProposalSeverity,
    pub title: String,
    pub summary: String,
    pub proposed_change: String,
    pub reviewer_note: Option<String>,
    pub edited_by_user: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distill_tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distill_model: Option<String>,
    pub evidence: Vec<EvidenceItem>,
    pub evidence_count: u32,
    pub first_seen_at: i64,
    pub last_seen_at: i64,
    pub reject_reason: Option<String>,
    pub suppressed_until: Option<i64>,
    pub dispatch_id: Option<String>,
    pub apply_job_id: Option<String>,
    pub worktree_path: Option<String>,
    pub changed_files: Vec<String>,
    pub apply_error: Option<String>,
    pub merged_at: Option<i64>,
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchGroupJob {
    pub target_root: String,
    pub is_git_repo: bool,
    pub job_id: String,
    pub run_id: String,
    pub proposal_ids: Vec<String>,
    pub write_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<String>,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InsightDispatch {
    pub id: String,
    pub dispatch_kind: DispatchKind,
    pub request_summary: String,
    pub reviewer_note: Option<String>,
    pub ai_target: Value,
    pub mode: String,
    pub permission: String,
    pub git_commit: bool,
    pub proposal_ids: Vec<String>,
    pub group_jobs: Vec<DispatchGroupJob>,
    pub status: DispatchStatus,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NewTargetInput {
    pub kind: TargetKind,
    pub name: Option<String>,
    pub root_path: PathBuf,
    #[serde(default)]
    pub include_globs: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PolicyInput {
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub scope_mode: PolicyScopeMode,
    #[serde(default)]
    pub scope_paths: Vec<String>,
    #[serde(default)]
    pub target_ids: Vec<String>,
    pub triggers: TriggerConfig,
    #[serde(default)]
    pub action_mode: PolicyActionMode,
    #[serde(default)]
    pub distill_target: Option<DistillTarget>,
    /// Explicit user authorization flag required when action_mode is auto_distill.
    #[serde(default)]
    pub authorize_auto_distill: bool,
    #[serde(default = "default_cooldown")]
    pub cooldown_sec: i64,
    #[serde(default = "default_max_runs_per_day")]
    pub max_runs_per_day: u32,
    #[serde(default = "default_min_quota_pct")]
    pub min_quota_pct: u32,
}

fn default_cooldown() -> i64 {
    3600
}
fn default_max_runs_per_day() -> u32 {
    6
}
fn default_min_quota_pct() -> u32 {
    20
}

fn validate_scope_paths(paths: &[String]) -> Result<()> {
    ensure!(paths.len() <= 64, "at most 64 scope paths allowed");
    for path in paths {
        ensure!(
            Path::new(path).is_absolute() && !path.contains('\0'),
            "scope_paths must contain absolute paths"
        );
    }
    Ok(())
}

impl PolicyInput {
    pub fn validate(&self) -> Result<()> {
        let name = self.name.trim();
        ensure!(
            !name.is_empty() && name.len() <= 120 && !name.contains('\0'),
            "policy name must be 1..=120 bytes"
        );
        self.triggers.validate()?;
        ensure!(
            (60..=604_800).contains(&self.cooldown_sec),
            "cooldown_sec must be 60..=604800"
        );
        ensure!(
            (1..=100).contains(&self.max_runs_per_day),
            "max_runs_per_day must be 1..=100"
        );
        ensure!(self.min_quota_pct <= 95, "min_quota_pct must be 0..=95");
        validate_scope_paths(&self.scope_paths)?;
        ensure!(self.target_ids.len() <= 64, "at most 64 target IDs allowed");
        for tid in &self.target_ids {
            crate::core::validate_id(tid)?;
        }
        if let Some(dt) = &self.distill_target {
            dt.validate()?;
        }
        if self.action_mode == PolicyActionMode::AutoDistill {
            ensure!(
                self.distill_target.is_some(),
                "auto_distill requires a pinned distill_target"
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProposalEditInput {
    pub title: Option<String>,
    pub summary: Option<String>,
    pub proposed_change: Option<String>,
    pub reviewer_note: Option<String>,
    pub target_kind: Option<ProposalTargetKind>,
    pub target_root: Option<String>,
    pub target_paths: Option<Vec<String>>,
    pub category: Option<ProposalCategory>,
    pub severity: Option<ProposalSeverity>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StarterPreset {
    pub key: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub policy: PolicyInput,
}

pub fn starter_presets() -> Vec<StarterPreset> {
    vec![
        StarterPreset {
            key: "daily-workflow-digest",
            name: "Daily workflow digest",
            description: "Creates one digest every 24h per active project whenever new turns occurred.",
            policy: PolicyInput {
                id: None,
                name: "Daily workflow digest".into(),
                enabled: false,
                scope_mode: PolicyScopeMode::Global,
                scope_paths: vec![],
                target_ids: vec![],
                triggers: TriggerConfig {
                    schedule_interval_min: Some(1440),
                    min_new_turns: Some(1),
                    ..Default::default()
                },
                action_mode: PolicyActionMode::DigestOnly,
                distill_target: None,
                authorize_auto_distill: false,
                cooldown_sec: 43_200,
                max_runs_per_day: 2,
                min_quota_pct: 20,
            },
        },
        StarterPreset {
            key: "friction-watchdog",
            name: "Friction & TODO watchdog",
            description: "Fires on repeated command failures, sleep/poll thrash, or TODO.md bloat.",
            policy: PolicyInput {
                id: None,
                name: "Friction & TODO watchdog".into(),
                enabled: false,
                scope_mode: PolicyScopeMode::Global,
                scope_paths: vec![],
                target_ids: vec![],
                triggers: TriggerConfig {
                    repeated_failure_threshold: Some(3),
                    sleep_poll_threshold: Some(12),
                    todo_max_bytes: Some(32_768),
                    todo_max_checked: Some(40),
                    ..Default::default()
                },
                action_mode: PolicyActionMode::DigestOnly,
                distill_target: None,
                authorize_auto_distill: false,
                cooldown_sec: 3600,
                max_runs_per_day: 6,
                min_quota_pct: 20,
            },
        },
        StarterPreset {
            key: "steering-and-milestones",
            name: "User steering & compaction milestones",
            description: "Fires when user messages reference AGENTS.md/skills/rules or after repeated compactions.",
            policy: PolicyInput {
                id: None,
                name: "User steering & compaction milestones".into(),
                enabled: false,
                scope_mode: PolicyScopeMode::Global,
                scope_paths: vec![],
                target_ids: vec![],
                triggers: TriggerConfig {
                    min_new_turns: Some(3),
                    min_idle_sec: Some(900),
                    compaction_threshold: Some(5),
                    steering_patterns: vec![
                        "AGENTS.md".into(),
                        "SKILL.md".into(),
                        "写入".into(),
                        "记住".into(),
                        "guardrail".into(),
                        "adaptive-planning".into(),
                        "state-dashboard".into(),
                    ],
                    ..Default::default()
                },
                action_mode: PolicyActionMode::DigestOnly,
                distill_target: None,
                authorize_auto_distill: false,
                cooldown_sec: 1800,
                max_runs_per_day: 8,
                min_quota_pct: 20,
            },
        },
    ]
}

/// Validate a repository/target-relative file path (exact normal path components, no traversal).
pub fn validate_relative_target_path(path: &str) -> Result<String> {
    let trimmed = path.trim();
    ensure!(
        !trimmed.is_empty()
            && trimmed.len() <= 512
            && !trimmed.contains(['\0', '\n', '\r', '\\'])
            && trimmed
                .split('/')
                .all(|c| !c.is_empty() && c != "." && !c.eq_ignore_ascii_case(".git"))
            && Path::new(trimmed)
                .components()
                .all(|c| matches!(c, Component::Normal(_))),
        "target path must be a safe relative file path: {trimmed}"
    );
    Ok(trimmed.to_owned())
}

/// Check every existing component. A missing file is allowed, but a link,
/// directory in place of a file, or non-directory parent is not.
pub fn validate_edit_path(root: &Path, path: &str) -> Result<()> {
    let rel = validate_relative_target_path(path)?;
    let mut current = root.to_owned();
    let mut parts = rel.split('/').peekable();
    while let Some(part) = parts.next() {
        current.push(part);
        match std::fs::symlink_metadata(&current) {
            Ok(m) => ensure!(
                !crate::platform::is_link(&m)
                    && if parts.peek().is_none() {
                        m.is_file()
                    } else {
                        m.is_dir()
                    },
                "expected a regular file without links under the selected directory: {rel}"
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(e).with_context(|| format!("cannot inspect {rel}")),
        }
    }
    Ok(())
}

pub fn normalize_root_path(path: &Path) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "target root path must be absolute");
    let canonical = path
        .canonicalize()
        .with_context(|| format!("cannot access target root {}", path.display()))?;
    ensure!(
        canonical.is_dir(),
        "target root must be an existing directory: {}",
        canonical.display()
    );
    Ok(crate::platform::normalized_path(canonical))
}

pub fn is_git_root(path: &Path) -> bool {
    path.join(".git").exists()
}

pub fn compute_dedupe_key(target_root: &str, target_paths: &[String], topic_slug: &str) -> String {
    let mut paths: Vec<String> = target_paths
        .iter()
        .map(|p| p.trim().to_ascii_lowercase())
        .collect();
    paths.sort();
    paths.dedup();
    let slug: String = topic_slug
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let mut hasher = Sha256::new();
    hasher.update(target_root.trim().as_bytes());
    hasher.update(b"\0");
    hasher.update(paths.join(",").as_bytes());
    hasher.update(b"\0");
    hasher.update(slug.as_bytes());
    let digest = hasher.finalize();
    digest[..16].iter().map(|b| format!("{b:02x}")).collect()
}

pub fn matches_policy_scope(policy: &InsightPolicy, cwd: &str) -> bool {
    policy.scope_mode.matches_folder(&policy.scope_paths, cwd)
}

/// Raw structured proposal candidate returned by a Stage-2 AI distillation job.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DistilledProposalCandidate {
    pub target_kind: ProposalTargetKind,
    pub target_root: String,
    pub target_paths: Vec<String>,
    pub category: ProposalCategory,
    #[serde(default)]
    pub severity: ProposalSeverity,
    pub topic_slug: String,
    pub title: String,
    pub summary: String,
    pub proposed_change: String,
    #[serde(default)]
    pub evidence_excerpt: String,
    #[serde(default)]
    pub turn_id: Option<String>,
    #[serde(default)]
    pub item_ids: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DistilledEnvelope {
    proposals: Vec<DistilledProposalCandidate>,
}

#[derive(Clone, Debug)]
pub struct ValidatedCandidate {
    pub dedupe_key: String,
    pub target_id: Option<String>,
    pub target_kind: ProposalTargetKind,
    pub target_root: String,
    pub target_paths: Vec<String>,
    pub category: ProposalCategory,
    pub severity: ProposalSeverity,
    pub title: String,
    pub summary: String,
    pub proposed_change: String,
    pub evidence: EvidenceItem,
}

/// Extract and strictly validate a JSON distillation envelope against allowed targets.
/// Fails closed on malformed JSON, disallowed roots, path traversal, or oversized fields.
pub fn parse_distillation_output(
    raw_text: &str,
    allowed_targets: &[InsightTarget],
    digest_id: &str,
    thread_id: &str,
    observed_at: i64,
) -> Result<Vec<ValidatedCandidate>> {
    let json_text = extract_json_payload(raw_text)?;
    let envelope: DistilledEnvelope = serde_json::from_str(json_text)
        .context("distillation output is not a valid proposal JSON envelope")?;
    ensure!(
        envelope.proposals.len() <= MAX_PROPOSALS_PER_DISTILL,
        "distillation returned {} proposals (limit {MAX_PROPOSALS_PER_DISTILL})",
        envelope.proposals.len()
    );
    let mut out = Vec::with_capacity(envelope.proposals.len());
    for raw in envelope.proposals {
        let matched = allowed_targets
            .iter()
            .find(|t| t.root_path == raw.target_root.trim())
            .with_context(|| {
                format!(
                    "proposal references unauthorized target_root: {}",
                    raw.target_root
                )
            })?;
        ensure!(
            !raw.target_paths.is_empty() && raw.target_paths.len() <= MAX_TARGET_PATHS_PER_PROPOSAL,
            "proposal must list 1..={MAX_TARGET_PATHS_PER_PROPOSAL} relative target_paths"
        );
        let mut paths = Vec::with_capacity(raw.target_paths.len());
        for p in &raw.target_paths {
            let clean = validate_relative_target_path(p)?;
            if !paths.contains(&clean) {
                paths.push(clean);
            }
        }
        let title = clamp_clean(&raw.title, 160)?;
        let summary = clamp_clean(&raw.summary, 1600)?;
        let proposed_change = clamp_clean(&raw.proposed_change, 8192)?;
        let topic = clamp_clean(&raw.topic_slug, 96)?;
        let excerpt: String = raw
            .evidence_excerpt
            .trim()
            .chars()
            .filter(|c| *c != '\0')
            .take(500)
            .collect();
        let item_ids: Vec<String> = raw
            .item_ids
            .into_iter()
            .filter(|id| !id.is_empty() && id.len() <= 160 && !id.contains('\0'))
            .take(8)
            .collect();
        let turn_id = raw
            .turn_id
            .filter(|id| !id.is_empty() && id.len() <= 160 && !id.contains('\0'));
        let dedupe_key = compute_dedupe_key(&matched.root_path, &paths, &topic);
        out.push(ValidatedCandidate {
            dedupe_key,
            target_id: Some(matched.id.clone()),
            target_kind: raw.target_kind,
            target_root: matched.root_path.clone(),
            target_paths: paths,
            category: raw.category,
            severity: raw.severity,
            title,
            summary,
            proposed_change,
            evidence: EvidenceItem {
                digest_id: digest_id.to_owned(),
                thread_id: thread_id.to_owned(),
                turn_id,
                item_ids,
                excerpt,
                observed_at,
                distill_tool: None,
                distill_model: None,
            },
        });
    }
    Ok(out)
}

fn clamp_clean(input: &str, max_chars: usize) -> Result<String> {
    let trimmed = input.trim();
    ensure!(
        !trimmed.is_empty() && !trimmed.contains('\0'),
        "distilled proposal field must be non-empty without NUL"
    );
    Ok(trimmed.chars().take(max_chars).collect())
}

fn extract_json_payload(raw: &str) -> Result<&str> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        return Ok(trimmed);
    }
    if let Some(start) = trimmed.find("```json") {
        let rest = &trimmed[start + "```json".len()..];
        if let Some(end) = rest.find("```") {
            return Ok(rest[..end].trim());
        }
    }
    if let Some(start) = trimmed.find("```") {
        let rest = &trimmed[start + 3..];
        let body = rest.strip_prefix('\n').unwrap_or(rest);
        if let Some(end) = body.find("```") {
            let candidate = body[..end].trim();
            if candidate.starts_with('{') && candidate.ends_with('}') {
                return Ok(candidate);
            }
        }
    }
    bail!("no JSON proposal envelope found in distillation output")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_target(root: &str) -> InsightTarget {
        InsightTarget {
            id: "t1".into(),
            kind: TargetKind::SkillRoot,
            name: "skills".into(),
            root_path: root.into(),
            is_git_repo: true,
            auto_discovered: false,
            include_globs: vec![],
            enabled: true,
            created_at: 1,
            updated_at: 1,
        }
    }

    #[test]
    fn distillation_parser_validates_fenced_json_and_rejects_path_traversal() {
        let targets = vec![sample_target("/tmp/skills")];
        let valid = r#"```json
{"proposals":[{"target_kind":"skill","target_root":"/tmp/skills","target_paths":["adaptive-planning/SKILL.md"],"category":"planning","severity":"high","topic_slug":"todo-compaction","title":"Compact completed TODO items","summary":"Prevent unbounded TODO growth.","proposed_change":"Archive completed items.","evidence_excerpt":"TODO grew to 149KB"}]}
```"#;
        let parsed = parse_distillation_output(valid, &targets, "d1", "th1", 100).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].target_paths, vec!["adaptive-planning/SKILL.md"]);

        let traversal = r#"{"proposals":[{"target_kind":"skill","target_root":"/tmp/skills","target_paths":["../secret.txt"],"category":"planning","severity":"low","topic_slug":"bad","title":"Bad","summary":"Bad","proposed_change":"Bad"}]}"#;
        assert!(parse_distillation_output(traversal, &targets, "d1", "th1", 100).is_err());

        let foreign = r#"{"proposals":[{"target_kind":"skill","target_root":"/etc","target_paths":["passwd"],"category":"planning","severity":"low","topic_slug":"bad","title":"Bad","summary":"Bad","proposed_change":"Bad"}]}"#;
        assert!(parse_distillation_output(foreign, &targets, "d1", "th1", 100).is_err());
    }

    #[test]
    fn dedupe_key_normalizes_path_order_and_slug() {
        let a = compute_dedupe_key(
            "/repo",
            &["b.md".into(), "a.md".into()],
            "TODO Compaction Rule!",
        );
        let b = compute_dedupe_key(
            "/repo",
            &["A.md".into(), "b.md".into()],
            "todo-compaction-rule",
        );
        assert_eq!(a, b);
    }
}
