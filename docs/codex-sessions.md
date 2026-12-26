# Codex sessions and quota recovery (experimental)

[Documentation index](README.md) · [Usage](usage.md) · [Live verification](live-e2e.md#codex-session-discovery-and-policy)

Open the bundled task manager with `ajr ui` and select **Codex sessions** to monitor shared account quota windows, opt individual chats into automatic resume after quota exhaustion, or queue prompts and images for new chats while quota is exhausted. Keep the Relay daemon running while waiting—queued work survives browser closes and daemon restarts.

Use **[Quota](usage.md#weekly-quota-reminders)** for cross-provider comparisons and reminders. **Codex sessions** retains an account summary and expandable usage details.

## Auto-resume an interrupted chat

1. Enable **Auto-resume** on any chat you want Relay to continue after quota resets.
2. Optionally toggle **Enable auto-resume by default for new sessions** for future chats (existing chats keep their saved setting; chats discovered before installation default to off).
3. Configure per-account concurrency (1–8 simultaneous resume submissions).

How it works:

- **Qualification:** Only native Goals marked `usageLimited` or turns with the structured `usageLimitExceeded` error qualify. Manual stops, approval waits, input waits, token-budget limits, and generic HTTP errors are tracked separately and never auto-resumed.
- **Quota checks:** Relay monitors shared account quota, rechecking within a minute while exhausted so an early reset can release waiting work promptly. Submission requires fresh ordinary-usage permission for the original account and available windows; account switches or read failures keep work waiting.
- **Execution:** For ordinary chats, Relay loads the original thread or wakes it through its Desktop owner. For Goals, Relay verifies the original objective, budget, workspace, and last turn, activates or wakes the Goal (including compatible writer-held Desktop chats), and verifies that a new turn starts or completes. If progress cannot be confirmed, the session moves to **Needs attention** for manual inspection before using **Explicit retry**.

## Queue a new chat while quota is exhausted

1. Open **Codex sessions → Deferred messages → New message**.
2. Choose an existing absolute workspace directory and select **Normal chat** or **Goal**.
3. Enter a prompt (up to 16 KiB UTF-8) and optionally attach or paste up to 4 PNG, JPEG, or WebP images (6 MiB total) with removable previews.
4. Click **Queue**. You can cancel a message anytime while it is waiting.

Each profile holds up to 32 waiting/sending messages. Once Relay confirms account quota is available, it creates a new chat in the chosen workspace and sends the first turn with your prompt and images (and sets the prompt as the Goal objective in Goal mode). Partial or uncertain sends retain any returned thread/turn IDs under **Needs attention** for review.

SQLite v16 stores draft text and image bytes privately in your local profile while waiting, releasing the payload once sent, cancelled, or closed (retaining a bounded preview and receipt). Backups taken while messages wait can include those inputs; restoring a backup fences pending sends and resumes for review.

## Discovery and interfaces

The daemon launches the CLI selected by `CODEX_APP_RUNTIME_CLI_PATH` (or `codex` on `PATH`) over a private app-server connection with caller identity stripped, discovering user chats (excluding sub-agent and ephemeral threads) across 11 states.

- **MCP** — Use `job_codex_sessions` for discovery and `job_codex_session` for one chat. See [all session and resume tools](commands.md#mcp-tools-by-purpose). To find jobs a chat submitted, use [`job_search`](runtime-monitoring.md#find-a-chats-tasks).
- **Web API:** Authenticated `POST /api/codex/messages` (with per-draft UUID `id`, `account_id`, `cwd`, `goal`, `prompt`, optional inline `images` data URLs; idempotent on retry with the same `id`) and `POST /api/codex/messages/{id}/cancel`.

## Verification boundaries

Linux tests with Codex CLI 0.172.0, the Relay daemon, and bundled Web UI covered daemon restarts, long-history (> 1 MiB) free and writer-held Goal recovery, early quota reset, and first-turn image delivery using a simulated account reset, model, and Desktop tools endpoint. Production quota resets with an installed Desktop owner, Windows session discovery/resume, and macOS quota recovery remain unqualified. See [live verification](live-e2e.md#codex-session-discovery-and-policy).
