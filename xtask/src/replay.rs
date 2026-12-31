//! The commands that are programs of their own, each run through cargo with the
//! arguments given: `cargo xtask scenario replay [<name>...]` is
//! `verbatim-scenario-replay`, the recording database's are
//! `verbatim-recording-db`, and those that need the end-to-end suite are
//! [`E2E_COMMANDS`]. So xtask itself builds none of Core or the suite, which keeps
//! its own build, and the documentation job's, small.

use std::process::{Command, ExitCode};

/// The program of the commands that need the end-to-end suite or a Verbatim that
/// runs.
pub const E2E_COMMANDS: &str = "verbatim-e2e-commands";

/// Cargo's arguments that run the program `package` with `args`.
#[must_use]
pub fn command(package: &str, args: &[String]) -> Vec<String> {
    let run = ["run", "--quiet", "--package", package, "--"].map(str::to_owned);
    run.into_iter().chain(args.iter().cloned()).collect()
}

/// Runs the program `package` through cargo with `args`, and exits as it does:
/// asked to be quiet, cargo adds no line of its own where the program fails.
pub fn run(package: &str, args: &[String]) -> ExitCode {
    let status = Command::new(env!("CARGO"))
        .args(command(package, args))
        .status();
    match status {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(status) => ExitCode::from(u8::try_from(status.code().unwrap_or(1)).unwrap_or(1)),
        Err(error) => {
            eprintln!("xtask: could not run cargo: {error}");
            ExitCode::FAILURE
        }
    }
}
