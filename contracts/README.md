# Executable contracts

Run `cargo xtask contracts` from the Migrater workspace. It runs the [integration suite](../crates/migrater-testkit/tests/contracts.rs) against checked-in files and isolated SQLite databases. Run `cargo test --workspace --locked` to include the repository checks and doctests. The reference harness is private to the tests. It accepts only the translated fixture operations for execution.

## Formats covered by the bootstrap

| Contract | What is checked |
|---|---|
| [Configuration v1](config.v1.schema.json) | Named targets, reference-only remote URLs, SQLite paths, unknown keys, selected connection precedence, relative migration path and safe defaults |
| [Migration v1](migration-file.v1.schema.json) | Explicit and single-table shorthand TOML, draft and reversal rules, create table, drop table and drop column shapes |
| [Seeder v1](seeder-file.v1.schema.json) | Named row sets and invalid rows. Execution belongs to item 28 |
| [Exit codes](exit-codes.toml) and [report v1](report.v1.schema.json) | Unique codes 0–8, guide agreement and terminal report validation |
| [Runner protocol](runner-protocol.v1.md), [request](runner-request.v1.schema.json) and [frames](runner-frame.v1.schema.json) | Depth, protocol, request shape, frame order and terminal status |
| [Execution policy](execution.v1.toml) | Destructive command classification and permitted retry units. Only mutating recovery modes are destructive |
| [Bookkeeping v1](history/sqlite/0001_bookkeeping.up.sql) and [inverse](history/sqlite/0001_bookkeeping.down.sql) | Real SQLite tables, inventory, journal, constraints, round trips and transaction visibility |
| [MySQL bookkeeping](history/mysql/0001_bookkeeping.up.sql) and [journal seal](history/mysql/0002_journal_seal.up.sql) | On real servers, by `crates/migrater-sql/tests/mysql.rs`: an ordinary account, every interrupted first step, upgrades and refused changes (ADR 0023) |
| [MongoDB expiry expression](mongodb-takeover.v1.json) | Predicate structure only. Server behaviour belongs to item 21 |

Version 1 is the only input version currently exercised. Schemas describe structure. Cross-file identity, dependency checks and execution policy require Rust checks too. The fixture digest detects edits within this suite. It does not define the portable operation encoding due at item 09. There is no public format compatibility claim yet.

## Permanent regression map

Item 01 owns these tests. Each listed increment must keep the same assertions and exercise them through the corresponding public implementation. Retain independent database observations when replacing the fixture harness.

| Owning items | Observation and required behaviour | Test module and case |
|---|---|---|
| 03, 16, 29 | The one Cargo name, `cargo db`, parses once. Preserve dry run, validate batch counts and keep authoring and output flags independent | [formats](../crates/migrater-testkit/tests/formats/mod.rs) · `cargo_aliases_keep_preview_and_separate_output_from_authoring` |
| 04 | Two Java consumers chose different values from the same inputs. Resolve CLI over environment over file over defaults, reject unknowns and avoid leaking values | formats · `cli_then_environment_then_file_then_defaults`, `guide_examples_conform_to_the_published_schemas` |
| 05, 06, 08, 10 | Generated SQL and document names failed discovery. Use one directory, exclusive creation, valid timestamps and matching unique identities. Use a single typed dependency list | [lifecycle](../crates/migrater-testkit/tests/lifecycle/mod.rs) · `generation_and_discovery_share_one_path_and_identity`, `drafts_validate_identity_and_cannot_satisfy_dependencies` |
| 06, 08, 09, 28 | Drafts, reversibility, seed rows and BOM decoding | formats · `drafts_reversible_and_irreversible_are_disjoint`, `sql_decoding_strips_one_bom_and_normalizes_only_crlf` |
| 07, 13 | Java emitted a comment for a drop and conflicting primary keys. Verify column disappearance and actual duplicate rejection | [safety](../crates/migrater-testkit/tests/safety/mod.rs) · `drop_column_and_composite_key_are_observable` |
| 12, 14, 30 | Ignoring a record bypassed validation. Bind the requested column and excluded owner, distinguish absence from errors and enforce uniqueness at the database | safety · `ignore_excludes_only_the_owner_and_lookup_errors_are_not_absence` |
| 12, 15, 18, 29 | Successful Java work ran three times. Bound safe retries and isolate commit retries | safety · `successful_unit_is_never_replayed_and_commit_retry_is_local`, `busy_sqlite_commit_retries_only_commit_on_the_original_session` |
| 13, 14 | WAL refusal must preserve the directory. Parent rebuilds must preserve children and sequence values | safety · `wal_without_sidecars_refuses_before_open_and_leaves_files_unchanged`, `rebuild_preserves_children_high_water_mark_and_enforcement` |
| 13–15 | Bookkeeping round trip, read-only status, idempotence, drift, real schema and one locked write session | lifecycle · `internal_migrations_round_trip`, `real_schema_history_and_journal_match_the_fixture_and_apply_once`, `competing_writer_sees_no_uncommitted_history_and_stale_plan_is_refused` |
| 15–17 | Atomic failure, reverse batch rollback, fresh preservation and inventory ownership | lifecycle · `rollback_uses_recorded_batches_and_reverses_dependencies`, `failed_batch_and_failed_rebuild_are_atomic_and_fresh_refuses_unmanaged`, `destructive_writes_require_all_guards_and_matching_inventory` |
| 18, 21 | Require recovery after uncertain results. Check server-time predicate shape | lifecycle · `unresolved_intent_or_ambiguous_result_blocks_even_an_idempotent_apply`, safety · `destructive_policy_defaults_closed_and_lease_uses_server_time` |
| 23, 29 | First child succeeds, recursive launches and malformed streams fail | formats · `first_child_only_and_single_terminal_report` |

## Provenance and boundaries

The [observations](../fixtures/regressions/observations.toml) retain synthetic outcomes from the isolated Java probes. The [Forge fixtures](../fixtures/java-forge/) translate the users and forms examples and add posts as a synthetic dependency case. [Lifecycle inputs](../fixtures/regressions/lifecycle.toml) exercise the original seven prototype failures. Tests need neither Java nor the probe archive.

The Java compilation conflicts involved two incompatible dependency return types and two configuration getters with identical erasure. In Rust the test parser decodes dependencies as one list and selects named connections through a typed resolution function. Items 04 and 06 must enforce these contracts in the public API. The consumer lookup test does not add application validation to Migrater.

Only SQLite executes against a database here. The remaining drivers, installed `cargo-db` binary, native runner process, portable checksums and full recovery protocol need separate acceptance evidence in the [ledger](../docs/implementation/ledger.md).
