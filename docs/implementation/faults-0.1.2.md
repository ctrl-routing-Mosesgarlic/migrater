# Faults found in 0.1.2

Part of the [ledger](ledger.md). M17 to M19 were reported by the school system on 2026-12-27, from MySQL 8.0.46 and 8.4.

| # | State | What it does now |
|---|---|---|
| M17, `migrate` before `baseline` | fixed | `baseline` no longer counts a first statement that failed. A step that may have left partial work still blocks, now with exit 5, the step's name and `recover` as the way out. Tests: `services::*::a_failed_first_migrate_does_not_block_a_baseline`, `a_half_finished_step_still_blocks_a_baseline` |
| M18, `migrate:status` says only "failed" | open | |
| M19, `preserve_order` in the user's program | open | |

Each was repeated with the released 0.1.2 before it was changed. Where each fault was:

- M17: MySQL, and PostgreSQL and SQLite when the migration has `transaction = "disabled"`. In a transaction the journal goes with the rollback, so nothing is left there. On MongoDB creating a collection that exists succeeds, but another first statement that fails has the same effect.
- M18: all four databases.
- M19: every program that uses the library, whatever the database. `toml` had the same option, for the same kind of side effect.
