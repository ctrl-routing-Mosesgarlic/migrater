# 0010. Make inspection, dispatch and recovery decisions explicit

Accepted on 2026-12-18. Applies to R1, R8, C1, C3, D1–D5, D7, D9, D15, D17 and M10.

## Inspection and writes

[SQLite's WAL documentation](https://www.sqlite.org/wal.html#read_only_databases) describes the shared-memory and log files involved in a read-only open. A reproduced read created both sidecars. D1 therefore covers the directory as well as database bytes. A missing target has an empty snapshot. Refuse live WAL files, possible recovery journals, or uncertain consistency before SQLite opens the target. Report a refused plan (3). Never assert immutability on a live database. A clean header check alone cannot prevent a race with a concurrent writer. Production inspection requires a proven stable read path or refusal. Test the directory and file contents before and after.

Locking, history, inventory, journal and DDL share one session. Check the plan again under the lock. A second connection observes results in tests. D7 requires an explicit transaction for an atomic batch. Operations forbidden in a transaction must use the D9 journal individually. An unpaired intent or ambiguous result blocks ordinary writes, including a no-op apply, until inspection and explicit recovery (5). Retry only a bounded lock wait, a proven safe read or a busy SQLite commit on the original transaction. Acknowledged success is terminal. No observer may repeat a unit of work.

[SQLite foreign-key enforcement](https://www.sqlite.org/pragma.html#pragma_foreign_keys) cannot be toggled inside a transaction. The negative control loses a child row despite a clean integrity check. Disable enforcement and read it back before the rebuild transaction, preserve the sequence high-water mark, check integrity and commit or roll back. Restore and verify enforcement before reuse. Discard the session on restoration failure. Assert surviving data independently.

For destructive writes require invocation confirmation, a connection opt-in and a validated nonproduction environment. Missing means production, invalid means configuration error. Apply this to mutating recovery, baseline, rollback, refresh and fresh. A fresh reset requires exact ownership and reverse dependency order. A name prefix conveys no ownership.

## Identity and dispatch

- Resolve flags, environment, file and defaults in descending priority. Resolve paths against the selected configuration directory, validate the target once and share the immutable result across entry points. Use verified TLS for remote targets by default.
- Use `init --format` for authoring and `--output` for reporting. A launcher refuses any inherited depth. The [runner](../../contracts/runner-protocol.v1.md) accepts exactly depth 1 with protocol 1. A child cannot launch another child.
- Decode UTF-8 and remove one leading BOM before parsing. Convert CRLF to LF only during SQL canonicalization. Preserve lone CR, whitespace and embedded BOMs.
- A pair of empty operation lists is a draft. Reserve and validate its identity, warn, skip execution and reject runnable dependencies on it. A runnable definition needs a nonempty up and exactly one of a nonempty inverse or a nonblank irreversible reason.

## Lease evidence

MongoDB takeover matches the project and compares expiry to server time through [a query expression](https://www.mongodb.com/docs/manual/reference/operator/query/expr/) using [the aggregation clock](https://www.mongodb.com/docs/manual/reference/aggregation-variables/). Atomically increment the fencing token on takeover. Renew and release only for the matching owner and token. On lease loss stop, inspect and reconcile before proceeding. A token alone cannot fence DDL already in flight. The [predicate](../../contracts/mongodb-takeover.v1.json) is checked structurally. Item 21 requires real-server contention, expiry, stale-owner and recovery tests.
