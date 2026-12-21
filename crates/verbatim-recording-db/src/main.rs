//! `cargo xtask recording print <path>`: says in words which extra files a
//! sealed recording has and whether each lies beside it, then writes its
//! view `lines` as JSON Lines, for jq. The words go to the standard error,
//! so that the standard output holds JSON alone.
//! The path is the database, or the folder that holds it.

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [verb, path] = args.as_slice() else {
        eprintln!("usage: verbatim-recording-db print <recording.sqlite or its folder>");
        return ExitCode::FAILURE;
    };
    if verb != "print" {
        eprintln!("{verb:?} is no command: the one command is print");
        return ExitCode::FAILURE;
    }
    let path = Path::new(path);
    let database = if path.is_dir() {
        path.join(verbatim_recording_db::DATABASE)
    } else {
        path.to_path_buf()
    };
    let listed = verbatim_recording_db::print_files(&database, &mut std::io::stderr().lock());
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());
    let printed = listed.and_then(|()| verbatim_recording_db::print_lines(&database, &mut out));
    match printed.and_then(|()| out.flush().map_err(verbatim_recording_db::LoadDbError::Out)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}: {error}", database.display());
            ExitCode::FAILURE
        }
    }
}
