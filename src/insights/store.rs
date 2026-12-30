//! Transactional SQLite persistence for Insights targets, policies, watermarks,
//! digests, proposals (with dedup/suppression), and unified dispatches.
use super::*;
use crate::core::{id, now, validate_id};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::json;

pub fn migrate(db: &mut Connection) -> Result<()> {
    db.execute_batch(include_str!("schema.sql"))?;
    Ok(())
}

/// Fence in-flight distillation and apply states during backup restore.
pub fn restore_fence(tx: &Connection) -> Result<()> {
    let t = now();
    tx.execute(
        "UPDATE insight_analyses SET error='backup restored; analysis was not replayed'
            WHERE outcome_json IS NULL AND error IS NULL",
        [],
    )?;
    tx.execute(
        "UPDATE insight_digests SET status='distill_failed', error='backup restored; analysis was not replayed', updated_at=?
            WHERE status='distilling' OR (status='created' AND policy_id IN
            (SELECT id FROM insight_policies WHERE action_mode='auto_distill'))",
        [t],
    )?;
    // Do not reconstruct queued work from the saved activity counters either.
    // A NULL directory flag retains legacy scope while setting a new cutoff.
    tx.execute(
        "DELETE FROM insight_rule_progress WHERE policy_id IN
        (SELECT id FROM insight_policies WHERE action_mode='auto_distill')",
        [],
    )?;
    tx.execute(
        "INSERT INTO insight_rule_settings(policy_id,eligible_from)
        SELECT id,? FROM insight_policies WHERE action_mode='auto_distill'
        ON CONFLICT(policy_id) DO UPDATE SET eligible_from=excluded.eligible_from",
        [t],
    )?;
    tx.execute(
        "UPDATE insight_proposals SET status='apply_failed', apply_error='backup restored; dispatch job was not replayed', updated_at=? WHERE status='dispatched'",
        [t],
    )?;
    tx.execute(
        "UPDATE insight_dispatches SET status='failed', updated_at=? WHERE status='dispatched'",
        [t],
    )?;
    Ok(())
}

// ---------- Targets ----------

fn row_to_target(r: &Row<'_>) -> rusqlite::Result<InsightTarget> {
    let kind_s: String = r.get(1)?;
    let globs_s: String = r.get(6)?;
    Ok(InsightTarget {
        id: r.get(0)?,
        kind: TargetKind::parse(&kind_s).unwrap_or(TargetKind::Project),
        name: r.get(2)?,
        root_path: r.get(3)?,
        is_git_repo: r.get::<_, i64>(4)? != 0,
        auto_discovered: r.get::<_, i64>(5)? != 0,
        include_globs: serde_json::from_str(&globs_s).unwrap_or_default(),
        enabled: r.get::<_, i64>(7)? != 0,
        created_at: r.get(8)?,
        updated_at: r.get(9)?,
    })
}

pub fn list_targets(db: &Connection, include_disabled: bool) -> Result<Vec<InsightTarget>> {
    let sql = if include_disabled {
        "SELECT id,kind,name,root_path,is_git_repo,auto_discovered,include_globs_json,enabled,created_at,updated_at FROM insight_targets ORDER BY auto_discovered ASC, kind ASC, name ASC"
    } else {
        "SELECT id,kind,name,root_path,is_git_repo,auto_discovered,include_globs_json,enabled,created_at,updated_at FROM insight_targets WHERE enabled=1 ORDER BY auto_discovered ASC, kind ASC, name ASC"
    };
    let mut stmt = db.prepare(sql)?;
    let rows = stmt
        .query_map([], row_to_target)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn add_target(tx: &Connection, input: &NewTargetInput) -> Result<InsightTarget> {
    register_target(tx, input, true)
}

pub(super) fn register_target(
    tx: &Connection,
    input: &NewTargetInput,
    replace: bool,
) -> Result<InsightTarget> {
    let canonical = normalize_root_path(&input.root_path)?;
    let root_str = canonical.to_string_lossy().into_owned();
    let is_git = is_git_root(&canonical);
    let name = input
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| {
            canonical
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| root_str.clone())
        });
    ensure!(
        name.len() <= 120 && !name.contains('\0'),
        "target name must be 1..=120 bytes"
    );
    ensure!(
        input.include_globs.len() <= 32,
        "at most 32 include globs allowed"
    );
    let globs_json = serde_json::to_string(&input.include_globs)?;
    let t = now();
    let existing: Option<String> = tx
        .query_row(
            "SELECT id FROM insight_targets WHERE root_path=?",
            [&root_str],
            |r| r.get(0),
        )
        .optional()?;
    let target_id = if let Some(eid) = existing {
        ensure!(replace, "folder already listed");
        tx.execute(
            "UPDATE insight_targets SET kind=?, name=?, is_git_repo=?, auto_discovered=0, include_globs_json=?, enabled=?, updated_at=MAX(updated_at + 1, ?) WHERE id=?",
            params![
                input.kind.as_str(),
                name,
                i64::from(is_git),
                globs_json,
                i64::from(input.enabled),
                t,
                eid
            ],
        )?;
        eid
    } else {
        let tid = id();
        tx.execute(
            "INSERT INTO insight_targets(id,kind,name,root_path,is_git_repo,auto_discovered,include_globs_json,enabled,created_at,updated_at) VALUES(?,?,?,?,?,0,?,?,?,?)",
            params![
                tid,
                input.kind.as_str(),
                name,
                root_str,
                i64::from(is_git),
                globs_json,
                i64::from(input.enabled),
                t,
                t
            ],
        )?;
        tid
    };
    get_target(tx, &target_id)?.context("saved target missing")
}

pub fn ensure_discovered_project_target(
    tx: &Connection,
    cwd: &Path,
) -> Result<Option<InsightTarget>> {
    let Ok(canonical) = normalize_root_path(cwd) else {
        return Ok(None);
    };
    let root_str = canonical.to_string_lossy().into_owned();
    let is_git = is_git_root(&canonical);
    let t = now();
    if let Some(existing_id) = tx
        .query_row(
            "SELECT id FROM insight_targets WHERE root_path=?",
            [&root_str],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        tx.execute(
            "UPDATE insight_targets SET is_git_repo=?1, updated_at=MAX(updated_at + 1, ?2) WHERE id=?3 AND is_git_repo<>?1",
            params![i64::from(is_git), t, existing_id],
        )?;
        return get_target(tx, &existing_id);
    }
    let has_docs = canonical.join("AGENTS.md").is_file()
        || canonical.join("TODO.md").is_file()
        || canonical.join("README.md").is_file()
        || canonical.join("SKILL.md").is_file()
        || canonical.join("docs").is_dir()
        || is_git;
    if !has_docs {
        // A session started inside a repository still has a recognizable
        // project. Never silently replace an explicitly registered folder.
        if let Some(root) = canonical.ancestors().skip(1).find(|p| is_git_root(p)) {
            return ensure_discovered_project_target(tx, root);
        }
        return Ok(None);
    }
    let name = canonical
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| root_str.clone());
    let tid = id();
    tx.execute(
        "INSERT INTO insight_targets(id,kind,name,root_path,is_git_repo,auto_discovered,include_globs_json,enabled,created_at,updated_at) VALUES(?,?,?,?,?,1,'[]',1,?,?)",
        params![tid, TargetKind::Project.as_str(), name, root_str, i64::from(is_git), t, t],
    )?;
    get_target(tx, &tid)
}

pub fn get_target(db: &Connection, target_id: &str) -> Result<Option<InsightTarget>> {
    validate_id(target_id)?;
    Ok(db
        .query_row(
            "SELECT id,kind,name,root_path,is_git_repo,auto_discovered,include_globs_json,enabled,created_at,updated_at FROM insight_targets WHERE id=?",
            [target_id],
            row_to_target,
        )
        .optional()?)
}

pub(super) fn check_target_review(
    tx: &Connection,
    id: &str,
    updated_at: Option<i64>,
) -> Result<()> {
    if let Some(expected) = updated_at {
        ensure!(
            get_target(tx, id)?.is_some_and(|item| item.updated_at == expected),
            "folder changed since review"
        );
    }
    Ok(())
}

pub fn remove_target(tx: &Connection, target_id: &str) -> Result<bool> {
    validate_id(target_id)?;
    Ok(tx.execute("DELETE FROM insight_targets WHERE id=?", [target_id])? > 0)
}

// ---------- Policies ----------

fn row_to_policy(r: &Row<'_>) -> rusqlite::Result<InsightPolicy> {
    let scope_s: String = r.get(3)?;
    let scope_paths_s: String = r.get(4)?;
    let target_ids_s: String = r.get(5)?;
    let triggers_s: String = r.get(6)?;
    let action_s: String = r.get(7)?;
    let distill_s: Option<String> = r.get(8)?;
    Ok(InsightPolicy {
        id: r.get(0)?,
        name: r.get(1)?,
        enabled: r.get::<_, i64>(2)? != 0,
        scope_mode: PolicyScopeMode::parse(&scope_s).unwrap_or(PolicyScopeMode::Global),
        scope_paths: serde_json::from_str(&scope_paths_s).unwrap_or_default(),
        target_ids: serde_json::from_str(&target_ids_s).unwrap_or_default(),
        triggers: serde_json::from_str(&triggers_s).unwrap_or_default(),
        action_mode: PolicyActionMode::parse(&action_s).unwrap_or(PolicyActionMode::DigestOnly),
        distill_target: distill_s.and_then(|s| serde_json::from_str(&s).ok()),
        policy_authorized_at: r.get(9)?,
        cooldown_sec: r.get(10)?,
        max_runs_per_day: r.get::<_, i64>(11)? as u32,
        min_quota_pct: r.get::<_, i64>(12)? as u32,
        last_triggered_at: r.get(13)?,
        created_at: r.get(14)?,
        updated_at: r.get(15)?,
    })
}

pub fn list_policies(db: &Connection, enabled_only: bool) -> Result<Vec<InsightPolicy>> {
    let sql = if enabled_only {
        "SELECT id,name,enabled,scope_mode,scope_paths_json,target_ids_json,triggers_json,action_mode,distill_target_json,policy_authorized_at,cooldown_sec,max_runs_per_day,min_quota_pct,last_triggered_at,created_at,updated_at FROM insight_policies WHERE enabled=1 ORDER BY updated_at DESC"
    } else {
        "SELECT id,name,enabled,scope_mode,scope_paths_json,target_ids_json,triggers_json,action_mode,distill_target_json,policy_authorized_at,cooldown_sec,max_runs_per_day,min_quota_pct,last_triggered_at,created_at,updated_at FROM insight_policies ORDER BY enabled DESC, updated_at DESC"
    };
    let mut stmt = db.prepare(sql)?;
    let rows = stmt
        .query_map([], row_to_policy)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn get_policy(db: &Connection, policy_id: &str) -> Result<Option<InsightPolicy>> {
    validate_id(policy_id)?;
    Ok(db
        .query_row(
            "SELECT id,name,enabled,scope_mode,scope_paths_json,target_ids_json,triggers_json,action_mode,distill_target_json,policy_authorized_at,cooldown_sec,max_runs_per_day,min_quota_pct,last_triggered_at,created_at,updated_at FROM insight_policies WHERE id=?",
            [policy_id],
            row_to_policy,
        )
        .optional()?)
}

pub fn upsert_policy(tx: &Connection, input: &PolicyInput) -> Result<InsightPolicy> {
    input.validate()?;
    let t = now();
    let scope_paths_json = serde_json::to_string(&input.scope_paths)?;
    let target_ids_json = serde_json::to_string(&input.target_ids)?;
    let triggers_json = serde_json::to_string(&input.triggers)?;
    let distill_json = input
        .distill_target
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;

    if let Some(pid) = &input.id {
        let existing = get_policy(tx, pid)?.context("policy not found")?;
        let t = t.max(existing.updated_at.saturating_add(1));
        let auth_at = match input.action_mode {
            PolicyActionMode::DigestOnly => None,
            PolicyActionMode::AutoDistill => {
                if input.authorize_auto_distill {
                    Some(t)
                } else if existing.action_mode == PolicyActionMode::AutoDistill
                    && existing.distill_target == input.distill_target
                    && existing.scope_mode == input.scope_mode
                    && existing.scope_paths == input.scope_paths
                    && existing.target_ids == input.target_ids
                    && existing.triggers == input.triggers
                    && existing.cooldown_sec == input.cooldown_sec
                    && existing.max_runs_per_day == input.max_runs_per_day
                    && existing.min_quota_pct == input.min_quota_pct
                    && existing.policy_authorized_at.is_some()
                {
                    existing.policy_authorized_at
                } else {
                    bail!(
                        "enabling or changing auto_distill requires explicit authorize_auto_distill=true"
                    );
                }
            }
        };
        tx.execute(
            "UPDATE insight_policies SET name=?, enabled=?, scope_mode=?, scope_paths_json=?, target_ids_json=?, triggers_json=?, action_mode=?, distill_target_json=?, policy_authorized_at=?, cooldown_sec=?, max_runs_per_day=?, min_quota_pct=?, updated_at=? WHERE id=?",
            params![
                input.name.trim(),
                i64::from(input.enabled),
                input.scope_mode.as_str(),
                scope_paths_json,
                target_ids_json,
                triggers_json,
                input.action_mode.as_str(),
                distill_json,
                auth_at,
                input.cooldown_sec,
                i64::from(input.max_runs_per_day),
                i64::from(input.min_quota_pct),
                t,
                pid
            ],
        )?;
        get_policy(tx, pid)?.context("updated policy missing")
    } else {
        let auth_at = match input.action_mode {
            PolicyActionMode::DigestOnly => None,
            PolicyActionMode::AutoDistill => {
                ensure!(
                    input.authorize_auto_distill,
                    "creating an auto_distill policy requires explicit authorize_auto_distill=true"
                );
                Some(t)
            }
        };
        let pid = id();
        tx.execute(
            "INSERT INTO insight_policies(id,name,enabled,scope_mode,scope_paths_json,target_ids_json,triggers_json,action_mode,distill_target_json,policy_authorized_at,cooldown_sec,max_runs_per_day,min_quota_pct,last_triggered_at,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,NULL,?,?)",
            params![
                pid,
                input.name.trim(),
                i64::from(input.enabled),
                input.scope_mode.as_str(),
                scope_paths_json,
                target_ids_json,
                triggers_json,
                input.action_mode.as_str(),
                distill_json,
                auth_at,
                input.cooldown_sec,
                i64::from(input.max_runs_per_day),
                i64::from(input.min_quota_pct),
                t,
                t
            ],
        )?;
        get_policy(tx, &pid)?.context("created policy missing")
    }
}

/// Web rules start at activation and exclude queued material from older
/// configurations. Existing CLI policies retain their saved directory scope.
pub fn save_rule(
    tx: &Connection,
    input: &PolicyInput,
    include_project: bool,
) -> Result<InsightPolicy> {
    ensure!(!input.enabled, "save a disabled rule before enabling it");
    ensure!(
        input.scope_mode == PolicyScopeMode::Global || !input.scope_paths.is_empty(),
        "choose a project for this rule"
    );
    if input.action_mode == PolicyActionMode::AutoDistill {
        ensure!(
            input.authorize_auto_distill
                && input
                    .distill_target
                    .as_ref()
                    .is_some_and(|t| !t.target.model.is_empty() || t.preference.is_some()),
            "select a model and authorize automatic AI use"
        );
        ensure!(
            include_project || !input.target_ids.is_empty(),
            "choose a directory for analysis"
        );
        for id in &input.target_ids {
            ensure!(
                get_target(tx, id)?.is_some_and(|t| t.enabled),
                "selected directory unavailable; review directories"
            );
        }
    }
    let saved = upsert_policy(tx, input)?;
    tx.execute("INSERT INTO insight_rule_settings(policy_id,include_project,eligible_from) VALUES(?,?,?)
        ON CONFLICT(policy_id) DO UPDATE SET include_project=excluded.include_project,eligible_from=excluded.eligible_from",
        params![saved.id,include_project,now()])?;
    tx.execute(
        "DELETE FROM insight_rule_progress WHERE policy_id=?",
        [&saved.id],
    )?;
    Ok(saved)
}

pub fn set_policy_enabled(
    tx: &Connection,
    policy_id: &str,
    enabled: bool,
) -> Result<InsightPolicy> {
    let existing = get_policy(tx, policy_id)?.context("policy not found")?;
    if enabled && existing.action_mode == PolicyActionMode::AutoDistill {
        ensure!(
            existing.distill_target.is_some() && existing.policy_authorized_at.is_some(),
            "auto_distill policy must be explicitly authorized with a pinned target before enabling"
        );
        for id in &existing.target_ids {
            ensure!(
                get_target(tx, id)?.is_some_and(|t| t.enabled),
                "selected directory unavailable; review directories"
            );
        }
    }
    if existing.enabled == enabled {
        return Ok(existing);
    }
    let newest = tx.query_row(
        "SELECT max(created_at) FROM insight_digests WHERE policy_id=?",
        [policy_id],
        |r| r.get::<_, Option<i64>>(0),
    )?;
    let at = now().max(
        existing
            .updated_at
            .max(newest.unwrap_or_default())
            .saturating_add(1),
    );
    if enabled
        && tx.execute(
            "UPDATE insight_rule_settings SET eligible_from=? WHERE policy_id=?",
            params![at, policy_id],
        )? > 0
    {
        tx.execute(
            "DELETE FROM insight_rule_progress WHERE policy_id=?",
            [policy_id],
        )?;
    }
    tx.execute(
        "UPDATE insight_policies SET enabled=?, updated_at=? WHERE id=?",
        params![i64::from(enabled), at, policy_id],
    )?;
    get_policy(tx, policy_id)?.context("policy missing")
}

pub fn delete_policy(tx: &Connection, policy_id: &str) -> Result<bool> {
    validate_id(policy_id)?;
    Ok(tx.execute("DELETE FROM insight_policies WHERE id=?", [policy_id])? > 0)
}

pub fn count_policy_runs_last_24h(db: &Connection, policy_id: &str, at: i64) -> Result<u32> {
    let since = at.saturating_sub(86_400_000);
    let count: i64 = db.query_row(
        "SELECT (SELECT COUNT(*) FROM insight_analyses a JOIN insight_digests d ON d.id=a.digest_id
                   WHERE d.policy_id=?1 AND a.created_at>=?2)
              + (SELECT COUNT(*) FROM insight_digests d WHERE policy_id=?1 AND created_at>=?2
                   AND distill_job_id IS NOT NULL AND NOT EXISTS
                       (SELECT 1 FROM insight_analyses a WHERE a.job_id=d.distill_job_id))",
        params![policy_id, since],
        |r| r.get(0),
    )?;
    Ok(count as u32)
}

pub fn count_active_distillations(db: &Connection) -> Result<u32> {
    let count: i64 = db.query_row(
        "SELECT COUNT(*) FROM insight_digests WHERE status='distilling'",
        [],
        |r| r.get(0),
    )?;
    Ok(count as u32)
}

// ---------- Watermarks ----------

pub fn get_watermark(db: &Connection, thread_id: &str) -> Result<Option<InsightWatermark>> {
    Ok(db
        .query_row(
            "SELECT thread_id,cwd,last_turn_id,last_item_id,last_item_at_ms,last_scanned_at,turns_since_digest,items_since_digest,compactions_since_digest,repeated_failures_since_digest,sleep_poll_since_digest,steering_matches_since_digest,todo_bytes,todo_checked,updated_at FROM insight_watermarks WHERE thread_id=?",
            [thread_id],
            |r| {
                Ok(InsightWatermark {
                    thread_id: r.get(0)?,
                    cwd: r.get(1)?,
                    last_turn_id: r.get(2)?,
                    last_item_id: r.get(3)?,
                    last_item_at_ms: r.get(4)?,
                    last_scanned_at: r.get(5)?,
                    turns_since_digest: r.get::<_, i64>(6)? as u32,
                    items_since_digest: r.get::<_, i64>(7)? as u32,
                    compactions_since_digest: r.get::<_, i64>(8)? as u32,
                    repeated_failures_since_digest: r.get::<_, i64>(9)? as u32,
                    sleep_poll_since_digest: r.get::<_, i64>(10)? as u32,
                    steering_matches_since_digest: r.get::<_, i64>(11)? as u32,
                    todo_bytes: r.get::<_, i64>(12)? as u64,
                    todo_checked: r.get::<_, i64>(13)? as u32,
                    updated_at: r.get(14)?,
                })
            },
        )
        .optional()?)
}

pub fn upsert_watermark(tx: &Connection, wm: &InsightWatermark) -> Result<()> {
    tx.execute(
        "INSERT INTO insight_watermarks(thread_id,cwd,last_turn_id,last_item_id,last_item_at_ms,last_scanned_at,turns_since_digest,items_since_digest,compactions_since_digest,repeated_failures_since_digest,sleep_poll_since_digest,steering_matches_since_digest,todo_bytes,todo_checked,updated_at)
         VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
         ON CONFLICT(thread_id) DO UPDATE SET
           cwd=excluded.cwd,
           last_turn_id=excluded.last_turn_id,
           last_item_id=excluded.last_item_id,
           last_item_at_ms=excluded.last_item_at_ms,
           last_scanned_at=excluded.last_scanned_at,
           turns_since_digest=excluded.turns_since_digest,
           items_since_digest=excluded.items_since_digest,
           compactions_since_digest=excluded.compactions_since_digest,
           repeated_failures_since_digest=excluded.repeated_failures_since_digest,
           sleep_poll_since_digest=excluded.sleep_poll_since_digest,
           steering_matches_since_digest=excluded.steering_matches_since_digest,
           todo_bytes=excluded.todo_bytes,
           todo_checked=excluded.todo_checked,
           updated_at=excluded.updated_at",
        params![
            wm.thread_id,
            wm.cwd,
            wm.last_turn_id,
            wm.last_item_id,
            wm.last_item_at_ms,
            wm.last_scanned_at,
            i64::from(wm.turns_since_digest),
            i64::from(wm.items_since_digest),
            i64::from(wm.compactions_since_digest),
            i64::from(wm.repeated_failures_since_digest),
            i64::from(wm.sleep_poll_since_digest),
            i64::from(wm.steering_matches_since_digest),
            wm.todo_bytes as i64,
            i64::from(wm.todo_checked),
            wm.updated_at,
        ],
    )?;
    Ok(())
}

// ---------- Digests ----------

fn extract_job_ai_target(db: &Connection, job_id: &str) -> (Option<String>, Option<String>) {
    let spec_raw: Option<String> = db
        .query_row("SELECT spec FROM jobs WHERE id=?", [job_id], |r| r.get(0))
        .optional()
        .ok()
        .flatten();
    let Some(raw) = spec_raw else {
        return (None, None);
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return (None, None);
    };
    let target = &val["command"]["task"]["target"];
    let tool = target["tool"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let model = target["model"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    (tool, model)
}

fn hydrate_digest_model(db: &Connection, d: &mut InsightDigest) {
    if (d.distill_tool.is_none() || d.distill_model.is_none())
        && let Some(jid) = d.distill_job_id.as_deref()
    {
        let (tool, model) = extract_job_ai_target(db, jid);
        if d.distill_tool.is_none() {
            d.distill_tool = tool;
        }
        if d.distill_model.is_none() {
            d.distill_model = model;
        }
    }
}

fn hydrate_proposal_model(db: &Connection, p: &mut InsightProposal) {
    if p.distill_tool.is_some() && p.distill_model.is_some() {
        return;
    }
    for ev in p.evidence.iter().rev() {
        let jid: Option<String> = db
            .query_row(
                "SELECT distill_job_id FROM insight_digests WHERE id=?",
                [&ev.digest_id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        if let Some(job_id) = jid {
            let (tool, model) = extract_job_ai_target(db, &job_id);
            if p.distill_tool.is_none() {
                p.distill_tool = tool;
            }
            if p.distill_model.is_none() {
                p.distill_model = model;
            }
            if p.distill_tool.is_some() || p.distill_model.is_some() {
                break;
            }
        }
    }
}

fn row_to_digest(r: &Row<'_>) -> rusqlite::Result<InsightDigest> {
    let reasons_s: String = r.get(4)?;
    let metrics_s: String = r.get(5)?;
    let digest_s: String = r.get(6)?;
    let status_s: String = r.get(7)?;
    Ok(InsightDigest {
        id: r.get(0)?,
        policy_id: r.get(1)?,
        thread_id: r.get(2)?,
        cwd: r.get(3)?,
        trigger_reasons: serde_json::from_str(&reasons_s).unwrap_or_default(),
        metrics: serde_json::from_str(&metrics_s).unwrap_or_else(|_| json!({})),
        digest: serde_json::from_str(&digest_s).unwrap_or_else(|_| json!({})),
        status: DigestStatus::parse(&status_s).unwrap_or(DigestStatus::Created),
        distill_job_id: r.get(8)?,
        distill_tool: None,
        distill_model: None,
        staging_dir: r.get(9)?,
        error: r.get(10)?,
        created_at: r.get(11)?,
        updated_at: r.get(12)?,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn insert_digest(
    tx: &Connection,
    policy_id: Option<&str>,
    thread_id: &str,
    cwd: &str,
    trigger_reasons: &[String],
    metrics: &Value,
    digest: &Value,
    status: DigestStatus,
    error: Option<&str>,
) -> Result<InsightDigest> {
    let did = id();
    let t = now();
    tx.execute(
        "INSERT INTO insight_digests(id,policy_id,thread_id,cwd,trigger_reasons_json,metrics_json,digest_json,status,distill_job_id,staging_dir,error,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,NULL,NULL,?,?,?)",
        params![
            did,
            policy_id,
            thread_id,
            cwd,
            serde_json::to_string(trigger_reasons)?,
            serde_json::to_string(metrics)?,
            serde_json::to_string(digest)?,
            status.as_str(),
            error,
            t,
            t
        ],
    )?;
    if let Some(pid) = policy_id {
        tx.execute(
            "UPDATE insight_policies SET last_triggered_at=? WHERE id=?",
            params![t, pid],
        )?;
    }
    get_digest(tx, &did)?.context("inserted digest missing")
}

pub fn get_digest(db: &Connection, digest_id: &str) -> Result<Option<InsightDigest>> {
    validate_id(digest_id)?;
    let mut row = db
        .query_row(
            "SELECT id,policy_id,thread_id,cwd,trigger_reasons_json,metrics_json,digest_json,status,distill_job_id,staging_dir,error,created_at,updated_at FROM insight_digests WHERE id=?",
            [digest_id],
            row_to_digest,
        )
        .optional()?;
    if let Some(d) = row.as_mut() {
        hydrate_digest_model(db, d);
    }
    Ok(row)
}

pub fn list_digests(
    db: &Connection,
    status: Option<DigestStatus>,
    limit: u32,
) -> Result<Vec<InsightDigest>> {
    let cap = i64::from(limit.clamp(1, 200));
    let mut rows = if let Some(st) = status {
        let mut stmt = db.prepare(
            "SELECT id,policy_id,thread_id,cwd,trigger_reasons_json,metrics_json,digest_json,status,distill_job_id,staging_dir,error,created_at,updated_at FROM insight_digests WHERE status=? ORDER BY created_at DESC LIMIT ?",
        )?;
        stmt.query_map(params![st.as_str(), cap], row_to_digest)?
            .collect::<rusqlite::Result<Vec<_>>>()?
    } else {
        let mut stmt = db.prepare(
            "SELECT id,policy_id,thread_id,cwd,trigger_reasons_json,metrics_json,digest_json,status,distill_job_id,staging_dir,error,created_at,updated_at FROM insight_digests ORDER BY created_at DESC LIMIT ?",
        )?;
        stmt.query_map(params![cap], row_to_digest)?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for d in &mut rows {
        hydrate_digest_model(db, d);
    }
    Ok(rows)
}

pub fn mark_digest_distilling(
    tx: &Connection,
    digest_id: &str,
    job_id: &str,
    staging_dir: &str,
) -> Result<()> {
    tx.execute(
        "UPDATE insight_digests SET status='distilling', distill_job_id=?, staging_dir=?, error=NULL, updated_at=? WHERE id=?",
        params![job_id, staging_dir, now(), digest_id],
    )?;
    Ok(())
}

pub fn finish_digest(
    tx: &Connection,
    digest_id: &str,
    status: DigestStatus,
    error: Option<&str>,
) -> Result<()> {
    tx.execute(
        "UPDATE insight_digests SET status=?, error=?, updated_at=? WHERE id=?",
        params![status.as_str(), error, now(), digest_id],
    )?;
    Ok(())
}

// ---------- Proposals ----------

fn row_to_proposal(r: &Row<'_>) -> rusqlite::Result<InsightProposal> {
    let status_s: String = r.get(2)?;
    let tkind_s: String = r.get(4)?;
    let paths_s: String = r.get(6)?;
    let cat_s: String = r.get(7)?;
    let sev_s: String = r.get(8)?;
    let ev_s: String = r.get(14)?;
    let changed_s: String = r.get(23)?;
    let evidence: Vec<EvidenceItem> = serde_json::from_str(&ev_s).unwrap_or_default();
    let distill_tool = evidence
        .iter()
        .rev()
        .find_map(|e| e.distill_tool.as_ref().filter(|s| !s.is_empty()).cloned());
    let distill_model = evidence
        .iter()
        .rev()
        .find_map(|e| e.distill_model.as_ref().filter(|s| !s.is_empty()).cloned());
    Ok(InsightProposal {
        id: r.get(0)?,
        dedupe_key: r.get(1)?,
        status: ProposalStatus::parse(&status_s).unwrap_or(ProposalStatus::Pending),
        target_id: r.get(3)?,
        target_kind: ProposalTargetKind::parse(&tkind_s).unwrap_or(ProposalTargetKind::ProjectDoc),
        target_root: r.get(5)?,
        target_paths: serde_json::from_str(&paths_s).unwrap_or_default(),
        category: ProposalCategory::parse(&cat_s).unwrap_or(ProposalCategory::Convention),
        severity: ProposalSeverity::parse(&sev_s).unwrap_or(ProposalSeverity::Medium),
        title: r.get(9)?,
        summary: r.get(10)?,
        proposed_change: r.get(11)?,
        reviewer_note: r.get(12)?,
        edited_by_user: r.get::<_, i64>(13)? != 0,
        distill_tool,
        distill_model,
        evidence,
        evidence_count: r.get::<_, i64>(15)? as u32,
        first_seen_at: r.get(16)?,
        last_seen_at: r.get(17)?,
        reject_reason: r.get(18)?,
        suppressed_until: r.get(19)?,
        dispatch_id: r.get(20)?,
        apply_job_id: r.get(21)?,
        worktree_path: r.get(22)?,
        changed_files: serde_json::from_str(&changed_s).unwrap_or_default(),
        apply_error: r.get(24)?,
        merged_at: r.get(25)?,
        updated_at: r.get(26)?,
    })
}

const PROPOSAL_COLS: &str = "id,dedupe_key,status,target_id,target_kind,target_root,target_paths_json,category,severity,title,summary,proposed_change,reviewer_note,edited_by_user,evidence_json,evidence_count,first_seen_at,last_seen_at,reject_reason,suppressed_until,dispatch_id,apply_job_id,worktree_path,changed_files_json,apply_error,merged_at,updated_at";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpsertOutcome {
    Created(String),
    Merged(String),
    Suppressed(String),
}

pub fn upsert_proposal(tx: &Connection, cand: &ValidatedCandidate) -> Result<UpsertOutcome> {
    let t = now();
    // 1. Check rejection suppression for the same dedupe_key.
    let rejected: Option<(String, Option<i64>)> = tx
        .query_row(
            "SELECT id, suppressed_until FROM insight_proposals WHERE dedupe_key=? AND target_root=? AND status='rejected' ORDER BY updated_at DESC LIMIT 1",
            [&cand.dedupe_key, &cand.target_root],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((rej_id, until)) = rejected
        && until.is_none_or(|u| u > t)
    {
        return Ok(UpsertOutcome::Suppressed(rej_id));
    }

    // 2. Merge into an existing open proposal if one shares the dedupe_key.
    let existing: Option<InsightProposal> = tx
        .query_row(
            &format!("SELECT {PROPOSAL_COLS} FROM insight_proposals WHERE dedupe_key=? AND target_root=? AND status IN ('pending','snoozed','approved') ORDER BY updated_at DESC LIMIT 1"),
            [&cand.dedupe_key, &cand.target_root],
            row_to_proposal,
        )
        .optional()?;
    if let Some(mut prop) = existing {
        let already_recorded = prop.evidence.iter().any(|e| {
            e.digest_id == cand.evidence.digest_id
                && e.thread_id == cand.evidence.thread_id
                && e.turn_id == cand.evidence.turn_id
        });
        if !already_recorded {
            prop.evidence.push(cand.evidence.clone());
            if prop.evidence.len() > MAX_EVIDENCE_ITEMS {
                let drop_n = prop.evidence.len() - MAX_EVIDENCE_ITEMS;
                prop.evidence.drain(0..drop_n);
            }
            prop.evidence_count = prop.evidence_count.saturating_add(1);
        }
        let evidence_json = serde_json::to_string(&prop.evidence)?;
        if prop.edited_by_user || prop.status == ProposalStatus::Approved {
            tx.execute(
                "UPDATE insight_proposals SET evidence_json=?, evidence_count=?, last_seen_at=?, updated_at=? WHERE id=?",
                params![evidence_json, i64::from(prop.evidence_count), t, t, prop.id],
            )?;
        } else {
            tx.execute(
                "UPDATE insight_proposals SET severity=?, summary=?, proposed_change=?, evidence_json=?, evidence_count=?, last_seen_at=?, updated_at=? WHERE id=?",
                params![
                    cand.severity.as_str(),
                    cand.summary,
                    cand.proposed_change,
                    evidence_json,
                    i64::from(prop.evidence_count),
                    t,
                    t,
                    prop.id
                ],
            )?;
        }
        return Ok(UpsertOutcome::Merged(prop.id));
    }

    // 3. Insert fresh pending proposal.
    let pid = id();
    let paths_json = serde_json::to_string(&cand.target_paths)?;
    let evidence_json = serde_json::to_string(&vec![&cand.evidence])?;
    tx.execute(
        "INSERT INTO insight_proposals(id,dedupe_key,status,target_id,target_kind,target_root,target_paths_json,category,severity,title,summary,proposed_change,reviewer_note,edited_by_user,evidence_json,evidence_count,first_seen_at,last_seen_at,reject_reason,suppressed_until,dispatch_id,apply_job_id,worktree_path,changed_files_json,apply_error,merged_at,updated_at) VALUES(?,?,'pending',?,?,?,?,?,?,?,?,?,NULL,0,?,1,?,?,NULL,NULL,NULL,NULL,NULL,'[]',NULL,NULL,?)",
        params![
            pid,
            cand.dedupe_key,
            cand.target_id,
            cand.target_kind.as_str(),
            cand.target_root,
            paths_json,
            cand.category.as_str(),
            cand.severity.as_str(),
            cand.title,
            cand.summary,
            cand.proposed_change,
            evidence_json,
            t,
            t,
            t
        ],
    )?;
    Ok(UpsertOutcome::Created(pid))
}

#[derive(Clone, Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProposalFilter {
    #[serde(default)]
    pub status: Option<ProposalStatus>,
    #[serde(default)]
    pub target_kind: Option<ProposalTargetKind>,
    #[serde(default)]
    pub target_root: Option<String>,
    #[serde(default)]
    pub category: Option<ProposalCategory>,
    #[serde(default)]
    pub limit: Option<u32>,
}

/// Scope first, then limit. Activity in other projects must not displace an
/// ignored suggestion in the selected project. No transcript lookup needed.
pub(super) fn prior_suggestions(
    db: &Connection,
    targets: &[InsightTarget],
) -> Result<Vec<InsightProposal>> {
    let roots: Vec<_> = targets.iter().map(|t| &t.root_path).collect();
    let mut stmt = db.prepare(&format!(
        "SELECT {PROPOSAL_COLS} FROM insight_proposals WHERE target_root IN (SELECT value FROM json_each(?))
         AND (status<>'rejected' OR suppressed_until IS NULL OR suppressed_until>?)
         ORDER BY updated_at DESC,id LIMIT 64"
    ))?;
    Ok(stmt
        .query_map(
            params![serde_json::to_string(&roots)?, now()],
            row_to_proposal,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn list_proposals(db: &Connection, filter: &ProposalFilter) -> Result<Vec<InsightProposal>> {
    let mut clauses: Vec<String> = Vec::new();
    let mut values: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(st) = filter.status {
        clauses.push("status=?".into());
        values.push(st.as_str().to_owned().into());
    }
    if let Some(tk) = filter.target_kind {
        clauses.push("target_kind=?".into());
        values.push(tk.as_str().to_owned().into());
    }
    if let Some(root) = &filter.target_root
        && !root.trim().is_empty()
    {
        clauses.push("target_root=?".into());
        values.push(root.trim().to_owned().into());
    }
    if let Some(cat) = filter.category {
        clauses.push("category=?".into());
        values.push(cat.as_str().to_owned().into());
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };
    let cap = i64::from(filter.limit.unwrap_or(100).clamp(1, 500));
    values.push(cap.into());
    let sql = format!(
        "SELECT {PROPOSAL_COLS} FROM insight_proposals{where_sql} ORDER BY updated_at DESC LIMIT ?"
    );
    let mut stmt = db.prepare(&sql)?;
    let mut rows = stmt
        .query_map(rusqlite::params_from_iter(values), row_to_proposal)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for p in &mut rows {
        hydrate_proposal_model(db, p);
    }
    Ok(rows)
}

pub fn get_proposal(db: &Connection, proposal_id: &str) -> Result<Option<InsightProposal>> {
    validate_id(proposal_id)?;
    let mut row = db
        .query_row(
            &format!("SELECT {PROPOSAL_COLS} FROM insight_proposals WHERE id=?"),
            [proposal_id],
            row_to_proposal,
        )
        .optional()?;
    if let Some(p) = row.as_mut() {
        hydrate_proposal_model(db, p);
    }
    Ok(row)
}

pub fn count_pending_proposals(db: &Connection) -> Result<u32> {
    let count: i64 = db.query_row(
        "SELECT COUNT(*) FROM insight_proposals WHERE status='pending'",
        [],
        |r| r.get(0),
    )?;
    Ok(count as u32)
}

pub(super) fn review_version(proposal: &InsightProposal) -> Result<String> {
    Ok(crate::archive::hash(&serde_json::to_vec(proposal)?))
}

pub(super) fn check_review(tx: &Connection, id: &str, review: Option<&str>) -> Result<()> {
    if let Some(expected) = review {
        let current = get_proposal(tx, id)?.context("suggestion missing")?;
        ensure!(
            review_version(&current)? == expected,
            "suggestion changed since review"
        );
    }
    Ok(())
}

pub fn edit_proposal(
    tx: &Connection,
    proposal_id: &str,
    edit: &ProposalEditInput,
) -> Result<InsightProposal> {
    let mut prop = get_proposal(tx, proposal_id)?.context("proposal not found")?;
    ensure!(
        matches!(
            prop.status,
            ProposalStatus::Pending
                | ProposalStatus::Snoozed
                | ProposalStatus::Approved
                | ProposalStatus::ApplyFailed
        ),
        "only pending, snoozed, approved, or failed proposals can be edited"
    );
    if let Some(v) = &edit.title {
        prop.title = clamp_clean(v, 160)?;
    }
    if let Some(v) = &edit.summary {
        prop.summary = clamp_clean(v, 1600)?;
    }
    if let Some(v) = &edit.proposed_change {
        prop.proposed_change = clamp_clean(v, 8192)?;
    }
    if let Some(v) = &edit.reviewer_note {
        let trimmed = v.trim();
        ensure!(!trimmed.contains('\0'), "invalid reviewer note");
        prop.reviewer_note = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.chars().take(2000).collect())
        };
    }
    if let Some(tk) = edit.target_kind {
        prop.target_kind = tk;
    }
    if let Some(root) = &edit.target_root {
        let canonical = normalize_root_path(Path::new(root))?;
        prop.target_root = canonical.to_string_lossy().into_owned();
        prop.target_id = tx
            .query_row(
                "SELECT id FROM insight_targets WHERE root_path=?",
                [&prop.target_root],
                |r| r.get(0),
            )
            .optional()?;
    }
    if let Some(paths) = &edit.target_paths {
        ensure!(
            !paths.is_empty() && paths.len() <= MAX_TARGET_PATHS_PER_PROPOSAL,
            "target_paths must have 1..={MAX_TARGET_PATHS_PER_PROPOSAL} entries"
        );
        let mut clean = Vec::with_capacity(paths.len());
        for p in paths {
            let v = validate_relative_target_path(p)?;
            if !clean.contains(&v) {
                clean.push(v);
            }
        }
        prop.target_paths = clean;
    }
    if let Some(cat) = edit.category {
        prop.category = cat;
    }
    if let Some(sev) = edit.severity {
        prop.severity = sev;
    }
    let t = now();
    tx.execute(
        "UPDATE insight_proposals SET target_id=?, target_kind=?, target_root=?, target_paths_json=?, category=?, severity=?, title=?, summary=?, proposed_change=?, reviewer_note=?, edited_by_user=1, updated_at=? WHERE id=?",
        params![
            prop.target_id,
            prop.target_kind.as_str(),
            prop.target_root,
            serde_json::to_string(&prop.target_paths)?,
            prop.category.as_str(),
            prop.severity.as_str(),
            prop.title,
            prop.summary,
            prop.proposed_change,
            prop.reviewer_note,
            t,
            proposal_id
        ],
    )?;
    get_proposal(tx, proposal_id)?.context("edited proposal missing")
}

pub fn set_proposal_status(
    tx: &Connection,
    proposal_id: &str,
    next: ProposalStatus,
    reason: Option<&str>,
    suppress_days: Option<u32>,
) -> Result<InsightProposal> {
    let prop = get_proposal(tx, proposal_id)?.context("proposal not found")?;
    let t = now();
    let allowed = matches!(
        (prop.status, next),
        (
            ProposalStatus::Pending | ProposalStatus::Snoozed | ProposalStatus::ApplyFailed,
            ProposalStatus::Approved
                | ProposalStatus::Snoozed
                | ProposalStatus::Rejected
                | ProposalStatus::Pending,
        ) | (
            ProposalStatus::Approved,
            ProposalStatus::Pending | ProposalStatus::Snoozed | ProposalStatus::Rejected,
        ) | (
            ProposalStatus::Rejected | ProposalStatus::Superseded,
            ProposalStatus::Pending,
        ) | (
            ProposalStatus::AppliedInWorktree,
            ProposalStatus::Superseded
        )
    );
    ensure!(
        allowed,
        "cannot transition proposal from {} to {}",
        prop.status.as_str(),
        next.as_str()
    );
    let reject_reason = if next == ProposalStatus::Rejected {
        reason.map(|s| s.trim().chars().take(500).collect::<String>())
    } else if next == ProposalStatus::Pending {
        None
    } else {
        prop.reject_reason
    };
    let suppressed_until = if next == ProposalStatus::Rejected {
        suppress_days.map(|days| t + i64::from(days) * 86_400_000)
    } else {
        None
    };
    tx.execute(
        "UPDATE insight_proposals SET status=?, reject_reason=?, suppressed_until=?, updated_at=? WHERE id=?",
        params![next.as_str(), reject_reason, suppressed_until, t, proposal_id],
    )?;
    get_proposal(tx, proposal_id)?.context("updated proposal missing")
}

// ---------- Dispatches ----------

fn row_to_dispatch(r: &Row<'_>) -> rusqlite::Result<InsightDispatch> {
    let kind_s: String = r.get(1)?;
    let target_s: String = r.get(4)?;
    let pids_s: String = r.get(8)?;
    let jobs_s: String = r.get(9)?;
    let status_s: String = r.get(10)?;
    Ok(InsightDispatch {
        id: r.get(0)?,
        dispatch_kind: DispatchKind::parse(&kind_s).unwrap_or(DispatchKind::AiDelegation),
        request_summary: r.get(2)?,
        reviewer_note: r.get(3)?,
        ai_target: serde_json::from_str(&target_s).unwrap_or_else(|_| json!({})),
        mode: r.get(5)?,
        permission: r.get(6)?,
        git_commit: r.get::<_, i64>(7)? != 0,
        proposal_ids: serde_json::from_str(&pids_s).unwrap_or_default(),
        group_jobs: serde_json::from_str(&jobs_s).unwrap_or_default(),
        status: DispatchStatus::parse(&status_s).unwrap_or(DispatchStatus::Dispatched),
        created_at: r.get(11)?,
        updated_at: r.get(12)?,
    })
}

pub fn insert_dispatch(tx: &Connection, dispatch: &InsightDispatch) -> Result<()> {
    tx.execute(
        "INSERT INTO insight_dispatches(id,dispatch_kind,request_summary,reviewer_note,ai_target_json,mode,permission,git_commit,proposal_ids_json,group_jobs_json,status,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![
            dispatch.id,
            dispatch.dispatch_kind.as_str(),
            dispatch.request_summary,
            dispatch.reviewer_note,
            serde_json::to_string(&dispatch.ai_target)?,
            dispatch.mode,
            dispatch.permission,
            i64::from(dispatch.git_commit),
            serde_json::to_string(&dispatch.proposal_ids)?,
            serde_json::to_string(&dispatch.group_jobs)?,
            dispatch.status.as_str(),
            dispatch.created_at,
            dispatch.updated_at,
        ],
    )?;
    Ok(())
}

pub fn get_dispatch(db: &Connection, dispatch_id: &str) -> Result<Option<InsightDispatch>> {
    validate_id(dispatch_id)?;
    Ok(db
        .query_row(
            "SELECT id,dispatch_kind,request_summary,reviewer_note,ai_target_json,mode,permission,git_commit,proposal_ids_json,group_jobs_json,status,created_at,updated_at FROM insight_dispatches WHERE id=?",
            [dispatch_id],
            row_to_dispatch,
        )
        .optional()?)
}

pub fn list_dispatches(db: &Connection, limit: u32) -> Result<Vec<InsightDispatch>> {
    let cap = i64::from(limit.clamp(1, 200));
    let mut stmt = db.prepare(
        "SELECT id,dispatch_kind,request_summary,reviewer_note,ai_target_json,mode,permission,git_commit,proposal_ids_json,group_jobs_json,status,created_at,updated_at FROM insight_dispatches ORDER BY created_at DESC LIMIT ?",
    )?;
    let rows = stmt
        .query_map([cap], row_to_dispatch)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn update_dispatch_groups(
    tx: &Connection,
    dispatch_id: &str,
    groups: &[DispatchGroupJob],
    status: DispatchStatus,
) -> Result<()> {
    tx.execute(
        "UPDATE insight_dispatches SET group_jobs_json=?, status=?, updated_at=? WHERE id=?",
        params![
            serde_json::to_string(groups)?,
            status.as_str(),
            now(),
            dispatch_id
        ],
    )?;
    Ok(())
}

pub fn mark_proposal_applied(
    tx: &Connection,
    proposal_id: &str,
    in_worktree: bool,
    worktree_path: Option<&str>,
    changed_files: &[String],
) -> Result<()> {
    let status = if in_worktree {
        ProposalStatus::AppliedInWorktree
    } else {
        ProposalStatus::Applied
    };
    tx.execute(
        "UPDATE insight_proposals SET status=?, worktree_path=COALESCE(?,worktree_path), changed_files_json=?, apply_error=NULL, updated_at=? WHERE id=?",
        params![
            status.as_str(),
            worktree_path,
            serde_json::to_string(changed_files)?,
            now(),
            proposal_id
        ],
    )?;
    Ok(())
}

pub fn mark_proposal_apply_failed(tx: &Connection, proposal_id: &str, error: &str) -> Result<()> {
    tx.execute(
        "UPDATE insight_proposals SET status='apply_failed', apply_error=?, updated_at=? WHERE id=?",
        params![error.chars().take(1000).collect::<String>(), now(), proposal_id],
    )?;
    Ok(())
}

pub fn mark_proposals_merged_for_worktree(
    tx: &Connection,
    worktree_path: &str,
) -> Result<Vec<String>> {
    let t = now();
    let mut stmt = tx.prepare(
        "SELECT id FROM insight_proposals WHERE worktree_path=? AND status='applied_in_worktree'",
    )?;
    let ids = stmt
        .query_map([worktree_path], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);
    for pid in &ids {
        tx.execute(
            "UPDATE insight_proposals SET status='merged', merged_at=?, updated_at=? WHERE id=?",
            params![t, t, pid],
        )?;
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Config, storage::Store};

    #[tokio::test]
    async fn proposal_dedupe_merge_and_rejection_suppression_work() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(Config::new(Some(dir.path().to_path_buf())).unwrap());
        store.init().await.unwrap();

        let target_dir = dir.path().join("skills");
        std::fs::create_dir_all(&target_dir).unwrap();
        // Validated candidates carry the registered root, not the caller's spelling.
        let target_dir = normalize_root_path(&target_dir).unwrap();
        let cand = |digest: &str, excerpt: &str| ValidatedCandidate {
            dedupe_key: compute_dedupe_key(
                &target_dir.to_string_lossy(),
                &["adaptive-planning/SKILL.md".into()],
                "todo-compaction",
            ),
            target_id: None,
            target_kind: ProposalTargetKind::Skill,
            target_root: target_dir.to_string_lossy().into_owned(),
            target_paths: vec!["adaptive-planning/SKILL.md".into()],
            category: ProposalCategory::Planning,
            severity: ProposalSeverity::High,
            title: "Compact TODO items".into(),
            summary: "Keep TODO concise".into(),
            proposed_change: "Roll completed items into milestones.".into(),
            evidence: EvidenceItem {
                digest_id: digest.into(),
                thread_id: "t-1".into(),
                turn_id: Some("turn-1".into()),
                item_ids: vec!["i-1".into()],
                excerpt: excerpt.into(),
                observed_at: 100,
                distill_tool: Some("agy".into()),
                distill_model: Some("gemini-4-neon-high".into()),
            },
        };

        let p1 = store
            .call({
                let c = cand("d1", "TODO 149KB");
                move |db| upsert_proposal(db, &c)
            })
            .await
            .unwrap();
        let pid = match p1 {
            UpsertOutcome::Created(id) => id,
            other => panic!("expected Created, got {other:?}"),
        };

        // Second sighting with same dedupe_key merges evidence instead of duplicating.
        let p2 = store
            .call({
                let c = cand("d2", "TODO 160KB");
                move |db| upsert_proposal(db, &c)
            })
            .await
            .unwrap();
        assert_eq!(p2, UpsertOutcome::Merged(pid.clone()));

        let loaded = store
            .read({
                let pid = pid.clone();
                move |db| get_proposal(db, &pid)
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(loaded.evidence_count, 2);
        assert_eq!(loaded.evidence.len(), 2);

        // Rejecting suppresses future duplicates.
        store
            .call({
                let pid = pid.clone();
                move |db| {
                    set_proposal_status(
                        db,
                        &pid,
                        ProposalStatus::Rejected,
                        Some("not needed"),
                        None,
                    )?;
                    Ok(())
                }
            })
            .await
            .unwrap();

        let p3 = store
            .call({
                let c = cand("d3", "TODO 180KB");
                move |db| upsert_proposal(db, &c)
            })
            .await
            .unwrap();
        assert_eq!(p3, UpsertOutcome::Suppressed(pid.clone()));

        let other = target_dir.join("other");
        std::fs::create_dir(&other).unwrap();
        let next = cand("d4", "TODO 200KB");
        store
            .call(move |db| {
                let targets = [add_target(
                    db,
                    &NewTargetInput {
                        kind: TargetKind::SkillRoot,
                        name: None,
                        root_path: target_dir,
                        include_globs: vec![],
                        enabled: true,
                    },
                )?];
                assert_eq!(
                    prior_suggestions(db, &targets)?[0].reject_reason.as_deref(),
                    Some("not needed")
                );
                set_proposal_status(db, &pid, ProposalStatus::Pending, None, None)?;
                // "At the next analysis" must stop sharing this reason with
                // the model without losing the user's review history.
                set_proposal_status(
                    db,
                    &pid,
                    ProposalStatus::Rejected,
                    Some("only once"),
                    Some(0),
                )?;
                assert!(prior_suggestions(db, &targets)?.is_empty());
                assert_eq!(
                    get_proposal(db, &pid)?.unwrap().reject_reason.as_deref(),
                    Some("only once")
                );
                set_proposal_status(db, &pid, ProposalStatus::Pending, None, None)?;
                // Retargeting must not send new evidence from the old
                // project to the new one.
                edit_proposal(
                    db,
                    &pid,
                    &ProposalEditInput {
                        target_root: Some(other.to_string_lossy().into_owned()),
                        ..Default::default()
                    },
                )?;
                assert!(matches!(
                    upsert_proposal(db, &next)?,
                    UpsertOutcome::Created(_)
                ));
                assert_eq!(get_proposal(db, &pid)?.unwrap().evidence_count, 2);
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn auto_distill_policy_requires_explicit_authorization() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(Config::new(Some(dir.path().to_path_buf())).unwrap());
        store.init().await.unwrap();

        let mut input = starter_presets().pop().unwrap().policy;
        input.action_mode = PolicyActionMode::AutoDistill;
        input.distill_target = Some(DistillTarget {
            target: AiTarget {
                tool: "agy".into(),
                instance: None,
                model: "gemini-4-neon-high".into(),
                effort: None,
            },
            preference: None,
            timeout_seconds: 300,
        });
        input.authorize_auto_distill = false;

        assert!(
            store
                .call({
                    let inp = input.clone();
                    move |db| upsert_policy(db, &inp)
                })
                .await
                .is_err()
        );

        input.authorize_auto_distill = true;
        let saved = store
            .call({
                let inp = input.clone();
                move |db| upsert_policy(db, &inp)
            })
            .await
            .unwrap();
        assert!(saved.policy_authorized_at.is_some());
    }

    #[tokio::test]
    async fn restored_or_older_rule_summaries_do_not_request_ai() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(Config::new(Some(dir.path().to_path_buf())).unwrap());
        store.init().await.unwrap();
        let policy: PolicyInput = serde_json::from_value(json!({
            "name":"Review tests", "triggers":{"min_new_turns":1},
            "action_mode":"auto_distill", "authorize_auto_distill":true,
            "distill_target":{"target":{"tool":"agy","model":"example"}}
        }))
        .unwrap();
        let (rule, prior) = store
            .call(move |db| {
                let rule = save_rule(db, &policy, true)?;
                let prior = insert_digest(
                    db,
                    Some(&rule.id),
                    "old",
                    "",
                    &[],
                    &json!({}),
                    &json!({}),
                    DigestStatus::Created,
                    None,
                )?;
                let enabled = set_policy_enabled(db, &rule.id, true)?;
                assert!(enabled.updated_at > rule.updated_at);
                Ok((rule, prior))
            })
            .await
            .unwrap();
        worker::tick(&store).await.unwrap();
        store
            .call(move |db| {
                assert_eq!(
                    get_digest(db, &prior.id)?.unwrap().status,
                    DigestStatus::Created
                );
                let queued = insert_digest(
                    db,
                    Some(&rule.id),
                    "next",
                    "",
                    &[],
                    &json!({}),
                    &json!({}),
                    DigestStatus::Created,
                    None,
                )?;
                let local = insert_digest(
                    db,
                    None,
                    "local",
                    "",
                    &[],
                    &json!({}),
                    &json!({}),
                    DigestStatus::Created,
                    None,
                )?;
                // An automatic summary may wait behind another AI job. The
                // reader must not present it as a manual-only result.
                let history = browse::browse(
                    db,
                    browse::Page::Analyses {
                        id: None,
                        thread_id: None,
                        status: None,
                    },
                    0,
                    10,
                )?;
                let waiting: Vec<_> = history["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|r| r["automatic_pending"] == true)
                    .map(|r| &r["id"])
                    .collect();
                assert_eq!(waiting, vec![&json!(queued.id)]);
                restore_fence(db)?;
                assert_eq!(
                    get_digest(db, &queued.id)?.unwrap().status,
                    DigestStatus::DistillFailed
                );
                assert_eq!(
                    get_digest(db, &local.id)?.unwrap().status,
                    DigestStatus::Created
                );
                Ok(())
            })
            .await
            .unwrap();
        assert!(store.list(0, 10).await.unwrap().is_empty());
    }
}
