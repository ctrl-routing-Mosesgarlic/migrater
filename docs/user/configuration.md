# Configuration

`migrater.toml`, format 1:

```toml
format = 1
project = "shop"                       # scopes bookkeeping rows
default_connection = "local"
migrations = "database/migrations"     # relative to this file
seeders = "database/seeders"
migration_format = "toml"              # what make:migration writes: toml or sql

[connections.local]
backend = "sqlite"
path = "var/dev.db"                    # SQLite only; relative to this file
environment = "development"
allow_destructive = true

[connections.production]
backend = "postgres"
url_env = "DATABASE_URL"               # by reference only
environment = "production"
allow_destructive = false
lock_wait = "30s"
statement_lock_timeout = "5s"
schema = "public"
```

- **Discovery:** `--config`, else `MIGRATER_CONFIG`, else the nearest `migrater.toml` walking up from the working directory. `migrater.toml` and `.migrater.toml` in one directory is an error.
- **Precedence:** command-line flags, then `MIGRATER_CONNECTION`, `MIGRATER_MIGRATIONS` and `MIGRATER_LOCK_WAIT`, then the file, then defaults.
- **Paths** resolve against the directory of the configuration file, never the working directory.
- **Names:** `project`, the names of connections and `schema` start with a lowercase letter, then have up to 62 lowercase letters, digits or underscores. `otc_comms` is a name, `otc-comms` is not. Choose `project` once: history belongs to it, and with another name Migrater sees no history.
- **Unknown keys are errors.** A literal `url` is refused with a message to use `url_env` (an environment variable name) or `url_file` (a file holding the URL). The URL is read only when a connection opens, so `migrate:validate --offline`, `init` and `make:*` work without it, and it never appears in output.
- **Every connection is validated**, not only the one in use.
- `tls = "disabled"` turns TLS off for a remote PostgreSQL, MySQL or MongoDB connection and prints a warning on every run. Without it, remote servers need TLS with certificate verification; `localhost` and Unix sockets do not.
- `environment` is `development`, `test`, `staging` or `production`. Unset means production.
