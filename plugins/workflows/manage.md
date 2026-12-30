## Review tasks & workflows

1. In Desktop terminal run `search --current-chat --status active --limit 100` (read-only, no binding/Goal pause). In shared MCP call `job_search` with `query:{session_key,same_chat:true,status:"active"}` (omit `status` for history; filter `task_type` or `statuses`; page `next_cursor` as `before` while `has_more`). For oldest first use `job_list`.
2. For a workflow group, call `job_inspect(workflow_id=...)` once to see every step’s status, exit code and root cause with zero log tokens. For individual jobs prefer `job_status` first; use `job_inspect` / `job_search_logs` / `job_logs(tail=true)` only when extra evidence is needed. Check Job/Run IDs, `cwd` and command before reusing work.
3. Check `job.scheduling` for queue position/reason and `job_doctor.bounded_queue` for slot availability.

## Stop work

- **One job or whole workflow:** `job_stop(job_id=...)` stops one run; `job_stop(workflow_id=...)` (CLI `stop --workflow <id>`) cancels waiting steps first and stops all active members in one transaction. Pass `notify=false` (`--no-notify`) when silent stop is requested.
- **Selected runs:** Review exact Job/Run pairs and pass 1–100 pairs to `job_stop_batch` (`stop-batch <job>:<run> ...`). Stale pairs reject the whole selection; read-only observation stops only the observer; check every `stop_outcome`.
