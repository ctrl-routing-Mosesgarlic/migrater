//! The project's migration runner. `cargo db` starts it through runner
//! protocol 1; it also runs directly: `cargo run -- migrate --dry-run`.
mod migrations;

fn main() -> std::process::ExitCode {
    migrater::runner::main(migrations::registry::all())
}
