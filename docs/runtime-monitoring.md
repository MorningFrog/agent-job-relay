# Inspect and monitor tasks

[Documentation index](README.md) · [Command reference](commands.md) · [Daily usage](usage.md)

Examples below use `ajr` (the online ChatGPT/Codex profile). Substitute `"$AJR_INSTALL_ROOT/relay"` (`relay.cmd` on Windows) for a native offline installation. Always use the same profile across plugin, terminal, and browser.

## Open the bundled Web UI

```bash
ajr ui
ajr ui <job-id> --no-open
```

`ajr ui` starts or reuses the profile daemon without submitting a job, enables its authenticated loopback HTTP listener (`127.0.0.1` on an available port), and opens the embedded React + Vite task manager. `--no-open` prints the credentialed URL without launching a browser; `--install-root <dir>` selects an offline installation's profile.

- **Language switcher:** Use the **Language** selector in the header to switch immediately between English and Simplified Chinese. First use follows your browser preference (falling back to English) and remembers the choice per origin. Task titles, commands, logs, and diagnostics keep their original text.
- **Chat side-panel reuse:** When the host supports an embedded browser, the Agent workflow opens one panel beside the chat after accepting a task and reuses that same tab on subsequent tasks or reopen requests, updating task/credential fragments in place.
- **Navigation** — Use the menu button up to 660 px wide or expand the icon rail from 661 to 1250 px. Wider windows show the full sidebar.
- **Task list** — Check running and queued totals beside the title. Each row shows the task name, a short folder name and its status. Select a task to see its details below the row or, in wide windows, beside the list.
- **Task details** — Start with live output, switch between `stdout` and `stderr` or pause following. Use **Progress**, **Feedback**, **Rules** and **Events** for more detail. Expand an event for its recorded data. Open **Command and execution details** for the full working directory, command and IDs.
- **Task timing** — The Web UI shows up to two nonzero units for runtime and time since the last output. Durations of an hour or more show total hours, even across days, as in `25 h 15 m`. Use `ajr inspect <job-id> --json` for exact timestamps.
- **Finding your way back (0.1.34+)** — Reset a task or session search from the results header. In task or session details, press Esc outside an editor to close the panel and return focus to the corresponding row when it is still visible.
- **Security & lifetime:** Each daemon generates a fresh bearer credential delivered via private IPC and moved from the URL fragment into session storage. Treat access URLs as local credentials and reopen `ajr ui` after a daemon restart. Set `AJR_WEB_UI=off` at daemon startup to disable the listener. Closing the browser affects viewing only; background runners and rules continue independently.

## Task types

With Relay 0.4.0+, rows and details distinguish **Local task**, **Remote task**, **GitHub Actions**, **AI delegation** and **Background server**. The type stays the same after completion. GitHub Actions is read-only, and a remote task may be an attached observation.

In the Relay 0.4.1+ Web UI, **Other (deprecated)** identifies historical Woodpecker workflow observations (`retired_observation`). You can review these records but cannot start a new observation of this type.

For a local server, use `ajr start --background-server -- <program> <args...>` or set `spec.background_server=true` on an `exec` or `shell` task. Keep the server in the foreground of the submitted command. The flag labels the job without changing how it starts or stops. Unmarked local commands, including earlier servers, remain **Local task**.

## Find a chat’s tasks

With Relay 0.4.0+, choose **Show chat tasks** in a bound task’s details. The list includes earlier registrations of the same chat. Clear **Include other registrations of this chat** to narrow it to one key. **Session, directory and dates** lists registrations from loaded tasks. Search by session ID or key to find older ones. **No session** means the job was submitted without a binding.

In the originating ChatGPT Desktop terminal, run `ajr search --current-chat` for this chat’s history across reconnects. Add `--status active` for unfinished work. This reads history without registering a session, requesting Goal consent or starting a daemon.

For a specific registration, use the original `binding.session_key` or the **Session key** under **Command and execution details**. The first command lists one registration. The second searches active jobs across reconnects.

```bash
ajr list --session <key>
ajr search --session <key> --same-chat --status active
```

For MCP, call `job_list` with `{"session_key":"<key>","same_chat":true}` or `job_search` with `{"query":{"session_key":"<key>","same_chat":true,"status":"active"}}`. While `has_more` is true, pass `next_cursor` as `after` for lists or `before` for searches, including after an empty page. These filters match the original binding even after notification targets change. They do not restrict profile access.

## Review and stop several tasks

In Relay 0.5.0+, expand **Parallelism and queues** to see [usage by type and remote target](usage.md#execution-slots-and-fifo-queue). Choose **Edit limits**, adjust values or restore defaults, then **Save limits**. Each waiting row shows its queue position and why it is waiting.

With only active states selected, the Relay 0.5.0+ Web UI loads all matching pages. Running and launching tasks appear first, followed by queued tasks in submission order. History remains paginated. If a selection would exceed 100 runs, your existing selection stays unchanged. Narrow the filters and review the runs again.

With Relay 0.4.0+, choose **Group by chat** to group matching tasks by agent, host and chat across reconnects. Each heading counts matching tasks, active tasks and those needing review (failed, timed out or outcome unknown). **No session** groups unbound jobs.

With Relay 0.4.1+, open **Filters** to check multiple task types and statuses. A task must match one checked option in each group. Each group has **Select all** and **Clear all**. Clearing a group shows no results until you select an option. **Active only** selects queued, launching and running tasks. **Reset filters** also clears text, session, directory and date filters.

Grouped views in Relay 0.4.1+ collapse inactive tasks by default. Choose **Show inactive** to reveal a chat’s other tasks or **Hide inactive** to collapse them again. Filtering by an outcome such as **Failed** opens matching groups automatically. A task you’re inspecting stays visible when it ends.

Filter by type and status, then choose **Select tasks**. Select individual rows or the displayed active tasks in one group. **Review stop** shows the exact runs, including which actions only end observation. Clear **Notify bound sessions when tasks stop** to stop session-bound runs without sending messages. **Confirm stop** applies that selection even if more work arrives.

To review this chat’s active servers in its Desktop terminal, run `ajr search --current-chat --status active --task-type background_server --limit 100`. CLI `--task-type` and MCP `query.task_type` accept `local`, `background_server`, `remote`, `github_actions`, `ai` and historical `retired_observation`. Active queries skip terminal history.

After checking the jobs and obtaining authorization for those targets, copy each local Job/Run pair from the results. Use `ajr stop-batch <job-id>:<run-id> <job-id>:<run-id>` or call `job_stop_batch` with the following arguments.

```json
{"runs":[{"job_id":"<job-1>","run_id":"<run-1>"},{"job_id":"<job-2>","run_id":"<run-2>"}],"grace_seconds":5}
```

- Supply 1–100 distinct jobs. A missing job, duplicate or mismatched run rejects the whole request. An already ended run keeps its outcome. Requests are recorded together and runners finish independently.
- For each `stop_outcome`, `requested` means pending. Read `status` for `terminal_observed` or `already_terminal`. If the response is lost, inspect the original IDs.
- With `observation_only=true`, the external job continues. Stopping an active Goal member cancels automatic continuation for its group and leaves unselected jobs running.

## Inspect from a terminal

```bash
ajr inspect
ajr inspect <job-id>
ajr inspect <job-id> --watch
ajr inspect <job-id> --json --compact
```

`inspect` is read-only—it never starts a daemon or migrates a database. Against a stopped compatible profile, it returns an `offline_snapshot` (process liveness unverified). `--watch` refreshes every second until Ctrl-C (Agent clients should call `job_inspect` once when needed rather than polling).

Each stream maintains a rolling 64-KiB tail and total-byte offset independent of its 16-MiB raw prefix, so output detection continues even after the prefix fills. Observation timestamps refresh roughly once per second while running; an observation age over five seconds warrants investigation, though silence alone does not prove a hang.

## Notification status and compact results

Open the **Feedback** tab in the Web UI (or inspect `notifications` and `feedback` in CLI/MCP):

- **Notifications & recovery:** Leads with delivery status (`pending`, `retrying`, `stopped`, `inbox-only`, or `accepted_by_host`) and the next action when recovery or Goal handoff is needed. Expand Goal diagnostics and paged delivery attempt history for details. Host acceptance never confirms Agent execution.
- **Mid-run feedback:** Shows active rule counts, quiet-output advisories, pending stages waiting for cooldown, and editable shortcuts for stage, remote-alert, and elapsed-time rules (only **Save** writes changes).
- **Recovery plans:** Read-only `notifications.recovery.plan` prioritizes active Goal handoffs over ordinary binding recovery and provides exact-profile `connect --recover` commands for use from the original chat terminal (the browser cannot authenticate a chat or rebind targets).
- **Compact inspection:** Default MCP `job_inspect` and CLI `inspect <job-id> --json --compact` return status-first exact-run timing, recent progress/milestones, CI highlights, and event/delivery cursors. Raw output text is omitted by default on `completed`, active, and `skipped` runs (retaining byte-count metadata), bounded to 1 KiB per non-empty stream on failures, and controllable via `include_output=true` (CLI `--include-output`, up to 2 KiB per stream) or `include_output=false` (`full=true` or ordinary CLI JSON returns complete records).

## Read and export retained logs

Native `exec`/`shell` runs retain a **16-MiB prefix** plus **four rotating 1-MiB recent segments** per stream (old runs and remote copies retain prefix/tail limits). Evicted middle output is marked explicitly—byte offsets are never renumbered.

```bash
ajr search --text "project tests" --status failed --cwd project --limit 20
ajr search-logs <job-id> --stream stderr --text "error" --limit 20
ajr logs <job-id> --stream stderr --tail --limit 4096
ajr logs <job-id> --stream stderr --cursor 0 --limit 4096
ajr logs <job-id> --stream stderr --export ./stderr.txt
```

- **History search (`ajr search` / `job_search`):** Cursor-scans validated hot and archived jobs by title, full local or submitted remote launch command, target ID, workspace directory, status (`active` or state), and creation timestamp. Continue `next_cursor` while `has_more=true`, even across empty pages. Works on stopped profiles.
- **Log search (`ajr search-logs` / `job_search_logs`):** Case-sensitive literal byte search over retained ranges with original `offset`/`end`, context, and explicit `gaps`. Continue `next_cursor` with the returned fixed `end` until `complete=true`.
- **Tail-first & cursor log reads (`ajr logs` / `job_logs`):** Default read limit is 4 KiB. Pass `--tail` (MCP `tail=true`, cannot combine with nonzero `--cursor`) to fetch the latest contiguous retained bytes ending at `retained_end` without scanning from offset 0. Compact MCP `job_logs` omits constant retention-cap metadata and empty `gaps`/`skipped` fields unless present (`full=true` returns the full envelope).
- **Log export (`--export <new-file>` or Web UI):** Exports retained UTF-8-lossy text with `[AgentJobRelay missing bytes A..B]` gap markers. CLI refuses to overwrite existing files and does not combine `--export` with `--follow`, `--tail`, `--cursor`, or `--limit`.

## Install persistent rules

```bash
ajr start --no-output 10m --action alert -- <program> <arguments...>
ajr monitor add <job-id> --contains 'CUDA out of memory' --stream stderr --action stop --grace 30s
ajr monitor add <job-id> --elapsed 2h --action alert
ajr monitor list <job-id>
ajr monitor update <job-id> <rule-id> --revision 1 --no-output 20m --action alert
ajr monitor disable <job-id> <rule-id> --revision 2
ajr monitor enable <job-id> <rule-id> --revision 3
ajr monitor remove <job-id> <rule-id> --revision 4
```

- **Conditions:** Combined-stream silence (`--no-output`), total elapsed time (`--elapsed`), case-sensitive literal output (`--contains`), structured progress (`--progress`), or native-remote alert subscription (`--remote-alert`). Start accepts one CLI rule; MCP `spec.monitor_rules` accepts up to 16.
- **Revisions & quotas:** Edits require the last observed `--revision` to prevent conflicting updates. Literal/time rules fire once per revision until explicitly rearmed (`enable`); progress and remote-alert rules use cooldowns and budgets. Each job retains up to 16 rule identities (including removed rules) and 128 revisions per rule.
- **Actions & notifications:** Default action is `alert`; `stop` terminates the workload tree with `--grace`. Adding `--notify-agent` enqueues an alert to the job's existing bound session (it never guesses a session). Terminal outcomes supersede unresolved alerts. Runner-owned rules continue firing even if the browser, chat, or daemon stops.

For structured `AJR_PROGRESS` rules and checker recipes, see [mid-run feedback](progress.md); for remote runner alerts, see [remote execution](remote-execution.md#send-intermediate-feedback-to-the-origin).

## Stop and observe the result

```bash
ajr stop <job-id> --grace 30s --wait 10s
ajr stop <job-id> --grace 0 --wait 5s --no-notify
```

`stop_outcome=requested` confirms persistence; `terminal_observed` confirms a terminal state arrived before `--wait` expired (defaults: 5s grace, 0s wait; bounds: 0–300s grace, 0–30s wait). Add `--no-notify` (MCP `notify=false`, or uncheck **Notify session** in the Web UI) to deactivate the job's active wake targets and cancel unresolved notifications so stopping the task sends no message to its bound session while retaining task history and origin metadata. Already completed jobs stay completed. Linux stops process groups plus live-runner adopted descendants via parent-verified pidfds; Windows uses best-effort Ctrl-Break followed by Job Object termination.

`ajr daemon stop` stops dispatch and Web access while independent runners keep executing rules, writing logs, and persisting terminal results.
