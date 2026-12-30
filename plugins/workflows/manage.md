## Review together

1. In the originating Desktop terminal run `search --current-chat --status active --limit 100`. This is read-only across reconnects. No registration or Goal pause is needed. In shared MCP use a known caller key with `job_search`:

```json
{"query":{"session_key":"<caller-key>","same_chat":true,"status":"active"},"limit":100}
```

2. Omit status for history. Narrow `query.task_type` or CLI `--task-type` to `local`, `background_server`, `remote`, `github_actions` or `ai`. While `has_more`, pass `next_cursor` as `before` even on empty pages. For oldest first use `job_list` with top-level `session_key`, `same_chat` and cursor `after`.
3. Summarize by purpose and state. Include unfinished work, failures, timeouts and unknown outcomes. Use `job_status` when only status/exit code is needed; call `job_inspect` (and `job_search_logs` or `job_logs(tail=true)`) only when extra evidence is required. Check Job/Run IDs, workspace and command before reusing existing work. Similar titles alone cannot establish identity.

Check `job.scheduling` for queue position and cause. `job_doctor.bounded_queue.groups` shows free slots by type and remote target. Targets also share a remote total. Reconnecting observers keep their slots. Leave limits to the operator.

The submitting chat is independent of delivery targets. `job_inbox` reads notifications. `job_sessions` lists registrations. `job_codex_sessions` manages Codex session visibility and resume policy. None identifies the current caller. Unbound jobs have no chat history.

## Stop only the requested runs

For one job use `job_stop` with its job_id. For several, review exact local Job/Run pairs and send only those pairs to `job_stop_batch` or `stop-batch <job-id>:<run-id> ...`. Pass `notify=false` (CLI `--no-notify`) when the user asks to stop without notifying bound sessions. Never pass a live filter. Clarify ambiguous targets before stopping.

```json
{"runs":[{"job_id":"<job-1>","run_id":"<run-1>"},{"job_id":"<job-2>","run_id":"<run-2>"}]}
```

- A stale pair rejects the whole selection of 1–100 distinct jobs. An ended run keeps its result. Stopping a Goal member closes automatic continuation for that group. Other jobs continue.
- With `observation_only=true` only the observer stops. For controlled remote runs require exact-run evidence before claiming cancellation.
- Read every `stop_outcome`. Report `requested` as pending. For `terminal_observed` and `already_terminal` report the actual status. If the response is lost, inspect the original IDs before taking further action.
