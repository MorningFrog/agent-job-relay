# Using AgentJobRelay

[Documentation index](README.md) · [Command reference](commands.md) · [Monitoring & Web UI](runtime-monitoring.md) · [Troubleshooting](troubleshooting.md)

Examples below use the global CLI shorthand `ajr` (which selects the online ChatGPT/Codex profile). Substitute `"$AJR_INSTALL_ROOT/relay"` (`relay.cmd` on Windows) for a native offline installation. Always keep the same profile across plugin, terminal, and browser. See [entry points & profiles](commands.md#choose-the-entry-point-and-profile) and [Windows guide](windows.md).

## Agent quick start

Run `ajr instructions` through the selected launcher and read the JSON `workflow` field. Append one topic, for example `ajr instructions delegate`. Use the topics offered by that installation. Relay 0.4.0 adds chat and type filters, selected stops, and separate management, AI and panel topics.

| Intent | First action | What to check |
|---|---|---|
| Review this chat’s work | `ajr search --current-chat --status active --limit 100` in its Desktop terminal, or [`job_search` with a known caller key](runtime-monitoring.md#find-a-chats-tasks) | Match existing Job/Run IDs and workspace. Use `manage` for [group controls](runtime-monitoring.md#review-and-stop-several-tasks). |
| Submit a command or server | Read `delegate`, then [bind the caller](#submit-through-mcp-with-same-chat-notification) | Save each accepted Job/Run pair, including queued work. Follow the receipt. |
| Handle a Goal | Read `goal` | Follow the original wait and revision. Only an actual user reply grants pause consent. |
| Delegate to another model or use a remote runtime | Read `delegate` and `ai` or `remote` | Verify user scope and the exact target before dispatch. |
| Read an outcome or diagnose a missing notification | Read `feedback` or `recovery` | Inspect the original job. Evaluate delivery separately. |
| Open the panel | Read `panel` | Reuse the verified task manager tab. A panel-only request needs no submission. |

[All MCP tools by purpose](commands.md#mcp-tools-by-purpose) · [Example prompts](test-prompts.md)

## Run tasks and local services from chat

In a local ChatGPT Desktop chat with **AgentJobRelay** selected, describe your task in natural language—no binary paths or session IDs are needed:

- **Long-running work:** builds, test suites, training jobs, or large scans.
- **Persistent local services:** for example, when you ask the Agent to start a local web server to preview or demonstrate a web page, running it through AgentJobRelay gives it a tracked Job ID, live logs, and clean process-tree shutdown via `job_stop` or the task manager.

The plugin obtains a fresh caller binding from the initiating chat's terminal, submits the job and opens the bundled task manager beside the chat when supported. The Agent can then yield or continue independent work in [Persistent mode](#use-codex-persistent-mode). If host binding is unavailable, the Agent reports that limitation instead of guessing a chat. Host acceptance (`accepted_by_host`) is separate from observed Agent continuation, and standalone Codex CLI provides an inbox only.

With Relay 0.4.0+, ask “Which jobs did this chat submit?” or run `ajr search --current-chat` from the chat’s Desktop terminal. In the Web UI, open a task and choose **Show chat tasks**. See [session filters and pagination](runtime-monitoring.md#find-a-chats-tasks).

## Follow a job in Codex

With Relay 0.3.0 and Codex CLI 0.180.0 or later, ask “Follow this job here and show progress until it finishes.” When `job_doctor` reports `mcp_task_follow`, the Agent can pass the original Job and Run IDs to [one foreground wait](protocol.md#foreground-observation-with-mcp-tasks). Codex displays numeric progress when available and returns the job outcome. Interrupting the wait leaves the job running. For background work, persistent services and active Desktop Goals, use the normal notification or inbox workflow. Following a job keeps the current turn open and cannot wake a closed chat.

## Run and inspect tasks from the CLI

```bash
ajr start --title "Cargo check" --timeout 60 --idempotency-key build-001 -- cargo check
ajr start --shell 'printf "out\n"; printf "err\n" >&2'
ajr list
```

Using the returned `job.job_id` as `$JOB_ID`:

```bash
ajr status "$JOB_ID"
ajr inspect "$JOB_ID"
ajr logs "$JOB_ID" --stream stderr --tail --limit 4096
ajr logs "$JOB_ID" --stream stderr --cursor 0 --limit 4096
ajr logs "$JOB_ID" --follow                   # Ctrl-C stops only the viewer
ajr logs "$JOB_ID" --export ./job-output.txt  # Export retained text with gap markers
ajr events "$JOB_ID"
ajr wait "$JOB_ID" --after 0 --seconds 10
ajr stop "$JOB_ID" --grace 30s --wait 10s
```

Key behaviors:

- **Arguments & environment:** `--` separates executable arguments from relay flags; shells must be opted into explicitly via `--shell`. CLI defaults `cwd` to your current directory; MCP takes an absolute `cwd` from the binding or spec. Explicit `env` overrides are stored privately and omitted from status output. Commands execute with your OS permissions.
- **Daemon & idempotency:** The first submission starts the daemon automatically. Resubmitting an identical spec with the same `--idempotency-key` returns the original job; changed settings conflict, and intentional reruns need a new key. `stop` is idempotent and never changes an already completed job into `cancelled`.
- **Task titles:** Pass `--title "<short purpose>"` (or MCP `spec.title`, 1–80 Unicode characters) to display a readable name in the Web UI and search while keeping the full command in details. Titles are immutable once admitted.
- **Pagination & logs:** `list`, `events`, and `delivery` return `next_cursor` (pass to `--after`). Log cursors are absolute byte offsets. Native runs retain a 16-MiB prefix plus four rotating 1-MiB recent segments per stream, with explicit gap markers for evicted middle output. Agents should not loop on `wait` or `logs --follow`.

## Inspect, monitor, and open the Web UI

Use `ajr ui`, `ajr inspect [job-id] [--watch]`, `ajr monitor add/list/update/enable/disable/remove`, `ajr search`, and `ajr search-logs` from the terminal or bundled Web UI. Monitor rules run inside the independent runner and survive browser, chat, or daemon disconnects. See [monitoring & Web UI](runtime-monitoring.md).

## Execution slots and FIFO queue

**Relay 0.5.0+** schedules each type independently. Finish older runs before upgrading the [task database](data-maintenance.md) to schema v18. Relay 0.4.1 uses one shared queue with 8 parallel and 64 extra waiting jobs.

| Task | CLI scope | Parallel | Extra waiting |
|---|---|---:|---:|
| Local command | `local` | 8 | 64 |
| Explicit background server | `background_server` | 8 | 8 |
| AI delegation | `ai` | 8 | 8 |
| GitHub Actions observation | `github_actions` | 8 | 16 |
| All remote observations | `remote` | 16 | 32 |
| Each remote target | `remote_default` or `remote:<target_id>` | 8 | 16 |

Relay assigns the queue at submission. Use `--background-server` for a local foreground process serving requests. Ordinary `ssh` and `gh` commands count as local commands. AI tools keep their own limits, by default two unfinished jobs per tool including queued work.

Remote starts and attachments to the same target share an observation queue. The target accounts for command execution separately. Relay serves each queue in submission order. When a target is full, the oldest eligible task on another target can use the next remote slot. A disconnected observer retains its slot while reconnecting.

Open **Parallelism and queues** in the Web UI or run these commands with the same profile. Replace `$TARGET_ID` with the UUID from [remote setup](remote-execution.md#prepare-a-remote-profile).

```bash
ajr budgets
ajr budgets local --parallel 6 --waiting 32
ajr budgets remote_default --parallel 4
ajr budgets "remote:$TARGET_ID" --parallel 2 --waiting 0
ajr budgets "remote:$TARGET_ID" --reset
ajr budgets --reset
```

Each group needs at least one parallel slot and can have zero extra waiting slots. The profile defaults to 48 parallel and 128 extra waiting slots, with configurable totals up to 64 and 256. Remote capacity counts once through the remote total. Each target inherits the remote default until you save a target override. Reset that target to resume inheritance. The profile stores up to 256 target overrides.

Raising a limit lets eligible tasks start immediately. Lowering it keeps accepted work, order and deadlines. You may need to wait for earlier tasks to finish before reallocating their slots. Settings follow the task database through backup and restore.

A queued job is already accepted. Check `job.scheduling` for its position and reason, or use MCP `job_doctor` to read `bounded_queue.groups`. The default first-launch deadline is 24 hours after admission.

```bash
ajr start --timeout 600 --queue-timeout 30m --title "Project tests" -- cargo test
ajr start --no-queue -- cargo check   # Reject immediately if no local slot is available
```

- In MCP/JSON, omit `spec.queue_timeout_seconds` for the 24-hour default, pass `1..604800` for a custom wait limit, or pass `0` to disable queuing.
- The queue deadline runs from admission until the first launch reservation; execution timeout and silence/elapsed rules begin when execution starts.
- Stopping an unstarted job with waiting enabled cancels it locally before launch without executing any command or contacting a remote target. Unchanged-key retries preserve the original IDs and queue deadline. The daemon must stay running to schedule or expire queued jobs.

## Submit independent commands together

Submit 1–16 independent job specifications in one request using `start-batch --file` or MCP `job_start_batch`. Save a JSON array to `batch.json` (each item requires a distinct `idempotency_key` and absolute `cwd`):

```json
[
  {"command":{"kind":"exec","program":"cargo","args":["check"]},"cwd":"<absolute-project>","idempotency_key":"checks-001"},
  {"command":{"kind":"exec","program":"npm","args":["test"]},"cwd":"<absolute-project>","idempotency_key":"tests-001"}
]
```

```bash
ajr start-batch --file batch.json
```

- Use `--file -` to read stdin. Inside a ChatGPT Desktop chat terminal, `--wake` binds every item to that chat; MCP takes `{"specs":[...],"binding":<fresh-binding>}`.
- Invalid envelopes, missing/duplicate keys, forward/unknown `after[].key` links, or conflicting bindings reject the whole request before admission. Without `workflow`, items are admitted in order returning `{accepted, rejected, results: [{index, idempotency_key, accepted, result|error}]}` (propagating upstream rejections to dependent `after[].key` items); with `workflow`, all 1–16 items validate and commit atomically in one transaction.
- `accepted` counts both newly admitted and identical pre-existing jobs. After a lost response, retry the exact same keys and specifications to retrieve committed IDs and retry uncommitted items.

### Orchestrate multi-step DAG workflows

To run deterministic multi-step pipelines—such as parallel `remote` jobs feeding a local `rsync` pull and evaluation, with optional `terminal` cleanup—keep each step in its own task type and link them with `after` edges (`[{"key":"<earlier>","on":"completed|failed|terminal"}]` and `after_join: "all"|"any"`) inside `job_start_batch` / `start-batch` with top-level `workflow`:

```json
{
  "workflow": {"title": "Train and evaluate", "fail_fast": true},
  "specs": [
    {
      "title": "Remote shard A",
      "command": {"kind": "remote", "remote": {"target_id": "<target-uuid>", "transport": {"program": "ssh", "args": ["..."]}, "intent": {"kind": "launch", "spec": {"command": {"kind": "exec", "program": "python", "args": ["train.py", "--shard", "a"]}, "cwd": "<remote-dir>"}}}},
      "cwd": "<local-dir>",
      "idempotency_key": "train-a"
    },
    {
      "title": "Remote shard B",
      "command": {"kind": "remote", "remote": {"target_id": "<target-uuid>", "transport": {"program": "ssh", "args": ["..."]}, "intent": {"kind": "launch", "spec": {"command": {"kind": "exec", "program": "python", "args": ["train.py", "--shard", "b"]}, "cwd": "<remote-dir>"}}}},
      "cwd": "<local-dir>",
      "idempotency_key": "train-b"
    },
    {
      "title": "Pull & evaluate",
      "command": {"kind": "exec", "program": "python", "args": ["pull_and_eval.py"]},
      "cwd": "<local-dir>",
      "idempotency_key": "eval-all",
      "after": [{"key": "train-a"}, {"key": "train-b"}]
    },
    {
      "title": "Cleanup remote scratch",
      "command": {"kind": "exec", "program": "ssh", "args": ["training-host", "rm -rf /tmp/scratch"]},
      "cwd": "<local-dir>",
      "idempotency_key": "cleanup",
      "after": [{"key": "train-a", "on": "terminal"}, {"key": "train-b", "on": "terminal"}]
    }
  ]
}
```

- **DAG topologies & joins:** Each job can declare 1–16 backward `after` edges (by `after[].key` in a batch or pinned `{job_id, run_id}` on existing runs, up to depth 16; CLI `start` accepts repeatable `--after <job-id>:<run-id>` and `--after-join all|any`). Default `after_join: "all"` releases when all edges match and fails fast to `skipped` with transitive `root_cause` on the first mismatch; `after_join: "any"` releases on the first matching edge (ideal for multi-branch `on: "failed"` handlers).
- **Atomic admission, single wake & `fail_fast`:** Passing `workflow: {title?, fail_fast?, notify?}` validates and admits all steps in one SQLite transaction (rolling back cleanly on any error; identical retries return the same `workflow_id`) and sends **one** concise completion notification when the whole workflow settles (no manual `notify_terminal: false` needed on intermediate steps). With `fail_fast: true`, any failure/timeout/orphan cancels queued non-handler siblings and requests graceful stop on running siblings while still letting `on: failed` / `on: terminal` handlers run.
- **One-call inspect & stop:** Inspect an entire workflow in one call via `job_inspect(workflow_id=...)` / `ajr inspect --workflow <id> --json --compact`, or abort it atomically via `job_stop(workflow_id=...)` / `ajr stop --workflow <id> [--no-notify]` (cancelling waiting handlers before stopping active runs). Waiting nodes never occupy parallel slots or block ready FIFO tasks, and their queue deadline starts at `ready_at`.

## Submit through MCP with same-chat notification

1. Run `ajr connect --cwd <absolute-project> --request-label "<purpose>"` in the initiating Desktop chat’s terminal. Submit only with `status=ready` and a returned binding. For consent or a pending handoff follow [Goal waiting](goal-waiting.md).
2. Pass the entire `binding` unchanged to `job_start` alongside `spec.command`, a short `spec.title` and a stable `spec.idempotency_key`. Keep any `goal_wait_id` inside the binding.
3. Save `job.job_id` and `job.run_id`. Follow any Goal continuation immediately. Check `wake.mode` and `feedback`, then reuse the task panel when supported.
4. On completion notification, rely on the reported status and exit code first—skip reading logs for completed exit-0 tasks unless specific output was requested, and use `job_inspect`, `job_search_logs`, or `job_logs(tail=true)` only on demand.

Shared-host MCP rejects `wake_me=true` and `job_connect_session` because its process environment cannot identify a chat.

## Use Codex Persistent mode

In [Persistent mode (∞)](https://learn.chatgpt.com/docs/long-running-work), Codex can keep one turn open. With Relay 0.3.2+, use the ordinary binding when `ajr connect` reports `status=ready`, `goal_state_verified=true`, `goal_status=null` and no outstanding handoff. No pause permission is needed. Always follow a returned [native Goal](../GLOSSARY.md) handoff, regardless of the mode or the slash command used to enter it.

With `wake.mode=host`, continue independent work or use the host's interruptible rest. Handle each result once using its Job and Run IDs, even if it arrives during the current turn. Avoid polling or restarting work after a disconnect. If the transport acknowledgement was lost, `delivery_observed` means Relay found the notification in the original chat. It does not prove the Agent acted on it. See [verification limits](live-e2e.md#codex-persistent-mode).

## Wait with an active Goal

When a ChatGPT Desktop chat has an active Goal without pause consent, `ajr connect --request-label "<brief task>"` returns `status=needs_confirmation`. The Agent asks once via `job_goal_consent`; one natural affirmative reply covers remaining rounds of the same request for the lifetime of that Goal. Reconnect with `--request-id <id>` for each round, submit the binding, acknowledge the native Goal pause, and yield. See [Goal waiting](goal-waiting.md).

## Weekly quota reminders

In 0.2.0 or later, open **Quota** in `ajr ui`. Codex uses the existing session monitor. For Antigravity, click **Refresh status** for a single check or enable automatic checks and save. The daemon runs [`agy usage --json`](https://antigravity.google/docs/cli/commands/usage/) on the enabled, configured installation or the first discovered installation if none is configured. This requires a supported sign-in and CLI v1.5.22 or later. A Gemini API key alone does not support that command. Automatic checks run every 15 minutes, every 5 minutes during the last 24 hours, with backoff after errors.

1. Under **Monitoring and reminders**, select the providers. Both are selected by default. The initial rule triggers when at most 24 hours remain before weekly reset and at least 50% of quota remains.
2. Edit the hours, minutes and percentage, or select **Add reminder**. Save 1–32 distinct times from one minute to seven days, each with a threshold of 1–100%. For example, add a second reminder at 3 hours and 15%. When rules overlap, only the most urgent qualifying rule fires. Earlier stages are skipped.
3. Select **Desktop notifications** if desired, then **Save settings**. The desktop language follows the UI at save time. Keep the daemon running. The navigation badge and **Reminder history** work without desktop notifications. A current reminder can be muted for this cycle or snoozed for one hour if enough time remains.

The daemon checks for due reminders about every 30 seconds and on new readings. Only explicit weekly windows with a remaining percentage and future reset qualify. Failed, stale and incomplete observations cannot trigger alerts. Codex uses a hashed account identifier. Antigravity groups are scoped to the installation and profile because the probe does not establish account identity. Refresh after switching accounts. The same group and reset time on that installation can share a mute or reminder record across accounts.

Settings, cycle deduplication and the latest 256 reminders persist in the local profile's `quota.sqlite3`, outside job backups. Desktop delivery requires an interactive desktop and `notify-send` on Linux, Windows PowerShell with Windows Forms on Windows, or `osascript` on macOS. Submission cannot prove that a banner appeared. An uncertain submission is never retried automatically. No quota reminder runs a job or wakes a chat.

## Manage Codex sessions (experimental)

Open **Codex sessions** in `ajr ui` to check account quota windows, opt individual chats into automatic resume after quota recovery, or queue prompts and images for new ordinary or Goal chats under **Deferred messages**. See [Codex sessions](codex-sessions.md).

## Remote tasks and workflow observation

Launch or attach to pinned remote commands over authenticated stdio (`remote init` / `remote serve`) or observe an existing GitHub Actions attempt read-only via `start-spec --file` or MCP `job_start`. See [remote execution](remote-execution.md).

## Recover notifications

After a host restart or invalidated endpoint, run from the **same chat's terminal**:

```bash
ajr connect --recover
ajr connect --recover --apply
```

The first command previews eligible targets without modifying anything; `--apply` restores matching deliveries for that logical chat while preserving delivery IDs, original expiry, and attempt history (excluding accepted/expired events and live claims). Commands are never rerun. MCP supports the same flow via `job_recover_session` with a fresh `binding`.

- Temporary delivery errors retry with bounded exponential backoff until the 24-hour event TTL; identity failures pause in `retry_wait` for recovery; unsupported capabilities dead-letter immediately.
- Inspect deliveries with `ajr delivery list --job-id "$JOB_ID"` and `ajr delivery attempts "$DELIVERY_ID"`. Explicit `ajr delivery retry "$DELIVERY_ID"` renews TTL without rerunning the job.
- Automatic bindings renew their 24-hour lease at delivery time after verifying the same endpoint fingerprint and capability.

## Advanced session, daemon, and data commands

- **Manual inbox registration:** `ajr session register --agent codex_cli --session-id <id> --instance-id <id> --host-id <id>`, then use the returned `session.key` with `start --session` and `inbox <session-key>`.
- **Daemon lifecycle:** `ajr daemon start` starts/reuses the profile daemon without a job; `ajr daemon stop` stops dispatch and Web access while detached runners continue persisting results. Runtime-starting commands automatically replace older same-profile daemons after version and schema checks.
- **Data maintenance:** The daemon automatically archives old completed history and rotates verified daily local backups. Inspect or configure via `ajr data status`, `ajr data policy`, `ajr data backup`, and `ajr data check`. See [data maintenance](data-maintenance.md).
- **Claude Code:** Uses `${CLAUDE_SESSION_ID}` in inbox-only mode. See [host plugins](host-plugins.md).
