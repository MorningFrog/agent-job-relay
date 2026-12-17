# Host plugins and community verification

[Documentation index](README.md) · [Install](installation.md) · [Features & support](features.md)

One Rust/MCP runtime owns jobs, logs, outbox delivery, recovery, and leases; each host plugin supplies actual caller identity and translates completion notifications to its host API. For end-user setup, see [installation](installation.md).

## Verification matrix

| Host | Entry point | Verified | Still needed |
|---|---|---|---|
| ChatGPT Desktop / Codex | Online npm marketplace or offline bundle | Actual Codex CLI loader; v0.1.8 Linux & Windows Desktop MCP submission and same-chat continuation (Windows Full access) | Windows restricted mode, newer host versions, real multi-day renewal |
| Claude Code | `plugins/claude-code/` (manifest, MCP, skill, inbox binder) | Synthetic caller separation and shared-MCP submission checks | Actual Claude loader, `${CLAUDE_SESSION_ID}` substitution, and account-backed tests |

**Community help wanted (especially for Claude Code):** Please follow the reporting checklist in [CONTRIBUTING.md](../CONTRIBUTING.md).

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
