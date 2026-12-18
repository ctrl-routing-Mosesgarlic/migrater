# Verified facts, 2026-12-18

Each fact below was checked on 2026-12-18 by the means stated, as §2.1 of the master prompt requires.

## Versions (R5)

| Item | Version | How |
|---|---|---|
| Rust stable | 1.100.1 (2026-11-25 build, published 2026-11-27) | `static.rust-lang.org/dist/channel-rust-stable.toml` |
| `mongodb` | 3.11.0, MSRV 1.94.1 | `index.crates.io` |
| `zeroize` 1.9.2, `tracing` 0.1.45, `tracing-subscriber` 0.3.24, `proptest` 1.12.0, `trybuild` 1.0.128, `assert_cmd` 2.2.2, `predicates` 3.1.4, `serde_json` 1.0.157, `syn` 3.0.10, `proc-macro-crate` 3.5.0, `axum` 0.8.9, `actix-web` 4.24.2, `bson` 3.1.0 | as listed | `index.crates.io` |
| `toml_edit` | 0.25.22+spec-1.1.0 | `Cargo.lock` (registry checksum) |
| GitHub Actions | checkout v7.0.1, rust-cache v2.9.3, install-action v2.91.3, release-plz v0.5.149, crates-io-auth-action v1.0.6 | `git ls-remote`, tags peeled to commit SHAs |

## APIs read in `~/.cargo/registry/src`

- SQLx 0.9.1: `raw_sql` and `query` take `impl SqlSafeStr`; dynamic SQL needs `AssertSqlSafe`. `SqliteError::code()` returns the extended result code as text, so BUSY is `code & 0xff == 5`. `PgSslMode::VerifyFull`, `MySqlSslMode::VerifyIdentity` and `get_host()` exist.
- `mongodb` 3.11.0: one of `bson-2` or `bson-3` must be enabled (`compile_error!` otherwise); `bson-3` re-exports `bson3` as `mongodb::bson`. Actions take `.session(&mut ClientSession)`; `find_one_and_update` accepts an aggregation pipeline.

## Behaviour observed locally

- PostgreSQL 17.11: `CREATE INDEX CONCURRENTLY` run by `cargo db` through the journaled path, outside a transaction, followed by the `indisvalid` check; rollback and fresh worked.
- SQLite (bundled with SQLx 0.9.1): a `cargo db migrate` into a missing `var/` directory failed with "unable to open database file" (code 14) until the write path created the parent directory; reads still create nothing.
- PostgreSQL refuses a Unix socket path longer than 107 bytes; local servers here use TCP only.
