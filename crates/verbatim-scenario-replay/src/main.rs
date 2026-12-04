//! `cargo xtask scenario replay [<name>...]`: replays scenarios' recordings,
//! and fails where Verbatim does not say what NVDA said.

use std::path::Path;
use std::process::{self, ExitCode};
use std::thread;
use std::time::Duration;

use verbatim_scenario::files::{self, Found};
use verbatim_scenario_replay::report::Run;

/// The scenarios left out when none is named.
const LEFT_OUT: [&str; 2] = ["review_word", "say_all_in_notepad"];

/// How long the replays may take, many times what they do.
const LIMIT: Duration = Duration::from_secs(20);

fn main() -> ExitCode {
    // Core never returns from a job that goes on for ever without waiting.
    thread::spawn(|| {
        thread::sleep(LIMIT);
        println!("FAILED the next replay: a job goes on for ever without waiting");
        process::exit(1);
    });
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
        for name in LEFT_OUT {
            println!("left out {name}: no command keeps its keys yet");
        }
        found.retain(|found| !LEFT_OUT.contains(&&*found.scenario.name));
        return Ok(found);
    }
    let unknown = |name: &&String| !found.iter().any(|found| found.scenario.name == **name);
    if let Some(name) = names.iter().find(unknown) {
        return Err(format!("no scenario is named {name}"));
    }
    found.retain(|found| names.contains(&found.scenario.name));
    Ok(found)
}
