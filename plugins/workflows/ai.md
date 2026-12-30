## Delegate AI work

Follow `instructions delegate` for binding/Goal/receipts. Delegate only work explicitly authorized by the user; never invoke model CLIs directly.

1. **Resolve target:** Call `ai_tools` and `ai_models` (Gemini uses `tool=agy`) to verify exact `{tool, model, instance, effort}`. Pass `task.user_authorized=true`, explicit `mode` and `permission` (editing never implies Turbo/Full access).
2. **Scope & limits:** Start from a clean committed Git root. Prefer `read-only` with `task.files`; for `workspace-edit` list exact `write_paths` (never directories). Max prompt 32 KiB, context 16 KiB, 64 paths. Never authorize push/publish.
3. **Dispatch:** Call `ai_delegate` (or `job_start_batch` with `command.kind="agent"` and optional `workflow` / `after` for parallel reviews + follow-up synthesis) with caller `binding` and stable `idempotency_key`. For follow-ups use `ai_continue` with `task.previous_job` and a fresh key.
4. **Standalone Codex CLI (no Desktop pipe):** Run `ai list`, `ai models`, `ai delegate --tool ... --model ... --cwd <root> --mode read-only --permission read-only --key <key> --prompt - --wait`, then `ai transcript <job-id>`.
5. **Review:** Always read `ai_transcript` and check Git audit via `job_inspect` before accepting changes; wait for all shared read-only reviews before writing files.
