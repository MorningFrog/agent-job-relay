# Changelog

All notable changes to AgentJobRelay are documented in this file. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and release assets are published on [GitHub Releases](https://github.com/MorningFrog/agent-job-relay/releases).

## [Unreleased]

### Added

- Lightweight multi-predecessor DAG workflows (`spec.after` with 1–16 edges, `spec.after_join: all|any`, batch `after[].key`, optional atomic `workflow: {title?, fail_fast?, notify?}` on `start_batch`/`job_start_batch`, CLI repeatable `--after <job-id>:<run-id>` / `--after-join all|any` / `start-batch --workflow --fail-fast`, and one-call `workflow_id` support in `job_inspect`/`job_stop` and CLI `inspect --workflow`/`stop --workflow`): orchestrate sequential, fan-out, diamond fan-in, and conditional `failed`/`terminal` pipelines (up to depth 16) across local, remote, GitHub Actions, and AI tasks with atomic all-or-nothing admission, single merged workflow completion wakes, optional `fail_fast` sibling stopping, and transitive `root_cause` propagation across CLI, MCP, and Web UI.
- Tail-first log reads (`logs --tail` / MCP `job_logs(tail=true)`) to fetch the latest contiguous retained bytes (including across rotated and archived segments) without scanning from offset 0, plus explicit `include_output` (`inspect --json --compact --include-output` / MCP `job_inspect(include_output=true|false)`) to opt in or out of stream excerpts on demand.

### Changed

- Token-efficient pipeline, schemas, and Agent instructions: compacted the 44-tool MCP `tools/list` schema catalog by >40% (deduplicated remote launch schema, inlined enum defs, stripped noisy metadata); compact `job_inspect` omits raw terminal text by default on `completed`, active, and `skipped` runs (1-KiB tail on failures) and strips null/default boilerplate; compact workflow batch receipts hoist shared `wake` metadata; compact MCP `job_logs` defaults to 4 KiB (down from 8 KiB) and trims constant cap metadata; workflow and job notifications lead with exit status and instruct Agents not to read logs on exit-0 completion unless specific output was requested; streamlined embedded `plugins/workflows/` guides by ~35%.
- Task databases upgrade to SQLite schema v21 to store persistent `workflows`, `workflow_nodes`, and `workflow_edges` across hot job archival. Finish older active runs before upgrading; earlier runtimes cannot reopen the upgraded database.

## 0.8.1 (2026-12-30)

### Added

- Stop tasks without messaging bound sessions: uncheck **Notify session** in task details or **Notify bound sessions when tasks stop** in batch stop review, or pass `--no-notify` (`notify=false` in MCP/IPC) to `stop` and `stop-batch`.

### Changed

- **Select tasks** in the Web UI now uses a dedicated selection toolbar above the task table, aligns active and inactive rows under a consistent checkbox column, and highlights checked rows across their full width.

## 0.8.0 (2026-12-30)

### Changed

- **Doc and skill improvements** replaces Workflow insights. Choose one Codex session, preview AI input, review suggestions and authorize edits by folder. Check line changes before merging an independent Git copy.
- The Web UI uses consistent type sizes and navigation across all pages. Local summaries show counts beside failed commands and file names. Expand a row for the saved command excerpt or full path.
- Automatic analysis starts off for new users. Saved rules and history carry forward. Finish older jobs before upgrading to SQLite schema v20. Older runtimes cannot reopen the upgraded database.

### Fixed

- Codex can analyze document copies outside a Git repository and edit approved files in ordinary folders without saving project trust.
- A completed plugin installation or repair now releases its lock immediately even when another process is starting.

## 0.7.0 (2026-12-29)

### Added

- **Workflow insights** now offers a folder picker beside the target path field.
- Use `ajr update --pre-release` to install the newer version from npm’s `latest` and `next` channels or `ajr update --to <x.y.z-rcN>` to install a specific release candidate.
- Maintainers can prepare and publish numbered release candidates to npm’s `next` channel and GitHub Pre-releases.

### Changed

- Release workflows accept either the original **Release All** or **Prepare Release** run ID and automatically check whether a candidate can be reused after release tooling or documentation changes.

### Fixed

- **Workflow insights** starter preset names and descriptions now follow the selected interface language.

## [0.6.0] - 2026-12-28

### Added

- Workflow insights and proposal ledger (`ajr insights`, Web UI **Workflow insights** page, and read-only `insights_proposals` / `insights_digests` / `insights_policies` MCP tools): monitor local Codex sessions with configurable trigger policies and starter presets, choose live AI tools and models discovered from `/api/ai` across policies, scans, and unified dispatches, distill doc and skill proposals via read-only staging-snapshot AI delegation (1-slot background cap and configurable quota floor) with recorded distiller model provenance on digests and proposals, deduplicate and edit proposals in one dashboard, dispatch unified root-grouped AI updates (isolated Git worktrees or SHA-256 snapshot verification for non-Git doc roots), and merge applied worktrees cleanly when the repository is clean and Codex is idle.

### Changed

- Task databases upgrade to SQLite schema v19. Finish older runs before upgrading. Earlier runtimes cannot reopen the upgraded database.

## [0.5.0] - 2026-12-26

### Added

- Local commands, background servers, AI delegations, GitHub Actions and remote targets have separate queues. View and edit limits in the Web UI or with `ajr budgets`. MCP reports availability, queue position and the reason for waiting.

### Changed

- The Web UI loads all matching active tasks, shows running tasks first and keeps stop selections within 100 runs.
- GitHub observers share a request limit per profile and host, with priority for workflow status over step details.
- Task databases upgrade to SQLite schema v18. Finish older runs before upgrading. Earlier runtimes cannot reopen the upgraded database.

## [0.4.1] - 2026-12-26

### Changed

- Filter jobs by multiple task types and statuses in the Web UI and MCP. The Web UI lets you select or clear each group of filters in one click.
- Grouping by chat now collapses inactive jobs by default. Expand a chat to review its history, or filter by outcome to show matching jobs.
- Historical Woodpecker observations now appear under **Other (deprecated)** in the Web UI.

## [0.4.0] - 2026-12-26

### Added

- See which session submitted a task and filter job history by registration or chat across reconnects in the Web UI, CLI and MCP.
- The Web UI labels local tasks, remote tasks, GitHub Actions and AI delegations. Mark a local server with `--background-server` or `spec.background_server`.
- Group Web UI tasks by chat, filter by type and stop selected runs together from the Web UI, CLI or MCP.

### Changed

- Agent guidance now separates submission, group management, AI delegation and panel controls. Active searches skip completed history.

### Fixed

- MCP schemas now distinguish caller and remote launch inputs, shared-host AI bindings and pinned AI follow-ups.

## [0.3.2] - 2026-12-26

### Fixed

- Codex Persistent mode can wait for background results in the open turn without a Goal pause. After a lost acknowledgement, Relay checks the original chat for an existing notification before retrying on supported Desktop hosts.

## [0.3.1] - 2026-12-25

### Changed

- The Web UI shows task runtimes and time since the last output in compact units such as `44 m 38 s`.

## [0.3.0] - 2026-12-24

### Added

- Follow a running job in Codex with live progress and a final result in one MCP call. Interrupting the wait leaves the job running.

### Changed

- Delegated Codex runs use native reasoning effort and explicit sandbox approval settings. Relay distinguishes commentary, warnings and final answers across multiple turns.
- Codex users need CLI 0.180.0 or later. Relay checks the installed version before updating and explains how to upgrade Codex first.

## [0.2.0] - 2026-12-22

### Removed

- **Breaking change.** Removed the OpenCode plugin, AI delegation adapter and `ajr opencode` selector. Only the runtime ships on npm. Existing task data stays in its original profile.

### Added

- Compare Codex and Antigravity quotas in the Web UI and set multiple weekly reminders by time to reset and remaining percentage, with optional desktop notifications.

### Changed

- Search cached Antigravity models during refresh. Web viewers share model queries, and quota checks can run independently.

### Fixed

- Opted-in Desktop sessions and Goal waits can continue after Desktop and Codex updates or restarts. Relay verifies the original user and thread and preserves pause consent for the same request and unchanged Goal.

## [0.1.35] - 2026-12-16

### Added

- Choose per-tool model, reasoning effort and permission defaults. Each task can override them. Codex Full access and Antigravity Turbo require explicit authorization for each task.
- Add file references and context to Web tasks with UTF-8 size checks. Reopen recent delegations directly from the AI panel.
- Inspect delegated inputs and retained answers in the Web UI, `ajr ai transcript` and MCP `ai_transcript`, including answers from runs that failed workspace checks.
- Run read-only reviews in separate Git worktrees with `isolated-read-only`. The dedicated delegation skill routes model requests through Desktop MCP or the Relay foreground command in standalone Codex CLI.

### Fixed

- Antigravity tool denials now surface even when the CLI reports success. Read-only tasks allow Antigravity to activate plan mode. Shared read-only checks describe detected changes without assigning them to the model, and oversized handoffs report their limits.

## [0.1.34] - 2026-12-16

### Added

- Delegate tasks to Codex, Antigravity CLI, Claude Code, OpenCode or a custom CLI with explicit authorization. The CLI and MCP can discover models and reasoning levels, select approved alternatives before launch and continue the same target session.
- Use **AI task delegation** in the Web UI to configure tools, choose a model and authorize each task. Drafts stay in memory when switching pages. Review the result, Git changes and available usage details in **Output**.

### Changed

- Task and session lists show match counts, offer a single reset action and restore keyboard focus when closing details. Session columns adapt to the space beside the details panel.
- SQLite storage moves to schema 17. Let active jobs finish before upgrading. Older versions cannot reopen a migrated database.

## [0.1.33] - 2026-12-15

### Fixed

- `ajr update` and `ajr uninstall` now query installed Codex plugins only in the AgentJobRelay marketplace so an unrelated marketplace cannot stall that check.

## [0.1.32] - 2026-12-15

### Added

- **Bilingual Web UI:** Switch between English and Simplified Chinese from the panel header without losing the selected task or open rule draft. First use follows browser preferences (falling back to English) and remembers the choice per origin.

### Changed

- **Agent guidance for local services:** Updated plugin skills and runtime workflow instructions so Agents also run persistent local services—such as a preview or demo web server requested by the user—through AgentJobRelay for easy log inspection and clean process-tree shutdown.
- **Documentation cleanup:** Reorganized the READMEs, changelog, and user guides for clearer reading order and less version noise.
- **Release propagation wait:** Release finalization and verification wait up to six minutes for npm version and channel metadata to propagate before reporting missing entries.

### Fixed

- **Goal waits across in-place Codex updates:** Desktop Goal waits now continue using the updated Codex executable at the same canonical path, retrying brief gaps before restoration while preserving the original request and pause approval.

## [0.1.31] - 2026-12-03

### Changed

- **Clearer Web feedback tab:** Lead with notification status and the next action, show feedback setup alongside current output evidence, and place detailed rule, Goal, and delivery diagnostics in expandable sections.

### Fixed

- **Online maintenance diagnostics:** Report command timeouts, signals, and excessive output clearly; interrupted marketplace downloads now print the exact release-tag command to finish a slow fetch before resuming `ajr update`.
- **Release tarball retries:** Release finalization and verification retry tarball downloads while npm propagates newly published packages, still requiring an exact digest match.

## [0.1.30] - 2026-12-02

### Added

- **Deferred new-chat queue:** Queue a prompt and up to four images (including pasted images with removable previews) from **Codex sessions** in the Web UI to start a new ordinary or Goal chat once account quota recovers. Queued messages survive daemon restarts.

### Fixed

- **Late Goal pause & final-ACK recovery:** Allow an on-time native Goal pause confirmation to finish past the deadline, recover verified late initial pauses idempotently, and settle lost Desktop final-notification ACKs by verifying the original native delegation.
- **Quota-interrupted Goal resume:** Resume quota-interrupted Goals in their original chat—including long histories and compatible writer-held Desktop chats—while verifying executor progress and keeping uncertain submissions for review.
- **Intermediate Goal feedback stability:** Complete each intermediate feedback cycle once so a confirmed native re-pause retires retries for that alert and preserves the final result notification across daemon restarts.
- **Sessions UI polish:** Align auto-resume controls on wide and narrow screens and remove the unreliable host source label/filter.

### Documentation

- Recorded user verification of task continuation on macOS ARM64 with AgentJobRelay 0.1.28.

## [0.1.29] - 2026-12-01

### Added

- **Codex session manager (experimental):** Event-driven discovery of user Codex sessions (11 states), shared account rate-limit monitoring, opt-in per-session auto-resume policies (default off), a **Codex sessions** Web UI page, eight `codex_*` MCP tools, and SQLite schema v15. Real quota-triggered resume and Desktop owner IPC remain unverified live.

## [0.1.28] - 2026-11-24

### Changed

- **GitHub Actions CI & releases:** Run native and installed-package checks for Linux/Windows plus Rust 1.89 and macOS ARM64 compilation on GitHub Actions, with bounded parallel native test suites and parallel public-byte verification.
- **Compact Agent context:** Shortened MCP tool descriptions, split runtime guidance into on-demand topics (`instructions <topic>`), and trimmed Desktop/OpenCode completion notifications to exact outcomes while keeping full output and diagnostics available on demand.

### Fixed

- **Goal-lifetime pause consent:** Reuse a single default pause approval across the original request and Goal without a cumulative job limit or expiration, while preserving explicitly bounded approvals.

## [0.1.27] - 2026-11-12

### Fixed

- **Desktop activity envelope compatibility:** Accept both native Desktop `inputText` and normalized `text` activity envelopes so Goal feedback and completion restore reliably once the owning turn finishes.

## [0.1.26] - 2026-11-11

### Changed

- **CI speed & test stability:** Reuse verified output-free frontend/native CI checks across trusted `main` runs, preserve Windows compiler-input timestamps across temporary checkouts, run Linux/Windows package validation concurrently, and replace a 91-second real-time wait in the retained-MCP test with a paused-clock check.

### Fixed

- **Owning-turn idle guard for Goal restoration:** Wait until the originating Desktop host reports that the paused submitting/reporting turn has ended before restoring a Goal for feedback or completion.
- **OpenCode test readiness:** Wait for isolated OpenCode project bootstrap before package checks create sessions.

## [0.1.25] - 2026-11-11

### Added

- **Experimental macOS ARM64 support:** Added a macOS ARM64 native adapter, Linux/osxcross cross-build script, and development-only npm payload support. Formal published packages remain Linux and Windows x86_64.
- **Woodpecker pipeline observation:** Observe existing Woodpecker 3.x pipelines read-only over HTTPS with shared progress, recovery, and stop-without-cancel semantics.

### Changed

- **Unified manual release workflow:** Consolidated manual release operations into one **Release All** workflow with safe dry-run defaults, candidate reuse, and read-only previews.

## [0.1.24] - 2026-11-09

### Changed

- **Dual-platform CI & release tooling:** Added Linux/Windows verification and manual release preparation/checking workflows with glibc 2.34 compatibility checks and repository/run/commit-bound artifact verification.

### Fixed

- **Unix maintenance lock release:** Explicitly release completed maintenance locks so inherited child file descriptors cannot briefly block the next maintenance or backup pass.
- **Windows PATH lookup:** Ignore directories when resolving maintenance executables on `PATH` so a folder named `git` cannot shadow the real Git executable.

## [0.1.23] - 2026-11-06

### Added

- **Goal feedback & delivery correlation:** Correlate Goal feedback/final deliveries, latest attempts, control audits, and remaining feedback cycles in CLI/MCP inspection and the Web UI, including bounded context from coalesced earlier alerts.

### Fixed

- **Cooldown stage retention:** Retain the latest matching stage alert and remote subscription candidate during cooldown or rate limiting, releasing it on later ticks without requiring new output.

## [0.1.22] - 2026-11-03

### Changed

- **Cleaner Web UI headers:** Replaced cumulative historical reminder cards in task and alert headers with live running and queued counts beside the title plus explicit connection-loss status.

## [0.1.21] - 2026-11-02

### Added

- **Release finalization helper:** Added `scripts/finalize_release.py --version x.y.z` to synchronize Cargo, npm, and plugin versions/pins, run local delivery gates, and finalize `CHANGELOG.md` only after checks pass.

### Fixed

- **Remote launch command visibility:** Display submitted remote launch commands in task details, list previews, and history search, clearly distinguishing local observer and remote execution directories and labeling attach runs that lack command metadata.

## [0.1.20] - 2026-11-02

### Added

- **Bounded FIFO execution queue:** Beyond eight execution slots, new tasks now queue automatically (up to 64 waiting jobs, 24-hour default queue deadline, configurable or opt-out via `--no-queue` / `queue_timeout_seconds=0`), using SQLite schema v14.
- **Direct remote alert forwarding:** Subscribe to a pinned native remote runner's alerts via `remote_alert` rules so intermediate alerts reach the originating chat without a checker or remote caller credentials.
- **Full history & retained-log search:** Added `ajr search` / `job_search` across hot and archived tasks, plus `ajr search-logs` / `job_search_logs` and a Web UI log finder with original byte offsets, context, and explicit gaps.
- **Feedback & recovery cards:** Added an effective-feedback summary card with editable stage/time rule shortcuts and read-only notification/Goal recovery plans in CLI, MCP, and Web UI.
- **Disk-pressure admission policy:** Warn below 512 MiB free and refuse new job submissions below 64 MiB (configurable via `ajr data policy`) while preserving active runs, stops, and unchanged-key retries.

### Changed

- **Terminal-first Web task details:** Open task details directly on a compact stdout/stderr terminal with pausable following, moving progress, feedback, rules, and events into keyboard-accessible tabs and collapsing command/ID metadata below.

### Fixed

- **Post-close Goal rule cleanup:** Allow disabling or removing existing notifying rules after a Goal wait closes while still refusing new or re-enabled notifications.

## [0.1.19] - 2026-11-01

### Added

- **Quiet-output advisories:** Added read-only `feedback.visibility` diagnostics flagging runs quiet for 10+ minutes or lacking notifying rules, without auto-creating rules or notifications.
- **Goal handoff recovery:** Reconnect to an existing original-chat Goal handoff (`goal_wait_recovery=true`) with clear continuation actions instead of asking for consent again.
- **Local release preflight:** Added local release preparation checks that refuse finalizing or reusing candidates while `Unreleased` notes remain.

### Changed

- **Long-task feedback planning:** Guided Agents to keep useful output captured and plan a few bounded milestone or elapsed-time reports for long jobs, respecting explicit completion-only preferences.

## [0.1.18] - 2026-10-31

### Added

- **Task-level notification diagnostics:** Show notification status, unresolved errors, delivery attempt history, and original-chat recovery instructions in task details.
- **Compact MCP & CLI inspection:** Made `job_inspect` compact by default (with 2-KiB stream excerpts and cursors; `full=true` keeps complete detail) and added `ajr inspect <job-id> --json --compact`.
- **Recent log rotation & export:** Retain four checksummed 1-MiB recent output segments beyond the 16-MiB prefix per native stream, with `ajr logs <job-id> --export <new-file>` and Web UI range browsing/export showing explicit gap markers.

### Fixed

- **Windows backup locking:** Limited backup file locks to mutable recent-log rings so append-only workload logs stay writable during Windows backups.
- **Clearer update & schema errors:** Report exact profile and schema versions when active older jobs block migration, and avoid recording incomplete update state when preflight refuses early.

## [0.1.17] - 2026-10-30

### Added

- **Task titles:** Added optional short titles via `ajr start --title` and MCP `spec.title` (including batch items), shown in Web headings, search, and compact results while keeping full commands in details.
- **Goal intermediate feedback:** Supported requested mid-run feedback during Goal waits via temporary Goal restoration, bounded alert delivery, and originating native re-pause confirmation (SQLite schema v12, up to 32 cycles per group).
- **Feedback receipts:** Included read-only rule, source, and target diagnostics in single/batch admission and inspection.

## [0.1.16] - 2026-10-30

### Added

- **Admission feedback receipts:** Returned bounded read-only feedback receipts on single/batch submission and inspection without altering original Job/Run IDs on diagnostic failure.

### Changed

- **Mid-run feedback workflow:** Guided Agents to configure requested stage/exception rules before submission and yield again after reporting a still-running job.

## [0.1.15] - 2026-10-30

### Fixed

- **Codex marketplace install record:** Recognized Codex's untracked `.codex-marketplace-install.json` after validating its official source, tag, and commit provenance, and improved refusal diagnostics for modified checkouts.

## [0.1.14] - 2026-10-30

### Added

- **One-command online maintenance:** Added `ajr update` (with `--dry-run`, `--to`, `--cli-only`) and `ajr uninstall` (with `--dry-run`, `--force`, `--cli-only`) to manage both the global npm CLI and the ChatGPT Desktop/Codex marketplace plugin while preserving history and backups.

### Changed

- **Faster Web & task inspection:** Single-transaction hot reads, single-snapshot cold archive decoding, bounded one-second shared viewer sampling, and typed Job/Run execution states.

### Fixed

- **Goal consent resilience:** Preserved unexpired scoped consent across inactive/blocked goals and temporary controller read failures, keeping offline revocation available.
- **Single panel reuse:** Reused the originating chat's existing task-manager tab instead of opening duplicate browser tabs, updating task/credential fragments in place.
- **Output durability & Linux descendant cleanup:** Flushed buffered log writes before `fsync`, cleaned up adopted session-escaped Linux child processes via parent-verified pidfds, and improved Web sidebar and rule-conflict handling.

## [0.1.13] - 2026-10-30

### Changed

- **GitHub Actions job/step details:** Displayed bounded job status, current step, step counts, and a direct link to the pinned attempt.
- **Responsive Web layout & auto-panel:** Adapted the task manager to narrow chat panels with an expandable icon rail and inline task details, and guided host Agents to open one panel beside the chat after accepting work.

### Fixed

- **Minimum Rust CI check:** Verified the declared Rust 1.89 minimum alongside all-target compilation checks, and refreshed runtime guidance for the 0.1.12 baseline.

## [0.1.12] - 2026-10-29

### Added

- **Scoped Desktop Goal waiting:** Ask once for Goal pause consent, bind jobs to the original Goal/request, require originating native pause confirmation, and merge completion notifications (SQLite schema v11, 25 MCP tools).
- **Batch submission:** Added `start-batch --file` and MCP `job_start_batch` for 1–16 independent commands with per-item results and safe unchanged-key retries.
- **Remote execution & GitHub Actions observation:** Added pinned remote launch/attach over authenticated stdio (`remote init` / `remote serve`) and read-only observation of fixed GitHub Actions attempts via `gh`.
- **Structured progress (`AJR_PROGRESS` v1):** Added durable stage/step/metric progress parsing, repeated feedback rules with cooldowns and notification budgets, and terminal milestone summaries.

### Changed

- **Automatic daemon handover & live MCP forwarding:** Automatically replaced older same-profile daemons on runtime use, restarted idle online daemons after updates, kept cached skills as stable `instructions` entries, and pruned MCP discovery schemas to reachable definitions.

### Fixed

- **Native pause confirmation & controller checks:** Rehashed recently modified controller executables and required native host pause confirmation before entering `waiting`.

## [0.1.11] - 2026-10-28

### Added

- **`ajr` shorthand command:** Registered `ajr` in the npm runtime package, defaulting to the online `codex` profile with `ajr opencode` for OpenCode.

### Fixed

- **Profile priority & daemon version check:** Preserved `--state-dir` precedence for host selectors and reported clear upgrade guidance when `ui` encounters an older daemon.

## [0.1.10] - 2026-10-28

### Added

- **Bundled Web UI & independent monitoring:** Embedded a React + Vite task manager (authenticated loopback HTTP, on by default) and added runner-owned output, silence, and elapsed-time monitor rules with graceful/forced stop observation.
- **Automatic data maintenance:** Added automatic cold archival of completed history/logs, daily rolling verified local backups, and `data status/policy/maintain/backup/restore/check` commands (SQLite schema v9).

### Changed

- **Database & reconciliation performance:** Pooled SQLite readers, indexed active-state lookups, and ran reconciliation in a supervised worker.

### Fixed

- **Windows CLI stack & backup stability:** Reserved an 8-MiB Windows main stack, bounded Claude scaffold MCP catalog reads, and checkpointed WAL pages before update-preservation checks.

## [0.1.9] - 2026-10-28

### Changed

- **Simpler onboarding & compact MCP replies:** Added unified `plugin install` and `connect` commands, binding-object MCP inputs, compact default MCP responses (`full=true` for complete records), concurrent multi-chat notification dispatch, and separated Prepare/Publish release workflows.

### Fixed

- **npm channel visibility check:** Confirmed npm dist-tag visibility before finalizing GitHub Releases and requested full MCP records in the Claude scaffold check.

## [0.1.8] - 2026-10-27

First public npm and GitHub Release for Linux x86_64 and Windows x86_64.

### Added

- **Windows automatic daemon bootstrap:** Automatically bootstrap a detached Windows daemon via authenticated local CIM when a host cleanup Job Object blocks direct breakaway, with no scheduled task, service, or elevation.
- **Unified manual release pipeline:** Built, checked, and promoted identical Linux/Windows npm and GitHub Release candidates without rebuilding.

### Fixed

- **Windows Job Object & pipe handling:** Validated full Job Object detachment before resuming new daemon/runner processes and waited asynchronously on busy Windows host pipes.

## 0.1.7 — 2026-10-27 (unreleased)

- Added Windows x86_64 native runtime (private SID/DACL named pipes, Job Object containment, `.cmd` wrappers, static MSVC CRT) and dual-platform npm packaging.

## 0.1.6 — 2026-10-26 (unreleased)

- Added the public plugin bridge, experimental OpenCode V1 plugin, inbox-only Claude Code scaffold, npm/marketplace candidate packaging, and a Linux daemon `SIGINT` retention fix.

## 0.1.5 — 2026-10-26 (unreleased)

- Added journaled directory replacement and `plugin repair --path` for forward recovery of interrupted native installations or cache refreshes.

## 0.1.4 — 2026-10-26 (unreleased)

- Added relocatable offline native plugin bundles, profile-preserving updates, managed cache refresh, and verified installed Codex MCP submission/continuation.

## 0.1.3 — 2026-10-26 (unreleased)

- Added same-chat notification recovery (`connect --recover`), exponential retry backoff until TTL, and opted-in delivery-time session lease renewal.

## 0.1.2 — 2026-10-26 (unreleased)

- Added `daemon stop --install-root` and pidfd-verified graceful shutdown for legacy 0.1.0 daemons without IPC shutdown.

## 0.1.1 — 2026-10-26 (unreleased)

- Fixed Linux runner/daemon spawning after binary replacement via procfs self-executable links, added Codex manifest/MCP layout checks, and pivoted distribution to host plugins around one Rust/MCP core.

## 0.1.0 — 2026-10-26 (unreleased)

- Initial development milestone: detached Linux runner, SQLite jobs/events/outbox, rmcp stdio MCP server, experimental ChatGPT Desktop Unix socket transport, `start --wake`, and local native plugin install/uninstall.
