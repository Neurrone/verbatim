//! `cargo xtask scenario replay [<name>...]`: replays scenarios' recordings,
//! and fails where Verbatim does not say what NVDA said.

// Unit tests may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]

use std::path::Path;
use std::process::{self, ExitCode};
use std::thread;
use std::time::Duration;

use verbatim_scenario::files::{self, Found};
use verbatim_scenario_replay::report::Run;

/// How long the replays may take, many times what they do.
const LIMIT: Duration = Duration::from_secs(20);

/// Ends the process once the replays have run for [`LIMIT`], since Core
/// never returns from a job that goes on for ever without waiting.
#[expect(
    clippy::disallowed_methods,
    reason = "paces the watchdog, which waits out the replays' limit"
)]
#[expect(
    clippy::exit,
    reason = "the watchdog's exit ends a replay stuck in a job that never returns, which \
              `main` cannot reach to return its failure"
)]
fn watchdog() {
    thread::sleep(LIMIT);
    println!("FAILED the next replay: a job goes on for ever without waiting");
    process::exit(1);
}

fn main() -> ExitCode {
    thread::spawn(watchdog);
    let names: Vec<String> = std::env::args().skip(1).collect();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let found = files::walk(&root).map_err(|problems| problems.join("\n"));
    match found.and_then(|found| chosen(found, &names)) {
        Ok(chosen) => {
            let mut passed = true;
            for (found, number) in chosen.iter().flat_map(|found| [(found, 1), (found, 2)]) {
                let ran = Run::replay(&root, found, number);
                passed &= ran.is_ok();
                let (Ok(text) | Err(text)) = ran;
                print!("{text}");
            }
            if passed {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(error) => {
            eprintln!("scenario replay: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The scenarios named, or every one that has recordings.
fn chosen(mut found: Vec<Found>, names: &[String]) -> Result<Vec<Found>, String> {
    if names.is_empty() {
        found.retain(|found| found.folder().exists());
        return Ok(found);
    }
    let unknown = |name: &&String| !found.iter().any(|found| found.scenario.name == **name);
    if let Some(name) = names.iter().find(unknown) {
        return Err(format!("no scenario is named {name}"));
    }
    found.retain(|found| names.contains(&found.scenario.name));
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_none_named_every_scenario_that_has_recordings_is_replayed() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let found = files::walk(&root).expect("every scenario parses");
        let mut recorded = found.clone();
        recorded.retain(|found| found.folder().join(files::WORLDS[0]).exists());
        let chosen = chosen(found, &[]).expect("none is unknown");
        let names = |found: Vec<Found>| Vec::from_iter(found.into_iter().map(|f| f.scenario.name));
        assert_eq!(names(chosen), names(recorded));
    }
}
