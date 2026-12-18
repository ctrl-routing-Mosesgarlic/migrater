# 0012. `--output` for output shape, `--format` for files written

Status: accepted. Date: 2026-12-18. Rules: C3.

## Decision

`--output human|json` is a global flag meaning only the shape of what a command prints; with `json`, exactly one document matching `contracts/report.v1.schema.json` goes to stdout and diagnostics go to stderr. `--format toml|sql` exists only on `init`, `make:migration` and `make:seeder`, where it is the format of the files written. `cargo db init --format sql --output json` is valid and unambiguous.
