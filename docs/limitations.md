# Current limitations

[Documentation index](README.md) · [Features & support](features.md) · [Security](security.md) · [Live verification](live-e2e.md)

## Local AI delegation (development)

Use a trusted committed Git root. Model catalogs can contain aliases or cached entries. Effort, usage, cost and model receipts depend on each tool. Claude discovery requires an optional SDK. Tools may require authentication or interactive approval and can fail in unattended mode. Review paths and Git permissions are audited after execution. CLI termination cannot prove that a provider stopped inference. Running a CLI as a target does not extend its host wake capabilities. See [delegation](ai-delegation.md) and [live verification](live-e2e.md#local-ai-delegation).

## Doc and skill improvements

[Local summaries](insights.md) cover a bounded number of recent turns and may contain sensitive excerpts. Review the materials before sending them. File checks cannot undo a tool's writes, including partial changes after a failed direct edit. Use trusted tools and inspect affected files before retrying. The Web merge preview supports text patches up to 512 KiB.

## Platforms and hosts

- **Published runtimes:** Linux x86_64 (glibc ≥ 2.34) and Windows x86_64. macOS ARM64 is experimental (development builds only; task continuation user-verified on 0.1.28, but installation, containment of escaped descendants, and notarization remain unverified). Intel macOS and other ARM platforms are unsupported.
- **Windows startup & binding:** Native detached startup requires Job Object breakaway; when blocked by a host cleanup job, Relay falls back to local same-user CIM bootstrap, which local policy or restricted tokens can block (use the reported external-terminal fallback). ChatGPT Desktop continuation is verified under Full access; restricted-mode single-command authorization remains unverified.
- **ChatGPT Desktop continuation:** Uses an opt-in, private, experimental host interface. Host acknowledgement (`accepted_by_host`) does not prove the model actually resumed; no adapter automatically records `confirmed_resumed`. Joint Codex + Desktop update/restart continuation is verified in simulated Linux fixtures, while live installed Desktop and Windows joint-update acceptance, completion while Desktop is closed, real multi-day renewal, and receiver deduplication remain open.
- **Codex CLI & Claude Code:** Inbox-only (no automatic continuation). Claude Code lacks real account-backed loader testing.
- **Codex session manager (experimental):** Linux checks covered free and writer-held Goal recovery plus first-turn image queuing with simulated quota resets and Desktop tools. Production quota resets, installed Desktop owner routing, Windows, and macOS remain unqualified.

## Caller identity, Goal waiting, and delivery

- **Cooperative identity:** Caller/session identities come from the trusted local host terminal or tool hook—they are not cryptographic host attestation. Cloud chats without a local terminal cannot bind.
- **At-least-once delivery:** After a lost acknowledgement an ordinary notification can wait for a matching chat record, an idle turn or expiry. Hosts without history access and records outside the [bounded lookup](adr/0006-notification-recovery.md#ordinary-notifications-during-an-active-turn) can still produce duplicates. Host-side deduplication remains unverified. Rebinding stops future claims only.
- **Goal waiting:** Consent assertions and native pause confirmation are cooperative; host Goal RPCs lack generation/CAS and use second-resolution timestamps, leaving narrow same-second replacement and write/send races. Direct MCP form UI, full real-model multi-round acceptance, real-Desktop intermediate re-pause, live installed Desktop joint update/restart continuation, and Windows Goal/controller behavior remain unqualified. See [Goal waiting](goal-waiting.md).

## Execution, containment, and queues

- **Not a sandbox:** Workloads run with your normal OS user permissions and no CPU/memory quotas, interactive PTY/stdin, cron schedules, or artifact transfer service.
- **Conservative non-replay:** Each job has `attempt=1`; ambiguous launches become `orphaned` and are never replayed. Machine reboots stop OS processes without resuming them.
- **Process cleanup:** Windows uses runner-owned Job Objects; Linux cleans process groups plus adopted descendants of a *live* runner via parent-verified pidfds. Abrupt runner `SIGKILL` or power loss prevents Rust cleanup and can leave escaped descendants.
- **Queue limits & DAG workflows** — Relay 0.5.0+ supports [per-type and per-target limits](usage.md#execution-slots-and-fifo-queue) totaling up to 64 parallel and 256 extra waiting slots per profile. Scheduling and expiry require a running daemon. There are no task priorities; DAG workflows support up to 16 steps per atomic batch, 16 dependencies per job (`all`/`any` joins), and depth 16 with static admission-time commands (no dynamic stdout-to-command templating).

## Logs, search, monitoring, and storage

- **Bounded logs:** Native runs keep a 16-MiB prefix plus four 1-MiB recent segments per stream (up to 1 MiB pending in memory can be lost on abrupt runner death; evicted middle output cannot be recovered). Old runs and remote copies retain prefix/tail limits. Text reads/exports use lossy UTF-8.
- **Search:** `search` cursor-scans hot and archived records (no full-text index; not a frozen snapshot across pages). `search-logs` searches retained byte ranges only.
- **Monitoring:** Rules evaluate literal output, silence, elapsed time, structured `AJR_PROGRESS` frames (up to 8 sources, 256 events, 128 alerts/job), or native remote alerts—no semantic model judgement or arbitrary callbacks. Silence alone does not prove a hang.
- **Disk & backups:** Maintenance runs only while the daemon is active and archives history indefinitely (no destructive auto-purge). Disk-pressure thresholds sample rather than reserve space. Local backups live on the same disk—copy them elsewhere for disk-loss protection. Physical power-loss, volume-exhaustion, and multi-day soak tests remain open.

## Installation, updates, and remote tasks

- **Updates & Windows locks:** Active Linux runners survive compatible online updates, whereas native offline replacement, Windows package replacement, and incompatible schema migrations require active jobs to finish first. Windows self-update/self-removal with loaded images and actual Desktop refresh remain unqualified. Multi-file setup/uninstall operations are not cross-file atomic.
- **Remote execution & CI:** Reference remote execution needs the native binary and a private profile on the remote host; custom scheduler adapters require separate implementation. Transport loss never proves remote exit, and GitHub Actions observation is strictly read-only for one pinned attempt (up to 20 jobs, no log stream or cancellation).
