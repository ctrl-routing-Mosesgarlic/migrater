# Quick start

Install the one command, `cargo db`:

```sh
cargo install migrater-cli
```

It includes every database. For one only, which is smaller and builds faster, add `--no-default-features --features postgres` (or `sqlite`, `mysql`, `mongodb`).

Create a project with a SQLite database and write the first migration:

```sh
cargo db init --backend sqlite --format toml
cargo db make:migration create_users_table
```

`make:migration` writes a **draft** such as `database/migrations/20261218110000_create_users_table.toml`. Fill in both directions and delete the `draft = true` line:

```toml
format = 1
version = 20261218110000
name = "create_users_table"

[[up]]
op = "create_table"
table = "users"
columns = [
  { name = "id", type = "id" },
  { name = "email", type = "string", unique = true, required = true },
]
timestamps = true

[[down]]
op = "drop_table"
table = "users"
```

Then check, preview and apply it:

```sh
cargo db migrate:validate
cargo db migrate --dry-run
cargo db migrate
cargo db migrate:status
```

Until the `draft` line is removed, `migrate` refuses to run (exit code 3) and names the file. A second `migrate` writes nothing.
