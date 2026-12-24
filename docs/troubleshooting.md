# Troubleshooting

[Documentation index](README.md) · [Command reference](commands.md) · [Updating & repair](updating.md)

Always run diagnostics with the **same launcher and state profile** as the affected plugin or task. Switching profiles can make existing history appear missing without fixing the underlying problem.

## Symptom quick lookup

| Symptom | What to do |
|---|---|
| Plugin visible, but MCP tools missing | Check which marketplace entry is selected, refresh/reinstall the plugin, reconnect the host, and run `job_doctor`; see [details below](#plugin-visible-but-tools-missing) |
| `ajr` or terminal command missing | Install/update the global npm CLI (`npm install --global --ignore-scripts --registry=https://registry.npmjs.org agent-job-relay-runtime@latest`) and add npm's global bin directory to `PATH` |
| `npm E404` / `ETARGET` | Verify registry (`https://registry.npmjs.org`), network, and that you are installing a published version rather than an unpublished source pin |
| Web UI reports an older daemon or auth fails | Reopen `ajr ui` with the current runtime (replaces older idle daemons and issues a fresh per-daemon credential); daemons < 0.1.12 require finished jobs and manual `daemon stop` |
| Windows startup or chat binding fails | Check [Windows startup](windows.md#automatic-startup) and [binding permissions](windows.md#current-chat-binding-permissions); use the reported `outside_terminal_command` fallback if CIM is blocked |
| `Update Codex first` | Check `codex --version` in the same terminal. Run `codex update` and verify 0.180.0 or later before retrying Relay. If several copies exist, check the reported path. [Update guide](updating.md#before-updating) |
| `offline schema is unsupported` during update | Let active jobs from the older AgentJobRelay daemon finish (`ajr list`), then rerun `ajr update` in the same profile. [Schema updates](updating.md#if-update-reports-an-unsupported-database-schema) |
| `update` is an unknown command | Upgrade an older CLI (< 0.1.14) via npm first, then run `ajr update` |
| `ajr update` or `ajr uninstall` stalls at `plugin list --json` | Run `codex plugin list --marketplace agent-job-relay --json` in the same Codex home. If this returns promptly, the older CLI may be waiting on another marketplace. On versions before 0.1.33 with no pending maintenance operation, run `ajr update --cli-only` to get the fixed CLI, then rerun the original command. |
| `Marketplace has local changes` | Check `git -C <marketplace-root> status --short --untracked-files=all`; if on CLI 0.1.14, run `ajr update --cli-only` first; see [marketplace checks](updating.md#if-marketplace-reports-local-changes) |
| Interrupted online update / uninstall / native repair | Preserve recorded journals (`online-update.json`, `online-uninstall.json`) and rerun with original options, or run `plugin repair --path <dir>`; see [recovery](updating.md#compatibility-and-interrupted-operations) |
| Ownership check refuses changes | Inspect reported modified/foreign files and backups; never delete an enclosing directory |
| Task history appears missing | Compare `--state-dir`, `AJR_STATE_DIR`, and your launcher's default profile in [entry points](commands.md#choose-the-entry-point-and-profile) |
| Notification did not arrive | Inspect `delivery list --job-id <id>` and preview `connect --recover` from the original chat; see [details below](#missing-or-failed-notifications) |
| `goal_wait_pending` on reconnect | Follow `continuation.action` on the existing handoff—do not resubmit or re-ask for consent; see [details below](#goal-handoff-remains-pending) |
| Original chat got final result, but Relay shows `retry_wait` | Inspect the attempt error and use the read-only final-receipt preview/recording flow in [Goal recovery](goal-waiting.md#recover-a-final-message-with-a-missing-ack) |
| Monitor rule did not fire | Check `monitor list <job-id>` for saved vs. applied revision and trigger evidence; literal/time rules fire once per revision until rearmed |
| `disk pressure` blocks new job admission | Run `ajr data status`, free space on the profile volume, or adjust thresholds with `ajr data policy` (existing jobs, stops, and unchanged-key retries keep working) |

## Understand the checks

Each check proves a distinct layer—passing one does not imply the next:

| Check | What it verifies |
|---|---|
| `ajr --version` | Installed executable version |
| `ajr doctor` | Daemon/store health and disk pressure (read-only; never starts a stopped daemon) |
| `relay doctor --client plugin` | Owned local marketplace entry matches this native installation |
| `relay doctor --check-mcp` | Local stdio MCP initialization and tool discovery |
| Host `job_doctor` call | Real MCP connectivity from the selected host plugin |
| Observed same-chat continuation | The host Agent actually resumed in the same chat after a task finished |

## Plugin visible but tools missing

1. Confirm which marketplace entry you selected: online npm uses `agent-job-relay@agent-job-relay`, whereas a local native install normally uses `agent-job-relay@agent-job-relay-local` (**AgentJobRelay Local**).
2. Ask the selected plugin to call `job_doctor`. If local `doctor --check-mcp` passes but the host call fails, refresh/reinstall that plugin entry and reconnect the host. A loaded skill alone does not prove MCP connectivity.
3. Do not edit cached manifests or switch profiles to hide a failure.

## Missing or failed notifications

Inspect the job's terminal state, `delivery list --job-id <job-id>`, and `delivery attempts <delivery-id>` in the original profile. Remember that inbox recording, host acceptance (`accepted_by_host`), and observed Agent execution are separate, and inbox-only hosts (Codex CLI, Claude Code) never auto-resume chats.

Opted-in ChatGPT Desktop bindings automatically follow an in-place Desktop restart once Desktop comes back up and verifies the original thread. After an explicit invalidation, manual binding, or host/profile change, run `connect --recover` from the **same chat's terminal** to preview eligible targets, then `connect --recover --apply` to restore them without rerunning any command. Explicit `delivery retry` renews TTL and has different semantics; check `notifications.recovery.plan` first. See [notification recovery](usage.md#recover-notifications).

## Goal handoff remains pending

When `connect` or a wake submission returns `goal_wait_pending`, keep the original request, Job, Run, and wait IDs and follow `continuation.action` instead of starting another consent prompt:

- Confirm native pause only when the originating chat actually received a native success acknowledgement—never replay an uncertain pause.
- Finish pending feedback re-pause before starting new work.
- When `continuation.action` is `await_notification`, yield without polling.
- For genuine `blocked`, changed-host, or uncertain-control states, use the host's explicit Goal controls rather than overwriting blockers. See [Goal recovery](goal-waiting.md#recover-an-existing-handoff).

## Search pagination notes

Both `ajr search` and `ajr search-logs` use bounded read-only pages: a page can return zero matches while `has_more=true` (or `complete=false`), so keep following `next_cursor` (and the fixed `end` for log search). Log search covers retained byte ranges only; evicted middle output cannot be recovered by resubmitting a job.
