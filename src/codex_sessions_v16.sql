BEGIN IMMEDIATE;
-- NULL marks a legacy submission without a trustworthy before-turn observation.
-- An empty string records a verified empty thread immediately before submission.
ALTER TABLE codex_resume_tasks ADD COLUMN previous_turn_id TEXT;

CREATE TABLE codex_messages(
 id TEXT PRIMARY KEY,
 fingerprint TEXT NOT NULL,
 account_id TEXT NOT NULL,
 cwd TEXT NOT NULL,
 goal INTEGER NOT NULL,
 title TEXT NOT NULL,
 image_count INTEGER NOT NULL,
 payload TEXT,
 status TEXT NOT NULL CHECK(status IN ('waiting','sending','sent','attention','cancelled')),
 thread_id TEXT,
 turn_id TEXT,
 detail TEXT NOT NULL DEFAULT '',
 created_at INTEGER NOT NULL,
 updated_at INTEGER NOT NULL
);
CREATE INDEX codex_messages_due ON codex_messages(status,account_id,created_at);
PRAGMA user_version=16;
COMMIT;
