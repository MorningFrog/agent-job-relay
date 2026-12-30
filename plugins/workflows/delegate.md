## Bind the caller

- **ChatGPT Desktop:** Run `connect --cwd <abs-dir> --request-label "<purpose>"` in this chat’s terminal (shared MCP cannot identify a chat). Submit only with `status=ready` and the full `binding`. For active native Goal, consent or pending handoff, read `instructions goal`. Persistent mode (∞) alone needs no pause.
- **Claude Code:** Run the skill’s bind helper and pass `session_key` + absolute `cwd` (inbox-only).
- **Standalone Codex CLI:** Run this launcher directly (no automatic wake); retain IDs. Never infer standalone mode from a failed Desktop call.

Read `instructions remote` for remote/CI tasks or `instructions ai` for user-requested model work.

## Submit a job or DAG workflow

Single job (`job_start`): pass full `binding`, short `title`, stable `idempotency_key`, and `command` (`exec` or `shell`). Set `background_server=true` for foreground local services.

Multi-step DAG (`job_start_batch`): pass 1–16 `specs` with distinct `idempotency_key`s, `after` edges (`[{"key":"<earlier>","on":"completed|failed|terminal"}]` or pinned `{"job_id","run_id"}`), optional `after_join` (`all` default, or `any`), and top-level `workflow:{"title":"...","fail_fast":false,"notify":"workflow"}`.

```json
{"binding":"<from connect>","workflow":{"title":"Train and eval","fail_fast":true},"specs":[{"idempotency_key":"train","command":{"kind":"remote","remote":"<spec>"}},{"idempotency_key":"pull","command":{"kind":"exec","program":"rsync","args":["-a","host:/out/","./out/"]},"after":[{"key":"train"}]},{"idempotency_key":"eval","command":{"kind":"exec","program":"python","args":["eval.py"]},"after":[{"key":"pull"}]}]}
```

- **Workflow advantages:** Validates and admits the whole DAG atomically (fan-out, fan-in joins, conditional `failed`/`terminal` cleanup up to depth 16) and sends **one** merged completion wake by default—no manual `notify_terminal=false` on intermediate steps.
- **Token-lean commands:** Prefer quiet commands, `AJR_PROGRESS` summary lines, or writing key results to a small file instead of verbose stdout; skip reading logs when exit code 0 suffices.
- **Queues & retries:** `queued` means accepted (`queue_timeout_seconds` defaults to 24h; `0` rejects when full). On lost receipt, retry only the exact same specs, keys, `workflow`, and `binding`.

## After submission

Save `workflow_id` (if any) and every `(job_id, run_id)`. Follow any Goal handoff immediately. Yield the turn for ordinary host delivery (or continue/rest in Persistent mode without polling). Show the first job in the panel where supported (`instructions panel`).
