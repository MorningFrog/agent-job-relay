# Implementation status

[Documentation index](README.md) · [Live verification](live-e2e.md) · [Backlog](TODO.md) · [Changelog](../CHANGELOG.md)

## Current baseline

Read [PROJECT_SPEC.md](../PROJECT_SPEC.md), [architecture](architecture.md), and [AGENTS.md](../AGENTS.md) before changing behavior.

| Baseline | Current state |
|---|---|
| Published baseline | [0.3.2](release.md#current-release-handoff) supports waiting in the same turn in [Codex Persistent mode](usage.md#use-codex-persistent-mode) and checks for existing notifications after an uncertain Desktop send. [Changelog](../CHANGELOG.md) |
| Storage & interfaces | One Rust executable, SQLite **v17**, IPC **v1**, and **40 MCP tools** (plus authenticated Web controls for Codex chats and AI tasks). Finish older runs before schema migration. |
| CI/CD | GitHub Actions runs native and installed-package gates on Linux/Windows, plus Rust 1.89 and macOS ARM64 compilation. Manual **Release All** defaults to dry-run and supports direct npm Trusted Publishing (OIDC), GitHub finalization, and independent Check Release. |
| Native platforms | Linux and Windows x86_64 retain version-specific evidence. macOS ARM64 task continuation is user-verified on 0.1.28 (development builds only; process-group containment limits remain—see [macOS guide](macos-arm64.md)). |
| Real-Agent evidence | Linux/Windows Desktop v0.1.8 completion continuation and local approved Goal pause; user-reported sustained ordinary/Goal/remote wake-up and mid-run feedback; 0.1.26 native-envelope regression fixed in 0.1.27+ (installed real-model acceptance remains open). See [live verification](live-e2e.md). |

## Implemented behavior

| Area | Current behavior |
|---|---|
| Local AI delegation | CLI/MCP discovery, pinned turns and follow-ups, approved candidate selection, isolated worktrees, Git audit and request budgets. The bilingual Web panel supports per-tool defaults, per-task permission checks, in-memory drafts, file references, UTF-8 size checks and recent task shortcuts for input/answer review. CLI and MCP also read retained answers. See [usage](ai-delegation.md) and [qualification](live-e2e.md#local-ai-delegation). |
| Native execution | Explicit argv/shell, validated cwd/env/timeout, typed Job/Run states, durable original IDs/attempt, unchanged-key idempotency, detached runners with process groups / Windows Job Objects, live-Linux adopted-child pidfd cleanup, flushed/synced logs, conservative orphan handling, and no execution replay |
| Batch & FIFO queue | 1–16 independent specs with distinct keys, indexed partial admission, and safe retries; 8 execution slots plus up to 64 FIFO queued jobs (24-hour default queue deadline, configurable or opt-out via `--no-queue`) |
| Scoped Goal consent | Structured `needs_confirmation` before wait/job creation and one negotiated MCP form or Agent question; default approval covers remaining rounds of the original request for the Goal's lifetime (`--job-count` for bounded requests); preserves consent across host Resume, read errors, and verified restarted Desktop bindings for the same chat; offline revocation available |
| Goal handoff & feedback | Originating chat acknowledges native pause; Relay waits for owning-host idle turn before restoring Goal for requested intermediate feedback (32-cycle budget, 60s interval, 5-minute native re-pause deadline) or final merged result; supports late pause recovery and lost-ACK final receipt verification; continues across in-place Codex updates and verified restarted Desktop sockets for the exact same user, thread, and unchanged Goal |
| Remote tasks & CI | Pinned native launch/attach over authenticated stdio with durable launch keys, byte cursors, reconnect, command inspection, exact-run stop, and origin `remote_alert` subscriptions; read-only observation of fixed GitHub Actions attempts (up to 20 jobs/steps and direct attempt link) |
| Monitoring, search & Web UI | Runner-owned literal/silence/elapsed/`AJR_PROGRESS` rules with cooldown stage retention; embedded authenticated loopback React + Vite Web UI (EN / 简体中文), terminal-first task details, compact headers, single-tab chat panel reuse, cursor-based hot/cold history search (`ajr search`), and literal retained-log search (`ajr search-logs`) |
| Task titles & receipts | Optional immutable `start --title` / `spec.title` (1–80 chars); read-only admission/inspect feedback receipts with `visibility` quiet-output advisories, task-level notification status, and read-only recovery plans |
| Retained logs & storage | SQLite WAL/FULL/foreign keys, pooled readers, guarded forward migrations, 16-MiB prefix plus four checksummed 1-MiB recent segments per native stream with gap-marked export, automatic cold archival, daily rolling verified backups, new-profile restore without replay, and configurable disk-pressure guards (512 MiB warn / 64 MiB refuse new admissions) |
| Delivery & caller identity | Transactional Event/Outbox, per-chat claim exclusion, bounded retry until TTL, explicit same-chat recovery, and verified lease renewal (same endpoint, or for opted-in Desktop bindings in Desktop's owner-verified socket layout, a restarted Desktop host proving the exact original thread); fresh caller identity from actual terminal/tool context (never inferred from shared MCP environment) |
| Install, update & workflows | [Update Codex first](updating.md#before-updating) if below 0.180.0. `ajr update` and `ajr uninstall` coordinate global npm CLI and official Git marketplace/plugin while preserving data; compatible Linux runners survive online updates; native offline bundles keep checked backup/cache/repair paths; cached skills and managed MCP follow verified updates via on-demand `instructions <topic>` (including guidance for local preview web servers) |
| Host adapters | Experimental private ChatGPT Desktop adapter; Codex CLI inbox-only; Claude Code inbox-only scaffold pending community account-backed verification |
| [Quota](usage.md#weekly-quota-reminders) (requires 0.2.0 or later) | Shared Codex observations, manual or opt-in scheduled Antigravity checks, editable weekly thresholds, persistent history, snooze/mute and optional desktop submission. Antigravity scope identifies the installation and profile only. |
| Codex sessions (experimental) | Event-driven discovery (11 states), idle app-server reload after in-place Codex updates, shared account quota monitoring, opt-in per-session auto-resume (free and compatible writer-held Goals), and durable new-chat prompt/image queue (`codex_*` MCP tools + Web UI) |
| Release pipeline | Local `scripts/finalize_release.py --version <unused-x.y.z>` validates availability, syncs Cargo/npm/plugin pins, runs delivery gates, and finalizes `CHANGELOG.md` before manual immutable GitHub Actions Prepare/Publish/Check workflows; see [script index](../scripts/README.md) |

Submissions and registrations start the selected daemon on demand; `doctor`, `status`, and `inspect` are read-only. Windows daemon-only CIM bootstrap authenticates both endpoints without services or elevation. Rust 1.89 all-target compilation is verified separately from stable native gates.

## Current verification

| Check | Evidence and boundary |
|---|---|
| Codex Persistent mode | The development build [verified same-turn execution](live-e2e.md#codex-persistent-mode) in Linux ChatGPT Desktop 26.1218.51550 with GPT-6.3 Astra. Two real Persistent turns covered MCP reconnect and recovery after an interrupted acknowledgement. Separate simulated endpoint and model tests covered delayed history and the active native Goal gate. |
| Linux delivery gates | 0.3.2 passed 313 Rust, 54 Web, 82 Python release and 25 Node script tests, frontend and release builds, formatting, Clippy and Rust 1.89 all-target compilation. The local development build requires glibc 2.39. [Formal Linux requirements](ci.md) |
| Isolated host and package checks | The 0.3.2 Linux development package passed installation, Web UI, update, relocation, integrity and removal checks. Codex CLI 0.180.0 discovered 40 tools through the isolated npm marketplace. Release preparation also verified Linux and Windows installs and synthetic Claude callers. The development build passed offline discovery on both tested Codex runtimes and five native Goal scenarios with a simulated host and model on 0.180.0. |
| AI model checks | Codex CLI 0.180.0 passed foreground MCP progress, delegation and exact-session continuation with a simulated model. An earlier installed development build routed a model-only prompt through Codex CLI and through shared MCP with a simulated Desktop endpoint. Real Linux turns verified Codex Full access and Antigravity Turbo against restricted controls. [Verification limits](live-e2e.md#local-ai-delegation) |
| Weekly quota reminders | Linux Chromium exercised the embedded release UI at 360–1440 px in both languages with simulated Codex, Antigravity and desktop notification endpoints. Verified custom rules, overlapping thresholds, mute, snooze and restart. [Live Linux readings and GNOME submission](live-e2e.md#quota-readings-and-reminders) were checked separately. Real provider resets and desktop display remain unqualified. |
| Web UI localization | Linux Chromium verified the embedded panel with an isolated native task (360/1280/1600 px), English and Simplified Chinese, browser-preference detection, English fallback, instant switching, same-origin persistence, and open rule-draft preservation. [Browser evidence](live-e2e.md#runtime-monitoring-boundary) |
| Goal-lifetime consent | **2026-11-24**: Linux CLI/IPC fixtures verify one approval across 16+1 jobs with idle time and lease refresh; all 5 isolated Codex CLI cases (simulated host/model) pass. Installed Desktop and real-model adoption remain open. |
| Update from 0.2.0 | With Codex CLI 0.179.0, the published Linux npm launcher refused preview, apply and CLI-only updates to a loopback 0.3.0 package without creating an update journal. Native bundle updates also preserved 0.2.0. The CLI-only and offline upgrades succeeded with Codex 0.180.0. Desktop reload remains unverified. |
| Release verification | [CI](https://github.com/MorningFrog/agent-job-relay/actions/runs/51893320209) passed. [Release All preview](https://github.com/MorningFrog/agent-job-relay/actions/runs/51893368899) prepared 0.3.2 and [Release All publication](https://github.com/MorningFrog/agent-job-relay/actions/runs/51895476208) published the same candidate. [Check Release](https://github.com/MorningFrog/agent-job-relay/actions/runs/51896015558) verified the tag, notes, assets, npm tarball, channel and clean installation. |
| Desktop final receipt | Correlated 0.1.29 host log and typed chat record after a response timeout; Linux simulated-host regressions cover slow ACK, rejection, ACK loss, duplicate refusal, and restart. [Live evidence](live-e2e.md#goal-waiting-protocol-proof) |
| macOS development | Cross-build on Linux compiles/links with SDK 26.5 and LLVM/LLD 21.1.8 (`validation=untested`); task continuation in 0.1.28 has separate [user verification](live-e2e.md#macos-arm64-task-continuation). Installation, durability, signature validity, and notarization remain unverified. |
| Protocol & runtime suites | Automated coverage spans admission/idempotency, SQLite transactions, observer recovery, process cleanup, log/backup preservation, independent feedback/final delivery, and revision-fenced Goal/host controls. [Testing](testing.md) · [Live verification](live-e2e.md) |

Generated reports/logs stay in ignored `.tmp/` or `target/`. Earlier native soak and injected I/O faults do not establish physical power-loss, multi-day renewal, or prolonged-load qualification.

## Release and support boundaries

Use the [release handoff](release.md#current-release-handoff) for the prepared version and the original run for any published version. Formal Linux payloads must pass startup and SQLite checks on glibc **2.34**.

Open real-host qualification items—including installed Desktop/real-model Goal feedback & envelope-fix acceptance, Windows Goal/controller and self-update with loaded images, direct MCP form UI, completion while Desktop is closed, real multi-day renewal, production Codex quota reset, and Claude account-backed checks—remain tracked in [TODO](TODO.md). No adapter automatically records `confirmed_resumed`.
