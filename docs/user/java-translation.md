# Moving from the Forge Java migrations

The Forge Java library (`foundation/databasev1`, package `com.javadatabase.migration`) and Migrater share the idea of timestamped migrations with an up and a down side. This page maps one onto the other.

| Forge (Java) | Migrater |
|---|---|
| Class `V20261218070752_CreateUsersTable implements Migration` | `20261218070752_create_users_table.toml`, a SQL pair, or a Rust type with `#[derive(Migration)]` |
| `MigrationId`: `V` + 14-digit timestamp + CamelCase name | `Version` (14-digit UTC timestamp) + `Name` (`[a-z][a-z0-9_]{0,62}`) |
| `up(MigrationContext)`, `down(MigrationContext)` | `[[up]]` and `[[down]]` operations, or `Change::up` and `Change::down` on a `Schema` |
| `extends SqlMigration` | A `.up.sql` and `.down.sql` pair |
| `dependsOn()` | `depends_on = ["create_users"]` (names or versions) |
| `reversible() = false` | `irreversible = "reason"`, with no down side |
| `DirectoryMigrationSource` compiling classes from a directory | `cargo db` reading `database/migrations` directly; no compiler needed for TOML or SQL |
| `migrations` table (`migration`, `batch`, `state`) | `_migrater_history`, scoped by project, with checksums, plus `_migrater_journal` |
| `RunLock`: polled advisory lock / `GET_LOCK`, nothing on SQLite | The same polling on PostgreSQL and MySQL, plus a lease on SQLite and MongoDB |
| `applying` / `reverting` rows on MySQL | Journal `intent` and `outcome` rows per statement, resolved with `cargo db recover` |
| `TargetResolver` reading JDBC URLs | `migrater.toml` connections with `url_env` or `url_file`; URLs never stored |

## Steps

1. Write one migration per Java class, keeping its timestamp as the version. The fixtures in `fixtures/java-forge/` show `users`, `forms` and `posts` translated this way.
2. Point `migrater.toml` at the same database with a new `project` name.
3. The Forge `migrations` table is not read. Adopt the existing schema with `cargo db baseline --version <newest> --confirm`, which records the migrations as applied only after checking every table and index they create exists.
4. From then on, run `cargo db migrate`. `--steps N` rolls back N batches, and `migrate:fresh` drops only the objects Migrater created.

## Behaviour that changes

The translation fixes these Java behaviours instead of keeping them: one migrations directory instead of two; `--steps N` meaning N batches; no MySQL-only statements in `migrate:fresh`; and one connection for execution, history and locking.
