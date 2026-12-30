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
            if let Err(error) = staging::cleanup_stale_staging(&store, STAGING_TTL_MS).await {
                tracing::debug!(%error, "analysis cleanup deferred");
            }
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
    evaluate_enabled_policies(store).await?;
    process_pending_auto_distill(store).await?;
    Ok(())
}

// The v19 cursor could have been advanced by a background check without
// producing a manual summary. Resume from the last actual manual summary.
fn manual_position(
    db: &rusqlite::Connection,
    tid: &str,
) -> Result<Option<(String, InsightWatermark)>> {
    Ok(db
        .query_row(
            "SELECT id,cwd,json_extract(digest_json,'$.last_turn_id'),
                json_extract(digest_json,'$.last_item_id'),
                COALESCE(json_extract(digest_json,'$.last_item_at_ms'),0),
                COALESCE(json_extract(metrics_json,'$.scanned_at'),created_at)
         FROM insight_digests WHERE thread_id=? AND policy_id IS NULL
         AND EXISTS(SELECT 1 FROM json_each(trigger_reasons_json) WHERE value='manual_scan')
         ORDER BY created_at DESC,rowid DESC LIMIT 1",
            [tid],
            |r| {
                Ok((
                    r.get(0)?,
                    InsightWatermark {
                        thread_id: tid.to_owned(),
                        cwd: r.get(1)?,
                        last_turn_id: r.get(2)?,
                        last_item_id: r.get(3)?,
                        last_item_at_ms: r.get(4)?,
                        last_scanned_at: r.get(5)?,
                        ..Default::default()
                    },
                ))
            },
        )
        .optional()?)
}

// Existing enabled rules without their own position start at the v19 cursor.
// Fork it before a manual scan advances it, even before the first worker tick.
fn preserve_rule_positions(db: &rusqlite::Connection, tid: &str, cwd: &str) -> Result<()> {
    let mut stmt = db.prepare(
        "SELECT id FROM insight_policies p WHERE enabled=1
         AND NOT EXISTS (SELECT 1 FROM insight_rule_settings WHERE policy_id=p.id)
         AND NOT EXISTS (SELECT 1 FROM insight_rule_progress WHERE policy_id=p.id AND thread_id=?)",
    )?;
    let ids = stmt
        .query_map([tid], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        if store::get_policy(db, &id)?.is_some_and(|rule| matches_policy_scope(&rule, cwd)) {
            let initial = rule_progress(db, &id, tid.to_owned(), cwd.to_owned())?;
            db.execute(
                "INSERT INTO insight_rule_progress(policy_id,thread_id,watermark_json) VALUES(?,?,?)",
                rusqlite::params![id, tid, serde_json::to_string(&initial)?],
            )?;
        }
    }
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
                move |db| manual_position(db, &tid)
            })
            .await?;
        let mut delta = match extractor::scan_thread(
            &rpc,
            store,
            &tid,
            &cwd,
            prior.as_ref().map(|(_, wm)| wm),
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
                previous = prior.map(|(id, _)| id);
            }
            continue;
        }
        let digest = store
            .call({
                let cwd_c = cwd.clone();
                let tid_c = tid.clone();
                let mut metrics = delta.metrics_json();
                metrics["since"] = json!(prior.as_ref().map(|(_, wm)| wm.last_scanned_at));
                metrics["scanned_at"] = json!(delta.watermark.last_scanned_at);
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
                        manual_position(&tx, &tid_c)? == prior,
                        "session was scanned concurrently; check the latest summary"
                    );
                    store::ensure_discovered_project_target(&tx, Path::new(&cwd_c))?;
                    preserve_rule_positions(&tx, &tid_c, &cwd_c)?;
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

/// Retain the same bounded evidence across scans that contributed to a rule.
/// For example an idle check may see zero additional messages yet still need
/// to show the corrections that triggered it.
fn accumulate(
    mut latest: extractor::ExtractionDelta,
    prior: extractor::ExtractionDelta,
) -> extractor::ExtractionDelta {
    fn recent(mut old: Vec<Value>, new: &mut Vec<Value>) -> bool {
        old.append(new);
        let truncated = old.len() > 12;
        old.drain(..old.len().saturating_sub(12));
        *new = old;
        truncated
    }
    latest.truncated |= recent(prior.user_messages, &mut latest.user_messages);
    latest.truncated |= recent(prior.agent_messages, &mut latest.agent_messages);
    latest.truncated |= recent(prior.steering_matches, &mut latest.steering_matches);
    for previous in prior.failure_clusters {
        if let Some(c) = latest
            .failure_clusters
            .iter_mut()
            .find(|c| c.command_prefix == previous.command_prefix)
        {
            c.count = c.count.saturating_add(previous.count);
        } else {
            latest.failure_clusters.push(previous);
        }
    }
    latest
        .failure_clusters
        .sort_by_key(|c| std::cmp::Reverse(c.count));
    latest.truncated |= latest.failure_clusters.len() > 10;
    latest.failure_clusters.truncate(10);
    for (path, n) in prior.top_file_churn {
        if let Some((_, count)) = latest.top_file_churn.iter_mut().find(|(p, _)| p == &path) {
            *count = count.saturating_add(n);
        } else {
            latest.top_file_churn.push((path, n));
        }
    }
    latest
        .top_file_churn
        .sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    latest.truncated |= latest.top_file_churn.len() > 15;
    latest.top_file_churn.truncate(15);
    for (key, n) in prior.mcp_counts {
        if latest.mcp_counts.len() < 64 || latest.mcp_counts.contains_key(&key) {
            let count = latest.mcp_counts.entry(key).or_default();
            *count = count.saturating_add(n);
        } else {
            latest.truncated = true;
        }
    }
    latest.truncated |= prior.truncated;
    latest.repeated_failures_max = latest.failure_clusters.first().map_or(0, |f| f.count);
    let wm = &mut latest.watermark;
    wm.repeated_failures_since_digest = wm
        .repeated_failures_since_digest
        .max(latest.repeated_failures_max);
    latest.new_items = wm.items_since_digest;
    latest.new_turns = wm.turns_since_digest;
    latest.compactions = wm.compactions_since_digest;
    latest.sleep_poll_events = wm.sleep_poll_since_digest;
    latest
}

pub(super) fn recent_sessions(db: &rusqlite::Connection) -> Result<Vec<(String, String)>> {
    let cutoff = now().saturating_sub(7 * 86_400_000);
    let mut stmt = db.prepare(
        "SELECT thread_id,cwd FROM codex_sessions WHERE cwd<>'' AND updated_at>=?
         ORDER BY updated_at DESC,thread_id LIMIT 25",
    )?;
    Ok(stmt
        .query_map([cutoff], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

fn rule_progress(
    db: &rusqlite::Connection,
    pid: &str,
    tid: String,
    cwd: String,
) -> Result<extractor::ExtractionDelta> {
    let raw = db
        .query_row(
            "SELECT watermark_json FROM insight_rule_progress WHERE policy_id=? AND thread_id=?",
            [pid, &tid],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    if let Some(raw) = raw {
        let saved: extractor::ExtractionDelta = serde_json::from_str(&raw)?;
        if saved.watermark.cwd == cwd {
            return Ok(saved);
        }
    }
    let since = db
        .query_row(
            "SELECT eligible_from FROM insight_rule_settings WHERE policy_id=?",
            [pid],
            |r| r.get::<_, i64>(0),
        )
        .optional()?;
    let watermark = if let Some(since) = since {
        InsightWatermark {
            last_item_at_ms: since,
            last_scanned_at: since,
            ..Default::default()
        }
    } else {
        // Preserve pre-migration cursors for already configured rules.
        store::get_watermark(db, &tid)?.unwrap_or_default()
    };
    Ok(extractor::ExtractionDelta {
        watermark: InsightWatermark {
            thread_id: tid,
            cwd,
            ..watermark
        },
        ..Default::default()
    })
}

// Recheck the rule in the same transaction as the summary and its cursor.
// A scan in flight cannot outlive a scope change.
fn record_activity(
    db: &mut rusqlite::Connection,
    pid: &str,
    revision: i64,
    since: i64,
    mut delta: extractor::ExtractionDelta,
) -> Result<bool> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let Some(current) = store::get_policy(&tx, pid)? else {
        return Ok(false);
    };
    let tid = delta.watermark.thread_id.clone();
    let cwd = delta.watermark.cwd.clone();
    if !current.enabled || current.updated_at != revision || !matches_policy_scope(&current, &cwd) {
        return Ok(false);
    }
    let at = now();
    let reasons = extractor::evaluate_policy(&current, &delta, at);
    let ready = current
        .last_triggered_at
        .is_none_or(|t| at.saturating_sub(t) >= current.cooldown_sec * 1000);
    if !reasons.is_empty() && ready {
        store::ensure_discovered_project_target(&tx, Path::new(&cwd))?;
        let mut metrics = delta.metrics_json();
        metrics["since"] = json!(since);
        store::insert_digest(
            &tx,
            Some(pid),
            &tid,
            &cwd,
            &reasons,
            &metrics,
            &delta.digest_json(),
            DigestStatus::Created,
            None,
        )?;
        let wm = delta.watermark;
        delta = extractor::ExtractionDelta {
            watermark: InsightWatermark {
                thread_id: tid.clone(),
                cwd,
                last_turn_id: wm.last_turn_id,
                last_item_id: wm.last_item_id,
                last_item_at_ms: wm.last_item_at_ms,
                last_scanned_at: wm.last_scanned_at,
                updated_at: at,
                ..Default::default()
            },
            ..Default::default()
        };
    } else {
        delta.watermark.last_scanned_at = since;
    }
    tx.execute(
        "INSERT INTO insight_rule_progress(policy_id,thread_id,watermark_json) VALUES(?,?,?)
         ON CONFLICT(policy_id,thread_id) DO UPDATE SET watermark_json=excluded.watermark_json",
        rusqlite::params![pid, tid, serde_json::to_string(&delta)?],
    )?;
    tx.commit()?;
    Ok(true)
}

async fn evaluate_enabled_policies(store: &Store) -> Result<()> {
    let Some(rpc) = store.codex_rpc.lock().ok().and_then(|g| g.clone()) else {
        return Ok(());
    };
    let policies = store.read(|db| store::list_policies(db, true)).await?;
    if policies.is_empty() {
        return Ok(());
    }
    let threads = store.read(|db| recent_sessions(db)).await?;
    for policy in policies {
        for (tid, cwd) in threads
            .iter()
            .filter(|(_, cwd)| matches_policy_scope(&policy, cwd))
        {
            let pid = policy.id.clone();
            let prior = store
                .read({
                    let tid = tid.clone();
                    let cwd = cwd.clone();
                    move |db| rule_progress(db, &pid, tid, cwd)
                })
                .await?;
            let delta = match extractor::scan_thread(
                &rpc,
                store,
                tid,
                cwd,
                Some(&prior.watermark),
                &policy.triggers.steering_patterns,
            )
            .await
            {
                Ok(v) => v,
                Err(e) => {
                    tracing::debug!(error = %e, "automatic review deferred");
                    continue;
                }
            };
            if delta.new_items == 0 && prior.watermark.items_since_digest == 0 {
                continue;
            }
            let since = prior.watermark.last_scanned_at;
            let delta = accumulate(delta, prior);
            let pid = policy.id.clone();
            let revision = policy.updated_at;
            if !store
                .call(move |db| record_activity(db, &pid, revision, since, delta))
                .await?
            {
                break;
            }
        }
    }
    Ok(())
}

pub(super) struct PendingAnalysis {
    pub rule: InsightPolicy,
    id: String,
    include_project: Option<bool>,
}

// A created summary may still be waiting for the automatic AI slot. Use the
// same eligibility test for the queue and the user's review of that summary.
pub(super) fn pending_analysis(
    db: &rusqlite::Connection,
    id: Option<&str>,
) -> Result<Option<PendingAnalysis>> {
    let mut stmt = db.prepare(
        "SELECT d.id,p.id,s.include_project,d.cwd
         FROM insight_digests d JOIN insight_policies p ON d.policy_id=p.id
         LEFT JOIN insight_rule_settings s ON p.id=s.policy_id
         WHERE d.status='created' AND p.enabled=1 AND p.action_mode='auto_distill'
           AND p.policy_authorized_at IS NOT NULL AND (s.eligible_from IS NULL OR d.created_at>=s.eligible_from)
           AND (?1 IS NULL OR d.id=?1)
         ORDER BY d.created_at,d.rowid")?;
    let mut rows = stmt.query([id])?;
    while let Some(row) = rows.next()? {
        let rule = store::get_policy(db, &row.get::<_, String>(1)?)?.context("missing rule")?;
        if matches_policy_scope(&rule, &row.get::<_, String>(3)?) {
            return Ok(Some(PendingAnalysis {
                rule,
                id: row.get(0)?,
                include_project: row.get(2)?,
            }));
        }
    }
    Ok(None)
}

async fn process_pending_auto_distill(store: &Store) -> Result<()> {
    let next = store
        .read(|db| {
            if store::count_active_distillations(db)? > 0 {
                return Ok(None);
            }
            let Some(next) = pending_analysis(db, None)? else {
                return Ok(None);
            };
            let runs = store::count_policy_runs_last_24h(db, &next.rule.id, now())?;
            let digest = store::get_digest(db, &next.id)?.context("missing summary")?;
            Ok(Some((next.rule, digest, next.include_project, runs)))
        })
        .await?;
    let Some((rule, digest, project, runs)) = next else {
        return Ok(());
    };
    let Some(dt) = &rule.distill_target else {
        return Ok(());
    };
    let (status, message) = if runs >= rule.max_runs_per_day {
        (
            DigestStatus::SkippedBudget,
            "daily analysis limit reached".into(),
        )
    } else if rule.min_quota_pct > 0
        && store
            .quota
            .min_remaining_pct(&dt.target.tool, now())
            .is_some_and(|n| n < f64::from(rule.min_quota_pct))
    {
        (
            DigestStatus::SkippedQuota,
            "remaining quota below rule minimum".into(),
        )
    } else {
        let scope = match project {
            Some(true) => analysis::Scope::Project(rule.target_ids.clone()),
            Some(false) => analysis::Scope::Explicit(rule.target_ids.clone()),
            None => analysis::Scope::configured(rule.target_ids.clone()),
        };
        match analysis::launch(store, &digest, dt, scope, None, Some(&rule)).await {
            Ok(_) => return Ok(()),
            Err(error) => (DigestStatus::DistillFailed, format!("{error:#}")),
        }
    };
    store.call(move |db| {
        db.execute(
            "UPDATE insight_digests SET status=?,error=?,updated_at=? WHERE id=? AND status='created'
            AND EXISTS(SELECT 1 FROM insight_policies WHERE id=? AND enabled=1 AND updated_at=?)",
            rusqlite::params![status.as_str(),message,now(),digest.id,rule.id,rule.updated_at])?;
        Ok(())
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{codex_sessions::client::Client, config::Config};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    async fn fixture() -> (
        tempfile::TempDir,
        Store,
        Client,
        tokio::task::JoinHandle<()>,
        Arc<AtomicUsize>,
    ) {
        let base = Path::new(&std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join(".tmp");
        std::fs::create_dir_all(&base).unwrap();
        let dir = tempfile::tempdir_in(base).unwrap();
        let cfg = Config::new(Some(dir.path().join("state"))).unwrap();
        cfg.prepare().unwrap();
        let store = Store::new(cfg);
        store.init().await.unwrap();
        let project = dir.path().join("app");
        std::fs::create_dir(&project).unwrap();
        std::fs::write(project.join("AGENTS.md"), "testing").unwrap();
        store.call({
            let path=project.clone();
            move |db| {
                db.execute("INSERT INTO codex_sessions(thread_id,name,cwd,mode,state,discovered_at,updated_at) VALUES('one','Tests',?,'normal','idle',1,?)",
                    rusqlite::params![path.to_string_lossy(),now()])?;
                Ok(())
            }
        }).await.unwrap();
        let (a, b) = tokio::io::duplex(65536);
        let count = Arc::new(AtomicUsize::new(0));
        let n = count.clone();
        let server = tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(b);
            let mut lines = BufReader::new(read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let req: Value = serde_json::from_str(&line).unwrap();
                let result = match req["method"].as_str().unwrap() {
                    "thread/turns/list" => json!({"data":[{"id":"turn-1"}]}),
                    "thread/items/list" => {
                        let data=(0..=n.load(Ordering::SeqCst)).rev().map(|i|
                            json!({"completedAtMs":if i==0 {1} else {now()+i as i64},
                                "item":{"id":format!("m{i}"),"type":"userMessage","text":format!("Reminder {i}: run tests")}})).collect::<Vec<_>>();
                        json!({"data":data})
                    }
                    _ => json!({}),
                };
                let resp = json!({"jsonrpc":"2.0","id":req["id"],"result":result});
                write
                    .write_all(format!("{resp}\n").as_bytes())
                    .await
                    .unwrap();
            }
        });
        let client = Client::simulated(a, dir.path().to_path_buf()).await;
        *store.codex_rpc.lock().unwrap() = Some(client.handle());
        (dir, store, client, server, count)
    }

    #[tokio::test]
    async fn manual_and_legacy_rule_scans_resume_from_separate_positions() {
        let (dir, store, client, server, count) = fixture().await;
        let cwd = dir.path().join("app").to_string_lossy().into_owned();
        store
            .call(move |db| {
                // v19 used a single cursor even if only a background check ran.
                store::upsert_watermark(
                    db,
                    &InsightWatermark {
                        cwd,
                        thread_id: "one".into(),
                        last_turn_id: Some("turn-1".into()),
                        last_item_id: Some("m0".into()),
                        last_item_at_ms: 1,
                        last_scanned_at: 1,
                        ..Default::default()
                    },
                )?;
                store::upsert_policy(
                    db,
                    &serde_json::from_value(json!({
                        "name":"Existing rule", "enabled":true,
                        "triggers":{"steering_patterns":["Reminder"]}
                    }))?,
                )?;
                Ok(())
            })
            .await
            .unwrap();
        count.store(1, Ordering::SeqCst);
        let manual = manual_scan(&store, Some("one".into()), None).await.unwrap();
        assert_eq!(manual["scanned"], 1);
        tick(&store).await.unwrap();
        tick(&store).await.unwrap();
        let overview = api::handle(&store, api::Operation::Overview).await.unwrap();
        let history = overview["digests"].as_array().unwrap();
        let local = history.iter().find(|d| d["policy_id"].is_null()).unwrap();
        assert_eq!(local["metrics"]["new_items"], 2);
        assert_eq!(history.len(), 2);
        let auto = history.iter().find(|d| !d["policy_id"].is_null()).unwrap();
        assert_eq!(auto["metrics"]["new_items"], 1);
        assert_eq!(
            auto["digest"]["user_messages"][0]["excerpt"],
            "Reminder 1: run tests"
        );
        let unchanged = manual_scan(&store, Some("one".into()), None).await.unwrap();
        assert_eq!(unchanged["previous_digest_id"], local["id"]);
        client.close().await;
        server.abort();
    }

    #[tokio::test]
    async fn draft_rule_uses_worker_scope_and_recent_window_without_scanning() {
        let (dir, store, client, server, _) = fixture().await;
        let project = dir.path().join("app");
        const ADD: &str =
            "INSERT INTO codex_sessions(thread_id,name,cwd,mode,state,discovered_at,updated_at)
             VALUES(?,?,?,'normal','idle',1,?)";
        let preview = |mode: &str| {
            let op = serde_json::from_value::<api::Operation>(json!({
                "op":"preview_rule_scope", "scope_mode":mode, "scope_paths":[project]
            }))
            .unwrap();
            api::handle(&store, op)
        };
        store
            .call({
                let base = dir.path().to_owned();
                move |db| {
                    let t = now();
                    let add = |id: &str, folder: &str, at: i64| -> anyhow::Result<()> {
                        let path = if folder.is_empty() {
                            String::new()
                        } else {
                            base.join(folder).to_string_lossy().into_owned()
                        };
                        db.execute(
                            ADD,
                            rusqlite::params![format!("private-{id}"), id, path, at],
                        )?;
                        Ok(())
                    };
                    add("child", "app/modules", t + 1)?;
                    add("sibling", "app-old", t)?;
                    add("missing", "", t)?;
                    add("old", "app", t - 8 * 86_400_000)?;
                    Ok(())
                }
            })
            .await
            .unwrap();
        let allowed = preview("allowlist").await.unwrap();
        assert_eq!(
            allowed["sessions"],
            json!([
                {"name":"child", "cwd": dir.path().join("app/modules")},
                {"name":"Tests", "cwd":project}
            ])
        );
        let denied = preview("denylist").await.unwrap();
        assert_eq!(denied["sessions"].as_array().unwrap().len(), 1);
        assert_eq!(denied["sessions"][0]["name"], "sibling");

        // The worker considers the newest 25 first and filters those by scope.
        store
            .call({
                let other = dir.path().join("other");
                move |db| {
                    for i in 0..25 {
                        let values = rusqlite::params![
                            format!("other-{i}"),
                            "Other",
                            other.to_string_lossy(),
                            now() + 100
                        ];
                        db.execute(ADD, values)?;
                    }
                    Ok(())
                }
            })
            .await
            .unwrap();
        assert_eq!(preview("allowlist").await.unwrap()["sessions"], json!([]));
        assert_eq!(
            preview("global").await.unwrap()["sessions"]
                .as_array()
                .unwrap()
                .len(),
            25
        );
        let data = api::handle(&store, api::Operation::Overview).await.unwrap();
        assert_eq!(data["digests"], json!([]));
        assert_eq!(data["policies"], json!([]));
        client.close().await;
        server.abort();
    }

    #[tokio::test]
    async fn rules_consume_only_their_own_activity_and_never_replace_manual_progress() {
        let (dir, store, client, server, count) = fixture().await;
        let project = dir.path().join("app");
        let save = |pattern: &str| {
            serde_json::from_value::<api::Operation>(json!({
                "op":"save_rule","include_project":true,"policy":{
                    "name":pattern,"scope_mode":"allowlist","scope_paths":[project],
                    "triggers":{"steering_patterns":[pattern],"min_steering_matches":2}
                }
            }))
            .unwrap()
        };
        let matching = api::handle(&store, save("Reminder")).await.unwrap();
        let other = api::handle(&store, save("something else")).await.unwrap();
        assert_eq!(matching["policy"]["enabled"], false);
        for result in [&matching, &other] {
            api::handle(
                &store,
                api::Operation::SetPolicyEnabled {
                    id: result["policy"]["id"].as_str().unwrap().to_owned(),
                    enabled: true,
                },
            )
            .await
            .unwrap();
        }
        tick(&store).await.unwrap();
        count.store(1, Ordering::SeqCst);
        tick(&store).await.unwrap();
        let overview = api::handle(&store, api::Operation::Overview).await.unwrap();
        assert_eq!(overview["digests"], json!([]));
        let first = manual_scan(&store, Some("one".into()), None).await.unwrap();
        assert_eq!(first["scanned"], 1);
        count.store(2, Ordering::SeqCst);
        let manual = manual_scan(&store, Some("one".into()), None).await.unwrap();
        assert_eq!(manual["scanned"], 1);
        tick(&store).await.unwrap();
        tick(&store).await.unwrap();
        let overview = api::handle(&store, api::Operation::Overview).await.unwrap();
        let history = overview["digests"].as_array().unwrap();
        assert_eq!(history.len(), 3);
        let generated = history
            .iter()
            .find(|d| d["policy_id"] == matching["policy"]["id"])
            .unwrap();
        let messages = generated["digest"]["user_messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["excerpt"], "Reminder 1: run tests");
        assert_eq!(messages[1]["excerpt"], "Reminder 2: run tests");
        let unchanged = manual_scan(&store, Some("one".into()), None).await.unwrap();
        assert_eq!(unchanged["outcome"], "no_new_activity");
        assert_eq!(
            unchanged["previous_digest_id"],
            manual["digests"][0]["digest_id"]
        );
        count.store(18, Ordering::SeqCst);
        manual_scan(&store, Some("one".into()), None).await.unwrap();
        let overview = api::handle(&store, api::Operation::Overview).await.unwrap();
        let latest = &overview["digests"][0];
        assert_eq!(latest["metrics"]["truncated"], true);
        assert_eq!(latest["metrics"]["new_items"], 16);
        assert_eq!(
            latest["digest"]["user_messages"][11]["excerpt"],
            "Reminder 18: run tests"
        );
        assert!(store.list(0, 10).await.unwrap().is_empty());
        client.close().await;
        server.abort();
    }
}
