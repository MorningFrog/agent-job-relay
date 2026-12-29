//! Bounded queries for the interactive pages. Scope and counts are computed
//! before pagination, so a deep link never depends on the latest overview.
use super::*;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value as Sql};
use serde_json::json;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "section", rename_all = "snake_case", deny_unknown_fields)]
pub enum Page {
    Sessions {
        query: Option<String>,
    },
    Analyses {
        id: Option<String>,
        thread_id: Option<String>,
        status: Option<DigestStatus>,
    },
    Suggestions {
        query: Option<String>,
        status: Option<ProposalStatus>,
        target_kind: Option<ProposalTargetKind>,
        category: Option<ProposalCategory>,
        ids: Option<Vec<String>>,
    },
    Changes {
        state: Option<String>,
        dispatch_id: Option<String>,
    },
}

// The unit of review is a directory task, even when several directories were
// submitted together. A retry has its own entry. Preserve the earlier outcome.
const CHANGES: &str = "
    SELECT d.id, g.key AS group_index, d.created_at, g.value AS task,
        CASE
            WHEN json_extract(g.value,'$.status')='failed' OR d.status='failed' THEN
                CASE WHEN EXISTS (SELECT 1 FROM insight_proposals p
                    WHERE p.dispatch_id=d.id AND p.status='apply_failed'
                    AND p.id IN (SELECT value FROM json_each(g.value,'$.proposal_ids')))
                    THEN 'failed' ELSE 'past_failure' END
            WHEN json_extract(g.value,'$.status')<>'completed' THEN 'running'
            WHEN json_extract(g.value,'$.worktree_path') IS NULL THEN 'applied'
            WHEN EXISTS (SELECT 1 FROM insight_proposals p
                WHERE p.apply_job_id=json_extract(g.value,'$.job_id') AND p.status='merged') THEN 'merged'
            WHEN EXISTS (SELECT 1 FROM insight_proposals p
                WHERE p.apply_job_id=json_extract(g.value,'$.job_id') AND p.status='applied_in_worktree') THEN 'ready'
            ELSE 'closed'
        END AS state
    FROM insight_dispatches d JOIN json_each(d.group_jobs_json) g";

/// Show which recent sessions are in scope, without reading their messages or
/// advancing a rule. Apply the worker's window before the folder filter.
pub(super) fn rule_scope(
    db: &Connection,
    mode: PolicyScopeMode,
    paths: &[String],
) -> Result<Value> {
    let mut sessions = Vec::new();
    for (id, cwd) in worker::recent_sessions(db)? {
        if mode.matches_folder(paths, &cwd) {
            sessions.push(json!({ "name": name(db, &id)?, "cwd": cwd }));
        }
    }
    Ok(json!({ "sessions": sessions }))
}

pub fn workspace(db: &Connection, connected: bool) -> Result<Value> {
    let counts = db.query_row(&format!("SELECT COUNT(*) FILTER (WHERE state='ready'),
        COUNT(*) FILTER (WHERE state='failed'), COUNT(*) FILTER (WHERE state='running') FROM ({CHANGES})"),
        [], |r| Ok((r.get::<_,u32>(0)?, r.get::<_,u32>(1)?, r.get::<_,u32>(2)?)))?;
    let mut rules = Vec::new();
    let sessions = worker::recent_sessions(db)?;
    for rule in store::list_policies(db, false)? {
        let mut view = serde_json::to_value(&rule)?;
        view["matching_sessions"] = json!(
            sessions
                .iter()
                .filter(|(_, cwd)| matches_policy_scope(&rule, cwd))
                .count()
        );
        let settings = db
            .query_row(
                "SELECT include_project,eligible_from FROM insight_rule_settings WHERE policy_id=?",
                [&rule.id],
                |r| Ok((r.get::<_, Option<bool>>(0)?, r.get::<_, i64>(1)?)),
            )
            .optional()?;
        if let Some((project, since)) = settings {
            view["include_project"] = json!(project);
            view["eligible_from"] = json!(since);
        }
        view["runs_today"] = json!(store::count_policy_runs_last_24h(
            db,
            &rule.id,
            crate::core::now()
        )?);
        rules.push(view);
    }
    let connection = db
        .query_row(
            "SELECT value FROM codex_session_settings WHERE key=?",
            [crate::codex_sessions::store::CONNECTION_KEY],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .and_then(|v| serde_json::from_str::<Value>(&v).ok());
    Ok(json!({
        "codex_connected":connected, "connection":connection,
        "pending_count":store::count_pending_proposals(db)?,
        "active_distillations":store::count_active_distillations(db)?,
        "ready_count":counts.0, "failed_count":counts.1, "running_count":counts.2,
        "presets":starter_presets(), "policies":rules, "targets":store::list_targets(db,true)?,
    }))
}

pub fn browse(db: &Connection, page: Page, offset: u32, limit: u32) -> Result<Value> {
    let mut args = Vec::<Sql>::new();
    let mut conditions = Vec::new();
    let mut filter = |sql, value: Option<String>| {
        if let Some(v) = value {
            conditions.push(sql);
            args.push(v.into());
        }
    };
    let (columns, source, order) = match &page {
        Page::Sessions { query } => {
            filter("instr(lower(name||char(10)||cwd),lower(?))>0", term(query)?);
            (
                "thread_id,name,cwd,updated_at,state",
                "codex_sessions",
                "updated_at DESC,thread_id",
            )
        }
        Page::Analyses {
            id,
            thread_id,
            status,
        } => {
            filter("id=?", id.clone());
            filter("thread_id=?", thread_id.clone());
            filter("status=?", status.map(|s| s.as_str().to_owned()));
            ("id", "insight_digests", "created_at DESC,rowid DESC")
        }
        Page::Suggestions {
            query,
            status,
            target_kind,
            category,
            ids,
        } => {
            filter("status=?", status.map(|s| s.as_str().to_owned()));
            filter("target_kind=?", target_kind.map(|s| s.as_str().to_owned()));
            filter("category=?", category.map(|s| s.as_str().to_owned()));
            if let Some(ids) = ids {
                ensure!(ids.len() <= 64, "too many suggestion IDs");
                filter(
                    "id IN (SELECT value FROM json_each(?))",
                    Some(serde_json::to_string(ids)?),
                );
            }
            filter(
                "instr(lower(title||char(10)||summary||char(10)||proposed_change||char(10)||category||char(10)||target_root||char(10)||target_paths_json||char(10)||evidence_json),lower(?))>0",
                term(query)?,
            );
            ("id", "insight_proposals", "updated_at DESC,rowid DESC")
        }
        Page::Changes { state, dispatch_id } => {
            filter("state=?", state.clone());
            filter("id=?", dispatch_id.clone());
            (
                "id,group_index,state",
                "changes",
                "created_at DESC,id,group_index",
            )
        }
    };
    let prefix = if source == "changes" {
        format!("WITH changes AS ({CHANGES}) ")
    } else {
        String::new()
    };
    let mut from = format!("FROM {source}");
    if !conditions.is_empty() {
        from.push_str(" WHERE ");
        from.push_str(&conditions.join(" AND "));
    }
    let total = db.query_row(
        &format!("{prefix}SELECT COUNT(*) {from}"),
        params_from_iter(&args),
        |r| r.get::<_, u32>(0),
    )?;
    let limit = limit.clamp(1, 50);
    let offset = offset.min(total.saturating_sub(1) / limit * limit);
    let mut stmt = db.prepare(&format!(
        "{prefix}SELECT {columns} {from} ORDER BY {order} LIMIT ? OFFSET ?"
    ))?;
    args.extend([Sql::Integer(limit.into()), Sql::Integer(offset.into())]);
    let mut rows = stmt.query(params_from_iter(&args))?;
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let item = match &page {
            Page::Sessions { .. } => json!({
                "thread_id":id, "name":row.get::<_,String>(1)?, "cwd":row.get::<_,String>(2)?,
                "updated_at":row.get::<_,i64>(3)?, "state":row.get::<_,String>(4)?,
            }),
            Page::Analyses { .. } => analysis(db, &id)?,
            Page::Suggestions { .. } => suggestion(db, &id)?,
            Page::Changes { .. } => change(db, &id, row.get::<_, u32>(1)? as usize, row.get(2)?)?,
        };
        items.push(item);
    }
    Ok(json!({"items":items, "total":total, "offset":offset, "limit":limit}))
}

fn term(value: &Option<String>) -> Result<Option<String>> {
    let term = value.as_deref().unwrap_or_default().trim();
    ensure!(term.len() <= 1024, "search text too long");
    Ok((!term.is_empty()).then(|| term.to_owned()))
}

fn name(db: &Connection, thread_id: &str) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT name FROM codex_sessions WHERE thread_id=?",
            [thread_id],
            |r| r.get(0),
        )
        .optional()?)
}

fn analysis(db: &Connection, id: &str) -> Result<Value> {
    let d = store::get_digest(db, id)?.context("summary not found")?;
    let mut item = serde_json::to_value(&d)?;
    item["session_name"] = json!(name(db, &d.thread_id)?);
    if let Some(pid) = &d.policy_id {
        item["rule_name"] = json!(store::get_policy(db, pid)?.map(|r| r.name));
        if d.status == DigestStatus::Created
            && let Some(next) = worker::pending_analysis(db, Some(id))?
        {
            item["automatic_pending"] = json!(true);
            if let Some(dt) = next.rule.distill_target {
                item["distill_tool"] = json!(dt.target.tool);
                item["distill_model"] = json!(dt.target.model);
            }
        }
    }
    if let Some(jid) = &d.distill_job_id {
        let mut attempts = Vec::new();
        let mut stmt = db.prepare(
            "SELECT a.job_id,a.tool,a.model,a.created_at,a.outcome_json,a.error,a.targets_json,j.status
             FROM insight_analyses a LEFT JOIN jobs j ON j.id=a.job_id
             WHERE a.digest_id=? ORDER BY a.created_at DESC,a.rowid DESC LIMIT 20",
        )?;
        let mut rows = stmt.query([id])?;
        while let Some(row) = rows.next()? {
            let job: String = row.get(0)?;
            let outcome = row
                .get::<_, Option<String>>(4)?
                .map(|s| serde_json::from_str::<Value>(&s))
                .transpose()?;
            let attempt = json!({
                "job_id": job, "tool": row.get::<_,String>(1)?, "model": row.get::<_,String>(2)?,
                "created_at": row.get::<_,i64>(3)?, "outcome": outcome, "error": row.get::<_,Option<String>>(5)?,
                "job_status":row.get::<_,Option<String>>(7)?,
            });
            if &job == jid {
                item["job_status"] = attempt["job_status"].clone();
                item["outcome"] = attempt["outcome"].clone();
                item["distill_tool"] = attempt["tool"].clone();
                item["distill_model"] = attempt["model"].clone();
                item["analysis_targets"] = serde_json::from_str(&row.get::<_, String>(6)?)?;
            }
            attempts.push(attempt);
        }
        item["attempts"] = json!(attempts);
        if item.get("job_status").is_none() && d.status == DigestStatus::Distilling {
            item["job_status"] = json!(job_status(db, jid)?);
        }
    }
    if d.status == DigestStatus::Distilled && item["outcome"].is_null() {
        // v19 retained only the evidence available on each suggestion.
        let mut stmt = db.prepare(
            "SELECT DISTINCT p.id FROM insight_proposals p, json_each(p.evidence_json) e
            WHERE json_extract(e.value,'$.digest_id')=? LIMIT 64",
        )?;
        let ids = stmt
            .query_map([id], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        item["outcome"] = json!({"linked":ids});
    }
    Ok(item)
}

fn suggestion(db: &Connection, id: &str) -> Result<Value> {
    let p = store::get_proposal(db, id)?.context("suggestion missing")?;
    let mut item = serde_json::to_value(&p)?;
    item["review"] = json!(store::review_version(&p)?);
    for (i, e) in p.evidence.iter().enumerate() {
        item["evidence"][i]["session_name"] = json!(name(db, &e.thread_id)?);
        let verified: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM insight_digests d, json_tree(d.digest_json) j
            WHERE d.id=? AND d.thread_id=? AND j.key='excerpt' AND j.type='text' AND instr(j.value,?)>0)",
            params![e.digest_id,e.thread_id,e.excerpt],|r|r.get(0))?;
        item["evidence"][i]["quoted"] = json!(!e.excerpt.is_empty() && verified);
    }
    Ok(item)
}

fn job_status(db: &Connection, job_id: &str) -> Result<Option<String>> {
    Ok(db
        .query_row("SELECT status FROM jobs WHERE id=?", [job_id], |r| r.get(0))
        .optional()?)
}

fn change(db: &Connection, id: &str, index: usize, state: String) -> Result<Value> {
    let d = store::get_dispatch(db, id)?.context("edit record missing")?;
    let group = d.group_jobs.get(index).context("edit group missing")?;
    let mut view = serde_json::to_value(group)?;
    view["dispatch_id"] = json!(id);
    view["created_at"] = json!(d.created_at);
    view["state"] = json!(state);
    view["mode"] = json!(if group.is_git_repo {
        d.mode.as_str()
    } else {
        "workspace-edit"
    });
    view["permission"] = json!(d.permission);
    view["target"] = d.ai_target["target"].clone();
    view["job_status"] = json!(job_status(db, &group.job_id)?);
    let mut titles = Vec::new();
    let mut retry = Vec::new();
    for pid in &group.proposal_ids {
        if let Some(p) = store::get_proposal(db, pid)? {
            if p.status == ProposalStatus::AppliedInWorktree
                && p.apply_job_id.as_deref() == Some(&group.job_id)
            {
                view["ready_id"] = json!(p.id);
            }
            titles.push(p.title);
            if p.dispatch_id.as_deref() == Some(id) && p.status == ProposalStatus::ApplyFailed {
                retry.push(pid);
            }
            if p.dispatch_id.as_deref() == Some(id) && view["changed_files"].is_null() {
                view["changed_files"] = json!(p.changed_files);
            }
        }
    }
    view["titles"] = json!(titles);
    view["retry_ids"] = json!(retry);
    Ok(view)
}
