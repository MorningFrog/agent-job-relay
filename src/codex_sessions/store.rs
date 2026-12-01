//! SQLite persistence for the Codex session registry, policies, quota snapshots
//! and the resume queue. Every function runs inside the caller's transaction.
use super::{QuotaView, SessionState};
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

pub const DEFAULT_AUTO_RESUME_KEY: &str = "default_auto_resume";
pub const FIRST_INSTALL_KEY: &str = "first_install_at";
pub const CONNECTION_KEY: &str = "runtime_connection";
pub const RESUME_CONCURRENCY_KEY: &str = "resume_concurrency";

#[derive(Clone, Debug)]
pub struct SessionRow {
    pub thread_id: String,
    pub session_id: String,
    pub name: String,
    pub cwd: String,
    pub originator: String,
    pub source: String,
    pub mode: String,
    pub state: String,
    pub state_basis: String,
    pub last_turn_id: Option<String>,
    pub last_turn_status: Option<String>,
    pub last_error_kind: Option<String>,
    pub goal_status: Option<String>,
    pub goal_updated_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug)]
pub struct TaskRow {
    pub id: String,
    pub thread_id: String,
    pub interruption_id: String,
    pub account_id: Option<String>,
    pub cwd: String,
    pub mode: String,
    pub status: String,
    pub interrupted_at: i64,
    pub earliest_resume_at: Option<i64>,
    pub attempts: i64,
    pub previous_turn_id: Option<String>,
    pub resume_turn_id: Option<String>,
    pub detail: String,
}

fn setting(db: &Connection, key: &str) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT value FROM codex_session_settings WHERE key=?1",
            [key],
            |r| r.get(0),
        )
        .optional()?)
}

fn put_setting(db: &Connection, key: &str, value: &str, now: i64) -> Result<()> {
    db.execute(
        "INSERT INTO codex_session_settings(key,value,updated) VALUES(?1,?2,?3)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated=excluded.updated",
        params![key, value, now],
    )?;
    Ok(())
}

/// Idempotent first-run initialization. The initial default is off and the
/// install time fences historical sessions out of automatic inheritance.
pub fn ensure_settings(db: &Connection, now: i64) -> Result<()> {
    if setting(db, FIRST_INSTALL_KEY)?.is_none() {
        put_setting(db, FIRST_INSTALL_KEY, &now.to_string(), now)?;
        put_setting(db, DEFAULT_AUTO_RESUME_KEY, "0", now)?;
        put_setting(db, RESUME_CONCURRENCY_KEY, "1", now)?;
        db.execute(
            "INSERT INTO codex_policy_history(at,default_auto_resume) VALUES(?1,0)",
            [now],
        )?;
    }
    Ok(())
}

pub fn default_auto_resume(db: &Connection) -> Result<bool> {
    Ok(setting(db, DEFAULT_AUTO_RESUME_KEY)?.as_deref() == Some("1"))
}

/// Changing the global default only affects sessions discovered afterwards.
pub fn set_default(db: &Connection, enabled: bool, now: i64) -> Result<()> {
    ensure_settings(db, now)?;
    put_setting(
        db,
        DEFAULT_AUTO_RESUME_KEY,
        if enabled { "1" } else { "0" },
        now,
    )?;
    db.execute(
        "INSERT INTO codex_policy_history(at,default_auto_resume) VALUES(?1,?2)",
        params![now, i64::from(enabled)],
    )?;
    Ok(())
}

pub fn resume_concurrency(db: &Connection) -> Result<i64> {
    Ok(setting(db, RESUME_CONCURRENCY_KEY)?
        .and_then(|v| v.parse().ok())
        .unwrap_or(1)
        .clamp(1, 8))
}

pub fn set_resume_concurrency(db: &Connection, value: i64, now: i64) -> Result<()> {
    ensure_settings(db, now)?;
    put_setting(
        db,
        RESUME_CONCURRENCY_KEY,
        &value.clamp(1, 8).to_string(),
        now,
    )
}

/// Initial policy for a newly discovered session: the recorded default at its
/// trusted creation time. Pre-install history and unknown creation times stay off.
fn initial_policy(db: &Connection, created_at: i64) -> Result<(bool, &'static str)> {
    let first_install: i64 = setting(db, FIRST_INSTALL_KEY)?
        .and_then(|v| v.parse().ok())
        .unwrap_or(i64::MAX);
    if created_at <= 0 || created_at < first_install {
        return Ok((false, "historical_default"));
    }
    let at_creation: Option<i64> = db
        .query_row(
            "SELECT default_auto_resume FROM codex_policy_history
             WHERE at<=?1 ORDER BY at DESC, sequence DESC LIMIT 1",
            [created_at],
            |r| r.get(0),
        )
        .optional()?;
    match at_creation {
        Some(v) => Ok((v != 0, "inherited")),
        None => Ok((false, "historical_default")),
    }
}

/// Insert or refresh a session. Existing per-session policy is never rewritten
/// by discovery or by global default changes. Returns the effective policy.
pub fn upsert(db: &Connection, row: &SessionRow, now: i64) -> Result<bool> {
    ensure_settings(db, now)?;
    let existing: Option<(i64, String)> = db
        .query_row(
            "SELECT auto_resume,policy_source FROM codex_sessions WHERE thread_id=?1",
            [&row.thread_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (enabled, source) = match existing {
        Some((enabled, source)) => (enabled != 0, source),
        None => {
            let (enabled, source) = initial_policy(db, row.created_at)?;
            (enabled, source.to_owned())
        }
    };
    db.execute(
        "INSERT INTO codex_sessions(thread_id,session_id,name,cwd,originator,source,mode,state,state_basis,
            last_turn_id,last_turn_status,last_error_kind,goal_status,goal_updated_at,created_at,updated_at,
            discovered_at,auto_resume,policy_source)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)
         ON CONFLICT(thread_id) DO UPDATE SET
            session_id=excluded.session_id,name=excluded.name,cwd=excluded.cwd,
            originator=excluded.originator,source=excluded.source,mode=excluded.mode,
            state=excluded.state,state_basis=excluded.state_basis,last_turn_id=excluded.last_turn_id,
            last_turn_status=excluded.last_turn_status,last_error_kind=excluded.last_error_kind,
            goal_status=excluded.goal_status,goal_updated_at=excluded.goal_updated_at,
            updated_at=excluded.updated_at",
        params![
            row.thread_id, row.session_id, row.name, row.cwd, row.originator, row.source,
            row.mode, row.state, row.state_basis, row.last_turn_id, row.last_turn_status,
            row.last_error_kind, row.goal_status, row.goal_updated_at, row.created_at,
            row.updated_at, now, i64::from(enabled), source
        ],
    )?;
    if row.state != SessionState::UsageLimited.as_str() {
        cancel_waiting(
            db,
            &row.thread_id,
            now,
            "session left the usage-limited state",
        )?;
    }
    Ok(enabled)
}

pub fn set_policy(db: &Connection, thread_id: &str, enabled: bool, now: i64) -> Result<()> {
    let changed = db.execute(
        "UPDATE codex_sessions SET auto_resume=?2, policy_source='manual' WHERE thread_id=?1",
        params![thread_id, i64::from(enabled)],
    )?;
    ensure!(changed == 1, "unknown Codex session");
    if !enabled {
        // Unsubmitted work is revoked immediately; a submitted turn is never interrupted.
        cancel_waiting(db, thread_id, now, "auto resume disabled by user")?;
    }
    Ok(())
}

pub fn bulk_policy(
    db: &Connection,
    thread_ids: &[String],
    enabled: bool,
    now: i64,
) -> Result<usize> {
    ensure!(
        !thread_ids.is_empty() && thread_ids.len() <= 64,
        "select between 1 and 64 sessions"
    );
    let mut updated = 0;
    for id in thread_ids {
        set_policy(db, id, enabled, now)?;
        updated += 1;
    }
    Ok(updated)
}

pub fn cancel_waiting(db: &Connection, thread_id: &str, now: i64, reason: &str) -> Result<usize> {
    Ok(db.execute(
        "UPDATE codex_resume_tasks SET status='cancelled', updated_at=?2, detail=?3
         WHERE thread_id=?1 AND status='waiting'",
        params![thread_id, now, reason],
    )?)
}

/// Identity and scheduling inputs of one usage interruption.
pub struct NewTask<'a> {
    pub thread_id: &'a str,
    pub interruption_id: &'a str,
    pub mode: &'a str,
    pub account_id: Option<&'a str>,
    pub cwd: &'a str,
    pub interrupted_at: i64,
    pub earliest_resume_at: Option<i64>,
}

/// One active resume task per interruption. Re-detecting the same interruption
/// never duplicates; a newer interruption supersedes still-waiting older ones.
pub fn enqueue(db: &Connection, input: NewTask<'_>, now: i64) -> Result<Option<String>> {
    let NewTask {
        thread_id,
        interruption_id,
        mode,
        account_id,
        cwd,
        interrupted_at,
        earliest_resume_at,
    } = input;
    let eligible: Option<(i64, String)> = db
        .query_row(
            "SELECT auto_resume,state FROM codex_sessions WHERE thread_id=?1",
            [thread_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((enabled, state)) = eligible else {
        return Ok(None);
    };
    if enabled == 0 || state != SessionState::UsageLimited.as_str() {
        return Ok(None);
    }
    // Activating a usage-limited Goal can leave its old quota-failed turn
    // visible until the owner starts work. Never enqueue that same turn again.
    if mode == "goal" && let Some((_, turn)) = interruption_id.rsplit_once(":turn:")
        && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM codex_resume_tasks WHERE thread_id=? AND mode='goal'
             AND ((previous_turn_id=? AND status IN ('submitting','verifying','attention','succeeded'))
             OR (previous_turn_id IS NULL AND status IN ('submitting','verifying','attention'))))",
            params![thread_id,turn], |r| r.get::<_,bool>(0))? {
        return Ok(None);
    }
    db.execute(
        "UPDATE codex_resume_tasks SET status='superseded', updated_at=?2,
            detail='superseded by a newer interruption'
         WHERE thread_id=?1 AND status='waiting' AND interruption_id!=?3",
        params![thread_id, now, interruption_id],
    )?;
    let id = crate::core::id();
    // Re-enabling a policy re-arms only an unsubmitted policy cancellation
    // for this same interruption. Keep manual cancellations and uncertain sends.
    let admitted = db.query_row(
        "INSERT INTO codex_resume_tasks(id,thread_id,interruption_id,account_id,cwd,mode,status,
            interrupted_at,earliest_resume_at,enqueued_at,updated_at)
         VALUES(?1,?2,?3,?4,?5,?6,'waiting',?7,?8,?9,?9)
         ON CONFLICT(interruption_id) DO UPDATE SET
           status='waiting', updated_at=excluded.updated_at, detail='policy re-enabled'
         WHERE codex_resume_tasks.status='cancelled' AND codex_resume_tasks.detail IN
           ('auto resume disabled by user','auto resume disabled before submission','policy revoked before activating loaded Goal')
         RETURNING id",
        params![
            id,
            thread_id,
            interruption_id,
            account_id,
            cwd,
            mode,
            interrupted_at,
            earliest_resume_at,
            now
        ],
        |row| row.get(0),
    ).optional()?;
    Ok(admitted)
}

fn read_task(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskRow> {
    Ok(TaskRow {
        id: row.get(0)?,
        thread_id: row.get(1)?,
        interruption_id: row.get(2)?,
        account_id: row.get(3)?,
        cwd: row.get(4)?,
        mode: row.get(5)?,
        status: row.get(6)?,
        interrupted_at: row.get(7)?,
        earliest_resume_at: row.get(8)?,
        attempts: row.get(9)?,
        resume_turn_id: row.get(10)?,
        detail: row.get(11)?,
        previous_turn_id: row.get(12)?,
    })
}

const TASK_COLUMNS: &str = "id,thread_id,interruption_id,account_id,cwd,mode,status,interrupted_at,earliest_resume_at,attempts,resume_turn_id,detail,previous_turn_id";

/// The initial reset is an estimate. Once ordinary usage is available, only
/// an actual preflight retry delay can defer work for the matching account.
pub fn due(db: &Connection, now: i64, account: &str, limit: u32) -> Result<Vec<TaskRow>> {
    let mut stmt = db.prepare(&format!(
        "SELECT {TASK_COLUMNS} FROM codex_resume_tasks
         WHERE status='waiting' AND (account_id=?3 OR account_id IS NULL)
           AND (attempts=0 OR earliest_resume_at IS NULL OR earliest_resume_at<=?1)
         ORDER BY interrupted_at ASC LIMIT ?2"
    ))?;
    let rows = stmt
        .query_map(params![now, limit, account], read_task)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn task(db: &Connection, task_id: &str) -> Result<Option<TaskRow>> {
    Ok(db
        .query_row(
            &format!("SELECT {TASK_COLUMNS} FROM codex_resume_tasks WHERE id=?1"),
            [task_id],
            read_task,
        )
        .optional()?)
}

pub fn latest_task(db: &Connection, thread_id: &str) -> Result<Option<TaskRow>> {
    Ok(db
        .query_row(
            &format!(
                "SELECT {TASK_COLUMNS} FROM codex_resume_tasks WHERE thread_id=?1
                 ORDER BY enqueued_at DESC, rowid DESC LIMIT 1"
            ),
            [thread_id],
            read_task,
        )
        .optional()?)
}

pub fn inflight(db: &Connection, account_id: Option<&str>) -> Result<i64> {
    Ok(db.query_row(
        "SELECT count(*) FROM codex_resume_tasks
         WHERE status IN ('submitting','verifying') AND account_id IS ?1",
        [account_id],
        |r| r.get(0),
    )?)
}

/// Revision-fenced transition; an unexpected current status never mutates.
pub fn transition(
    db: &Connection,
    task_id: &str,
    expected: &[&str],
    to: &str,
    detail: &str,
    resume_turn_id: Option<&str>,
    now: i64,
) -> Result<bool> {
    let current: Option<String> = db
        .query_row(
            "SELECT status FROM codex_resume_tasks WHERE id=?1",
            [task_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(current) = current else {
        return Ok(false);
    };
    if !expected.contains(&current.as_str()) {
        return Ok(false);
    }
    let changed = db.execute(
        "UPDATE codex_resume_tasks SET status=?2, detail=?3, updated_at=?4,
            resume_turn_id=CASE WHEN ?2='waiting' THEN NULL ELSE COALESCE(?5,resume_turn_id) END,
            attempts=attempts+CASE WHEN ?2='submitting' THEN 1 ELSE 0 END
         WHERE id=?1 AND status=?6",
        params![task_id, to, detail, now, resume_turn_id, current],
    )?;
    Ok(changed == 1)
}

pub fn attempt(
    db: &Connection,
    task_id: &str,
    action: &str,
    outcome: &str,
    evidence: &str,
    now: i64,
) -> Result<()> {
    db.execute(
        "INSERT INTO codex_resume_attempts(task_id,at,action,outcome,evidence) VALUES(?1,?2,?3,?4,?5)",
        params![task_id, now, action, outcome, evidence],
    )?;
    Ok(())
}

/// After a restart, submitted-but-unacknowledged work is reconciled from events
/// and history; it is never blindly resubmitted.
pub fn reconcile_boot(db: &Connection, now: i64) -> Result<usize> {
    Ok(db.execute(
        "UPDATE codex_resume_tasks SET status='verifying', updated_at=?1,
            detail='reconciling after restart; the original request is not replayed'
         WHERE status='submitting'",
        [now],
    )?)
}

pub fn save_quota(
    db: &Connection,
    view: &QuotaView,
    status: &str,
    detail: &str,
    now: i64,
) -> Result<()> {
    db.execute(
        "INSERT INTO codex_quota(id,account_id,fetched_at,snapshot,ordinary_usage_allowed,earliest_reset_at,query_status,detail)
         VALUES(1,?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(id) DO UPDATE SET account_id=excluded.account_id,fetched_at=excluded.fetched_at,
            snapshot=excluded.snapshot,ordinary_usage_allowed=excluded.ordinary_usage_allowed,
            earliest_reset_at=excluded.earliest_reset_at,query_status=excluded.query_status,detail=excluded.detail",
        params![
            view.account_id, now, serde_json::to_string(view)?,
            view.ordinary_usage_allowed.map(i64::from), view.earliest_reset_at, status, detail
        ],
    )?;
    Ok(())
}

pub fn quota(db: &Connection) -> Result<Option<Value>> {
    Ok(db
        .query_row(
            "SELECT account_id,fetched_at,snapshot,ordinary_usage_allowed,earliest_reset_at,query_status,detail FROM codex_quota WHERE id=1",
            [],
            |r| {
                let snapshot: String = r.get(2)?;
                Ok(json!({
                    "account_id": r.get::<_,Option<String>>(0)?,
                    "fetched_at": r.get::<_,i64>(1)?,
                    "snapshot": serde_json::from_str::<Value>(&snapshot).unwrap_or(Value::Null),
                    "ordinary_usage_allowed": r.get::<_,Option<i64>>(3)?.map(|v| v!=0),
                    "earliest_reset_at": r.get::<_,Option<i64>>(4)?,
                    "query_status": r.get::<_,String>(5)?,
                    "detail": r.get::<_,String>(6)?,
                }))
            },
        )
        .optional()?)
}

pub fn set_connection(db: &Connection, state: &str, detail: &str, now: i64) -> Result<()> {
    put_setting(
        db,
        CONNECTION_KEY,
        &json!({"state":state,"detail":detail,"at":now}).to_string(),
        now,
    )
}

pub fn settings_view(db: &Connection) -> Result<Value> {
    ensure_settings(db, crate::core::now())?;
    let connection = setting(db, CONNECTION_KEY)?
        .and_then(|v| serde_json::from_str::<Value>(&v).ok())
        .unwrap_or(json!({"state":"unknown"}));
    Ok(json!({
        "default_auto_resume": default_auto_resume(db)?,
        "resume_concurrency": resume_concurrency(db)?,
        "first_install_at": setting(db, FIRST_INSTALL_KEY)?.and_then(|v| v.parse::<i64>().ok()),
        "runtime_connection": connection,
    }))
}

fn session_json(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "thread_id": row.get::<_,String>(0)?,
        "session_id": row.get::<_,String>(1)?,
        "name": row.get::<_,String>(2)?,
        "cwd": row.get::<_,String>(3)?,
        "originator": row.get::<_,String>(4)?,
        "source": row.get::<_,String>(5)?,
        "mode": row.get::<_,String>(6)?,
        "state": row.get::<_,String>(7)?,
        "state_basis": row.get::<_,String>(8)?,
        "last_turn_id": row.get::<_,Option<String>>(9)?,
        "last_turn_status": row.get::<_,Option<String>>(10)?,
        "last_error_kind": row.get::<_,Option<String>>(11)?,
        "goal_status": row.get::<_,Option<String>>(12)?,
        "goal_updated_at": row.get::<_,Option<i64>>(13)?,
        "created_at": row.get::<_,i64>(14)?,
        "updated_at": row.get::<_,i64>(15)?,
        "discovered_at": row.get::<_,i64>(16)?,
        "auto_resume": row.get::<_,i64>(17)? != 0,
        "policy_source": row.get::<_,String>(18)?,
    }))
}

const SESSION_COLUMNS: &str = "thread_id,session_id,name,cwd,originator,source,mode,state,state_basis,last_turn_id,last_turn_status,last_error_kind,goal_status,goal_updated_at,created_at,updated_at,discovered_at,auto_resume,policy_source";

pub fn list(
    db: &Connection,
    state: Option<&str>,
    source: Option<&str>,
    workspace: Option<&str>,
    mode: Option<&str>,
    limit: u32,
) -> Result<Vec<Value>> {
    let mut stmt = db.prepare(&format!(
        "SELECT {SESSION_COLUMNS} FROM codex_sessions
         WHERE (?1 IS NULL OR state=?1) AND (?2 IS NULL OR source=?2 OR originator=?2)
           AND (?3 IS NULL OR cwd=?3) AND (?4 IS NULL OR mode=?4)
         ORDER BY updated_at DESC LIMIT ?5"
    ))?;
    let rows = stmt
        .query_map(
            params![state, source, workspace, mode, limit.clamp(1, 500)],
            session_json,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut out = Vec::with_capacity(rows.len());
    for mut row in rows {
        let thread_id = row["thread_id"].as_str().unwrap_or("").to_owned();
        if let Some(task) = latest_task(db, &thread_id)? {
            row["resume"] = task_json(&task);
        }
        out.push(row);
    }
    Ok(out)
}

fn task_json(task: &TaskRow) -> Value {
    json!({
        "id": task.id, "thread_id": task.thread_id, "interruption_id": task.interruption_id,
        "account_id": task.account_id, "mode": task.mode, "status": task.status,
        "interrupted_at": task.interrupted_at, "earliest_resume_at": task.earliest_resume_at,
        "attempts": task.attempts, "resume_turn_id": task.resume_turn_id, "detail": task.detail,
    })
}

pub fn detail(db: &Connection, thread_id: &str) -> Result<Option<Value>> {
    let session = db
        .query_row(
            &format!("SELECT {SESSION_COLUMNS} FROM codex_sessions WHERE thread_id=?1"),
            [thread_id],
            session_json,
        )
        .optional()?;
    let Some(mut session) = session else {
        return Ok(None);
    };
    if let Some(task) = latest_task(db, thread_id)? {
        let mut stmt = db.prepare(
            "SELECT at,action,outcome,evidence FROM codex_resume_attempts WHERE task_id=?1
             ORDER BY sequence DESC LIMIT 16",
        )?;
        let attempts = stmt
            .query_map([&task.id], |r| {
                Ok(json!({"at":r.get::<_,i64>(0)?,"action":r.get::<_,String>(1)?,"outcome":r.get::<_,String>(2)?,"evidence":r.get::<_,String>(3)?}))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        session["resume"] = task_json(&task);
        session["resume_attempts"] = json!(attempts);
    }
    Ok(Some(session))
}

pub fn verifying(db: &Connection) -> Result<Vec<TaskRow>> {
    let mut stmt = db.prepare(&format!(
        "SELECT {TASK_COLUMNS} FROM codex_resume_tasks WHERE status='verifying' ORDER BY updated_at ASC LIMIT 32"
    ))?;
    let rows = stmt
        .query_map([], read_task)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn session_policy(db: &Connection, thread_id: &str) -> Result<Option<bool>> {
    Ok(db
        .query_row(
            "SELECT auto_resume FROM codex_sessions WHERE thread_id=?1",
            [thread_id],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .map(|v| v != 0))
}

pub fn thread_inflight(db: &Connection, thread_id: &str) -> Result<i64> {
    Ok(db.query_row(
        "SELECT count(*) FROM codex_resume_tasks WHERE thread_id=?1 AND status IN ('submitting','verifying')",
        [thread_id],
        |r| r.get(0),
    )?)
}

/// Explicit user retry of a task left in `attention` after an unknown or
/// unverified outcome. Never automatic.
pub fn retry_attention(db: &Connection, thread_id: &str, now: i64) -> Result<bool> {
    let Some(task) = latest_task(db, thread_id)? else {
        return Ok(false);
    };
    transition(
        db,
        &task.id,
        &["attention"],
        "waiting",
        "explicit user retry",
        None,
        now,
    )
}

pub fn delete_session(db: &Connection, thread_id: &str, now: i64) -> Result<()> {
    cancel_waiting(db, thread_id, now, "session deleted or archived")?;
    db.execute(
        "UPDATE codex_resume_tasks SET status='failed', updated_at=?2, detail='session deleted or archived'
         WHERE thread_id=?1 AND status IN ('submitting','verifying')",
        params![thread_id, now],
    )?;
    db.execute("DELETE FROM codex_sessions WHERE thread_id=?1", [thread_id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../schema.sql")).unwrap();
        db.execute_batch(include_str!("../delivery.sql")).unwrap();
        db.execute_batch(concat!(
            include_str!("../codex_sessions.sql"),
            include_str!("../codex_sessions_v16.sql")
        ))
        .unwrap();
        db
    }

    fn row(thread: &str, created: i64, state: &str) -> SessionRow {
        SessionRow {
            thread_id: thread.into(),
            session_id: "s".into(),
            name: "n".into(),
            cwd: "/w".into(),
            originator: "Codex Desktop".into(),
            source: "vscode".into(),
            mode: "normal".into(),
            state: state.into(),
            state_basis: "b".into(),
            last_turn_id: Some("turn1".into()),
            last_turn_status: Some("failed".into()),
            last_error_kind: Some("usageLimitExceeded".into()),
            goal_status: None,
            goal_updated_at: None,
            created_at: created,
            updated_at: created + 10,
        }
    }

    #[test]
    fn new_sessions_inherit_the_current_default_and_keep_their_own_policy() {
        let db = test_db();
        ensure_settings(&db, 1000).unwrap();
        assert!(!upsert(&db, &row("old", 1001, "running"), 1001).unwrap());
        set_default(&db, true, 1002).unwrap();
        assert!(upsert(&db, &row("new", 1003, "running"), 1003).unwrap());
        // Global change never touches existing sessions, whatever their state.
        set_default(&db, false, 1004).unwrap();
        let persisted: i64 = db
            .query_row(
                "SELECT auto_resume FROM codex_sessions WHERE thread_id='new'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(persisted, 1);
        // Re-discovery preserves the manual/inherited choice.
        assert!(upsert(&db, &row("new", 1003, "usage_limited"), 1005).unwrap());
        set_policy(&db, "new", false, 1006).unwrap();
        set_default(&db, true, 1007).unwrap();
        assert!(!upsert(&db, &row("new", 1003, "usage_limited"), 1008).unwrap());
    }

    #[test]
    fn historical_and_offline_created_sessions_use_recorded_history() {
        let db = test_db();
        ensure_settings(&db, 1000).unwrap();
        // Pre-install history stays off even when the default is on.
        set_default(&db, true, 1001).unwrap();
        assert!(!upsert(&db, &row("historic", 500, "usage_limited"), 1002).unwrap());
        assert!(!upsert(&db, &row("unknown-time", 0, "usage_limited"), 1002).unwrap());
        // Created while the service was offline: the default at creation time wins.
        set_default(&db, false, 2000).unwrap();
        assert!(upsert(&db, &row("offline", 1500, "usage_limited"), 2001).unwrap());
        assert!(!upsert(&db, &row("offline2", 2001, "usage_limited"), 2002).unwrap());
    }

    #[test]
    fn disabling_revokes_waiting_work_but_never_submitted_turns() {
        let db = test_db();
        ensure_settings(&db, 1000).unwrap();
        set_default(&db, true, 1000).unwrap();
        upsert(&db, &row("t", 1001, "usage_limited"), 1001).unwrap();
        let task_id = enqueue(
            &db,
            NewTask {
                thread_id: "t",
                interruption_id: "t:turn:1",
                mode: "normal",
                account_id: Some("a"),
                cwd: "/w",
                interrupted_at: 1001,
                earliest_resume_at: None,
            },
            1001,
        )
        .unwrap()
        .unwrap();
        transition(
            &db,
            &task_id,
            &["waiting"],
            "submitting",
            "sent",
            None,
            1002,
        )
        .unwrap();
        set_policy(&db, "t", false, 1003).unwrap();
        assert_eq!(task(&db, &task_id).unwrap().unwrap().status, "submitting");
        // A second waiting task for the same thread is cancelled.
        upsert(&db, &row("t", 1001, "usage_limited"), 1004).unwrap();
        set_policy(&db, "t", true, 1004).unwrap();
        let waiting = enqueue(
            &db,
            NewTask {
                thread_id: "t",
                interruption_id: "t:turn:2",
                mode: "normal",
                account_id: Some("a"),
                cwd: "/w",
                interrupted_at: 1004,
                earliest_resume_at: None,
            },
            1004,
        )
        .unwrap()
        .unwrap();
        set_policy(&db, "t", false, 1005).unwrap();
        assert_eq!(task(&db, &waiting).unwrap().unwrap().status, "cancelled");
        set_policy(&db, "t", true, 1006).unwrap();
        let again = enqueue(
            &db,
            NewTask {
                thread_id: "t",
                interruption_id: "t:turn:2",
                mode: "normal",
                account_id: Some("a"),
                cwd: "/w",
                interrupted_at: 1004,
                earliest_resume_at: None,
            },
            1006,
        )
        .unwrap();
        assert_eq!(again.as_deref(), Some(waiting.as_str()));
        assert_eq!(task(&db, &waiting).unwrap().unwrap().status, "waiting");
    }

    #[test]
    fn one_interruption_has_one_task_and_newer_interruptions_supersede() {
        let db = test_db();
        ensure_settings(&db, 1000).unwrap();
        set_default(&db, true, 1000).unwrap();
        upsert(&db, &row("t", 1001, "usage_limited"), 1001).unwrap();
        let first = enqueue(
            &db,
            NewTask {
                thread_id: "t",
                interruption_id: "t:turn:1",
                mode: "normal",
                account_id: Some("a"),
                cwd: "/w",
                interrupted_at: 1001,
                earliest_resume_at: None,
            },
            1001,
        )
        .unwrap();
        assert!(first.is_some());
        assert!(
            enqueue(
                &db,
                NewTask {
                    thread_id: "t",
                    interruption_id: "t:turn:1",
                    mode: "normal",
                    account_id: Some("a"),
                    cwd: "/w",
                    interrupted_at: 1001,
                    earliest_resume_at: None,
                },
                1002,
            )
            .unwrap()
            .is_none()
        );
        let second = enqueue(
            &db,
            NewTask {
                thread_id: "t",
                interruption_id: "t:turn:2",
                mode: "normal",
                account_id: Some("a"),
                cwd: "/w",
                interrupted_at: 1003,
                earliest_resume_at: None,
            },
            1003,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            task(&db, &first.unwrap()).unwrap().unwrap().status,
            "superseded"
        );
        assert_eq!(task(&db, &second).unwrap().unwrap().status, "waiting");
        // Disabled sessions never enqueue.
        set_policy(&db, "t", false, 1004).unwrap();
        assert!(
            enqueue(
                &db,
                NewTask {
                    thread_id: "t",
                    interruption_id: "t:turn:3",
                    mode: "normal",
                    account_id: Some("a"),
                    cwd: "/w",
                    interrupted_at: 1004,
                    earliest_resume_at: None,
                },
                1004,
            )
            .unwrap()
            .is_none()
        );
    }

    #[test]
    fn leaving_usage_limited_cancels_pending_scheduling() {
        let db = test_db();
        ensure_settings(&db, 1000).unwrap();
        set_default(&db, true, 1000).unwrap();
        upsert(&db, &row("t", 1001, "usage_limited"), 1001).unwrap();
        let task_id = enqueue(
            &db,
            NewTask {
                thread_id: "t",
                interruption_id: "t:turn:1",
                mode: "normal",
                account_id: Some("a"),
                cwd: "/w",
                interrupted_at: 1001,
                earliest_resume_at: None,
            },
            1001,
        )
        .unwrap()
        .unwrap();
        // The user manually resumed: discovery now sees a running turn.
        upsert(&db, &row("t", 1001, "running"), 1002).unwrap();
        assert_eq!(task(&db, &task_id).unwrap().unwrap().status, "cancelled");
    }

    #[test]
    fn bulk_policy_and_due_ordering_are_fair_and_bounded() {
        let db = test_db();
        ensure_settings(&db, 1000).unwrap();
        set_default(&db, true, 1000).unwrap();
        for (i, thread) in ["a", "b", "c"].iter().enumerate() {
            upsert(&db, &row(thread, 1001, "usage_limited"), 1001).unwrap();
            enqueue(
                &db,
                NewTask {
                    thread_id: thread,
                    interruption_id: &format!("{thread}:turn:1"),
                    mode: "normal",
                    account_id: Some("acct"),
                    cwd: "/w",
                    interrupted_at: 1001 + i as i64,
                    earliest_resume_at: Some(2000),
                },
                1001,
            )
            .unwrap();
        }
        assert!(due(&db, 1999, "other", 10).unwrap().is_empty());
        let ready = due(&db, 2000, "acct", 10).unwrap();
        assert_eq!(ready.len(), 3);
        assert_eq!(ready[0].thread_id, "a");
        assert_eq!(
            bulk_policy(&db, &["a".into(), "b".into()], false, 2001).unwrap(),
            2
        );
        assert_eq!(due(&db, 2000, "acct", 10).unwrap().len(), 1);
        assert!(bulk_policy(&db, &[], true, 2001).is_err());
    }

    #[test]
    fn user_choices_survive_a_restart_and_unknown_submission_is_reconciled() {
        let dir =
            tempfile::tempdir_in(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".tmp"))
                .unwrap_or_else(|_| tempfile::tempdir().unwrap());
        let path = dir.path().join("state.sqlite");
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(include_str!("../schema.sql")).unwrap();
            db.execute_batch(include_str!("../delivery.sql")).unwrap();
            db.execute_batch(concat!(
                include_str!("../codex_sessions.sql"),
                include_str!("../codex_sessions_v16.sql")
            ))
            .unwrap();
            ensure_settings(&db, 1000).unwrap();
            set_default(&db, true, 1000).unwrap();
            upsert(&db, &row("t", 1001, "usage_limited"), 1001).unwrap();
            set_policy(&db, "t", false, 1002).unwrap();
            let task = enqueue(
                &db,
                NewTask {
                    thread_id: "t",
                    interruption_id: "t:turn:1",
                    mode: "normal",
                    account_id: Some("a"),
                    cwd: "/w",
                    interrupted_at: 1001,
                    earliest_resume_at: None,
                },
                1001,
            );
            assert!(task.unwrap().is_none());
            set_policy(&db, "t", true, 1003).unwrap();
            let task = enqueue(
                &db,
                NewTask {
                    thread_id: "t",
                    interruption_id: "t:turn:1",
                    mode: "normal",
                    account_id: Some("a"),
                    cwd: "/w",
                    interrupted_at: 1001,
                    earliest_resume_at: None,
                },
                1003,
            )
            .unwrap()
            .unwrap();
            transition(&db, &task, &["waiting"], "submitting", "sent", None, 1004).unwrap();
        }
        let db = Connection::open(&path).unwrap();
        assert_eq!(
            db.query_row(
                "SELECT auto_resume FROM codex_sessions WHERE thread_id='t'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
        assert_eq!(reconcile_boot(&db, 2000).unwrap(), 1);
        let reconciled = latest_task(&db, "t").unwrap().unwrap();
        assert_eq!(reconciled.status, "verifying");
        assert!(reconciled.detail.contains("not replayed"));
    }
}
