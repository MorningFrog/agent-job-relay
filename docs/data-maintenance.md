# Automatic data maintenance

[Documentation index](README.md) · [Command reference](commands.md) · [Updating](updating.md)

Examples below use `ajr` (the online ChatGPT/Codex profile). Substitute your native offline launcher as appropriate, keeping the original profile.

## Schema upgrades

Current source uses SQLite schema **v20** (0.6.0 and 0.7.0 use v19, 0.5.0 uses v18, 0.1.34–0.4.1 use v17, 0.1.30–0.1.33 use v16, 0.1.29 uses v15, 0.1.20–0.1.28 use v14, 0.1.17–0.1.19 use v12, 0.1.12–0.1.16 use v11, 0.1.11 uses v9). Always let active jobs finish before a schema upgrade. Migration refuses active old daemons or running jobs, older binaries refuse newer schemas, and used databases are never downgraded.

## Automatic archival and rolling backups

While the daemon runs, maintenance checks once per minute with no external cron or system service required:

- **Automatic archival:** Archives eligible completed jobs older than **30 days**, or earlier when hot history exceeds **1,000 jobs** or hot logs exceed **256 MiB** (in batches of up to 32 jobs). Active jobs, unresolved deliveries, and unexpired dead letters are always protected. Archived relational records become compressed snapshots and logs become verified `.gz` files; `status`, `list`, `logs`, `events`, `search`, and `deliveries` transparently include archived data without losing IDs, cursors, or idempotency keys. Archival preserves history indefinitely—there is no destructive auto-purge.
- **Hot-history quotas:** The hot submission guard is 10,000 hot jobs (archived jobs do not count against it) and 1,000 live unexpired session registrations.
- **Recent log segments:** Native runs keep a 16-MiB prefix plus four checksummed 1-MiB recent segments per stream, compressed to `.recent.gz` on archival with absolute byte offsets and gap markers preserved.
- **Rolling backups:** Creates a verified local SQLite + log backup under `<state>/backups/` on the first pass with jobs, then every **24 hours**, keeping the latest **3** verified backups. Because backups live on the same disk, copy completed backups elsewhere for off-disk protection.

## Inspect capacity and change policy

```bash
ajr data status
ajr data policy
ajr data policy --hot-jobs 500 --hot-log-mib 128 --apply
ajr data maintain          # Preview eligible archival work
ajr data maintain --apply  # Run an immediate maintenance batch and due backup
```

Policy edits preview by default until `--apply` is passed. Available options: `--hot-jobs`, `--archive-after-days`, `--hot-log-mib`, `--backup-hours`, `--backup-keep`, `--disk-warn-mib`, and `--disk-stop-new-jobs-mib`.

## Disk pressure and backup health

By default, Relay warns when profile-volume free space drops below **512 MiB** and refuses new job submissions below **64 MiB**:

```bash
ajr data policy --disk-warn-mib 1024 --disk-stop-new-jobs-mib 128 --apply
```

Set a threshold to `0` to disable it (a nonzero warning threshold must be ≥ the refusal threshold).

- Admission samples actual free space inside the admission transaction after idempotency lookup, so unchanged-key retries, active jobs, stops, and terminal persistence continue working even when new admissions are blocked.
- `data status`, `doctor`, admission receipts, and the Web UI expose disk pressure, sample time, backup freshness, and maintenance errors. Capacity is sampled rather than reserved, and workloads may write to other volumes.

## Back up and restore

Create an immediate verified snapshot:

```bash
ajr data backup
```

Each backup contains an online SQLite snapshot, bounded stdout/stderr log files (prefixes plus locked recent-ring snapshots), and a SHA-256 manifest. External workload files, inherited environment variables, host configs, lock files, and raw inbox receipt files are excluded. Keep backups private because commands and logs may contain secrets.

Restore into a **new, non-existent** state directory (whose parent exists):

```bash
ajr data restore --from "<absolute-backup-dir>" --to "<absolute-new-state-dir>"
ajr --state-dir "<absolute-new-state-dir>" data check
```

Expected: checksums, manifest inventory, schema, and SQLite integrity/foreign keys are verified before publishing the new profile. Existing profiles are never overwritten. Restoring marks any previously unfinished jobs as `orphaned`, invalidates sessions and Goal consent, fences outstanding delivery claims and Goal controls, and never replays commands or resends accepted notifications. [Doc and skill improvements](insights.md) retains saved suggestions and rules. Restore stops unfinished analysis and edit requests and excludes previously queued summaries from automatic AI submission.

## Interrupted operations and integrity checks

Archive transactions verify compressed copies before unlinking raw logs; interrupted unlinks finish on the next pass. Backup staging writes the SHA-256 manifest last—unsealed staging is rebuilt on restart, and unknown or modified files stop automatic recovery or rotation without deleting foreign content.

`doctor` performs lightweight health checks; run `ajr data check` for explicit SQLite integrity and foreign-key verification.
