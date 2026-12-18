# migrater

Safe schema migrations for SQLite, PostgreSQL, MySQL and MongoDB. This is the only crate an application depends on.

```toml
[dependencies]
migrater = { version = "0.1", features = ["postgres"] }  # default: sqlite + macros
```

```rust
use migrater::prelude::*;

#[derive(Migration)]
#[migration(version = 20261217000100)]
pub struct CreateUsers;

impl Change for CreateUsers {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.create_table("users", |t| {
            t.id();
            t.string("email").unique().not_null();
        })
    }
    fn down(&self, schema: &mut Schema) -> Result {
        schema.drop_table("users")
    }
}
```

Features: `sqlite`, `postgres`, `mysql`, `mongodb`, `macros`. See the [Rust API guide](../../docs/user/rust-api.md).
