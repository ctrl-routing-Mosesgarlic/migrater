# Migrater

The workspace currently contains the unpublished Rust contract suite and repository checks for the [implementation guide](docs/MIGRATER_IMPLEMENTATION_GUIDE.md). The [ledger](docs/implementation/ledger.md) tracks all 32 increments. The public library, `cargo db` and `cargo mg` are planned interfaces.

From this directory, run the following with Rust, Cargo, Git and a C compiler for bundled SQLite.

```sh
cargo test --workspace --locked
cargo xtask forbid boundaries ledger contracts
```

The first build fetches locked dependencies. Tests use disposable SQLite databases and synthetic configuration. No Java classpath, application database credentials or remote servers are needed. See the [contract map](contracts/README.md) for coverage and [R11](docs/migrater-build-rules.md#r11-gate) for the full local gate.
