//! The recording process's run under its guardian:
//! its token, its `ready`, the
//! video at its level, the logs followed until the recording's stop or the guardian's end, and
//! finishing in one path for every end.

use std::path::Path;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use verbatim_log::{self as log, Category};
use verbatim_process::guardian::job::ProcessHandle;
use verbatim_process::recording::args::RecordingLevel;
use verbatim_process::recording::link::{RecorderStart, RecordingEnd, wait_end};
use verbatim_process::scheduling::{ThreadPriority, prioritize_role};
use verbatim_process::signal::Signal;
use verbatim_recording::account::{By, Join};
use verbatim_recording::video::VideoEnd;
use verbatim_recording_db::FolderState;
use verbatim_win32::token::Token;

use crate::finish::{Following, GuardianExit, Running, finalize_folder, finish, left};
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

/// How long the logs' files wait for the next look at them, from the last one's end
/// (Dickson, 2026-12-23): Windows does not tell of a file that grows while its writer
/// holds it open.
pub const LOOK_EVERY: Duration = Duration::from_secs(5);

/// Writes what the logs in `folder` hold into its database as they grow, a look `every`
/// so long, below normal priority, so that it takes no processor from who works, until the recording ends.
/// Gives how it ended with how far it got; none where the folder's state is still to be judged.
fn follow(
    folder: &Path,
    stop: &Signal,
    guardian: &ProcessHandle,
    every: Duration,
) -> std::io::Result<(RecordingEnd, Option<Following>)> {
    let mut following = match FolderState::of(folder) {
        Ok(FolderState::Unsealed(folder)) => Some(Following::begin(folder)),
        Ok(FolderState::Sealed(_)) | Err(_) => None,
    };
    // The thread's own: the process's would hold back the video and its encoder.
    prioritize_role("recording follower", ThreadPriority::BelowNormal);
    let end = loop {
        let writes = following.as_mut().filter(|following| following.writes());
        // One that writes no more has nothing to wake for.
        let within = writes.as_ref().map_or(Duration::MAX, |_| every);
        if let Some(end) = wait_end(stop, guardian, within)? {
            break end;
        }
        if let Some(following) = writes {
            // An error is met again by the wait above.
            following.look(|| !matches!(wait_end(stop, guardian, Duration::ZERO), Ok(None)));
            if !following.writes() {
                log::warning!(
                    Category::Recording,
                    "the database could not be written; the recording goes on in its logs"
                );
            }
        }
    };
    prioritize_role("recording follower", ThreadPriority::Normal);
    Ok((end, following))
}

/// Records the run, looking at the logs `every` so long: returns once `recorder.jsonl` is
/// written.
pub fn run(start: RecorderStart, every: Duration) -> Result<(), String> {
    let RecorderStart {
        folder,
        level,
        guardian,
        ready,
        video_running,
        stop,
    } = start;
    let token = Token::take(&folder.join("recorder.jsonl.part"), true)
        .map_err(|error| format!("the folder's token could not be taken: {error}"))?;
    let capture = match level {
        RecordingLevel::Detailed => None,
        RecordingLevel::Video => Some(video::start(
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
    let (end, following) = follow(&folder, &stop, &guardian, every)
        .map_err(|error| format!("the recording's end could not be waited on: {error}"))?;
    let running = match end {
        RecordingEnd::Stopped => Running::Stopped,
        RecordingEnd::GuardianEnded => Running::WaitUntil(left(Instant::now(), PROCESSES_LIMIT)),
    };
    log::info!(Category::Recording, ?end, "the recording is finished");
    let video_end = capture.map(crate::video::Capture::stop);
    let exit = GuardianExit::Held(&guardian);
    let finalized = match following {
        Some(following) => following.finish(&exit, running),
        None => finalize_folder(&folder, &exit, running)?,
    };
    let by = By::Recorder {
        level: level.name().to_owned(),
        capture: video_end.map(|end| end.unwrap_or_else(VideoEnd::Failed)),
    };
    // Finishing has no bound: the video is stopped and joined and the logs
    // finalized and sealed, however long each takes.
    finish(finalized, token, by, |folder, cores| match level {
        RecordingLevel::Video => crate::join::join(folder, cores),
        RecordingLevel::Detailed => Join::NotAtThisLevel,
    })
}
