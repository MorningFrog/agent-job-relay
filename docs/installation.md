# Installation

[Documentation index](README.md) · [Features](features.md) · [Updating](updating.md) · [Troubleshooting](troubleshooting.md)

Published packages support **Linux x86_64 (glibc)** and **Windows x86_64** via npm and [GitHub Releases](https://github.com/MorningFrog/agent-job-relay/releases/latest). Online installation needs **Node.js 20+/npm** and network access—no Rust compiler, Python, or source build is required. macOS ARM64 is experimental and available through [development builds](macos-arm64.md); other ARM platforms and official plugin directories are unsupported.

| Installation route | Jump to |
|---|---|
| ChatGPT Desktop / Codex plugin (recommended) | [ChatGPT Desktop / Codex](#chatgpt-desktop--codex) |
| CLI and Web UI only | [Terminal and Web UI](#terminal-and-web-ui) |
| OpenCode V1 plugin (experimental) | [OpenCode V1](#opencode-v1) |
| ChatGPT Desktop / Codex without Git | [GitHub Release ZIP](#install-from-a-github-release-zip) |
| Relocatable native offline bundle | [Offline bundle](#quick-install-from-an-offline-bundle) |
| Source build or standalone MCP config | [Alternative routes](#alternative-installation-routes) |

Already installed? See [updating & repair](updating.md) or [uninstalling](uninstalling.md).

## Quick install the latest release

### ChatGPT Desktop / Codex

**Prerequisites:** Node.js 20+/npm (user-writable global prefix on `PATH`), Codex CLI, and Git on `PATH`; ChatGPT Desktop requires a local executor.

**Bash (Linux):**

```bash
npm install --global --ignore-scripts --registry=https://registry.npmjs.org agent-job-relay-runtime@latest
ajr update
```

**PowerShell (Windows):**

```powershell
npm.cmd install --global --ignore-scripts --registry=https://registry.npmjs.org agent-job-relay-runtime@latest
if ($LASTEXITCODE -ne 0) { throw "CLI installation failed" }
ajr.cmd update
if ($LASTEXITCODE -ne 0) { throw "Plugin installation failed" }
```

Expected: npm registers `ajr` and `agent-job-relay`, and `ajr update` installs the matching marketplace and `agent-job-relay@agent-job-relay` plugin (use `ajr update --dry-run` to preview). Existing local, ZIP, or modified marketplaces are preserved rather than overwritten.

Next steps:

1. Restart or reconnect ChatGPT Desktop / Codex.
2. In Desktop, open **Plugins**, enable **AgentJobRelay**, and select `agent-job-relay@agent-job-relay` in a local chat.
3. Ask the plugin to call `job_doctor` without submitting a job. Expected: the MCP call succeeds (an initially unbound chat is normal in shared-host mode).
4. Optionally try a harmless background task via [manual acceptance](manual-testing.md). Note that tool connectivity, host acceptance, and observed same-chat continuation are distinct results; Codex CLI provides an inbox without automatic model continuation.

In PowerShell, `.cmd` wrappers avoid execution-policy restrictions. A standalone Codex binary can be used instead of `codex.cmd`.

### Terminal and Web UI

For CLI and Web task manager use without a host plugin:

```bash
npm install --global --ignore-scripts --registry=https://registry.npmjs.org agent-job-relay-runtime@latest
ajr --version
ajr ui
```

Expected: prints the installed version and opens the bundled Web UI. Use `npm.cmd` and `ajr.cmd` in PowerShell if needed.

`ajr` defaults to the online `codex` profile; `ajr opencode <command>` selects OpenCode, and `agent-job-relay codex <command>` is the full equivalent.

### OpenCode V1

Add the plugin to `opencode.json` (preserving any existing plugins) and restart OpenCode:

```json
{
  "plugin": ["agent-job-relay-opencode-v1@latest"]
}
```

Expected: OpenCode loads the plugin and its exact matching native runtime automatically. Do not enable a second `agent_job_relay` MCP entry. `ajr update` does not manage OpenCode packages; see [OpenCode updates](updating.md#update-opencode-v1). OpenCode V1 is experimental (verified with actual loader and simulated model).

### Install from a GitHub Release ZIP

Use this route when Git is unavailable:

1. Install the global CLI with the `npm install --global ...` command above.
2. Download `agent-job-relay-marketplace-*.zip` and `SHA256SUMS` from the [latest GitHub Release](https://github.com/MorningFrog/agent-job-relay/releases/latest), verify the ZIP's SHA-256, and extract it to a stable directory.
3. Register the extracted directory containing `.agents/plugins/marketplace.json`:

```bash
codex plugin marketplace add <absolute-extracted-marketplace-directory>
codex plugin add agent-job-relay@agent-job-relay
```

Restart or reconnect the host and verify `job_doctor`. Keep the extracted directory for [later ZIP updates](updating.md#update-a-release-zip-marketplace); `ajr update` does not replace a local marketplace.

### Check the npm runtime without global install

```bash
npx --yes --ignore-scripts --registry=https://registry.npmjs.org --package=agent-job-relay-runtime@latest agent-job-relay --version
```

Expected: prints the latest published runtime version without starting a daemon or installing any host plugin.

## Profiles and existing installations

Persistent online profiles stay outside npm and host caches:

- **Linux:** `$XDG_STATE_HOME/agent-job-relay/<host>` (fallback `$HOME/.local/state/agent-job-relay/<host>`)
- **Windows:** `%LOCALAPPDATA%\AgentJobRelay\profiles\<host>`

Here `<host>` is `codex` or `opencode`. `--state-dir` overrides `AJR_STATE_DIR`, which overrides defaults. Native offline installations keep their own recorded profiles and are not migrated automatically. Keep the same launcher and profile across daily use and maintenance, and never enable duplicate MCP integrations.

## Quick install from an offline bundle

Open a terminal in the received native bundle directory:

```bash
./relay plugin install --dry-run
./relay plugin install --apply
```

Expected: preview lists the target native directory and local marketplace entry; `--apply` installs the runtime and registers the entry while preserving other plugins and refusing modified or foreign content. The bundle directory is no longer needed afterward.

Restart ChatGPT Desktop, open **Plugins**, select the local marketplace (named `agent-job-relay-local` / **AgentJobRelay Local** for a new marketplace), install/enable **AgentJobRelay**, and select `agent-job-relay@agent-job-relay-local` in a new local chat. Do not confuse it with the separate npm-backed `agent-job-relay@agent-job-relay` entry.

Verify the default installation locally:

```bash
AJR_INSTALL_ROOT="${XDG_DATA_HOME:-$HOME/.local/share}/agent-job-relay"
"$AJR_INSTALL_ROOT/relay" --version
"$AJR_INSTALL_ROOT/relay" doctor --client plugin --check-mcp
```

This checks local files and stdio MCP discovery; still call `job_doctor` in the host to verify host connectivity. Keep the managed installation directory intact because cached launchers point to it.

## Custom directories and stored data

| Setting | Default & override |
|---|---|
| Installation root | `$XDG_DATA_HOME/agent-job-relay` (or `$HOME/.local/share/agent-job-relay`); override with `plugin install --root` |
| Fresh native state | `--state-dir`, else `AJR_STATE_DIR`, else XDG/HOME state default |
| Existing native install/update state | Always retains the recorded installation profile |
| Ordinary CLI state | `--state-dir` → `AJR_STATE_DIR` → installed profile → XDG/HOME default |
| Marketplace config | `$HOME/.agents/plugins/marketplace.json`; override with `plugin install --config` |

Keep installation, state, bundle, and marketplace directories separate (never nested). Personal marketplaces must live inside `$HOME`. State directories require owner-only permissions, and Unix socket paths must be shorter than 104 bytes. Installation profiles store paths only—no credentials, chat IDs, or host sockets. See [security](security.md).

## Alternative installation routes

### Build a bundle from source

Follow the [source walkthrough](source-install.md) ([简体中文](source-install.zh-CN.md)) to build the frontend and Rust binary and export a self-contained native offline bundle (recipients need no Node.js or Rust).

### Install directly from a source build

```bash
AJR_INSTALL_ROOT="${XDG_DATA_HOME:-$HOME/.local/share}/agent-job-relay"
./target/release/agent-job-relay install --root "$AJR_INSTALL_ROOT" --dry-run
./target/release/agent-job-relay install --root "$AJR_INSTALL_ROOT" --apply
"$AJR_INSTALL_ROOT/relay" setup plugin --dry-run
"$AJR_INSTALL_ROOT/relay" setup plugin --apply
```

Unset unrelated `AJR_STATE_DIR` variables first. For existing installations, use the [profile-preserving update route](updating.md#update-a-native-local-or-offline-plugin). `cargo install --path .` only installs the raw binary and does not generate the plugin layout.

### Configure standalone MCP

Use this instead of enabling the plugin's MCP for the same host/profile:

```bash
"$AJR_INSTALL_ROOT/relay" setup codex --dry-run
"$AJR_INSTALL_ROOT/relay" setup codex --apply
```

Codex writes to `$CODEX_HOME/config.toml` (or `$HOME/.codex/config.toml`; override with `--config`). For generic `mcpServers` JSON files, use `setup json --config <absolute-file>`. Only the owned `agent-job-relay` entry is edited; other entries and comments are preserved. Restart the client afterward.

### Other hosts

For OpenCode development setups and the inbox-only Claude Code scaffold, see [host plugins](host-plugins.md).
