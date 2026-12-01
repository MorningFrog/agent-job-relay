BEGIN IMMEDIATE;
CREATE TABLE codex_sessions(
 thread_id TEXT PRIMARY KEY,
 session_id TEXT NOT NULL DEFAULT '',
 name TEXT NOT NULL DEFAULT '',
 cwd TEXT NOT NULL DEFAULT '',
 originator TEXT NOT NULL DEFAULT '',
 source TEXT NOT NULL DEFAULT '',
 mode TEXT NOT NULL CHECK(mode IN ('normal','goal')),
 state TEXT NOT NULL,
 state_basis TEXT NOT NULL DEFAULT '',
 last_turn_id TEXT,
 last_turn_status TEXT,
 last_error_kind TEXT,
 goal_status TEXT,
 goal_updated_at INTEGER,
 created_at INTEGER NOT NULL DEFAULT 0,
 updated_at INTEGER NOT NULL DEFAULT 0,
 discovered_at INTEGER NOT NULL,
 auto_resume INTEGER NOT NULL DEFAULT 0,
 policy_source TEXT NOT NULL DEFAULT 'historical_default',
 connection_state TEXT NOT NULL DEFAULT 'unknown'
);
CREATE INDEX codex_sessions_state ON codex_sessions(state);
CREATE TABLE codex_session_settings(
 key TEXT PRIMARY KEY, value TEXT NOT NULL, updated INTEGER NOT NULL
);
CREATE TABLE codex_policy_history(
 sequence INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, default_auto_resume INTEGER NOT NULL
);
CREATE TABLE codex_quota(
 id INTEGER PRIMARY KEY CHECK(id=1),
 account_id TEXT, fetched_at INTEGER NOT NULL, snapshot TEXT NOT NULL,
 ordinary_usage_allowed INTEGER, earliest_reset_at INTEGER,
 query_status TEXT NOT NULL, detail TEXT NOT NULL DEFAULT ''
);
CREATE TABLE codex_resume_tasks(
 id TEXT PRIMARY KEY,
 thread_id TEXT NOT NULL REFERENCES codex_sessions(thread_id),
 interruption_id TEXT NOT NULL UNIQUE,
 account_id TEXT,
 cwd TEXT NOT NULL DEFAULT '',
 mode TEXT NOT NULL,
 status TEXT NOT NULL CHECK(status IN ('waiting','submitting','verifying','succeeded','failed','cancelled','superseded','attention')),
 interrupted_at INTEGER NOT NULL,
 earliest_resume_at INTEGER,
 enqueued_at INTEGER NOT NULL,
 updated_at INTEGER NOT NULL,
 attempts INTEGER NOT NULL DEFAULT 0,
 resume_turn_id TEXT,
 detail TEXT NOT NULL DEFAULT ''
);
CREATE INDEX codex_resume_due ON codex_resume_tasks(status,earliest_resume_at);
CREATE TABLE codex_resume_attempts(
 sequence INTEGER PRIMARY KEY AUTOINCREMENT,
 task_id TEXT NOT NULL REFERENCES codex_resume_tasks(id),
 at INTEGER NOT NULL, action TEXT NOT NULL, outcome TEXT NOT NULL, evidence TEXT NOT NULL DEFAULT ''
);
PRAGMA user_version=15;
COMMIT;