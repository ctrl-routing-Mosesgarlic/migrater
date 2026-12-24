# Fixture projects

| Project | What it holds | Exercised by |
|---|---|---|
| `toml-only` | TOML migrations and a TOML seeder | `crates/migrater-testkit/tests/fixtures.rs` |
| `sql-only` | SQL pairs with header directives, an irreversible orphan and a SQL seeder | `crates/migrater-testkit/tests/fixtures.rs` |
| `no-manifest` | A declarative project with no `Cargo.toml` anywhere above it once copied | `crates/migrater-testkit/tests/fixtures.rs` |
| `native` | The output of `cargo db init --format rust` with one native migration | CI: built and run with `cargo db` |
| `mixed` | Native, TOML and SQL migrations in one project | CI: built and run with `cargo db` |

The runner crates depend on the workspace's `migrater` by path; a generated runner depends on the published version.
