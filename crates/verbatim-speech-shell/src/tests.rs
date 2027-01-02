//! Speech as its owner holds it, with speech's own thread and a silent mixer, and what
//! is told of it, which the tests note.

use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

use serde_json::json;
use verbatim_model::synth::{SettingId, SynthId, Unstarted};
use verbatim_model::{CallerUtteranceId, Earcon, SpeechMark, TraceId};
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::speech::{FromSpeech, SpeechAnswer, SpeechProgress};
use verbatim_recording::line::Recorded;
use verbatim_recording::recorder::testing::by;
use verbatim_recording::recorder::{Stamped, unrecorded};
use verbatim_settings::Rendering;
use verbatim_speech::hosting::ToHost;
use verbatim_speech::reducer::{Control, Effect, HostNumber, Record, ToHosts, ToPlane};
use verbatim_speech::thread;
use verbatim_windows_calls::api::{At, Untaken};

use super::testing::{asking, exits_by_sound, lines, memory};
use super::*;

/// How long a test waits for what it is owed before it fails.
const BOUND: Duration = Duration::from_secs(20);

/// Core's first utterance.
const CORES: UtteranceId = CallerUtteranceId::FIRST.id();

/// The trace Core numbers `number`.
fn trace(number: u64) -> TraceId {
    format!("core-1:{number}").parse().expect("a trace id")
}

/// Everything told, in order, each by who it is for.
struct Noted(Sender<String>);

/// What notes all that it is told, and its notes.
fn noted() -> (Noted, Receiver<String>) {
    let (told, notes) = channel();
    (Noted(told), notes)
}

impl Noted {
    fn note(&self, what: String) {
        let _ = self.0.send(what);
    }
}

impl Told for Noted {
    fn core(&self, told: Stamped<FromSpeech>) {
        self.note(format!("core {:?}", told.item()));
    }
    fn hosts(&self, asked: ToHosts) {
        self.note(format!("hosts {asked:?}"));
    }
    fn plane(&self, told: ToPlane) {
        self.note(format!("plane {told:?}"));
    }
}

impl Around for Noted {
    fn host(&self, item: HostItem) {
        self.note(format!("host {item:?}"));
    }
    fn sounded(&self, indication: &str, _: ToldAt) {
        self.note(format!("sounded {indication}"));
    }
    fn event_ended(&self, ended: UtteranceId) {
        self.note(format!("event ended {ended}"));
    }
    fn device_opened(&self, request: RequestNumber, opened: bool) {
        self.note(format!("device {} {opened}", request.0));
    }
}

/// Speech that plays silently, written by `recorder`, with no synthesizer's host, and
/// what it tells.
fn speech(recorder: &'static Recorder) -> (Speech, Receiver<String>) {
    let (told, notes) = noted();
    let folder = Path::new("no folder");
    let start = SpeechStart::new(folder, &PlayerConfig::default(), (Audio::Silent, None));
    let speech = Speech::start(start, Arc::new(told), recorder).expect("speech");
    (speech, notes)
}

/// An event's sound that the mixer refuses is told as a fault, by the number its
/// line has, and not as played, and is not waited for.
#[test]
#[expect(
    clippy::used_underscore_binding,
    reason = "the mixer is stopped under speech, as nothing else does"
)]
fn an_events_sound_the_mixer_refuses_is_told_and_not_waited_for() {
    let memory = memory();
    let (mut speech, _told) = speech(memory.recorder);
    let stopped = MixerBuilder::silent(&PlayerConfig::default())
        .start()
        .expect("a mixer");
    drop(std::mem::replace(&mut speech._mixer, stopped));
    let sound = exits_by_sound(480)
        .event(Earcon::Exit, Rendering::fixture(), (None, TRACE), &by())
        .sound;
    let sound = sound.expect("a sound");
    // Told of its end, though it is not waited for.
    let (told, ended) = channel();
    let tell = move |ended| told.send(ended).expect("the test waits");
    let quitting = ForSpeech::quitting(tell, &Carrier::of(memory.recorder));
    speech.posts.send(quitting).expect("posted");
    speech.leaving = Some(BTreeSet::new());
    speech.play(&sound);
    assert!(!speech.awaits_events(), "it is not waited for");
    assert_eq!(ended.recv_timeout(BOUND), Ok(sound.id()));
    let unplayed = json!({
        "utterance": sound.id(),
        "indication": "exit",
        "why": "the mixer has stopped",
    });
    assert_eq!(lines(&memory), [("unplayed".to_owned(), unplayed)]);
}

/// Each audio device asked for is answered: opened by the mixer, and not opened at
/// once where the mixer has stopped, so that no keep of the settings dialog waits for
/// ever.
#[test]
#[expect(
    clippy::used_underscore_binding,
    reason = "the mixer is stopped under speech, as nothing else does"
)]
fn each_device_asked_for_is_answered_once_the_mixer_stopped_or_not() {
    let (mut speech, told) = speech(unrecorded());
    speech.open_device(request(1), &OutputChoice::default());
    assert_eq!(told.recv_timeout(BOUND).as_deref(), Ok("device 1 true"));
    let stopped = MixerBuilder::silent(&PlayerConfig::default())
        .start()
        .expect("a mixer");
    drop(std::mem::replace(&mut speech._mixer, stopped));
    let asks = || speech.open_device(request(2), &OutputChoice::default());
    let ((), log) = verbatim_test_log::logged(asks);
    assert_eq!(log.len(), 1, "{log:?}");
    // The first answer that comes is this one's, so the other had no second.
    assert_eq!(told.recv_timeout(BOUND).as_deref(), Ok("device 2 false"));
}

/// How long the device is kept awake is told to the mixer, and one that has stopped
/// leaves a warning, since the time holds from the next start.
#[test]
#[expect(
    clippy::used_underscore_binding,
    reason = "the mixer is stopped under speech, as nothing else does"
)]
fn an_awake_time_the_mixer_cannot_take_is_a_warning() {
    let (mut speech, _told) = speech(unrecorded());
    let seconds = AwakeSeconds::new(5);
    let ((), log) = verbatim_test_log::logged(|| speech.keep_awake(seconds));
    assert!(log.is_empty(), "{log:?}");
    let stopped = MixerBuilder::silent(&PlayerConfig::default())
        .start()
        .expect("a mixer");
    drop(std::mem::replace(&mut speech._mixer, stopped));
    let ((), log) = verbatim_test_log::logged(|| speech.keep_awake(seconds));
    let [warned] = &log[..] else {
        panic!("{log:?}");
    };
    assert!(warned.message.contains("at the next start"), "{warned:?}");
}

/// What tells beyond speech's thread, as its shell does, and does nothing else.
struct Telling<'a>(&'a Lines, &'a dyn Told);

impl thread::Outside for Telling<'_> {
    fn observe(&mut self, line: impl FnOnce() -> Result<Recorded, serde_json::Error>) {
        self.0.observe(line);
    }
    fn core(&mut self, told: Stamped<FromSpeech>) {
        self.1.core(told);
    }
    fn plane(&mut self, told: ToPlane) {
        self.1.plane(told);
    }
    fn host(&mut self, _: HostNumber, _: &ToHost) {}
    fn read_on(&mut self, _: HostNumber) {}
    fn hosts(&mut self, _: ToHosts) {}
    fn lane(&mut self, _: Record) {}
    fn control(&mut self, _: Control) {}
    fn ended(&mut self, _: UtteranceId) {}
    fn stepped(&mut self) {}
}

fn tell(lines: &Lines, effect: Effect, to: &dyn Told) {
    thread::carry_out(&mut Telling(lines, to), effect, &by());
}

/// Each start, mark and ending of an utterance, a sound and each fault is
/// written as a `speech` line while the process records.
#[test]
fn what_speech_tells_is_written_as_speech_lines() {
    let memory = memory();
    let lines = Lines::new(memory.recorder);
    let (told, noted) = noted();
    let (trace, at) = (trace(1), Time(5));
    let utterance = CORES;
    tell(
        &lines,
        Effect::Plane(ToPlane::Started {
            utterance,
            trace,
            at,
        }),
        &told,
    );
    let mark = FromSpeech::Answer(SpeechAnswer::Spoke(SpeechProgress::Mark {
        utterance: CallerUtteranceId::FIRST,
        mark: SpeechMark(3),
        reached: at,
    }));
    tell(&lines, Effect::Core(mark), &told);
    for ending in [
        UtteranceEnding::Completed,
        UtteranceEnding::Cancelled,
        UtteranceEnding::Failed("why".to_owned()),
    ] {
        tell(
            &lines,
            Effect::Plane(ToPlane::Ended {
                utterance,
                trace,
                ending,
                at,
            }),
            &told,
        );
    }
    lines.sound("start", ToldAt::now(), &told);
    lines.unplayed(utterance, "exit", "why");
    tell(
        &lines,
        Effect::Plane(ToPlane::Unstarted(Unstarted {
            synthesizer: SynthId::new("espeak"),
            step: "launch".to_owned(),
            why: "why".to_owned(),
        })),
        &told,
    );
    tell(
        &lines,
        Effect::Plane(ToPlane::SettingRefused {
            synthesizer: SynthId::new("espeak"),
            setting: SettingId::new("rate"),
            why: "why".to_owned(),
        }),
        &told,
    );
    let mut written = self::lines(&memory);
    // The one stamped as it is told.
    let sounded = &mut written[5].1["at"];
    assert!(sounded.as_u64().is_some_and(|at| at > 0), "{sounded}");
    *sounded = json!(0);
    let expected = [
        ("start", json!({"utterance": 1, "at": 5})),
        ("mark", json!({"utterance": 1, "mark": 3, "at": 5})),
        (
            "end",
            json!({"utterance": 1, "ending": "Completed", "at": 5}),
        ),
        (
            "cut",
            json!({"utterance": 1, "ending": "Cancelled", "at": 5}),
        ),
        (
            "failed",
            json!({"utterance": 1, "ending": {"Failed": "why"}, "at": 5}),
        ),
        ("sound", json!({"indication": "start", "at": 0})),
        (
            "unplayed",
            json!({"utterance": 1, "indication": "exit", "why": "why"}),
        ),
        (
            "unstarted",
            json!({"synthesizer": "espeak", "step": "launch", "why": "why"}),
        ),
        (
            "setting_refused",
            json!({"synthesizer": "espeak", "setting": "rate", "why": "why"}),
        ),
    ];
    assert_eq!(
        written,
        expected.map(|(what, item)| (what.to_owned(), item))
    );
    drop(told);
    let told: Vec<_> = noted.iter().collect();
    let kinds: Vec<_> = (told.iter())
        .map(|told| {
            told.split([' ', '{', '('])
                .take(2)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    assert_eq!(kinds[..2], ["plane Started", "core Answer"]);
    assert_eq!(kinds[2..5], ["plane Ended"; 3]);
    let after = ["sounded start", "plane Unstarted", "plane SettingRefused"];
    assert_eq!(kinds[5..], after);
}

/// An input taken once the reducer's timer was due writes when that was, and one
/// taken before it, or the timer itself, writes nothing.
#[test]
fn an_input_taken_after_the_timer_was_due_says_so() {
    let host = HostNumber(1);
    let late = |after: Option<i64>| {
        let memory = memory();
        let by = Carrier::<carrier::Inbox>::of(memory.recorder);
        let (observed, told) = (Lines::new(memory.recorder), noted().0);
        let mut shell = Telling(&observed, &told);
        let mut reducer = SpeechReducer::new();
        let asked = Untaken::items([by.send(ToSpeech::Core(asking(request(1), &["espeak"])))]);
        let Ok(()) = thread::turn(&mut reducer, &mut shell, &mut At(1), asked);
        let due = reducer.wake().expect("a launch is waited for").0;
        let (at, woken) = match after {
            Some(after) => (
                due.saturating_add_signed(after),
                Untaken::items([by.send(ToSpeech::Launched(host))]),
            ),
            None => (due, Untaken::due(due)),
        };
        let Ok(()) = thread::turn(&mut reducer, &mut shell, &mut At(at), woken);
        let mut written = lines(&memory);
        written.retain(|(what, _)| what == thread::OVERDUE);
        (written, due)
    };
    for after in [0, 1] {
        let (written, due) = late(Some(after));
        let expected = [("overdue".to_owned(), json!({"due": due}))];
        assert_eq!(written, expected, "{after}");
    }
    for in_time in [Some(-1), None] {
        assert_eq!(late(in_time).0, [], "{in_time:?}");
    }
}
