use std::process::ExitCode;

fn main() -> ExitCode {
    migrater_cli::run(std::env::args_os())
}
