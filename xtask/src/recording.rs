//! `cargo xtask recording seal <folder>`: a run recording's logs merged
//! into one file, `<folder>/recording.jsonl`, by the order sealing keeps
//! (`books/dev/src/reference/crates/verbatim-recording.md`, "Sealing").

use std::path::Path;
use std::process::ExitCode;

/// `cargo xtask recording seal <folder>`.
pub fn run(args: &[String]) -> ExitCode {
    let [verb, folder] = args else {
        eprintln!("usage: cargo xtask recording seal <folder>");
        return ExitCode::from(2);
    };
    if verb != "seal" {
        eprintln!("usage: cargo xtask recording seal <folder>");
        return ExitCode::from(2);
    }
    match seal(Path::new(folder)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask recording: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Seals `folder` into its `recording.jsonl`, naming each log that was not
/// finalized.
fn seal(folder: &Path) -> Result<(), String> {
    let loaded =
        verbatim_recording::load::load_folder(folder).map_err(|error| error.to_string())?;
    let sealed = verbatim_recording::seal::seal(&loaded).map_err(|error| error.to_string())?;
    let path = folder.join("recording.jsonl");
    std::fs::write(&path, &sealed.text).map_err(|error| format!("{}: {error}", path.display()))?;
    for log in &sealed.unfinalized {
        println!("xtask recording: {log}'s log was not finalized");
    }
    println!("xtask recording: sealed {}", path.display());
    Ok(())
}
