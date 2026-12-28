//! Unified proposal approval, grouping by target root, AI delegation dispatch,
//! and completion reconciliation.
use super::*;
use crate::{
    ai::{Mode, Permission, Target as AiTarget, Task as AiTask},
    core::{id, now},
    storage::Store,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DispatchRequest {
    pub proposal_ids: Vec<String>,
    pub target: AiTarget,
    #[serde(default)]
    pub preference: Option<String>,
    /// Defaults to Isolated for Git repos and WorkspaceEdit (+snapshot_audit) for non-Git roots.
    #[serde(default)]
    pub mode: Option<Mode>,
    #[serde(default)]
    pub permission: Option<Permission>,
    #[serde(default)]
    pub git_commit: bool,
    #[serde(default)]
    pub reviewer_note: Option<String>,
    #[serde(default = "default_apply_timeout")]
    pub timeout_seconds: u64,
    #[serde(default)]
    pub user_authorized: bool,
}

fn default_apply_timeout() -> u64 {
    600
}

impl DispatchRequest {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.user_authorized,
            "explicit user authorization is required to dispatch proposals"
        );
        ensure!(
            !self.proposal_ids.is_empty() && self.proposal_ids.len() <= 32,
            "select 1..=32 proposals to dispatch"
        );
        for pid in &self.proposal_ids {
            crate::core::validate_id(pid)?;
        }
        ensure!(
            !self.target.tool.trim().is_empty(),
            "target.tool is required"
        );
        ensure!(
            (60..=3600).contains(&self.timeout_seconds),
            "timeout_seconds must be 60..=3600"
        );
        Ok(())
    }
}

fn build_unified_prompt(
    target_root: &str,
    proposals: &[InsightProposal],
    reviewer_note: Option<&str>,
    is_git: bool,
) -> String {
    let mut out = String::new();
    out.push_str("Apply the following user-approved documentation/skill proposals cleanly in this workspace.\n");
    out.push_str("Rules:\n");
    out.push_str("- Edit ONLY the authorized write_paths listed below.\n");
    out.push_str("- Keep instructions concise, avoid duplication, and match each file's existing style, language, and Markdown formatting.\n");
    out.push_str("- Preserve all unrelated content and verify internal links/paths.\n");
    if is_git {
        out.push_str("- Do not push or touch external branches.\n");
    }
    if let Some(note) = reviewer_note.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str("\nGlobal reviewer instructions:\n");
        out.push_str(note);
        out.push('\n');
    }
    out.push_str(&format!(
        "\nTarget root: {target_root}\nApproved proposals ({}):\n",
        proposals.len()
    ));
    for (idx, p) in proposals.iter().enumerate() {
        out.push_str(&format!(
            "\n{}. [{} / {} / {}] {}\n   Files: {}\n   Rationale: {}\n   Proposed change:\n   {}\n",
            idx + 1,
            p.target_kind.as_str(),
            p.category.as_str(),
            p.severity.as_str(),
            p.title,
            p.target_paths.join(", "),
            p.summary,
            p.proposed_change
        ));
        if let Some(note) = p.reviewer_note.as_deref().filter(|s| !s.is_empty()) {
            out.push_str(&format!("   Proposal reviewer note: {note}\n"));
        }
        if let Some(ev) = p.evidence.last()
            && !ev.excerpt.is_empty()
        {
            out.push_str(&format!(
                "   Verified evidence (thread {}): {}\n",
                ev.thread_id, ev.excerpt
            ));
        }
    }
    out
}

/// Approve and dispatch a batch of proposals, automatically grouping them by target root
/// into one unified AI delegation job per repository / non-Git doc root.
pub async fn approve_and_dispatch(store: &Store, req: DispatchRequest) -> Result<InsightDispatch> {
    req.validate()?;
    let pids = req.proposal_ids.clone();
    let proposals: Vec<InsightProposal> = store
        .read(move |db| {
            let mut list = Vec::with_capacity(pids.len());
            for pid in &pids {
                let prop = store::get_proposal(db, pid)?
                    .with_context(|| format!("proposal {pid} not found"))?;
                ensure!(
                    matches!(
                        prop.status,
                        ProposalStatus::Pending
                            | ProposalStatus::Approved
                            | ProposalStatus::Snoozed
                            | ProposalStatus::ApplyFailed
                    ),
                    "proposal {} is in state {} and cannot be dispatched",
                    prop.id,
                    prop.status.as_str()
                );
                ensure!(
                    !prop.target_paths.is_empty(),
                    "proposal {} has no target_paths",
                    prop.id
                );
                list.push(prop);
            }
            Ok(list)
        })
        .await?;

    // Group proposals deterministically by canonical target_root.
    let mut grouped: BTreeMap<String, Vec<InsightProposal>> = BTreeMap::new();
    for prop in proposals {
        let canonical = normalize_root_path(Path::new(&prop.target_root))?;
        let key = canonical.to_string_lossy().into_owned();
        grouped.entry(key).or_default().push(prop);
    }

    let dispatch_id = id();
    let mut group_jobs = Vec::with_capacity(grouped.len());
    let mut all_proposal_ids = Vec::new();
    let mut summary_parts = Vec::new();

    for (idx, (root_str, group_props)) in grouped.into_iter().enumerate() {
        let root_path = PathBuf::from(&root_str);
        let is_git = is_git_root(&root_path);
        let mut write_paths = Vec::new();
        let mut prop_ids = Vec::new();
        for p in &group_props {
            prop_ids.push(p.id.clone());
            all_proposal_ids.push(p.id.clone());
            for rel in &p.target_paths {
                let clean = validate_relative_target_path(rel)?;
                if !write_paths.contains(&clean) {
                    write_paths.push(clean);
                }
            }
        }
        ensure!(
            write_paths.len() <= 64,
            "target root {root_str} exceeds AI delegation 64-file limit"
        );

        let (effective_mode, snapshot_audit, effective_commit) = if is_git {
            let m = req.mode.unwrap_or(Mode::Isolated);
            ensure!(
                !m.read_only(),
                "dispatching approved edits requires an editable mode (isolated or workspace-edit)"
            );
            (m, false, req.git_commit)
        } else {
            // Non-Git parent doc root: use snapshot-hash verification on explicit write_paths.
            if let Some(m) = req.mode {
                ensure!(
                    matches!(m, Mode::WorkspaceEdit | Mode::Configured | Mode::Isolated),
                    "non-Git doc roots require workspace-edit mode"
                );
            }
            (Mode::WorkspaceEdit, true, false)
        };
        let effective_perm = req.permission.unwrap_or(Permission::Edit);
        ensure!(
            effective_perm != Permission::ReadOnly,
            "dispatching approved edits cannot use read-only permission"
        );

        let prompt = build_unified_prompt(
            &root_str,
            &group_props,
            req.reviewer_note.as_deref(),
            is_git,
        );
        ensure!(
            prompt.len() <= 32_768,
            "unified prompt for {root_str} exceeds 32 KiB; dispatch fewer proposals in one batch"
        );
        let task = AiTask {
            user_authorized: true,
            target: req.target.clone(),
            previous_job: None,
            alternatives: vec![],
            preference: req.preference.clone(),
            prompt,
            mode: effective_mode,
            permission: Some(effective_perm),
            context: Some(format!(
                "AgentJobRelay unified insight dispatch {dispatch_id} ({} proposals).",
                group_props.len()
            )),
            base_commit: None,
            files: write_paths.clone(),
            write_paths: write_paths.clone(),
            git_commit: effective_commit,
            snapshot_audit,
            request_id: None,
            job_limit: None,
        };
        let idem_key = format!("insight-dispatch-{dispatch_id}-{idx}");
        let mut spec = task.spec(root_path.clone(), idem_key, req.timeout_seconds);
        let root_label = root_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| root_str.clone());
        spec.title = Some(
            format!("Apply {} insight(s) to {root_label}", group_props.len())
                .chars()
                .take(80)
                .collect(),
        );

        let job = store
            .start(spec)
            .await
            .with_context(|| format!("failed to submit AI delegation for {root_str}"))?;
        let worktree_path = job
            .ai
            .as_ref()
            .and_then(|ai| ai["target"]["worktree"].as_str())
            .map(String::from);

        summary_parts.push(format!("{root_label} ({})", group_props.len()));
        group_jobs.push(DispatchGroupJob {
            target_root: root_str,
            is_git_repo: is_git,
            job_id: job.job_id,
            run_id: job.run_id,
            proposal_ids: prop_ids,
            write_paths,
            worktree_path,
            status: "dispatched".into(),
            error: None,
        });
    }

    let t = now();
    let dispatch = InsightDispatch {
        id: dispatch_id,
        dispatch_kind: DispatchKind::AiDelegation,
        request_summary: format!("Unified apply: {}", summary_parts.join(", ")),
        reviewer_note: req
            .reviewer_note
            .map(|s| s.trim().chars().take(2000).collect::<String>())
            .filter(|s| !s.is_empty()),
        ai_target: json!({"target": req.target, "preference": req.preference}),
        mode: serde_json::to_value(req.mode.unwrap_or(Mode::Isolated))?
            .as_str()
            .unwrap_or("isolated")
            .to_owned(),
        permission: serde_json::to_value(req.permission.unwrap_or(Permission::Edit))?
            .as_str()
            .unwrap_or("edit")
            .to_owned(),
        git_commit: req.git_commit,
        proposal_ids: all_proposal_ids,
        group_jobs,
        status: DispatchStatus::Dispatched,
        created_at: t,
        updated_at: t,
    };

    let saved = dispatch.clone();
    store
        .call(move |db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            store::insert_dispatch(&tx, &saved)?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    store.insights_wake.notify_one();
    Ok(dispatch)
}

/// Reconcile in-flight dispatches against completed/failed AI delegation jobs.
pub async fn reconcile_dispatches(store: &Store) -> Result<()> {
    let active: Vec<InsightDispatch> = store
        .read(|db| {
            let all = store::list_dispatches(db, 64)?;
            Ok(all
                .into_iter()
                .filter(|d| d.status == DispatchStatus::Dispatched)
                .collect())
        })
        .await?;

    for dispatch in active {
        let mut updated_groups = dispatch.group_jobs.clone();
        let mut any_changed = false;
        let mut completed_count = 0usize;
        let mut failed_count = 0usize;
        let mut running_count = 0usize;

        for group in &mut updated_groups {
            if matches!(group.status.as_str(), "completed" | "failed") {
                if group.status == "completed" {
                    completed_count += 1;
                } else {
                    failed_count += 1;
                }
                continue;
            }
            let Ok(job) = store.status(group.job_id.clone()).await else {
                running_count += 1;
                continue;
            };
            if !job.status.is_terminal() {
                running_count += 1;
                continue;
            }
            any_changed = true;
            let ai_res = job.ai.as_ref().and_then(|a| a.get("result"));
            let worktree = job
                .ai
                .as_ref()
                .and_then(|a| a["target"]["worktree"].as_str())
                .map(String::from)
                .or_else(|| group.worktree_path.clone());
            group.worktree_path = worktree.clone();
            let changed_files: Vec<String> = ai_res
                .and_then(|r| r["changed_files"].as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            let succeeded = job.status == crate::core::JobState::Completed
                && ai_res.is_some_and(|r| r["success"] == true);

            if succeeded {
                group.status = "completed".into();
                group.error = None;
                completed_count += 1;
                let prop_ids = group.proposal_ids.clone();
                let wt = worktree.clone();
                let files = changed_files.clone();
                let in_wt = wt.is_some();
                store
                    .call(move |db| {
                        let tx =
                            db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                        for pid in &prop_ids {
                            store::mark_proposal_applied(&tx, pid, in_wt, wt.as_deref(), &files)?;
                        }
                        tx.commit()?;
                        Ok(())
                    })
                    .await?;
            } else {
                let err_msg = ai_res
                    .and_then(|r| r["audit_error"].as_str().or_else(|| r["error"].as_str()))
                    .or(job.detail.as_deref())
                    .unwrap_or("AI delegation failed")
                    .to_owned();
                group.status = "failed".into();
                group.error = Some(err_msg.clone());
                failed_count += 1;
                let prop_ids = group.proposal_ids.clone();
                store
                    .call(move |db| {
                        let tx =
                            db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                        for pid in &prop_ids {
                            store::mark_proposal_apply_failed(&tx, pid, &err_msg)?;
                        }
                        tx.commit()?;
                        Ok(())
                    })
                    .await?;
            }
        }

        if any_changed {
            let next_status = if running_count > 0 {
                DispatchStatus::Dispatched
            } else if failed_count == 0 {
                DispatchStatus::Completed
            } else if completed_count == 0 {
                DispatchStatus::Failed
            } else {
                DispatchStatus::Partial
            };
            let did = dispatch.id.clone();
            store
                .call(move |db| {
                    let tx =
                        db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                    store::update_dispatch_groups(&tx, &did, &updated_groups, next_status)?;
                    tx.commit()?;
                    Ok(())
                })
                .await?;
        }
    }
    Ok(())
}

/// Preview grouping of selected proposals before submission (for WebUI dispatch drawer).
pub async fn preview_groups(store: &Store, proposal_ids: Vec<String>) -> Result<Value> {
    ensure!(
        !proposal_ids.is_empty() && proposal_ids.len() <= 32,
        "select 1..=32 proposals"
    );
    for pid in &proposal_ids {
        crate::core::validate_id(pid)?;
    }
    let props = store
        .read(move |db| {
            let mut out = Vec::with_capacity(proposal_ids.len());
            for pid in &proposal_ids {
                if let Some(p) = store::get_proposal(db, pid)? {
                    out.push(p);
                } else {
                    bail!("proposal {pid} not found");
                }
            }
            Ok(out)
        })
        .await?;

    let mut groups: BTreeMap<String, Vec<InsightProposal>> = BTreeMap::new();
    for p in props {
        groups.entry(p.target_root.clone()).or_default().push(p);
    }
    let mut rows = Vec::new();
    for (root, list) in groups {
        let is_git = is_git_root(Path::new(&root));
        let mut files = Vec::new();
        let mut ids = Vec::new();
        for p in &list {
            ids.push(p.id.clone());
            for f in &p.target_paths {
                if !files.contains(f) {
                    files.push(f.clone());
                }
            }
        }
        rows.push(json!({
            "target_root": root,
            "is_git_repo": is_git,
            "recommended_mode": if is_git { "isolated" } else { "workspace-edit" },
            "verification": if is_git { "git_worktree" } else { "snapshot_hash" },
            "proposal_ids": ids,
            "write_paths": files,
            "count": list.len(),
        }));
    }
    Ok(json!({"groups": rows}))
}
