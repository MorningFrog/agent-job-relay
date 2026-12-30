# Doc and skill improvements

English · [简体中文](insights.zh-CN.md) · [Documentation index](README.md) · [AI delegation](ai-delegation.md)

If you keep reminding Codex to run frontend tests from the repository root, try turning that conversation into a suggested rule for `AGENTS.md`. You can stop at a local summary, save a suggestion or authorize edits after reviewing the files. This guide describes the current source build. On earlier versions, use the [single-session command](#scan-one-chat).

## Try it without changing files

Run `ajr ui`. If your installed version lacks this interface, start a [source build](source-install.md) from the repository root with a separate Relay profile to preserve your current database.

```bash
./target/release/agent-job-relay --state-dir "$PWD/.tmp/docs-preview" ui
```

- A separate profile can still read local Codex sessions. Authorized edits affect the folders you select.
- Finish older jobs before upgrading an existing profile. Earlier versions cannot reopen the database after the upgrade to SQLite schema v20.

Open **Doc and skill improvements → Analyze a session**. Search by title or project. Use the folder and update time to distinguish sessions with the same name. On a small screen, **Change session** returns to the list.

You can start without IDs, rules or registering a recognized project.

| Goal | Choose | What happens |
|---|---|---|
| Check recent problems | Create local summary | Relay saves activity in the chosen session since the last manual scan. If nothing changed, you can read the previous manual summary. No model or quota required. |
| Go straight to suggestions | Generate suggestions with AI… | Relay prepares a local summary and opens a preview. Review the tool, model, folders and material. Cancelling keeps the local summary. |
| Confirm sending | Send to AI for suggestions | The selected tool starts a read-only analysis. It may send the material to its provider and use quota. You can leave and return to **Analysis history** to see progress, results and linked suggestions. |
| Keep a useful suggestion | Accept only · no edits | Relay records your decision. Filter by accepted suggestions in **Review suggestions** when you are ready to review edits. |

### Read the local summary

Start with the latest saved request. Expand a section to see what happened.

- **Commands that failed** groups failures by command prefix. Expand a row for the saved excerpt (up to 80 characters) and the last exit code when available.
- **File activity** shows names and counts. Extra folder names distinguish files with the same name. Expand a row to see its full path.

## Review what you share

Collapsing a section leaves the AI input unchanged. Choose **Inspect what will be sent** to check excerpts and documents for sensitive information before confirming.

| Source | What to check |
|---|---|
| Session summary | New activity from up to eight recent turns. It may include messages from you and Codex, failed commands, file names, tools and document counts. |
| Related tasks | Recent Relay tasks in the session folder and its subfolders. Changing document folders still includes the original session and task information. |
| Document copies | Open a listed file to read its contents. Check for skipped or shortened files. Limits are 16 KiB per document and 384 KiB in total. |
| Earlier suggestions | An index of relevant suggestions, including any reasons for ignoring them that are still in effect. |
| Identifiers | Folder paths, session and summary identifiers. |

Relay keeps summaries and task records locally. If material changes after preview, review it again.

### When to use Manage folders

Manual analysis starts with only the detected project selected. Use **Manage folders** to add or enable shared docs or skills, then select the folders for this analysis. Registering a folder grants no edit permission. Check which existing rules automatically include new or re-enabled folders.

- **Projects** — Relay looks for `.git`, `AGENTS.md`, `README.md`, `TODO.md`, `SKILL.md` or `docs/`. If none are present, it looks for a parent Git repository. The four named Markdown files and Markdown directly under `docs/` are eligible.
- **Shared docs** — Relay also includes Markdown at the top level of the selected folder.
- **Skills** — Choose a single skill or a folder of skills to include `SKILL.md` and Markdown under `references/`.

The picker opens on the Relay computer. It needs a graphical desktop with Zenity on Linux, Windows Forms via Windows PowerShell on Windows or `osascript` on macOS. You can also paste a full path. Cancelling the picker preserves your input.

## From suggestions to real files

In **Review suggestions**, check the target files, reason and proposed text. Choose **View source summary** to compare the session excerpts with the AI interpretation.

| Action | Result |
|---|---|
| Adjust | Change the text, files or destination. |
| Defer | Keep the suggestion under **Deferred** for later. |
| Ignore… | Decide when similar suggestions can return. Once the period ends, future analyses omit the reason. You can also **Reopen** earlier. |
| Review edits | Open the confirmation screen. Cancelling leaves pending suggestions and files unchanged. |

### Authorize edits

Choose **Review edits** on one suggestion or select several and choose **Review selected edits**. Skip any folder you want to exclude.

| Check before confirming | What happens |
|---|---|
| Edit a separate copy | Git projects use an independent worktree by default. Applying the changes to the original project requires a separate merge. |
| Edit original files directly | Applies to Git projects when you choose direct edits and to folders with no `.git` of their own. Confirmation authorizes changes in place with no merge step. Back up important files first. |
| Decision | Check which suggestions you will accept, which were already accepted and which edits you are retrying. |
| Tasks and quota | Confirmation starts one AI task per folder. Each may use quota. Mixed batches require an extra check of the folders that will change directly. |
| Tool permissions | The tool can read the project. Wider permissions may allow access elsewhere. Relay checks files after execution and cannot prevent or undo every write. It checks hashes of authorized paths in ordinary folders. |

Open **Edit history** to check each folder. After a failure, inspect files for partial changes before reviewing a retry for that folder. Other submitted tasks continue.

### Merge a separate copy

1. Choose **View changes** to review added and removed lines in each file and all suggestions that will merge together. You can **Leave unmerged**.
2. The original project must be clean and Codex sessions in overlapping folders must be idle. Relay rechecks file scope, conflicts and versions before merging.
3. Confirm to apply all reviewed changes in that copy together. You can keep the copy or let Relay remove it only when safe.

Merging uses no AI, creates no commit and does not push. The Web preview supports up to 512 KiB of text changes in total. For a binary file or a larger change, use the displayed copy path to check the file type or reduce the changes.

## Turn on automatic analysis if needed

**Automatic analysis** starts off for new users. Choose **Daily summary**, **Repeated command failures**, **Repeated reminders** or **Custom rule**.

1. Set the sessions, conditions and output. Choose **Preview this rule**, then expand **Recent matches** to check session names and projects. This preview reads no messages and runs no rule.
2. Choose **Save without enabling**. Enable the rule separately to start counting new activity. Editing an enabled rule offers **Save and turn off**. Already submitted tasks continue.
3. Check **Why this rule ran** in **Analysis history**.

| Setting | Effect |
|---|---|
| Scope | With Relay running and Codex connected, Relay takes up to 25 recent local sessions with folders and activity in the last seven days, then filters by project and subfolders. Matching the scope alone does not trigger the rule. |
| Interval | Each rule tracks its own activity. Its interval is shared across all matching sessions. The daily template needs a new turn and runs at most once every 24 hours across the rule. |
| Output | Rules default to local summaries. Automatic suggestions require a model, review of the material and quota limits, and explicit authorization. Rules cannot accept suggestions, edit files or merge. |
| Quota | Background analysis starts one task at a time and waits if an analysis is running. The quota floor only applies to fresh readings. A low reading or the rolling 24-hour limit leaves the summary available. |

## If you can’t continue

| Problem | Next step |
|---|---|
| No sessions | Sign in to local Codex, start a chat and choose **Refresh sessions**. For a read error, check the [Codex sessions](codex-sessions.md) connection. |
| Unreadable file or folder | Check the path and permissions, then choose **Try again** or deselect the folder. If a rule encounters this problem, Relay keeps the local summary and sends nothing to AI. |
| Missing model | Choose **Check AI settings**. Check installation, sign-in and allowed models in **AI task delegation**, then return and reload models. You can still create local summaries. |
| Lost connection while submitting | Choose **Check this analysis** before resubmitting to avoid duplicate quota use. |
| Analysis stopped or cancelled | Open **View AI task** to check what happened. Return to the saved summary and choose **Review and try AI analysis…** to review without sending. |
| Analysis timed out | Choose fewer folders or increase the time limit in **Model options**. |
| No new suggestions | A local summary alone produces no suggestions. After AI analysis, check results and clear filters. The model may have added evidence to earlier suggestions or matched an ignored topic. You can also **Choose another session**. |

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

- Use the returned `distill_job_id` to inspect the analysis.
- `ajr insights approve "<proposal-id>"` records acceptance. Adding `--dispatch --tool agy --model "<model-id>"` authorizes edits.
- Check `ajr insights dispatches` and inspect the worktree before running `ajr insights merge "<proposal-id>"`.
- [MCP queries](commands.md#mcp-tools-by-purpose) remain read-only.
