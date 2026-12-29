# Improve docs and skills from Codex chats

English · [简体中文](insights.zh-CN.md) · [Documentation index](README.md) · [AI delegation](ai-delegation.md)

If you keep correcting the test command in a Codex chat, Relay can ask an AI tool to suggest a rule for `AGENTS.md`. You can review the reason and wording before deciding whether to change any files.

## Try it without changing files

Run `ajr ui` and open **Workflow insights**. You can start without adding a trigger policy or registering a folder. **The page scans up to 10 recent chats with a working directory.** To read just one, use the [single-chat command](#scan-one-chat).

1. **Collect local summaries.** Open **Targets & digests**, scroll past the folder form and leave **Digest only (no AI)** selected. Click **Scan Codex now**. Use the workspace, time and thread ID to find new activity. You can stop here.
2. **Check what AI can see.** If you want suggestions, review the folders first. The model may receive chat excerpts, command failures, related Relay tasks, an index of existing suggestions and limited file copies. By default these can come from related projects and all enabled shared document and skill folders. Your tool may send this material to its provider and consume quota.
3. **Analyze one summary.** Choose an installed AI tool and model above the list. Click **Distill now** on the entry you want to start a read-only task. Clicking **Scan Codex now** with a tool selected can start an AI task for each new summary.
4. **Review suggestions.** Use **Open distillation job** to check progress. Once it finishes, return to this page, click **Refresh status** and open **Proposals**. Check the files, proposed change, evidence and model. Use **Edit & re-route** to adjust the text or destination. **Approve** records your decision and leaves files unchanged.

## Scan one chat

Copy **Thread ID** from the chat details in [Codex sessions](codex-sessions.md). Replace the placeholders in these commands. Scanning requires no AI model.

```bash
ajr insights scan --thread "<thread-id>"
```

If the scan returns `1` for `scanned`, copy `digest_id` from `digests`. Use `ajr insights digests` to see saved summaries. If it returns `0`, [check that Relay can read the chat](#if-the-list-is-empty).

To request suggestions, check what AI can see as described above. Choose a model from `ajr ai models --tool agy` or substitute another installed tool and its model.

```bash
ajr insights distill "<digest-id>" --tool agy --model "<model-id>"
```

Use the returned `distill_job_id` with `ajr inspect "<job-id>"` to check progress. Once the job finishes, refresh the results, list pending suggestions and use the `id` of the one you want to inspect.

```bash
ajr insights overview
ajr insights proposals --status pending
ajr insights show "<proposal-id>"
```

## Make changes only when ready

Select one or more proposals and click **Approve & send unified message** to review the file list grouped by folder. Check the tool, model and permissions for this batch. Authorizing and clicking **Send unified message** starts one editing task per folder. It does not send a message to the original chat.

| Where the task runs | What happens to the files |
|---|---|
| Git repository, default isolated mode | Review the changes in the separate worktree. **Merge from worktree** applies changes to all authorized files in that worktree together. Merge requires a clean repository and no active Codex turn in an overlapping workspace. |
| Git repository, direct edit mode | The task edits the original workspace immediately. There is no later merge step. |
| Folder without its own `.git` | The task edits files in place, even if isolated mode is selected for Git repositories. Relay checks hashes of the specified paths afterwards. This check cannot undo edits. |

From the CLI, `ajr insights approve "<proposal-id>"` only records approval. Add `--dispatch --tool agy --model "<model-id>"` to authorize edits. Check `ajr insights dispatches` and review the files before using `ajr insights merge "<proposal-id>"` for an isolated worktree.

## Optional settings

- **Additional folders.** Relay recognizes a project when the chat's working directory contains `.git`, `AGENTS.md`, `TODO.md` or a `docs/` folder. Under **Targets & digests**, register a missing project, a shared documentation folder or the parent of your skill folders. Type the absolute path or use **Browse…** if available, then click **Register target**. Cancelling the picker keeps the previous path. The picker runs on the Relay machine and needs a desktop with Zenity on Linux, Windows Forms via Windows PowerShell on Windows, or `osascript` on macOS.
- **Automatic summaries.** Open **Trigger policies** and add a preset for daily activity, repeated problems or user corrections. Each copy starts disabled and collects summaries only. Review the workspace scope and conditions before enabling it. Changing languages leaves saved rules unchanged.
- **Automatic suggestions.** Choose **Auto read-only AI distillation**, check the tool, model, cooldown, daily limit and remaining quota floor, then authorize the rule. Existing summaries from that rule may also be processed. Automatic analysis uses at most one background slot and cannot approve edits. The floor applies when fresh quota data is available.

## If the list is empty

- **No new summaries** — The chat list can still be loading just after Codex connects. Wait for the chat to appear in [Codex sessions](codex-sessions.md) and check the thread ID and connection. A `scanned` count of `0` means no summary was created. The chat may still have new activity. Check the previous result before trying again, as scans are incremental.
- **Summary ready, no suggestions** — A local summary alone does not generate suggestions. If you requested AI analysis, check its job, refresh the page data and clear proposal filters. The model can return no new suggestions. Duplicates may update existing evidence, and rejected topics can stay hidden.
- **Model unavailable** — Check the installed tool in **AI task delegation**. Leaving the model blank requires a configured default. You can still collect local summaries.

Use `ajr insights policy presets` to list presets, `ajr insights policy create --help` for custom rules and `ajr insights target add --help` for folder types. The [MCP queries](commands.md#mcp-tools-by-purpose) are read-only. [ADR 0027](adr/0027-workflow-insights-proposal-ledger.md) describes how Relay collects evidence and checks changes.
