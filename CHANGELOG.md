# Changelog

All notable changes are recorded here. The format follows Keep a Changelog, and versions follow Semantic Versioning. Release pull requests from release-plz maintain this file.

## [Unreleased]

## [0.1.3] - 2026-12-27

Corrections found by the second project to use Migrater, on MySQL. Databases migrated with 0.1.0 to 0.1.2 keep working: nothing in their history, checksums or Migrater's own tables changes.

### Fixed

- `baseline` refused a database after a `migrate` that had failed at its first statement and changed nothing. It now adopts it. A half-finished step still blocks, now with exit 5 instead of 3, its name and the way out.
- `migrate:status` and `recover` said only that a migration had failed. They now name the statement and how many before it are kept, also in JSON (`statement`, `kept`).
- A migration's first statement that failed half-way, such as a MongoDB update or a procedure, was treated as if nothing had happened, and the next `migrate` ran it again. It now needs `recover` first, as later statements do.
- The library switched on `preserve_order` of `serde_json` and `toml` for the whole program that uses it. A program that relied on this must now switch it on itself.

### Added

- `Database::status_with_steps` gives the status with the statement at which a migration stopped.

## [0.1.2] - 2026-12-27

Corrections found while 0.1.1 was tried in a real project. Databases migrated with 0.1.0 or 0.1.1 keep working: nothing in their history, checksums or Migrater's own tables changes.

### Fixed

- A failure could say "Nothing of `x` was kept" when something was. A file that ends its own transaction and then fails is now reported as partly kept. A procedure, native code or a MongoDB update that fails is said to be uncertain.
- A failed `CREATE INDEX CONCURRENTLY` left an invalid index, so the next run failed with "already exists". Migrater now drops the index that its own statement left, and names one it did not make.
- MongoDB: an update that failed for some documents was recorded as applied. It now fails.
- SQLite: a file with `COMMIT` that succeeded ended with exit 1, although it was applied.
- `baseline --accept-unverified` adopted an empty database. It now refuses when a table, schema or other object that the SQL creates is missing.
- The text of a library error started with what had succeeded. It now starts with the migration that failed and the reason.

### Added

- `baseline --database NAME --confirm` adopts a live database, also in production. The name must be that of the connection's database.
- `--output json` gives an `error` object when a command fails: `kind`, `reason`, and where they are known `migration`, `line` and `details`. The library has the same in `Error::failure()`.
- `migrate:validate` warns about `BEGIN`, `COMMIT`, `ROLLBACK` and the like in a file.

## [0.1.1] - 2026-12-26

Corrections found by the first project to use 0.1.0. A database migrated with 0.1.0 keeps working: nothing in its history, its checksums or Migrater's own tables changes.

### Fixed

- `migrate:fresh` could empty the history and leave the tables. It now refuses, before it writes, when an object from raw SQL would stay and could not be created again, and the dry run says so too. On PostgreSQL the whole fresh is one transaction, as far as the migrations allow. On MySQL and MongoDB, `recover --resume --confirm` finishes one that was interrupted.
- An error named a line of PostgreSQL's own source code, or on MySQL a line counted from the start of one statement. It now names the line in the migration, or none.
- `migrate:validate --offline` asked for the database address.
- An interrupted step could not be resolved in production. `recover --mark-applied` and `--mark-rolled-back` now accept `--migration NAME --confirm` there.
- Of several `migrate` runs at once, all but one ended with exit 4. They now wait, find nothing to do and succeed.
- After a killed SQLite run, every command refused with exit 8 for good. A command that writes now clears it.
- A failure started with what had succeeded, and gave the reason twice. It now starts with what failed and why.
- A bad name in the configuration did not say which setting it was.

### Added

- `baseline --accept-unverified` adopts a database whose raw SQL the schema cannot show, on your word.
- `migrater::embedded_files` applies the project's folder and fails if it is empty. `migrater::embedded` logs a warning about files it leaves out. The documentation shows how to compile SQL files into a program.
- `cargo install migrater-cli --no-default-features --features postgres` builds the command for one database.
- `migrate:validate` warns about statements that cannot run in a transaction, such as `CREATE INDEX CONCURRENTLY` and `VACUUM`.

### Changed

- `recover --mark-rolled-back` refuses an interrupted `migrate:fresh` that had already dropped something, because history and tables would disagree. Use `--resume`.
- For library users: what a database says now arrives as `StatementError`. The SQLx error is inside it, as `driver_error()`.

## [0.1.0] - 2026-12-25

The first version.

- One command, `cargo db`, creates, applies, reverts, checks and repairs migrations. A misplaced word such as `migrate status` suggests the real command.
- Migrations in Rust, TOML or SQL, mixed freely in one project, with dependencies, batches and drafts that never run by accident.
- SQLite, PostgreSQL 15 to 19, MySQL 8.4 and 9, and MongoDB as a replica set or a standalone server. MySQL needs only an ordinary account with rights on its own database, also with the binary log on.
- TLS for PostgreSQL, MySQL and MongoDB, required for remote servers.
- Previews and status reports that change nothing, guards on every destructive command, and passwords kept out of all output.
- A journal for statements that cannot run in a transaction, with `cargo db recover` after an interruption.
- Seeders, and `baseline` for databases that already exist.
- The `migrater` library, for running migrations inside an application.
