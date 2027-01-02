//! The commands of `cargo xtask` that need the end-to-end suite
//! (`verbatim-e2e`) or speak to a Verbatim that runs, each named and given its
//! arguments as `cargo xtask` was. `cargo xtask` runs this program through cargo
//! (`xtask/src/replay.rs`), so that its other commands, `check` and `ci` among
//! them, build none of the suite; it is a package of its own because the
//! suite's tests, which it runs through cargo, would otherwise build it again
//! while it runs, which Windows refuses. GitHub's jobs that have it built start it by
//! its path. The usage of its commands is in `xtask/src/main.rs`. What a command
//! starts ends with it (`xtask::contain`).
//!
//! Tier: tool, on Windows alone. Each command runs on the main thread.

#![cfg_attr(test, allow(clippy::wildcard_enum_match_arm))]
// Its commands poll external processes and pace measurements.
// A developer's tool, never shipped or run by Verbatim, held to the
// test code's rules.
#![allow(
    unsafe_code,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::disallowed_methods,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::map_err_ignore,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

mod agent;
mod batch_lock;
mod group;
mod label;
mod local_e2e;
mod notepads;
mod nvda;
mod perf;
mod reload_rules;
mod scenario;
mod trace;

use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or_default();
    // Its own job, inside xtask's where xtask started it.
    if let Err(error) = xtask::contain::this_process() {
        eprintln!("could not place this command in a job: {error}");
        return ExitCode::FAILURE;
    }
    match args.first().map(String::as_str) {
        Some("trace") => trace::run(rest),
        Some("nvda") => nvda::run(rest),
        Some("scenario") => scenario::run(rest),
        Some("e2e") => local_e2e::run(rest),
        Some("e2e-group") => group::run(rest),
        Some("e2e-cut-short") => cut_short(),
        Some("windows-terminal") => unpack(&verbatim_e2e::windows_terminal::RELEASE),
        Some("vlc") => unpack(&verbatim_e2e::vlc::RELEASE),
        Some("reload-rules") => reload_rules::run(rest),
        _ => {
            eprintln!("verbatim-e2e-commands: run `cargo xtask` for its commands");
            ExitCode::from(2)
        }
    }
}

/// Keeps the recording of the scenario's run that was cut short, if one was.
fn cut_short() -> ExitCode {
    match verbatim_e2e::cut_short::keep_left() {
        Ok(Some(scenario)) => {
            println!("{scenario} was cut short; its recording is with its artifacts");
            ExitCode::SUCCESS
        }
        Ok(None) => {
            println!("no scenario's run was cut short");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("could not keep the recording of a run cut short: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Downloads, checks, and unpacks a program's pinned release into the
/// runner-direct stage, as the first run that needs it would: CI runs it as a
/// step of its own, so a failed download is reported before a scenario starts.
fn unpack(release: &verbatim_e2e::portable::Release) -> ExitCode {
    let stage = verbatim_e2e::scenario::stage_directory();
    match verbatim_e2e::portable::prepare(release, &stage) {
        Ok(folder) => {
            println!(
                "{} {} is ready, in portable mode, in {}",
                release.name,
                release.version,
                folder.display()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!(
                "could not prepare {} {}: {error}",
                release.name, release.version
            );
            ExitCode::FAILURE
        }
    }
}
