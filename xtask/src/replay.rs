//! `cargo xtask scenario replay [<name>...]` runs `verbatim-scenario-replay`,
//! and the
//! recording database's commands run `verbatim-recording-db`, each with the
//! arguments given, so xtask itself builds none of Core, nor does the end-to-end
//! harness it links, which runs the same program for a dump: that keeps
//! its own build, and the documentation job's, small.

use std::process::{Command, ExitCode};

/// Cargo's arguments that run the program `package` with `args`.
pub fn command(package: &str, args: &[String]) -> Vec<String> {
    let run = ["run", "--quiet", "--package", package, "--"].map(str::to_owned);
    run.into_iter().chain(args.iter().cloned()).collect()
}

/// Runs the program `package` through cargo with `args`, and exits as it does.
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
