# migrater-core

The migration lifecycle of [Migrater](../../README.md): identity types (`Version`, `Name`, `Checksum`, `RunId`), the configuration pipeline (`ResolvedConfig`), file sources (TOML, SQL pairs, seeders), planning with drift and rollback checks, the journal, the driver and store traits, and the typestate engine `Migrator<Unvalidated> → Validated → Planned`.

Core never names a concrete driver, `sqlx`, `mongodb` or `clap`. Drivers live in `migrater-sql` and `migrater-nosql`; applications use the `migrater` facade.
