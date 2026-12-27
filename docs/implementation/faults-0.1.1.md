# Faults found in 0.1.1

To be fixed in 0.1.2. Part of the [ledger](ledger.md). Reported by otc-comms on 2026-12-27.

| # | State | Plan |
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
