//! The frame thread (`docs/design/recording.md`, section 7.5): it
//! duplicates the screen, takes the first frame with a present time as
//! the video start, feeds ffmpeg one frame a slot on the shared clock,
//! writes `video.jsonl`, sets `video_running` while the video runs, and
//! resets it first whenever the video stops. Its slots wait on an
//! [`Alarm`], a high-resolution timer, which a stop wakes at once.

use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError};
use std::time::{Duration, Instant};

use verbatim_process::KillOnClose;
use verbatim_process::alarm::Alarm;
use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_process::guardian::page::Signal;
use verbatim_recording::video::{VideoEnd, VideoLine, line_text};
use verbatim_win32::duplication::Duplication;

/// Frames a second.
const RATE: u32 = 15;

/// [`RATE`], to divide by.
#[expect(clippy::as_conversions, reason = "a u32 widens to u64, in a constant")]
const RATE_DIVISOR: std::num::NonZeroU64 = std::num::NonZeroU64::new(RATE as u64).unwrap();

/// The instant `wait` from now.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "a wait of at most 30 s from now is far inside Instant's range"
)]
fn after(wait: Duration) -> Instant {
    Instant::now() + wait
}

/// ffmpeg's bound to exit once its input closes, then its bound once
/// ended (section 7.5).
const FFMPEG_CLOSE: Duration = Duration::from_secs(12);
const FFMPEG_KILLED: Duration = Duration::from_secs(8);

/// The stop's wait for the frame thread's end: ffmpeg's two bounds and
/// 5 s of margin, the 25 s the recording process's bound allows it.
const STOP_LIMIT: Duration = Duration::from_secs(25);

/// How the video's start went, told once.
#[derive(Debug)]
pub enum Started {
    /// The first frame is in ffmpeg and `video_running` is set.
    Running,
    /// It did not start, and why.
    Failed(String),
}

/// The main thread's end of the frame thread.
pub struct Capture {
    /// The start's one report, until it is waited for.
    started: Option<Receiver<Started>>,
    stop: Sender<()>,
    /// The frame thread's alarm, woken with the stop.
    alarm: Option<Arc<Alarm>>,
    ended: Receiver<VideoEnd>,
}

impl Capture {
    /// Waits up to `limit` for the start's report, once: the report's
    /// channel is dropped after, so a frame thread that reports later is
    /// refused rather than left waiting for a reader.
    pub fn started(&mut self, limit: Duration) -> Result<Started, RecvTimeoutError> {
        match self.started.take() {
            Some(started) => started.recv_timeout(limit),
            None => Err(RecvTimeoutError::Disconnected),
        }
    }

    /// Stops the video and waits for its end, within ffmpeg's two bounds
    /// and a margin: how it ended, as `video.jsonl` holds it.
    pub fn stop(self) -> Result<VideoEnd, String> {
        let _ = self.stop.send(());
        if let Some(alarm) = &self.alarm {
            alarm.wake();
        }
        match self.ended.recv_timeout(STOP_LIMIT) {
            Ok(end) => Ok(end),
            Err(RecvTimeoutError::Timeout) => {
                Err("the frame thread did not end in time".to_owned())
            }
            Err(RecvTimeoutError::Disconnected) => {
                Err("the frame thread ended with no end".to_owned())
            }
        }
    }
}

/// Starts the frame thread over `folder`; it owns `video_running`. Its
/// first frame must be presented by `deadline`. It says it started through
/// a channel with no room, so that the start is given only to a receiver
/// still waiting for it: once the recording process has stopped waiting
/// and set `ready`, a late start is refused, and no video starts after
/// `ready`.
pub fn start(folder: &Path, video_running: Signal, deadline: Instant) -> Capture {
    let (started, started_rx) = mpsc::sync_channel(0);
    let (stop, stop_rx) = mpsc::channel();
    let (ended, ended_rx) = mpsc::channel();
    let folder = folder.to_owned();
    let alarm = match Alarm::new() {
        Ok(alarm) => Arc::new(alarm),
        Err(error) => {
            let why = format!("the slot timer could not be made: {error}");
            // Told at once, on this thread, through a channel with room.
            let (failed, failed_rx) = mpsc::sync_channel(1);
            let _ = failed.send(Started::Failed(why.clone()));
            drop(started);
            let _ = ended.send(VideoEnd::NotStarted(why));
            return Capture {
                started: Some(failed_rx),
                stop,
                alarm: None,
                ended: ended_rx,
            };
        }
    };
    let slots = Arc::clone(&alarm);
    let spawned = std::thread::Builder::new()
        .name("verbatim-frames".to_owned())
        .spawn(move || {
            let end = frames(
                &folder,
                &video_running,
                &started,
                (&stop_rx, &slots),
                deadline,
            );
            let _ = ended.send(end);
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "the frame thread could not start");
    }
    Capture {
        started: Some(started_rx),
        stop,
        alarm: Some(alarm),
        ended: ended_rx,
    }
}

/// `video.jsonl`, appended line by line.
struct Lines(File);

impl Lines {
    fn write(&mut self, line: &VideoLine) {
        match line_text(line) {
            Ok(text) => {
                if let Err(error) = self.0.write_all(text.as_bytes()) {
                    tracing::warn!(%error, "a video line could not be written");
                }
            }
            Err(error) => tracing::warn!(%error, "a video line could not be encoded"),
        }
    }
}

/// The capture's ffmpeg, in its own job.
struct Encoder {
    child: Child,
    input: Option<ChildStdin>,
    _job: KillOnClose,
}

/// The frame thread: its end, written as `video.jsonl`'s last line.
fn frames(
    folder: &Path,
    running: &Signal,
    started: &SyncSender<Started>,
    stop: (&Receiver<()>, &Alarm),
    deadline: Instant,
) -> VideoEnd {
    let lines = OpenOptions::new()
        .create_new(true)
        .append(true)
        .open(folder.join("video.jsonl"));
    let mut lines = match lines {
        Ok(file) => Lines(file),
        Err(error) => {
            let why = format!("video.jsonl could not be created: {error}");
            let _ = started.send(Started::Failed(why.clone()));
            return VideoEnd::NotStarted(why);
        }
    };
    let (end, frames) = match capture(folder, running, started, stop, &mut lines, deadline) {
        Ok(ended) => ended,
        Err((end, frames)) => {
            if let VideoEnd::NotStarted(why) = &end {
                let _ = started.send(Started::Failed(why.clone()));
            }
            (end, frames)
        }
    };
    if let Err(error) = running.reset() {
        tracing::warn!(%error, "video_running could not be reset");
    }
    lines.write(&VideoLine::VideoEnd {
        frames,
        how: end.clone(),
    });
    end
}

/// The capture: its end and the frames written.
fn capture(
    folder: &Path,
    running: &Signal,
    started: &SyncSender<Started>,
    (stop, alarm): (&Receiver<()>, &Alarm),
    lines: &mut Lines,
    deadline: Instant,
) -> Result<(VideoEnd, u64), (VideoEnd, u64)> {
    let not_started = |why: String| (VideoEnd::NotStarted(why), 0);
    let mut duplication = Duplication::new().map_err(|error| not_started(error.to_string()))?;
    let (width, height) = duplication.size;
    let mut frame = vec![0_u8; width.saturating_mul(height).saturating_mul(4)];
    let interval = 1_000_000 / RATE_DIVISOR;
    // The first frame with a present time is the video start.
    let present = loop {
        if stop.try_recv().is_ok() {
            return Err(not_started("stopped before its first frame".to_owned()));
        }
        match duplication.take_newest(&mut frame) {
            Ok(Some(present)) => break present,
            Ok(None) if Instant::now() < deadline => {
                alarm.set(after(Duration::from_micros(interval)));
                alarm.wait();
            }
            Ok(None) => {
                return Err(not_started(
                    "no frame was presented by the start's deadline".to_owned(),
                ));
            }
            Err(error) => return Err(not_started(error.to_string())),
        }
    };
    let at = shared_clock(present).ok_or_else(|| {
        not_started(format!(
            "a present time of {present} reads before the counter's start"
        ))
    })?;
    let size = u32::try_from(width)
        .and_then(|across| u32::try_from(height).map(|down| (across, down)))
        .map_err(|error| {
            not_started(format!(
                "a screen of {width} by {height} is too large: {error}"
            ))
        })?;
    let mut encoder = encoder(folder, (width, height)).map_err(not_started)?;
    if let Err(error) = write_frame(&mut encoder, &frame) {
        return Err(not_started(error));
    }
    // Set before the recording process hears of the start, since it sets
    // `ready` as it hears, and the guardian reads `video_running` then.
    if let Err(error) = running.set() {
        tracing::warn!(%error, "video_running could not be set");
    }
    if started.send(Started::Running).is_err() {
        if let Err(error) = running.reset() {
            tracing::warn!(%error, "video_running could not be reset");
        }
        return Err(not_started(
            "the recording process had stopped waiting for the video's start".to_owned(),
        ));
    }
    lines.write(&VideoLine::VideoStart {
        at,
        rate: RATE,
        width: size.0,
        height: size.1,
    });
    let mut written: u64 = 1;
    let mut slot: u64 = 1;
    loop {
        let due = at.saturating_add(slot.saturating_mul(1_000_000) / RATE_DIVISOR);
        let now = verbatim_process::clock::now_us();
        alarm.set(after(Duration::from_micros(due.saturating_sub(now))));
        alarm.wait();
        match stop.try_recv() {
            Ok(()) | Err(TryRecvError::Disconnected) => break,
            Err(TryRecvError::Empty) => {}
        }
        if let Err(error) = duplication.take_newest(&mut frame) {
            return Err(close(encoder, written, Some(error.to_string()), running));
        }
        if let Err(error) = write_frame(&mut encoder, &frame) {
            return Err(close(encoder, written, Some(error), running));
        }
        written = written.saturating_add(1);
        let late = verbatim_process::clock::now_us().saturating_sub(due);
        if late > interval {
            lines.write(&VideoLine::VideoLate { slot, late });
        }
        slot = slot.saturating_add(1);
    }
    Ok(close(encoder, written, None, running))
}

/// Resets `video_running`, closes ffmpeg's input, waits for its exit
/// within its bound and ends it past that: how the video ended.
fn close(
    mut encoder: Encoder,
    frames: u64,
    failed: Option<String>,
    running: &Signal,
) -> (VideoEnd, u64) {
    if let Err(error) = running.reset() {
        tracing::warn!(%error, "video_running could not be reset");
    }
    drop(encoder.input.take());
    let process = ProcessHandle::open(encoder.child.id(), Access::WatchAndEnd);
    let exited = match &process {
        Ok(process) => match process.wait_exit(FFMPEG_CLOSE) {
            Ok(exited) => exited,
            Err(error) => {
                tracing::warn!(%error, "ffmpeg's exit could not be waited for; it is ended");
                false
            }
        },
        Err(error) => {
            tracing::warn!(%error, "ffmpeg could not be opened to wait; it is ended");
            false
        }
    };
    let how = if exited {
        match failed {
            Some(why) => VideoEnd::Failed(why),
            None => VideoEnd::Closed,
        }
    } else {
        let _ = encoder.child.kill();
        if let Ok(process) = &process {
            let _ = process.wait_exit(FFMPEG_KILLED);
        }
        match failed {
            Some(why) => VideoEnd::Failed(format!("{why}; ffmpeg was ended")),
            None => VideoEnd::Killed,
        }
    };
    let _ = encoder.child.try_wait();
    (how, frames)
}

/// Writes one frame to ffmpeg.
fn write_frame(encoder: &mut Encoder, frame: &[u8]) -> Result<(), String> {
    let Some(input) = encoder.input.as_mut() else {
        return Err("ffmpeg's input is closed".to_owned());
    };
    input
        .write_all(frame)
        .map_err(|error| format!("writing a frame to ffmpeg failed: {error}"))
}

/// A present time on the performance counter, in microseconds on the
/// shared clock; none for a negative reading, which no counter gives.
fn shared_clock(present: i64) -> Option<u64> {
    let count = u128::try_from(present).ok()?;
    let frequency = std::num::NonZeroU128::from(verbatim_process::clock::frequency());
    let us = u64::try_from(count.saturating_mul(1_000_000) / frequency).ok()?;
    Some(verbatim_process::clock::offset().saturating_add(us))
}

/// Starts ffmpeg encoding raw frames of `size` at 15 a second into
/// `video-capture.mp4`, its log in `video-capture.log`, in its own job.
fn encoder(folder: &Path, (width, height): (usize, usize)) -> Result<Encoder, String> {
    let log = File::create(folder.join("video-capture.log"))
        .map_err(|error| format!("video-capture.log could not be created: {error}"))?;
    let output: PathBuf = folder.join("video-capture.mp4");
    let rate = RATE.to_string();
    let job =
        KillOnClose::new().map_err(|error| format!("ffmpeg's job could not be made: {error}"))?;
    let mut child = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-nostats",
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "bgra",
            "-video_size",
        ])
        .arg(format!("{width}x{height}"))
        .args(["-framerate", &rate, "-i", "pipe:0"])
        // libx264's 4:2:0 output needs even dimensions; a fragment at each
        // keyframe, one a second, so a killed encoder loses at most its last.
        .args([
            "-vf",
            "scale=trunc(iw/2)*2:trunc(ih/2)*2",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-tune",
            "zerolatency",
            "-crf",
            "28",
            "-pix_fmt",
            "yuv420p",
            "-g",
            &rate,
            "-movflags",
            "+frag_keyframe+empty_moov+default_base_moof",
        ])
        .arg(&output)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .map_err(|error| format!("ffmpeg could not be started: {error}"))?;
    if let Err(error) = job.assign(&child) {
        let _ = child.kill();
        return Err(format!("ffmpeg could not be put in its job: {error}"));
    }
    let input = child.stdin.take();
    Ok(Encoder {
        child,
        input,
        _job: job,
    })
}
