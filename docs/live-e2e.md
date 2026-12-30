# Current live verification

[Documentation index](README.md) · [Implementation status](IMPLEMENTATION_STATUS.md) · [Manual acceptance](manual-testing.md)

Keep only current applicable acceptance and its limits here. Raw reports/private identifiers stay in ignored repository-local storage; historical runs remain in Git. Automated totals and candidate state belong in [implementation status](IMPLEMENTATION_STATUS.md).

## Doc and skill improvements

Linux checks used disposable projects, isolated state and no hosted inference.

| Setup | Observations |
|---|---|
| Codex CLI 0.180.0 and app-server, simulated local Responses provider | Chromium selected a new session in the embedded release build and the locally installed npm development package. Local summary did not call the provider. Codex edited a real Git worktree, and only a separately reviewed merge changed the original. |
| File scope | Both builds ran read-only analysis with the checkout hidden. All 24 staged document copies matched the preview byte for byte, including five excerpts. The preview flagged omissions. A separate authorized edit changed an ordinary folder directly. No project trust was saved. |
| Simulated sessions and AI tools, actual Relay, SQLite and Git | Chromium checks in English and Simplified Chinese covered 320–1440 px, automated accessibility checks, rule previews, unreadable inputs, lost responses, timeouts, cancellation, conflicting reviews, mixed folders, targeted retries and new skill files. Preview checks included 8,001 lines and blocked merges. |
| Readability | In Chromium, 22 views across all seven pages at 320, 375 and 1400 CSS pixels in both languages showed no horizontal page overflow or visible text below 14 CSS pixels at default settings. Automated axe checks found no violations in the tested views. |
| Summary details | At 320 px, 15 files including same-name files had distinct short labels. Keyboard expansion kept each saved path visible. The saved summary matched the review and the simulated tool input even with all sections collapsed. Only confirmation started analysis. |
| Keyboard | Chromium, Firefox and Playwright WebKit completed selection, editing and merging at 320 px. Delayed rendering left focus on the chosen action. Escape returned focus to the same button without starting an edit. |
| Native Linux interfaces | WebKitGTK verified local summary, input inspection, dialog focus and rule preview. A real Zenity picker on a virtual display returned the selected directory and preserved the previous input on cancellation. |
| Upgrade | Migrating an isolated 0.7.0 profile from SQLite v19 to v20 preserved all prior fields in rules, folders, summaries, suggestions and edit records. The browser merged an existing worktree after review. Integrity and foreign-key checks passed. |
| Read-only MCP | The native binary and npm launcher served all three queries and rejected mutation requests. The ten inspected tables were unchanged. |

These self-tests did not cover independent first-time users, hosted models, existing user projects, Desktop conversations, physical phones or native Windows/macOS pickers.

## Independent queues

In an isolated Linux profile, the Web UI showed 106 active tasks, applied a higher limit immediately and preserved running tasks after a reduction. Selecting more than 100 runs preserved the prior selection. Shared MCP read capacity and queue positions and refused a settings change. A separate 257-job CLI check filled one execution slot and 256 waiting slots. A further admission failed. Restart preserved all Job/Run pairs and positions. Reducing waiting capacity to zero retained every accepted job.

Eight GitHub observers using a simulated CLI ran alongside eight local commands and a background server. Median intervals were about 10 seconds for status and 40 seconds for details. Two local Relay profiles acting as remote targets verified that a disconnected target retained its slot while the other progressed. Reconnection preserved order and each command ran once. These checks used local transports. Live GitHub throttling, physical network faults and Windows queue controls remain unverified.

## Quota readings and reminders

Linux development build, 2026-12-17. An isolated Relay profile read real Codex CLI 0.178.0-alpha.5 and Antigravity CLI 1.5.32 quotas. The embedded Web UI displayed the Codex weekly window, Gemini weekly and five-hour windows, and unknown reset times for the other Antigravity group. Temporary reminder thresholds on those live readings produced a combined notification observed on the GNOME session bus and two Web history entries. This verifies submission only. Visible banners, actual resets, account switches and sleep/wake still need qualification.

## Local AI delegation

On Linux, Relay 0.3.0 and Codex CLI 0.180.0 discovered models and completed a read-only delegation followed by an exact-thread continuation. Both requests used low reasoning effort and retained the final answer. A separate `codex exec` called `job_wait` once, displayed numeric progress without the workload’s stage text and returned the original failed run’s exit code. These checks used the real CLI and an isolated simulated model. Interrupting a wait was tested separately through the MCP protocol.

Linux development build, 2026-12-16. Codex CLI 0.178.0 with `gpt-6.3-astra` at high effort selected the installed delegation skill from a Chinese request naming Gemini 4 Neon High and the work, without naming Relay or providing project instructions. A standalone `codex exec` used Relay's foreground command. A separate Codex app-server session bound and submitted through shared MCP with the default state directory. Each produced one job, a digest-verified answer and reviewed changes to two documents and five UI strings without changing the JSON keys. Antigravity CLI 1.5.32 reported the configured `gemini-4-neon-high` model. Backend routing was not independently verified.

The app-server test simulated Desktop's tools endpoint. The harness checked the notification against the submitting thread and job, then sent it into the original thread for another real turn. The model also inspected the task during the first turn. This checks delivery plumbing and a follow-up in the same thread. Automatic skill selection, notification handling and Goal waiting in the actual Desktop app remain open for this build. Installed 0.1.34 evidence covers a Gemini delegation, same-chat notification and a subsequent turn retrieving the draft.

Real permission checks used disposable Linux workspaces and a separate test directory. Codex Full access recorded `danger-full-access` and `never`. The same script wrote matching random values in both directories, while `workspace-write` allowed only the workspace write. Antigravity Turbo reported `always-proceed` and ran the script successfully. The same native request without automatic approval reported `request-review`, denied Bash and wrote neither file despite a success envelope. Both elevated defaults required explicit task permission before launch. These checks cover the tested local operations only.

Real follow-ups retained the original native session for Gemini and Codex. Gemini 4 Neon Extra High was verified through discovery and search only. The isolated installed plugin exposed 40 MCP tools.

The Linux development build passed a Chromium test with a simulated agy executable. It saved model, effort and Turbo defaults, cleared consent on a read-only override, rejected oversized Chinese context, and reopened the job from recent delegations. The submitted input, reference paths and an 80,004-character answer were visible after a failed audit at 360 and 1380 px. The CLI and three MCP pages returned the same answer.

Chromium verified bilingual model search, preference validation, draft retention without authorization, filter reset and keyboard navigation. An offline CLI fixture exercised read-only submission at 360 px, stop, business failure and out-of-scope edit warnings. A delayed reply preserved newer edits. Concurrent duplicates and a browser retry after a lost reply returned the original Job and Run IDs. A simulated session stream verified selection changes and list layout at widths from 360 to 1920 px.

An isolated Claude Code 2.1.348 CLI with SDK 0.3.348 reported five model aliases and sent a Haiku request to a simulated API. Real Claude providers and Windows/macOS AI delegation remain unverified.

## User-reported sustained real-work use

On 2026-11-02, the user confirmed the following results from sustained use in actual work:

| Workflow | Observed result |
|---|---|
| Ordinary mode | Wake-up after task completion works normally |
| Goal mode | Wake-up works normally; pause/resume works in the vast majority of cases, with occasional inability to resume |
| Remote tasks | Remote execution and wake-up at completion work normally |
| Intermediate feedback | Mid-run feedback works normally for ordinary-mode and remote tasks |

These user-reported real-work results are separate from simulated-host acknowledgements and bounded tests. The broad report omits OS, host/runtime versions, model, route, exact duration and failure counts, so it establishes neither version/platform attribution nor a numerical reliability rate. Goal intermediate feedback/native re-pause, a specific `remote_alert` subscription and multi-day lease/restart/load behavior remain unqualified. A later fast-completion report motivated the owning-turn guard. On 2026-11-12 the user reported completed 0.1.26 work remaining paused: read-only correlation of the supplied Job ID, original wait and original endpoint identifies `Desktop activity read has an unsupported content envelope`. Native `contentItems` use `inputText`, while 0.1.26 requires `text`; the host was idle with a completed latest turn. Source 0.1.27 accepts both formats and retains the guard. No real goal, delivery or installation was changed during diagnosis; installed real-model acceptance and the separate `blocked` report remain open.

## macOS ARM64 task continuation

On 2026-12-02, a user confirmed that task continuation worked with AgentJobRelay **0.1.28** on macOS ARM64 (Apple Silicon).

## Linux ChatGPT Desktop

The user verified AgentJobRelay v0.1.8 local plugin/MCP submission and same-chat continuation after task completion, and separately confirmed local automatic goal pause after approval. The broader sustained-use results above have no platform/version attribution; the new direct MCP form and a specifically observed complete three-round workflow remain separate acceptance items.

Use [published installation](installation.md#quick-install-the-latest-release) or [source installation](source-install.md) ([中文](source-install.zh-CN.md)), then [manual acceptance](manual-testing.md) for a relevant new change. Do not repeat an unchanged passed workflow merely to collect more evidence.

## Windows native runtime and MCP

The published 0.1.25 candidate passes Windows MSVC gates, frontend/static-CRT build and installed-package/loader checks. These automated gates do not qualify Windows self-update/self-removal with held images, browser interaction or goal/controller behavior. Earlier Windows 11 VM external-task verification under SYSTEM and ordinary-user monitor/Web/maintenance acceptance remain applicable to their baselines; Windows goal/controller and native confirmation UI still require separate host evidence.

Installed v0.1.8 with actual Codex 0.164.0 and `gpt-6.1-sol`/`low` passes cold-profile MCP submission under SYSTEM and an ordinary interactive user: no prestarted daemon, one completed native Job/Run, expected output and doctor reporting `windows_cim`. Installed npm/package/loader checks use isolated registries/profiles; they remain separate from real provider/host acceptance.

## Windows ChatGPT Desktop

The user verified v0.1.8 with official Desktop 26.1021.3705.0, bundled Codex 0.164.0-alpha.11.1, GPT-6 Luna / Low and Full access. The actual chat binds, submits through MCP, ends its turn and automatically continues to inspect the matching result without another user message. A correctly reported failed workload still establishes result continuation, not workload success. Restricted-access single-command binding, current goal waiting and native confirmation UI remain unqualified.

## Distribution

Publication, candidate receipts and independent verification status are maintained in [release handoff](release.md#current-release-handoff) and [implementation status](IMPLEMENTATION_STATUS.md). They do not extend version-specific Desktop/Windows goal qualification or establish official-directory approval. Preserve published notes, dates and candidate bytes.

The 0.3.0 Linux development package passed staged replacement with an active runner and unchanged Job/Run IDs, forward recovery after a partial update, active-task removal refusal and forced removal with history retained. The update fixture simulated marketplace operations. Separately, Codex CLI 0.180.0 loaded 40 tools from the development package through a loopback registry and from an offline installation. Windows self-update and Desktop refresh remain unverified.

## Runtime monitoring boundary

Linux Chromium opened the embedded UI for a real task in an isolated profile. At 320–1440 CSS pixels, tests covered inline and side-by-side details, output streams, following, keyboard tabs, individual event records, monitoring rule edits and stopping the task. Saving and cancelling returned focus to the corresponding button. Navigation kept targets in place in both languages, including at a height of 400 CSS pixels. Separate checks covered archived-history search, archived-log offsets and disk-capacity notices. Rendering fixtures cover source, target, recovery and backup variants. See [implementation status](IMPLEMENTATION_STATUS.md) for CLI, MCP, HTTP and storage coverage.

On 2026-12-03, Linux Chromium exercised the reorganized feedback tab from a production frontend build with isolated API fixtures at 1368 and 360 CSS pixels. It verified the waiting and binding-recovery states, expandable Goal and rule evidence, paged delivery attempts, and stage and remote rule shortcuts without horizontal overflow. Installed-Agent adoption, actual Goal recovery and Windows browser behavior remain separate.

At 360, 1280 and 1600 CSS pixels the embedded UI followed Simplified Chinese browser preferences and fell back to English for an unsupported language. The language choice persisted on reload. Switching languages preserved the selected task and an open rule draft.

## Real-Agent mid-run feedback

On 2026-10-30, the user confirmed completion of the staged real-Agent feedback acceptance: the Agent submits one background task and yields, automatically reports the first two stages while that original Job/Run is still running, yields after each report, and gives a final summary after exit, without another human message, an Agent polling loop or workload replay. See the reproducible prompt in [English](test-prompts.md#verify-real-agent-mid-run-feedback) or [简体中文](test-prompts.zh-CN.md#验证真实-agent-中途反馈闭环) and [acceptance criteria](manual-testing.md#optional-real-agent-mid-run-feedback).

The 2026-11-02 sustained-use report above additionally confirms normal mid-run feedback for ordinary-mode and remote tasks. Neither report specifies OS, host/runtime versions, model or MCP/CLI route, so neither is attributed to a release or platform-specific matrix. Additional host/version combinations, and Windows installed checker workflows still need their own qualification. These reports do not establish temporary goal restoration/native re-pause for intermediate feedback, periodic summaries or instrumented restart/lease recovery. Autonomous adoption of the published 0.1.19 long-task planning guidance remains unqualified; passive visibility diagnostics have isolated native regression coverage.

The source 0.1.23 cooldown-retention, combined-alert context and Goal diagnostic changes have separate source regression coverage in [implementation status](IMPLEMENTATION_STATUS.md). They have no new real-model/Desktop or native Windows acceptance; the current turn-completion guard is qualified separately below.

## Codex Persistent mode

**Live Linux Desktop.** ChatGPT Desktop **26.1218.51550** with Codex **0.180.0-alpha.5.1** and GPT-6.3 Astra handled two background results in separate [Persistent turns](manual-testing.md#optional-codex-persistent-mode) in a disposable chat. The picker and both turn records confirmed Persistent mode. Each test used the development build's cached launcher, a fresh chat binding and two shared MCP connections with one idempotency key. Each produced one Job/Run, one launch and one matching notification after both connections closed. The real model reported the correct IDs and exit status in each original turn without a Goal pause. An Extra High control also passed.

**Interrupted delivery.** In the second live test a test dispatcher used Relay's Desktop adapter and exited after host acceptance without recording the acknowledgement. After the 40-second lease expired, the restarted daemon matched the exact thread, turn and item in Desktop history and recorded `delivery_observed` before the turn ended. The model echoed the event reference once. Automatic diagnostics still report Agent execution as unconfirmed.

**Separate protocol checks.** The [isolated fixture](testing.md#codex-persistent-mode) passed with both the bundled CLI and standalone Codex **0.180.0**. It simulates the endpoint and model for delayed history, a dropped acknowledgement and a separate active native Goal that requires consent. Both Codex loaders discovered 40 tools in isolated offline installations. The live check used explicit test instructions and isolated profiles. Automatic skill selection, an active native Goal in a live Persistent turn, Windows and macOS remain unverified for this mode.

## Goal waiting protocol proof

On 2026-12-02 a read-only investigation of the reported 0.1.29 final notification correlated the same delivery call ID in Desktop's renderer log, the exact merged notification in an original-chat `codex_app/send_message_to_thread` function output, and a positive server response 517 ms after Relay recorded its three-second timeout. Relay persisted the timeout and ten further host rejections. The later blocked Goal suppressed the next attempt before transmission. The read-only receipt preview matched the native turn/item. Recording the same original IDs twice on an isolated copy retained one evidence audit, all twelve attempts, the closed wait and cancelled delivery. Linux isolated-host checks cover slow positive ACKs, explicit rejection, lost ACK, duplicate refusal, interrupted delivery recovery, single workload execution and closed-handoff evidence. Applying a receipt or resuming the user's Goal on the original profile was outside this verification. [Recovery procedure](goal-waiting.md#recover-a-final-message-with-a-missing-ack)

**Observed host result:** the user's 2026-11-02 sustained-work report confirms normal goal-mode wake-up and pause/resume in the vast majority of cases, with occasional inability to resume. Earlier local acceptance confirms automatic pause after approval; an earlier report describes occasional `blocked` state after completion when continuing/submitting the next round. The fast-completion guard remains in source, with the 0.1.26 native-envelope regression corrected in source 0.1.27; installed real-host acceptance and any connection to the separate `blocked` transition remain open. Source recovery retains unexpired consent and IDs instead of permanently invalidating them on an inactive status/read failure; it does not automatically clear unexplained blockers. The workflow asks once and reuses approval for the lifetime of the original request and Goal unless explicitly bounded. Plugin text cannot grant permission; consent-free suspension remains unavailable.

**Codex executable replacement.** On Linux, isolated feedback scenarios replaced Codex CLI 0.164.0 and 0.172.0 with 0.177.3 at the same path after native pause confirmation. The release build used the updated executable for Goal control. With the same owning runtime and a simulated Desktop endpoint and model, the original thread executed the feedback and final turns with a native re-pause between them. A three-round 0.172.0 to 0.177.3 run also retained one request and approval across the update and a Relay daemon restart. A changed installation path or restarted Desktop host remains outside this check.

**Isolated integration.** The development build passed all five cases of `scripts/check_codex_goal.py --wait-seconds 2` with Codex CLI **0.180.0** and a simulated submitting Agent, endpoint and model using the native `inputText` envelope. Three executed rounds reuse one request and approval, retain original IDs and accounting, and leave consent available after the third round. The run covers host Resume, daemon-loss confirmation recovery, feedback with expired-lease renewal and native re-pause using the compact revision receipt, fast failure while the owner turn is still active, and deletion and replacement suppression. This verifies the protocol with an isolated host and model. Installed Desktop UI, real-model adoption and Windows remain unqualified for the new approval behavior.

**Behavioral coverage:** Linux storage/CLI/MCP fixtures verify one answer for three separate original submissions, transactional limits/idempotent retries, scope/revision/expiry/deletion/revocation/restore fences, negotiated legacy forms, modern input-required responses and one Agent-question fallback. Runtime 0.1.19 recovery coverage includes interrupted native-pause handoff, compatibility paths without scoped IDs, delayed versus prompt final receipts, blocked/replaced-goal refusal, exhausted-budget feedback re-pause and compact/panel action diagnostics. Retained-MCP tests cover current-image forwarding, the human-wait/active-budget boundary through a paused clock and short actual transport, and original profile/history preservation. Fake protocol clients are not real host form UI acceptance.

Direct MCP form UI, a specifically observed complete three-round real-model workflow, actual Desktop goal-feedback/re-pause, Windows goal/controller, changed-host goal recovery and measured long-duration savings remain unqualified. The host lacks generation/CAS and uses second-resolution timestamps, so identical same-second replacement and final verification/write/send races remain. No real chats/goals are created or changed by these fixtures. See [operation and limits](goal-waiting.md) and [backlog](TODO.md).

## Codex session discovery and policy

Linux checks used Codex CLI 0.172.0 with isolated profiles, a simulated account reset and a local model. A quota response interrupted a native Goal with over 1 MiB of history. Both a free original writer and a writer retained across Relay restart resumed the same Goal. In the latter case, the native owner reported `systemError` with a quota-failed turn. A simulated Desktop endpoint forwarded one wake to that owner, followed by a distinct native Goal turn, before the original reset estimate. Queued ordinary and Goal tasks each created one new chat whose first model request contained the expected prompt and image pixels. Chromium checks covered wide and narrow layouts, image selection, paste, preview, removal, draft collapse, a 270 KiB upload and cancellation. Read-only checks with an installed host verified discovery, quota reporting and the Desktop tools interface. Production account-reset execution through installed Desktop and native Windows behavior remain open. [Codex sessions](codex-sessions.md#verification-boundaries)

## External tasks (0.1.12+)

Linux→Windows native execution through the existing authenticated VM channel under SYSTEM verifies one launch, cwd/env/output, injected transport and local observer/daemon loss, stable local/remote IDs after reconnect and observed exact-run cancellation. This is not SSH-server, ordinary-user, machine-restart or real Desktop acceptance. Current Linux source observes a completed real GitHub Actions attempt read-only with matching conclusion, all five jobs, step counts and an attempt-specific URL; the embedded browser shows its details and opens that exact GitHub page on click. Long-name/current-step/partial-matrix cards pass 360/1280-pixel checks without horizontal overflow. In-progress/auth/attempt/detail-failure transitions use fixtures. The sustained-use report above separately confirms remote execution, completion wake-up and mid-run feedback; transport/adapter, host/version and fault-recovery attribution remain unspecified.

Runtime 0.1.20+ direct remote-alert forwarding has Linux native-runner/source-MCP and simulated Desktop endpoint coverage: two intermediate notifications and a final notification reach the original target across transport disconnection and observer/daemon restart, with original IDs and one workload launch. This does not establish actual Desktop Agent continuation, Goal feedback UI, native Windows or SSH deployment acceptance for the new subscription. See [direct remote feedback](remote-execution.md#send-intermediate-feedback-to-the-origin).
