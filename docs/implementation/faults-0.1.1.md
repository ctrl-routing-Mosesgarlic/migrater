# Faults found in 0.1.1

Fixed in 0.1.2. Part of the [ledger](ledger.md). Reported by otc-comms on 2026-12-27.

Each was repeated with the released 0.1.1. The new tests were run against its code too, and fail there on every database that has the fault. The test for M13 uses a function that 0.1.1 does not have, so that one was repeated by hand.

| # | State | What it does now |
|---|---|---|
| M12, "nothing was kept" | fixed | A failed concurrent build drops its own invalid index, and names one it cannot drop. A file that ended its own transaction is found out after the failure. A procedure, `DO`, native code or a MongoDB update that fails is said to be uncertain. Tests: `services::*::a_file_that_ends_its_transaction_is_told_so`, `an_uncertain_failure_claims_nothing`, `postgres_a_failed_concurrent_build_leaves_no_index` |
| M13, `baseline` in production | fixed | `--database NAME --confirm`, where the name must be that of the connection's database (ADR 0026). Test: `services::*::a_named_database_can_be_adopted_in_production` |
| M14, an empty database adopted | fixed | Objects that raw SQL creates are looked up, and missing ones refuse, also with `--accept-unverified`. What a later statement drops, renames or moves is not expected. Test: `services::*::an_empty_database_is_not_adopted` |
| M15, no reason in JSON | fixed | An `error` object in the report, also from a project's own runner (ADR 0027). Tests: `cli::a_failure_in_json_gives_the_reason`, `native::a_native_project_runs_and_names_a_missing_feature` |
| M16, `COMMIT` in a file | fixed | `migrate:validate` warns about every statement that begins or ends a transaction, on every SQL database. Test: `services::*::transaction_control_in_a_file_is_warned_about` |
| M6, the library's text | fixed | The error's own text starts with the failure and its reason, and ends with what is kept. Test: `services::*::the_text_of_a_failure_starts_with_the_reason` |

Found on the way, and fixed with M12:

- MongoDB: an `update_documents` that failed on some documents was recorded as applied. The server lists such failures inside a reply that says `ok`.
- SQLite: a file with `COMMIT` that succeeded ended with "database error" and exit 1, although it was applied and recorded.
- A cancelled run always said that it had changed nothing.

Where else each fault was:

- M12: PostgreSQL, SQLite (`COMMIT` in a file), and MySQL and MongoDB (statements that fail half-way). MySQL already told the truth about `COMMIT`.
- M13: everywhere.
- M14: PostgreSQL, MySQL and SQLite. MongoDB has no raw SQL, and its collections were checked already.
- M15 and M6: everywhere. On SQLite the whole run is one transaction, so a failure keeps nothing.
- M16: PostgreSQL, MySQL and SQLite. On MySQL a `ROLLBACK` in a file undoes nothing, because every statement is recorded by itself.

The refusal of `recover --mark-rolled-back` after a `migrate:fresh` that had dropped something:

- MySQL: reached with the command. A reader held table `a`, so the fresh waited after it had dropped `b`; then its session was killed. `recover` exits 5, `--mark-rolled-back` refuses with "had already dropped something" and exit 3, and `--resume --confirm` finishes it.
- PostgreSQL: the same steps end with exit 1 and both tables still there, because the reset is one transaction. That state cannot come up there, so otc-comms was right not to find it.

Other checks:

- `services::*::a_database_of_0_1_0_keeps_working` and `a_database_of_0_1_1_keeps_working` restore databases made by both released versions on SQLite, PostgreSQL, MySQL and MongoDB, and run the commands on them.
- A copy of the 14 otc-comms migrations on a PostgreSQL 18.6 of its own, in production: refused on an empty database, adopted by name after `psql` had loaded them, and then nothing to do.
