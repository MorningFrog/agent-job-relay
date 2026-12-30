# Command reference

[Documentation index](README.md) · [Usage walkthrough](usage.md) · [Troubleshooting](troubleshooting.md)

Commands are grouped below by task: [tasks](#start-and-read-tasks), [search](#search-history-and-retained-logs), [monitoring & Web UI](#inspect-monitor-and-open-the-task-manager), [sessions & delivery](#bind-sessions-and-recover-notifications), [daemon & diagnostics](#manage-the-daemon-and-diagnose), [installation & updates](#install-update-and-remove-integrations), [data maintenance](#maintain-data), and [MCP tools](#mcp-tools-by-purpose). Run `<command> --help` for exact flags supported by your installed binary.

## Choose the entry point and profile

| Installation | Command prefix | Default profile |
|---|---|---|
| Global npm CLI — ChatGPT / Codex | `ajr` (or `agent-job-relay codex`) | Online `codex` profile |
| Native offline installation (Linux) | `"$AJR_INSTALL_ROOT/relay"` | Recorded installation profile |
| Native offline installation (Windows PowerShell) | `& "$ajrInstall\relay.cmd"` | Recorded installation profile |
| Source build | `./target/release/agent-job-relay` | `--state-dir` → `AJR_STATE_DIR` → XDG/HOME default |

`--state-dir` always takes priority over `AJR_STATE_DIR` and host defaults. In PowerShell, use `ajr.cmd` / `agent-job-relay.cmd` if execution policy blocks `.ps1` scripts. Note that bare `agent-job-relay` without `codex` uses the native default profile rather than the online plugin profile.

## Start and read tasks

| Command | Purpose and common options |
|---|---|
| `start -- <program> <args...>` | Run explicit `argv` with optional [`--background-server`](runtime-monitoring.md#task-types), `--title <purpose>`, `--cwd`, `--timeout <sec>`, `--queue-timeout <dur>` / `--no-queue`, repeatable `--after <job-id>:<run-id>` (`--after-on completed\|failed\|terminal`, `--after-join all\|any`), `--no-notify`, `--idempotency-key`, `--session`, or current-terminal `--wake` |
| `start --shell '<script>'` | Run an explicit shell command; `--interpreter` selects the shell |
| `start-batch --file <json\|->` | Submit 1–16 specs (JSON array or `{"workflow":{...},"specs":[...]}`) with distinct `idempotency_key`s and DAG `after[].key` links; `--workflow`, `--workflow-title`, `--fail-fast`, and `--wake` |
| `start-spec --file <json\|->` | Submit one JSON `StartSpec` (including remote launch/attach or GitHub Actions observation) |
| `ai list` / `ai models` / `ai refresh` / `ai doctor` | Discover tools and compatible model/effort pairs, optionally filter by `--tool` or `--instance` |
| `ai configure` / `ai delegate` / `ai continue` | Set policy, delegate authorized tasks or continue a pinned session. See [AI delegation](ai-delegation.md) |
| `insights ...` | Relay 0.6.0+ supports [Doc and skill improvements](insights.md) through `overview`, `proposals`, `show`, `edit`, `approve`, `reject`, `snooze`, `reopen`, `dispatches`, `merge`, `policy`, `target`, `digests`, `scan`, `distill` |
| `remote init` / `remote serve` | Provision a remote profile UUID / handle one authenticated stdio remote request |
| `budgets [scope]` | Relay 0.5.0+ shows [limits and usage](usage.md#execution-slots-and-fifo-queue). Set a scope with `--parallel` or `--waiting`. Use `--reset` for the named scope or omit the scope to reset all. |
| `list` | List job history (`--after`, `--limit`) with optional [session filter](runtime-monitoring.md#find-a-chats-tasks) (`--session <key>`, `--same-chat`) |
| `status <job-id>` | Show durable job/run state and exit outcome |
| `logs <job-id>` | Read stdout/stderr (`--stream`, byte `--cursor`, `--tail`, `--limit` default 4096, `--follow`, or `--export <new-file>`) |
| `events <job-id>` | Read durable event log (`--after`, `--limit`) |
| `wait <job-id>` | Wait up to 30 seconds for new events (`--after`, `--seconds`) |
| `stop <job-id> \| --workflow <wf-id>` | Request idempotent stop for one job or an entire workflow (`--grace <0..300s>`, `--wait <0..30s>`, `--no-notify`); workflow stop cancels waiting handlers first; read-only remote/CI jobs stop observation only |
| `stop-batch <job-id>:<run-id> ...` | Request stops for [1–100 reviewed runs](runtime-monitoring.md#review-and-stop-several-tasks) together (`--grace <0..300s>`, `--no-notify`, Relay 0.4.0+) |

Jobs wait in submission order for up to 24 hours by default. Use `--queue-timeout` to adjust the deadline or `--no-queue` to reject immediately if no slot is available.

## Search history and retained logs

| Command | Purpose and common options |
|---|---|
| `search` | Search hot and archived history (`--current-chat` in Desktop or `--session <key>`, `--same-chat`, `--text`, `--status <state\|active>`, `--task-type <type>`, `--cwd`, `--created-after`, `--created-before`, `--before`, `--limit <1..100>`) |
| `search-logs <job-id> --text <literal>` | Case-sensitive literal byte search over retained logs (`--stream stdout\|stderr`, `--cursor`, `--end`, `--limit <1..100>`) |

Both commands are read-only, work on stopped profiles without starting a daemon, and return pagination cursors. Chat and task-type filters require Relay 0.4.0+. See [retained logs & search](runtime-monitoring.md#read-and-export-retained-logs).

## Inspect, monitor, and open the task manager

| Command | Purpose |
|---|---|
| `inspect [job-id] \| --workflow <wf-id>` | Show overview, bounded task snapshot, or workflow DAG status (`--watch`, `--json`, `--compact`, `--include-output`, `--before`, `--limit`) |
| `ui [job-id]` | Open the embedded Web UI (`--no-open` prints the credentialed URL; `--install-root` selects an offline install) |
| `monitor list <job-id>` | Show rule revisions, runner application state, and trigger evidence |
| `monitor add <job-id>` | Add one persistent rule |
| `monitor update <job-id> <rule-id> --revision <n>` | Update the observed rule revision |
| `monitor enable\|disable\|remove <job-id> <rule-id> --revision <n>` | Rearm, disable, or remove a rule while retaining audit history |

Rule conditions (also accepted once on `start`): `--no-output <dur>`, `--elapsed <dur>`, `--contains <literal>`, `--progress '<json>'`, or native-remote `--remote-alert '<json>'`. Common rule flags: `--stream stdout|stderr|both`, `--action alert|stop`, `--grace <dur>`, `--notify-agent`. Durations accept seconds or `s`/`m`/`h`/`d`. See [monitoring & Web UI](runtime-monitoring.md).

## Bind sessions and recover notifications

| Command | Purpose |
|---|---|
| `connect [--cwd <abs-dir>]` | Obtain a fresh current-chat/workspace binding from its terminal |
| `connect [--request-label <label>] [--job-count <1..16>] [--request-id <id>]` | Prepare a scoped Goal request or reconnect after approval |
| `connect --wait-goal` | Assert actual user pause permission already granted in the initial request |
| `connect --recover [--apply]` | Preview or apply same-chat notification recovery (`--after`, `--limit`, `--full`) |
| `instructions [topic]` | Read the [agent guide](usage.md#agent-quick-start) in the JSON `workflow` field. Omit the topic for the installed index. |
| `goal-wait <id> [--confirm-paused\|--cancel] [--expected-revision <n>] [--full]` | Inspect a Goal handoff, confirm native pause, or cancel future automatic control |
| `session connect [--brief]` / `session recover [--apply]` | Compatible terminal binding and recovery aliases |
| `session register --agent <kind> --session-id <id> --instance-id <id> --host-id <id>` | Advanced explicit session registration |
| `session list` / `session probe\|invalidate <session-key>` | List, probe, or invalidate registrations |
| `inbox <session-key>` | Read durable inbox notifications (`--after`, `--limit`) |
| `delivery list [--job-id <id>]` / `delivery attempts <delivery-id>` | Inspect delivery states and attempt history |
| `delivery retry <delivery-id>` | Explicitly retry a delivery with renewed TTL (never reruns the job) |
| `target add <job-id> <session-key> [--replay]` / `target rebind <target-id> <session-key>` | Advanced explicit target management |

## Manage the daemon and diagnose

| Command | Purpose |
|---|---|
| `daemon start [--install-root <root>]` | Start or reuse the profile daemon without submitting work |
| `daemon stop [--install-root <root>]` | Stop dispatch and Web access (detached runners continue) |
| `daemon` | Run daemon in foreground for diagnosis |
| `doctor [--client plugin\|codex\|json] [--check-mcp]` | Diagnose daemon, storage, config, and optional local stdio MCP (read-only; never starts a daemon) |
| `mcp [--shared-host]` | Serve MCP over stdio (`--shared-host` requires explicit caller bindings) |
| `request '<json>'` | Send a raw IPC v1 request |
| `--version` | Print executable version |

## Install, update, and remove integrations

Check `codex --version` before upgrading. Below 0.180.0, run `codex update` first. Online `update` and `uninstall` apply by default (`--dry-run` previews). Native local management commands preview by default (`--apply` writes).

| Command | Purpose |
|---|---|
| `update [--dry-run] [--pre-release\|--to <ver>] [--cli-only]` | Install or update the global npm CLI and matching online ChatGPT/Codex plugin (`--pre-release` includes `x.y.z-rcN`) |
| `uninstall [--dry-run] [--force] [--cli-only]` | Remove online plugin, unshared marketplace, and global CLI (retains all data) |
| `plugin install [--root <root>] [--from <bundle>]` | Install or update a native offline bundle and register its local marketplace |
| `plugin pack --output <new-dir>` | Export a relocatable native offline bundle |
| `plugin status [--root <root>] [--cache <path>]` | Inspect a native installation and explicitly named caches |
| `plugin cache refresh --path <cache> [--root <root>]` | Refresh a verified known native cache snapshot |
| `plugin repair --path <exact-dir>` | Finish an interrupted journaled directory replacement |
| `plugin bootstrap` / `plugin update --from <bundle>` | Compatible native install/update aliases |
| `install [--root <root>]` / `uninstall --root <root>` | Low-level native development install and owned-file removal |
| `setup plugin\|codex\|json [--config <file>]` | Add or update an owned marketplace or standalone MCP entry |
| `integration remove plugin\|codex\|json [--config <file>]` | Remove an unchanged owned configuration entry |

## Maintain data

| Command | Purpose |
|---|---|
| `data status` | Show hot/archived counts, disk pressure, backup IDs, and maintenance errors |
| `data policy` | View or change budgets (`--hot-jobs`, `--archive-after-days`, `--hot-log-mib`, `--backup-hours`, `--backup-keep`, `--disk-warn-mib`, `--disk-stop-new-jobs-mib`; add `--apply` to save) |
| `data maintain [--apply]` | Preview or run an immediate archive and due-backup pass |
| `data backup` | Create an immediate verified local snapshot |
| `data restore --from <backup> --to <new-state-dir>` | Verify and restore a backup into a new profile without replaying commands |
| `data check` | Run explicit SQLite integrity and foreign-key checks |

## MCP tools by purpose

For jobs submitted by this chat use `job_search` with `query.session_key` and `query.same_chat=true`. `job_sessions` lists registrations, `job_inbox` reads notifications and `job_codex_sessions` lists Codex chats for quota recovery. Shared MCP cannot determine who called it. See the [agent quick start](usage.md#agent-quick-start).

For [foreground observation](protocol.md#foreground-observation-with-mcp-tasks), pass only `job_id` and `follow_run_id` to `job_wait`. Ordinary job and session calls accept optional `full=true` for complete diagnostic records (common job/doctor/recovery responses are compact by default: `job_inspect` omits raw output on completed, active and skipped runs unless `include_output=true`, and `job_logs` supports `tail=true` with a 4096-byte default). Shared-host mode rejects `job_connect_session` and `wake_me=true`. See [protocol](protocol.md) for schemas and limits.

| Category | Tools |
|---|---|
| Local AI | `ai_tools`, `ai_models`, `ai_delegate`, `ai_continue`, `ai_transcript` (see [delegation](ai-delegation.md)) |
| Jobs & results | `job_start`, `job_start_batch`, `job_status`, `job_list`, `job_logs`, `job_events`, `job_wait`, `job_stop`, `job_stop_batch` (Relay 0.4.0+) |
| Inspection, rules & search | `job_inspect`, `job_monitor`, `job_search`, `job_search_logs` |
| Goal control | `job_goal_consent`, `job_goal_wait` |
| Health | `job_doctor` |
| Sessions & inbox | `job_connect_session`, `job_register_session`, `job_sessions`, `job_probe_session`, `job_recover_session`, `job_invalidate_session`, `job_inbox` |
| Targets & deliveries | `job_add_wake_target`, `job_rebind_target`, `job_deliveries`, `job_retry_delivery`, `job_delivery_attempts` |
| Codex sessions (experimental) | `job_codex_sessions`, `job_codex_session`, `job_codex_session_policy`, `job_codex_sessions_bulk_policy`, `job_codex_session_settings`, `job_codex_session_refresh`, `job_codex_resume_cancel`, `job_codex_resume_retry` |
| Doc and skill improvements (read-only, Relay 0.6.0+) | `insights_proposals`, `insights_digests`, `insights_policies` |
