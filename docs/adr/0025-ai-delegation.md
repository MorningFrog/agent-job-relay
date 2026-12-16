# ADR 0025: Delegate a bounded turn through an installed CLI

## Decision

A delegation is a native local job. Preserve the caller's StartSpec and stable key. Resolve a tool and model outside the write transaction, then record the selected installation, configuration environment fingerprint, model, effort, permission and worktree as an immutable `ai_target` event at admission. Key checks take precedence over resolution errors. Schema 17 adds per-request accounting. The normal Job/Run, archived event and Goal membership transactions retain their existing lifetimes.

Consider only approved alternatives before admission. Once the workload may have started, even a missing answer can mean billable inference or modified files. Reuse the accepted job on retry. A further turn requires a new key, an explicit previous job, the same origin, matching workspace, mode and permission, and an exact session ID returned by the CLI. Reject a changed installation, concurrent use of that target or a different returned session. A provider account switch within the same configuration environment cannot be ruled out by the fingerprint.

Feed one bounded prompt over stdin while the runner supervises output, deadlines and cancellation. On Windows the workload helper inherits the AI input pipe after joining its Job Object. Keep tool configuration, reported model and evidence of a successful turn distinct. Persist the bounded `ai_result` with the terminal event and delivery outbox. Host acknowledgement and observed continuation remain separate. Model text never selects the caller or authorizes control.

Workspace placement is independent of read-only intent. A concurrent writer can change a shared checkout between the two Git observations. Retain a failed audit without attributing those writes to the model, and offer an isolated read-only checkout for concurrent work. Retain the bounded preview and digest separately from the full response in the ordinary log. Reparse only the pinned CLI format on demand and compare its record before showing the answer. An answer never reverses a failed audit.

## Trust and acceptance

Use the combined Codex `exec` switch for explicitly authorized Full access. A writable path alone cannot establish the approval policy. Check the native turn's sandbox and approval records together. For Antigravity, disabling slash command expansion also disables `--mode plan` on CLI 1.5.32. Allow expansion only for plan mode and keep the fixed Relay preamble at the start of every input message. Treat plan mode as guidance and retain the Git audit.

The local caller attests user intent. Native CLI policies, hooks and repository configuration still run with the user's authority. Worktrees separate changes for review. Git checks compare the index, working files and untracked nonignored paths to the base after execution. They cannot enforce file access, prevent network use or prove semantic success. Stronger isolation requires a separate trusted execution boundary.

The [AI tests](../../tests/ai.rs) cover idempotency, model matching, partial failure, budget and edit conflicts, termination, worktree isolation and exact receipts. The [OpenCode fixture](../../scripts/check_opencode_plugin.py) verifies actual loader and original-session behavior with simulated model calls. See [live qualification](../live-e2e.md#local-ai-delegation).
