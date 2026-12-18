# 0008. Rustls everywhere; `mysql-rsa` off

Status: accepted. Date: 2026-12-18. Rules: R5, R8.

## Context

`openssl-sys` is banned in `deny.toml`. RUSTSEC-2023-0071 affects the `rsa` crate used by SQLx's `mysql-rsa` feature, which only matters for password exchange without TLS.

## Decision

`sqlx` and `mongodb` build with rustls. Remote PostgreSQL defaults to `sslmode=verify-full` and remote MySQL to `VERIFY_IDENTITY`; localhost and Unix sockets prefer TLS without requiring it. `tls = "disabled"` must be written in the connection and prints a warning on every run. `mysql-rsa` stays off.

## Sources

- https://rustsec.org/advisories/RUSTSEC-2023-0071 (2026-12-18)
