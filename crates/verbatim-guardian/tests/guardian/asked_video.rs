//! Recordings asked for with a video of the screen and Verbatim's sound. The
//! screen is copied from the user's own desktop, the one that is shown, and no
//! other; a video needs ffmpeg on the `PATH` too, which GitHub's ARM64 runner
//! lacks.

use std::process::Command;

use verbatim_recording::extra::sound_file;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::Kind;
use verbatim_recording::video::{VideoEnd, VideoLine};
use verbatim_recording_db::video_of;

use super::super::frames;
use super::*;

/// What Core says as a recording with a video starts.
const WITH_VIDEO: &str = "Recording with screen and audio capture enabled";

/// How far behind the log an utterance's sound may begin, in microseconds: a
/// synthesizer begins with some silence.
const STEP: u64 = 300_000;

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
        let asked = self.client.send(Self::start_with(&folder, true));
        let asked = asked.expect("the start is sent");
        let held = Held::hold(pid_of(&guardian.expect(RECORDER)));
        made(&folder);
        drop(held);
        match self.client.next_frame().expect("the reply") {
            Frame::Reply {
                to,
                payload: ReplyPayload::RecordingStarted { video, .. },
            } if to == asked => (folder, video),
            other => panic!("it did not start: {other:?}"),
        }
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
        let decoded = Command::new("ffmpeg")
            .args(["-loglevel", "error", "-i"])
            .arg(folder.join("video.mp4"))
            .args(["-map", "0:a", "-ac", "1", "-ar", &RATE.to_string()])
            .args(["-f", "s16le", "-"])
            .output()
            .expect("ffmpeg runs");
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

    /// When it is first loud from `from` on, and before `to`.
    fn loud(&self, from: u64, to: u64) -> Option<u64> {
        let samples = self.sound.iter().enumerate();
        let mut loud = samples.filter(|(_, sample)| sample.unsigned_abs() > LOUD);
        loud.find_map(|(at, _)| Some(self.time(at)).filter(|at| (from..to).contains(at)))
    }

    /// Holds that the sound is loud where the log of `core` says that Core spoke,
    /// within [`STEP`], and silent between: how many utterances that was. Core's
    /// log goes on after the stop that ends the sound, so what it speaks from
    /// [`STEP`] before the sound's end is not looked for.
    fn is_in_step(&self, core: &Log) -> usize {
        let mut starts = 0;
        let ends = self.time(self.sound.len());
        // When the last utterance ended; none while one plays, as one may have
        // before the log's first.
        let mut quiet = None;
        for line in &core.lines {
            let Kind::Speech(speech) = &line.line.kind else {
                continue;
            };
            let at = || {
                let item: serde_json::Value = serde_json::from_str(speech.item.text()).unwrap();
                item["at"].as_u64().expect("when it was")
            };
            match speech.what.as_ref() {
                "start" => {
                    let at = at();
                    if at + STEP > ends {
                        break;
                    }
                    starts += 1;
                    let loud = self.loud(at - STEP / 10, at + STEP);
                    assert!(loud.is_some(), "it is silent as Core speaks at {at}");
                    if let Some(quiet) = quiet {
                        let early = self.loud(quiet + STEP / 10, at - STEP / 10);
                        assert_eq!(early, None, "it is loud before Core speaks at {at}");
                    }
                    quiet = None;
                }
                "end" => quiet = Some(at()),
                _ => {}
            }
        }
        starts
    }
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

/// Waits until Core has said `text`, to its end.
fn says(frames: &Receiver<String>, text: &str) {
    let mut utterance = None;
    let until = Instant::now() + bound();
    loop {
        let left = until.saturating_duration_since(Instant::now());
        let line = frames.recv_timeout(left).expect("it is said to its end");
        if line.starts_with("SpeechQueued") && line.contains(text) {
            let from = line.find("UtteranceId(").expect("its utterance");
            let to = line[from..].find(')').expect("its number");
            utterance = Some(line[from..=from + to].to_owned());
        }
        let ended = |utterance: &String| line.contains(utterance.as_str());
        if line.starts_with("SpeechEnded") && utterance.as_ref().is_some_and(ended) {
            return;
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

/// Asked for with a video, a recording holds the screen and Verbatim's sound,
/// which is in step with Core's log and runs to the stop, beside logs that replay.
/// Another of the same Core's, whose sound file cannot be made since its name is
/// taken, goes on and has its video, and its stop names that file alone.
#[test]
#[cfg_attr(
    target_arch = "aarch64",
    ignore = "GitHub's ARM64 runner has no ffmpeg"
)]
fn a_video_has_the_sound_of_its_recording() {
    let mut names = Names::new("asked-video");
    names.ring = COPIED_RING;
    let mut guardian = Guardian::start(&names, &[], None);
    let (mut asker, core) = Asker::of(&mut guardian, &names, 1);
    let core = format!("core-{core}-1");
    let said = frames(&names);

    let (first, video) = asker.starts_video(&mut guardian, "first", |_| {});
    assert_eq!(video, VideoOf::Running);
    says(&said, WITH_VIDEO);
    asker.works(20);
    let short = asker.stops();
    assert_eq!(of_video(&short), Vec::<&str>::new(), "{short:?}");
    let sound = sound_file(core.parse::<LogId>().expect("Core's log"));
    assert!(!first.join(&sound).exists(), "it is in the video");
    let whole = loaded(&first);
    let seen = Seen::of(&first);
    let log = of(&whole, &core);
    assert!(seen.is_in_step(log) >= 1);
    let stopped = when(log, "StopRecording");
    let sound_ends = seen.time(seen.sound.len());
    assert!(
        sound_ends.abs_diff(stopped) < 100_000,
        "{sound_ends} {stopped}"
    );
    assert!(seen.ends + 100_000 > stopped, "{} {stopped}", seen.ends);
    passes(&"the first", whole);

    let (second, video) = asker.starts_video(&mut guardian, "second", |folder| {
        std::fs::create_dir(folder.join(&sound)).expect("in the sound's way");
    });
    assert_eq!(video, VideoOf::Running);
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
/// both, each in step with its own Core's log.
#[test]
#[cfg_attr(
    target_arch = "aarch64",
    ignore = "GitHub's ARM64 runner has no ffmpeg"
)]
fn a_crash_leaves_its_sound_and_the_next_cores_in_one_video() {
    let mut names = Names::new("asked-video-crash");
    names.ring = COPIED_RING;
    let mut guardian = Guardian::start(&names, &[], None);
    let (mut asker, first) = Asker::of(&mut guardian, &names, 1);
    let said = frames(&names);
    let (folder, video) = asker.starts_video(&mut guardian, "recording", |_| {});
    assert_eq!(video, VideoOf::Running);
    says(&said, WITH_VIDEO);
    kill(first);
    let (mut asker, second) = Asker::of(&mut guardian, &names, 2);
    says(&frames(&names), WITH_VIDEO);
    let short = asker.stops();
    assert_eq!(of_video(&short), Vec::<&str>::new(), "{short:?}");
    let whole = loaded(&folder);
    let seen = Seen::of(&folder);
    for core in [format!("core-{first}-1"), format!("core-{second}-2")] {
        assert!(seen.is_in_step(of(&whole, &core)) >= 1, "{core}");
    }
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
        why.contains("did not start: the desktop cannot be duplicated"),
        "{why}"
    );
    let whole = loaded(&folder);
    let core: LogId = of(&whole, &format!("core-{core}-1")).id;
    assert!(!folder.join(sound_file(core)).exists());
    passes(&"without a video", whole);
    guardian.end(&names);
}
