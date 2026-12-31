//! Recordings asked for with a video of the screen and Verbatim's sound. The
//! screen is copied from the user's own desktop, the one that is shown, and no
//! other; a video needs ffmpeg on the `PATH` too. Verbatim reads what is in
//! front there, so a test that waits for speech to end puts [`Front`] there first.
//!
//! There Verbatim hears every program's events, and one that remakes a long list
//! has had the listener write 940 KB between two looks of its copier (Claude,
//! 2026-12-31). So those tests keep the rings of [`Names::new`], which hold nearly
//! four times that, and not [`COPIED_RING`]: the recording's start makes the one
//! checkpoint they need due, whatever the ring's size.

use std::collections::HashSet;
use std::process::Command;
use std::time::Duration;

use verbatim_recording::extra::sound_file;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::Kind;
use verbatim_recording::video::{VideoEnd, VideoLine};
use verbatim_recording_db::video_of;
use verbatim_scenario_replay::whole::{Checked, Checks, Of, check};

use super::super::frames;
use super::*;

/// The window these tests have in front.
#[path = "front.rs"]
mod front;
use front::Front;

/// What Core says as a recording with a video starts.
const WITH_VIDEO: &str = "Recording with screen and audio capture enabled";

/// Why no video can be made of a desktop that is not shown, as
/// `verbatim-win32`'s `duplicate` words it.
const NOT_SHOWN: &str = "the screen can't be captured because Windows isn't showing this desktop";

/// How far the sound may be from the log's times, in microseconds. The log has a
/// moment by the audio thread's pass that found it played, as the sound file has
/// each block, so they differ by a device period, the file's slack and what the
/// codec smears, about 20 ms each.
const STEP: u64 = 100_000;

/// The silence that [`says`] waits for.
const QUIET: Duration = Duration::from_millis(400);

/// The least level of a sample that is no silence.
const LOUD: u16 = 200;

/// Samples a second of [`Heard`]'s sound.
const RATE: u32 = 8_000;

impl Asker {
    /// Asks for a recording with a video in the folder `name`, its recording
    /// process held while `made` is done to the folder: what came of the video.
    fn starts_video(
        &mut self,
        guardian: &mut Guardian,
        name: &str,
        made: impl FnOnce(&Path),
    ) -> (PathBuf, VideoOf) {
        let folder = self.folder(name);
        let asked = self.sends(Self::start_with(&folder, true));
        let held = Held::hold(pid_of(&guardian.expect(RECORDER)));
        made(&folder);
        drop(held);
        let answer = self.waits_for("the start of a video", Client::next_frame);
        match answer.expect("the reply") {
            Frame::Reply {
                to,
                payload: ReplyPayload::RecordingStarted { video, .. },
            } if to == asked => (folder, video),
            other => panic!("it did not start: {other:?}"),
        }
    }

    /// [`Self::starts_video`], whose video must run: the recording's folder. One
    /// that does not fails the test with the recording's own reason, read at its
    /// stop, and with what to do where Windows does not show this desktop.
    fn runs_video(
        &mut self,
        guardian: &mut Guardian,
        name: &str,
        made: impl FnOnce(&Path),
    ) -> PathBuf {
        let (folder, video) = self.starts_video(guardian, name, made);
        if video != VideoOf::Running {
            let short = self.stops();
            let reason = why(&short, "video.mp4");
            let todo = if reason.contains(NOT_SHOWN) {
                "\nRestore the Remote Desktop window, or run `cargo xtask park`."
            } else {
                ""
            };
            panic!("{name} has no video ({video:?}): {reason}{todo}");
        }
        folder
    }
}

/// The video in `folder`: when it starts on the run's clock, to when it shows the
/// screen, and its sound, in microseconds and samples of [`RATE`] a second.
struct Seen {
    starts: u64,
    ends: u64,
    sound: Vec<i16>,
}

impl Seen {
    fn of(folder: &Path) -> Self {
        let video = video_of(folder).expect("its lines").expect("a video");
        assert_eq!(video.end(), Some(&VideoEnd::Closed));
        let starts = video.start().expect("it started");
        let frames = |line: &VideoLine| match line {
            VideoLine::VideoEnd { frames, .. } => Some(*frames),
            _ => None,
        };
        let frames = video.lines.iter().find_map(frames).expect("its frames");
        // How far the last frame was behind, on a machine too busy to encode in
        // time: the video ends that much early, and says so.
        let late = video.lines.iter().find_map(|line| match line {
            VideoLine::VideoLate { slot, late } if slot + 1 == frames => Some(*late),
            _ => None,
        });
        let mut decoding = Command::new("ffmpeg");
        decoding
            .args(["-loglevel", "error", "-i"])
            .arg(folder.join("video.mp4"))
            .args(["-map", "0:a", "-ac", "1", "-ar", &RATE.to_string()])
            .args(["-f", "s16le", "-"]);
        let decoded = within("the sound ffmpeg decodes", move || decoding.output());
        let decoded = decoded.expect("ffmpeg runs");
        assert!(decoded.status.success(), "{decoded:?}");
        let sound = decoded.stdout.as_chunks().0.iter();
        Self {
            starts,
            ends: starts + frames * 1_000_000 / 15 + late.unwrap_or(0),
            sound: sound.map(|two| i16::from_le_bytes(*two)).collect(),
        }
    }

    /// When the sample `at` plays, on the run's clock.
    fn time(&self, at: usize) -> u64 {
        self.starts + u64::try_from(at).unwrap() * 1_000_000 / u64::from(RATE)
    }

    /// When it is first and last loud from `from` on, and before `to`.
    fn loud(&self, from: u64, to: u64) -> Option<(u64, u64)> {
        let samples = self.sound.iter().enumerate();
        let loud = samples.filter(|(_, sample)| sample.unsigned_abs() > LOUD);
        let mut loud = loud
            .map(|(at, _)| self.time(at))
            .filter(|at| (from..to).contains(at));
        let first = loud.next()?;
        Some((first, loud.next_back().unwrap_or(first)))
    }
}

/// When each thing that `core` says of its speech and sounds as `what` was, on the
/// run's clock.
fn heard_at(core: &Log, what: &str) -> Vec<u64> {
    let at = |line: &verbatim_recording::load::Numbered| {
        let Kind::Speech(speech) = &line.line.kind else {
            return None;
        };
        let item: serde_json::Value = serde_json::from_str(speech.item.text()).unwrap();
        (speech.what == what).then(|| item["at"].as_u64().expect("when it was"))
    };
    core.lines.iter().filter_map(at).collect()
}

/// When the first sound tied to no utterance that `core` played, its start sound, began.
/// Its `sound` line may be stamped before that or after.
fn first_sound_began(core: &Log) -> u64 {
    let began = |line: &verbatim_recording::load::Numbered| match &line.line.kind {
        Kind::Device(device) if device.what == "sound began" => {
            let item: serde_json::Value = serde_json::from_str(device.item.text()).unwrap();
            item["at"].as_u64()
        }
        _ => None,
    };
    core.lines.iter().find_map(began).expect("it was played")
}

/// When the last utterance of `core` ended.
fn quiet_from(core: &Log) -> u64 {
    let ends = ["end", "cut"].map(|what| heard_at(core, what).pop());
    ends.into_iter().flatten().max().expect("one ended")
}

/// The names of the logs and files `short` names.
fn named(short: &[ShortLog]) -> Vec<&str> {
    short.iter().map(|short| short.log.as_str()).collect()
}

/// Those of them that are a video's.
fn of_video(short: &[ShortLog]) -> Vec<&str> {
    let mut named = named(short);
    named.retain(|name| name.contains('.'));
    named
}

/// Waits until Core has said `text`, and then nothing for [`QUIET`], so that sound
/// that came late would be heard in it.
fn says(frames: &Receiver<String>, text: &str) {
    let mut said = false;
    let mut playing = HashSet::new();
    let until = Instant::now() + bound();
    loop {
        let quiet = said && playing.is_empty();
        let left = until.saturating_duration_since(Instant::now());
        let line = match frames.recv_timeout(if quiet { left.min(QUIET) } else { left }) {
            Ok(line) => line,
            Err(_) if quiet => return,
            Err(error) => panic!("{text} is not said to its end: {error}"),
        };
        let utterance = || {
            let from = line.find("UtteranceId(").expect("its utterance");
            let to = line[from..].find(')').expect("its number");
            line[from..=from + to].to_owned()
        };
        if line.starts_with("SpeechQueued") {
            said |= line.contains(text);
            playing.insert(utterance());
        } else if line.starts_with("SpeechEnded") {
            playing.remove(&utterance());
        }
    }
}

/// The first of Core's lines in `core` that holds `text`: when it was written.
fn when(core: &Log, text: &str) -> u64 {
    let holds =
        |line: &&verbatim_recording::load::Numbered| format!("{:?}", line.line.kind).contains(text);
    let line = core.lines.iter().find(holds);
    line.unwrap_or_else(|| panic!("no line of {text}")).line.t
}

/// Holds that `folder`'s one Core and each reader replay, with no departure. It asks
/// no more, as [`passes`] does: the time that takes grows with what every program on
/// the desktop did, so only tests on desktops of their own ask it.
fn replays_once(folder: Folder) {
    let checked = check(folder, Of::Opened, Checks::Plain).expect("one Core");
    let [one] = <[Checked; 1]>::try_from(checked).expect("one Core");
    assert_eq!(one.not_run, []);
    let listed = one.outcome.unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(listed.departures, Vec::<String>::new());
}

/// Asked for with a video, a recording holds the screen and Verbatim's sound,
/// which is in step with Core's log, falling silent as it says its last utterance
/// ended, and runs to the stop, beside logs that replay.
/// Another of the same Core's, whose sound file cannot be made since its name is
/// taken, goes on and has its video, and its stop names that file alone.
#[test]
fn a_video_has_the_sound_of_its_recording() {
    let _front = Front::new();
    let names = Names::new("asked-video");
    let mut guardian = Guardian::start(&names, &[], None);
    let (mut asker, core) = Asker::of(&mut guardian, &names, 1);
    let core = format!("core-{core}-1");
    let said = frames(&names);

    let first = asker.runs_video(&mut guardian, "first", |_| {});
    says(&said, WITH_VIDEO);
    asker.works(20);
    let short = asker.stops();
    assert_eq!(of_video(&short), Vec::<&str>::new(), "{short:?}");
    let sound = sound_file(core.parse::<LogId>().expect("Core's log"));
    assert!(!first.join(&sound).exists(), "it is in the video");
    let whole = loaded(&first);
    let seen = Seen::of(&first);
    let log = of(&whole, &core);
    let (_, last) = seen.loud(0, u64::MAX).expect("it is heard");
    let ended = quiet_from(log);
    assert!(last.abs_diff(ended) < STEP, "{last} {ended}");
    let stopped = when(log, "StopRecording");
    let sound_ends = seen.time(seen.sound.len());
    assert!(
        sound_ends.abs_diff(stopped) < STEP,
        "{sound_ends} {stopped}"
    );
    assert!(seen.ends + STEP > stopped, "{} {stopped}", seen.ends);
    replays_once(whole);

    let second = asker.runs_video(&mut guardian, "second", |folder| {
        std::fs::create_dir(folder.join(&sound)).expect("in the sound's way");
    });
    asker.works(1);
    let short = asker.stops();
    assert_eq!(of_video(&short).first(), Some(&sound.as_str()), "{short:?}");
    assert!(
        short
            .iter()
            .any(|short| short.why.contains("cannot be made")),
        "{short:?}"
    );
    assert!(second.join("video.mp4").exists());
    of(&loaded(&second), &core);
    guardian.end(&names);
}

/// A Core that crashes during a recording with a video leaves its sound to where
/// it crashed, and the next Core's is recorded from its start: the one video has
/// both, silent from the crash to the start sound of the next Core's log.
#[test]
fn a_crash_leaves_its_sound_and_the_next_cores_in_one_video() {
    let _front = Front::new();
    let names = Names::new("asked-video-crash");
    let mut guardian = Guardian::start(&names, &[], None);
    let (mut asker, first) = Asker::of(&mut guardian, &names, 1);
    let said = frames(&names);
    let folder = asker.runs_video(&mut guardian, "recording", |_| {});
    says(&said, WITH_VIDEO);
    kill(first);
    let (mut asker, second) = Asker::of(&mut guardian, &names, 2);
    // Its start sound begins no later than any speech of its own, so it has been
    // heard once some speech has been to its end.
    let said = frames(&names);
    let spoke = |line: String| line.starts_with("SpeechEnded") && line.contains("Completed");
    while !spoke(said.recv_timeout(bound()).expect("the next Core speaks")) {}
    let short = asker.stops();
    assert_eq!(of_video(&short), Vec::<&str>::new(), "{short:?}");
    let whole = loaded(&folder);
    let seen = Seen::of(&folder);
    let first = of(&whole, &format!("core-{first}-1"));
    // Its start sound may end after all that it said.
    let sounds = first.lines.iter().map(|line| &line.line);
    let ended = sounds.filter(|line| format!("{:?}", line.kind).contains("SoundEnded"));
    let ended = ended.map(|line| line.t).max();
    let crashed = quiet_from(first).max(ended.unwrap_or(0));
    let second = of(&whole, &format!("core-{second}-2"));
    let started = first_sound_began(second);
    assert!(seen.loud(0, crashed).is_some(), "the first is not heard");
    let between = seen.loud(crashed + STEP, started - STEP);
    assert_eq!(between, None, "{crashed} {started}");
    let (next, _) = seen
        .loud(started - STEP, u64::MAX)
        .expect("the second is heard");
    assert!(next.abs_diff(started) < STEP, "{next} {started}");
    guardian.end(&names);
}

/// A video that cannot start, here since a desktop that is not shown cannot be
/// copied, leaves the recording without it: the start says so, to its client and
/// aloud, no sound is recorded, and the stop names the video with why. The rest is
/// whole and replays.
#[test]
fn a_video_that_cannot_start_leaves_the_recording() {
    on_own_desktop!();
    let mut names = Names::new("asked-no-video");
    names.ring = COPIED_RING;
    let mut guardian = Guardian::start(&names, &[], None);
    let (mut asker, core) = Asker::of(&mut guardian, &names, 1);
    let said = recordings_said(&names);
    asker.works(5);
    let (folder, video) = asker.starts_video(&mut guardian, "recording", |_| {});
    assert_eq!(video, VideoOf::Failed);
    let words = "Screen and audio capture failed; recording without video";
    assert_eq!(heard(&said), words);
    asker.works(20);
    let short = asker.stops();
    assert_eq!(of_video(&short), ["video.mp4"], "{short:?}");
    let why = why(&short, "video.mp4");
    assert!(
        why.contains(&format!("did not start: {NOT_SHOWN}: ")) && why.ends_with("(0x80070005)"),
        "{why}"
    );
    let whole = loaded(&folder);
    let core: LogId = of(&whole, &format!("core-{core}-1")).id;
    assert!(!folder.join(sound_file(core)).exists());
    passes(&"without a video", whole);
    guardian.end(&names);
}
