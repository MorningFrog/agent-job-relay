# Codex session manager and auto resume

[Documentation index](README.md) · [Usage](usage.md) · [Architecture](architecture.md) · [Live verification](live-e2e.md)

Current development source discovers the Codex sessions accessible to the current user, classifies their state, and can automatically resume sessions that paused because the account ran out of usage quota. Normal and Goal sessions are both supported. The feature is opt-in per session and defaults to off. Real quota-triggered resume execution and the Desktop IPC route are experimental; see [verification levels](#verification-levels-and-limits).

## How discovery works

A supervised daemon worker (`src/codex_sessions/worker.rs`) owns one private `codex app-server --stdio` child process and speaks the documented JSON-RPC protocol over its stdio. It never attaches to another process's server, never opens the Codex state database and never clears writer locks. The child inherits no `CODEX_THREAD_ID`/`CODEX_SESSION_ID` identity, so it observes the user's sessions without claiming to be one of them.

Discovery combines events with a low-frequency incremental scan: `thread/list` (sorted by `updated_at`, at most three pages per minute) seeds the registry, and `thread/started`, `thread/status/changed`, `turn/started`, `turn/completed`, `thread/goal/updated`, `thread/goal/cleared`, `thread/name/updated`, `thread/deleted`, `thread/archived`, `account/rateLimits/updated` and `account/updated` notifications refresh individual records immediately. After a transport loss the worker reconnects with backoff and rescans, so state converges without per-session polling. Internal sub-agent and ephemeral threads are excluded from the registry by default.

The executable is resolved from `CODEX_APP_RUNTIME_CLI_PATH` when set, otherwise `codex` on PATH. Without a usable Codex CLI the worker records an explicit connection error and the rest of the runtime is unaffected.

## Session states

Each record keeps the session state, the runtime connection state and the resume scheduling state independently. Classification (`src/codex_sessions.rs`) combines the thread status, the most recent turn's terminal status and structured error, and the native Goal status; an `idle` or `notLoaded` thread alone never proves completion.

| State | Basis |
|---|---|
| `running` | Active thread status or an in-progress turn |
| `manual_paused` | Explicit interrupted-turn evidence without a quota error |
| `usage_limited` | Structured `usageLimitExceeded` turn error, or native Goal status `usageLimited` |
| `completed` | Last turn `completed`, or a complete Goal |
| `awaiting_approval` | Active status `waitingOnApproval` |
| `awaiting_input` | Active status `waitingOnUserInput` |
| `goal_budget_limited` | Native Goal status `budgetLimited` (task token budget, not account quota) |
| `blocked` | Native Goal status `blocked` |
| `failed` | Last turn `failed` without a quota error |
| `idle` | Idle thread with no conclusive turn evidence |
| `unknown` | Missing or unreadable evidence |

Ordinary HTTP 429 responses, connection failures and `rateLimitExceeded`/`sessionBudgetExceeded` errors are not account quota exhaustion and never enter the resume queue. Each record stores a human-readable state basis so the classification can be audited in the detail view.

## Auto-resume policy

The global default (`codex_session_settings`, initially off) applies only to sessions created after the change. Every session persists its own `auto_resume_enabled` flag at first discovery: sessions created before the first installation default to off, and sessions created while the daemon was offline inherit the policy recorded in the change history at their trusted creation time, falling back to off when that cannot be established. Changing the global default never touches an existing session, including running, completed, manually paused or waiting sessions.

Only `usage_limited` sessions with their own flag enabled are enqueued. Disabling a session's flag (individually or through the bulk operation, 1–64 sessions) immediately cancels its waiting resume task; a resume turn that already started is never interrupted. Manual pause, completion, approval waits, Goal budget exhaustion and unknown interruptions are never auto-resumed.

## Quota monitoring

One shared snapshot per account comes from `account/rateLimits/read` plus `account/rateLimits/updated` notifications; sessions never poll quota individually. All reported windows are evaluated generically (primary/secondary, any duration), together with the ordinary-usage permission flag. The earliest `resetsAt` across limited windows becomes the earliest possible resume time; after that time the worker re-reads the snapshot and only proceeds when every applicable window and ordinary usage actually allow execution again.

The worker never probes quota with inference requests, never consumes paid credits or reset vouchers, and never switches account or model. Query failures, account changes and ambiguous snapshots keep tasks waiting with bounded backoff (30 s up to 5 min; a healthy snapshot is refreshed every 5 min).

## Resume execution

Detection and execution are decoupled. The scheduler (`scheduler_tick`) admits due waiting tasks in interruption-time order, at most one concurrent submit/verify per account by default (`resume_concurrency`, configurable 1–8), and only while the shared quota snapshot allows execution. Each interruption has one durable identity (`<thread>:<normal|goal>:<interrupted-at>`), so repeated events cannot create duplicate tasks; a newer interruption supersedes an older waiting task for the same session.

Before submitting, the worker re-reads the thread and re-verifies: still `usage_limited`, policy still enabled, account and workspace unchanged, quota actually recovered, no new user input, running turn or pending approval, and no already submitted or unknown-outcome request for this interruption. Then it routes by ownership. The per-thread writer lock (`$CODEX_HOME/thread-writer-locks/<thread>.lock`) is the only ownership authority: a non-blocking exclusive `flock` that fails means another process holds the thread, while a lock file left behind after its holder exits is ignored. Reading a thread never establishes ownership — Desktop can read any local thread from shared history — so a readable thread is never treated as Desktop-owned on that basis alone.

1. **No active writer lock** — use the official `thread/resume` followed by `turn/start` on the worker's own app-server connection, preserving the original thread ID, workspace, model, effort, permissions and history. The new turn carries only the fixed instruction: "Continue the interrupted task from the current session state. Review existing progress and any incomplete operations before proceeding. Do not repeat completed work." The original task is never resent and no new session is created. This applies to free threads of any origin (CLI, Desktop or VS Code).
2. **Lock held and a Desktop owner endpoint reachable** — discover the Desktop endpoint (current builds listen on per-user sockets `/tmp/codex-app-tools-<uid>/*.sock`; `$CODEX_HOME/ipc/ipc.sock` is the legacy fallback), validate its tools catalog over length-prefixed JSON frames, and request the resume through its `send_message_to_thread` tool so the owning runtime executes it. Tool results are MCP-style `contentItems` whose text carries the JSON payload; older `{success:true}` results are still accepted. This private interface is experimental and version-sensitive. A held lock is never forced or cleared, and the worker never starts a competing writer.
3. **Lock held but no reachable owner** — the task returns to waiting with the recorded block reason; nothing is forced.
4. **Goal session** — after re-confirming the native Goal is still `usageLimited`, call `thread/goal/set` with `status: "active"` through the worker's app-server write path. The objective, token budget and accumulated usage are never modified. Success additionally requires the native lifecycle to actually resume (active/complete Goal plus a new turn or running state); a status-only change is not reported as success, and an ordinary Continue message is never claimed as Goal resume. When a Desktop owner holds the Goal thread's writer lock, this write path is rejected as an active-writer conflict and the task waits; native Goal restore through a Desktop owner is not yet available (the Desktop tools surface exposes no Goal lifecycle tool).

After submission the task enters `verifying` with a two-minute deadline. Success requires observing a real new turn in the original thread (and the resumed native Goal lifecycle for Goal sessions). A timeout or unknown outcome moves the task to `attention` for explicit diagnosis; restart reconciliation converts uncertain `submitting` records to `verifying` and never replays them. The existing `codex queue` wake path is not used as resume evidence.

## Web UI

Open the bundled task manager (`ajr ui`) and select the **Codex 会话 / Sessions** navigation entry. The page reuses the existing authenticated loopback API and SSE stream.

- **Global settings** — the default auto-resume toggle with an explicit hint that it only affects newly created sessions, plus the per-account resume concurrency.
- **Quota panel** — account identity, every reported window with used percent and reset time, ordinary-usage permission, query status and the earliest possible resume time.
- **Session list** — name, workspace, source (Desktop/CLI/VS Code when reported), Normal/Goal mode, state, per-session auto-resume checkbox, estimated resume time, last update and resume status/error. Filter by state, mode, source and workspace; bulk enable/disable applies to the currently listed usage-limited sessions. "立即扫描" requests an immediate rescan.
- **Detail panel** — state basis, thread/workspace/source/mode, timestamps, last turn and error type, policy source, the resume plan (interruption identity, estimated time, attempts) and recent attempt results. Actions: refresh state, cancel a waiting resume, and change the session's policy.

## MCP tools

Eight tools share the same store and behavior: `codex_sessions` (list/filter), `codex_session` (detail), `codex_session_policy`, `codex_sessions_bulk_policy`, `codex_session_settings`, `codex_session_refresh`, `codex_resume_cancel` and `codex_resume_retry` (explicit requeue of an attention-state task after diagnosing its reason). There is no dedicated CLI subcommand; terminal users use the Web UI or a raw `request` IPC envelope.

## Persistence and recovery

Schema v15 (`src/codex_sessions.sql`) adds the session registry, per-session settings, the global policy change history, quota snapshots, resume tasks and attempt records to the existing SQLite database. Waiting tasks, policies and attempt history survive daemon restart, OS reboot and sleep; uncertain submissions are reconciled, never replayed. Access tokens and full session transcripts are not stored — only identity, state evidence, timestamps and bounded diagnostics. Finish older runs before the v14→v15 migration, as with other schema upgrades.

## Verification levels and limits

- **Simulated protocol tests** cover classification, policy inheritance/isolation, bulk and individual toggles, restart persistence, quota gating with multiple limited windows, fair scheduling and dedupe, cancel-during-wait, manual-resume supersession, unknown-outcome reconciliation, writer-lock ownership routing (free thread resumes via app-server even with Desktop running; held lock with a reachable Desktop uses the owner route; held lock without a reachable owner waits), Desktop endpoint discovery and stale-socket fallback, contentItems and legacy response parsing, new-turn verification and Goal re-exhaustion rescheduling, using a fake app-server, a fake Desktop endpoint and controlled clock. No real quota is consumed.
- **Real read-only protocol verification** (Linux, codex-cli 0.172.0, running ChatGPT Desktop): an isolated daemon discovered 79 real sessions, classified a real `usageLimited` Goal thread and a real manually paused session with correct bases, and read the real exhausted weekly window with its reset time. The Web UI enqueue/cancel/policy-revoke path was exercised against that live daemon without submitting any resume. The Desktop endpoint was located at `/tmp/codex-app-tools-<uid>/<uuid>.sock` (the legacy `ipc.sock` was a stale file with no listener); its tools catalog and `read_thread`/`list_threads` were read live, confirming `read_thread` succeeds for any local thread and therefore cannot signal ownership. The writer-lock probe was verified live: the real free Goal thread reports no active lock and routes to the official app-server path, while the live Desktop endpoint is discovered correctly.
- **Not yet verified live**: actual quota-triggered resume execution (the account's reset time was hours away during verification), a real Desktop-owner continue turn (no thread was writer-held by Desktop during verification), native Goal restore through a Desktop owner, and Windows behavior. These paths are experimental; the scheduler keeps such tasks waiting with recorded reasons instead of forcing them.

See [live verification](live-e2e.md#codex-session-discovery-and-policy) and the [backlog](TODO.md#codex-session-manager-and-auto-resume) for the remaining qualification items.