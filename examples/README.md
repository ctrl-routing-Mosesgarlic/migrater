# Examples

| Example | Shows |
|---|---|
| `standalone/` | A declarative project driven only by `cargo db`: TOML and SQL migrations, a seeder, no Rust |
| `native-runner/` | Native Rust migrations in a project-local runner, with the facade renamed (`mig`) |
| `axum-app/` | An axum service that migrates on start-up with the embedded API |
| `actix-app/` | The same with actix-web |

The three crates are workspace members with `publish = false`; CI builds them with `cargo build --workspace --examples` and `cargo build -p <example>`.
