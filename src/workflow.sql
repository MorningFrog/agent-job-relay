BEGIN IMMEDIATE;
-- Multi-predecessor DAG dependencies and optional workflow groups. Retained
-- across hot job archival; backup restore fences waiting nodes and workflows.
CREATE TABLE IF NOT EXISTS workflows(
 id TEXT PRIMARY KEY,
 title TEXT,
 session_key TEXT,
 fail_fast INTEGER NOT NULL DEFAULT 0 CHECK(fail_fast IN (0,1)),
 notify TEXT NOT NULL CHECK(notify IN ('workflow','job','none')),
 status TEXT NOT NULL CHECK(status IN ('running','completed','failed','cancelled','mixed')),
 created INTEGER NOT NULL,
 updated INTEGER NOT NULL,
 ended INTEGER
);
CREATE TABLE IF NOT EXISTS workflow_nodes(
 job_id TEXT PRIMARY KEY,
 run_id TEXT NOT NULL,
 workflow_id TEXT REFERENCES workflows(id),
 node_key TEXT,
 join_mode TEXT NOT NULL CHECK(join_mode IN ('all','any')),
 depth INTEGER NOT NULL CHECK(depth BETWEEN 0 AND 16),
 state TEXT NOT NULL CHECK(state IN ('ready','waiting','satisfied','skipped','cancelled')),
 ready_at INTEGER,
 root_cause TEXT
);
CREATE INDEX IF NOT EXISTS workflow_nodes_wf ON workflow_nodes(workflow_id);
CREATE INDEX IF NOT EXISTS workflow_nodes_waiting ON workflow_nodes(state) WHERE state='waiting';
CREATE TABLE IF NOT EXISTS workflow_edges(
 job_id TEXT NOT NULL,
 after_job_id TEXT NOT NULL,
 after_run_id TEXT NOT NULL,
 trigger_on TEXT NOT NULL CHECK(trigger_on IN ('completed','failed','terminal')),
 state TEXT NOT NULL CHECK(state IN ('waiting','matched','mismatched')),
 outcome TEXT,
 PRIMARY KEY(job_id, after_job_id)
);
CREATE INDEX IF NOT EXISTS workflow_edges_after ON workflow_edges(after_job_id, after_run_id, state);
PRAGMA user_version=21;
COMMIT;
