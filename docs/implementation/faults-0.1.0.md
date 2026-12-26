# Faults found in 0.1.0

Fixed in 0.1.1. Part of the [ledger](ledger.md).

`v0.1.0` marks e216e95, where all 14 jobs passed. The first project to use it, otc-comms on PostgreSQL 18, reported 11 faults. Each was repeated with the released 0.1.0 before it was fixed, and each has a test that failed first or shows the released behaviour.

| # | Result | Also on | Commit | Test |
|---|---|---|---|---|
| M1, line numbers | Fixed | MySQL | 4f9c6fe | `services::*::a_database_error_names_the_line_of_the_file` |
| M2, `migrate:fresh` | Fixed, ADR 0024. The cause was narrower than reported: only objects outside the connection's schema escaped the check | MySQL, MongoDB | 9320502, 9a0cf53 | `services::*::a_fresh_killed_anywhere_never_disagrees`, `a_fresh_stopped_anywhere_never_disagrees`, `a_fresh_that_cannot_run_twice_is_refused`, `a_failed_fresh_changes_nothing_in_one_transaction`, `postgres_a_shared_fresh_behaves_like_separate_transactions` |
| M3, `--offline` | Fixed | MySQL, MongoDB | b8e8094 | `cli::offline_validation_needs_no_database_address` |
| M4, production | Fixed, ADR 0025 | all | fc97b6c | `services::*::a_named_step_can_be_marked_in_production`, `cli::an_interrupted_step_in_production_is_resolved_by_name` |
| M5, runs at once | Fixed | all | 8586ca5 | `services::*::runs_at_once_all_succeed`, `cli::two_competing_processes_apply_once` |
| M6, failure text | Fixed | all | e6c9ab2 | `cli::a_failure_starts_with_what_failed_and_why` |
| M7, `baseline` | Added | all | d3e392b | `services::*::baseline_takes_a_persons_word_only_for_what_it_cannot_check` |
| M8, no files | Added | all | 3b90525 | `migrater/tests/embed.rs` |
| M9, bad name | Fixed | all | 506ec50 | `config::a_bad_name_says_which_setting_it_is` |
| M10, one database | Added | all | 15ebb06 | `features::a_feature_builds_only_its_own_driver` |
| M11, no warning | Added | SQLite | 3dbbce7 | `services::*::a_statement_that_needs_no_transaction_is_warned_about` |

- Found on the way: after a killed SQLite run, 0.1.0 refused every command with exit 8. Fixed with M2: `cli::migrate_works_after_a_killed_sqlite_run`.
- `services::*::a_database_of_0_1_0_keeps_working` restores databases made by the released 0.1.0 on SQLite, PostgreSQL, MySQL and MongoDB, and runs every command on them (d1ffb6b).
- A copy of the otc-comms migrations was applied with 0.1.0 on a PostgreSQL 18.6 of its own. The new version found all 14 applied and unchanged, and refused `migrate:fresh` with the history intact.
- Still refused in production, on purpose: `migrate:fresh`, `migrate:refresh`, `migrate:rollback` and `baseline`.
