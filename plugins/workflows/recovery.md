## Diagnose notifications & maintain Relay

1. Check `job_inspect` (`notifications.recovery.plan`), `job_deliveries`, and `job_delivery_attempts` (job completion, host ACK, and confirmed Agent execution are separate facts).
2. For pending Goals follow `instructions goal`. For ordinary Desktop recovery preview `connect --recover` (or `job_recover_session` with fresh binding) and apply (`--apply` / `apply=true`) only when requested. Retry one dead-letter/retrying delivery with `job_retry_delivery`—never rerun a workload to fix a notification.
3. Check `job_doctor` from the host for live MCP connectivity. Before updates check `codex --version` (< 0.180.0 requires `codex update` first). Preview updates with `ajr update --dry-run` (or `plugin install --from <bundle>` for offline installs) and apply explicitly while preserving active jobs and profile data.
