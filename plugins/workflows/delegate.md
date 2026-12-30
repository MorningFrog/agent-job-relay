## Choose the caller

Use Relay for work that should survive the turn, persistent local services and user-requested AI work. Persistent mode alone requires no pause. For ongoing or interrupted work, first check the original IDs or read `instructions manage`.

- **ChatGPT Desktop** — Run `connect --cwd <absolute-project> --request-label "<purpose>"` in this chat’s terminal. Shared MCP cannot identify the caller. Submit only with status `ready` and the entire returned `binding`. Read `instructions goal` for an active native Goal, consent or pending handoff. Preserve request_id and goal_wait_id. If binding fails, report it before wake-dependent work.
- **Claude Code** — Use the skill’s session helper. For MCP binding use its session_key and the absolute project cwd. Delivery is inbox-only.
- **Standalone Codex CLI** — Without a Desktop tools pipe use the selected launcher. A normal CLI job has no automatic wake. Retain its Job ID for inspection. A failed Desktop call never establishes standalone mode.

For user-requested work by another model, read `instructions ai` before submitting. For external work read `instructions remote`.

## Submit once

Call `job_start`. Replace the example binding with the complete object from the caller. Use a short title in the user’s language and a stable key for each logical task.

```json
{"binding":{"session_key":"<caller-key>","cwd":"<absolute-project>"},"spec":{"title":"Project tests","command":{"kind":"exec","program":"cargo","args":["test"]},"idempotency_key":"<stable-key>"}}
```

- For 1–16 jobs call `job_start_batch` with one binding and a `specs` array with distinct keys. Chain deterministic follow-ups (including `remote` → `local` pulls and nested chains up to depth 16) with `spec.after` (`{"key":"<earlier-key>","on":"completed|failed|terminal"}` in a batch, or `{"job_id":"<id>","run_id":"<run>"}` for an existing run) and set `spec.notify_terminal=false` on upstream steps to wake once from the leaf. Review each indexed result.
- Prefer quiet commands or write key results to a small summary file when exit status alone is not enough; avoid reading logs for completed exit-0 jobs unless specific output was requested.
- For a local server or web preview set `spec.background_server=true` on exec or shell. Keep the process in the foreground of the job. Verify readiness separately.
- For long work capture output and plan a few flushed milestones or an elapsed report for quiet work. Honor completion-only requests. Read `instructions feedback` for rules and permissions.
- Queued means accepted. Keep the original IDs. Check `job.scheduling` for position and cause. Queue wait defaults to 24 hours. Set `spec.queue_timeout_seconds` to 1–604800 or 0 to reject when full. Execution timeout begins at launch.
- After a lost submission receipt retry only the original inputs, keys and binding. Preserve original deadlines. A sealed Goal batch cannot admit rejected items.

## Follow the receipt

Save job_id and run_id for each acceptance. Check feedback application and wake.mode. Repair only authorized rules on the original job. Follow any Goal continuation immediately, before other work.

For ordinary host delivery yield the turn. In Persistent mode continue independent work or use interruptible rest. Handle each event once, including results arriving in the current turn. For inbox-only or unavailable wake give the Job ID and inspection route. Avoid polling.

Where embedded tabs are supported, read `instructions panel` and show the first accepted job. Reuse the panel for the group. Viewing failures leave accepted jobs intact.
