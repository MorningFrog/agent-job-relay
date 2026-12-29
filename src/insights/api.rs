//! Shared Insights operations invoked by the authenticated Web HTTP handler,
//! private daemon IPC (CLI), and read-only MCP query tools.
use super::*;
use crate::storage::Store;
use anyhow::{Context, Result};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DigestQuery {
    #[serde(default)]
    pub status: Option<DigestStatus>,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Clone, Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PolicyQuery {
    #[serde(default)]
    pub enabled_only: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Overview,
    Workspace,
    Browse {
        page: browse::Page,
        #[serde(default)]
        offset: u32,
        limit: Option<u32>,
    },
    Summary,
    ListProposals {
        #[serde(default)]
        status: Option<ProposalStatus>,
        #[serde(default)]
        target_kind: Option<ProposalTargetKind>,
        #[serde(default)]
        target_root: Option<String>,
        #[serde(default)]
        category: Option<ProposalCategory>,
        #[serde(default)]
        limit: Option<u32>,
    },
    GetProposal {
        id: String,
    },
    EditProposal {
        id: String,
        edit: ProposalEditInput,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        review: Option<String>,
    },
    SetProposalStatus {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        review: Option<String>,
        status: ProposalStatus,
        #[serde(default)]
        reason: Option<String>,
        #[serde(default)]
        suppress_days: Option<u32>,
    },
    PreviewDispatch {
        proposal_ids: Vec<String>,
    },
    DispatchReviewed {
        request: dispatch::DispatchRequest,
        review: String,
    },
    Dispatch {
        request: dispatch::DispatchRequest,
    },
    ListDispatches {
        #[serde(default)]
        limit: Option<u32>,
    },
    PreviewMerge {
        id: String,
    },
    MergeReviewed {
        id: String,
        review: String,
        keep_worktree: bool,
    },
    MergeWorktree {
        id: String,
        #[serde(default)]
        keep_worktree: bool,
    },
    ListPolicies {
        #[serde(default)]
        enabled_only: bool,
    },
    Presets,
    PreviewRuleScope {
        scope_mode: PolicyScopeMode,
        scope_paths: Vec<String>,
    },
    SaveRule {
        policy: PolicyInput,
        include_project: bool,
        updated_at: Option<i64>,
    },
    SetRuleEnabled {
        id: String,
        updated_at: i64,
        enabled: bool,
    },
    SavePolicy {
        policy: PolicyInput,
    },
    SetPolicyEnabled {
        id: String,
        enabled: bool,
    },
    DeletePolicy {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        updated_at: Option<i64>,
    },
    ListTargets {
        #[serde(default)]
        include_disabled: bool,
    },
    AddTarget {
        target: NewTargetInput,
    },
    RemoveTarget {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        updated_at: Option<i64>,
    },
    SetTargetEnabled {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        updated_at: Option<i64>,
        enabled: bool,
    },
    ListDigests {
        #[serde(default)]
        status: Option<DigestStatus>,
        #[serde(default)]
        limit: Option<u32>,
    },
    Scan {
        #[serde(default)]
        thread_id: Option<String>,
        #[serde(default)]
        distill_target: Option<DistillTarget>,
    },
    PreviewAnalysis {
        digest_id: String,
        target_ids: Option<Vec<String>>,
    },
    StartAnalysis {
        digest_id: String,
        target_ids: Vec<String>,
        review: String,
        distill_target: DistillTarget,
        language: Option<String>,
    },
    DistillDigest {
        digest_id: String,
        distill_target: DistillTarget,
        #[serde(default)]
        target_ids: Vec<String>,
    },
}

pub(crate) async fn add_target(
    store: &Store,
    target: NewTargetInput,
    replace: bool,
) -> Result<Value> {
    let saved = store
        .call(move |db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let t = store::register_target(&tx, &target, replace)?;
            tx.commit()?;
            Ok(t)
        })
        .await?;
    Ok(json!({"target": saved}))
}

pub async fn handle(store: &Store, op: Operation) -> Result<Value> {
    match op {
        Operation::Workspace => {
            analysis::reconcile(store).await?;
            dispatch::reconcile_dispatches(store).await?;
            let connected = store.codex_rpc.lock().ok().is_some_and(|g| g.is_some());
            store
                .read(move |db| browse::workspace(&*db.transaction()?, connected))
                .await
        }
        Operation::PreviewRuleScope {
            scope_mode,
            scope_paths,
        } => {
            validate_scope_paths(&scope_paths)?;
            store
                .read(move |db| browse::rule_scope(&*db.transaction()?, scope_mode, &scope_paths))
                .await
        }
        Operation::Browse {
            page,
            offset,
            limit,
        } => {
            store
                .read(move |db| {
                    browse::browse(&*db.transaction()?, page, offset, limit.unwrap_or(12))
                })
                .await
        }
        Operation::Overview => {
            // Reconcile any finished distillations/dispatches opportunistically on overview load.
            let _ = analysis::reconcile(store).await;
            let _ = dispatch::reconcile_dispatches(store).await;
            let codex_connected = store.codex_rpc.lock().ok().is_some_and(|g| g.is_some());
            let data = store
                .read(move |db| {
                    let pending_count = store::count_pending_proposals(db)?;
                    let active_distillations = store::count_active_distillations(db)?;
                    let targets = store::list_targets(db, true)?;
                    let policies = store::list_policies(db, false)?;
                    let digests = store::list_digests(db, None, 50)?;
                    let proposals = store::list_proposals(db, &store::ProposalFilter::default())?;
                    let dispatches = store::list_dispatches(db, 30)?;
                    Ok(json!({
                        "pending_count": pending_count,
                        "active_distillations": active_distillations,
                        "codex_connected": codex_connected,
                        "presets": starter_presets(),
                        "targets": targets,
                        "policies": policies,
                        "digests": digests,
                        "proposals": proposals,
                        "dispatches": dispatches,
                    }))
                })
                .await?;
            Ok(data)
        }
        Operation::Summary => {
            let codex_connected = store.codex_rpc.lock().ok().is_some_and(|g| g.is_some());
            store
                .read(move |db| {
                    let pending_count = store::count_pending_proposals(db)?;
                    let active_distillations = store::count_active_distillations(db)?;
                    let enabled_policies = store::list_policies(db, true)?.len();
                    Ok(json!({
                        "pending_count": pending_count,
                        "active_distillations": active_distillations,
                        "enabled_policies": enabled_policies,
                        "codex_connected": codex_connected,
                    }))
                })
                .await
        }
        Operation::ListProposals {
            status,
            target_kind,
            target_root,
            category,
            limit,
        } => {
            let filter = store::ProposalFilter {
                status,
                target_kind,
                target_root,
                category,
                limit,
            };
            let proposals = store
                .read(move |db| store::list_proposals(db, &filter))
                .await?;
            Ok(json!({"proposals": proposals}))
        }
        Operation::GetProposal { id } => {
            let prop = store
                .read(move |db| store::get_proposal(db, &id))
                .await?
                .context("proposal not found")?;
            Ok(json!({"proposal": prop}))
        }
        Operation::EditProposal { id, edit, review } => {
            let prop = store
                .call(move |db| {
                    let tx =
                        db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                    store::check_review(&tx, &id, review.as_deref())?;
                    let p = store::edit_proposal(&tx, &id, &edit)?;
                    tx.commit()?;
                    Ok(p)
                })
                .await?;
            Ok(json!({"proposal": prop}))
        }
        Operation::SetProposalStatus {
            id,
            review,
            status,
            reason,
            suppress_days,
        } => {
            let _guard = if status == ProposalStatus::Superseded {
                Some(merge::MERGE_LOCK.lock().await)
            } else {
                None
            };
            let prop = store
                .call(move |db| {
                    let tx =
                        db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                    store::check_review(&tx, &id, review.as_deref())?;
                    let p = store::set_proposal_status(
                        &tx,
                        &id,
                        status,
                        reason.as_deref(),
                        suppress_days,
                    )?;
                    tx.commit()?;
                    Ok(p)
                })
                .await?;
            Ok(json!({"proposal": prop}))
        }
        Operation::PreviewDispatch { proposal_ids } => {
            dispatch::preview_groups(store, proposal_ids).await
        }
        Operation::DispatchReviewed { request, review } => {
            let d = dispatch::submit(store, request, Some(&review)).await?;
            Ok(json!({"dispatch":d}))
        }
        Operation::Dispatch { request } => {
            let d = dispatch::approve_and_dispatch(store, request).await?;
            Ok(json!({"dispatch": d}))
        }
        Operation::ListDispatches { limit } => {
            let rows = store
                .read(move |db| store::list_dispatches(db, limit.unwrap_or(30)))
                .await?;
            Ok(json!({"dispatches": rows}))
        }
        Operation::PreviewMerge { id } => merge::preview(store, &id).await,
        Operation::MergeReviewed {
            id,
            review,
            keep_worktree,
        } => merge::apply(store, &id, keep_worktree, Some(&review)).await,
        Operation::MergeWorktree { id, keep_worktree } => {
            merge::merge_from_worktree(store, &id, keep_worktree).await
        }
        Operation::ListPolicies { enabled_only } => {
            let rows = store
                .read(move |db| store::list_policies(db, enabled_only))
                .await?;
            Ok(json!({"policies": rows}))
        }
        Operation::Presets => Ok(json!({"presets": starter_presets()})),
        Operation::SaveRule {
            policy,
            include_project,
            updated_at,
        } => {
            let saved = store
                .call(move |db| {
                    let tx =
                        db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                    if let Some(id) = &policy.id {
                        anyhow::ensure!(
                            store::get_policy(&tx, id)?
                                .is_some_and(|rule| Some(rule.updated_at) == updated_at),
                            "rule changed; refresh before saving"
                        );
                    }
                    let rule = store::save_rule(&tx, &policy, include_project)?;
                    tx.commit()?;
                    Ok(rule)
                })
                .await?;
            store.insights_wake.notify_one();
            Ok(json!({"policy":saved}))
        }
        Operation::SetRuleEnabled {
            id,
            enabled,
            updated_at,
        } => {
            let saved = store.call(move |db| {
                let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                anyhow::ensure!(store::get_policy(&tx,&id)?.is_some_and(|rule| rule.updated_at==updated_at),
                    "rule changed; refresh before enabling");
                // Start with new activity even for a legacy rule. NULL keeps
                // its configured directory selection intact.
                tx.execute("INSERT OR IGNORE INTO insight_rule_settings(policy_id,eligible_from) VALUES(?,?)",
                    rusqlite::params![id,crate::core::now()])?;
                let rule = store::set_policy_enabled(&tx,&id,enabled)?;
                tx.commit()?;
                Ok(rule)
            }).await?;
            store.insights_wake.notify_one();
            Ok(json!({"policy":saved}))
        }
        Operation::SavePolicy { policy } => {
            let saved = store
                .call(move |db| {
                    let tx =
                        db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                    let p = store::upsert_policy(&tx, &policy)?;
                    tx.commit()?;
                    Ok(p)
                })
                .await?;
            store.insights_wake.notify_one();
            Ok(json!({"policy": saved}))
        }
        Operation::SetPolicyEnabled { id, enabled } => {
            let saved = store
                .call(move |db| {
                    let tx =
                        db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                    let p = store::set_policy_enabled(&tx, &id, enabled)?;
                    tx.commit()?;
                    Ok(p)
                })
                .await?;
            store.insights_wake.notify_one();
            Ok(json!({"policy": saved}))
        }
        Operation::DeletePolicy { id, updated_at } => {
            let deleted = store
                .call(move |db| {
                    let tx =
                        db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                    if let Some(expected) = updated_at {
                        anyhow::ensure!(
                            store::get_policy(&tx, &id)?
                                .is_some_and(|rule| rule.updated_at == expected),
                            "rule changed since review"
                        );
                    }
                    let ok = store::delete_policy(&tx, &id)?;
                    tx.commit()?;
                    Ok(ok)
                })
                .await?;
            Ok(json!({"deleted": deleted}))
        }
        Operation::ListTargets { include_disabled } => {
            let rows = store
                .read(move |db| store::list_targets(db, include_disabled))
                .await?;
            Ok(json!({"targets": rows}))
        }
        Operation::AddTarget { target } => add_target(store, target, true).await,
        Operation::SetTargetEnabled {
            id,
            enabled,
            updated_at,
        } => {
            let saved = store
                .call(move |db| {
                    let tx =
                        db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                    store::check_target_review(&tx, &id, updated_at)?;
                    tx.execute(
                        "UPDATE insight_targets SET enabled=?, updated_at=MAX(updated_at + 1, ?) WHERE id=?",
                        rusqlite::params![enabled, crate::core::now(), id],
                    )?;
                    let target = store::get_target(&tx, &id)?.context("directory not found")?;
                    tx.commit()?;
                    Ok(target)
                })
                .await?;
            Ok(json!({"target":saved}))
        }
        Operation::RemoveTarget { id, updated_at } => {
            let deleted = store
                .call(move |db| {
                    let tx =
                        db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                    store::check_target_review(&tx, &id, updated_at)?;
                    let ok = store::remove_target(&tx, &id)?;
                    tx.commit()?;
                    Ok(ok)
                })
                .await?;
            Ok(json!({"deleted": deleted}))
        }
        Operation::ListDigests { status, limit } => {
            let rows = store
                .read(move |db| store::list_digests(db, status, limit.unwrap_or(50)))
                .await?;
            Ok(json!({"digests": rows}))
        }
        Operation::Scan {
            thread_id,
            distill_target,
        } => worker::manual_scan(store, thread_id, distill_target).await,
        Operation::PreviewAnalysis {
            digest_id,
            target_ids,
        } => analysis::preview(store, digest_id, target_ids).await,
        Operation::StartAnalysis {
            digest_id,
            target_ids,
            review,
            distill_target,
            language,
        } => {
            let digest = analysis::load(store, digest_id).await?;
            let job = analysis::launch(
                store,
                &digest,
                &distill_target,
                analysis::Scope::Explicit(target_ids),
                Some((&review, language.as_deref())),
                None,
            )
            .await?;
            Ok(json!({"digest_id": digest.id, "distill_job_id": job, "status":"distilling"}))
        }
        Operation::DistillDigest {
            digest_id,
            distill_target,
            target_ids,
        } => worker::distill_digest_now(store, &digest_id, distill_target, target_ids).await,
    }
}

/// Read-only MCP queries directly against SQLite without mutating state.
pub async fn mcp_proposals(store: &Store, filter: store::ProposalFilter) -> Result<Value> {
    let rows = store
        .read(move |db| store::list_proposals(db, &filter))
        .await?;
    Ok(json!({"proposals": rows, "count": rows.len()}))
}

pub async fn mcp_digests(store: &Store, query: DigestQuery) -> Result<Value> {
    let rows = store
        .read(move |db| store::list_digests(db, query.status, query.limit.unwrap_or(20)))
        .await?;
    Ok(json!({"digests": rows, "count": rows.len()}))
}

pub async fn mcp_policies(store: &Store, query: PolicyQuery) -> Result<Value> {
    let rows = store
        .read(move |db| store::list_policies(db, query.enabled_only))
        .await?;
    Ok(json!({"policies": rows, "count": rows.len()}))
}
