BEGIN IMMEDIATE;
-- Single-predecessor task chains. Retained across hot job archival so nested
-- chain provenance and downstream queries stay intact. Restore orphans all
-- unfinished jobs and cancels waiting links without replaying commands.
CREATE TABLE IF NOT EXISTS job_chains(
 job_id TEXT PRIMARY KEY,
 run_id TEXT NOT NULL,
 after_job_id TEXT NOT NULL,
 after_run_id TEXT NOT NULL,
 trigger_on TEXT NOT NULL CHECK(trigger_on IN ('completed','failed','terminal')),
 depth INTEGER NOT NULL CHECK(depth BETWEEN 1 AND 16),
 root_job_id TEXT NOT NULL,
 root_run_id TEXT NOT NULL,
 state TEXT NOT NULL CHECK(state IN ('waiting','satisfied','skipped','cancelled')),
 ready_at INTEGER,
 upstream_outcome TEXT,
 root_cause TEXT
);
CREATE INDEX IF NOT EXISTS job_chains_after ON job_chains(after_job_id,after_run_id,state);
CREATE INDEX IF NOT EXISTS job_chains_root ON job_chains(root_job_id,root_run_id);
CREATE INDEX IF NOT EXISTS job_chains_waiting ON job_chains(state) WHERE state='waiting';
PRAGMA user_version=21;
COMMIT;
