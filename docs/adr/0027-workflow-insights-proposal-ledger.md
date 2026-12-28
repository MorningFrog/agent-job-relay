# ADR 0027 — Workflow insights, trigger policies, and unified proposal ledger

## Decision

Extend AgentJobRelay (`relay.sqlite3` schema **v19**) with a deterministic Codex workflow extractor, typed trigger policies, a deduplicated proposal ledger, and unified AI-delegation-backed apply and worktree-merge workflows.

Reuse the daemon's existing `codex app-server --stdio` connection via a cloneable `RpcHandle` instead of spawning a second Codex process or coupling directly to private Codex SQLite schemas. Extract bounded incremental deltas using `thread/turns/list` and cursor-watermarked `thread/items/list` with `deferOutput:{}` alongside Relay job correlation and local `TODO.md` / `docs/` size metrics.

Execute Stage-2 read-only distillation inside an ephemeral, self-contained staging snapshot (`digest.json`, `targets.json`, `existing_proposals.json`, and capped doc/skill copies) verified by a new opt-in `snapshot_audit` SHA-256 pre/post check on `ai::Task`. This isolates automated background runs from live working trees, avoids requiring clean Git repositories during distillation, and works uniformly across `agy`, `codex`, `claude`, and `custom` adapters. Validate returned JSON proposals fail-closed against the run's allowed target roots and safe relative file paths.

Store targets, policies, watermarks, digests, proposals, and dispatches inside `relay.sqlite3` (v19) so proposals link atomically with AI delegation jobs, participate in Relay's verified rolling backups, and fence in-flight `distilling` / `dispatched` states on restore without replay. Cap background auto-distillation to 1 concurrent slot, enforce configurable per-policy cooldowns, 24-hour caps, and remaining-quota floors via `src/quota.rs`, and ship with zero auto-enabled policies.

Group approved proposals automatically by canonical target root into one unified `CommandSpec::Agent` job per repository or non-Git doc root. Git repositories default to isolated Git worktrees (`Mode::Isolated`); non-Git doc roots use `snapshot_audit` on explicit allowlisted `write_paths`. Reserve `dispatch_kind` for future opt-in Codex session steering without changing the default apply flow. Provide an explicit user-triggered `merge_from_worktree` action that verifies Git repository identity, refuses dirty working trees and active Codex sessions holding overlapping paths, dry-runs `git apply --check`, applies changes cleanly, and transitions bound proposals to `merged`. Expose only read-only MCP query tools (`insights_proposals`, `insights_digests`, `insights_policies`) so agents cannot self-approve proposals or alter trigger policies.

## Regression boundaries

Verify schema v19 migration and backup restore fencing, deterministic extraction over a simulated `codex app-server` duplex peer, strict JSON distillation parsing (including path-traversal and foreign-root rejection), dedupe evidence-merging and rejection suppression, explicit auto-distill policy authorization, end-to-end staged distillation plus multi-root grouped dispatch across Git worktrees and non-Git snapshot-audited roots, checked worktree merge refusal on dirty trees and active Codex sessions, MCP discovery schema bounds, and EN/`zh-CN` Web UI helpers. Preserve all existing AI delegation Git invariants when `snapshot_audit` is false.
