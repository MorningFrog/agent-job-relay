# Host plugins and community verification

[Documentation index](README.md) · [Install](installation.md) · [Features & support](features.md)

One Rust/MCP runtime owns jobs, logs, outbox delivery, recovery, and leases; each host plugin supplies actual caller identity and translates completion notifications to its host API. For end-user setup, see [installation](installation.md).

## Verification matrix

| Host | Entry point | Verified | Still needed |
|---|---|---|---|
| ChatGPT Desktop / Codex | Online npm marketplace or offline bundle | Actual Codex CLI loader; v0.1.8 Linux & Windows Desktop MCP submission and same-chat continuation (Windows Full access) | Windows restricted mode, newer host versions, real multi-day renewal |
| OpenCode V1 | `plugins/opencode-v1/index.mjs` + core MCP | Actual Linux/Windows 1.19.4 loader, MCP submission, caller binding, and completion loop with simulated model | Real-provider/account sessions, server restart recovery, broader versions |
| OpenCode V2 | Planned (see [migration map](#opencode-v2-migration-map)) | Official V2 interfaces inspected | Implementation and actual V2 loader tests |
| Claude Code | `plugins/claude-code/` (manifest, MCP, skill, inbox binder) | Synthetic caller separation and shared-MCP submission checks | Actual Claude loader, `${CLAUDE_SESSION_ID}` substitution, and account-backed tests |

**Community help wanted (especially for Claude Code):** Please follow the reporting checklist in [CONTRIBUTING.md](../CONTRIBUTING.md).

## OpenCode V1 development setup

Targets **OpenCode 1.19.4** and `@opencode-ai/plugin` / `@opencode-ai/sdk` **1.19.4** (V1 singular `plugin` config—do not mix with V2). See the [V1 plugin guide](https://opencode.ai/docs/plugins/) and [SDK docs](https://opencode.ai/docs/sdk/).

To stage local candidate tarballs built via [release preparation](release.md):

```bash
npm install --prefix .tmp/host-plugins --cache .tmp/npm-cache --ignore-scripts --no-audit --no-fund \
  ./.tmp/release-candidate/agent-job-relay-runtime-*.tgz \
  ./.tmp/release-candidate/agent-job-relay-opencode-v1-*.tgz
```

Point your project's `opencode.json` to the staged entry URL, built executable, and a short persistent state directory outside caches:

```json
{
  "plugin": [["<staged-plugin-file-url>", {
    "executable": "<built-runtime-executable>",
    "stateDir": "<persistent-state-directory>"
  }]]
}
```

How it works:

- Configures `agent_job_relay` MCP and refuses a pre-existing `agent_job_relay` entry so duplicate MCP servers are never created.
- `tool.execute.before` reads the real `sessionID`, binds an owned private Unix socket / Windows named pipe bridge, and injects `spec.session` into `job_start` and `job_start_batch` (ignoring any model-supplied binding).
- Completion uses the public `client.session.promptAsync` API with stable metadata only (never raw output). After a server/plugin restart, preview and apply `relay_recover` to rebind notifications without rerunning jobs.

### Account-free OpenCode loader check

```bash
npm install --prefix .tmp/opencode-toolchain --cache .tmp/npm-cache --ignore-scripts --no-audit --no-fund \
  opencode-ai@1.19.4 @opencode-ai/plugin@1.19.4 @opencode-ai/sdk@1.19.4
python3 scripts/check_release.py --release .tmp/release-candidate \
  --opencode .tmp/opencode-toolchain/node_modules/opencode-linux-x64/bin/opencode
```

To check source batch admission directly after `cargo build`, run `python3 scripts/check_opencode_plugin.py --batch`. Both run completely isolated under `.tmp/` with a local simulated model and no provider account.

## Claude Code development framework

Follows the official [Claude plugin layout](https://code.claude.com/docs/en/plugins-reference), [MCP config](https://code.claude.com/docs/en/mcp#plugin-provided-mcp-servers), and [skill substitutions](https://code.claude.com/docs/en/skills#available-string-substitutions). Contributors with a Claude Code account can test locally with:

```bash
AJR_EXECUTABLE="$PWD/target/release/agent-job-relay" AJR_STATE_DIR="$PWD/.tmp/claude-live" \
  claude --plugin-dir "$PWD/plugins/claude-code"
```

The skill passes `${CLAUDE_SESSION_ID}` to `scripts/bind.mjs` (refusing unexpanded placeholders) and registers an **inbox-only** binding (`can_resume=false`). Automatic wake (e.g., via [hooks `asyncRewake`](https://code.claude.com/docs/en/hooks#run-hooks-in-the-background) or [MCP channels](https://code.claude.com/docs/en/channels-reference)) is intentionally not implemented until verified with real account-backed evidence.

Account-free local scaffold check:

```bash
python3 scripts/check_claude_scaffold.py --binary "$PWD/target/release/agent-job-relay"
```

## OpenCode V2 migration map

The official [OpenCode V2 plugin API](https://opencode.ai/v2/docs/build/plugins/) uses `@opencode/plugin`, `Plugin.define({id, setup})`, plural `plugins`, and `ctx.session.prompt`. Keep `bridge.mjs` host-independent and add a separate V2 entry tested against an actual V2 loader rather than treating V1 checks as V2 support.
