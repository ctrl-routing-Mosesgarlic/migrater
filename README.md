# Migrater

The workspace contains the reference slice from guide §16 (`migrater-schema`, `migrater-core`, `migrater-macros`, `migrater-sql`, `migrater`, `migrater-cli`), which is the seed for the checklist items marked ✦, plus the unpublished contract suite and repository checks for the [implementation guide](docs/MIGRATER_IMPLEMENTATION_GUIDE.md). The slice supports only `CreateTable`, `DropTable` and `RawSql`, on SQLite. The [ledger](docs/implementation/ledger.md) tracks all 32 increments. There is one command, `cargo db`, from the binary `cargo-db`.

From this directory, run the following with Rust, Cargo, Git and a C compiler for bundled SQLite.

```sh
cargo test --workspace --locked
cargo xtask forbid boundaries ledger contracts
```

The first build fetches locked dependencies. Tests use disposable SQLite databases and synthetic configuration. No Java classpath, application database credentials or remote servers are needed. See the [contract map](contracts/README.md) for coverage and [R11](docs/migrater-build-rules.md#r11-gate) for the full local gate.
