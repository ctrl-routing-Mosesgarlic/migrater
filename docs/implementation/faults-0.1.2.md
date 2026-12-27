# Faults found in 0.1.2

Fixed in 0.1.3. Part of the [ledger](ledger.md). M17 to M19 were reported by the school system on 2026-12-27, from MySQL 8.0.46 and 8.4.

| # | State | What it does now |
|---|---|---|
| M17, `migrate` before `baseline` | fixed | `baseline` no longer counts a first statement that failed. A step that may have left partial work still blocks, now with exit 5, the step's name and `recover` as the way out. Tests: `services::*::a_failed_first_migrate_does_not_block_a_baseline`, `a_half_finished_step_still_blocks_a_baseline` |
| M18, `migrate:status` says only "failed" | fixed | `migrate:status` and `recover` name the statement and how many before it are kept, also in JSON (`statement`, `kept`) and from a project's own runner. The library has `Database::status_with_steps`. ADR 0028. Tests: `services::*::the_status_says_where_a_migration_stopped`, `cli::a_stopped_migration_shows_its_statement` |
| M19, `preserve_order` in the user's program | fixed | The library uses `serde_json` and `toml` without it, and keeps the order itself where it matters: MongoDB commands and index keys, and the columns of a TOML shorthand. Tests: `features::the_library_does_not_change_the_order_of_anyones_json`, `checksum::shorthand_columns_keep_their_order_and_checksum`, `render::index_keys_keep_their_order` |
| M20, a half-done first statement | fixed | Found while M17 was checked. A first statement that failed half-way was recorded as if nothing had happened, so the next `migrate` ran it again: on MongoDB an `$inc` could count twice. It is now recorded as `ambiguous` and blocks `migrate` and `baseline` until `recover`. Tests: `services::*::a_first_statement_that_may_be_half_done_blocks`, `a_killed_run_still_blocks_a_baseline` |

Each was repeated with the released 0.1.2 before it was changed. Where each fault was:

- M17: MySQL, and PostgreSQL and SQLite when the migration has `transaction = "disabled"`. In a transaction the journal goes with the rollback, so nothing is left there. On MongoDB creating a collection that exists succeeds, but another first statement that fails has the same effect.
- M18: all four databases.
- M20: MongoDB (updates), MySQL and PostgreSQL (procedures), and native code outside a transaction everywhere. On SQLite one statement is all or nothing. A failure that 0.1.0 to 0.1.2 already recorded as `failed` at statement 1 stays that way, because their journal does not say more.
- M19: every program that uses the library, whatever the database. `toml` had the same option, for the same kind of side effect.

For M19, databases with columns and index keys that are not in alphabetical order were made with the released 0.1.2 on SQLite and MongoDB. The new code found them unchanged, and made the same tables, indexes, validators and checksums again, both with `migrate:fresh` and from nothing.
