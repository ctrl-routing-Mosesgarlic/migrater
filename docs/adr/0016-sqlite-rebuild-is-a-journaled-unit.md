# 0016. A SQLite table rebuild runs as one journaled unit

Status: accepted. Date: 2026-12-18. Rules: D5, D9, R4.

## Context

D5 requires `PRAGMA foreign_keys = OFF` before `BEGIN`, because SQLite silently ignores the pragma inside a transaction and the drop of the old table then deletes `ON DELETE CASCADE` children. A migration batch on SQLite otherwise runs in one `BEGIN IMMEDIATE` transaction (§8), inside which the pragma cannot change.

## Options

- Toggle foreign keys for every SQLite transaction: changes the semantics of every data migration (cascades stop firing).
- Rename the old table with `legacy_alter_table` and drop it inside the batch: relies on unverified rename behaviour.
- Run the rebuild as its own unit outside the batch transaction.

## Decision

Operations that need a rebuild (`change_column`, `add_primary_key`, `add_foreign_key`, `add_check`, `drop_constraint`, and an `add_column` that `ALTER TABLE` cannot express) report `Capability::OutsideTransaction`. Their migration is journaled (D9). The rebuild itself is one statement unit: foreign keys off and read back, `legacy_alter_table` on, `BEGIN IMMEDIATE`, the twelve steps, `foreign_key_check`, `COMMIT` (or `ROLLBACK`), then both pragmas restored and read back. The `sqlite_sequence` high-water mark is restored. A `transaction = "required"` migration containing such an operation is refused before any write.

## Consequences

A rebuild is atomic on its own; a migration mixing a rebuild with other operations is journaled statement by statement and recoverable with `recover`. `unique` keys are created as unique indexes, which `ALTER TABLE` can add inside the batch.
