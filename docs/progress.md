# Mid-run feedback and structured progress

[Documentation index](README.md) · [Monitoring & Web UI](runtime-monitoring.md) · [Protocol](protocol.md)

Use a literal marker rule for a few fixed checkpoints, or structured `AJR_PROGRESS` frames for changing stages, steps, and numeric metrics. The detached runner evaluates rules even when the chat, browser, or daemon is disconnected. Notifications use the job's existing bound session; host acceptance (`accepted_by_host`) remains distinct from observed Agent execution.

For copyable end-to-end prompts, see [example prompts](test-prompts.md) ([简体中文](test-prompts.zh-CN.md)).

## Choose and verify feedback before yielding

For work expected to take longer than ~10 minutes, plan captured stdout/stderr and a few meaningful updates (roughly every 10–30 minutes for multi-hour jobs) unless the user asked to "only notify at the end." Short tasks usually need only completion notification.

- **Keep output visible:** Avoid flags that silence or buffer all output until exit; install initial rules before the first output arrives. If no progress source exists, a one-shot `--elapsed` alert can prompt a bounded status check without fabricating percentages.
- **Respect authorization:** Use `notify_agent: true` with an actual bound session; Goal waits additionally require user authorization for intermediate feedback and pause/restoration.
- **Check receipts:** Admission and `job_inspect` return a read-only `feedback` receipt showing persisted rules, runner application state, active targets, and `feedback.visibility` advisories (`quiet_output` or `no_mid_run_notification` after 10 minutes—informational only; Relay never auto-creates rules or alerts).

| `feedback.status` | Meaning |
|---|---|
| `not_configured` | No enabled mid-run rule (completion notification is unaffected) |
| `local_only` | Enabled rules record local evidence without notifying an Agent |
| `inbox_only` | Notifying rules exist, but the host has no automatic continuation |
| `configured` | Notifying rules and an eligible host target exist |
| `unbound` / `binding_unavailable` | No active target, or registration expired/invalidated |
| `exhausted` | One-shot rule revisions or the job-wide progress budget are exhausted |
| `goal_completion_only` | Goal member has no notifying rules; final completion is merged |
| `goal_feedback` / `goal_feedback_exhausted` | Goal uses temporary restoration/re-pause, or hit its 32-cycle budget |
| `goal_wait_closed` | Local monitoring remains active, but automatic Goal control is closed |
| `terminal` | Run has ended; inspect retained results |
| `unknown` | Job was admitted, but feedback diagnostics failed (keep original IDs; do not resubmit) |

## Reuse a marker rule

Install an initial `contains` rule before the workload prints the marker:

```json
{"condition":{"kind":"contains","text":"AJR_MILESTONE ","stream":"stdout"},"action":"alert","notify_agent":true}
```

Matches span chunk boundaries and continue past the 16-MiB log prefix. Literal rules fire once per revision until explicitly rearmed.

## Emit structured progress

Write a single newline-terminated UTF-8 JSON line prefixed with `AJR_PROGRESS ` to stdout or stderr and flush it:

```python
import json
print("AJR_PROGRESS " + json.dumps({
    "v": 1, "source": "training", "seq": 1,
    "stage": "checkpoint", "step": 100, "total": 1000,
    "metrics": {"loss": 0.08}
}), flush=True)
```

Validation and bounds:

- Each `source` (`1..32` ASCII `[A-Za-z0-9._-]`) owns a strictly increasing positive `seq` (≤ $2^{53}-1$); duplicates and older sequences are ignored.
- Include at least one of `stage` (1–64 bytes), `step` (with optional positive `total >= step`), or `metrics` (up to 8 finite numbers with $|v| \le 10^{100}$). Optional `observed_run` (1–256 bytes) is untrusted metadata only.
- Frames cap at 4,096 bytes per line; invalid lines remain ordinary log text and increment `rejected`. At most 8 sources and 256 retained progress events per job. Frames never change process lifecycle outcomes—a stage named `completed` is data, not process exit.

## Configure repeated feedback

Pass progress rules in `spec.monitor_rules`, `ajr start --progress`, `ajr monitor add --progress`, or the Web UI rule editor:

```json
{"kind":"progress","source":"training","trigger":{"kind":"stage","stage":null},"cooldown_seconds":30}
{"kind":"progress","source":"training","trigger":{"kind":"step","every":100},"cooldown_seconds":60}
{"kind":"progress","source":"training","trigger":{"kind":"metric","name":"loss","comparison":"le","value":0.1},"cooldown_seconds":60}
```

```bash
ajr monitor add <job-id> \
  --progress '{"source":"training","trigger":{"kind":"metric","name":"loss","comparison":"le","value":0.1},"cooldown_seconds":60}' \
  --notify-agent
```

- **Triggers:** `stage` fires on the first stage and subsequent changes (or an exact stage name); `step` fires when crossing each `every` interval; `metric` supports `lt`, `le`, `gt`, `ge`.
- **Cooldowns & budgets:** Cooldown is 1–604,800 seconds per revision, capped at **128 progress alerts per job** and **1 enqueued progress notification per second per job**. For notifying `action=alert` stage rules, Relay retains the latest matching stage during cooldown/rate limiting and drains it automatically once eligible without requiring new output (coalescing intermediate stage changes into one slot; `activity.pending_stages` exposes pending items).
- **Edits & durability:** Rule edits require `--revision` and apply to future frames only. Samples, counters, milestones, and outbox entries commit atomically in SQLite, survive archival/backups, and never emit post-terminal alerts. Final completion events carry a bounded (≤ 3,000 bytes) milestone summary.

## Reference checker for checkpoints or external files

Use [examples/progress_checker.py](../examples/progress_checker.py) to watch an atomically updated local JSON status file pinned to an exact `observed_run` without keeping an Agent alive:

```bash
python3 examples/progress_checker.py --status-file .tmp/workload-status.json \
  --observed-run target:job:run:attempt-1 --marker-stage checkpoint \
  --timeout-seconds 3600 --interval-seconds 2
```

Submit the checker as a bound job with an initial `contains` or `progress` rule (source `checker`). It verifies `observed_run`, ignores stale sequences, backs off on missing/invalid files, and exits on a matching `terminal: true` snapshot or its overall deadline. Stopping the checker stops observation only.

For native remote jobs, place progress rules on the remote runner (`remote.intent.spec.monitor_rules`) and subscribe from the origin using a `remote_alert` rule—see [remote execution](remote-execution.md#send-intermediate-feedback-to-the-origin).
