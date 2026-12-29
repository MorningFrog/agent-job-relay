# Workflow insights and proposal ledger

[Documentation index](README.md) · [AI delegation](ai-delegation.md) · [Codex sessions](codex-sessions.md) · [ADR 0027](adr/0027-workflow-insights-proposal-ledger.md)

AgentJobRelay can monitor local Codex sessions through its existing `codex app-server` connection, deterministically extract high-signal workflow deltas, distill documentation and skill improvement proposals via read-only AI delegation, and apply approved proposals in unified grouped batches.

## How it works

1. **Deterministic extraction (`src/insights/extractor.rs`):** Reads incremental turns and items via cursor-watermarked `thread/turns/list` and `thread/items/list` (`deferOutput:{}`), correlates Relay job outcomes, and inspects workspace `TODO.md` and `docs/` sizes without transferring raw command logs.
2. **Configurable trigger policies:** Evaluates typed trigger rules (schedule interval gated on new activity, turn/idle milestones, context compaction count, case-insensitive user steering keywords, repeated command failures, sleep/poll thrash, and `TODO.md` bloat) with per-policy scope (`global`, `allowlist`, `denylist`), cooldowns, daily run caps, and a remaining-quota floor.
3. **Read-only Stage-2 distillation (`staging.rs`):** Builds a private, bounded staging directory containing `digest.json`, `targets.json`, `existing_proposals.json`, and capped text copies of relevant `AGENTS.md`, `TODO.md`, `README.md`, and registered `SKILL.md` / `references/*.md` files (prioritizing `SKILL.md` manifests before references). Runs through `CommandSpec::Agent` in `read-only` mode with SHA-256 snapshot verification so live workspaces are never touched or required to be clean. Strict fail-closed JSON validation parses proposals, records distiller tool and model provenance on both digests and proposals, and merges duplicate `(target_root, target_path, topic_slug)` evidence while respecting rejected-proposal suppression.
4. **Unified approval, dispatch, and checked merge:** In the Web UI (**Workflow insights**) or CLI (`ajr insights`), review evidence and model provenance, choose live AI tools and models discovered from `/api/ai` across policy editors, digest scans, and dispatch drawers, edit or re-route targets inline, and approve multiple proposals at once. Dispatch automatically groups proposals by target root so each Git repository or non-Git doc root receives one unified prompt: Git repositories default to an isolated Git worktree (`isolated`), and non-Git doc roots use SHA-256 snapshot verification restricted to explicit `write_paths`. Applied worktrees expose an explicit user-triggered **Merge from worktree** action (`ajr insights merge`) that refuses to run if the target repository is dirty or an active Codex turn holds an overlapping workspace.

## Safeguards and defaults

- **Zero auto-enabled policies on upgrade:** Built-in starter presets (`daily-workflow-digest`, `friction-watchdog`, `steering-and-milestones`) install disabled and in `digest_only` mode until explicitly enabled.
- **Explicit policy authorization:** Switching a policy to `auto_distill` pins a read-only AI tool/model and requires explicit `authorize_auto_distill` confirmation. Automated background runs never receive write permissions.
- **Capacity and quota protection:** Background auto-distillation is capped to **1 concurrent slot** so interactive AI delegations are never starved, and pauses (`skipped_quota`) whenever the configured provider's fresh remaining quota falls below the policy floor (default 20%).
- **Read-only MCP surface:** `insights_proposals`, `insights_digests`, and `insights_policies` expose strictly read-only SQLite inspection so agents can review staged items without self-approving or mutating policies.

## Quick start (CLI and Web UI)

Run `ajr ui` and select **Workflow insights**. Under **Trigger policies**, the three starter presets follow the interface language. Switching languages leaves saved policies unchanged.

Under **Targets & digests**, choose a target type and click **Browse…** beside **Absolute directory path**. Review the path and click **Register target** to save it. Cancelling keeps the previous path. The picker needs an interactive desktop on the machine running Relay and uses Zenity on Linux, Windows PowerShell with Windows Forms on Windows, or `osascript` on macOS. You can always type the absolute path.

The same workflow is available from the CLI.

```bash
ajr insights target add --kind skill-root --path /path/to/skills --name shared-skills
ajr insights policy presets
ajr insights policy add-preset steering-and-milestones
ajr insights scan --distill-tool agy --distill-model gemini-4-neon-high
ajr insights proposals --status pending
ajr insights approve <proposal-id...> --dispatch --tool agy --mode isolated --permission edit
ajr insights merge <proposal-or-dispatch-id>
```

Use `ajr insights edit <id>` to refine text or re-route a proposal between a project document and a shared skill root before dispatch, `ajr insights reject <id> --reason "..."` to suppress recurring noise, and `ajr insights policy create --help` to see all typed trigger flags.
