# ADR 0027 — Doc and skill improvements

## Decision

Start with a single named Codex session. Let the user request a local summary or preview an AI analysis without registering a recognized project. Keep suggestion decisions, authorization to edit files and authorization to merge as distinct operations. The [approved interaction design](../insights-redesign.md) describes the four sections and separate folder settings.

## Rationale

- Manual scans and automatic rules use the shared Codex app-server connection. Manual scans resume from the last manual summary. Before advancing the shared v19 cursor, preserve it separately for each matching enabled rule that still depends on it. Web rules begin disabled. Enabling starts a fresh activity window. The rule interval spans all matching sessions. A background analysis waits behind an existing analysis and respects the rolling 24-hour cap and fresh quota floor.
- An explicit set of directories and bounded copies let users inspect inputs before sending. Rebuild the same material on confirmation and reject changes. Store the allowed roots when admitting the job and validate model output against that set. Treat excerpts, files and model output as untrusted. A quoted excerpt must occur in the linked digest.
- Group edits by canonical root. Each accepted job and its proposal transitions are recorded together so partial submission can be inspected and retried per folder. Git defaults to a separate worktree. Direct writes can affect originals before an error is detected. Non-Git file hashes and the read-only analysis snapshot audit detect changes after execution.
- Generate one text patch for all authorized changes from the same worktree, including new files. Block conflicts, dirty projects, overlapping active Codex sessions and unsupported paths. Bind confirmation to the full patch, repository state and related suggestions. Preserve the copy if cleanup cannot be verified.
- Schema v20 extends the v19 tables with per-attempt results, rule progress and activation settings. Retain existing configuration and scope, fence interrupted work on restore and keep CLI and MCP contracts. MCP exposes only the three [read-only queries](../protocol.md#doc-and-skill-improvements). Sending instructions to the source session remains [deferred](../TODO.md).

## Regression boundaries

Exercise concurrent review, retargeting, foreign roots and links, manual and automatic scans of the same session, disabled rules, backups and migration, mixed edits, partial failure and changed patches. Verify proposed text against the actual files in an isolated repository. See [testing](../testing.md#doc-and-skill-improvements) and [current evidence](../live-e2e.md#doc-and-skill-improvements).
