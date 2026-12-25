# MySQL

Supported: MySQL 8.4 LTS and the current 9.x release (CI runs both; locally verified on 8.4.11 and 9.7.2).

- **DDL commits implicitly**, so every migration that changes the schema runs journaled, one statement at a time. If a statement fails, the report and `migrate:status` state exactly which statements persisted, and `recover` resolves the rest.
- **Locking:** `GET_LOCK('migrater:<16 hex>', 0)` polled every 250 ms, released on every path. The lock lives on one server.
- **Types:** `BIGINT AUTO_INCREMENT PRIMARY KEY`, `VARCHAR(n)` in `utf8mb4` tables, `TINYINT(1)` booleans, `DATETIME(6)` timestamps in UTC.
- `lock_wait_timeout` is set for the session from configuration, so metadata-lock waits are bounded.
- Remote connections require TLS with identity verification unless `tls = "disabled"`.
- **Foreign keys** are written as their own clause, because MySQL before 9.0 accepts `REFERENCES` inside a column definition and ignores it.
