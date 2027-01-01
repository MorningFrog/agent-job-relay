<div align="center">
<img src="./assets/icons/agent-job-relay.svg" alt="icon" width="200"/>
<h1>AgentJobRelay</h1>

Stop wasting AI tokens waiting for long-running jobs.

别再把 AI Token 浪费在等待耗时任务上。

English | [简体中文](README.zh-CN.md)
</div>

AgentJobRelay runs long-running commands and persistent background services independently of your AI chat session, keeps durable logs and results, and notifies your originating chat when the host supports it—no polling loops required.

## Key features

- **Durable background jobs & local services:** Run builds, tests, training, data processing, or persistent local services (such as a preview web server started to demonstrate a web page) so they keep running after a chat or viewer closes and remain easy to inspect and cleanly stop later.
- **[Live progress in Codex](docs/usage.md#follow-a-job-in-codex) (Relay 0.3.0+):** Follow an existing job in one foreground tool call. Interrupt the wait without stopping the job.
- **Same-chat notifications:** Route results and alerts back to the originating chat. Relay 0.3.2+ supports waiting in the same turn in [Codex Persistent mode](docs/usage.md#use-codex-persistent-mode). Only an active native Goal requires a pause.
- **Goal waiting & mid-run feedback:** Pause an active ChatGPT Desktop Goal with one scoped approval while tasks run, receive bounded stage/step/metric or threshold updates mid-run, and restore the original Goal when work finishes. See [Goal waiting](docs/goal-waiting.md) and [mid-run feedback](docs/progress.md).
- **Batch submission, DAG workflows, and queues** — Submit 1–16 independent jobs or atomic DAG workflows with multi-predecessor `after` dependencies and merged completion wakes, and retry individual items safely. Relay 0.5.0+ adds [separate queues and adjustable limits](docs/usage.md#execution-slots-and-fifo-queue) by task type and remote target.
- **[Task manager](docs/runtime-monitoring.md)** — View live output, search history and retained logs, configure monitoring rules and stop jobs from the CLI or Web UI (English and Simplified Chinese). With Relay 0.4.0+, [group jobs by chat, filter by type and stop selected runs together](docs/runtime-monitoring.md#review-and-stop-several-tasks).
- **Remote tasks & CI observation:** Launch or attach to commands on a pinned remote runtime over SSH/stdio, forward remote alerts to your chat, or observe an existing GitHub Actions attempt read-only. See [remote execution](docs/remote-execution.md).
- **[Quota reminders](docs/usage.md#weekly-quota-reminders) (requires 0.2.0 or later):** Compare Codex and Antigravity quota windows and set multiple reminders by time to weekly reset and remaining percentage.
- **Codex session recovery (experimental):** Automatically continue opted-in chats after account quota resets, or queue prompts and images for new ordinary or Goal chats while quota is exhausted. See [Codex sessions](docs/codex-sessions.md).
- **[Local AI delegation](docs/ai-delegation.md) (requires 0.1.34 or later):** Discover models in Codex, Antigravity and Claude Code. With user authorization, hand off work to an independent CLI session and inspect the result. Claude discovery requires the optional Agent SDK. Git checks run after execution.
- **[Doc and skill improvements](docs/insights.md)** — Pick a Codex session to summarize locally or preview what to share for AI suggestions. Accepting a suggestion leaves files untouched. Review and authorize edits separately. Requires Relay 0.8.0+ for the redesigned Web flow (0.6.0+ for `ajr insights`).
- **Automatic data maintenance:** Archives completed history, rotates verified local backups, and guards against low disk space while preserving history and active work. See [data maintenance](docs/data-maintenance.md).

## Quick start

Online installation requires **Node.js 20+/npm** and network access, with npm's global bin directory on `PATH`. ChatGPT Desktop / Codex also needs **Codex CLI 0.180.0+** and **Git** (Desktop requires a local executor). No Rust compiler is needed. See [Installation](docs/installation.md) for PowerShell commands, GitHub Release ZIPs, offline bundles, and [source builds](docs/source-install.md).

### ChatGPT Desktop / Codex

```bash
npm install --global --ignore-scripts --registry=https://registry.npmjs.org agent-job-relay-runtime@latest
ajr update
```

1. Restart or reconnect ChatGPT Desktop / Codex.
2. Open **Plugins**, enable **AgentJobRelay**, and select `agent-job-relay@agent-job-relay` in a local chat.
3. Ask the Agent to call `job_doctor` to verify MCP connectivity.

### Terminal & Web UI only

```bash
npm install --global --ignore-scripts --registry=https://registry.npmjs.org agent-job-relay-runtime@latest
ajr ui
```

`ajr` targets the online ChatGPT/Codex profile by default.

## Everyday use

### In your Agent

Select **AgentJobRelay** in a local chat and describe what you want in plain language—no binary paths or session IDs needed:

> Run this project's test suite in the background and tell me when it finishes.

> Start a local preview web server for this demo page using AgentJobRelay so we can easily stop it when done.

> Use AgentJobRelay to ask Gemini 4 Neon High for a read-only rewrite of the README and UI text. Wait for all drafts before editing.

> Open AgentJobRelay's task manager so I can watch the running tasks.

The plugin binds the initiating chat, submits the task and opens the task manager beside the chat when supported. It can yield or continue independent work in Persistent mode. Agents can read the installed workflow with `ajr instructions`. For long tasks, you can ask for milestone updates or specify "only notify at the end." See [example prompts](docs/test-prompts.md) ([简体中文](docs/test-prompts.zh-CN.md)) and the [usage walkthrough](docs/usage.md).

### Command line & Web UI

```bash
ajr ui                                             # Open the bundled Web UI (EN / 简体中文)
ajr start --title "Project checks" -- cargo check  # Submit a background job
ajr list                                           # List jobs oldest first
ajr inspect <job-id>                               # Inspect status, rules, and output tail
ajr logs <job-id> --follow                         # Follow stdout/stderr (Ctrl-C stops viewer only)
ajr search --text "tests" --status failed          # Search hot and archived history
ajr stop <job-id>                                  # Gracefully stop a job or local service
```

The first submission starts the background daemon automatically. In the Web UI, switch between English and Simplified Chinese from the header, view terminal output live, manage persistent monitor rules, and access **Codex sessions → Deferred messages** to queue prompts and images while quota is exhausted. See the [command reference](docs/commands.md) and [monitoring guide](docs/runtime-monitoring.md).

> **Good to know:** Commands run with your normal OS user permissions (this is not a sandbox). Job completion, host acknowledgement (`accepted_by_host`), and observed Agent continuation are distinct states—see [limitations](docs/limitations.md) and [security](docs/security.md).

## Update & uninstall

Before updating Relay, check `codex --version`. Relay compares only major, minor and patch numbers, so all **0.180.0** prereleases qualify. If the numeric version is below **0.180.0**, run `codex update` first. Then use the commands below for the online installation.

| Action | Preview | Apply |
|---|---|---|
| Update CLI & plugin | `ajr update --dry-run` | `ajr update` (add `--pre-release` for `rc` builds) |
| Remove CLI & plugin | `ajr uninstall --dry-run` | `ajr uninstall` |

Restart or reconnect your host afterward. `ajr uninstall` always retains task history, logs, and backups, and refuses to remove the runtime while jobs are active unless you pass `--force` to stop them first. See [updating](docs/updating.md) (including offline bundles and CLI versions older than 0.1.14) and [uninstalling](docs/uninstalling.md).

## Platform & host support

| Platform / Host | Status | Notes |
|---|---|---|
| Linux x86_64 (glibc) | Published | Native runtime, CLI, MCP, bundled Web UI, and npm/offline packages |
| Windows x86_64 | Published | Native runtime with automatic local daemon startup; Desktop continuation verified with Full access |
| macOS ARM64 (Apple Silicon) | Experimental | Task continuation user-verified on 0.1.28; available via [development build](docs/macos-arm64.md) only |
| ChatGPT Desktop (Linux / Windows) | Verified (experimental API) | Same-chat continuation via a private host interface; see [live evidence](docs/live-e2e.md) |
| Codex CLI | Supported (inbox-only) | Full MCP tools and durable inbox; no automatic model continuation |
| Claude Code | Scaffold (inbox-only) | Community testing and PRs welcome; no automatic continuation yet |

Intel macOS and other ARM platforms are not supported. See [features & support](docs/features.md) and [live verification](docs/live-e2e.md) for version-specific evidence.

## Documentation

Browse the full **[Documentation Index / 文档导航](docs/README.md)**, or jump straight to a guide:

| I want to… | Guide |
|---|---|
| Install, configure Windows, or build from source | [Installation](docs/installation.md), [Windows](docs/windows.md), [Source install](docs/source-install.md) ([简体中文](docs/source-install.zh-CN.md)) |
| Run jobs, batch work, remote tasks, or Goal waits | [Usage](docs/usage.md), [Commands](docs/commands.md), [Goal waiting](docs/goal-waiting.md), [Remote tasks](docs/remote-execution.md) |
| Monitor output, set rules, or manage Codex sessions | [Monitoring & Web UI](docs/runtime-monitoring.md), [Mid-run feedback](docs/progress.md), [Codex sessions](docs/codex-sessions.md) |
| Turn lessons from a Codex chat into documentation or skill updates | [Doc and skill improvements](docs/insights.md) ([简体中文](docs/insights.zh-CN.md)) |
| Try ready-to-copy prompts | [English prompts](docs/test-prompts.md) · [简体中文提示词](docs/test-prompts.zh-CN.md) |
| Update, uninstall, back up, or troubleshoot | [Updating](docs/updating.md), [Uninstalling](docs/uninstalling.md), [Data maintenance](docs/data-maintenance.md), [Troubleshooting](docs/troubleshooting.md) |
| Check support boundaries, status, or history | [Features](docs/features.md), [Limitations](docs/limitations.md), [Status](docs/IMPLEMENTATION_STATUS.md), [Live evidence](docs/live-e2e.md), [Roadmap](docs/TODO.md), [Changelog](CHANGELOG.md) |
| Contribute, test, or inspect design | [Contributing](CONTRIBUTING.md), [Testing](docs/testing.md), [Architecture](docs/architecture.md), [Protocol](docs/protocol.md), [Security](docs/security.md), [Release guide](docs/release.md) |

## Contributing & license

Community testing and pull requests are welcome—especially for Claude Code and additional host versions. Packages are distributed via npm and a self-hosted marketplace (independent of official plugin directories). Licensed under [MIT](LICENSE).
