# 0024. `migrate:fresh` never leaves history and tables disagreeing

Status: accepted. Date: 2026-12-26. Rules: D1, D3, D17, D20. Extends ADR 0018.

## Context

The first project to use 0.1.0 lost its history to `migrate:fresh`. Its objects came from raw SQL and lived in schemas of their own. The check for unmanaged objects looks only at the connection's schema, so it saw nothing to refuse. The reset then committed on its own, and the first migration failed because its schema was still there. History was empty, every table remained, and no command could repair it. MySQL did the same with a stored procedure.

A fresh stopped between two drops on MySQL or MongoDB could also be recorded as "not started", which left the history listing tables that were gone.

## Decision

1. **Refuse first.** Before any write, and in a dry run, Migrater looks for objects that raw SQL creates with a plain `CREATE`, that exist now, and that the reset will not drop. If there are any, it refuses with exit 3 and names them. SQL that can run twice (`IF NOT EXISTS`, `OR REPLACE`, or after a `DROP` that names the object) is not refused.
2. **One transaction where possible.** On PostgreSQL, as on SQLite, the reset and the migrations after it share one transaction, up to the first migration that must run outside one. If any fails, tables, rows and history are as they were. Between two migrations Migrater checks deferred constraints and ends `SET LOCAL`, as a `COMMIT` would.
3. **Only forward once something is dropped.** On MySQL and MongoDB a drop cannot be undone. An interrupted reset blocks every write (exit 5). `recover --resume --confirm` drops the rest and empties the history. `--mark-rolled-back` works only if nothing was dropped, and `--mark-applied` only if nothing is left.
4. **SQLite after a kill.** A killed process leaves SQLite's rollback journal behind. Commands that only read still refuse it (D1). Commands that write let SQLite undo it first.

`migrate` on PostgreSQL still uses one transaction for each migration.

## Limits

- The check reads SQL text. It does not see objects made inside a `DO` block, by a function or by native code. On PostgreSQL the shared transaction covers those. On MySQL the replay then stops at that migration, and the object remains.
- MySQL does not show other accounts to an ordinary account, so a `CREATE USER` that would fail is not found.

## Consequences

- A fresh of a very large PostgreSQL project holds its locks until the end.
- An interrupted reset that 0.1.0 let through with `--mark-rolled-back` is now refused when something was dropped, and `--resume` is the way out. 0.1.0 had no way to finish it.
