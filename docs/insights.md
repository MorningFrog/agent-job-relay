# Doc and skill improvements

English · [简体中文](insights.zh-CN.md) · [Documentation index](README.md) · [AI delegation](ai-delegation.md)

If you keep reminding Codex to run frontend tests from the repository root, try turning that conversation into a suggested rule for `AGENTS.md`. You can stop at a local summary, save a suggestion or authorize edits after reviewing the files. This guide describes the current source build. On earlier versions, use the [single-session command](#scan-one-chat).

## Try it without changing files

Run `ajr ui`. If your installed version lacks this interface, start a [source build](source-install.md) from the repository root with a separate Relay profile to preserve your current database.

```bash
./target/release/agent-job-relay --state-dir "$PWD/.tmp/docs-preview" ui
```

The separate profile can still read local Codex sessions. Authorized edits still affect the folders you choose. If using your existing profile, finish older jobs first. Earlier versions cannot reopen the database after the upgrade to schema v20.

Open **Doc and skill improvements → Analyze a session**. Search by title or project. Use the folder and update time to distinguish sessions with the same name. On a small screen, **Change session** returns to the list. You can start without IDs, rules or registering a recognized project.

| Goal | Choose | What happens |
|---|---|---|
| Check recent problems | Create local summary | Relay saves activity in the chosen session since the last manual scan. If nothing changed, you can read the previous manual summary. No model or quota required. |
| Go straight to suggestions | Generate suggestions with AI… | Relay prepares a local summary and opens a preview. Review the tool, model, folders and material. Cancelling keeps the local summary. |
| Confirm sending | Send to AI for suggestions | The selected tool starts a read-only analysis. It may send the material to its provider and use quota. You can leave and return to **Analysis history** to see progress, results and linked suggestions. |
| Keep a useful suggestion | Accept only · no edits | Relay records your decision. Filter by accepted suggestions in **Review suggestions** when you are ready to review edits. |

**Check for private information.** Each scan reads new activity from up to the latest eight turns. A summary can include excerpts from you and Codex, failed commands, file names, tool and document counts, and recent Relay tasks in the session folder and its subfolders. Excerpts are limited in size and number but can still contain sensitive information. Choose **Inspect what will be sent** to check the summary, folder and session identifiers, document copies and earlier suggestions including reasons for ignoring them. Folder choices control document copies and suggestion destinations. The session and task information in the summary is still included. Relay keeps summaries and task records locally.

**Add folders when needed.** Manual analysis starts with only the detected project selected. In **Manage folders**, enable a project or add shared docs or skills. Choose a folder or paste a full path. Cancelling the system picker keeps your input. The picker runs on the Relay computer and requires a graphical desktop with Zenity on Linux, Windows Forms via Windows PowerShell on Windows or `osascript` on macOS. Registering a folder grants no edit permission. Check for existing rules using all enabled shared folders before adding one.

- Relay looks for `.git`, `AGENTS.md`, `README.md`, `TODO.md`, `SKILL.md` or `docs/`. If the session folder has none of these, Relay looks for a parent Git repository.
- Projects contribute the four named Markdown files and Markdown directly under `docs/`. Selecting a shared docs folder also includes Markdown at its top level. Choose a single skill or a folder of skills to include `SKILL.md` and Markdown under `references/`.
- Relay reads up to 16 KiB per document and 384 KiB of document content in total. Check the actual file list and truncation warnings. If material changes after preview, review it again.

## From suggestions to real files

In **Review suggestions**, check the reason, proposed text, paths and source. Use **View source summary** to verify the evidence. Look for the label distinguishing a session excerpt from an AI interpretation. Choose **Adjust** to change the text, file or destination. You can also **Defer**, **Ignore…** for a chosen period or **Reopen** an earlier decision. Once the ignore period ends, similar suggestions can appear again and future analysis inputs omit the reason. Starting an edit requires separate confirmation.

1. Choose **Review edits** on one suggestion or select several and choose **Review selected edits**. Check the files and edit location for each folder, the model and its permissions. Skip any folder you want to exclude. Cancelling leaves pending suggestions and files unchanged.
2. **Confirming accepts the suggestions and starts one AI task per folder. Each may use quota.** The tool may read project content. Mixed batches require an extra check of which folders will change immediately. Wider command permissions may allow access outside those folders. Checks after execution cannot prevent or undo every write.
3. Open **Edit history** to check each result. After a failure, inspect the files for partial changes before reviewing a retry for that folder. Other submitted tasks continue.

| Where edits go | Next step |
|---|---|
| Independent Git copy (worktree), the default for Git repositories | Original project files stay unchanged. Choose **View changes** to review added and removed lines in each file and all suggestions that will merge together. You can **Leave unmerged**. |
| Original Git project by choice, or a folder with no `.git` of its own | Changes take effect directly. Back up important files first. Relay checks hashes of authorized paths in ordinary folders. There is no merge step. |

**Merging applies all reviewed changes from the copy together.** It uses no AI, creates no commit and does not push. The original project must be clean and Codex sessions in overlapping folders must be idle. Relay rechecks the file scope, conflicts and versions. The preview supports up to 512 KiB of text changes in total. Choose to keep the copy or let Relay remove it only when safe.

## Turn on automatic analysis if needed

**Automatic analysis** starts off. Choose **Daily summary**, **Repeated command failures**, **Repeated reminders** or **Custom rule**. Set the sessions, conditions and output. **Preview this rule**, then **Save as disabled**. Enable it separately to begin counting new activity. See **Why this rule ran** in **Analysis history**. Editing and saving turns the rule off. Tasks already submitted continue.

With Relay running and Codex connected, Relay takes up to the 25 most recent local sessions with folders and activity in the last seven days, then filters by project and subfolders. Each rule tracks its own activity. Its interval is shared across all matching sessions. For example, the daily template summarizes a session with a new turn at most once every 24 hours across the rule.

Rules default to local summaries. Automatic AI suggestions require a model, review of the material and quota limits, and explicit authorization. Background analysis starts one task at a time and waits if an analysis is running. The quota floor only applies to fresh readings. A low reading or the rolling 24-hour limit leaves the summary available. Rules cannot accept suggestions, edit files or merge.

## If you can’t continue

- For an empty session list, sign in to local Codex, start a chat and choose **Refresh sessions**. For a read error, check the [Codex sessions](codex-sessions.md) connection. You can create summaries without an AI model.
- If the preview identifies an unreadable file or folder, check the location and read permissions and choose **Try again**, or deselect that folder. If a rule encounters this problem, Relay keeps the local summary and sends nothing to AI.
- If a model is missing, check installation, sign-in and allowed models in **AI task delegation**, return and reload. If the connection drops when sending an analysis, choose **Check this analysis** before resubmitting to avoid duplicate quota use.
- A local summary alone produces no suggestions. After AI analysis, check the result and clear filters. The model may find nothing new, add evidence to existing suggestions or match an ignored topic.

## Scan one chat

The CLI still uses `ajr insights`. Copy **Thread ID** from the session details in **Codex sessions** and substitute the placeholders below. When `scanned` is `1`, take `digest_id` from `digests`. Without `--thread`, the command scans up to ten recent chats with working directories.

```bash
ajr insights scan --thread "<thread-id>"
ajr insights digests
```

The following analysis command calls AI. The CLI and existing rules that have not been resaved keep their original folder scope. Omitting explicit targets may include matching projects and all enabled shared folders. Use `--target-id` to limit the scope.

```bash
ajr insights target list
ajr ai models --tool agy
ajr insights distill "<digest-id>" --tool agy --model "<model-id>" --target-id "<target-id>"
ajr inspect "<job-id>"
ajr insights overview
ajr insights proposals --status pending
ajr insights show "<proposal-id>"
```

Use the returned `distill_job_id` for inspection. `ajr insights approve "<proposal-id>"` records acceptance. Adding `--dispatch --tool agy --model "<model-id>"` authorizes edits. Check `ajr insights dispatches` and inspect the worktree before running `ajr insights merge "<proposal-id>"`. [MCP queries](commands.md#mcp-tools-by-purpose) are read-only.
