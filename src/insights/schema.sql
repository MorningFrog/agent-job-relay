BEGIN IMMEDIATE;
CREATE TABLE IF NOT EXISTS insight_targets (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK(kind IN ('skill_root', 'doc_root', 'project')),
    name TEXT NOT NULL,
    root_path TEXT NOT NULL UNIQUE,
    is_git_repo INTEGER NOT NULL DEFAULT 0,
    auto_discovered INTEGER NOT NULL DEFAULT 0,
    include_globs_json TEXT NOT NULL DEFAULT '[]',
    enabled INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS insight_targets_kind_enabled
    ON insight_targets(kind, enabled, updated_at DESC);

CREATE TABLE IF NOT EXISTS insight_policies (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 0,
    scope_mode TEXT NOT NULL DEFAULT 'global' CHECK(scope_mode IN ('global', 'allowlist', 'denylist')),
    scope_paths_json TEXT NOT NULL DEFAULT '[]',
    target_ids_json TEXT NOT NULL DEFAULT '[]',
    triggers_json TEXT NOT NULL,
    action_mode TEXT NOT NULL DEFAULT 'digest_only' CHECK(action_mode IN ('digest_only', 'auto_distill')),
    distill_target_json TEXT,
    policy_authorized_at INTEGER,
    cooldown_sec INTEGER NOT NULL DEFAULT 3600,
    max_runs_per_day INTEGER NOT NULL DEFAULT 6,
    min_quota_pct INTEGER NOT NULL DEFAULT 20,
    last_triggered_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS insight_policies_enabled
    ON insight_policies(enabled, updated_at DESC);

CREATE TABLE IF NOT EXISTS insight_watermarks (
    thread_id TEXT PRIMARY KEY,
    cwd TEXT NOT NULL,
    last_turn_id TEXT,
    last_item_id TEXT,
    last_item_at_ms INTEGER NOT NULL DEFAULT 0,
    last_scanned_at INTEGER NOT NULL DEFAULT 0,
    turns_since_digest INTEGER NOT NULL DEFAULT 0,
    items_since_digest INTEGER NOT NULL DEFAULT 0,
    compactions_since_digest INTEGER NOT NULL DEFAULT 0,
    repeated_failures_since_digest INTEGER NOT NULL DEFAULT 0,
    sleep_poll_since_digest INTEGER NOT NULL DEFAULT 0,
    steering_matches_since_digest INTEGER NOT NULL DEFAULT 0,
    todo_bytes INTEGER NOT NULL DEFAULT 0,
    todo_checked INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS insight_digests (
    id TEXT PRIMARY KEY,
    policy_id TEXT REFERENCES insight_policies(id) ON DELETE SET NULL,
    thread_id TEXT NOT NULL,
    cwd TEXT NOT NULL,
    trigger_reasons_json TEXT NOT NULL DEFAULT '[]',
    metrics_json TEXT NOT NULL DEFAULT '{}',
    digest_json TEXT NOT NULL DEFAULT '{}',
    status TEXT NOT NULL CHECK(status IN ('created', 'distilling', 'distilled', 'distill_failed', 'skipped_quota', 'skipped_budget')),
    distill_job_id TEXT,
    staging_dir TEXT,
    error TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS insight_digests_status_created
    ON insight_digests(status, created_at DESC);
CREATE INDEX IF NOT EXISTS insight_digests_policy_created
    ON insight_digests(policy_id, created_at DESC);
CREATE INDEX IF NOT EXISTS insight_digests_thread_created
    ON insight_digests(thread_id, created_at DESC);
CREATE INDEX IF NOT EXISTS insight_digests_job
    ON insight_digests(distill_job_id) WHERE distill_job_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS insight_proposals (
    id TEXT PRIMARY KEY,
    dedupe_key TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('pending', 'snoozed', 'approved', 'dispatched', 'applied_in_worktree', 'applied', 'merged', 'rejected', 'superseded', 'apply_failed')),
    target_id TEXT REFERENCES insight_targets(id) ON DELETE SET NULL,
    target_kind TEXT NOT NULL CHECK(target_kind IN ('skill', 'project_doc', 'workspace_doc')),
    target_root TEXT NOT NULL,
    target_paths_json TEXT NOT NULL DEFAULT '[]',
    category TEXT NOT NULL CHECK(category IN ('guardrail', 'planning', 'dashboard', 'convention', 'friction', 'operational')),
    severity TEXT NOT NULL DEFAULT 'medium' CHECK(severity IN ('low', 'medium', 'high')),
    title TEXT NOT NULL,
    summary TEXT NOT NULL,
    proposed_change TEXT NOT NULL,
    reviewer_note TEXT,
    edited_by_user INTEGER NOT NULL DEFAULT 0,
    evidence_json TEXT NOT NULL DEFAULT '[]',
    evidence_count INTEGER NOT NULL DEFAULT 1,
    first_seen_at INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL,
    reject_reason TEXT,
    suppressed_until INTEGER,
    dispatch_id TEXT,
    apply_job_id TEXT,
    worktree_path TEXT,
    changed_files_json TEXT NOT NULL DEFAULT '[]',
    apply_error TEXT,
    merged_at INTEGER,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS insight_proposals_status_updated
    ON insight_proposals(status, updated_at DESC);
CREATE INDEX IF NOT EXISTS insight_proposals_dedupe
    ON insight_proposals(dedupe_key, status);
CREATE INDEX IF NOT EXISTS insight_proposals_target
    ON insight_proposals(target_root, status);
CREATE INDEX IF NOT EXISTS insight_proposals_dispatch
    ON insight_proposals(dispatch_id) WHERE dispatch_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS insight_proposals_apply_job
    ON insight_proposals(apply_job_id) WHERE apply_job_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS insight_dispatches (
    id TEXT PRIMARY KEY,
    dispatch_kind TEXT NOT NULL DEFAULT 'ai_delegation' CHECK(dispatch_kind IN ('ai_delegation', 'codex_session_message')),
    request_summary TEXT NOT NULL,
    reviewer_note TEXT,
    ai_target_json TEXT NOT NULL,
    mode TEXT NOT NULL,
    permission TEXT NOT NULL,
    git_commit INTEGER NOT NULL DEFAULT 0,
    proposal_ids_json TEXT NOT NULL DEFAULT '[]',
    group_jobs_json TEXT NOT NULL DEFAULT '[]',
    status TEXT NOT NULL CHECK(status IN ('dispatched', 'partial', 'completed', 'failed')),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS insight_dispatches_created
    ON insight_dispatches(created_at DESC);

PRAGMA user_version=19;
COMMIT;
