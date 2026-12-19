//! The recording process's run under its guardian
//! (`books/dev/src/explanation/design/recording.md`, "The recording process"): its token, its `ready`, the
//! video at its level, the wait for the guardian's end, and finishing in
//! one path for every end.

use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use verbatim_log::{self as log, Category};
use verbatim_process::recording::args::Level;
use verbatim_process::recording::link::RecorderStart;
use verbatim_recording::account::{Account, By, Join, Logs};
use verbatim_win32::token::Token;

use crate::finish::{GuardianExit, Running, finalize_logs, left, write_account};
use crate::video::{self, Started};

/// How long the video has to start before `ready` is set without it: with
/// the encoder's margin, within the guardian's 35 s wait for `ready`.
const VIDEO_START_LIMIT: Duration = Duration::from_secs(28);

/// The frame thread's start of its encoder and first write, after its
/// first frame.
const ENCODER_MARGIN: Duration = Duration::from_secs(5);

/// The processes' end after the guardian's: `TERMINATED_BOUND` (2 s) and
/// 3 s.
const PROCESSES_LIMIT: Duration = Duration::from_secs(5);

/// Records the run: returns once `recorder.jsonl` is written.
pub fn run(start: RecorderStart) -> Result<(), String> {
    let RecorderStart {
        folder,
        level,
        guardian,
        ready,
        video_running,
    } = start;
    let token = Token::take(&folder.join("recorder.jsonl.part"), true)
        .map_err(|error| format!("the folder's token could not be taken: {error}"))?;
    let capture = match level {
        Level::Detailed => None,
        Level::Video => Some(video::start(
            &folder,
            video_running,
            left(Instant::now(), VIDEO_START_LIMIT),
        )),
    };
    // The frame thread's own deadline bounds its first frame; the margin
    // is its encoder's start and first write.
    let capture = match capture {
        Some(mut capture) => {
            match capture.started(VIDEO_START_LIMIT.saturating_add(ENCODER_MARGIN)) {
                Ok(Started::Running) => Some(capture),
                Ok(Started::Failed(why)) => {
                    log::warning!(
                        Category::Recording,
                        why,
                        "the video did not start; recording without it"
                    );
                    Some(capture)
                }
                Err(RecvTimeoutError::Timeout) => {
                    log::warning!(
                        Category::Recording,
                        "the video did not start within 33 s; recording without it"
                    );
                    Some(capture)
                }
                Err(RecvTimeoutError::Disconnected) => {
                    log::warning!(
                        Category::Recording,
                        "the frame thread ended without saying it started; recording without video"
                    );
                    Some(capture)
                }
            }
        }
        None => None,
    };
    ready
        .set()
        .map_err(|error| format!("ready could not be set: {error}"))?;
    log::info!(
        Category::Recording,
        ?level,
        "the recording process is ready"
    );
    loop {
        match guardian.wait_exit(Duration::from_secs(3600)) {
            Ok(true) => break,
            Ok(false) => {}
            Err(error) => {
                return Err(format!(
                    "the guardian's end could not be waited on: {error}"
                ));
            }
        }
    }
    let ended = Instant::now();
    log::info!(
        Category::Recording,
        "the guardian has ended; the recording is finished"
    );
    let video_end = capture.map(crate::video::Capture::stop);
    let logs = finalize_logs(
        &folder,
        &GuardianExit::Held(&guardian),
        Running::WaitUntil(left(ended, PROCESSES_LIMIT)),
    )
    .unwrap_or_else(Logs::Failed);
    // Finishing has no bound: the video is stopped, the logs finalized and
    // sealed and the video joined, however long each takes.
    let join = match level {
        Level::Video => crate::join::join(&folder),
        Level::Detailed => Join::NotAtThisLevel,
    };
    let account = Account {
        by: By::Recorder {
            level: level.name().to_owned(),
            capture: video_end.map(|end| format!("{end:?}")),
        },
        logs,
        video: join,
    };
    write_account(token, &account, &folder.join("recorder.jsonl"))
}
