# Runner protocol 1

A project with native Rust migrations has a runner: a small binary that links the `migrater` library and the project's migrations. `migrater.toml` names it with an argument array, never a shell string:

```toml
[runner]
command = ["cargo", "run", "--quiet", "--manifest-path", "database/runner/Cargo.toml", "--"]
```

## Roles

| Role | `MIGRATER_RUNNER_DEPTH` on entry | Behaviour |
|---|---|---|
| Launcher (`cargo db`) | unset | Starts the runner with `MIGRATER_RUNNER_DEPTH=1` and `MIGRATER_RUNNER_PROTOCOL=1` |
| Launcher | set to anything, including empty | Refuses with exit 7: it is running inside a runner |
| Runner | `1` | Runs the protocol below, as the child of a launcher |
| Runner | unset | Runs as its own launcher for a person, from its command-line arguments; starts no other process |
| Runner | any other value | Refuses with exit 7 |

## Request

The launcher starts the runner in the directory of `migrater.toml`, sets `MIGRATER_CONFIG` to that file and writes one UTF-8 JSON line to stdin (`runner-request.v1.schema.json`):

```json
{"protocol": 1, "command": "migrate", "connection": "local", "arguments": ["--dry-run"]}
```

The connection travels by name; the runner resolves it through the same configuration pipeline. No URL or credential is ever passed.

## Frames

Output is newline-delimited JSON (`runner-frame.v1.schema.json`). The first frame is `{"type":"hello","protocol":1}`. One `plan` frame may follow, then one `step` frame per migration, then exactly one terminal `report` or `error` frame whose `report` is a report v1 document. Diagnostics go to stderr.

The launcher refuses a protocol mismatch (with an upgrade message), an unknown frame, a step before the plan, a truncated stream and any frame after the terminal one. The runner's exit status must equal the report's `exit_code`. With `--output json`, the launcher prints exactly the terminal report.
