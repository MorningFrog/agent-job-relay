# Features and support

[Documentation index](README.md) · [Install](installation.md) · [Usage](usage.md) · [Limitations](limitations.md)

AgentJobRelay is a single-user local runtime for long-running commands and persistent background services initiated by an AI Agent or terminal. One Rust executable provides CLI, MCP, daemon, and runner modes; host plugins supply caller binding and notification delivery.

## Background execution and results

| Capability | Behavior |
|---|---|
| Explicit commands & local services | Run explicit `argv` or an explicit shell with a validated working directory, timeout, and idempotency key—suitable for long builds/tests as well as persistent local services (such as a preview web server that stays easy to inspect and stop cleanly) |
| Independent lifetime | A detached runner owns the workload; closing the chat, MCP client, terminal viewer, or browser does not stop it |
| Batch submission | Submit 1–16 independent specifications via CLI (`start-batch`) or MCP (`job_start_batch`) with per-item results and safe unchanged-key retries |
| Bounded FIFO queues | Wait up to 24 hours by default or use `--no-queue`. Relay 0.5.0+ provides [separate limits](usage.md#execution-slots-and-fifo-queue) per task type and remote target. |
| [Foreground progress](usage.md#follow-a-job-in-codex) | In Relay 0.3.0+, follow a specific run in one Codex tool call. Interrupt the wait independently of the job. |
| Goal waiting | Pause an active ChatGPT Desktop Goal with one scoped approval, deliver bounded intermediate updates when requested, and restore the original Goal on completion; see [Goal waiting](goal-waiting.md) |
| Remote execution & CI observation | Launch or attach to commands on a pinned remote runtime over authenticated stdio, forward remote runner alerts to the originating chat, or observe a fixed GitHub Actions attempt read-only; see [remote execution](remote-execution.md) |
| Durable results & logs | Separate Job/Run IDs, exit outcomes, events, byte cursors, and per-stream logs (16-MiB prefix plus four rotating 1-MiB recent segments with explicit gaps) |
| Controlled stopping | Graceful then forced process-tree cancellation with bounded observation, preserving terminal outcomes |
| Conservative recovery | Daemon restart reconciles stored work; uncertain launches are marked `orphaned` rather than replayed |

Commands run with your normal OS user permissions—AgentJobRelay is not a command sandbox and does not resume OS processes across machine reboots. See [usage](usage.md) and the [command reference](commands.md).

## Monitoring, search, and Web UI

CLI, MCP, and the embedded React + Vite Web UI share the same inspection, rule, search, and stop controls:

- **Embedded Web UI:** Enabled by default on authenticated loopback HTTP (`127.0.0.1`), with an English / Simplified Chinese header switcher, terminal-first output viewer, separate progress/feedback/rules/events tabs, and responsive layout for narrow chat side panels.
- **[Group controls](runtime-monitoring.md#review-and-stop-several-tasks)** — Relay 0.4.0+ groups displayed jobs by chat, filters by task type and stops reviewed Job/Run pairs together.
- **Persistent monitor rules:** Runner-owned literal output, silence, elapsed-time, structured progress (`AJR_PROGRESS` v1), and native remote-alert rules continue running even if the browser, chat, or daemon disconnects. See [monitoring & Web UI](runtime-monitoring.md) and [mid-run feedback](progress.md).
- **Search & diagnostics:** Full-history search across hot and archived jobs (`ajr search`), literal byte-offset log search (`ajr search-logs`), task-level notification status, and read-only recovery plans.
- **[Quota](usage.md#weekly-quota-reminders) (requires 0.2.0 or later):** Codex and Antigravity windows, configurable weekly surplus reminders, local history and optional desktop notifications.
- **Codex session manager (experimental):** Auto-discovered Codex session registry (11 states), shared account quota monitoring, opt-in per-session auto-resume after quota resets, and a durable new-chat prompt/image queue. See [Codex sessions](codex-sessions.md).
- **[Doc and skill improvements](insights.md)** — In the source build, summarize one Codex session, review what an AI tool would receive and accept or adjust suggestions. Editing files and merging Git changes each require explicit approval.

## Session-bound notifications

Jobs, sessions, and deliveries have independent lifetimes. Each notification targets the exact initiating session; shared MCP never infers a caller from its own process environment or guesses a recent chat. Durable deliveries retain IDs, attempt history, and expiry across retries and same-chat recovery without ever rerunning commands.

Job completion, inbox recording (`notification_recorded`), host acceptance (`accepted_by_host`), and observed Agent continuation are separate outcomes. No adapter automatically records `confirmed_resumed`. See [notification recovery](usage.md#recover-notifications), [host plugins](host-plugins.md), and [protocol](protocol.md#delivery).

## Automatic maintenance and backups

The daemon automatically archives eligible completed history according to age, hot-job count, and log budgets, rotates verified local backups, and enforces configurable disk-pressure warnings (default 512 MiB) and new-admission refusals (default 64 MiB) without interrupting active jobs. History and log queries transparently include archived records, and explicit restore verifies a backup into a new profile without replaying work. See [data maintenance](data-maintenance.md).

## Platform and host support

| Platform or host | Status | Notes and evidence boundary |
|---|---|---|
| Linux x86_64 (glibc) | Published | Native runtime, CLI/MCP/Web, and npm/offline packages |
| Windows x86_64 | Published | Native runtime, private IPC, Job Objects, and automatic daemon startup (local policy can restrict the daemon-only CIM fallback) |
| ChatGPT Desktop (Linux / Windows) | Verified (experimental API) | Same-chat continuation via a private host interface; Windows verified with Full access; see [live evidence](live-e2e.md) |
| Codex CLI | Supported (inbox-only) | MCP tools and durable notification inbox; no automatic model continuation |
| Claude Code | Scaffold (inbox-only) | Source scaffold with synthetic checks; actual loader and account-backed testing need community help |
| macOS ARM64 (Apple Silicon) | Experimental (dev build) | Task continuation user-verified on 0.1.28; available via cross-build/source only; see [macOS development](macos-arm64.md) |
| Intel macOS / other ARM | Unsupported | Portable compilation does not establish native runtime support |

Online distribution uses npm and a self-hosted marketplace (independent of official plugin directories); independent OS installers are cancelled. See [implementation status](IMPLEMENTATION_STATUS.md), [live verification](live-e2e.md), [limitations](limitations.md), and [security](security.md).
