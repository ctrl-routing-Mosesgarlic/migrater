use std::process::ExitCode;

fn main() -> ExitCode {
    match migrater_cli::parse(std::env::args_os()) {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => error.exit(),
    }
}
