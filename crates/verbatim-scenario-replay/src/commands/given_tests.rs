//! What the hosts were given, held against what was said, in the orders a run of
//! speech has and with each broken.

use std::num::NonZeroU32;

use serde_json::{Value, json};
use verbatim_protocol::peer::Time;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::Recorded;
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, Observed, SpeechLines as _, carrier};

use super::*;

/// A line of the log.
#[derive(Clone, Copy)]
enum Step {
    /// Core said this utterance, of [`items`].
    Said(u64),
    /// A host was given this part of this utterance: these of its items.
    Given(u32, u64, &'static [SpeechItem]),
    /// The audio thread is to drop the parts from the first to before the second.
    Dropped(u32, u32),
    /// It is to drop each part below this.
    Lowest(u32),
    /// Speech took that this part reached this mark.
    Reached(u32, u32),
    /// Speech took that this part played to its end.
    Played(u32),
    /// This utterance was heard to its end.
    Heard(u64),
    /// This was handed on by this route, and taken.
    Handed(Route, &'static str),
    /// Speech wrote this of what it did, with this content.
    Wrote(&'static str, &'static str),
}
use Step::{Dropped, Given, Handed, Heard, Lowest, Played as Done, Reached, Said as Says, Wrote};

const MARK: SpeechItem = SpeechItem::Mark(IndexMark::Speech(SpeechMark(7)));
const SOUND: SpeechItem = SpeechItem::Mark(IndexMark::Sound(0));
const HIGH: SpeechItem = SpeechItem::Pitch(30);
const LETTER: SpeechItem = SpeechItem::Character('c');
const PAUSE: SpeechItem = SpeechItem::Break {
    milliseconds: 1_000,
};

/// What `text` says, for the life of the test.
fn text(text: &str) -> SpeechItem {
    SpeechItem::Text(text.to_owned())
}

fn leaked(items: Vec<SpeechItem>) -> &'static [SpeechItem] {
    items.leak()
}

/// What each utterance says: words, a sound, a mark, a character, and a break
/// after words in another pitch.
fn items() -> Vec<SpeechItem> {
    vec![
        text("one "),
        SOUND,
        text("two"),
        MARK,
        HIGH,
        text("three"),
        LETTER,
        PAUSE,
    ]
}

/// What is found of a log whose lines are `steps`.
fn found(steps: &[Step]) -> Vec<String> {
    unlike(&log(steps))
}

/// A log whose lines are `steps`.
fn log(steps: &[Step]) -> Process {
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    let recorder = memory.recorder;
    let sequence = |id, items| SpeechSequence {
        utterance: UtteranceId(id),
        trace_id: "core-1:1".parse().unwrap(),
        language: None,
        items,
    };
    let part = OutputGeneration;
    let control = |control| drop(recorder.send(Route::SpeechToAudio, json!({"Control": control})));
    let played = |played: Played| {
        let sent = recorder.send(Route::SpeechInbox, ToSpeech::Played(played));
        recorder.take(sent);
    };
    for step in steps {
        match *step {
            Says(id) => {
                let said = json!({"Say": {"sequence": sequence(id, items())}});
                drop(recorder.send(Route::ToSpeech, said));
            }
            Given(generation, id, items) => {
                let speak = ToHost::Speak {
                    generation: part(generation),
                    sequence: sequence(id, items.to_vec()),
                };
                drop(recorder.send(Route::SpeechToHost, json!({"Host": [1, speak]})));
            }
            Dropped(from, to) => control(json!({"Dropped": part(from)..part(to)})),
            Lowest(lowest) => control(json!({"Lowest": lowest})),
            Reached(generation, mark) => played(Played::Mark {
                generation: part(generation),
                mark: SpeechMark(mark),
                at: Time(1),
            }),
            Done(generation) => played(Played::Finished {
                generation: part(generation),
                at: Time(1),
            }),
            Heard(id) => Carrier::<carrier::Speech>::of(recorder)
                .observe(|| Recorded::of(END, &json!({"utterance": id})).map(Observed::Speech)),
            Handed(route, item) => {
                let item: Value = serde_json::from_str(item).unwrap();
                let sent = recorder.send(route, item);
                recorder.take(sent);
            }
            Wrote(what, item) => {
                let item: Value = serde_json::from_str(item).unwrap();
                Carrier::<carrier::Speech>::of(recorder)
                    .observe(|| Recorded::of(what, &item).map(Observed::Speech));
            }
        }
    }
    Process::of(memory.log().unwrap())
}

/// An utterance is given whole, in one part or cut anywhere in its texts, its
/// pitch said again; and what was dropped is given again from its last mark
/// reached, or from where it began, but for a part that had played.
#[test]
fn what_was_said_and_given_whole_is_found_right() {
    let whole = leaked(items());
    let first = leaked(vec![text("one "), SOUND, text("t")]);
    let second = leaked(vec![text("wo"), MARK, HIGH, text("thr")]);
    let third = leaked(vec![HIGH, text("ee"), LETTER, PAUSE]);
    let from_mark = leaked(vec![HIGH, text("three"), LETTER, PAUSE]);
    let right: [&[Step]; 7] = [
        &[Says(1), Given(0, 1, whole), Done(0), Heard(1)],
        &[
            Says(1),
            Given(0, 1, first),
            Given(1, 1, second),
            Given(2, 1, third),
            Heard(1),
        ],
        // A later one is taken back with an earlier, and both are given again.
        &[
            Says(1),
            Says(2),
            Given(0, 1, whole),
            Given(1, 2, whole),
            Lowest(2),
            Given(2, 1, whole),
            Given(3, 2, whole),
            Heard(1),
            Heard(2),
        ],
        &[
            Says(1),
            Given(0, 1, whole),
            Reached(0, 7),
            Lowest(1),
            Given(1, 1, from_mark),
            Heard(1),
        ],
        // Its first part plays on, and its second, dropped, is given again.
        &[
            Says(1),
            Given(0, 1, first),
            Given(1, 1, second),
            Dropped(1, 2),
            Given(2, 1, second),
            Given(3, 1, third),
            Heard(1),
        ],
        &[
            Says(1),
            Given(0, 1, first),
            Done(0),
            Given(1, 1, second),
            Lowest(2),
            Given(2, 1, second),
            Given(3, 1, third),
            Heard(1),
        ],
        // Cut, with the rest of it given to none.
        &[Says(1), Says(2), Given(0, 1, first), Lowest(1)],
    ];
    for (at, steps) in right.iter().enumerate() {
        assert_eq!(found(steps), Vec::<String>::new(), "{at}");
    }
}

/// Each way for a host to be given other than what was said is found, once.
#[test]
fn what_was_given_otherwise_is_found() {
    let whole = leaked(items());
    let first = leaked(vec![text("one "), SOUND, text("t")]);
    let second = leaked(vec![text("wo"), MARK, HIGH, text("three"), LETTER, PAUSE]);
    let no_sound = leaked(vec![
        text("one "),
        text("two"),
        MARK,
        HIGH,
        text("three"),
        LETTER,
        PAUSE,
    ]);
    let no_pitch = leaked(vec![
        text("one "),
        SOUND,
        text("two"),
        MARK,
        text("three"),
        LETTER,
        PAUSE,
    ]);
    let no_mark = leaked(vec![text("wo"), HIGH, text("three"), LETTER, PAUSE]);
    let from_mark = leaked(vec![HIGH, text("three"), LETTER, PAUSE]);
    let no_letter = leaked(vec![text("wo"), MARK, HIGH, text("threec"), PAUSE]);
    let no_pause = leaked(vec![text("wo"), MARK, HIGH, text("three"), LETTER]);
    let wrong: [(&str, &[Step]); 13] = [
        (
            "was heard, but",
            &[Says(1), Given(0, 1, first), Given(1, 1, no_pause), Heard(1)],
        ),
        (
            "where",
            &[
                Says(1),
                Given(0, 1, first),
                Given(1, 1, no_letter),
                Heard(1),
            ],
        ),
        ("where", &[Says(1), Given(0, 1, no_sound), Heard(1)]),
        ("where", &[Says(1), Given(0, 1, no_pitch), Heard(1)]),
        (
            "where",
            &[Says(1), Given(0, 1, first), Given(1, 1, no_mark), Heard(1)],
        ),
        // The second part is given again with nothing dropped.
        (
            "where \"\" was next",
            &[
                Says(1),
                Given(0, 1, first),
                Given(1, 1, second),
                Given(2, 1, second),
            ],
        ),
        ("was heard, but", &[Says(1), Heard(1)]),
        ("was heard, but", &[Says(1), Given(0, 1, first), Heard(1)]),
        // Taken up again too early, past a mark, and too late, with none reached.
        (
            "where",
            &[
                Says(1),
                Given(0, 1, whole),
                Reached(0, 7),
                Lowest(1),
                Given(1, 1, whole),
            ],
        ),
        (
            "where",
            &[
                Says(1),
                Given(0, 1, whole),
                Lowest(1),
                Given(1, 1, from_mark),
            ],
        ),
        (
            "utterance u1 after the later u2",
            &[Says(1), Says(2), Given(0, 2, whole), Given(1, 1, whole)],
        ),
        (
            "which had ended",
            &[Says(1), Given(0, 1, whole), Heard(1), Given(1, 1, whole)],
        ),
        ("which Core never said", &[Given(0, 1, whole)]),
    ];
    for (at, (what, steps)) in wrong.iter().enumerate() {
        let found = found(steps);
        assert!(
            matches!(found.as_slice(), [only] if only.contains(what)),
            "{at}, {what}: {found:?}"
        );
    }
}

/// A line whose name or content the check does not know is found, by its number,
/// whichever of the messages it reads the line holds.
#[test]
fn a_line_that_does_not_read_is_found() {
    let wrong = [
        Handed(Route::ToSpeech, r#"{"Say": {"utterance": {}}}"#),
        Handed(Route::ToSpeech, r#"{"Speak": 1}"#),
        Handed(Route::SpeechToHost, r#"{"Host": [1, {"Speak": {}}]}"#),
        Handed(Route::SpeechToHost, r#"{"Host": [1, {"Utter": {}}]}"#),
        Handed(Route::SpeechToHost, r#"{"ToHost": [1, {"Cancel": 1}]}"#),
        Handed(Route::SpeechToAudio, r#"{"Control": {"Lowest": "one"}}"#),
        Handed(Route::SpeechToAudio, r#"{"Control": {"Least": 1}}"#),
        Handed(Route::SpeechToAudio, r#"{"Controls": {"Lowest": 1}}"#),
        Handed(Route::SpeechInbox, r#"{"Played": {"Mark": {"mark": 1}}}"#),
        Handed(Route::SpeechInbox, r#"{"Played": {"Reached": {}}}"#),
        Handed(Route::SpeechInbox, r#"{"Playing": {}}"#),
        Wrote(END, r#"{"id": 1}"#),
        Wrote(CUT, r#"{"utterance": "one"}"#),
        Wrote(FAILED, "null"),
    ];
    let mut missed = Vec::new();
    for step in wrong {
        let (Handed(_, item) | Wrote(_, item)) = step else {
            unreachable!("each is one of these");
        };
        let item: Value = serde_json::from_str(item).unwrap();
        let process = log(&[step]);
        let at = process.lines.iter().position(|line| {
            let text = match &line.kind {
                Kind::Send(Sent::Hand { item, .. }) => item.text(),
                Kind::Speech(speech) => speech.item.text(),
                _ => return false,
            };
            serde_json::from_str::<Value>(text).unwrap() == item
        });
        let line = format!("line {} does not read", process.numbers[at.unwrap()]);
        let found = unlike(&process);
        if !matches!(found.as_slice(), [only] if only.starts_with(&line)) {
            missed.push(format!("{item}: {found:?}"));
        }
    }
    assert_eq!(missed, Vec::<String>::new());
}

/// A message the check has no use for is passed over: an ask of Core's once it
/// reads whole, any other by its name.
#[test]
fn a_message_of_no_use_here_is_passed_over() {
    let steps = [
        Handed(
            Route::ToSpeech,
            r#"{"ApplySpeech": {"request": 1, "asked": {
                "first": {"synthesizer": "espeak", "settings": []},
                "fallbacks": [], "trim_leading_silence": true}}}"#,
        ),
        Handed(Route::ToSpeech, r#""StopAllSpeech""#),
        Handed(Route::ToSpeech, r#"{"DropStaleSpeech": [1]}"#),
        Handed(Route::SpeechToHost, r#"{"Host": [1, {"Cancel": 1}]}"#),
        Handed(Route::SpeechToHost, r#"{"ReadOn": 1}"#),
        Handed(Route::SpeechToAudio, r#"{"Control": {"Pause": true}}"#),
        Handed(
            Route::SpeechToAudio,
            r#"{"Lane": {"Register": {"generation": 1}}}"#,
        ),
        Handed(Route::SpeechInbox, r#""Quitting""#),
        Handed(
            Route::SpeechInbox,
            r#"{"Played": {"Lost": {"through": 1}}}"#,
        ),
        Wrote("paused", r#"{"paused": true}"#),
    ];
    assert_eq!(found(&steps), Vec::<String>::new());
}
