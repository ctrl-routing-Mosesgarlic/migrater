# Native runner

Native migrations with the derive, the attribute, `schema!` and `register_migrations!`, built into a runner that `cargo db` starts through runner protocol 1:

```sh
cargo db migrate --dry-run   # cargo db starts `cargo run -p native-runner`
cargo db migrate
cargo run -p native-runner -- migrate:status   # or run it directly
```

The facade is a renamed dependency (`mig = { package = "migrater" }`), and the macros still resolve it.
