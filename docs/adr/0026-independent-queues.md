# ADR 0026 — Independent execution queues

## Decision

This supersedes the shared eight-slot queue in [ADR 0023](0023-bounded-execution-queue.md). An idle server or external observation can occupy a slot for hours. Limit local commands, declared background servers, AI delegations, GitHub observations and each remote target independently. Keep a total limit for all remote observers. See [defaults](../usage.md#execution-slots-and-fifo-queue).

Assign the scope once on admission. Under an immediate transaction, count running and launching jobs plus observers awaiting reconnection. Reserve by original job sequence within each scope. A full remote target cannot reserve aggregate capacity for blocked work. When several remote targets can run, the oldest eligible job wins. Admission with waiting disabled respects earlier eligible work.

Store settings in the profile database. An edit must match the saved revision. Count only the aggregate remote limits toward the configuration maximum of 64 parallel and 256 extra waiting slots. For each group reserve the greater of actual occupancy and proposed parallelism, and separately the greater of unfinished work and proposed total capacity. Reject reallocations above 64 parallel or 320 unfinished. Reductions preserve accepted jobs and their deadlines.

GitHub observers share a token bucket per profile and normalized host. Status checks have priority over optional detail. Rate limits suspend the whole host. Network loss retains observer ownership and never authorizes replay of the command.

## Regression boundaries

Verify independent saturation, concurrent claims, skipped targets, reclaimed slots, stale edits, reductions and reallocation, default migration, backup restore and shared request pacing. Preserve the original queue deadline, cancellation, idempotency, Goal and non-replay rules. See [testing](../testing.md).
