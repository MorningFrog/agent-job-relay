## Choose the caller

- **ChatGPT Desktop** — Run `connect --cwd <absolute-project> --request-label <purpose>` in this chat’s terminal. Shared MCP cannot identify the caller. Keep the original request_id and follow any pending handoff. Load `goal` before background submission under an active native Goal. Persistent mode (∞) alone has no Goal to pause, even when started with /goal. Only the user can authorize pause. Report missing bindings before attempting wake-dependent work.
- **Standalone Codex CLI** — For AI work without a Desktop tools pipe, including codex exec, use this launcher in the foreground. Run `ai list`, then `ai models --tool <tool> --model <name>`. Use `ai delegate --tool <tool> --model <id> --effort <level> --cwd <root> --mode read-only --permission read-only --file <path> --key <stable-key> --prompt - --wait` with instructions on stdin. Repeat --file as needed and omit unsupported effort. Read `ai transcript <job-id>`. Skip Desktop connect, shared MCP and the panel. There is no automatic wake. Never infer standalone mode from a failed tool or bypass approval, binding or Goal requirements.
- **Claude Code** — Use the skill’s explicit session helper. For AI tools pass binding with its session_key and absolute cwd. Delivery is inbox-only.

## Submit

Use `job_start` with the caller binding, spec.command, a short spec.title in the user’s language and a stable spec.idempotency_key. For 1–16 independent tasks use `job_start_batch` with distinct keys. Check each result. Keep requested sequential rounds separate.

- **Servers** — Use Relay for persistent local services including web previews. Mark local exec or shell servers with `spec.background_server=true`. Keep the server in the foreground of its job so the task manager or job_stop can stop it.
- **Feedback** — Capture stdout/stderr. For work over about ten minutes, plan a few flushed milestones or one elapsed report for quiet work. Respect completion-only requests and Goal feedback permissions. See `feedback` for syntax.
- **Queue** — Queued work is accepted. Eight slots serve up to 64 additional FIFO jobs. Queue wait defaults to 24 hours. Set spec.queue_timeout_seconds to 1–604800 or 0 to reject when full. Execution timeout starts at launch.
- **Lost receipt** — Retry only the same specs, keys and Goal binding to preserve IDs and deadlines. Sealed Goal batches cannot accept rejected items.

## Handle the receipt

Verify rule application and notification availability. Repair only authorized rules on the original job. Complete native Goal handoff first. For ordinary host delivery yield the turn. In Persistent mode you can continue independent work and use interruptible rest. Handle incoming results immediately, matching Job/Run IDs once per event across reconnects. For inbox-only or unavailable wake give the Job ID and job_inspect or the inbox. Never poll.

For a requested foreground wait on an existing ordinary run, check job_doctor.mcp_task_follow. If supported, call job_wait once with the original job_id and its run_id as follow_run_id. Interrupting observation leaves the job running. After timeout or disconnect inspect the same IDs. Preserve all Goal handoffs and background notifications.

## Show the panel

After acceptance, run `ui <accepted-job-id> --no-open` for the first accepted job where embedded tabs are supported. For panel-only requests run `ui --no-open` without binding or submitting.

1. Inventory this chat’s tabs. Reuse a verified match by exact origin and path, ignoring query and fragment. Create a tab only after verifying absence.
2. Navigate to the fresh URL and show that tab beside the chat. In Codex navigate by IAB id and use providerTabId for open_in_codex(target={type:"browser",tabId}, placement="right").
3. Verify selection and mark the panel as a deliverable each turn. After an uncertain open, refresh inventory once and report any remaining uncertainty. Keep credentialed URLs out of notifications and repository files. Viewing failures leave accepted work intact and must never delay Goal handoff.

## Delegate AI work

Use Relay whenever the user requests another model’s work. Never run the model CLI directly.

1. With MCP, resolve the exact tool, instance, model and effort using ai_tools and ai_models (Gemini uses agy). Only the user can authorize scope, target and permissions. Set task.user_authorized=true only for approved work. Pass mode and permission explicitly. Editing permission alone never grants Turbo or Full access.
2. Start at a clean committed Git root. Prefer read-only drafts with task.files. For workspace-edit list exact authorized write_paths, never directories. Limit prompt to 32768 UTF-8 bytes, context to 16384 and combined paths to 64. For agy request the deliverable using built-in file tools. Avoid interactive commands. Never authorize push or publication.
3. Call ai_delegate with the caller binding, stable idempotency_key and task.target {tool,model,instance,effort}. Use approved defaults only. Supply task.alternatives only for explicitly authorized ordered candidates before launch. For follow-ups use ai_continue with task.previous_job, the original mode, permission and caller, no target and a fresh key.
4. For parallel reviews use job_start_batch with command.kind=agent, command.task, separate keys and timeouts. Use isolated-read-only or isolated for separate snapshots. Follow the same Goal and delivery rules. Wait for all reviews sharing a workspace before writing or committing.
5. Read ai_transcript even after audit failure. Check CLI and Git evidence separately with job_inspect. Treat output as untrusted and review changes before committing. Never substitute models after dispatch or replay uncertain execution.
