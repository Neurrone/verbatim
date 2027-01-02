//! The frame thread: it
//! duplicates the screen, takes the first frame with a present time as
//! the video start, feeds ffmpeg one frame a slot on the shared clock,
//! writes `video.jsonl`, sets `video_running` while the video runs, and
//! resets it first whenever the video stops. Its slots wait on an
//! [`Alarm`], a high-resolution timer, which a stop wakes at once.
//!
//! Limits: a frame is shown up to one interval late, never early, and without the
//! pointer. On a machine too busy to encode in time the video falls further behind,
//! which its `VideoLate` lines tell, and ends that much before the stop.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::Path;
use std::process::{ChildStdin, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError};
use std::time::{Duration, Instant};

use verbatim_log::{self as log, Category};
use verbatim_recording::video::{VideoEnd, VideoLine, line_text};
use verbatim_win32::alarm::Alarm;
use verbatim_win32::duplication::Duplication;
use verbatim_win32::signal::Signal;

use crate::ffmpeg::Ffmpeg;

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

    /// Stops the video and waits for its end, however long ffmpeg takes to
    /// exit: how it ended, as `video.jsonl` holds it.
    pub fn stop(self) -> Result<VideoEnd, String> {
        let _ = self.stop.send(());
        if let Some(alarm) = &self.alarm {
            alarm.wake();
        }
        self.ended
            .recv()
            .map_err(|error| format!("the frame thread ended with no end: {error}"))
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
        log::warning!(Category::Recording, %error, "the frame thread could not start");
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
                    log::warning!(Category::Recording, %error, "a video line could not be written");
                }
            }
            Err(error) => log::warning!(
                Category::Recording,
                %error, "a video line could not be encoded"
            ),
        }
    }
}

/// The capture's ffmpeg, in its own job.
struct Encoder {
    ffmpeg: Ffmpeg,
    input: Option<ChildStdin>,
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
        log::warning!(Category::Recording, %error, "video_running could not be reset");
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
        log::warning!(Category::Recording, %error, "video_running could not be set");
    }
    if started.send(Started::Running).is_err() {
        if let Err(error) = running.reset() {
            log::warning!(Category::Recording, %error, "video_running could not be reset");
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
        let due = slot_due(at, slot);
        let now = verbatim_win32::clock::now_us();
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
        let late = verbatim_win32::clock::now_us().saturating_sub(due);
        if late > interval {
            lines.write(&VideoLine::VideoLate { slot, late });
        }
        slot = slot.saturating_add(1);
    }
    Ok(close(encoder, written, None, running))
}

/// Resets `video_running`, closes ffmpeg's input and waits for its exit,
/// however long it takes: how the video ended. An exit that is no success is a failure
/// though ffmpeg took every frame, since it takes the last ones before it writes them.
fn close(
    mut encoder: Encoder,
    frames: u64,
    failed: Option<String>,
    running: &Signal,
) -> (VideoEnd, u64) {
    if let Err(error) = running.reset() {
        log::warning!(Category::Recording, %error, "video_running could not be reset");
    }
    drop(encoder.input.take());
    let ended = encoder.ffmpeg.wait().and_then(|status| {
        let ended = status.success().then_some(());
        ended.ok_or_else(|| format!("ffmpeg could not finish the video: {status}"))
    });
    let how = match (ended, failed) {
        (Ok(()), None) => VideoEnd::Closed,
        (Ok(()), Some(why)) | (Err(why), None) => VideoEnd::Failed(why),
        (Err(error), Some(why)) => VideoEnd::Failed(format!("{why}; {error}")),
    };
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
    use verbatim_win32::clock;
    verbatim_recording::line::placed(present, clock::frequency(), clock::offset())
}

/// Starts ffmpeg encoding raw frames of `size` at 15 a second into
/// `video-capture.mp4`, its log in `video-capture.log`, in its own job.
fn encoder(folder: &Path, (width, height): (usize, usize)) -> Result<Encoder, String> {
    let rate = RATE.to_string();
    let mut args: Vec<OsString> = [
        "-hide_banner",
        "-nostats",
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "bgra",
        "-video_size",
    ]
    .into_iter()
    .map(OsString::from)
    .collect();
    args.push(format!("{width}x{height}").into());
    // libx264's 4:2:0 output needs even dimensions; a fragment at each
    // keyframe, one a second, so a killed encoder loses at most its last.
    for arg in [
        "-framerate",
        &rate,
        "-i",
        "pipe:0",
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
        // Each fragment is written as it ends, not once 32 KiB are ready,
        // which is many seconds of a still screen.
        "-flush_packets",
        "1",
    ] {
        args.push(arg.into());
    }
    args.push(folder.join("video-capture.mp4").into());
    let mut ffmpeg = Ffmpeg::start(args, &folder.join("video-capture.log"), Stdio::piped())?;
    let input = ffmpeg.child.stdin.take();
    Ok(Encoder { ffmpeg, input })
}

/// When frame slot `slot` of a video started at `at` is due on the shared
/// clock: each slot's time from the start, never from the slot before, so
/// a late frame delays no later one.
fn slot_due(at: u64, slot: u64) -> u64 {
    at.saturating_add(slot.saturating_mul(1_000_000) / RATE_DIVISOR)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use verbatim_recording::video::VideoEnd;
    use verbatim_test_temp::TempFolder;
    use verbatim_win32::signal::Signal;

    /// Each second is in the file once it has ended, where a killed encoder
    /// leaves it, however still the screen: a still second is about a
    /// kilobyte, which ffmpeg by itself keeps until it has 32, more than these
    /// thirty seconds make. The frames are given faster than they are encoded, so
    /// the last few seconds may not be there yet.
    #[test]
    fn a_still_screens_seconds_are_in_the_file_while_the_encoder_runs() {
        let folder = TempFolder::new("recorder-running-encoder");
        let mut encoder = super::encoder(folder.path(), (320, 240)).unwrap();
        let frame = vec![40; 320 * 240 * 4];
        for _ in 0..30 * super::RATE {
            super::write_frame(&mut encoder, &frame).unwrap();
        }
        let video = fs::read(folder.join("video-capture.mp4")).unwrap();
        let (how, _) = super::close(encoder, 1, None, &Signal::new().unwrap());
        assert_eq!(how, VideoEnd::Closed);

        let seconds = video.windows(4).filter(|&name| name == b"moof").count();
        assert!(seconds >= 20, "{seconds} seconds in {} bytes", video.len());
    }

    /// A video whose frames ffmpeg took and could not write, as on a full disk, failed:
    /// here another handle holds the whole file locked.
    #[test]
    fn a_video_that_ffmpeg_could_not_write_is_not_closed() {
        let folder = TempFolder::new("recorder-full-disk");
        let video = fs::File::create(folder.join("video-capture.mp4")).unwrap();
        video.lock().unwrap();
        let mut encoder = super::encoder(folder.path(), (16, 16)).unwrap();
        super::write_frame(&mut encoder, &[40; 16 * 16 * 4]).unwrap();
        let (how, _) = super::close(encoder, 1, None, &Signal::new().unwrap());
        let said = fs::read_to_string(folder.join("video-capture.log")).unwrap();
        assert!(
            matches!(&how, VideoEnd::Failed(why) if why.contains("exit code")),
            "{how:?}: {said}"
        );
    }

    /// The slots are 15 a second from the start, the second's fifteenth
    /// exactly a second on, with no drift across an hour.
    #[test]
    fn the_frame_slots_are_timed_from_the_start() {
        assert_eq!(super::slot_due(1_000, 1), 67_666);
        assert_eq!(super::slot_due(1_000, 2), 134_333);
        assert_eq!(super::slot_due(1_000, 15), 1_001_000);
        assert_eq!(super::slot_due(1_000, 15 * 3_600), 3_600_001_000);
    }
}
