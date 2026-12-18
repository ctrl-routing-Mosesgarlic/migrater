# migrater-schema

The database-independent schema model of [Migrater](../../README.md): validated identifiers, column and document types, the `Operation` enum, the table, alter, index and collection builders, the validation rules every authoring form shares, and the canonical encoding behind checksums. It does no I/O.

```rust
use migrater_schema::Schema;
let mut schema = Schema::default();
schema.create_table("users", |t| {
    t.id();
    t.string("email").unique().not_null();
})?;
# Ok::<(), migrater_schema::SchemaError>(())
```

Most applications depend on `migrater` instead, which re-exports this crate.
