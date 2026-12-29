BEGIN IMMEDIATE;
-- One row per admitted analysis, independent of later edits to directories
-- and of the limited number of excerpts retained on each suggestion.
CREATE TABLE IF NOT EXISTS insight_analyses (
    job_id TEXT PRIMARY KEY,
    digest_id TEXT NOT NULL REFERENCES insight_digests(id),
    targets_json TEXT NOT NULL,
    tool TEXT NOT NULL,
    model TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    outcome_json TEXT,
    error TEXT
);
CREATE INDEX IF NOT EXISTS insight_analyses_digest ON insight_analyses(digest_id, created_at DESC);
-- Each rule consumes its own activity. Reading a summary manually never
-- resets a rule and a background check never consumes a manual summary.
CREATE TABLE IF NOT EXISTS insight_rule_progress (
    policy_id TEXT NOT NULL REFERENCES insight_policies(id) ON DELETE CASCADE,
    thread_id TEXT NOT NULL,
    watermark_json TEXT NOT NULL,
    PRIMARY KEY(policy_id,thread_id)
);
CREATE TABLE IF NOT EXISTS insight_rule_settings (
    policy_id TEXT PRIMARY KEY REFERENCES insight_policies(id) ON DELETE CASCADE,
    include_project INTEGER NOT NULL,
    eligible_from INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS insight_dispatches_status ON insight_dispatches(status,created_at);
PRAGMA user_version=20;
COMMIT;
