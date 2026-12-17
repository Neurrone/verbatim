//! `verbatim-recorder.exe`, the recording process (`docs/design/recording.md`,
//! section 7.3): started by the guardian, only when a run records, outside
//! any job of the guardian's, it holds the folder's token, copies the
//! screen into ffmpeg at the `video` level, waits for the guardian's end,
//! then finalizes and seals every log, joins the video with Core's sound
//! files, and writes `recorder.jsonl`. Run as `--finalize <folder>`, it
//! finishes a folder left unfinalized, without waiting.

#![deny(unsafe_code)]

mod ffmpeg;
mod finish;
mod join;
mod record;
mod video;

use std::process::ExitCode;

use verbatim_log::Category;
use verbatim_process::log;
use verbatim_process::recording::link::RecorderCommand;
use verbatim_process::report_error;
use verbatim_recording::recorder;

fn main() -> ExitCode {
    // A panic on any thread ends the process: a frame thread that died
    // would leave `video_running` set with no video (section 7.3).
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
    if let Err(error) = log::start(log::ProcessName::recorder(), None, log::Chosen::from_env()) {
        report_error!("the recording process cannot start its log: {error}");
        return ExitCode::FAILURE;
    }
    let done = match command {
        RecorderCommand::Record(start) => record::run(start),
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
