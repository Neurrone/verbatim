//! `cargo xtask recording print <path>`: says in words which extra files a
//! sealed recording has and whether each lies beside it, then writes its
//! view `lines` as JSON Lines, for jq. The words go to the standard error,
//! so that the standard output holds JSON alone.
//! `cargo xtask recording batches <path>...` lists the batches of UI Automation
//! calls a remote program would have shortened most (`batches.rs`).
//! `cargo xtask recording focus <path>...` lists the focus events (`focus.rs`).
//! A path is the database, or the folder that holds it.

#![cfg_attr(test, allow(clippy::wildcard_enum_match_arm))]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (verb, paths) = match args.split_first() {
        Some((verb, paths)) if !paths.is_empty() => (verb.as_str(), paths),
        _ => {
            eprintln!(
                "usage: verbatim-recording-db print <recording.sqlite or its folder>, or batches or focus <the same>..."
            );
            return ExitCode::FAILURE;
        }
    };
    let databases: Vec<PathBuf> = paths.iter().map(|path| database(Path::new(path))).collect();
    match (verb, databases.as_slice()) {
        ("print", [database]) => print(database),
        ("batches" | "focus", databases) => {
            let list = if verb == "focus" {
                verbatim_recording_db::print_focus
            } else {
                verbatim_recording_db::print_batches
            };
            match list(databases, &mut std::io::stdout().lock()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            eprintln!("{verb:?} is not print of one recording, nor batches or focus of some");
            ExitCode::FAILURE
        }
    }
}

/// The database a recording's path names.
fn database(path: &Path) -> PathBuf {
    if path.is_dir() {
        path.join(verbatim_recording_db::DATABASE)
    } else {
        path.to_path_buf()
    }
}

fn print(database: &Path) -> ExitCode {
    let listed = verbatim_recording_db::print_files(database, &mut std::io::stderr().lock());
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());
    let printed = listed.and_then(|()| verbatim_recording_db::print_lines(database, &mut out));
    match printed.and_then(|()| out.flush().map_err(verbatim_recording_db::LoadDbError::Out)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}: {error}", database.display());
            ExitCode::FAILURE
        }
    }
}
