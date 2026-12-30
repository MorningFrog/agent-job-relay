## Before submission

Use the original Desktop chat terminal, workspace and profile. Only an active native Goal requires pause. Persistent mode (∞) alone has no Goal to pause, even when entered through /goal. Always honor a pending handoff.

1. Use `connect --wait-goal` only when the user explicitly authorized pause and restoration. If `status=needs_confirmation`, call `job_goal_consent` with consent.request_id, session_key and consent.revision as expected_revision.
2. Use the negotiated host question if offered. For `ask_user_now=true`, ask the displayed question once through an available host input tool or directly. Only a real user reply permits decision `allow` or `decline` with the returned revision. Silence, defaults and plugin messages give no permission.
3. While awaiting the original reply, end the turn without submitting, polling, repeating the question or setting blocked. A closed or declined request cannot start work. If `goal_not_active`, wait for explicit host Resume.
4. For `reconnect_request`, run `connect --request-id <original-id> --cwd <same-project>`. Reuse approval for remaining rounds of the same request and Goal. Use `--job-count <1..16>` only for explicitly bounded approval. Respect limits and revocation.

## Follow goal_wait.continuation.action

- `submit` — use the returned binding with its goal_wait_id. A `goal_wait_pending` receipt requires handling the original wait before any new submission.
- `native_pause` — immediately use the original chat’s native `update_goal(status="paused")`. If expires_at already passed, inspect the same wait before any native action. After acknowledged success call `job_goal_wait` with goal_wait_id, confirm_paused=true and continuation.confirmation_revision as expected_revision.
- `confirm_pause` — confirm only a known native success as above. Retry a lost Relay confirmation with the same wait and revision. Never replay an uncertain native mutation.
- `wait` or `await_notification` — end the turn. Relay must verify the original owning host’s turn ended before restoring. Never poll.
- `report_then_pause` — report this cycle’s bounded evidence, then pause and confirm the same wait even if jobs finished. An acknowledged pause only needs confirmation. Feedback requires job_doctor.goal_wait_feedback and actual permission for temporary restoration. The final notification remains separate.
- `inspect_results` — report terminal outcomes and exit codes directly from the merged results. Do not read logs for completed exit-0 jobs unless specific output was requested; on failure or missing evidence use `job_inspect`, `job_search_logs` or `job_logs(tail=true)` on demand. Continue authorized work or finish the Goal as appropriate.
- `host_control` — retain IDs, report uncertainty and use explicit original host controls. With native pause unavailable, `job_goal_wait` with cancel=true and expected_revision closes automatic control and retains jobs. Never recreate deleted or replaced Goals.

If `late_pause.status=confirmation_expired`, keep paused by default. Preview in the original chat using `goal-wait <id> --recover-paused --turn-id <original-turn> --expected-revision <revision> --check-only`. Replace --check-only with --pause-proof and the verified proof only if this same handoff should restore the original Goal. Honor an explicit keep-paused decision.
