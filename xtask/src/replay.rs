//! `cargo xtask replay <flight-recorder.jsonl> [--from <line>] [--to
//! <line>]` runs `verbatim-replay` (`books/dev/src/reference/crates/verbatim-replay.md`), and
//! `cargo xtask scenario replay [<name>...]` runs `verbatim-scenario-replay`
//! (`books/dev/src/reference/crates/verbatim-scenario-replay.md`), each with
//! the arguments given, so xtask itself builds none of Core, which keeps
//! its own build, and the documentation job's, small.

use std::process::{Command, ExitCode};

/// Runs the program `package` through cargo with `args`, and exits as it does.
pub fn run(package: &str, args: &[String]) -> ExitCode {
    let status = Command::new(env!("CARGO"))
        .args(["run", "--quiet", "--package", package, "--"])
        .args(args)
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
