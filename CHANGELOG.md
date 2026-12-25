# Changelog

All notable changes are recorded here. The format follows Keep a Changelog, and versions follow Semantic Versioning. Release pull requests from release-plz maintain this file.

## [Unreleased]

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
