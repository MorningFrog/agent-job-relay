# Windows native runtime

[Documentation index](README.md) · [Install](installation.md) · [Updating](updating.md) · [Uninstalling](uninstalling.md)

The Windows x86_64 native runtime supports durable background execution, bounded logs, Job Object process-tree cleanup, private SID/DACL named pipes, automatic daemon startup, MCP, independent monitor rules, and the embedded Web UI. ChatGPT Desktop same-chat continuation is verified with Full access; Codex CLI provides tools and an inbox without automatic continuation. See [live verification](live-e2e.md#windows-chatgpt-desktop).

## Install the latest published package

In PowerShell with **Node.js 20+/npm**, **Codex CLI**, and **Git** on `PATH`:

```powershell
npm.cmd install --global --ignore-scripts --registry=https://registry.npmjs.org agent-job-relay-runtime@latest
if ($LASTEXITCODE -ne 0) { throw "CLI installation failed" }
ajr.cmd update
if ($LASTEXITCODE -ne 0) { throw "Plugin installation failed" }
```

Restart or reconnect ChatGPT Desktop / Codex, enable **AgentJobRelay**, and call `job_doctor`. For CLI/Web UI only, omit `ajr.cmd update` and run `ajr.cmd ui`. OpenCode uses `agent-job-relay-opencode-v1@latest` in `opencode.json`. Published npm packages bundle a static MSVC executable—no Rust or Visual Studio is needed on recipient machines.

Default online profiles live under `%LOCALAPPDATA%\AgentJobRelay\profiles\codex` (or `opencode`), outside npm and host caches.

## Install from a Windows offline bundle

Open PowerShell inside the received Windows bundle directory:

```powershell
.\relay.cmd plugin install --dry-run
.\relay.cmd plugin install --apply
$ajrInstall = Join-Path $env:LOCALAPPDATA 'AgentJobRelay\plugin'
& "$ajrInstall\relay.cmd" --version
& "$ajrInstall\relay.cmd" doctor --client plugin --check-mcp
```

Default native installation root is `%LOCALAPPDATA%\AgentJobRelay\plugin`, with state at `%LOCALAPPDATA%\AgentJobRelay\state`. Restart the host, enable the local plugin, and verify `job_doctor` in chat.

## Current-chat binding permissions

ChatGPT Desktop binding runs `relay.cmd session connect --brief` inside the initiating chat's terminal, which requires access to that host's local named pipe and peer process identity under the host's [Windows sandbox rules](https://learn.chatgpt.com/docs/windows/windows-sandbox).

- **Verified mode:** User-selected **Full access** works without Windows administrator elevation or pipe-permission edits.
- **Restricted mode:** Terminal binding may fail with access denied; if policy permits, the Agent may request single-command authorization for that exact binding command (still unverified live). Never alter pipe permissions or borrow another terminal's identity.

## Build from source on Windows

With Node.js 24/npm, stable Rust MSVC, and Visual Studio C++ build tools:

```powershell
npm ci --prefix web --ignore-scripts --no-audit --no-fund
npm run build --prefix web
cargo build --release --locked
.\target\release\agent-job-relay.exe plugin pack --output "$PWD\.tmp\windows-bundle" --apply
```

## Run and inspect a task

```powershell
$ajr = Join-Path $env:LOCALAPPDATA 'AgentJobRelay\plugin\bin\agent-job-relay.exe'
$submitted = & $ajr start --cwd "$PWD" --shell 'Start-Sleep -Seconds 2; Write-Output background-ok' | ConvertFrom-Json
& $ajr wait $submitted.job.job_id --seconds 5
& $ajr logs $submitted.job.job_id
```

Explicit `argv` follows `--`; batch files require an explicit `cmd` shell. Default `--shell` on Windows is PowerShell.

## Automatic startup

Normal use needs no manual `daemon start`, login startup task, service, or administrator privileges. The first submission or registration starts the daemon on demand:

1. Relay attempts native detached creation first and verifies complete Job Object breakaway before resuming the process.
2. If a host cleanup Job Object (such as Codex MCP) blocks breakaway, Relay automatically uses local Windows PowerShell/CIM to launch a bounded helper of the same binary, mutually authenticating process instance, image, SID, integrity level, privileges, and private pipe ACL before transferring the caller's environment in memory. No scheduled task, service, or elevation is created.
3. Inspect `daemon_launch_method` (`windows_native`, `windows_cim`, or `foreground`) via `ajr doctor`. Set `AJR_WINDOWS_STARTUP=direct` to disable CIM fallback.

If local policy blocks CIM, run the exact `outside_terminal_command` printed by diagnostics in an external PowerShell window (or for a default offline install):

```powershell
& "$ajrInstall\relay.cmd" daemon start --install-root $ajrInstall
```

## Update, recover, and remove

Windows may hold file locks on loaded executables. Always finish active jobs and close host MCP processes before replacing Windows package or native executable files:

- **Online:** `ajr.cmd update` / `ajr.cmd uninstall` (note that Windows self-update/self-removal with loaded images remains separately unqualified).
- **Offline:** Run `plugin install --root <original-install> --from <new-bundle>` from the new bundle, or `plugin repair --path <exact-dir>` after releasing a file lock if an operation was interrupted.

See [updating](updating.md), [uninstalling](uninstalling.md), and [ADR 0011](adr/0011-windows-native-runtime.md) / [ADR 0012](adr/0012-windows-on-demand-bootstrap.md).

## Execution boundaries

Runner-owned Job Objects contain workloads and terminate descendants on cancellation, timeout, or runner death (console Ctrl-Break is best effort before forced termination). State directories and named pipes enforce owner-only SID/DACL permissions and reject reparse points/junctions.
