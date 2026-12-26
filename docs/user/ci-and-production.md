# CI and production

- Use `--output json` in scripts: stdout is one report document, and the exit code tells the outcome. Retry only exit codes 4 (contention) and 8 (read refused): in both cases nothing was written.
- Run `cargo db migrate:validate` in CI to catch edited, missing or out-of-order migrations before deployment, and `cargo db migrate --dry-run` to see the SQL.
- Give production connections `environment = "production"` and keep `allow_destructive = false`. Destructive commands then refuse even with `--confirm`.
- Keep the URL in the environment (`url_env`) or a file readable only by the deploy user (`url_file`).
- Concurrent deployments are safe: one run takes the lock and applies, and the others wait, look again and exit 0 with nothing to do. Exit 4 from `migrate` means the lock was still taken after `lock_wait`.
- PostgreSQL behind PgBouncer: transaction pooling cannot hold a session advisory lock. Point `url_env` at the server directly or at a session-mode pool.
- MySQL `GET_LOCK` exists on one server only; in a multi-primary cluster, run migrations against one primary.
