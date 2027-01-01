# Contributing

Pull requests and reproducible host test reports are welcome. **Claude Code especially needs community help:** the maintainer has no Claude account, so its plugin remains an inbox-only scaffold.

## Before you start

Read [AGENTS.md](AGENTS.md), [PROJECT_SPEC.md](PROJECT_SPEC.md), [Architecture](docs/architecture.md), and [Implementation status](docs/IMPLEMENTATION_STATUS.md). Use [docs/TODO.md](docs/TODO.md) as the sole project backlog.

- Keep one Rust package and executable: CLI parsing/dispatch in `src/cli/`, shared runtime logic in library modules, and OS-specific code in `src/platform/`. Unsupported operations must fail explicitly.
- Preserve exact caller/session/profile ownership and independent job/delivery lifetimes. Never treat host acceptance (`accepted_by_host`) as confirmed Agent resumption.
- Add focused behavioral tests for state machines, recovery, SQLite transactions, process trees, and IPC permissions. Avoid trivial tests or README-wording assertions.
- Keep generated test state, reports, and logs in ignored `.tmp/` or `target/`. Never modify real user settings or services during testing.
- Update affected docs when behavior changes: keep `README.md` and `README.zh-CN.md` aligned, keep each Markdown paragraph on one source line, and record only current applicable evidence.

## Local verification

Run these gates from the repository root before submitting code changes:

```bash
npm ci --prefix web --ignore-scripts --no-audit --no-fund
npm test --prefix web
npm run build --prefix web
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo build --release --locked
```

For host-plugin changes, also run the applicable account-free checks in [host plugins](docs/host-plugins.md). [GitHub Actions CI](docs/ci.md) runs minimum Rust 1.89 compilation, Linux/Windows native and installed-package checks, and macOS ARM64 compilation on PRs and pushes to `main`.

## Reporting community host verification

When reporting host testing, keep these observations distinct:

| Area | What to report |
|---|---|
| Environment | OS/architecture, exact host/SDK/core version, V1 vs. V2, local vs. container |
| Loader | Actual manifest/plugin discovery, namespace, and MCP tool discovery (separate from local stdio checks) |
| Caller routing | How the real caller ID was obtained; confirm two sessions keep independent targets |
| Execution | Harmless command outcome, logs/events, and retained Job/Run ID (no secrets) |
| Notification | Inbox recording vs. host admission, retry/deduplication behavior, and target correlation |
| Continuation | Whether a real provider or simulated model continued in the same session without another user prompt |
| Lifecycle | Host restart/rebind results; command replay or implicit profile switching is a failure |

For Claude Code, verify `--plugin-dir`, manifest validation, real `${CLAUDE_SESSION_ID}` substitution, MCP submission, and inbox inspection before proposing wake support. Keep `can_resume=false` until a documented public wake mechanism is verified with a real account.

Use disposable `.tmp/` state, clean up only your test processes, and share sanitized summaries plus the reproducing script—never raw transcripts, socket paths, session keys, credentials, or databases.

## Commits & pull requests

Use concise English [Conventional Commits](https://www.conventionalcommits.org/) (`feat`, `fix`, `docs`, `refactor`, `test`, `chore`) describing the concrete change, verification run, and known limits. Keep temporary branches local unless authorized. Do not add automatic push/tag publishing, release credentials, independent OS installers, or official directory submissions.

## Maintainer releases

Put new user-facing changes under `## [Unreleased]` in `CHANGELOG.md`. During an RC series, describe only changes since the last candidate. The finalizer maintains [one section for the series](docs/release.md#release-candidate-notes).

Only maintainers authorize publication through the manual **Release All** workflow on `main` (which defaults to dry-run). Before preparing a new release, run `python3 scripts/finalize_release.py --version <unused-x.y.z>` (add `--pre-release` to auto-increment `x.y.z-rcN`) to synchronize versions/pins, pass all local gates, and finalize `CHANGELOG.md`, then review and commit the result. See the [maintainer release guide](docs/release.md) and [script index](scripts/README.md).
