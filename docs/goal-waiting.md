# Wait for background jobs with an active goal

[Documentation index](README.md) · [Commands](commands.md) · [Verification](live-e2e.md#goal-waiting-protocol-proof)

An active Desktop goal must pause through its native tool while Relay work runs. If pause permission is missing, ask once: **“允许本次后台任务暂停目标，完成后继续吗？”** A natural affirmative answer is enough for the remaining rounds of this same request and goal. No fixed authorization phrase or per-round question is required. The user reports normal goal wake-up and usually successful pause/resume during sustained real work, with occasional inability to resume still unresolved. Local pause after approval is separately verified; the direct MCP confirmation form and a specifically observed full three-round workflow remain separate acceptance items. See [live evidence](live-e2e.md#user-reported-sustained-real-work-use).

Goal waiting requires runtime 0.1.12 or later. Intermediate feedback requires 0.1.17 or later. Bounded queuing was introduced in 0.1.20 with schema v14. Finish existing runs before migration, preserve the original profile and backups, and never downgrade a used database. `goal_wait_host_pause=true` advertises the native handoff and `goal_wait_feedback=true` advertises temporary restoration. `automatic_goal_pause_supported=false` means consent-free pause is unavailable. See [live verification](live-e2e.md#goal-waiting-protocol-proof) for host and model acceptance.

## 1. Prepare this request

Use the selected plugin launcher's absolute path as `AJR_RELAY`. From the actual chat terminal, run:

```bash
"$AJR_RELAY" connect --cwd "<absolute-project>" --request-label "Three separate scans"
```

When no goal exists, use the returned ordinary binding and submit normally. With an active goal and missing permission, the command succeeds with `status=needs_confirmation`, `session_key` and a `consent` record containing `request_id`, `revision`, scope and question deadline. There is no submission binding, wait group, workload or goal mutation yet. This is pending user input, not a tool failure or a blocked goal. Inactive-goal reconnection is described below. The actual caller/runtime must come from the host terminal; shared MCP environment, guessed IDs and external terminals cannot identify this chat.

Keep the request ID. Runtime 0.1.28 and later advertise `persistent_goal_consent=true` in daemon Doctor. With that capability, default approval covers later rounds of the same request and Goal without a cumulative job cap or approval deadline. Use `--job-count <1..16>` only for explicitly bounded approval. If the initial user request already permits pause for the proposed scope, adding `--wait-goal` records that permission and skips the question. The flag is a cooperative assertion of user permission.

## 2. Ask once when needed

Call `job_goal_consent` with the returned `request_id`, `session_key` and `expected_revision`. Default `decision=ask` uses the negotiated MCP form capability. Legacy protocols use `elicitation/create`; protocol 2026-07-28 uses `input_required` with opaque request state and matching input responses. The form must return an accepted response containing `allow_goal_pause=true`. A default selection, empty response, cancellation or silence never approves work.

When the host does not advertise form support, the tool returns `ask_user_now=true`. The Agent asks the displayed short question through an available host question tool that permits permission requests, or ordinary chat. After the actual reply, record `decision=allow` or `decline` with the question's returned revision. Later calls while the question is pending return `question_pending`, without asking again. Plugin/tool-generated messages cannot provide user permission; a plain Agent assertion cannot override a pending native form.

While the answer is pending, end the turn without submitting work, polling, repeating the question or marking the goal blocked/complete. Declining leaves work unsubmitted. A prepared request expires after ten minutes; a claimed question has five minutes. A closed request is not automatically reopened or re-prompted.

## 3. Submit each requested round

After approval, reconnect from the same chat terminal and workspace:

```bash
"$AJR_RELAY" connect --cwd "<absolute-project>" --request-id "<returned-request-id>"
```

Expected: `status=ready`, approved consent and a binding with `session_key`, `cwd` and `goal_wait_id`. Pass the full binding unchanged to `job_start` or `job_start_batch`, using stable idempotency keys. Preparation itself neither submits nor pauses. Each newly admitted job is counted in the request history in the admission transaction. Identical accepted-key retries retain their original IDs and count once.

For three separate calls, submit one job, complete its handoff, inspect its result, then reconnect with the same request ID for the next round. Do not replace separate calls with a batch. Put a requested post-command delay inside that round's background workload, so the delay also occurs while the goal waits. Keep updates brief and give one final summary when all rounds finish.

Consent stays tied to the original registration/endpoint, goal/controller, workspace and request. Default approval lasts until the goal ends or is replaced, the user revokes consent, or the original binding is invalidated. Existing bounded approvals and new requests with `--job-count` retain the stated job limit and 24-hour deadline. A closed request retains its results and wait history. For a bounded request with no remaining slots, continue authorized foreground work and get actual permission before changing the scope.

Use `decision=revoke` with the observed revision to close future admission, automatic control and notification. Admitted commands keep running, and the original host retains control of any already paused goal.

If a later round returns `status=goal_not_active`, inspect `goal_status` and keep the original request ID. `blocked` and other inactive states gate admission without permanently invalidating consent. An acknowledged wait handles its original paused goal on completion; a separate blocked/user-paused state requires the user's host Resume control. After the original goal becomes active, reconnect with the same `--request-id`; the same approval applies without another question. Do not create a replacement request, mark the goal blocked to wait or overwrite an unexplained blocker automatically. Controller/read errors fail the current call without cancelling consent or waits; explicit decline/revocation remains available while the controller is unavailable. Previously invalidated requests are not reopened.

### Recover an existing handoff

With Doctor `goal_wait_recovery=true`, reconnection first checks this fresh original registration's outstanding handoff. `status=goal_wait_pending` returns its original `request_id`, Job/Run/wait IDs, revision, `continuation` and `next_step`, without a new question or submission binding. This applies to ordinary connect and automatic single/batch wake submission too; it does not transfer another request's consent. A prepared original request still needs its explicit `--request-id` and original workspace before obtaining a submission binding. Use `connect --full` or `job_goal_consent(full=true)` to see the latest 16 recorded waits. Compact replies retain the current action and its actor. Task inspection and the panel preserve recovery diagnostics.

| `continuation.action` | Next action in the original chat |
|---|---|
| `reconnect_request` | Reconnect once with the returned original request ID/workspace |
| `native_pause` | Complete the authorized native handoff; never repeat an uncertain native mutation |
| `confirm_pause` | The original goal is already paused; confirm only a native success acknowledgement this chat actually received, using `confirmation_revision` |
| `wait` | Yield while the original runs continue |
| `report_then_pause` | Report requested feedback and complete native re-pause on the same wait, including when admission slots are exhausted |
| `await_notification` | Restoration succeeded but the final host receipt is pending; retain results and yield without an Agent polling loop |
| `host_control` | Inspect original results and use explicit host controls; do not overwrite unexplained blockers |

`job_goal_wait` also uses `submit` for an unexpired prepared wait and `inspect_results` with bounded member outcomes after a positive final host ACK or a verified native delegation. Use `full=true` or `goal-wait --full` for the associated audits. `can_admit` describes only that prepared handoff; a reconnect response without a binding never authorizes submission. `retry_native_mutation=false` applies throughout. A lost Relay confirmation may be retried with its original revision; a lost native pause/restore acknowledgement may not be replayed.

A host can begin processing a final notification before Relay records its ACK. Reconnection settles only the existing local live claim for at most one second, then either prepares the next original-request round after the actual receipt or returns `goal_wait_pending`. No host polling or fabricated acceptance occurs. A later receipt/actual continuation permits reconnection; ordinary submissions cannot bypass pending feedback re-pause. Changed host bindings are not adopted, and this recovery does not diagnose or clear the previously reported Desktop blocker.

## 4. Acknowledge the native pause

Admission returns `sealed`, `host_pause_required=true`, original Job/Run/wait IDs and a revision. Before other work, invoke this chat's native `update_goal(status="paused")` under the actual user permission, then confirm its successful acknowledgement:

```json
{"goal_wait_id":"<returned-wait-id>","confirm_paused":true,"expected_revision":2}
```

Replace `2` with the admission revision. Only `waiting` acknowledges the complete handoff; end the turn immediately. A separate CLI/app-server storage write cannot update Desktop's cached state. If native pause is unavailable, rejected or uncertain, cancel the wait with its observed revision and report the failure once; admitted jobs keep running. Do not ask for renewed permission or replay an uncertain host mutation.

Current source also waits for the pinned owning Desktop host to report `idle`/`notLoaded` with no in-progress latest turn before restoring the goal for feedback or completion. A fast success or failure remains retained even if it precedes pause confirmation or the end of the submitting/reporting turn. The daemon checks activity only when feedback/completion is ready, then retries busy observations after one second; the Agent ends its turn without polling. Missing `read_thread`, malformed/foreign snapshots and transport loss defer restoration with bounded diagnostic/backoff, retaining the original wait, deliveries and budgets. A separate app-server runtime or a fixed delay cannot prove owning-host idleness. This check uses the private Desktop tool bridge. The adapter accepts native `inputText` and normalized `text` envelopes and verifies the snapshot schema, chat and turn. Other changed host envelopes require explicit compatibility work.

Relay allows five minutes from sealing for the confirmation to arrive. If the Agent reaches the pause instruction after `expires_at`, inspect the same wait before touching the Goal. An on-time confirmation can finish its host read after the deadline. An expired initial handoff returns `attention`. See [late pause recovery](#recover-a-late-native-pause-confirmation). Retry a lost Relay confirmation using its original revision, or an uncertain admission using the original binding/keys/specs. Never repeat native pause or execution to recover a lost acknowledgement. Direct `connect --wait-goal` without scoped options and `start --wake --wait-goal` retain the single-handoff compatibility path; scoped requests are preferred for multiple rounds.

### Recover a late native pause confirmation

For a scoped initial handoff in `attention`, use the revision of the timeout receipt and the ID of the submitting chat turn that called `job_goal_wait(confirm_paused=true)`. The following commands require a runtime with `--recover-paused`. Its read-only preview also works with a 0.1.29 Relay profile. Finish active 0.1.29 jobs before upgrading that profile to schema 16.

```bash
relay=(agent-job-relay --state-dir "$RELAY_STATE" goal-wait "$WAIT")
recover=(--recover-paused --turn-id "$TURN" --expected-revision "$TIMEOUT_REV")
"${relay[@]}" "${recover[@]}" --check-only
```

Expect `status=attention`, the original Job/Run IDs and `late_pause.status=verified` with the matching native confirmation item, pause timestamp and proof. The preview checks the original endpoint, scoped approval, frozen runs, submitting turn and current paused Goal. A newer handoff, a changed pause, missing evidence, user cancellation or revoked approval stops recovery.

While the original Goal is still paused, reconnecting returns the retained handoff with `can_admit=false`. To **keep the Goal paused**, leave the wait in `attention`. To close this recovery option explicitly, use `"${relay[@]}" --cancel --expected-revision "$TIMEOUT_REV"`. The admitted jobs retain their original runs.

If the user still wants the original approved restoration, apply the proof from the original chat terminal:

```bash
"${relay[@]}" "${recover[@]}" --pause-proof "$PROOF"
```

Expect `late_pause.status=recovered` and `status=waiting` on first application. Running jobs continue. For finished jobs the receipt lists the original unattempted, unexpired terminal delivery IDs re-enabled for notification. The ordinary worker waits for the owning turn to finish and rechecks the Goal before restoration. Reusing the same proof returns the saved receipt and current state across restarts. Native Goal snapshots have second-resolution timestamps. Keep the Goal paused if an intervening user decision is uncertain.

## 5. Report intermediate feedback and pause again

When the user requests stage or exception feedback as well as the pause/restoration workflow, configure the ordinary initial `notify_agent` monitor rules against an actual producer. Source 0.1.17 restores the original paused goal only when a qualifying event exists, then sends a feedback notification addressed to that same chat. Completion-only requests need no notifying rules. The original request approval covers these bounded cycles without another question or job admission.

Follow `report_then_pause` for the original request and wait. The notification gives the member Job/Run and confirmation revision. Use `job_goal_wait` or `job_inspect` for missing evidence, then report the requested feedback. Use this chat's native `update_goal(status="paused")` and confirm its successful acknowledgement on the same group and revision. If native success was already acknowledged, send only the confirmation. If the native result is uncertain, preserve the handoff. When the receipt returns `waiting`, end the turn. Relay retires outstanding retries for that alert after confirmation. If Desktop loses the send receipt, Relay waits for this same native re-pause until its deadline. A definite rejection remains eligible for retry.

Complete this handshake even if members finish during the report; Relay then restores once for the final merged result. If all members finish before intermediate transmission, the final notification supersedes that unsent feedback and no intermediate re-pause is requested. Read the current phase rather than inferring it from a milestone label. Intermediate acceptance never consumes `notification_accepted`, which remains the final merged-notification flag.

Full inspection's `feedback_policy` exposes at most 32 attempted temporary restorations per wait, a minimum 60-second interval and a five-minute native re-pause deadline. Older unsent alerts are coalesced with their evidence/IDs/history retained; producer/rule cooldowns remain independent. Clock rollback delays subsequent cycles. Exhausting the feedback budget leaves local evidence and final completion available. Missing/uncertain re-pause, uncertain restoration and cancellation close automatic control while jobs remain retained; no background controller silently pauses the host. The isolated actual-Codex test uses a simulated Agent/model/endpoint; real Desktop UI/model and Windows acceptance remain separate.

Source 0.1.23 `feedback.context` adds the coalesced count and up to four original Job/Run/event/delivery references with 512-character evidence excerpts, prioritizing explicit stop-rule evidence before recent ordinary alerts. It is a bounded history summary, not an exhaustive exception classifier or control instruction. The selected notification retains its original identity; full retained evidence remains in events/delivery history. Context survives runtime reopening and does not consume the final notification flag.

## Completion and recovery

| Situation | Relay behavior |
|---|---|
| All original members finish | Verify the original paused goal/binding and owning-host turn completion, restore status only and send one merged result notification |
| Goal deleted/completed or identity observably replaced/changed | Invalidate consent and suppress continuation; never recreate a goal |
| Same goal blocked between rounds | Retain current consent and original IDs, return `goal_not_active` without a binding and reuse the request after host Resume |
| Consent controller read fails | Fail the call without invalidation or wait cancellation; never infer goal deletion from transport loss |
| Daemon lost before sealing | Recover committed members only, then await native acknowledgement; never replay execution |
| Daemon lost after acknowledged pause | Continue durable observation of the original runs |
| Restore acknowledgement lost or mutation interrupted | Close with `attention`; never replay the mutation |
| Original endpoint temporarily unavailable | Bounded retry with original delivery IDs and expiry |
| Codex executable updated or removed during a wait (unreleased) | Continue with the verified original copy if available. The job keeps running even if automatic restoration fails. |
| Binding or profile changed, or neither executable matches | Use manual Goal controls. Consent and waits stay bound to the original target. |
| Backup restored | Invalidate consent and fence all restored controls/grouped notifications |

Wait cancellation and manual member stops close future continuation, without stopping other members. Batches freeze accepted membership; rejected/uncommitted items cannot join on retry. Local monitoring/stopping remains available; existing notifying rules can be disabled or removed after closure, while new/re-enabled notifications remain refused. Running groups have no separate deadline beyond member timeouts, except each temporary feedback restoration's native re-pause deadline; completion must resolve within 24 hours of the last member outcome. Consent and wait history each have a 10,000-record quota. Delivery expiry/attempts and membership/audits survive retries and archival. Host acceptance is not proof of Agent execution.

### Recover a final message with a missing ACK

Inspect the original wait with `agent-job-relay --state-dir "$RELAY_STATE" goal-wait "$WAIT" --full`. Use `diagnostics.delivery` to identify the delivery and `diagnostics.last_attempt` for its latest transport result. A `resumed` wait acknowledges restoration of the original Goal. `notification_accepted` records the independent final transport acknowledgement. A visible message alone supplies neither a Relay ACK nor new submission authority.

The Desktop send has a 15-second response deadline after endpoint discovery. Explicit rejection records the RPC method and numeric code when available and retains retry eligibility. If the connection disappears after sending, the response times out, or the previous dispatcher loses its claim, Relay checks the original Codex history on subsequent final-delivery claims. The check searches the first four items of the latest twelve turns for a native delegation carrying the exact terminal notification. New messages include the delivery and event IDs. For a recorded 0.1.29 timeout Relay also accepts its legacy envelope with the original request, wait and every Job/Run outcome. An uncertain final send stays pending until evidence or expiry.

For an older turn, set `TURN` to the native delegation turn in the original chat and `REV` to the current wait revision. The preview reads schema 15 or 16 without starting the daemon. After installing the fixed runtime on the same profile, remove `--check-only` to record a match.

```bash
agent-job-relay --state-dir "$RELAY_STATE" goal-wait "$WAIT" --reconcile-delivery "$DELIVERY" --turn-id "$TURN" --expected-revision "$REV" --check-only --full
agent-job-relay --state-dir "$RELAY_STATE" goal-wait "$WAIT" --reconcile-delivery "$DELIVERY" --turn-id "$TURN" --expected-revision "$REV" --full
```

A positive preview returns `receipt_check.status=matched`. Recording it returns `notification_observed=true` and `final_delivery_receipt` with the original identities and native turn/item. `notification_accepted` stays false after a lost ACK. A live handoff settles atomically with its outbox and preserves past attempts. A cancelled, suppressed or expired handoff retains its closure. A transport ACK arriving after revocation can still appear in the delivery attempts while the closed handoff retains its original revision and admission state. Repeating the operation returns the same receipt. An unmatched preview returns `unverified`; inspect the original turn and retain the uncertain record. If the host cannot supply native evidence, the owner can explicitly cancel an outstanding wait at its current revision after reviewing its terminal members.

From the original chat terminal run `agent-job-relay --state-dir "$RELAY_STATE" connect --cwd "$WORKSPACE" --request-id "$REQUEST"`. Expect `status=ready`, a binding for the next wait and `goal_wait.continuation.can_admit=true`. If the Goal is blocked or independently paused, resume that same Goal through the original host controls only when the user chooses. Revoked or exhausted consent stays closed.

## Runtime updates and host limits

Cached skills and MCP initialization provide stable entries to the selected launcher's `instructions`. It reads the current index and policy without starting a daemon or job. Use `instructions goal` for the handoff protocol and `instructions feedback` when planning or interpreting feedback. Managed native MCP connections verify their recorded installation and forward later calls to updated bytes, including same-version source updates, while preserving the profile and negotiated input protocol. One initial migration/reconnection is required for historical full-skill/pre-forwarder entries; subsequent verified native updates need no cache-content rewrite. No cache scanning occurs. See [updates](updating.md#cache-inspection-and-refresh).

In unreleased builds, preparing a wait attempts to save one executable per SHA-256 under the private state directory in `goal-images`. This takes up to one executable’s worth of disk space per distinct version. Later preparations remove verified copies no longer needed by open waits or pending notifications. Keep the original Desktop session open. A Desktop restart can invalidate the endpoint, and an older executable may be unable to use an upgraded profile. A wait already closed with `attention` stays closed. Check the job result and resume the original Goal manually if needed.

The controller uses documented [Codex goal RPCs](https://learn.chatgpt.com/docs/app-server#manage-a-thread-goal) through the actual Desktop-selected executable/profile for bounded reads and restoration. It does not load threads, invoke a model, change objectives/budgets or recreate deleted goals. Agent/terminal consent assertions and native-pause confirmation remain cooperative; they are not independent host attestation.

The host has no goal generation/CAS and uses second-resolution timestamps, leaving identical same-second replacement and final verification/write/send races. Existing turns/child Agents are not interrupted by a goal status change. Windows goal/controller behavior, direct MCP form UI, a specifically observed full real-model three-round workflow, goal intermediate feedback/native re-pause and measured long-duration savings remain unqualified. General goal wake-up/pause/resume has user-reported sustained-use evidence, with occasional resume failures still open. See [current evidence](live-e2e.md#goal-waiting-protocol-proof).
