# The Rust API

## Native migrations

```rust
use migrater::prelude::*;

#[derive(Migration)]
#[migration(version = 20261217000100)]
pub struct CreateUsers;

impl Change for CreateUsers {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.create_table("users", |table| {
            table.id();
            table.string("email").unique().not_null();
            table.boolean("active").default(true);
            table.timestamps();
        })
    }

    fn down(&self, schema: &mut Schema) -> Result {
        schema.drop_table("users")
    }
}

#[migrater::migration(version = 20261217000200, depends_on = "create_users", transactional = true)]
pub struct CreatePosts;
```

Metadata keys for the derive and the attribute: `version` (required, 14 digits), `name` (default: the type name in snake case), `depends_on`, `priority`, `transactional` (`true` = required, `false` = disabled, absent = preferred), `irreversible = "reason"`, `draft = true`, `revision = "..."` (required with `schema.custom(...)`). Write the derive first and its helper second; write the attribute by path, `#[migrater::migration(...)]`.

`schema!` builds one table with the same builder:

```rust
let users = migrater::schema! {
    create users {
        id: BigInt [primary, auto_increment],
        email: String(255) [unique, required],
        active: Boolean [default(true)],
        timestamps
    }
};
```

Types: `BigInt`, `Integer`, `Decimal(precision, scale)`, `String`, `String(n)`, `Text`, `Boolean`, `Timestamp`, `Date`, `Uuid`, `Json` and `Binary`. Modifiers: `primary`, `auto_increment`, `unique`, `required`, `nullable`, `default(...)` with `true`, `false`, a whole number, `"text"` or `now`, `references(table.column)`, and after it `on_delete(...)` and `on_update(...)` with `cascade`, `restrict`, `set_null`, `set_default` or `no_action`.

`register_migrations![A, B, C]` builds a `Registry`; order does not matter.

## Errors

Log an error with `{error}`: it names the migration that failed and the database's reason, then what is kept. `error.explain()` gives the same with advice, one line for each point. The causes behind `std::error::Error::source` stay available for code, but they repeat the reason, so do not print them as well.

`error.kind()` tells the kinds of failure apart, and `error.failure()` gives the migration, the line and the reason as fields.

## Your own dependencies

Migrater switches on no feature that changes how `serde_json` or `toml` behave in the rest of your program. Versions 0.1.0 to 0.1.2 switched on `preserve_order` of both. If your program relied on that, add the feature to your own `Cargo.toml`.

## Embedding

An application can apply its migrations when it starts. Choose where they come from:

| The migrations are | Call |
|---|---|
| files in the project's folder, deployed with the program | `migrater::embedded_files(config).await?` |
| written in Rust | `migrater::embedded(config, register_migrations![...]).await?` |
| SQL files compiled into the program | `migrater::embedded(config, registry).await?`, with the registry below |

```rust
let config = migrater::ResolvedConfig::load(&migrater::Overrides::default())?;
let report = migrater::embedded_files(config).await?;
```

`embedded_files` fails when the folder holds no migrations. `embedded` applies **only** what is in the registry. If the project's folder holds other files, it logs a warning through `tracing` and leaves them out.

To compile SQL files into the program, so that it needs no folder:

```rust
let registry = migrater::Registry::default().with(migrater::parse_sql_pair(
    20261226000100,
    "create_users",
    include_str!("../database/migrations/20261226000100_create_users.up.sql"),
    Some(include_str!("../database/migrations/20261226000100_create_users.down.sql")),
)?);
let report = migrater::embedded(config, registry).await?;
```

Use the version and the name of the file, so that the program and `cargo db` share one history. Several instances may start at once: one applies, the others wait and go on.

Or step by step:

```rust
let database = migrater::Database::connect(config).await?;
let exists = database.inspector().await?.table_exists("users").await?;
let report = database.migrator(registry).await?.validate()?.plan()?.execute().await?;
```

`migrator` reads history without side effects; `execute` takes the lock, checks history again, runs every step and closes its connection before returning. A plan can run only once: `execute` consumes it.
