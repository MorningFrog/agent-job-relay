# Codex sessions and sending after quota recovery

[Documentation index](README.md) · [Usage](usage.md) · [Live verification](live-e2e.md#codex-session-discovery-and-policy)

Open the local task manager with `ajr ui` and select **Codex 会话**. The page shows the account quota, the current state of each chat and two ways to schedule work. Keep the Relay daemon running when you expect work to start. Waiting work survives closing the browser and restarting the daemon.

## Continue an interrupted chat

Enable **自动恢复** on the chat you want to continue. The global **新会话默认启用自动恢复** switch applies the selected default to chats created after the change. Older chats keep their saved setting. Chats created before installation default to off. The per-account concurrency setting admits one to eight simultaneous resume submissions under verification.

A native Goal marked `usageLimited` or a turn with the structured `usageLimitExceeded` error qualifies. Manual interruption, approval waits, input waits, token-budget exhaustion and generic HTTP errors have separate states. Select a chat to inspect the evidence, waiting time and attempt history. You can cancel a waiting resume or disable its policy. Use **显式重试** after inspecting an uncertain submission in the original chat.

Relay reads the quota shared by the account. A reset timestamp estimates when to check again. Submission requires fresh affirmative ordinary-usage permission for the same account and available quota windows. A failed read, missing permission or account switch keeps work waiting. Relay uses the configured account and model and leaves reset credits untouched.

For a free ordinary chat, Relay loads the original thread and starts a turn with a fixed continuation instruction. A writer-held ordinary chat can use the experimental Desktop message endpoint. For a Goal, Relay loads the original thread into an executor, checks the interruption again and sets the existing native Goal to active. This preserves the objective, budget and accumulated usage. A conflicting writer keeps the Goal waiting until Codex can grant ownership. The current Desktop tools endpoint exposes no native Goal activation operation.

The preflight reads thread metadata and one item-free turn. Relay saves the previous turn ID before submission. A Goal resume succeeds when it observes an active or complete Goal and a distinct running or completed turn in the original chat. A status-only change stays under verification. Uncertain submissions are reconciled after restart and move to **需要人工检查** if the evidence is insufficient.

## Send a new task when quota is available

1. Open **延迟发送 → 新建消息**. Choose an existing absolute working directory and select **普通聊天** or **Goal**.
2. Enter the prompt and optionally attach up to four PNG, JPEG or WebP images. The prompt limit is 16 KiB of UTF-8 and the combined image limit is 6 MiB.
3. Select **加入队列**. The queue shows the prompt preview, workspace, mode, image count and status. **取消** is available while the message is waiting.
4. When Relay verifies the original account can run work, it creates a chat in the chosen workspace. Its first turn carries the prompt and images. Goal mode also uses the prompt as the native Goal objective. If quota is already available, the message is eligible on the next check.

Each profile accepts up to 32 waiting or sending messages. An acknowledged send displays the new thread ID. **已发送** confirms that Codex accepted the first turn and, for Goal mode, the native objective. Task completion is tracked in the chat. A partial submission retains any returned thread and turn IDs and goes to **需要检查**. Inspect that chat before creating another message.

SQLite v16 stores the draft and image bytes in the selected local Relay profile while waiting. Sending, cancelling or closing an uncertain send releases the stored payload and keeps a bounded preview and receipt. Backups taken while waiting can include the inputs. Restoring a backup fences outstanding sends and resumes for review.

## Discovery and interfaces

The daemon starts the CLI selected by `CODEX_APP_RUNTIME_CLI_PATH` or `codex` on PATH. It uses a private app-server connection with caller identity removed. Lifecycle notifications and a paginated scan discover chats. Sub-agent and ephemeral threads are excluded. The Web UI filters by state, mode and workspace. Codex's protocol source can be shared by multiple host applications, so the UI omits the source label. Existing raw metadata fields and the MCP source filter remain available for compatibility.

The eight session tools are `codex_sessions`, `codex_session`, `codex_session_policy`, `codex_sessions_bulk_policy`, `codex_session_settings`, `codex_session_refresh`, `codex_resume_cancel` and `codex_resume_retry`. The Web composer uses authenticated `POST /api/codex/messages` with `id` (a fresh UUID per draft), `account_id`, `cwd`, `goal`, `prompt` and optional `images` (inline image data URLs). Retry an unchanged draft with the same ID after a lost acknowledgement. `POST /api/codex/messages/{id}/cancel` cancels a waiting draft. The Sessions event stream returns queue summaries.

## Verification levels and limits

Linux verification with Codex CLI 0.172.0 used a real app-server, native Goal scheduler, Relay daemon and bundled Web UI with a simulated account reset and model. A Goal with more than 1 MiB of chat history started a distinct turn in its original thread after daemon restart. Both new-chat modes delivered the selected image to the model fixture. The browser check covered desktop and mobile layouts, file upload and cancellation. Read-only checks with a real account also verified discovery and quota reporting. A live account reset with a real model, a Desktop writer-held Goal and Windows execution remain open. See [live verification](live-e2e.md#codex-session-discovery-and-policy).
