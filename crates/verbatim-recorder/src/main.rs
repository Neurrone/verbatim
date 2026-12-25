//! `verbatim-recorder.exe`, the recording process: started by the guardian, only when a run records, outside
//! any job of the guardian's, it holds the folder's token, copies the
//! screen into ffmpeg at the `video` level, follows the logs into the database until the
//! recording's stop or the guardian's end, then finalizes every log, joins the video with Core's sound files, seals
//! the folder, and writes `recorder.jsonl`. Run as `--finalize <folder>`, it
//! finishes a folder left unfinished, without waiting, and fails where the
//! folder could not be sealed.
//!
//! Tier: Windows-specific. The recording process runs outside every job of the guardian's, so that it outlives the guardian, with the guardian's process, the `ready` and `video_running` events and `stop` as inherited handles; its threads are the main thread and the video's frame thread. Its code is safe but for taking the inherited handles at the start of `main`. Start reading at `record.rs` (the run under a guardian) and `finish.rs`.
//!
//! - It takes the folder's token, `recorder.jsonl.part`, opened with no sharing; one path serves every end: stop the video, finalize the logs, within 5 s of the processes' ends, or at a stop without waiting for them, join the video, seal the folder, whose database lists the video, and write its account into the token and rename it `recorder.jsonl`. Its finishing has no bound. A folder it did not finish holds everything still, and `--finalize` takes the same path; one sealed already, which `verbatim_recording_db::FolderState` tells before any log is read, has only the files its database holds deleted.
//! - The logs are followed as they grow, from the main thread below normal priority: a look every 5 s reads each file on from where the last left it into the database's part (`finish.rs`, `Following`), and the end reads the rest by the same reader, as `--finalize` reads a folder nobody followed. A look never reads past a stop, and judges nothing. Until the end the logs' files are the recording and the part is of no use; a database that cannot be written ends the following and keeps every file.
//! - Each log is read on its own, once, and written into the database as it is read, so no line of a recording is held, and one that cannot be read is named in the account as refused and leaves the others to be finalized.
//! - Each video slot is due at its number's time from the start, so a late frame delays no later one.
//! - ffmpeg runs in a kill-on-close job of its own. `recorder.jsonl` is one `verbatim_recording::account::Account`, which the end-to-end harness reads through the same type.

#![cfg_attr(test, allow(clippy::wildcard_enum_match_arm))]
#![deny(unsafe_code)]

#[cfg(test)]
mod allocated;
mod encoder;
mod ffmpeg;
mod finish;
mod join;
mod record;
mod video;

use std::process::ExitCode;
use std::time::Duration;

use verbatim_log::Category;
use verbatim_process::log;
use verbatim_process::recording::link::{RecorderCommand, RecorderStart};
use verbatim_process::report_error;
use verbatim_process::start_fault;
use verbatim_recording::recorder;

/// A debug build's start fault, under `recorder:`.
#[derive(Clone, Copy)]
enum Fault {
    /// `hold`: the recording process is not ready while its guardian runs, so that a
    /// test puts what it likes before that.
    Hold,
    /// `look-often`: it looks at the logs again at once, so that a test meets one that
    /// has read some.
    LookOften,
}

/// How long the logs wait for each next look, by `start`'s fault.
fn look_every(start: &RecorderStart) -> Result<Duration, String> {
    let faults = [("hold", Fault::Hold), ("look-often", Fault::LookOften)];
    match start_fault::read(start_fault::Taker::Recorder, &faults)? {
        None => Ok(record::LOOK_EVERY),
        Some(Fault::LookOften) => Ok(Duration::from_millis(1)),
        Some(Fault::Hold) => match start.guardian.wait_exit(Duration::MAX) {
            Ok(_) => Err("its fault held it until its guardian ended".to_owned()),
            Err(error) => Err(format!("its guardian cannot be waited for: {error}")),
        },
    }
}

fn main() -> ExitCode {
    // A panic on any thread ends the process: a frame thread that died
    // would leave `video_running` set with no video.
    std::panic::set_hook(Box::new(|info| {
        log::write_panic_line(info);
        std::process::abort();
    }));
    if let Err(error) = verbatim_process::clock::start() {
        report_error!("the recording process cannot read the run's clock: {error}");
        return ExitCode::FAILURE;
    }
    let arguments: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    #[expect(
        unsafe_code,
        reason = "the inherited handles are taken once, before any thread starts"
    )]
    // SAFETY: first in `main`, before any thread: the handles named are
    // the guardian's, inherited for this process alone.
    let command = unsafe { RecorderCommand::parse(&arguments) };
    let command = match command {
        Ok(command) => command,
        Err(refused) => {
            report_error!("verbatim-recorder: {refused}");
            return ExitCode::FAILURE;
        }
    };
    log::start(log::ProcessName::recorder(), None, log::Chosen::from_env());
    let done = match command {
        RecorderCommand::Record(start) => {
            look_every(&start).and_then(|every| record::run(start, every))
        }
        RecorderCommand::Finalize(folder) => finish::finalize_command(&folder),
    };
    let code = match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            verbatim_log::error!(Category::Recording, why, "the recording process failed");
            ExitCode::FAILURE
        }
    };
    log::finish(recorder::quit());
    code
}
