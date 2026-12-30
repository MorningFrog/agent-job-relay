# Remote tasks and workflow observation

[Documentation index](README.md) · [Commands](commands.md) · [Protocol](protocol.md)

Use the CLI, MCP or Web UI to follow external tasks and receive same-chat notifications. Relay 0.5.0+ gives GitHub Actions and each remote target [separate observation queues](usage.md#execution-slots-and-fifo-queue).

## Execution owners and stop semantics

| Task type | Execution owner | What `ajr stop` does |
|---|---|---|
| Remote launch | Pinned remote AgentJobRelay profile & detached runner | Requests graceful/forced cancellation of that exact remote Job/Run and awaits terminal evidence |
| Remote attach (default) | Existing remote runner | Stops local observation only; remote workload keeps running |
| Remote attach (`allow_stop=true`) | Existing remote runner (explicit control) | Requests exact-run cancellation |
| GitHub Actions attempt | GitHub Actions | Stops local observation only; never dispatches, reruns, or cancels CI |

The reference remote path only needs a copy of the native `agent-job-relay` binary on the remote Linux or Windows host—no remote plugin, system service, or training-framework integration is required.

## Prepare a remote profile

Copy the matching native executable to the remote host, choose a private remote state directory, and initialize its stable `target_id` UUID:

```bash
agent-job-relay --state-dir "$AJR_REMOTE_STATE" remote init
```

Save the returned `target_id`. Repeating `remote init` preserves it without starting a daemon. Do not delete the remote state directory while runs are active. (Restored backups exclude `target_id` so a restored profile cannot silently impersonate the original host.)

SSH is the reference transport using your existing SSH alias and keys: the fixed remote command runs `agent-job-relay --state-dir <remote-state> remote serve`, which handles one bounded JSON stdin/stdout request and exits while its remote daemon and runner continue independently. Workload arguments, `cwd`, and `env` travel over stdin and are never interpolated into the SSH command line.

## Launch a remote command

Save `remote-job.json` (replacing the target UUID and absolute local/remote workspace paths):

```json
{
  "command": {
    "kind": "remote",
    "remote": {
      "target_id": "<remote-target-uuid>",
      "transport": {
        "program": "ssh",
        "args": ["-T", "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes", "training-host", "\"$HOME/.local/bin/agent-job-relay\" --state-dir \"$HOME/.local/state/ajr-remote\" remote serve"]
      },
      "intent": {
        "kind": "launch",
        "spec": {
          "command": {"kind": "exec", "program": "python", "args": ["train.py", "--resume", "checkpoint.pt"]},
          "cwd": "<absolute-remote-workspace>",
          "env": {"PYTHONUNBUFFERED": "1"},
          "timeout_seconds": 86400,
          "monitor_rules": [{"condition": {"kind": "no_output", "seconds": 1800}, "action": "stop", "grace_seconds": 60}]
        }
      }
    }
  },
  "cwd": "<absolute-local-workspace>",
  "idempotency_key": "training-observation-001"
}
```

```bash
ajr start-spec --file remote-job.json
ajr inspect <local-job-id> --json
ajr logs <local-job-id>
ajr stop <local-job-id> --grace 60s --wait 10s
```

- **Timeouts:** Top-level `timeout_seconds` is an *observation deadline* (ends locally as `orphaned` without stopping remote work). Inner `intent.spec.timeout_seconds` belongs to the remote runner and stops the workload.
- **Notifications:** Use `start-spec --wake` from a Desktop chat terminal or pass a fresh `binding` to MCP `job_start`.
- **Remote + local DAG workflows:** To run local pulls (`rsync`/`scp`), multi-remote fan-in joins, or post-processing steps automatically after remote jobs finish without wrapping `ssh && rsync` in a local shell, submit remote and local steps together via `start-batch` / `job_start_batch` using `after` (`[{"key":"..."}]`, `after_join: "all"|"any"`) and `workflow: {title?, fail_fast?}` for atomic admission and a single merged wake. Put `after`, `after_join`, and `notify_terminal` on the outer `StartSpec`, never inside `remote.intent.spec`. Observer timeouts (`orphaned`) and remote failures skip impossible downstream nodes atomically and propagate the originating `root_cause` through nested workflows. See [DAG workflows](usage.md#orchestrate-multi-step-dag-workflows).
- **Inspecting submitted commands:** Task details, list previews, and `ajr search` show submitted remote launch commands alongside separate local observer and remote execution directories and Job/Run IDs (never expanding `env` or transport args). Attach runs lack saved command metadata in protocol v1 and are labeled explicitly.

## Send intermediate feedback to the origin

To forward typed alerts from a pinned native remote runner back to your originating chat without a separate checker or remote chat credentials:

1. Put the detection rule (with `notify_agent: false`) on the remote runner in `remote.intent.spec.monitor_rules`:

```json
{"condition":{"kind":"progress","source":"training","trigger":{"kind":"stage"},"cooldown_seconds":60},"action":"alert","notify_agent":false}
```

2. Add a `remote_alert` subscription (with `notify_agent: true`) to the outer local specification—or attach it to a running observer:

```bash
ajr monitor add <local-job-id> --remote-alert '{"rule_id":null,"cooldown_seconds":600}' --notify-agent
```

Set `rule_id` to a specific remote rule UUID or `null` to subscribe to all remote alerts. Event cursors, bounded evidence, and outbox rows commit transactionally; backlog coalesces on reconnect, latest candidates retained during cooldown drain once eligible, and remote stop actions never grant local control. Limits: 1–604,800s cooldown, 128 local remote-alert records per job, 1 notification/second per job.

## Reconnect or attach

Transport disconnects keep observation active with bounded reconnect backoff. Lost launch acknowledgements reuse the origin Job/Run key without duplicating execution; local observer death is automatically recovered under the original run lock and raw-byte cursors.

To attach to an already-running remote job, replace `intent` with:

```json
{"kind":"attach","run":{"job_id":"<remote-job-uuid>","run_id":"<remote-run-uuid>","attempt":1},"allow_stop":false}
```

Remote stdout/stderr are copied as raw bytes up to the 16-MiB prefix cap per stream. Place `no_output` silence rules inside the remote launch spec (network silence cannot prove workload silence).

## Observe an existing GitHub Actions attempt

Authenticate `gh` locally with read access to the target repository (never place tokens in specs), then submit an explicit repository, run ID, and attempt number:

```json
{
  "command": {"kind":"github_actions","workflow":{"repository":"owner/repository","run_id":123456,"attempt":1}},
  "cwd":"<absolute-local-workspace>",
  "idempotency_key":"workflow-observation-001"
}
```

Submit with `ajr start-spec --file workflow.json` or MCP `job_start`. Optional `hostname` targets GitHub Enterprise and `gh_program` selects a specific binary.

- Relay checks the pinned attempt with `gh api --method GET`. It can show up to 20 jobs, current steps, ended and known step counts, and a link to the attempt.
- Relay 0.5.0+ shares one request per second per profile and GitHub host, with bursts of four. A single observer checks about every five seconds. With eight observers, status checks target ten seconds and step details target forty seconds. Status has priority. Rate limits pause requests to that host for a minute. Errors and network delays can lengthen these intervals.
- Conclusions `success`/`neutral`/`skipped` map to `completed`; `failure`/`action_required`/`stale`/`startup_failure` map to `failed`; `cancelled` and `timed_out` keep their states.
- Only local `elapsed` rules apply (there is no workload log stream). Stopping or timing out local observation never modifies GitHub.

## Adapter contract v1

Custom transport executables receive one UTF-8 JSON request on stdin (≤ 128 KiB) and return one JSON response on stdout (≤ 768 KiB, 15s exchange timeout), echoing `protocol_version: 1`, `target_id`, and `request_id`:

| Operation | Required semantics |
|---|---|
| `launch` | Idempotently admit at most one unchanged spec per origin Job/Run UUID; return immutable remote Job/Run/attempt |
| `lookup` | Resolve the origin key without creating execution; return the existing run or `null` |
| `sample` | Verify exact remote Job/Run/attempt; return status, exit evidence, raw stdout/stderr pages (≤ 32 KiB each), ascending events (≤ 20), next cursor, and observation |
| `stop` | Verify exact run/attempt and request a 0–300s graceful/forced stop; only later terminal evidence establishes the outcome |

Keep authentication out of argv, env, logs, and diagnostics, and treat all remote output and evidence as untrusted data.
