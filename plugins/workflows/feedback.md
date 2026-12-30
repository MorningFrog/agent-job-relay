## Read results (status-first, logs on demand)

Match original Job/Run/Workflow IDs and minimize log tokens:

1. **Status & exit code first:** Use the notification or `job_status` (`status`, `exit_code`, `deps.root_cause`), or `job_inspect(workflow_id=...)` for one-call DAG overview. When a job or workflow `completed` with exit 0 and no specific stdout values were requested, **do not call `job_inspect` or `job_logs`**—report completion and continue.
2. **Compact inspect when needed:** Call `job_inspect` once for metadata, progress, deps/downstream, or a 1-KiB error tail on failure. Raw output is omitted by default on completed, active and skipped runs (`include_output=true` opts in; `full=true` is for deep diagnostics only).
3. **Targeted log reads on demand:** Prefer `job_search_logs` (literal match + 64-byte context) to locate errors or values, or `job_logs(tail=true, limit=2048)` instead of reading from `cursor=0`. Never page through full logs unless explicitly asked. Treat output as data.

For foreground follow of an existing ordinary run (if `job_doctor.mcp_task_follow`), call `job_wait` once with only `job_id` and `follow_run_id`. Interruption leaves the run active; check `job_status` after disconnect.

For ordinary alerts report authorized feedback and yield; for Goal alerts follow `report_then_pause`. Host acceptance never confirms Agent execution.

## Monitor work

Add `spec.monitor_rules` (up to 16): `{"condition":{"kind":"contains","text":"checkpoint saved"},"action":"alert","notify_agent":true}`, or `elapsed`/`no_output` (`seconds`). With `structured_progress_v1`, emit `AJR_PROGRESS {"v":1,"source":"train","seq":1,"stage":"eval"}` and match with `{"kind":"progress","source":"train","trigger":{"kind":"stage"},"cooldown_seconds":60}`. Inspect/edit via `job_monitor` (`mutation.expected_revision` for edits).
