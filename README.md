# Migrater

Migrater is a schema-migration library for Rust, with one command, `cargo db`, for SQLite, PostgreSQL, MySQL and MongoDB. Migrations are written in Rust, TOML or SQL, and a project can mix them. Start with the [quickstart](docs/user/quickstart.md).

It is not released yet. The [ledger](docs/implementation/ledger.md) tracks the 32 items of the [implementation guide](docs/MIGRATER_IMPLEMENTATION_GUIDE.md), and [the owner's list](docs/implementation/OWNER_TODO.md) says what is left to do by hand. To report a fault or suggest something, [open an issue](https://github.com/ctrl-routing-Mosesgarlic/migrater/issues/new/choose); pull requests come from the owner and invited people only. Every change follows [the same steps](docs/UPDATING.md).

From this directory, run the following with Rust, Cargo, Git and a C compiler for bundled SQLite.

```sh
cargo test --workspace --locked
cargo xtask forbid boundaries ledger contracts
```

The first build fetches locked dependencies. SQLite tests always run. The PostgreSQL, MySQL and MongoDB suites need servers: `cargo xtask services up` starts them from the binaries on your PATH, and `source target/services/env` points the tests at them. Without them, those suites say they did not run. See the [contract map](contracts/README.md) for coverage and [R11](docs/migrater-build-rules.md#r11-gate) for the full local gate.
