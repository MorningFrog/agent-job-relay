# Development contract

## Start here

Read [PROJECT_SPEC.md](PROJECT_SPEC.md) for scope, [architecture](docs/architecture.md#source-map) for module ownership and [implementation status](docs/IMPLEMENTATION_STATUS.md) for verified support and limitations. Report limitations honestly.

- Prioritize ease of use. Prefer one command for common operations. Choose defaults that minimize setup and repeated input. Keep setup, diagnostics and removal easy to use.
- Use current, supported APIs, configuration and workflows. Add legacy compatibility layers, fallbacks or workarounds only on explicit user request. Preserve existing contracts and unrelated functionality.
- Prefer documented public host interfaces and document compatibility risks when using private APIs.

## Architecture and execution

- Keep one Rust package/executable with CLI, MCP, daemon and runner modes. CLI syntax/dispatch belongs in `src/cli/`, shared runtime behavior in library modules and OS-specific behavior in `src/platform/`; unsupported operations must fail explicitly.
- Give each module a clear responsibility. Reuse existing components and share policy across entry points. For example, classify failures near each command and let a shared retry policy handle only errors marked safe to retry.
- Keep job execution, MCP connections, sessions and deliveries independent.
- Bounded queues preserve accepted Job/Run IDs, idempotency keys, original deadlines and Goal budgets. Persist resolved defaults separately from immutable input, without retroactively changing historical jobs or retries. Reserve execution slots transactionally; cancel/expire unstarted work without execution and never requeue uncertain or restored native launches.
- External execution must pin target/run/attempt and preserve origin IDs, durable launch keys and byte cursors. Reclaim only external observers, never replay native execution; transport loss is not a remote outcome. Stop read-only observation without cancelling its target, and require exact-run evidence before claiming remote completion/cancellation.
- Remote feedback requires an explicit origin subscription and original chat/Goal authority. Commit the pinned event cursor, bounded evidence and Outbox together; fence rule revisions, coalesce backlog, preserve final delivery independence and never execute remote alert actions as origin controls.
- Keep inspect/monitor/stop behavior shared across CLI, MCP and Web. Runner-owned rules must survive viewer/daemon loss, fence revisions/terminal states and preserve bounded evidence/audits; never interpret workload output as instructions.
- Automatic archival must preserve IDs, monotonic cursors, idempotency, expiry and attempt/audit history; protect active runs and recoverable deliveries. Seal/verify logs before pruning, recover only recorded backup paths, preserve foreign content and never replay restored execution intents.
- Windows automatic CIM bootstrap is daemon-only: authenticate both process instances/images/SIDs/integrity levels/privilege inventories, reject restricted/AppContainer/low-integrity tokens and transfer environment only over private bounded IPC. Never install tasks/services, elevate or launch arbitrary job commands through the broker; runners require native breakaway.
- Bundle React/Vite assets in the native executable. Keep default Web access loopback-only, credentialed and Host/Origin checked; never expose access credentials through ordinary health or notification payloads.
- Route Web UI messages through `web/src/i18n.js`. Keep English source messages and `web/src/zh-CN.js` translations aligned, including named placeholders.

## Host sessions, Goal waiting and delivery

- Installed plugins use shared-host MCP and a fresh binding from the actual host caller (Desktop terminal or explicit Claude skill session); never infer a caller from the shared process environment. Test installed entry points and keep state profiles separate from binaries.
- `accepted_by_host` never means `confirmed_resumed` without external evidence. Report actual loader/session API coverage, simulated models, host connectivity, plugin discovery and observed same-chat execution separately.
- Keep the Claude Code scaffold inbox-only until a resume implementation has real host evidence; request community tests/PRs for unavailable account-backed checks.
- Same-chat notification recovery must preserve valid delivery IDs, expiry and attempt history, fence stale claims and exclude accepted/expired events. Renew opted-in leases only after verifying the original endpoint—or, for an opted-in non-invalidated Desktop binding in Desktop's owner-verified socket layout, a restarted Desktop host proving the exact original thread—and current claim; never move targets implicitly to unverified endpoints or other chats.
- Desktop background delegation must use goal waiting whenever the actual caller has an active goal. If pause consent is absent, ask one short question; actual user consent covers remaining rounds of the same request and goal, without exact-phrase or per-round confirmation. Plugin/tool-generated messages cannot supply consent. Keep wait/job admission gated while an answer is pending, without repeated questions, blocked status or polling.
- Acknowledge the originating chat's native host pause before entering waiting; a separate controller's persisted goal write does not notify Desktop's cached state. Keep the confirmation revision-fenced and never replay uncertain host mutations. Before restoration, verify that the original owning host has finished the paused submitting/reporting turn; a separate controller runtime or elapsed delay cannot establish host idleness.
- Goal feedback must keep intermediate and final deliveries independent. Temporarily restore only the original goal for requested bounded feedback, require the originating Agent's native re-pause and revision-fenced acknowledgement before waiting again, and preserve original request/members/accounting. Never consume final notification state on an intermediate acknowledgement or replay an uncertain restore/pause; retain workloads when control closes.

## Installation, upgrades and removal

- Preserve modified or foreign installation and marketplace content.
- Keep cached plugin skills as stable runtime-instruction entry points. Retained managed MCP connections must verify and follow their recorded installation across updates without cache scanning, profile movement or replay after uncertain acknowledgement.
- Interrupted install/cache replacement repair must validate its recorded snapshots, preserve backups/history and finish forward only; never infer operations by scanning caches or roll back a used schema.
- Offline plugin bundles carry no selected user profile. Preserve recorded state on plugin updates, reject downgrades, and verify explicit cache snapshots before replacement; never scan/delete host caches.
- Applied runtime updates restart an online daemon from the updated installation after active-job checks; new runtime entries replace older daemons under the startup lock with pinned-peer shutdown and migration fencing.
- Diagnostics, cache repair and native offline removal must not stop daemons implicitly. Online `ajr uninstall` stops idle selected/default daemons by default; active tasks require `--force`, shared stop semantics and exact-run/local-runner exit evidence before package removal. Always retain task data.
- Explicit upgrade stops must select the installed profile and revalidate the original peer before any legacy signal; never use process-name/group kills or PID alone.

## Testing and artifacts

- Add targeted tests only for meaningful behavior, correctness or regression risk. State-machine, recovery/delivery, process-tree, SQLite transaction and IPC-permission changes require behavioral coverage; reuse the existing Rust/fake-host infrastructure.
- Avoid redundant, trivial or implementation-coupled tests. Do not test documentation wording, section order or specific text unless documentation itself is a product/interface under test. Keep tests of actual CLI/MCP/configuration behavior and preserve required cases, fixtures and reference data.
- Resolve temporary test-workspace paths from Cargo's runtime environment rather than compiling checkout paths into cached test executables; include moved-checkout execution coverage when changing compiler-input restoration.
- Keep generated test state, endpoints, outputs, reports and logs in ignored repository-local `.tmp/` or `target/`. Do not commit temporary or historical test artifacts; never clean real user or unrelated application state as test cleanup.
- Document only concise results for the latest applicable version and material verification limits. Do not accumulate execution logs or historical test reports in documentation; past results remain in Git history.

For changes to packaging, release or online maintenance, also run `python3 scripts/test_release.py` and `node --test scripts/test_*.mjs`. Verify installed development packages in isolated profiles as described in [testing](docs/testing.md#installed-release-candidate-checks).

Before acceptance or final delivery, complete the documentation review below and run all gates from the repository root. The native build embeds the frontend. On a fresh checkout or after frontend dependency changes, run `npm ci --prefix web --ignore-scripts --no-audit --no-fund` first. For Web changes, also run `npm test --prefix web`.

```bash
npm run build --prefix web
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo build --release
```

## Documentation

- After code changes and before delivery, review `AGENTS.md`, `README.md`, `README.zh-CN.md`, `docs/TODO.md`, `docs/IMPLEMENTATION_STATUS.md` and other affected docs. Check functionality, APIs, configuration, dependencies, architecture, workflows and version-specific support claims against the code and verification evidence. Update only relevant documentation.
- Keep documentation concise, focused and logically structured with meaningful headings. Remove redundant explanations and filler while retaining evidence and operational limits.
- Keep each Markdown paragraph on one source line; do not hard-wrap prose at fixed widths. Preserve line breaks required by lists, tables, code blocks and other Markdown syntax. Use UTF-8.
- Keep documentation focused on this project; omit external-project comparison and local research narratives. Do not embed literal absolute filesystem paths, machine-specific directories or personal endpoints. Use repository-relative paths, environment variables or clearly explained placeholders; resolve required runtime paths from the current environment.
- Write reader-facing guides in task order. Present the quickest working installation before source builds; keep both READMEs focused on the project overview, supported capabilities and getting started, put detailed usage/maintenance in their guides, and give manual test steps explicit expected results. Keep historical evidence out of installation instructions.
- Keep the English and Chinese READMEs semantically aligned, including their bilingual introductions, language links, runnable commands and actual support boundaries.
- Keep `AGENTS.md` limited to durable instructions, without progress, implementation history or temporary plans. Do not embed commit/build hashes or other transient identifiers in it or either README; link to authoritative evidence instead.
- Use `docs/TODO.md` as the sole project backlog; keep each open item brief, state the next step and link detailed plans. Remove completed items and avoid a duplicate root TODO. Respect its explicit deferrals; a documentation/refactoring request does not authorize deferred features.
- Keep `docs/IMPLEMENTATION_STATUS.md` current for handoff and `docs/live-e2e.md` concise for live verification. Keep decisions and regression rationale in ADRs.
- Replace or delete obsolete guidance and evidence instead of appending corrections.
- Fix discovered defects and verify the repair. Add an incident or failed-run record to project documentation only when the user explicitly requests one.
- Maintain icon artwork in `assets/icons/agent-job-relay.vectorcraft` using VectorCraft; regenerate the canonical SVG/PNG and marketplace SVG from that saved source together. Follow `assets/icons/README.md`; do not edit exports independently.

## CI and publication

- Distribute through Agent plugins around one Rust/MCP core, targeting only ChatGPT Desktop/Codex and Claude Code. Independent OS installers/package repositories are out of scope; npm runtime delivery and a ChatGPT self-hosted marketplace are the distribution routes.
- Keep manual preparation distinct from automatic GitHub Actions CI. Require actual manual-event/source/run identity and a successful original Prepare Release run. Verify the declared minimum Rust separately from the pinned native gates. Automatic CI uses no publishing credentials and creates development-only packages. Manual preparation uses the repository token for source reads. Give npm publishing and GitHub finalization only their declared credentials.
- Keep compiler caches project-scoped and save them only from trusted main pushes. Every run executes its checks. Bind cross-job artifacts to the actual repository/run/commit, verify their complete byte inventories before extraction and reject conflicting uploads. Preserve older providers' original candidates and receipts.
- GitHub release operations must use an explicitly selected manual workflow or local maintainer command, never push/tag triggers. Use GitHub's repository token for Actions operations and keep local CLI sessions out of CI. Shared authentication adapters and project authorization belong in deployment tooling; GitHub App issuance is optional, not an onboarding requirement. Document credential scope, custody, expiry and rotation. Never claim that reusable credentials are permanent or adopt an announced deprecated authentication path.
- Publication must verify the successful original provider/run and immutable candidate before using credentials. An explicitly selected publication uses npm Trusted Publishing with job-scoped OIDC and publishes the sealed runtime tarball directly. Finalize GitHub only after the public runtime tarball and its channel match the sealed candidate. Preview and independent checking never mutate registry or Release state; recovery retains the original candidate and never replaces published assets.

## Published releases are immutable

- Keep in-development CHANGELOG entries under the single `## [Unreleased]` heading. Cargo.toml may temporarily advance the development version, but finalize the release version and replace the Unreleased entries with a dated version section only during formal release preparation; keep a single empty Unreleased heading above released versions.
- Keep CHANGELOG entries brief and focused on user impact. Summarize net changes from the previous release. Consolidate related work into its final behavior; omit intermediate fixes, reversals and repeated adjustments within the same development version. Reserve `Fixed` for problems present in the previous release, and preserve published stable sections.
- Keep one [CHANGELOG section per RC series](docs/release.md#release-candidate-notes). At formal preparation, use the newest `## x.y.z-rcN (YYYY-MM-DD)` heading, retain the first candidate's categories and append only each later delta after `---` under `### rcN` with `####` categories. On stable promotion, fold the series and any pending changes into one categorized section and review the net changes.
- **Never rewrite published stable sections, tagged notes, published dates, candidates or receipts. Never reuse a published version or move new changes into it.** The rolling RC section in the current checkout changes only when preparing a new version. Verify older RCs at their original tag and run.
- Before choosing or finalizing a release version, check Git tags, registry versions, the actual GitHub Release publication state and publication receipts. Local manifests, handoff documents and the overall workflow conclusion are not sufficient evidence that a version is unpublished.
- Derive release versions from `Cargo.toml`. Before preparing a new formal release candidate, run `python3 scripts/finalize_release.py --version <unused-x.y.z>` (or add `--pre-release` to auto-increment `x.y.z-rcN`) to synchronize the intended Cargo/npm/plugin versions. Let it run the delivery gates before finalizing CHANGELOG (`## <version> (YYYY-MM-DD)`); review and commit the result before manual preparation. Candidate reuse, publication retries and read-only verification must retain the original notes and candidate instead of re-finalizing. See [release preparation](docs/release.md#prepare-and-review).
- Publication of any artifact freezes that version, even if another package, later verification, synchronization, installation check or parent workflow fails. Diagnose or rerun verification against the original published candidate; never republish, rebuild or relabel it as a recovery step.
- Do not empty Unreleased, merge its entries into an existing release, or change a historical date merely to satisfy release preflight. A refusal means formal preparation must select an unused version and synchronize the intended new release; it is not permission to alter published history.
- If local documentation contradicts actual publication evidence, correct the current status and release handoff, use the original published tag to restore missing content without recreating superseded RC headings, and keep subsequent changes Unreleased. Preserve relevant verification failures without claiming that publication was undone.

## Git and operating boundaries

- Follow Conventional Commits: `<type>[optional scope]: <description>`, using appropriate types such as `feat`, `fix`, `docs`, `refactor`, `test` and `chore`. Write concise, descriptive subjects and any bodies in English.
- Commit each verifiable increment locally. Check `git status` and `git diff --check`, stage specific paths, and keep generated artifacts, private logs, databases and secrets out of Git.
- Keep temporary working branches local. Authorized pushes target main unless the user explicitly authorizes another remote branch; a general request to push completed work does not authorize pushing temporary branches. Follow main's effective protection rules and configured user exceptions. If a remote PR branch is still required, explain the requirement and obtain authorization before creating/pushing it; do not weaken protection or manufacture successful checks. Do not remove existing remote branches without authorization.
- Do not modify real user configuration/services or rewrite history. Release preparation is authorized; pushing, publishing and submission still require final user confirmation. Explicitly requested Windows VM toolchain installation is allowed for verification. Keep unrelated application state untouched; external reference repositories are read-only.
