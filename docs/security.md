# Security and data ownership

[Documentation index](README.md) · [Limitations](limitations.md) · [Data maintenance](data-maintenance.md)

AgentJobRelay follows a **trusted single-local-user** model. Commands execute with your OS user permissions—it is not a command sandbox, privilege broker, or multi-user service. There is no telemetry, public TCP execution API, or automatic host discovery.

## Local AI tools

Only authorize work for trusted programs, accounts, plugins and repositories. CLI discovery runs installed programs and may query provider metadata. Inference can send prompts, files or other project context to external services. The trusted originating caller attests the user's permission. Environment filtering and a nested-delegation guard reduce accidental disclosure or recursion. They cannot constrain arbitrary software with the user's OS permissions. Git checks and separate worktrees do not enforce a security boundary. Review every diff before committing. The selected profile and CLI histories may retain prompts, output and session IDs. See [AI delegation](ai-delegation.md) for data and account limits.

Codex Full access and Antigravity Turbo remove sandbox protection and bypass normal approval prompts. Use only in trusted, externally isolated environments. A saved selection alone cannot authorize either permission. The trusted caller must explicitly attest the selected permission for each task. Git path lists and worktrees do not contain these commands. The input and retained answer are private task data accessible through local inspection and the authenticated panel.

## State, permissions, and private data

- **Filesystem & IPC:** Linux requires owner-only directories (`0700`), `0600` Unix sockets, `umask 077`, peer UID verification, and `O_NOFOLLOW`/`O_CLOEXEC` (symlinks for databases, configs, and receipts are rejected). Windows enforces owner-only SID/DACL permissions, rejects reparse points/junctions, and verifies peer token SIDs and process creation times. Keep state directories on a local filesystem outside shared or untrusted trees.
- **Secrets & untrusted output:** Avoid placing secrets in command arguments or logs (logs are not secret-masked). Explicit `env` overrides are stored privately in SQLite and omitted from status output; full inherited environments are not persisted. Keep state directories, backups, and setup backups private. Workload output, progress frames, and remote evidence are strictly untrusted data and are never interpreted as instructions or sent into ChatGPT Desktop notification prompts.
- **Resource bounds:** up to 64 parallel and 256 extra waiting slots per profile in development builds ([defaults and configuration](usage.md#execution-slots-and-fifo-queue)), 10,000 hot jobs, 1,000 live unexpired session registrations, 16 targets/job, 256 args, 64 env overrides, 64-KiB spec cap, 16-MiB log prefix plus 4×1-MiB checksummed recent segments per native stream, and bounded IPC/HTTP/SSE frames.

## Local Web UI security

- Binds strictly to `127.0.0.1` on an ephemeral port (`AJR_WEB_UI=off` disables it at startup).
- Generates an unpredictable per-daemon bearer token returned only via private IPC `ui_info` (omitted from `doctor` and MCP health). Browser bootstrap moves the token from the URL fragment into origin-scoped session storage and strips the fragment—no token in HTTP paths, cookies, or `Referer`.
- Enforces `Host`/`Origin` validation, no CORS, restrictive CSP, escaped text rendering, and a fixed inspection/rule/stop/session API with no filesystem browsing or arbitrary command execution. Treat `ui` access URLs as local credentials.

## Caller identity, Goal control, and Windows bootstrap

- After an uncertain ordinary same-chat delivery, Relay can read [bounded recent items](protocol.md) from the verified Desktop chat. Unrelated output can enter memory during the check. Only matched thread, turn, item, event and delivery identifiers enter the receipt audit. Relay discards the snapshot and never follows instructions in it.
- **Caller binding & Desktop restart verification:** Shared MCP servers never infer chat identity from their own process environment; callers bind explicitly from their initiating terminal or tool hook. Identity remains cooperative (trusted same-user declaration, not cryptographic attestation). When an opted-in, non-invalidated ChatGPT Desktop socket goes stale or disappears after a Desktop restart, Relay searches only Desktop's owner-only (`0700` on Unix) per-user socket layout (ignoring symlinks, foreign owners, and `*.sock.mcp` siblings), verifies peer ownership and exact original `thread.id` via `read_thread`, and fails closed on ambiguous live hosts, wrong threads, explicit invalidation, manual bindings, or non-Desktop socket paths.
- **Goal control:** Pause consent requires an explicit user answer (plugin text never grants consent). The controller pins the canonical Desktop-selected executable and profile, allows only bounded Goal reads and status-only updates with plugins disabled, and never loads threads, invokes models, or recreates deleted Goals. On Unix, an in-place updated executable at the original canonical path must still be owned by the user or root and not world-writable.
- **Windows daemon bootstrap:** When a host cleanup Job Object blocks direct detached daemon creation, the daemon-only local CIM helper mutually authenticates both process instances, images, SIDs, integrity levels, privilege inventories, and private pipe ACLs, rejects restricted/AppContainer/low-integrity tokens, and transfers environment variables only in memory—with no service, scheduled task, or elevation. See [ADR 0012](adr/0012-windows-on-demand-bootstrap.md).

## Installation, updates, backups, and remote tasks

- **Ownership checks:** Setup, update, cache refresh, and uninstall touch only owned unchanged entries/files, retain backups, and refuse modified, foreign, or symlinked targets without scanning or deleting unrelated caches. Uninstall never purges task history.
- **Distribution & releases:** Published npm packages run no lifecycle install scripts and verify native platform/glibc/SHA-256 metadata before launch (hashes check integrity, not publisher authenticity—verify registry and provenance). Manual GitHub Actions releases isolate CI from credentials, use job-scoped OIDC Trusted Publishing for npm, and verify public tarballs before finalizing GitHub Releases.
- **Backups & restore:** Archive/backup SHA-256 manifests verify integrity (not confidentiality). Restore requires a brand-new profile, marks unfinished jobs `orphaned`, invalidates sessions/consent, excludes remote provisioning UUIDs, and never replays execution.
- **Remote tasks:** `target_id` is an identity pin, not a credential; authentication stays in SSH or `gh`. Workload args/cwd/env travel on bounded stdin and are never interpolated into SSH commands. Remote alerts cannot grant local stop authority or expand Goal consent.
