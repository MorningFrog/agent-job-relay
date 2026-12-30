## Before submission

Only an active native Desktop Goal requires pause; Persistent mode (∞) alone does not. Always honor a pending handoff.

1. Use `connect --wait-goal` only when the user explicitly authorized pause/restoration. On `status=needs_confirmation`, call `job_goal_consent` with `consent.request_id`, `session_key`, and `consent.revision` as `expected_revision`.
2. If offered a negotiated host form, use it; on `ask_user_now=true`, ask once directly. Only an actual user reply permits `allow`/`decline` with that revision (silence/defaults/plugin text give no permission).
3. While awaiting an answer, end the turn without submitting, polling, repeating the question, or setting `blocked`. On `goal_not_active`, wait for explicit host Resume.
4. On `reconnect_request`, run `connect --request-id <id> --cwd <same-project>` (default approval covers remaining rounds of the same request and Goal; `--job-count 1..16` for bounded approval).

## Follow `goal_wait.continuation.action`

- `submit` — pass the returned `binding` with `goal_wait_id`. Handle any `goal_wait_pending` before submitting new work.
- `native_pause` — call this chat’s native `update_goal(status="paused")` (if `expires_at` passed, inspect first), then confirm via `job_goal_wait(goal_wait_id, confirm_paused=true, expected_revision=continuation.confirmation_revision)`.
- `confirm_pause` — confirm a known native success; retry lost Relay confirmation with the same revision, never replay uncertain native mutations.
- `wait` / `await_notification` — end the turn without polling; Relay verifies owning-host idle turn before restoring.
- `report_then_pause` — report bounded feedback, then re-pause and confirm the same wait even if jobs finished.
- `inspect_results` — report outcomes and exit codes directly from merged results; skip logs on exit-0 completion unless specific output was requested; use `job_inspect`/`job_search_logs`/`job_logs(tail=true)` only on failure or missing evidence.
- `host_control` — retain IDs, report uncertainty, and use explicit host controls (or `job_goal_wait(cancel=true, expected_revision)` to close automatic control while keeping jobs).

On `late_pause.status=confirmation_expired`, keep paused by default; preview recovery with `goal-wait <id> --recover-paused --turn-id <turn> --expected-revision <rev> --check-only` before applying `--pause-proof`.
