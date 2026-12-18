# Runner protocol 1

Only an explicitly trusted project may launch its configured argument vector. The launcher rejects any inherited `MIGRATER_RUNNER_DEPTH`, including an empty value. It sets `MIGRATER_RUNNER_DEPTH=1` and `MIGRATER_RUNNER_PROTOCOL=1` for the child. The protocol child requires exactly those values. Re-entering the launcher fails before spawning.

Use one UTF-8 JSON request line on stdin with `protocol` equal to 1, a command and a named connection reference. Pass no raw DSN or credentials. Output is newline-delimited JSON. The first frame is `{"type":"hello","protocol":1}`. A single plan may precede step frames. Exactly one terminal report or error ends the stream. Refuse a version mismatch, unknown frame, step before plan, truncated stream or extra frame. Diagnostics use stderr. The CLI emits just the terminal report for `--output json` and checks the child exit status against it.
