# AgentJobRelay Runtime

Shared native Rust/MCP executable and bundled React + Vite task manager for AgentJobRelay's ChatGPT Desktop / Codex and OpenCode V1 plugins. Supports **Linux x86_64 (glibc)** and **Windows x86_64** with **Node.js 20+/npm**—no Rust compiler, install script, secondary download, or system service required. Experimental macOS ARM64 binaries are available via [development builds](https://github.com/MorningFrog/agent-job-relay/blob/main/docs/macos-arm64.md).

## Install

**ChatGPT Desktop / Codex (CLI + plugin):**

```bash
npm install --global --ignore-scripts --registry=https://registry.npmjs.org agent-job-relay-runtime@latest
ajr update
```

Requires Codex CLI and Git on `PATH`. Restart or reconnect Desktop/Codex and select **AgentJobRelay** in a local chat. (In PowerShell, use `npm.cmd` and `ajr.cmd`.)

**Terminal & Web UI only:**

```bash
npm install --global --ignore-scripts --registry=https://registry.npmjs.org agent-job-relay-runtime@latest
ajr --version
ajr ui
```

For OpenCode, install `agent-job-relay-opencode-v1@latest` in `opencode.json` instead.

## Everyday use

```bash
ajr start --shell 'echo hello'
ajr list
ajr ui
```

`ajr` targets the online `codex` profile by default (`ajr opencode` selects OpenCode; full command `agent-job-relay codex`). Persistent profiles live under `$XDG_STATE_HOME/agent-job-relay/<host>` (Linux) or `%LOCALAPPDATA%\AgentJobRelay\profiles\<host>` (Windows), outside npm and host caches. Commands run with your OS permissions, and the bundled Web UI uses authenticated loopback access (`127.0.0.1`).

## Update & uninstall

| Task | Preview | Apply |
|---|---|---|
| Update CLI and online plugin | `ajr update --dry-run` | `ajr update` |
| Update CLI only | `ajr update --cli-only --dry-run` | `ajr update --cli-only` |
| Remove CLI and online plugin | `ajr uninstall --dry-run` | `ajr uninstall` |
| Remove CLI only | `ajr uninstall --cli-only --dry-run` | `ajr uninstall --cli-only` |

All routes preserve task history, logs, and backups. Active jobs block removal unless `--force` is passed to stop them first, and Windows package replacement or incompatible schema upgrades require finished jobs first. For details, recovery, and support limits, see the [documentation index](https://github.com/MorningFrog/agent-job-relay/blob/main/docs/README.md), [updating](https://github.com/MorningFrog/agent-job-relay/blob/main/docs/updating.md), and [uninstalling](https://github.com/MorningFrog/agent-job-relay/blob/main/docs/uninstalling.md).

## Development

This source directory contains no prebuilt binary. Build the frontend and Rust release binary, then pack a candidate with `python3 scripts/prepare_release.py --binary target/release/agent-job-relay --output .tmp/release-candidate`. See [source install](https://github.com/MorningFrog/agent-job-relay/blob/main/docs/source-install.md) and the [release guide](https://github.com/MorningFrog/agent-job-relay/blob/main/docs/release.md).
