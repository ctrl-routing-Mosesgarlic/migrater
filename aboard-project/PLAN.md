# Migrater implementation plan

Build a Rust migration library and two interchangeable Cargo commands, `cargo db` and `cargo mg`. A developer can use the library inside a Rust application, compile a project-specific migration runner, or run declarative migrations from a directory with no Rust project. All three paths use the same planner, history rules and backend implementations.

**Work down the numbered checklist in order.** Every item is required. Check an item only when the implementation, tests, public documentation and verification described in that item are in the repository. Keep previous checks green at every increment. A stub, a mock-only adapter or a command that prints success without changing the target cannot satisfy an item.

The temporary SQLite experiment proved Cargo dispatch and basic migration behavior. This document specifies the implementation to build under `migrater/`. No build, example or test may depend on the temporary directory.

## Developer contract

Install `migrater-cli` once to obtain both executables. A library dependency alone does not install Cargo commands. Commands below use both names to demonstrate interchangeability. They assume a disposable development database and completed migration definitions.

```sh
cargo db init --backend sqlite --format toml
cargo mg make:migration create_users_table
# Edit the generated migration before running it.
cargo db migrate:validate
cargo mg migrate --dry-run
cargo db migrate
cargo mg migrate:status
cargo db schema:inspect
cargo mg make:seeder demo_users
# Fill in the generated seeder.
cargo db seed
cargo mg migrate:rollback --steps 1 --confirm
cargo db migrate
cargo mg migrate:refresh --confirm
cargo db migrate:fresh --confirm
```

| Command | Required behavior |
| --- | --- |
| `init`, `make:migration`, `make:seeder` | Scaffold files without a database connection. Protect existing work. |
| `migrate:validate` | Check the complete registry, dependency graph, schema operations and selected backend. Offer offline validation and a connected history check. |
| `migrate:status` | Report pending, applied, missing, changed and interrupted entries, with batch and application time when recorded. |
| `migrate` | Apply pending migrations in dependency order as one logical batch. A second run with no changes writes nothing. |
| `migrate:rollback` | Undo the latest batch by default. `--steps N` selects N batches in reverse application order. |
| `migrate:refresh` | Run all recorded down operations in reverse order, then run up operations. Refuse if any required inverse is missing. |
| `migrate:fresh` | Rebuild the managed schema from its inventory and replay migrations. Treat this as destructive even when no down operation exists. |
| `schema:inspect`, `debug-migrations` | Show actual database objects or explain discovery, ordering, capabilities and history without exposing credentials. |
| `seed` | Run registered seeders explicitly, in deterministic order. Support a named seeder and an explicit `--seed` after a successful migration or rebuild. |

All database mutations support `--dry-run`. A preview may read history but must never create the database, tracking tables, locks, seed data or application objects. Destructive executions require `--confirm` and a permitted target. Production rebuilds are disabled by default. Show the redacted target and affected objects before execution.

## Workspace and boundaries

| Workspace member | Owns |
| --- | --- |
| `crates/migrater-schema` | Validated identifiers, column and document types, builders and portable operation enums. No database I/O. |
| `crates/migrater-core` | Migration and seeder contracts, discovery, validation, planning, history, locking, execution, errors and reports. Depends on schema. |
| `crates/migrater-macros` | One `proc-macro` crate for the derive, attribute and function-like macros, including derive expansion logic. |
| `crates/migrater-sql` | SQLite, PostgreSQL and MySQL drivers, dialect rendering, introspection and recovery. |
| `crates/migrater-nosql` | MongoDB collections, validators, indexes, history and recovery. |
| `crates/migrater` | Public facade, prelude, feature forwarding, runtime backend selection and `register_migrations!`. |
| `crates/migrater-cli` | One parser, project resolution, generators, output and the `cargo-db` and `cargo-mg` binaries. |

Keep dependencies acyclic. Drivers implement core contracts. Core never imports a concrete driver or CLI. Macro expansion refers to public facade paths without making the macro crate depend on the facade. Keep application frameworks confined to examples.

Prefer the simplest representation that enforces each invariant. Use enums and pattern matching for a closed set of operations, traits for extensible drivers, iterators for deterministic traversal, closures for builders and `Result` with `?` for error propagation. Keep driver types out of migration definitions. Evaluate SQLx for asynchronous SQL execution and SeaQuery for rendering against the same fixtures before introducing a custom renderer. Use the MongoDB Rust driver for document operations. Record the dependency choices and any gaps found in the driver tests.

## Ordered implementation checklist

- [ ] **01. Capture existing behavior as fixtures.** Read the [Forge command factory](../foundation/forge-cli/src/main/java/com/generators/cli/commands/dbcommands/DatabaseCommandFactory.java), [generator](../foundation/forge-cli/src/main/java/com/generators/cli/commands/MigrationGenerator.java), [migration contract](../foundation/databasev1/src/main/java/com/javadatabase/database/configurations/Migration.java), [history and discovery code](../foundation/databasev1/src/main/java/com/javadatabase/database/configurations/MigrationUtils.java), [dependency resolver](../foundation/databasev1/src/main/java/com/javadatabase/database/configurations/utils/SmartDependencyResolver.java) and [sample migrations](../foundation/database/migrations/). Write independent users, forms and posts fixtures with expected schema, dependencies, batches and reverse order. Include the prototype's seven cases listed below. Verify the fixtures contain no credentials, live database paths or Java runtime dependency.

- [ ] **02. Bootstrap the workspace.** Create the seven members, workspace manifest, lockfile, license metadata, minimum supported stable Rust version, formatting and lint policy. Forbid unsafe code in project crates. Add CI for formatting, Clippy, unit tests, doctests and example builds. Verify `cargo metadata` resolves the intended dependency graph and the workspace builds from a clean checkout.

- [ ] **03. Prove both Cargo entry points.** Use one `clap` parser and two tiny binaries. Strip Cargo's injected `db` or `mg` argument exactly once, preserve the remaining OS arguments and support direct binary invocation. Install into a temporary root and test help, version, unknown commands, colon syntax and exit codes through real Cargo from outside the workspace. Add commands as each becomes functional.

- [ ] **04. Resolve a project consistently.** Implement `migrater.toml`, named connections, environment overrides, explicit `--config`, `--connection` and `--path`, and parent-directory discovery. Document precedence and anchor relative paths to the selected config. Use one resolver for generation and execution. Reject ambiguous projects and unknown keys. Verify nested directories, missing configuration, spaces in paths and redaction of URLs, passwords and tokens.

- [ ] **05. Ship offline initialization and file generation.** Implement `init` and `make:migration` for TOML with `database/migrations/` as the default. Generate sortable UTC versions, a stable symbolic name and editable up/down definitions. Use exclusive creation and reject path traversal, invalid names, collisions and incomplete templates. Generate two migrations in quick succession and prove the loader discovers each once from the same directory.

- [ ] **06. Define the public domain model.** Introduce validated newtypes for version, symbolic name, identifier, batch and checksum. Define `Migration` metadata, a separate `Change` contract for up/down operations, dependencies, priority, transaction policy and explicit irreversibility. Use typed errors with source chains and structured results. Test invalid values, integer bounds, duplicate IDs and duplicate names. Keep formatting and process exit decisions in the CLI.

- [ ] **07. Implement the schema builder.** Build typed operations for creating, altering, renaming and dropping tables, columns, indexes and constraints. Cover IDs, integers, bounded strings, text, decimals, booleans, timestamps, defaults, nullability, uniqueness, composite keys, references and foreign-key actions. Add `Schema::create_table` closures and fluent column methods. Use const generics for literal bounds such as `varchar::<255>()` and a checked dynamic equivalent. Verify both produce identical operations and reject incompatible modifiers.

- [ ] **08. Load standalone definitions.** Deserialize versioned TOML with strict fields. Support the prototype's single-table shorthand and explicit ordered up/down operations. Add paired `<version>_<name>.up.sql` and `.down.sql` files, backend restrictions and deliberately irreversible migrations. Preserve SQL bodies, including procedural blocks. Reject orphan files, duplicate versions across formats and unintended dialects. Compare the users fixture from TOML with the builder's operations.

- [ ] **09. Make migration identity reproducible.** Hash a versioned canonical representation of metadata, dependencies, transaction requirements and both operation directions. Normalize only documented incidental differences. Preserve meaningful order and SQL content. Include a required revision for opaque custom code. Test reproducibility across platforms and detect changes to up, down, dependency or revision data. Keep checksums independent of rendered SQL and driver upgrades.

- [ ] **10. Implement deterministic planning.** Resolve references by stable name or version. Topologically sort dependencies with priority and version as deterministic tie breakers. Detect missing nodes, self-dependencies, cycles with a readable path and unsafe out-of-order additions. Compare the registry with recorded history. Reject edits, missing applied definitions and rollback plans that leave dependents behind. Test shuffled discovery, branching graphs and multi-batch reversal using recorded execution order.

- [ ] **11. Enforce the execution sequence at compile time.** Implement consuming transitions from `Migrator<Unvalidated>` through `Migrator<Validated>` to `Migrator<Planned>`. Keep constructors for later states private. Accept a read-only history snapshot for synchronous planning and recheck it under the execution lock. Provide read-only access to the plan. Compile-fail tests must reject premature execution, a forged planned state and reuse of a consumed plan.

- [ ] **12. Define asynchronous driver boundaries.** Use generics and associated connection, error and lifetime-bound transaction types for the engine. Enforce exclusive borrowing of one session per locked operation. Use trait objects and boxed futures at the runtime driver selection boundary. Limit shared ownership to resources that need it, using smart pointers such as `Arc` for immutable shared configuration. Test generic and dynamic dispatch against the same contract, including cancellation, timeout and cleanup. Prove a transaction cannot outlive its connection.

- [ ] **13. Implement SQLite and the history store.** Add an async SQLite adapter, identifier quoting, parameter binding, schema inspection and safe table rebuilds for unsupported alterations. Persist version, name, digest, batch, execution ordinal, state, timestamps, duration and ownership information in namespaced metadata. Keep history scoped by project and target. Verify reads against an empty directory create no files and that history survives reopening the database.

- [ ] **14. Deliver read-only CLI workflows.** Wire `migrate:validate`, `migrate:status`, `schema:inspect`, `debug-migrations` and plan previews to the real loader and SQLite adapter. Separate diagnostic reporting from the validation that blocks writes. Report all drift in one run. Test a missing database, read-only credentials, edited files, absent tables and interrupted history. Compare database contents and filesystem state before and after every preview.

- [ ] **15. Apply migrations atomically where supported.** Implement `migrate`. On SQLite acquire an immediate write transaction, reread history, reject stale plans, execute and record the batch on that connection, then commit before reporting success. Use RAII guards for scoped resources and explicitly await rollback or unlock when required. Discard a pooled session if cleanup cannot be confirmed. Run two competing processes, fail the second statement, cancel mid-run and rerun a completed batch. Verify no duplicate application, partial history or false success.

- [ ] **16. Implement rollback and refresh.** Validate positive step counts and the full inverse plan before any write. Reverse the requested batches and their member operations. Preserve earlier batches and retain an audit trail. Make refresh run all downs and then all ups. Test three batches with `--steps 2`, excessive counts, irreversible definitions, foreign keys and failure halfway through a down operation.

- [ ] **17. Implement guarded fresh rebuilds.** Track managed objects, including explicit ownership declarations for raw SQL. Refuse unknown ownership, unmanaged objects in the reset scope, external dependents, missing confirmation and forbidden environments. Derive drop order from the inventory, reset active history and replay. Never drop an entire server or unrelated namespace. Verify restored data after a failed transactional rebuild and a successful fresh run on a disposable database. Exercise every guard through both binaries.

- [ ] **18. Support recoverable nontransactional execution.** Negotiate capabilities per operation before starting. Distinguish required, preferred and disabled transactions. Reject impossible requirements before writing. Journal intent, checkpoints and completion for operations that cannot share a transaction with history. Block blind retries after an ambiguous result. Provide an audited recovery command that verifies the observed schema against the expected state before resuming or reconciling. Inject crashes before and after DDL and history updates.

- [ ] **19. Add PostgreSQL.** Implement asynchronous execution, schema-qualified identifiers, inspection, identity columns, constraints, transactional DDL and advisory locking on a pinned session. Handle operations that require execution outside a transaction. Run the lifecycle suite against a real disposable PostgreSQL instance, including contention, connection loss, multiple schemas and recovery.

- [ ] **20. Add MySQL.** Implement quoting, type mapping, auto-increment, foreign keys, inspection and connection-scoped locking. Route implicit-commit DDL through the recovery journal. Test a failing second DDL operation, interrupted fresh rebuild, lock loss and safe reconciliation against real MySQL. Verify the report states exactly what persisted.

- [ ] **21. Add document operations and MongoDB.** Model collections, document fields, nested validation, indexes, uniqueness, collection rename/drop and reversible data changes separately from SQL. Implement TOML and Rust builders, MongoDB history, ownership, inspection and an exclusive lease with owner checks and renewal. Stop on lease loss and reconcile uncertain outcomes before takeover. Exercise a replica set and a standalone server. Verify transaction restrictions, stale leases, concurrent runners and refusal of SQL-only operations.

- [ ] **22. Complete feature isolation.** Forward additive `sqlite`, `postgres`, `mysql`, `mongodb` and `macros` features through the facade and CLI. Pair optional dependencies with conditional compilation using `#[cfg(feature = "...")]`. Provide a driver-free library build and a documented default CLI installation with all four drivers. Test each driver alone, SQL-only, MongoDB-only, all features and no default features. Inspect dependency trees and return an actionable error for an unavailable backend.

- [ ] **23. Run native Rust migrations without macros.** Support hand-written `Change` and `Migration` implementations, explicit registration and an embedded async API accepting the application's pool or connection. Generate a project-local runner for `init --format rust` and Rust modules for `make:migration`. Invoke only an explicitly configured trusted runner using argument arrays. Version the runner protocol, propagate errors and prevent recursive invocation. Test a renamed dependency, an application workspace, a prebuilt runner and standalone execution with no compiler invocation.

- [ ] **24. Implement the custom derive.** Export `#[derive(Migration)]` with a declared `migration` helper attribute. Generate metadata and a stable identifier for a type that supplies its own `Change` implementation. Keep missing behavior a compile error. Test default naming, explicit versions, malformed attributes, unsupported targets, renamed crates and diagnostic source spans.

- [ ] **25. Implement the attribute macro.** Export `#[migrater::migration(...)]` as an alternative to the derive. Parse `version`, `depends_on`, priority and `transactional` using the same metadata rules. Preserve the item, visibility and unrelated attributes. Reject conflicting declarations and double expansion. Test equivalent metadata from both forms and graph validation of cross-file dependencies.

- [ ] **26. Implement the function-like schema macro.** Parse `schema! { ... }` into the same typed operations emitted by the fluent builder. Validate literal bounds, duplicate fields, conflicting modifiers, typed defaults, primary keys and timestamp expansion at compile time. Defer backend capability checks to planning. Compare the resulting operations and database schema with the builder and TOML fixtures. Add compile-fail diagnostics pointing to the offending token.

- [ ] **27. Implement declarative registration.** Provide hygienic `macro_rules!` expansion for `register_migrations![...]` using `$crate`, qualified paths and optional trailing commas. Generate a deterministic registry without runtime reflection. Update the generator to maintain a dedicated registry file safely and preserve handwritten code. Test repeated generation, empty registries, duplicate identities, renamed imports and a mixed native/TOML/SQL project.

- [ ] **28. Implement seeders.** Generate named Rust and declarative seeders, with SQL scripts for SQL targets and document fixtures for MongoDB. Support dependencies, explicit rerun policy, bound values, previews, named execution and `--seed`. Separate seed history from schema history. Verify duplicate prevention, deliberate reruns, missing prerequisites, rollback on supported backends and clear reporting when seeding fails after migrations commit.

- [ ] **29. Finish reporting and failure handling.** Return structured per-operation reports from the library. Render human-readable and versioned JSON output, verbose diagnostics, durations, batch counts, lock waits and partial-progress details. Document stable exit codes for usage, validation, contention, execution failure and recovery required. Test stdout/stderr separation, secret redaction, broken connections, cancellation and equivalent results under both command names.

- [ ] **30. Demonstrate adoption.** Add runnable `examples/standalone`, `examples/axum-app` and `examples/actix-app`. Include a no-manifest directory, a native runner and embedded startup migration using an existing pool. Document translating the Java users/forms examples and baselining an existing database after read-only comparison and explicit confirmation. Test that baseline adoption records only verified objects, preserves rows and refuses mismatches or ambiguous legacy history.

- [ ] **31. Automate the complete compatibility suite.** Run the checks below on the minimum Rust version and stable Rust, with isolated real services, fresh project directories and installed binaries. Add compile-pass, compile-fail, doctest, CLI snapshot, concurrency, crash-recovery and upgrade tests. Exercise filesystem paths and executable discovery on Linux, macOS and Windows. Record supported server versions and tested feature combinations. Fail CI if a required service suite silently skips.

- [ ] **32. Package and release.** Verify crate and binary names, licenses, public API docs, changelog, migration format compatibility and installation instructions. Package in dependency order and test the full release against an isolated registry. Install the packaged CLI, consume the packaged facade from a clean application and rerun the developer contract. Publish the crates in dependency order through an authorized release workflow, then verify the public installation and both command names.

## Native API acceptance examples

These examples specify the intended public interface. Turn them into executable documentation and compile tests. The derive and attribute forms each supply metadata. The author supplies the actual up/down behavior through `Change`.

```rust
use migrater::prelude::*;

#[derive(Migration)]
#[migration(version = 202612170001)]
pub struct CreateUsers;

impl Change for CreateUsers {
    fn up(&self, schema: &mut Schema) -> Result<()> {
        schema.create_table("users", |table| {
            table.id();
            table.string("name").not_null();
            table.string("email").unique().not_null();
            table.string("password").not_null();
            table.boolean("active").default(true);
            table.timestamps();
        })
    }

    fn down(&self, schema: &mut Schema) -> Result<()> {
        schema.drop_table("users")
    }
}

#[migrater::migration(
    version = 202612170002,
    depends_on = "create_users",
    transactional = true
)]
pub struct CreatePosts;

impl Change for CreatePosts {
    fn up(&self, schema: &mut Schema) -> Result<()> {
        schema.create_table("posts", |table| {
            table.id();
            table.big_integer("user_id").references("users", "id");
        })
    }

    fn down(&self, schema: &mut Schema) -> Result<()> {
        schema.drop_table("posts")
    }
}
```

The schema macro must produce an equivalent users operation. Define `id()` as an auto-incrementing big integer primary key and `string()` with a default bound of 255 for this comparison.

```rust
let users = schema! {
    create users {
        id: BigInt [primary, auto_increment],
        name: String(255) [required],
        email: String(255) [unique, required],
        password: String(255) [required],
        active: Boolean [default(true)],
        timestamps
    }
};
```

Keep I/O asynchronous and planning deterministic. The execution method consumes the plan and checks the target and history again while holding the lock.

```rust
let registry = register_migrations![CreateUsers, CreatePosts];
let snapshot = backend.read_snapshot().await?;
let report = Migrator::new(config, registry, backend, snapshot)
    .validate()?
    .plan()?
    .execute()
    .await?;
```

## Verification required for completion

| Test group | Passing evidence |
| --- | --- |
| Seven prototype regressions | Read-only status and idempotent apply, latest-batch rollback, failed second create with no partial history, failed fresh preserving data on SQLite, changed or missing history rejected, unmanaged tables protected, duplicate versions rejected. |
| Backend contract | SQLite, PostgreSQL, MySQL and MongoDB each pass real apply, status, rollback, refresh, fresh, seed, inspection, locking and recovery scenarios. Assert persisted data and history directly through an independent connection. |
| Failure guarantees | Transactional failures restore schema, data and history. Nontransactional failures leave accurate checkpoints and block unsafe retries. Invalid plans and refused destructive requests perform zero writes. |
| Portability | Installed commands work from a directory without `Cargo.toml`. Native runners and embedded apps match the same expected plans. Cross-backend comparisons use equivalent logical schemas and preserve explicit dialect differences. |
| Rust API | Handwritten implementations work with macros disabled. All four macro forms pass positive and negative fixtures. Invalid typestate transitions fail compilation. Generated examples compile and run. |
| Distribution | Clean installs obtain both binaries. Published libraries work without source-tree path dependencies. Quick starts and recovery instructions work from a fresh checkout. |

Run from the workspace root once the corresponding targets exist. The CI matrix must also run each single-driver build and the real-service tests described above.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo test --workspace --doc --all-features --locked
cargo check -p migrater --no-default-features --locked
cargo test -p migrater --no-default-features --features sqlite --locked
cargo doc --workspace --all-features --no-deps --locked
```

## Engineering references

- Use [The Rust Programming Language](https://doc.rust-lang.org/book/), [Rust By Example](https://doc.rust-lang.org/rust-by-example/), [the Rust Reference](https://doc.rust-lang.org/reference/) and [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/) for ownership, public contracts and diagnostics.
- Check [the macros chapter](https://doc.rust-lang.org/book/ch20-05-macros.html), [procedural macro rules](https://doc.rust-lang.org/reference/procedural-macros.html) and [The Little Book of Rust Macros](https://lukaswirth.dev/tlborm/) when implementing the four macro forms.
- Follow [The Cargo Book](https://doc.rust-lang.org/cargo/) for [external subcommands](https://doc.rust-lang.org/cargo/reference/external-tools.html#custom-subcommands) and [feature isolation](https://doc.rust-lang.org/cargo/reference/features.html). Use [The Async Book](https://rust-lang.github.io/async-book/) for async design. Consult [The Rustonomicon](https://doc.rust-lang.org/nomicon/) if a future change proposes unsafe code and document why safe alternatives fail before changing the policy.
- Check the database manuals for [SQLite transactions](https://www.sqlite.org/lang_transaction.html), [PostgreSQL locking](https://www.postgresql.org/docs/current/explicit-locking.html), [MySQL implicit commits](https://dev.mysql.com/doc/refman/8.4/en/implicit-commit.html) and [MongoDB transaction restrictions](https://www.mongodb.com/docs/manual/core/transactions-operations/). Record supported behavior in adapter tests.
