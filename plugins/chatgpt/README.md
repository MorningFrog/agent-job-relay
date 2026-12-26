# AgentJobRelay for ChatGPT Desktop / Codex

Self-hosted experimental plugin marketplace (independent of OpenAI's official directory). Requires a local **Linux x86_64 (glibc)** or **Windows x86_64** executor, **Node.js 20+/npm**, **Codex CLI**, and **Git** on `PATH` (use the [Release ZIP route](https://github.com/MorningFrog/agent-job-relay/blob/main/docs/installation.md#install-from-a-github-release-zip) if Git is unavailable). No Rust compiler or install scripts are needed.

## Install

```bash
npm install --global --ignore-scripts --registry=https://registry.npmjs.org agent-job-relay-runtime@latest
ajr update
```

Restart or reconnect ChatGPT Desktop / Codex, enable **AgentJobRelay**, and select `agent-job-relay@agent-job-relay` in a local chat. Ask it to call `job_doctor` to confirm MCP connectivity. In PowerShell, use `npm.cmd` and `ajr.cmd`.

## Agent guidance

Run `ajr instructions` for the installed workflow index. Read the JSON `workflow` field and append the relevant topic, such as `ajr instructions delegate`. See the [agent quick start](https://github.com/MorningFrog/agent-job-relay/blob/main/docs/usage.md#agent-quick-start) and [MCP tools by purpose](https://github.com/MorningFrog/agent-job-relay/blob/main/docs/commands.md#mcp-tools-by-purpose).

## How it works

- Both the MCP server and `relay` launcher share the persistent `codex` profile (`$XDG_STATE_HOME/agent-job-relay/codex` on Linux; `%LOCALAPPDATA%\AgentJobRelay\profiles\codex` on Windows), outside npm and plugin caches. Use `ajr ui` to open the embedded task manager.
- The plugin binds the initiating chat from its local terminal (never from the shared MCP process). Commands run with your OS permissions.
- On Windows, if Codex's cleanup Job Object blocks direct daemon startup, Relay uses an authenticated same-user local CIM bootstrap with no service or elevation (`AJR_WINDOWS_STARTUP=direct` disables it). Windows Desktop continuation is verified under Full access.
- ChatGPT Desktop same-chat continuation uses an experimental private host interface; host acceptance (`accepted_by_host`) does not confirm Agent execution, and Codex CLI is inbox-only.

## Update & uninstall

| Task | Preview | Apply |
|---|---|---|
| Update CLI and plugin | `ajr update --dry-run` | `ajr update` |
| Remove CLI and plugin | `ajr uninstall --dry-run` | `ajr uninstall` |

Restart/reconnect your host afterward. History, logs, and backups are always preserved. See [updating](https://github.com/MorningFrog/agent-job-relay/blob/main/docs/updating.md), [uninstalling](https://github.com/MorningFrog/agent-job-relay/blob/main/docs/uninstalling.md), and the [documentation index](https://github.com/MorningFrog/agent-job-relay/blob/main/docs/README.md).
