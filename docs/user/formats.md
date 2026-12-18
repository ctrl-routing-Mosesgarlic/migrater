# File formats

## TOML migrations

`<YYYYMMDDHHMMSS>_<name>.toml`. The version is a real UTC time; the name is `[a-z][a-z0-9_]{0,62}`. Both must match the file's contents.

```toml
format = 1
version = 20261217000100
name = "create_users"
depends_on = ["create_tenants"]        # names or 14-digit versions
priority = 0                            # tie-break only
transaction = "preferred"               # required, preferred or disabled
backends = ["postgres"]                 # optional: only these backends
irreversible = "drops data"             # instead of a down side

[[up]]
op = "create_table"
table = "users"
columns = [
  { name = "id", type = "id" },
  { name = "email", type = "string", len = 320, unique = true, required = true },
  { name = "team_id", type = "big_integer", references = "teams.id", on_delete = "cascade" },
  { name = "price", type = "decimal", precision = 10, scale = 2, default = 0 },
  { name = "seen_at", type = "timestamp", default = "now" },
]
timestamps = true
unique = [{ name = "users_email_team", columns = ["email", "team_id"] }]
checks = [{ name = "users_price_positive", expression = "price >= 0" }]

[[down]]
op = "drop_table"
table = "users"
```

Column types: `id`, `integer`, `big_integer`, `string` (`len`, default 255), `text`, `decimal` (`precision`, `scale`), `boolean`, `timestamp`, `date`, `uuid`, `json`, `binary`. Operations: `create_table`, `drop_table`, `rename_table`, `add_column`, `rename_column`, `change_column`, `drop_column`, `add_primary_key`, `add_unique`, `add_foreign_key`, `add_check`, `drop_constraint`, `create_index`, `drop_index`, `sql` (with `backends` and `owns`), and for MongoDB `create_collection`, `drop_collection`, `rename_collection`, `create_document_index`, `drop_document_index`, `set_validator`, `update_documents`.

The single-table shorthand creates one table and drops it on the way down:

```toml
format = 1
version = 20251201005633
table = "users"

[columns]
id = "id"
name = "string!"          # ! = required
email = "string!unique"
active = "boolean=true"
timestamps = true
```

## SQL pairs

`20261217000300_add_phone.up.sql` and `20261217000300_add_phone.down.sql`. Optional header directives in the first comment lines of the `.up.sql` file:

```sql
-- migrater: depends_on = ["create_users"]
-- migrater: transaction = "disabled"
-- migrater: backends = ["postgres"]
-- migrater: owns = ["index:users_phone_idx"]
```

An `.up.sql` without a `.down.sql` needs `-- migrater: irreversible = "reason"`. SQL passes through unchanged, dollar-quoted bodies included.

## Drafts

`make:migration` writes `draft = true` (TOML) or `-- migrater: draft = true` (SQL). A draft may be empty and never runs. A finished migration has a non-empty up side and either a non-empty down side or `irreversible = "reason"`.

## Identity

Files are read as bytes: one UTF-8 byte-order mark is removed, UTF-16 and invalid UTF-8 are refused. Checksums (`sha256:v1:<hex>`) hash the meaning of a migration, never rendered SQL, and treat CRLF as LF, so a file saved on Windows keeps its identity while any other edit changes it.

## Seeders

`database/seeders/<name>.toml`:

```toml
format = 1
name = "demo_users"
table = "users"
depends_on = ["demo_teams"]
rerun = false
rows = [{ email = "a@example.test" }, { email = "b@example.test" }]
```

or `<name>.sql` with INSERT statements. A seeder runs once per database unless `rerun = true` or `seed --rerun`.
