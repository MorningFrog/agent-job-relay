//! Review material, pin scope at admission, and reconcile the exact result.
//! CLI defaults and previously saved rules keep their original scope. The
//! interactive flow selects only the session project until the user opts in.
use super::*;
use crate::{
    ai::{Mode, Permission, Task as AiTask},
    core::now,
    storage::Store,
};
use rusqlite::{Connection, params};
use serde_json::json;

pub(super) enum Scope {
    Default,
    Configured(Vec<String>),
    Project(Vec<String>),
    Explicit(Vec<String>),
}

impl Scope {
    pub fn configured(ids: Vec<String>) -> Self {
        if ids.is_empty() {
            Self::Default
        } else {
            Self::Configured(ids)
        }
    }
}

pub(super) async fn load(store: &Store, id: String) -> Result<InsightDigest> {
    let digest = store
        .read(move |db| {
            ensure!(
                worker::pending_analysis(db, Some(&id))?.is_none(),
                "automatic analysis already pending"
            );
            store::get_digest(db, &id)
        })
        .await?
        .context("summary not found")?;
    ensure!(
        digest.status != DigestStatus::Distilling,
        "analysis already in progress"
    );
    Ok(digest)
}

fn select(db: &Connection, cwd: &str, scope: Scope) -> Result<Vec<InsightTarget>> {
    let project = store::ensure_discovered_project_target(db, Path::new(cwd))?
        .filter(|t| t.enabled && t.kind == TargetKind::Project);
    let mut selected = Vec::new();
    if matches!(scope, Scope::Default | Scope::Project(_))
        && let Some(root) = project
    {
        selected.push(root);
    }
    let all = store::list_targets(db, false)?;
    match scope {
        Scope::Default => {
            selected.extend(
                all.into_iter()
                    .filter(|t| {
                        t.kind != TargetKind::Project
                            || (Path::new(cwd).starts_with(&t.root_path)
                                && !selected.iter().any(|other| other.id == t.id))
                    })
                    .collect::<Vec<_>>(),
            );
        }
        Scope::Project(ids) | Scope::Explicit(ids) | Scope::Configured(ids) => {
            ensure!(ids.len() <= 64, "select at most 64 directories");
            for id in ids {
                let target = all
                    .iter()
                    .find(|t| t.id == id)
                    .context("selected directory unavailable; review directories")?;
                if !selected.iter().any(|t| t.id == target.id) {
                    selected.push(target.clone());
                }
            }
        }
    }
    Ok(selected)
}

// Keep the selection available for correction if reading any input fails.
// Launch always requires the complete material.
struct Selection {
    targets: Vec<InsightTarget>,
    material: Result<staging::Material>,
}

async fn prepare(store: &Store, digest: &InsightDigest, scope: Scope) -> Result<Selection> {
    let cwd = digest.cwd.clone();
    // Only reviewed selections and newly authorized rules opt into expanded
    // shared folder coverage. Preserve CLI and existing rule file selection.
    let reviewed = matches!(scope, Scope::Project(_) | Scope::Explicit(_));
    let (targets, existing) = store
        .call(move |db| {
            let tx = db.transaction()?;
            let targets = select(&tx, &cwd, scope)?;
            let existing = store::prior_suggestions(&tx, &targets)?;
            tx.commit()?;
            Ok((targets, existing))
        })
        .await?;
    let digest = digest.clone();
    Ok(tokio::task::spawn_blocking(move || Selection {
        material: staging::material(&digest, &targets, &existing, reviewed),
        targets,
    })
    .await?)
}

pub(super) async fn preview(store: &Store, id: String, ids: Option<Vec<String>>) -> Result<Value> {
    let digest = load(store, id).await?;
    let scope = ids.map_or_else(|| Scope::Project(vec![]), Scope::Explicit);
    let selection = prepare(store, &digest, scope).await?;
    let material = match selection.material {
        Ok(material) => material,
        Err(error) => {
            let Some(issue) = error.downcast_ref::<staging::Unreadable>() else {
                return Err(error);
            };
            return Ok(json!({
                "targets": selection.targets,
                "blocked_path": issue.0,
                "blocking_error": format!("{error:#}"),
            }));
        }
    };
    let mut result = serde_json::to_value(&material)?;
    result["review"] = json!(material.review(&digest)?);
    Ok(result)
}

fn check_targets(db: &Connection, allowed: &[InsightTarget]) -> Result<()> {
    for t in allowed {
        ensure!(
            store::get_target(db, &t.id)?
                .is_some_and(|v| v.enabled && v.root_path == t.root_path && v.kind == t.kind),
            "selected directory changed or was disabled; review directories"
        );
    }
    Ok(())
}

pub(super) async fn launch(
    store: &Store,
    digest: &InsightDigest,
    dt: &DistillTarget,
    scope: Scope,
    review: Option<(&str, Option<&str>)>,
    policy: Option<&InsightPolicy>,
) -> Result<String> {
    dt.validate()?;
    let selection = prepare(store, digest, scope).await?;
    let material = selection.material?;
    let targets = selection.targets;
    ensure!(!targets.is_empty(), "select at least one enabled directory");
    if let Some((expected, _)) = review {
        ensure!(
            material.review(digest)? == expected,
            "analysis material changed; review again"
        );
        ensure!(
            !dt.target.model.trim().is_empty(),
            "select a model for analysis"
        );
    }
    let cfg = store.config.clone();
    let (dir, files) = tokio::task::spawn_blocking(move || material.stage(&cfg)).await??;
    let task = AiTask {
        user_authorized: true,
        target: dt.target.clone(),
        preference: dt.preference.clone(),
        prompt: staging::prompt(review.and_then(|(_, lang)| lang)),
        mode: Mode::ReadOnly,
        permission: Some(Permission::ReadOnly),
        context: Some(format!(
            "Review the supplied summary {} (session {}).",
            digest.id, digest.thread_id
        )),
        files,
        snapshot_audit: true,
        ..Default::default()
    };
    let mut spec = task.spec(
        dir.clone(),
        format!("insight-distill-{}", crate::core::id()),
        dt.timeout_seconds,
    );
    spec.title = Some(format!(
        "Review docs and skills · {}",
        digest.thread_id.chars().take(12).collect::<String>()
    ));
    let digest = digest.clone();
    let stage = dir.to_string_lossy().into_owned();
    let rule = policy.cloned();
    let requested = dt.target.clone();
    let result = store.start_recorded(spec, None, move |tx, job| {
        let current = store::get_digest(tx, &digest.id)?.context("summary not found")?;
        ensure!(current.status == digest.status && current.distill_job_id == digest.distill_job_id
            && current.updated_at == digest.updated_at && current.status != DigestStatus::Distilling,
            "analysis already submitted or changed; check the summary");
        check_targets(tx, &targets)?;
        if let Some(rule) = rule {
            let saved = store::get_policy(tx, &rule.id)?.context("rule removed")?;
            ensure!(saved.enabled && saved.policy_authorized_at.is_some() && saved.updated_at == rule.updated_at
                && saved.action_mode == PolicyActionMode::AutoDistill
                && saved.distill_target == rule.distill_target && saved.target_ids == rule.target_ids
                && matches_policy_scope(&saved, &digest.cwd)
                && current.policy_id.as_ref() == Some(&rule.id)
                && current.status == DigestStatus::Created, "automatic analysis no longer authorized");
            ensure!(store::count_active_distillations(tx)? == 0, "automatic analysis already running");
            ensure!(store::count_policy_runs_last_24h(tx, &rule.id, now())? < rule.max_runs_per_day, "daily analysis limit reached");
        }
        let model = job.ai.as_ref().and_then(|a| a["target"]["model"].as_str()).unwrap_or(&requested.model);
        tx.execute("INSERT INTO insight_analyses(job_id,digest_id,targets_json,tool,model,created_at) VALUES(?,?,?,?,?,?)",
            params![job.job_id, digest.id, serde_json::to_string(&targets)?, requested.tool, model, now()])?;
        store::mark_digest_distilling(tx, &digest.id, &job.job_id, &stage)
    }).await;
    match result {
        Ok(job) => Ok(job.job_id),
        Err(e) => {
            // No job was admitted and this directory was created above.
            let _ = std::fs::remove_dir_all(&dir);
            Err(e)
        }
    }
}

fn current_attempt(db: &Connection, id: &str, job: &str) -> Result<bool> {
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM insight_digests WHERE id=? AND status='distilling' AND distill_job_id=?)",
        params![id, job], |r| r.get(0))?)
}

pub(super) async fn reconcile(store: &Store) -> Result<()> {
    let distilling = store
        .read(|db| store::list_digests(db, Some(DigestStatus::Distilling), 32))
        .await?;
    for digest in distilling {
        let Some(job_id) = digest.distill_job_id.clone() else {
            continue;
        };
        let Ok(job) = store.status(job_id.clone()).await else {
            continue;
        };
        if !job.status.is_terminal() {
            continue;
        }
        let outcome: Result<()> = async {
            ensure!(
                job.status == crate::core::JobState::Completed,
                "distillation job ended with status {}: {}",
                job.status.as_str(),
                job.detail.as_deref().unwrap_or("unknown error")
            );
            let tr =
                crate::ai::transcript(store, job_id.clone(), Some(job.run_id.clone()), false, None)
                    .await?;
            let distill_tool = tr["target"]["binary"]["tool"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .or_else(|| {
                    tr["input"]["target"]["tool"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                });
            let distill_model = tr["target"]["model"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .or_else(|| {
                    tr["input"]["target"]["model"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                });
            let raw = tr["response"]
                .as_str()
                .context("distillation job produced no response text")?;
            let jid = job_id.clone();
            let allowed: Vec<InsightTarget> = store.read(move |db| {
                let raw: String = db.query_row("SELECT targets_json FROM insight_analyses WHERE job_id=?", [&jid], |r| r.get(0))
                    .context("cannot verify the original analysis scope")?;
                Ok(serde_json::from_str(&raw)?)
            }).await?;
            let mut candidates =
                parse_distillation_output(raw, &allowed, &digest.id, &digest.thread_id, now())?;
            for c in &mut candidates {
                c.evidence.distill_tool = distill_tool.clone();
                c.evidence.distill_model = distill_model.clone();
            }
            let jid = job_id.clone();
            store
                .call({
                    let did = digest.id.clone();
                    move |db| {
                        let tx =
                            db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                        if !current_attempt(&tx, &did, &jid)? { return Ok(()); }
                        check_targets(&tx, &allowed)?;
                        let mut created = Vec::new();
                        let mut updated = Vec::new();
                        let mut suppressed = Vec::new();
                        for c in &candidates {
                            match store::upsert_proposal(&tx, c)? {
                                store::UpsertOutcome::Created(id) => created.push(id),
                                store::UpsertOutcome::Merged(id) => updated.push(id),
                                store::UpsertOutcome::Suppressed(id) => suppressed.push(id),
                            }
                        }
                        let outcome = json!({"created":created, "updated":updated, "suppressed":suppressed});
                        tx.execute("UPDATE insight_analyses SET outcome_json=?,tool=COALESCE(?,tool),model=COALESCE(?,model) WHERE job_id=?",
                            params![outcome.to_string(),distill_tool,distill_model,jid])?;
                        store::finish_digest(&tx, &did, DigestStatus::Distilled, None)?;
                        tx.commit()?;
                        Ok(())
                    }
                })
                .await?;
            Ok(())
        }
        .await;

        if let Err(err) = outcome {
            let did = digest.id.clone();
            let msg = format!("{err:#}");
            store
                .call(move |db| {
                    let tx =
                        db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                    if !current_attempt(&tx, &did, &job_id)? {
                        return Ok(());
                    }
                    tx.execute(
                        "UPDATE insight_analyses SET error=? WHERE job_id=?",
                        params![msg, job_id],
                    )?;
                    store::finish_digest(&tx, &did, DigestStatus::DistillFailed, Some(&msg))?;
                    tx.commit()?;
                    Ok(())
                })
                .await?;
        }
        if let Some(path) = digest.staging_dir {
            let config = store.config.clone();
            let _ = tokio::task::spawn_blocking(move || {
                staging::remove_recorded_stage(&config, Path::new(&path), &digest.id)
            })
            .await;
        }
    }
    Ok(())
}
