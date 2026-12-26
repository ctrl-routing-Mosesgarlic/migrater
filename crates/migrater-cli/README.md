# migrater-cli

`cargo db`, the command-line interface of [Migrater](../../README.md). Install it with `cargo install migrater-cli`; it provides exactly one binary, `cargo-db`, with every backend compiled in. To build it for one database only, which is smaller and faster: `cargo install migrater-cli --no-default-features --features postgres` (or `sqlite`, `mysql`, `mongodb`). See the [command reference](../../docs/user/commands.md).
