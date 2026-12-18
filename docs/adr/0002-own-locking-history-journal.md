# 0002. Own locking, history and journal; SQLx for connections only

Status: accepted. Date: 2026-12-18. Rules: D2, D3, D8, D9.

## Context

SQLx 0.9.1's migrator takes no lock on SQLite, leaves its PostgreSQL advisory lock held after a failed run, and blocks waiters (guide §2 item 4, read in `sqlx-core-0.9.1/src/migrate/migrator.rs`). It records no step-level journal, so a non-transactional failure leaves no trace.

## Decision

Migrater owns `_migrater_history`, `_migrater_journal`, `_migrater_objects`, `_migrater_seeds` and `_migrater_lock`, created by internal migrations from `contracts/history/<backend>/`. Locks are a SQLite lease, a polled PostgreSQL advisory lock, a polled MySQL `GET_LOCK` and a MongoDB lease. SQLx is used for connections and queries only; `sqlx::migrate` is never called.

## Consequences

Every backend implements the same store traits (`HistoryStore`, `JournalStore`, `SchemaInspector`) on the run's one session. The bookkeeping SQL is a contract with a tested `.down.sql`.

## Sources

- https://docs.rs/crate/sqlx-core/0.9.1/source/src/migrate/migrator.rs (2026-12-18)
