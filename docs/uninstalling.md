# Uninstalling

[Documentation index](README.md) · [Updating](updating.md) · [Troubleshooting](troubleshooting.md)

Every removal route **preserves your task history, logs, and backups**. Choose the route matching your installation.

| Installation | Jump to |
|---|---|
| Online ChatGPT Desktop / Codex and global CLI | [One-command online uninstall](#one-command-online-uninstall) |
| Global CLI only | [Remove the global npm CLI](#remove-the-global-npm-cli) |
| OpenCode or manually registered / ZIP marketplace | [Remove an online host plugin](#remove-an-online-host-plugin) |
| Native local / source / offline plugin | [Remove a native local installation](#remove-a-native-local-installation) |
| Standalone MCP configuration | [Remove standalone MCP configuration](#remove-standalone-mcp-configuration-only) |

## One-command online uninstall

```bash
ajr uninstall --dry-run
ajr uninstall
```

Requires global CLI >= 0.1.14, plus Codex CLI and Git for host removal (use `ajr.cmd` in PowerShell). Preview lists affected profiles and owned components; apply stops idle selected/default daemons, removes `agent-job-relay@agent-job-relay` via Codex, removes the official marketplace if no other plugin uses it, and removes the global npm CLI last. Restart or reconnect ChatGPT Desktop / Codex afterward.

Local, ZIP, native, foreign, modified, or untagged marketplaces are preserved and refused—use their original removal route instead. Custom profiles outside the default Codex/OpenCode locations must be passed explicitly via `--state-dir <abs-profile>`.

### If active tasks block removal

Let active tasks finish and retry, or explicitly stop them first:

```bash
ajr uninstall --dry-run --force
ajr uninstall --force
```

`--force` issues normal durable task stops, waits for exact-run terminal states and local runner lock release before removing files, and still preserves all task history and backups. Read-only external observers stop observation only without cancelling their remote targets.

## Remove the global npm CLI

With CLI >= 0.1.14, stop idle daemons and remove only the CLI while keeping host registrations:

```bash
ajr uninstall --cli-only --dry-run
ajr uninstall --cli-only
```

For older CLIs or raw npm removal (finish jobs and run same-profile `daemon stop` first if shutting down):

```bash
npm uninstall --global --ignore-scripts agent-job-relay-runtime
```

## Remove an online host plugin

- **OpenCode:** Finish tasks, optionally run `ajr opencode daemon stop`, remove the AgentJobRelay entry from `opencode.json`, and restart OpenCode.
- **Manual or Release ZIP ChatGPT Desktop / Codex:** Finish tasks, optionally stop the matching daemon, then run:

```bash
codex plugin remove agent-job-relay@agent-job-relay
codex plugin marketplace remove agent-job-relay   # Only if no other plugin uses this marketplace
```

Restart or reconnect the host afterward. Use the actual catalog name for a local marketplace.

## Remove a native local installation

Disable/remove the plugin in your host, finish active jobs, set `AJR_INSTALL_ROOT` to the original installation directory, and run:

```bash
"$AJR_INSTALL_ROOT/relay" integration remove plugin --dry-run
"$AJR_INSTALL_ROOT/relay" integration remove plugin --apply
"$AJR_INSTALL_ROOT/relay" daemon stop
"$AJR_INSTALL_ROOT/relay" uninstall --root "$AJR_INSTALL_ROOT" --dry-run
"$AJR_INSTALL_ROOT/relay" uninstall --root "$AJR_INSTALL_ROOT" --apply
```

Native commands preview by default (`--apply` writes), refuse modified/foreign files, and retain the state directory. Reuse any custom `--config` for marketplace removal. On Windows, use `relay.cmd` and release held MCP executable files first ([Windows guide](windows.md#update-recover-and-remove)).

## Remove standalone MCP configuration only

```bash
"$AJR_INSTALL_ROOT/relay" integration remove codex --dry-run
"$AJR_INSTALL_ROOT/relay" integration remove codex --apply
```

For generic `mcpServers` JSON files, use `integration remove json --config <same-file> --dry-run` / `--apply`. Only the unchanged owned entry is removed; restart the client afterward.

## Recover a partial online uninstall

Private `online-uninstall.json` records the target npm prefix, version, and options. Repeat `ajr uninstall` with the same profile and options to finish forward. If npm already removed the CLI before final recording, reinstall that recorded version in the same prefix and rerun `ajr uninstall`. Finish any recorded update before uninstalling, and preserve unfamiliar journals for inspection.

There is no destructive history-purge command; see [data maintenance](data-maintenance.md) for archival, backups, and restore.
