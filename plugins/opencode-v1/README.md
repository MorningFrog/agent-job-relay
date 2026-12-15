# AgentJobRelay for OpenCode V1

Experimental durable background jobs and persistent local services with completion routed back to the initiating OpenCode session via the public session API. Supports **Linux x86_64 (glibc)** and **Windows x86_64**, targets **OpenCode 1.19.4**, and bundles the matching `agent-job-relay-runtime` binary with no install scripts or Rust compiler required. OpenCode V2 and published macOS/ARM packages are unsupported (see [macOS development](https://github.com/MorningFrog/agent-job-relay/blob/main/docs/macos-arm64.md)).

## Install

Add the plugin to your project's `opencode.json` (preserving other plugins) and restart OpenCode:

```json
{
  "plugin": ["agent-job-relay-opencode-v1@latest"]
}
```

Do not configure a duplicate `agent_job_relay` MCP entry alongside this plugin.

## Everyday use

Ask OpenCode to run a long build/test suite or start a local preview web server in the background using AgentJobRelay. The plugin binds the real tool caller automatically, supports single (`job_start`) and batch (`job_start_batch`, 1–16 items) submission plus mid-run `AJR_PROGRESS` feedback rules, and routes notifications back to the initiating session.

- **State profile:** `$XDG_STATE_HOME/agent-job-relay/opencode` (Linux) or `%LOCALAPPDATA%\AgentJobRelay\profiles\opencode` (Windows), outside caches (override via `AJR_STATE_DIR` or plugin `stateDir`). Open the bundled Web UI anytime with `ajr opencode ui`.
- **Recovery & updates:** Refresh via OpenCode's package management after finishing active jobs and restart OpenCode. After a server restart, preview and apply `relay_recover` to restore notifications without rerunning commands. Removing the `opencode.json` entry disables the plugin while preserving history.

## Verification boundary

OpenCode 1.19.4 loader, MCP, caller binding, and completion loops are verified with a **simulated local model**. Real-provider sessions, restart recovery, and broader version testing are welcome—see [host plugins](https://github.com/MorningFrog/agent-job-relay/blob/main/docs/host-plugins.md), [mid-run feedback](https://github.com/MorningFrog/agent-job-relay/blob/main/docs/progress.md), and [contributing](https://github.com/MorningFrog/agent-job-relay/blob/main/CONTRIBUTING.md).
