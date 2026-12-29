use agent_job_relay::{
    ai::{Mode, Permission, Target as AiTarget},
    config::Config,
    insights::{
        self, DigestStatus, DistillTarget, NewTargetInput, PolicyActionMode, PolicyInput,
        PolicyScopeMode, ProposalCategory, ProposalEditInput, ProposalSeverity, ProposalStatus,
        ProposalTargetKind, TargetKind, TriggerConfig, api::Operation, dispatch::DispatchRequest,
    },
    ipc::Request,
};
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Subcommand};
use std::path::PathBuf;

#[derive(Subcommand)]
pub(super) enum Action {
    /// Show suggestions, automatic analysis rules, folders and session summaries
    Overview,
    /// List suggested improvements to docs and skills
    Proposals {
        #[arg(long, value_enum)]
        status: Option<ProposalStatus>,
        #[arg(long, value_enum)]
        target_kind: Option<ProposalTargetKind>,
        #[arg(long)]
        target_root: Option<String>,
        #[arg(long, value_enum)]
        category: Option<ProposalCategory>,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// Show a suggestion with its evidence and edit history
    Show { id: String },
    /// Edit a proposal's content, note, or target before approval
    Edit {
        id: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        summary: Option<String>,
        #[arg(long)]
        change: Option<String>,
        #[arg(long)]
        note: Option<String>,
        #[arg(long, value_enum)]
        target_kind: Option<ProposalTargetKind>,
        #[arg(long)]
        target_root: Option<String>,
        #[arg(long = "target-path")]
        target_paths: Vec<String>,
        #[arg(long, value_enum)]
        category: Option<ProposalCategory>,
        #[arg(long, value_enum)]
        severity: Option<ProposalSeverity>,
    },
    /// Accept suggestions without editing files, or use --dispatch to authorize edits
    Approve(Box<ApproveArgs>),
    /// Reject one or more proposals and suppress future duplicates
    Reject {
        #[arg(required = true)]
        ids: Vec<String>,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long)]
        suppress_days: Option<u32>,
    },
    /// Snooze one or more pending proposals
    Snooze {
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// Reopen rejected, snoozed, or failed proposals back to pending
    Reopen {
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// List edit requests and their tasks by folder
    Dispatches {
        #[arg(long, default_value_t = 30)]
        limit: u32,
    },
    /// Apply the entire independent copy's reviewed changes to the clean, idle original project
    Merge {
        id: String,
        #[arg(long)]
        keep_worktree: bool,
    },
    /// Manage automatic analysis rules
    Policy {
        #[command(subcommand)]
        command: PolicyAction,
    },
    /// Manage folders for projects, shared documents and skills
    Target {
        #[command(subcommand)]
        command: TargetAction,
    },
    /// List local session summaries and their AI analysis status
    Digests {
        #[arg(long, value_enum)]
        status: Option<DigestStatus>,
        #[arg(long, default_value_t = 30)]
        limit: u32,
    },
    /// Summarize up to 10 recent Codex sessions locally. Use --thread for one or --distill-tool to request AI analysis
    Scan {
        #[arg(long)]
        thread: Option<String>,
        #[arg(long)]
        distill_tool: Option<String>,
        #[arg(long)]
        distill_model: Option<String>,
        #[arg(long)]
        distill_effort: Option<String>,
        #[arg(long)]
        distill_preference: Option<String>,
        #[arg(long, default_value_t = 300)]
        timeout: u64,
    },
    /// Ask an AI tool to analyze a saved summary and suggest changes without editing files
    Distill {
        digest_id: String,
        #[arg(long)]
        tool: String,
        #[arg(long, default_value = "")]
        model: String,
        #[arg(long)]
        effort: Option<String>,
        #[arg(long)]
        preference: Option<String>,
        #[arg(long = "target-id")]
        target_ids: Vec<String>,
        #[arg(long, default_value_t = 300)]
        timeout: u64,
    },
}

#[derive(Args)]
pub(super) struct ApproveArgs {
    #[arg(required = true)]
    ids: Vec<String>,
    /// Authorize AI edits now, one task per folder. Non-Git folders are edited directly
    #[arg(long)]
    dispatch: bool,
    #[arg(long, default_value = "agy")]
    tool: String,
    #[arg(long)]
    instance: Option<String>,
    #[arg(long, default_value = "")]
    model: String,
    #[arg(long)]
    effort: Option<String>,
    #[arg(long)]
    preference: Option<String>,
    #[arg(long, value_enum)]
    mode: Option<Mode>,
    #[arg(long, value_enum)]
    permission: Option<Permission>,
    #[arg(long)]
    git_commit: bool,
    #[arg(long)]
    note: Option<String>,
    #[arg(long, default_value_t = 600)]
    timeout: u64,
}

#[derive(Subcommand)]
pub(super) enum PolicyAction {
    /// List configured trigger policies
    List {
        #[arg(long)]
        enabled_only: bool,
    },
    /// Show built-in starter presets
    Presets,
    /// Create a policy from a starter preset (disabled by default)
    AddPreset { key: String },
    /// Create or update a trigger policy
    Create(Box<PolicyCreateArgs>),
    /// Enable a policy
    Enable { id: String },
    /// Disable a policy
    Disable { id: String },
    /// Delete a policy
    Delete { id: String },
}

#[derive(Args)]
pub(super) struct PolicyCreateArgs {
    #[arg(long)]
    id: Option<String>,
    #[arg(long)]
    name: String,
    #[arg(long)]
    enabled: bool,
    #[arg(long, value_enum, default_value = "global")]
    scope_mode: PolicyScopeMode,
    #[arg(long = "scope-path")]
    scope_paths: Vec<String>,
    #[arg(long = "target-id")]
    target_ids: Vec<String>,
    #[arg(long)]
    schedule_interval_min: Option<u32>,
    #[arg(long)]
    min_new_turns: Option<u32>,
    #[arg(long)]
    min_idle_sec: Option<u32>,
    #[arg(long)]
    compaction_threshold: Option<u32>,
    #[arg(long = "steering")]
    steering_patterns: Vec<String>,
    #[arg(long)]
    repeated_failure_threshold: Option<u32>,
    #[arg(long)]
    sleep_poll_threshold: Option<u32>,
    #[arg(long)]
    todo_max_bytes: Option<u64>,
    #[arg(long)]
    todo_max_checked: Option<u32>,
    #[arg(long, value_enum, default_value = "digest-only")]
    action_mode: PolicyActionMode,
    #[arg(long)]
    distill_tool: Option<String>,
    #[arg(long, default_value = "")]
    distill_model: String,
    #[arg(long)]
    distill_effort: Option<String>,
    #[arg(long)]
    distill_preference: Option<String>,
    #[arg(long)]
    authorize_auto_distill: bool,
    #[arg(long, default_value_t = 3600)]
    cooldown_sec: i64,
    #[arg(long, default_value_t = 6)]
    max_runs_per_day: u32,
    #[arg(long, default_value_t = 20)]
    min_quota_pct: u32,
}

#[derive(Subcommand)]
pub(super) enum TargetAction {
    /// List registered and automatically detected folders
    List {
        #[arg(long)]
        include_disabled: bool,
    },
    /// Register a shared skill root, non-Git doc root, or project directory
    Add {
        #[arg(long, value_enum)]
        kind: TargetKind,
        #[arg(long)]
        path: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long = "glob")]
        include_globs: Vec<String>,
    },
    /// Remove a registered target
    Remove { id: String },
}

async fn send(config: &Config, op: Operation) -> Result<serde_json::Value> {
    let payload = serde_json::to_value(op)?;
    agent_job_relay::client::call(config, Request::Insights { payload }).await
}

pub(super) async fn run(config: &Config, command: Action) -> Result<()> {
    let value = match command {
        Action::Overview => send(config, Operation::Overview).await?,
        Action::Proposals {
            status,
            target_kind,
            target_root,
            category,
            limit,
        } => {
            send(
                config,
                Operation::ListProposals {
                    status,
                    target_kind,
                    target_root,
                    category,
                    limit: Some(limit),
                },
            )
            .await?
        }
        Action::Show { id } => send(config, Operation::GetProposal { id }).await?,
        Action::Edit {
            id,
            title,
            summary,
            change,
            note,
            target_kind,
            target_root,
            target_paths,
            category,
            severity,
        } => {
            let edit = ProposalEditInput {
                title,
                summary,
                proposed_change: change,
                reviewer_note: note,
                target_kind,
                target_root,
                target_paths: (!target_paths.is_empty()).then_some(target_paths),
                category,
                severity,
            };
            send(
                config,
                Operation::EditProposal {
                    id,
                    edit,
                    review: None,
                },
            )
            .await?
        }
        Action::Approve(a) => {
            if a.dispatch {
                let req = DispatchRequest {
                    proposal_ids: a.ids,
                    target: AiTarget {
                        tool: a.tool,
                        instance: a.instance,
                        model: a.model,
                        effort: a.effort,
                    },
                    preference: a.preference,
                    mode: a.mode,
                    permission: a.permission,
                    git_commit: a.git_commit,
                    reviewer_note: a.note,
                    timeout_seconds: a.timeout,
                    user_authorized: true,
                };
                send(config, Operation::Dispatch { request: req }).await?
            } else {
                let mut updated = Vec::new();
                for id in a.ids {
                    let v = send(
                        config,
                        Operation::SetProposalStatus {
                            review: None,
                            id,
                            status: ProposalStatus::Approved,
                            reason: None,
                            suppress_days: None,
                        },
                    )
                    .await?;
                    updated.push(v["proposal"].clone());
                }
                serde_json::json!({"approved": updated})
            }
        }
        Action::Reject {
            ids,
            reason,
            suppress_days,
        } => {
            let mut updated = Vec::new();
            for id in ids {
                let v = send(
                    config,
                    Operation::SetProposalStatus {
                        review: None,
                        id,
                        status: ProposalStatus::Rejected,
                        reason: reason.clone(),
                        suppress_days,
                    },
                )
                .await?;
                updated.push(v["proposal"].clone());
            }
            serde_json::json!({"rejected": updated})
        }
        Action::Snooze { ids } => {
            let mut updated = Vec::new();
            for id in ids {
                let v = send(
                    config,
                    Operation::SetProposalStatus {
                        review: None,
                        id,
                        status: ProposalStatus::Snoozed,
                        reason: None,
                        suppress_days: None,
                    },
                )
                .await?;
                updated.push(v["proposal"].clone());
            }
            serde_json::json!({"snoozed": updated})
        }
        Action::Reopen { ids } => {
            let mut updated = Vec::new();
            for id in ids {
                let v = send(
                    config,
                    Operation::SetProposalStatus {
                        review: None,
                        id,
                        status: ProposalStatus::Pending,
                        reason: None,
                        suppress_days: None,
                    },
                )
                .await?;
                updated.push(v["proposal"].clone());
            }
            serde_json::json!({"reopened": updated})
        }
        Action::Dispatches { limit } => {
            send(config, Operation::ListDispatches { limit: Some(limit) }).await?
        }
        Action::Merge { id, keep_worktree } => {
            send(config, Operation::MergeWorktree { id, keep_worktree }).await?
        }
        Action::Policy { command } => match command {
            PolicyAction::List { enabled_only } => {
                send(config, Operation::ListPolicies { enabled_only }).await?
            }
            PolicyAction::Presets => send(config, Operation::Presets).await?,
            PolicyAction::AddPreset { key } => {
                let preset = insights::starter_presets()
                    .into_iter()
                    .find(|p| p.key == key)
                    .with_context(|| {
                        let names: Vec<_> = insights::starter_presets()
                            .into_iter()
                            .map(|p| p.key)
                            .collect();
                        format!("unknown preset '{key}'; available: {}", names.join(", "))
                    })?;
                send(
                    config,
                    Operation::SavePolicy {
                        policy: preset.policy,
                    },
                )
                .await?
            }
            PolicyAction::Create(args) => {
                let args = *args;
                let (distill_model, distill_effort, distill_preference) = (
                    args.distill_model,
                    args.distill_effort,
                    args.distill_preference,
                );
                let distill_target = args.distill_tool.map(|tool| DistillTarget {
                    target: AiTarget {
                        tool,
                        instance: None,
                        model: distill_model,
                        effort: distill_effort,
                    },
                    preference: distill_preference,
                    timeout_seconds: 300,
                });
                if args.action_mode == PolicyActionMode::AutoDistill {
                    ensure!(
                        distill_target.is_some(),
                        "--distill-tool is required when --action-mode auto-distill"
                    );
                }
                let policy = PolicyInput {
                    id: args.id,
                    name: args.name,
                    enabled: args.enabled,
                    scope_mode: args.scope_mode,
                    scope_paths: args.scope_paths,
                    target_ids: args.target_ids,
                    triggers: TriggerConfig {
                        schedule_interval_min: args.schedule_interval_min,
                        min_new_turns: args.min_new_turns,
                        min_idle_sec: args.min_idle_sec,
                        compaction_threshold: args.compaction_threshold,
                        steering_patterns: args.steering_patterns,
                        min_steering_matches: None,
                        repeated_failure_threshold: args.repeated_failure_threshold,
                        sleep_poll_threshold: args.sleep_poll_threshold,
                        todo_max_bytes: args.todo_max_bytes,
                        todo_max_checked: args.todo_max_checked,
                    },
                    action_mode: args.action_mode,
                    distill_target,
                    authorize_auto_distill: args.authorize_auto_distill,
                    cooldown_sec: args.cooldown_sec,
                    max_runs_per_day: args.max_runs_per_day,
                    min_quota_pct: args.min_quota_pct,
                };
                send(config, Operation::SavePolicy { policy }).await?
            }
            PolicyAction::Enable { id } => {
                send(config, Operation::SetPolicyEnabled { id, enabled: true }).await?
            }
            PolicyAction::Disable { id } => {
                send(config, Operation::SetPolicyEnabled { id, enabled: false }).await?
            }
            PolicyAction::Delete { id } => {
                send(
                    config,
                    Operation::DeletePolicy {
                        id,
                        updated_at: None,
                    },
                )
                .await?
            }
        },
        Action::Target { command } => match command {
            TargetAction::List { include_disabled } => {
                send(config, Operation::ListTargets { include_disabled }).await?
            }
            TargetAction::Add {
                kind,
                path,
                name,
                include_globs,
            } => {
                send(
                    config,
                    Operation::AddTarget {
                        target: NewTargetInput {
                            kind,
                            name,
                            root_path: path,
                            include_globs,
                            enabled: true,
                        },
                    },
                )
                .await?
            }
            TargetAction::Remove { id } => {
                send(
                    config,
                    Operation::RemoveTarget {
                        id,
                        updated_at: None,
                    },
                )
                .await?
            }
        },
        Action::Digests { status, limit } => {
            send(
                config,
                Operation::ListDigests {
                    status,
                    limit: Some(limit),
                },
            )
            .await?
        }
        Action::Scan {
            thread,
            distill_tool,
            distill_model,
            distill_effort,
            distill_preference,
            timeout,
        } => {
            let distill_target = if let Some(tool) = distill_tool {
                Some(DistillTarget {
                    target: AiTarget {
                        tool,
                        instance: None,
                        model: distill_model.unwrap_or_default(),
                        effort: distill_effort,
                    },
                    preference: distill_preference,
                    timeout_seconds: timeout,
                })
            } else if distill_model.is_some() || distill_preference.is_some() {
                bail!(
                    "--distill-tool is required when passing --distill-model or --distill-preference"
                );
            } else {
                None
            };
            send(
                config,
                Operation::Scan {
                    thread_id: thread,
                    distill_target,
                },
            )
            .await?
        }
        Action::Distill {
            digest_id,
            tool,
            model,
            effort,
            preference,
            target_ids,
            timeout,
        } => {
            send(
                config,
                Operation::DistillDigest {
                    digest_id,
                    distill_target: DistillTarget {
                        target: AiTarget {
                            tool,
                            instance: None,
                            model,
                            effort,
                        },
                        preference,
                        timeout_seconds: timeout,
                    },
                    target_ids,
                },
            )
            .await?
        }
    };
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}
