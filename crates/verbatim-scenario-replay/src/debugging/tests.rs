//! What a recording holds for debugging is told in plain words, over lines of a log's
//! that no replay judges.

use std::num::NonZeroU32;

use serde_json::json;
use verbatim_model::{Pid, UtteranceId, synth::SynthId};
use verbatim_protocol::peer::PeerGeneration;
use verbatim_protocol::peer::end::ENDED_BY_GUARDIAN;
use verbatim_protocol::peer::fixtures::request;
use verbatim_recording::line::{Json, Pass};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::Recorder;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_speech::reducer::HostNumber;

use super::*;

#[test]
fn a_time_is_told_as_a_date_and_a_time_to_the_second() {
    assert_eq!(dated(0), "1 January 1970 at 00:00:00 UTC");
    assert_eq!(
        dated(951_786_123_999_999),
        "29 February 2000 at 01:02:03 UTC"
    );
    assert_eq!(
        dated(1_798_317_381_000_000),
        "26 December 2026 at 20:36:21 UTC"
    );
}

/// What the log that `write` writes tells under its heading, a line each, but for the
/// times.
fn told_of(id: LogId, write: impl FnOnce(&'static Recorder)) -> Vec<String> {
    let memory = Memory::start(id).unwrap();
    write(memory.recorder);
    let told = told([memory.log().unwrap()].iter());
    let (heading, lines) = told.split_first().unwrap();
    let start = "For debugging, not compared, in milliseconds from the recording's first line";
    assert!(heading.starts_with(start), "{heading}");
    let lines = lines.iter().map(|line| {
        let (_, line) = line.split_once(" ms").expect("its time");
        line.trim_start_matches([':', ',', ' ']).to_owned()
    });
    lines.collect()
}

const CORE: LogId = LogId::Core {
    pid: NonZeroU32::MIN,
    generation: NonZeroU32::MIN,
};

fn speech<T: serde::Serialize>(what: &str, item: &T) -> Kind {
    Kind::Speech(Recorded::of(what, item).unwrap())
}

fn hand<T: serde::Serialize>(route: Route, item: &T) -> Kind {
    let item = Json::of(item).unwrap();
    Kind::Send(Sent::Hand { route, item })
}

/// A line of each kind that Core's log holds of these, and that no replay judges.
pub(crate) fn kinds() -> Vec<Kind> {
    let host = HostNumber(1);
    let synth = || SynthId::new("espeak");
    let unplayed = |utterance| Unplayed {
        indication: "focus".to_owned(),
        utterance: UtteranceId(utterance),
        why: "why".to_owned(),
    };
    let dropped = |utterance: Option<u64>, why: &str, pieces, audio_us| DroppedAudio {
        utterance: utterance.map(UtteranceId),
        why: why.to_owned(),
        pieces,
        audio_us,
    };
    let not_ended = |child, pid, os_error| NotEnded {
        child,
        pid,
        os_error,
    };
    let reader = Child::Reader(PeerGeneration(request(3)));
    let unrecorded = KeysUnrecorded {
        during_another: 2,
        with_no_state: 1,
        panicked_passed: 1,
        panicked_swallowed: 1,
    };
    let start = json!({ "folder": "C:\\r", "video": true });
    vec![
        speech(
            HOST_STARTED,
            &HostStarted {
                host,
                pid: 9,
                synth: synth(),
            },
        ),
        Kind::Pass(Pass {
            n: 1,
            at: 1,
            padding: 0,
            frames: 480,
            hash: 0,
            loudest: 0,
            underrun: true,
            inputs: Json::of(&()).unwrap(),
        }),
        speech(UNPLAYED, &unplayed(7)),
        speech(UNPLAYED, &unplayed(8)),
        speech(AUDIO_DROPPED, &dropped(Some(7), "why", 2, Some(250_000))),
        speech(AUDIO_DROPPED, &dropped(None, "lost", 1, None)),
        hand(
            Route::ChildNotEnded,
            &not_ended(Child::Host(host), Pid::of::<9>(), Some(5)),
        ),
        hand(
            Route::ChildNotEnded,
            &not_ended(reader, Pid::of::<10>(), None),
        ),
        hand(Route::KeysUnrecorded, &unrecorded),
        hand(
            Route::CoreInbox,
            &json!({ "Control": { "StartRecording": start } }),
        ),
        hand(Route::CoreInbox, &json!({ "Control": "StopRecording" })),
        speech(
            HOST_ENDED,
            &HostEnded {
                code: Some(3_221_225_477),
                host,
                pid: 9,
                synth: synth(),
                why: "its pipe was closed".to_owned(),
            },
        ),
    ]
}

/// Each kind there is, one of each, is told in its words, those alike in one line with
/// their count.
#[test]
fn each_kind_is_told() {
    let lines = told_of(CORE, |recorder| {
        for kind in kinds() {
            recorder.line(&kind).unwrap();
        }
        let sends = ShellCall::SendKeys { keys: Vec::new() };
        let call = recorder
            .line(&Kind::Typed(Typed(Call::Shell(sends))))
            .unwrap();
        let short = Injected::Short {
            taken: 1,
            of: 3,
            code: 5,
        };
        let answer = Json::of(&short).unwrap();
        recorder.line(&Kind::Returned(Returned { call, answer }));
    });
    let expected = r"Core 1 started synthesizer host 1, for espeak. Process 9.
The audio device ran dry with sound waiting.
2 times: The sound for focus was not played: why. The first: Utterance 7.
A synthesizer's audio was dropped: why. Utterance 7, 2 pieces, 250 ms long.
A synthesizer's audio was dropped: lost. An utterance already let go of, 1 piece, its length not known.
Windows would not end synthesizer host 1: Windows' error code 5. Process 9.
Windows would not end reader 3: it gave no code. Process 10.
2 times: The keyboard hook passed a key on while still handling another.
The keyboard hook passed a key on, having no state.
The keyboard hook panicked, and passed the key on.
The keyboard hook panicked, and swallowed the key, which Core was to send.
A client asked for a recording with a video, in C:\r.
A client asked for the recording to stop.
Synthesizer host 1 of Core 1, for espeak, ended: its pipe was closed. Process 9, exit code 0xC0000005.
Windows took only 1 of the 3 key presses and releases Core sent: Windows' error code 5.";
    assert_eq!(lines.join("\n"), expected);
}

/// Each Core's exit is told once, with why it ended, though its code is read twice.
#[test]
fn each_cores_exit_is_told_once() {
    let lines = told_of(LogId::Guardian, |recorder| {
        let ends = CoreEnd::ALL.map(CoreEnd::code);
        let codes = [0xC000_0005, ENDED_BY_GUARDIAN, 99];
        for (n, code) in (1..).zip(ends.into_iter().chain(codes)) {
            let n = NonZeroU32::new(n).unwrap();
            let (pid, created) = (n, 1);
            let start = GenerationLine::Start { n, pid, created };
            recorder.line(&Kind::Generation(start)).unwrap();
            for _ in 0..2 {
                let exit = ExitLine {
                    pid,
                    created: Got::Read(created),
                    code: Got::Read(code),
                };
                recorder.line(&Kind::Exit(exit)).unwrap();
            }
        }
    });
    let reasons = [
        "it stopped as it was asked to",
        "it met a defect it could not go on after",
        "one of its threads panicked",
        "it could not start",
        "no synthesizer could speak",
        "it crashed",
        "the guardian ended it as hung",
        "not a code of Verbatim's",
    ];
    let told: Vec<&str> = lines
        .iter()
        .map(|line| line.split_once(": ").unwrap().1)
        .collect();
    assert_eq!(told, reasons.map(|why| format!("{why}.")));
    assert!(
        lines[5].starts_with("Core 6 ended with exit code 0xC0000005"),
        "{lines:?}"
    );
}

/// Where there is nothing to tell, one sentence says so.
#[test]
fn nothing_to_tell_is_said() {
    assert_eq!(
        told([].iter()),
        ["For debugging, not compared: nothing to list."]
    );
}

/// A line that is not of the form its writer has now is told, not left out.
#[test]
fn a_line_that_cannot_be_read_is_told() {
    let lines = told_of(CORE, |recorder| {
        recorder.line(&speech(UNPLAYED, &json!({ "why": "why" })));
    });
    assert!(
        matches!(lines.as_slice(), [line] if line.contains("cannot be read: missing field")),
        "{lines:#?}"
    );
}
