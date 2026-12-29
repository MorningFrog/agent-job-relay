//! Background Insights worker: reconciles Stage-2 distillations & Stage-3
//! dispatches, periodically scans active Codex threads via the shared app-server
//! handle, evaluates trigger policies, and enforces quota & 1-slot caps.
use super::*;
use crate::{core::now, storage::Store};
use anyhow::{Context, Result, ensure};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio::sync::watch;

const WORKER_TICK_SECS: u64 = 30;
const STAGING_TTL_MS: i64 = 24 * 60 * 60 * 1000;

pub async fn run(store: Store, mut stopped: watch::Receiver<bool>) {
    let mut last_cleanup = 0i64;
    loop {
        if *stopped.borrow_and_update() {
            return;
        }
        if let Err(err) = tick(&store).await {
            tracing::debug!(error = %err, "insights worker tick deferred");
        }
        let t = now();
        if t.saturating_sub(last_cleanup) >= 3_600_000 {
            let cfg = store.config.clone();
            let _ = tokio::task::spawn_blocking(move || {
                staging::cleanup_stale_staging(&cfg, STAGING_TTL_MS);
            })
            .await;
            last_cleanup = t;
        }
        tokio::select! {
            _ = stopped.changed() => return,
            _ = store.insights_wake.notified() => {}
            _ = tokio::time::sleep(Duration::from_secs(WORKER_TICK_SECS)) => {}
        }
    }
}

pub async fn tick(store: &Store) -> Result<()> {
    analysis::reconcile(store).await?;
    dispatch::reconcile_dispatches(store).await?;
    process_pending_auto_distill(store).await?;
    evaluate_enabled_policies(store).await?;
    Ok(())
}

/// Manual scan (CLI/Web): scans one thread (or recent Codex threads), emits a
/// digest, and optionally launches Stage-2 read-only distillation immediately.
pub async fn manual_scan(
    store: &Store,
    thread_id: Option<String>,
    distill_target: Option<DistillTarget>,
) -> Result<Value> {
    let rpc = store
        .codex_rpc
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .context(
            "Codex app-server is not connected; wait for Codex session discovery to connect",
        )?;

    let single = thread_id.is_some();
    let threads: Vec<(String, String)> = store
        .read(move |db| {
            if let Some(tid) = thread_id {
                let row: (String, String) = db
                    .query_row(
                        "SELECT thread_id, cwd FROM codex_sessions WHERE thread_id=?",
                        [&tid],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?.context("selected Codex session not found")?;
                Ok(vec![row])
            } else {
                let mut stmt = db.prepare(
                    "SELECT thread_id, cwd FROM codex_sessions WHERE cwd <> '' ORDER BY updated_at DESC LIMIT 10",
                )?;
                let rows = stmt
                    .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            }
        })
        .await?;

    let mut created_digests = Vec::new();
    let mut errors = Vec::new();
    let mut previous = None;
    let default_patterns: Vec<String> = vec![
        "AGENTS.md".into(),
        "SKILL.md".into(),
        "写入".into(),
        "记住".into(),
    ];

    for (tid, cwd) in threads {
        let prior = store
            .read({
                let tid = tid.clone();
                move |db| store::get_watermark(db, &tid)
            })
            .await?;
        let mut delta = match extractor::scan_thread(
            &rpc,
            store,
            &tid,
            &cwd,
            prior.as_ref(),
            &default_patterns,
        )
        .await
        {
            Ok(delta) => delta,
            Err(e) if single => return Err(e.context("could not read the selected Codex session")),
            Err(e) => {
                errors.push(json!({"thread_id": tid, "error": format!("{e:#}")}));
                continue;
            }
        };
        if delta.new_items == 0 {
            if single {
                previous = store.read(move |db| Ok(db.query_row(
                    "SELECT id FROM insight_digests WHERE thread_id=? ORDER BY created_at DESC,rowid DESC LIMIT 1",
                    [tid], |r| r.get::<_, String>(0),
                ).optional()?)).await?;
            }
            continue;
        }
        let digest = store
            .call({
                let cwd_c = cwd.clone();
                let tid_c = tid.clone();
                let mut metrics = delta.metrics_json();
                metrics["since"] = json!(prior.as_ref().map(|w| w.last_scanned_at));
                let payload = delta.digest_json();
                delta.watermark.turns_since_digest = 0;
                delta.watermark.items_since_digest = 0;
                delta.watermark.compactions_since_digest = 0;
                delta.watermark.repeated_failures_since_digest = 0;
                delta.watermark.sleep_poll_since_digest = 0;
                delta.watermark.steering_matches_since_digest = 0;
                let wm = delta.watermark.clone();
                move |db| {
                    let tx =
                        db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                    ensure!(
                        store::get_watermark(&tx, &tid_c)? == prior,
                        "session was scanned concurrently; check the latest summary"
                    );
                    store::ensure_discovered_project_target(&tx, Path::new(&cwd_c))?;
                    store::upsert_watermark(&tx, &wm)?;
                    let d = store::insert_digest(
                        &tx,
                        None,
                        &tid_c,
                        &cwd_c,
                        &["manual_scan".into()],
                        &metrics,
                        &payload,
                        DigestStatus::Created,
                        None,
                    )?;
                    tx.commit()?;
                    Ok(d)
                }
            })
            .await?;

        let mut entry = json!({"digest_id": digest.id, "thread_id": digest.thread_id, "cwd": digest.cwd, "status": digest.status});
        if let Some(dt) = &distill_target {
            match analysis::launch(store, &digest, dt, analysis::Scope::Default, None, None).await {
                Ok(job_id) => {
                    entry["status"] = json!("distilling");
                    entry["distill_job_id"] = json!(job_id);
                }
                Err(e) => {
                    entry["distill_error"] = json!(format!("{e:#}"));
                }
            }
        }
        created_digests.push(entry);
    }

    Ok(json!({
        "scanned": created_digests.len(),
        "outcome": if !errors.is_empty() { "read_errors" } else if created_digests.is_empty() { "no_new_activity" } else { "created" },
        "previous_digest_id": previous,
        "errors": errors,
        "digests": created_digests,
    }))
}

/// Manually launch read-only Stage-2 distillation on an existing digest.
pub async fn distill_digest_now(
    store: &Store,
    digest_id: &str,
    distill_target: DistillTarget,
    target_ids: Vec<String>,
) -> Result<Value> {
    distill_target.validate()?;
    let did = digest_id.to_owned();
    let digest = store
        .read(move |db| store::get_digest(db, &did))
        .await?
        .context("digest not found")?;
    ensure!(
        digest.status != DigestStatus::Distilling,
        "digest is already distilling"
    );
    let job_id = analysis::launch(
        store,
        &digest,
        &distill_target,
        analysis::Scope::configured(target_ids),
        None,
        None,
    )
    .await?;
    Ok(json!({"digest_id": digest.id, "distill_job_id": job_id, "status": "distilling"}))
}

async fn evaluate_enabled_policies(store: &Store) -> Result<()> {
    let policies = store.read(|db| store::list_policies(db, true)).await?;
    if policies.is_empty() {
        return Ok(());
    }
    let Some(rpc) = store.codex_rpc.lock().ok().and_then(|g| g.clone()) else {
        return Ok(());
    };

    // Collect union of all steering patterns across enabled policies.
    let mut all_patterns = Vec::new();
    for p in &policies {
        for pat in &p.triggers.steering_patterns {
            if !all_patterns.contains(pat) {
                all_patterns.push(pat.clone());
            }
        }
    }

    let cutoff = now().saturating_sub(7 * 86_400_000);
    let threads: Vec<(String, String)> = store
        .read(move |db| {
            let mut stmt = db.prepare(
                "SELECT thread_id, cwd FROM codex_sessions WHERE cwd <> '' AND updated_at >= ? ORDER BY updated_at DESC LIMIT 25",
            )?;
            let rows = stmt
                .query_map([cutoff], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
        .await?;

    let at = now();
    for (tid, cwd) in threads {
        let matching_policies: Vec<&InsightPolicy> = policies
            .iter()
            .filter(|p| matches_policy_scope(p, &cwd))
            .collect();
        if matching_policies.is_empty() {
            continue;
        }
        let prior = store
            .read({
                let tid = tid.clone();
                move |db| store::get_watermark(db, &tid)
            })
            .await?;
        let Ok(mut delta) =
            extractor::scan_thread(&rpc, store, &tid, &cwd, prior.as_ref(), &all_patterns).await
        else {
            continue;
        };

        let mut emitted_any = false;
        for policy in matching_policies {
            let reasons = extractor::evaluate_policy(policy, &delta, at);
            if reasons.is_empty() {
                continue;
            }
            // Enforce per-policy cooldown.
            if let Some(last) = policy.last_triggered_at
                && at.saturating_sub(last) < policy.cooldown_sec * 1000
            {
                continue;
            }
            // Enforce daily run budget.
            let runs_24h = store
                .read({
                    let pid = policy.id.clone();
                    move |db| store::count_policy_runs_last_24h(db, &pid, at)
                })
                .await?;
            let (status, err) = if policy.action_mode == PolicyActionMode::AutoDistill
                && runs_24h >= policy.max_runs_per_day
            {
                (
                    DigestStatus::SkippedBudget,
                    Some(format!(
                        "policy daily limit ({}) reached",
                        policy.max_runs_per_day
                    )),
                )
            } else {
                (DigestStatus::Created, None)
            };
            let digest = store
                .call({
                    let pid = policy.id.clone();
                    let tid_c = tid.clone();
                    let cwd_c = cwd.clone();
                    let metrics = delta.metrics_json();
                    let payload = delta.digest_json();
                    let reasons_c = reasons.clone();
                    let err_c = err.clone();
                    move |db| {
                        let tx =
                            db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                        let _ = store::ensure_discovered_project_target(&tx, Path::new(&cwd_c))?;
                        let d = store::insert_digest(
                            &tx,
                            Some(&pid),
                            &tid_c,
                            &cwd_c,
                            &reasons_c,
                            &metrics,
                            &payload,
                            status,
                            err_c.as_deref(),
                        )?;
                        tx.commit()?;
                        Ok(d)
                    }
                })
                .await?;
            emitted_any = true;
            if status == DigestStatus::Created
                && policy.action_mode == PolicyActionMode::AutoDistill
            {
                let _ = try_auto_distill_digest(store, policy, &digest).await;
            }
        }

        if emitted_any {
            delta.watermark.turns_since_digest = 0;
            delta.watermark.items_since_digest = 0;
            delta.watermark.compactions_since_digest = 0;
            delta.watermark.repeated_failures_since_digest = 0;
            delta.watermark.sleep_poll_since_digest = 0;
            delta.watermark.steering_matches_since_digest = 0;
        }
        store
            .call({
                let wm = delta.watermark.clone();
                let cwd_c = cwd.clone();
                move |db| {
                    let tx =
                        db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                    let _ = store::ensure_discovered_project_target(&tx, Path::new(&cwd_c))?;
                    store::upsert_watermark(&tx, &wm)?;
                    tx.commit()?;
                    Ok(())
                }
            })
            .await?;
    }
    Ok(())
}

async fn process_pending_auto_distill(store: &Store) -> Result<()> {
    let active = store
        .read(|db| store::count_active_distillations(db))
        .await?;
    if active >= 1 {
        return Ok(());
    }
    let next = store
        .read(|db| {
            let digests = store::list_digests(db, Some(DigestStatus::Created), 20)?;
            for d in digests {
                let Some(pid) = &d.policy_id else {
                    continue;
                };
                if let Some(p) = store::get_policy(db, pid)?
                    && p.enabled
                    && p.action_mode == PolicyActionMode::AutoDistill
                    && p.policy_authorized_at.is_some()
                {
                    return Ok(Some((p, d)));
                }
            }
            Ok(None)
        })
        .await?;
    if let Some((policy, digest)) = next {
        let _ = try_auto_distill_digest(store, &policy, &digest).await;
    }
    Ok(())
}

async fn try_auto_distill_digest(
    store: &Store,
    policy: &InsightPolicy,
    digest: &InsightDigest,
) -> Result<()> {
    // 1. Background 1-slot concurrency cap so interactive AI delegations are never starved.
    let active = store
        .read(|db| store::count_active_distillations(db))
        .await?;
    if active >= 1 {
        return Ok(());
    }
    let Some(dt) = &policy.distill_target else {
        return Ok(());
    };
    if policy.policy_authorized_at.is_none() {
        return Ok(());
    }
    // 2. Per-policy quota floor guard via existing Quota monitor.
    if policy.min_quota_pct > 0
        && let Some(rem) = store.quota.min_remaining_pct(&dt.target.tool, now())
        && rem < f64::from(policy.min_quota_pct)
    {
        let did = digest.id.clone();
        let msg = format!(
            "paused auto-distill: {} remaining quota ({rem:.1}%) below policy floor ({}%)",
            dt.target.tool, policy.min_quota_pct
        );
        store
            .call(move |db| {
                let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                store::finish_digest(&tx, &did, DigestStatus::SkippedQuota, Some(&msg))?;
                tx.commit()?;
                Ok(())
            })
            .await?;
        return Ok(());
    }
    if let Err(err) = analysis::launch(
        store,
        digest,
        dt,
        analysis::Scope::configured(policy.target_ids.clone()),
        None,
        Some(policy),
    )
    .await
    {
        let did = digest.id.clone();
        let msg = format!("{err:#}");
        store
            .call(move |db| {
                let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                store::finish_digest(&tx, &did, DigestStatus::DistillFailed, Some(&msg))?;
                tx.commit()?;
                Ok(())
            })
            .await?;
    }
    Ok(())
}
