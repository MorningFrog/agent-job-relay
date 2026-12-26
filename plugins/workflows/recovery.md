## Diagnose before changing anything

1. Read `job_inspect` and its recovery plan. Use `job_deliveries` for notification state and `job_delivery_attempts` for one delivery. A job outcome, host acceptance and confirmed Agent execution are separate facts.
2. For a pending Goal follow `instructions goal` on the original wait. For ordinary Desktop recovery preview `connect --recover` in the original chat, or call `job_recover_session` with its fresh ordinary binding. Follow next_cursor with after.
3. Only when requested, repeat the reviewed page with `--apply` or apply=true. Recovery preserves original delivery IDs, expiry and attempts. It excludes accepted events, expired events and live claims. Opted-in renewal requires the original endpoint or a verified Desktop restart proving the same thread.
4. For an explicit retry of one diagnosed retrying or dead-letter delivery, use `job_retry_delivery`. This renews the delivery TTL. Never rerun a workload to repair a notification.

## Check or update Relay

Use `job_doctor` from the host to verify connectivity. Launcher `doctor --check-mcp` tests local stdio only. Keep the selected daemon and profile in place.

Before requested updates check `codex --version`. Below 0.180.0, tell the user to update Codex with `codex update`, verify the version and only then retry Relay. For online updates preview `ajr update --dry-run` and apply with `ajr update`. For managed offline bundles preview `plugin install --from <bundle>` with the recorded launcher and use --apply to write. Preserve active jobs and the profile. Never guess cache paths, force an active daemon replacement or replay an uncertain MCP mutation.
