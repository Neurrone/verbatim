//! The hook's posts to speech, held against the keys Core took, over a log of two
//! threads of their names.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::mpsc::{Sender, channel};

use serde_json::{Value, json};
use verbatim_model::KeySeq;
use verbatim_recording::ids::LogId;
use verbatim_recording::load::Lacks;
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Recorder, Stamp, Stamped};
use verbatim_recording::threads;
use verbatim_windows_calls::api::route::Route;

use verbatim_protocol::speech::SpeechAsk;
use verbatim_speech::reducer::FromCore;

use super::*;

/// A line of the log.
#[derive(Clone, Copy)]
enum Step {
    /// Speech took the hook's cut of this key.
    Cut(u64),
    /// Speech took the hook's pause of this key.
    Paused(u64),
    /// Core took this key, with this effect.
    Key(u64, Option<KeySpeechEffect>),
    /// Core gave speech something, which it took.
    Given,
    /// The thread of this role took this post of the hook's, of key 1.
    Took(Role, &'static str),
}
use Step::{Cut, Given, Key, Paused, Took};

const CUTS: Option<KeySpeechEffect> = Some(KeySpeechEffect::Cancel);
const PAUSES: Option<KeySpeechEffect> = Some(KeySpeechEffect::TogglePause);

/// What a thread of the log is to do.
type Work = Box<dyn FnOnce(&'static Recorder) + Send>;

/// Core's log of `steps`.
fn log(steps: &[Step]) -> verbatim_recording::load::Log {
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    let recorder = memory.recorder;
    std::thread::scope(|scope| {
        let thread = |name: &str| -> Sender<(Work, Sender<()>)> {
            let (work, works) = channel::<(Work, Sender<()>)>();
            let named = std::thread::Builder::new().name(name.to_owned());
            named
                .spawn_scoped(scope, move || {
                    for (work, done) in works {
                        work(recorder);
                        drop(done);
                    }
                })
                .unwrap();
            work
        };
        let (core, speech) = (thread(threads::CORE), thread(threads::SPEECH));
        let on = |thread: &Sender<(Work, Sender<()>)>, work: Work| {
            let (done, waits) = channel();
            thread.send((work, done)).unwrap();
            // Its end is told by its sender's drop.
            assert!(waits.recv().is_err());
        };
        let hooked = |seq, item: ToSpeech| -> Work {
            let stamp = Stamp::Key { seq, place: 0 };
            Box::new(move |recorder| drop(recorder.take(Stamped::made(stamp, item))))
        };
        on(&speech, Box::new(|recorder| recorder.clock(0)));
        for step in steps {
            match *step {
                Cut(seq) => on(&speech, hooked(seq, ToSpeech::KeyPressed(KeySeq::new(seq)))),
                Paused(seq) => on(&speech, hooked(seq, ToSpeech::TogglePause)),
                Key(seq, effect) => {
                    let event = json!({"vk": 39, "scan_code": 0, "extended": true,
                        "injected": true, "pressed": true});
                    let decision = json!({"speech": effect, "act": "swallowed", "modifier": false});
                    let key = json!({"key": {"key": seq, "at_us": 1_000 * seq, "event": event,
                        "decision": decision}});
                    serde_json::from_value::<FromHook>(key.clone()).unwrap();
                    let stamp = Stamp::Key { seq, place: 1 };
                    on(
                        &core,
                        Box::new(move |recorder| drop(recorder.take(Stamped::made(stamp, key)))),
                    );
                }
                Took(role, item) => {
                    let item: Value = serde_json::from_str(item).unwrap();
                    let stamp = Stamp::Key { seq: 1, place: 0 };
                    let thread = if role == Role::Core { &core } else { &speech };
                    on(
                        thread,
                        Box::new(move |recorder| drop(recorder.take(Stamped::made(stamp, item)))),
                    );
                }
                Given => {
                    let (give, given) = channel();
                    on(
                        &core,
                        Box::new(move |recorder| {
                            let sent = recorder.send(
                                Route::ToSpeech,
                                ToSpeech::Core(FromCore::Asked(SpeechAsk::StopAllSpeech)),
                            );
                            give.send(sent).unwrap();
                        }),
                    );
                    let sent = given.recv().unwrap();
                    on(&speech, Box::new(move |recorder| drop(recorder.take(sent))));
                }
            }
        }
    });
    memory.log().unwrap()
}

/// Speech took each cut and pause the hook told Core of, but for one still
/// waiting as the log ends, and one whose take the log may lack.
#[test]
fn a_cut_or_pause_that_speech_never_took_is_found() {
    let right: [&[Step]; 4] = [
        &[
            Cut(1),
            Key(1, CUTS),
            Key(1, None),
            Cut(2),
            Paused(3),
            Key(2, CUTS),
            Key(3, PAUSES),
            Given,
        ],
        // Speech took one that Core has not yet taken.
        &[Cut(1), Key(1, CUTS), Given, Cut(2)],
        &[Cut(1), Key(1, CUTS), Given, Key(2, CUTS)],
        &[Key(1, None), Given],
    ];
    for steps in right {
        let process = Process::of(log(steps));
        assert_eq!(lost(&process), Vec::<String>::new());
    }
    let wrong: [(&[Step], &str); 4] = [
        (&[Key(1, CUTS), Given], "Cancel of key 1,"),
        (
            &[
                Cut(1),
                Key(1, CUTS),
                Key(2, CUTS),
                Given,
                Cut(3),
                Key(3, CUTS),
            ],
            "Cancel of key 2,",
        ),
        (&[Cut(1), Key(1, PAUSES), Given], "TogglePause of key 1,"),
        // Out of the hook's order.
        (
            &[Cut(2), Cut(1), Key(1, CUTS), Key(2, CUTS), Given],
            "Cancel of key 1,",
        ),
    ];
    for (steps, what) in wrong {
        let found = lost(&Process::of(log(steps)));
        assert!(
            matches!(found.as_slice(), [only] if only.contains(what)),
            "{what}: {found:?}"
        );
    }
    // The same log, begun in mid-run: speech may have taken what it lacks.
    let mut begun = log(&[Key(1, CUTS), Given]);
    begun.lacks = Some(Lacks {
        first: NonZeroU64::new(2).unwrap(),
        count: 0,
    });
    for line in &mut begun.lines {
        line.line.t = line.line.t.saturating_add(1_000);
    }
    assert_eq!(lost(&Process::of(begun)), Vec::<String>::new());
}

/// A post of the hook's that does not read is found, by its line's number.
#[test]
fn a_post_that_does_not_read_is_found() {
    let wrong = [
        Took(Role::Core, r#"{"key": {"seq": 1}}"#),
        Took(Role::Core, r#"{"pressed": 1}"#),
        Took(Role::Speech, r#"{"KeyPressed": "one"}"#),
        Took(Role::Speech, r#""Pause""#),
    ];
    let mut missed = Vec::new();
    for step in wrong {
        let Took(_, item) = step else {
            unreachable!("each is one of these");
        };
        let item: Value = serde_json::from_str(item).unwrap();
        // One of each thread's, so that the log holds both.
        let process = Process::of(log(&[Cut(1), Key(1, CUTS), step]));
        let at = process.lines.iter().position(|line| {
            matches!(&line.kind, Kind::Take(Take::Key { item: took, .. })
                if serde_json::from_str::<Value>(took.text()).unwrap() == item)
        });
        let line = format!("line {} does not read", process.numbers[at.unwrap()]);
        let found = lost(&process);
        if !matches!(found.as_slice(), [only] if only.starts_with(&line)) {
            missed.push(format!("{item}: {found:?}"));
        }
    }
    assert_eq!(missed, Vec::<String>::new());
}

/// A post of the hook's that is no cut or pause is passed over by its name.
#[test]
fn a_post_of_no_use_here_is_passed_over() {
    let steps = [
        Cut(1),
        Key(1, CUTS),
        Took(Role::Core, r#"{"handled": 1}"#),
        Took(Role::Core, r#"{"wake_refused": {"os_error": null}}"#),
        Took(Role::Speech, r#""StopAllSpeech""#),
    ];
    assert_eq!(lost(&Process::of(log(&steps))), Vec::<String>::new());
}
