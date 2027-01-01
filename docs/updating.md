# Updating and repair

[Documentation index](README.md) · [Install](installation.md) · [Uninstall](uninstalling.md) · [Troubleshooting](troubleshooting.md)

Use the route matching your original installation. Every update route preserves your existing task profile and history.

| Installation | Jump to |
|---|---|
| Online ChatGPT Desktop / Codex CLI and plugin | [One-command online update](#one-command-online-update) |
| CLI older than 0.1.14 or CLI-only | [Update the terminal command](#update-the-terminal-command) |
| Native local / source / offline plugin | [Update a native local or offline plugin](#update-a-native-local-or-offline-plugin) |
| Downloaded Release ZIP marketplace | [Update a Release ZIP marketplace](#update-a-release-zip-marketplace) |
| Known native cache or interrupted replacement | [Cache refresh](#cache-inspection-and-refresh) · [Interrupted operations](#compatibility-and-interrupted-operations) |

## Before updating

Relay compares only the major, minor and patch numbers. All 0.180.0 prereleases, including `0.180.0-alpha.5.1`, meet the minimum.

**Update Codex first** if `codex --version` reports a version below 0.180.0. Run `codex update` or use your original installation method, then confirm the version in the terminal where you run Relay. On Windows use `codex.cmd` for an npm installation. Relay never upgrades Codex for you.

Relay 0.3.0 checks the CLI version on `PATH` before online updates and native replacements, including previews. The staged runtime also checks when an older npm launcher upgrades to this version. A failed check leaves the package, plugin, journal and daemon alone. Check manually before direct npm or ZIP replacements. Removal works independently of this check.

Check `--version`, `doctor`, and `list` using your original launcher and profile.

- **OpenCode users** should review their setup before upgrading. Version 0.2.0 removes the OpenCode plugin, delegation adapter and `ajr opencode` selector. Existing task data stays in its original profile.
- **Finish active jobs** before native offline replacement, Windows package replacement, or a database schema upgrade (`daemon stop` only stops dispatch and leaves runners active).
- **Compatible Linux online updates:** Active Linux runners can continue across compatible online updates; incompatible schema migrations still require active tasks to finish first.
- **Daemon handover:** Newer runtime-starting commands (`connect`, `start`, `ui`) replace older same-profile daemons automatically after schema/identity checks. Daemons older than 0.1.12 need a manual `daemon stop` after jobs finish.
- **Schema versions** — Current source uses SQLite **v20** for [Doc and skill improvements](insights.md) (0.6.0 and 0.7.0 use v19, 0.5.0 uses v18, 0.1.34–0.4.1 use v17, 0.1.30–0.1.33 use v16, 0.1.29 uses v15, 0.1.20–0.1.28 use v14, 0.1.17–0.1.19 use v12, 0.1.12–0.1.16 use v11). Never downgrade a used database.

## One-command online update

```bash
ajr update --dry-run
ajr update
ajr --version
```

Requires a global CLI >= 0.1.14, Node.js 20+/npm, Codex CLI 0.180.0+, and Git on `PATH` (in PowerShell, use `ajr.cmd`). Preview resolves one exact published version without touching daemons; apply verifies the target tarball and schema compatibility, updates the global npm CLI and official Git marketplace/plugin, and restarts any previously online daemon. Restart or reconnect ChatGPT Desktop / Codex afterward and call `job_doctor`.

| Option | Effect |
|---|---|
| `--pre-release` | Include pre-release candidates (`x.y.z-rcN` on npm `next`, preferring a newer stable `latest` release when ahead) |
| `--to <version>` | Pin a specific published version (`x.y.z` or `x.y.z-rcN`; downgrades are refused; conflicts with `--pre-release`) |
| `--cli-only` | Update only the global CLI without touching host registrations (works without Codex or Git, checks Codex when present) |
| `--state-dir <abs-profile>` | Include a custom profile alongside the default Codex profile |

Only an unmodified official Git marketplace at a matching release tag is managed automatically. Local, ZIP, foreign, modified, or untagged marketplaces are preserved and refused—use their original route or `--cli-only`. Disabled plugins require host management because Codex CLI cannot reinstall them while keeping them disabled.

### If update reports an unsupported database schema

An older AgentJobRelay daemon may still own running jobs that block migration (for example, v12 → v14/v16). This does **not** require updating the Codex application. Run `ajr doctor` and `ajr list` in the same profile, let those jobs finish, then rerun `ajr update`. A preflight refusal changes no packages or host plugins; do not delete history or update journals.

### If marketplace reports local changes

Inspect `codex plugin marketplace list --json` to locate the marketplace `root`, then check `git -C <marketplace-root> status --short --untracked-files=all`. Review and preserve any actual edits before retrying. (CLI 0.1.14 falsely rejected Codex's own `.codex-marketplace-install.json`; upgrade first with `ajr update --cli-only`, then rerun `ajr update`.)

## Update the terminal command

For CLI versions older than 0.1.14 or CLI-only setups:

```bash
npm install --global --ignore-scripts --registry=https://registry.npmjs.org agent-job-relay-runtime@latest
ajr --version
```

In PowerShell, use `npm.cmd` and `ajr.cmd` if needed. After upgrading an older CLI, run `ajr update` to update the online plugin too, then reconnect the host.

## Update a native local or offline plugin

Obtain a trusted new bundle (see [source install](source-install.md) / [中文](source-install.zh-CN.md)), finish active jobs, set `AJR_BUNDLE` and `AJR_INSTALL_ROOT`, and run the new bundle's launcher:

```bash
"$AJR_BUNDLE/relay" plugin install --root "$AJR_INSTALL_ROOT" --from "$AJR_BUNDLE" --dry-run
"$AJR_BUNDLE/relay" plugin install --root "$AJR_INSTALL_ROOT" --from "$AJR_BUNDLE" --apply
"$AJR_INSTALL_ROOT/relay" --version
"$AJR_INSTALL_ROOT/relay" doctor --client plugin --check-mcp
```

Expected: retains the recorded state profile, keeps a backup, restarts any previously online daemon from the new binary, and refuses downgrades, active jobs, or modified/foreign destinations. Reuse any custom `--config` and pass `--cache <exact-dir>` for known historical native caches. On Windows, use `relay.cmd` and follow [held-image guidance](windows.md#update-recover-and-remove).

Retained managed MCP connections automatically follow subsequent verified native updates; reconnect MCP once if a newly added tool does not appear.

## Update a Release ZIP marketplace

Finish jobs, download and verify the new marketplace ZIP from [GitHub Releases](https://github.com/MorningFrog/agent-job-relay/releases/latest), extract it to a new stable directory, update the global CLI via npm, and replace the marketplace registration:

```bash
codex plugin marketplace remove agent-job-relay
codex plugin marketplace add <absolute-new-extracted-marketplace-directory>
codex plugin add agent-job-relay@agent-job-relay
```

Restart/reconnect the host and verify `job_doctor`. Keep the extracted directory intact.

## Cache inspection and refresh

Use host refresh/reinstall for normal cache management. To inspect or refresh a verified historical native cache explicitly (never a parent directory containing other plugins):

```bash
"$AJR_INSTALL_ROOT/relay" plugin status --cache "$AJR_CACHE"
"$AJR_INSTALL_ROOT/relay" plugin cache refresh --path "$AJR_CACHE" --dry-run
"$AJR_INSTALL_ROOT/relay" plugin cache refresh --path "$AJR_CACHE" --apply
```

Refresh validates hashes and ownership, retains a backup, and never stops the daemon or scans unrelated caches. For modern managed entries, compare launcher `instructions` digests (`workflow_sha256`, `topics_sha256`) against MCP `runtime_workflow_sha256` / `runtime_topics_sha256` rather than relying on cached version strings alone.

## Compatibility and interrupted operations

### Online update retry

Completed online stages are recorded in the profile's private `online-update.json`. Rerun `ajr update` with the original options to finish forward—do not delete the journal or partial `.new` files, and finish any incomplete update before uninstalling.

If the journal is paused at `adding_marketplace` (for example, after a slow Git fetch timed out):

1. Run `ajr update --dry-run` and `codex plugin marketplace list --json`.
2. If the official marketplace is still missing and no prior Codex add process is running, add the journal's exact release tag directly (for example, for `0.1.31`):

```bash
codex plugin marketplace add https://github.com/MorningFrog/agent-job-relay.git --ref v0.1.31 --json
```

3. Rerun `ajr update` with your original options until the journal completes, then reconnect Desktop.

If an npm failure leaves the CLI missing, reinstall the journal's recorded target version in the original global prefix and rerun `ajr update`.

### Native installation or cache repair

If a native directory replacement was interrupted, run the new trusted bundle against the exact interrupted destination:

```bash
"$AJR_BUNDLE/relay" plugin repair --path "$AJR_INSTALL_ROOT" --dry-run
"$AJR_BUNDLE/relay" plugin repair --path "$AJR_INSTALL_ROOT" --apply
```

Repair validates recorded snapshots and finishes the replacement forward while retaining backups, without rolling back schemas or stopping daemons. Retry the original install/update afterward to finish marketplace or cache steps. See [ADR 0008](adr/0008-interrupted-plugin-replacement.md).
