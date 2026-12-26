# Wait for background jobs with an active Goal

[Documentation index](README.md) · [Commands](commands.md) · [Verification](live-e2e.md#goal-waiting-protocol-proof)

An active ChatGPT Desktop Goal must pause through its native host tool while AgentJobRelay background work runs. If pause consent is missing, the Agent asks once: **“允许本次后台任务暂停目标，完成后继续吗？”** One natural affirmative reply covers remaining rounds of the same request for the lifetime of that Goal—no fixed phrase or per-round question is required.

Capabilities advertised by `doctor`: `goal_wait_host_pause=true`, `goal_wait_feedback=true`, `goal_wait_recovery=true`, `persistent_goal_consent=true`, and `automatic_goal_pause_supported=false` (consent-free pause is unavailable). See [live verification](live-e2e.md#goal-waiting-protocol-proof) for current host/model acceptance boundaries.

## 1. Prepare the request

From the initiating chat's terminal (using your launcher as `AJR_RELAY`):

```bash
"$AJR_RELAY" connect --cwd "<absolute-project>" --request-label "Three separate scans"
```

- If no Goal is active and no handoff is pending, use the returned ordinary binding and submit normally. This includes [Codex Persistent mode](usage.md#use-codex-persistent-mode) on its own.
- If an active Goal lacks pause permission, `connect` succeeds with `status=needs_confirmation`, `session_key`, and a `consent` record (`request_id`, `revision`, scope, deadline). No wait, job, or Goal change is created yet.
- Keep the `request_id`. Default approval covers later rounds of the same request for the lifetime of the Goal (pass `--job-count <1..16>` only for an explicitly bounded request). If the user's initial message already granted pause permission for this scope, `--wait-goal` records it and skips the question.

## 2. Ask once when needed

Call `job_goal_consent` with `request_id`, `session_key`, and `expected_revision`:

- Default `decision=ask` uses the negotiated MCP form (`elicitation/create` or `input_required`) when supported; only an explicit accepted response with `allow_goal_pause=true` approves work.
- If the host lacks form support, the tool returns `ask_user_now=true`. Ask the short question through the host's question UI or chat, then record `decision=allow` or `decline` with the returned revision.
- While awaiting a reply, end the turn without submitting work, polling, repeating the question, or marking the Goal blocked. Plugin/tool text can never grant consent. Prepared requests expire after 10 minutes; claimed questions expire after 5 minutes.

## 3. Submit each requested round

After approval, reconnect from the same chat terminal and workspace:

```bash
"$AJR_RELAY" connect --cwd "<absolute-project>" --request-id "<returned-request-id>"
```

Expected: `status=ready` and a `binding` containing `session_key`, `cwd`, and `goal_wait_id`. Pass `binding` unchanged to `job_start` or `job_start_batch` with stable `idempotency_key`s.

- For separately requested sequential rounds, submit one job, finish its handoff, inspect its result, then reconnect with the same `--request-id` for the next round. Put any requested post-command delay inside the background workload so it also runs while the Goal waits.
- Default approval lasts until the Goal ends or is replaced, the user revokes consent (`decision=revoke`), or the original binding is invalidated. Bounded approvals (`--job-count`) keep their stated job limit and 24-hour deadline.
- If the Goal is temporarily `blocked` or inactive between rounds, `connect` returns `status=goal_not_active` while preserving unexpired consent; once the user resumes the Goal in Desktop, reconnect with the same `--request-id` without re-asking.

### Recover an existing handoff

If a handoff was interrupted, reconnecting returns `status=goal_wait_pending` with original IDs, revision, and `continuation.action` instead of opening a new question:

| `continuation.action` | What to do in the original chat |
|---|---|
| `reconnect_request` | Reconnect once with the returned `request_id` and workspace |
| `submit` | Use the complete returned binding for the approved work |
| `native_pause` | Invoke native `update_goal(status="paused")` and confirm; never replay an uncertain mutation |
| `confirm_pause` | Goal is already paused; send `confirm_paused` only if this chat actually received native success |
| `wait` | Yield while original runs continue |
| `report_then_pause` | Report requested feedback and complete native re-pause on the same wait |
| `await_notification` | Goal restoration succeeded; wait for the final host receipt without polling |
| `inspect_results` | Summarize terminal outcomes and inspect original jobs only for missing evidence |
| `host_control` | Inspect original results and use explicit host Goal controls |

`retry_native_mutation=false` applies throughout: a lost Relay confirmation may be retried with its original revision, but an uncertain native pause or restore must never be replayed.

## 4. Acknowledge the native pause

Admission returns `sealed`, `host_pause_required=true`, original Job/Run/wait IDs, and a `revision`. Immediately call the chat's native `update_goal(status="paused")`, then confirm its success to Relay:

```json
{"goal_wait_id":"<returned-wait-id>","confirm_paused":true,"expected_revision":2}
```

End the turn as soon as Relay returns `waiting`. A separate CLI storage write cannot update Desktop's cached Goal state. If native pause fails or is uncertain, cancel the wait with its observed revision and report once (admitted jobs keep running).

Before restoring a Goal for feedback or completion, Relay waits until the owning Desktop host reports the paused submitting/reporting turn has ended (`idle`/`notLoaded` with no active turn), accepting both native `inputText` and normalized `text` envelopes. Relay allows 5 minutes from sealing for confirmation; an on-time confirmation may finish its host read past the deadline.

### Recover a late native pause confirmation

If an initial handoff timed out into `attention` after native pause actually succeeded, preview and optionally apply recovery from the original chat terminal using the timeout revision and submitting turn ID:

```bash
relay=(ajr goal-wait "$WAIT")
recover=(--recover-paused --turn-id "$TURN" --expected-revision "$TIMEOUT_REV")
"${relay[@]}" "${recover[@]}" --check-only
"${relay[@]}" "${recover[@]}" --pause-proof "$PROOF"
```

Preview verifies the original endpoint, approval, frozen runs, submitting turn, and paused Goal, returning `late_pause.status=verified` and a `$PROOF`. Applying the proof returns `status=waiting` (or re-enables eligible terminal deliveries if jobs already finished). Leave the wait in `attention`—or cancel it with `--cancel`—to keep the Goal paused.

## 5. Report intermediate feedback and pause again

When the user requests mid-run feedback alongside Goal waiting, configure `notify_agent: true` monitor rules on the admitted job. Relay temporarily restores the paused Goal only when a qualifying alert arrives, sends the bounded feedback notification, and expects `report_then_pause`:

1. Read the notification (and `job_goal_wait` / `job_inspect` if needed) and report the requested update to the user.
2. Call native `update_goal(status="paused")` and confirm on the same wait and confirmation revision.
3. End the turn once Relay returns `waiting`. Confirmation retires retries for that alert and preserves the separate final completion notification.

- **Budgets & precedence:** Up to **32** temporary restoration cycles per wait, minimum **60-second** interval, and a **5-minute** native re-pause deadline. Unsent alerts coalesce into `feedback.context` (count plus up to 4 original-ID excerpts). If all members finish before an intermediate send, the final merged notification supersedes it; if they finish during a report, finish native re-pause first so Relay restores once for the final summary.

## Completion and recovery

| Situation | Relay behavior |
|---|---|
| All original members finish | Verifies paused Goal, binding, and owning-host idle turn; restores status and sends one merged notification |
| Goal deleted, completed, or observably replaced | Invalidates consent and suppresses continuation (never recreates a Goal) |
| Goal blocked between rounds | Keeps consent and IDs; returns `goal_not_active` until host Resume |
| Controller read fails | Fails current call without invalidating consent or cancelling waits |
| Daemon lost after pause confirmation | Continues observing original runs upon restart |
| Restore ACK lost or interrupted | Closes with `attention` without replaying the mutation |
| Codex and/or ChatGPT Desktop updated or restarted in place | Uses the updated executable at the same canonical path and, for opted-in Desktop bindings in Desktop's private per-user socket layout, resolves the restarted Desktop host after verifying the same OS user, exact original thread, and unchanged Goal; retries brief update gaps and preserves Goal pause approval across rounds |
| Executable path, profile, chat, or invalidated binding changed | Requires manual Goal controls; Relay never switches to another installation, unrelated socket directory, or different chat |
| Backup restored | Invalidates consent and fences all restored controls and grouped notifications |

### Recover a final message with a missing ACK

If the original chat visibly received the merged final result while Relay still shows `retry_wait` (for example, after a response timeout), inspect `ajr goal-wait "$WAIT" --full` (`diagnostics.delivery` / `diagnostics.last_attempt`). On subsequent claims, Relay automatically checks recent turns for a matching native delegation. For an older turn, preview and record the verified match:

```bash
ajr goal-wait "$WAIT" --reconcile-delivery "$DELIVERY" --turn-id "$TURN" --expected-revision "$REV" --check-only --full
ajr goal-wait "$WAIT" --reconcile-delivery "$DELIVERY" --turn-id "$TURN" --expected-revision "$REV" --full
```

A matched preview records `notification_observed=true` and settles the live handoff without rerunning commands, allowing `connect --request-id "$REQUEST"` to proceed on the next round.

## Host limits

The controller uses documented [Codex Goal RPCs](https://learn.chatgpt.com/docs/app-server#manage-a-thread-goal) through the Desktop-selected executable for bounded reads and status-only restoration; it never invokes a model, alters objectives/budgets, or recreates deleted Goals. Because host Goal RPCs lack generation/CAS and use second-resolution timestamps, identical same-second replacement and narrow verification/write races remain possible. Windows Goal/controller, direct MCP form UI, full real-model multi-round acceptance, real-Desktop intermediate re-pause, and live joint Codex + Desktop update/restart continuation still require live qualification. See [live verification](live-e2e.md#goal-waiting-protocol-proof).
