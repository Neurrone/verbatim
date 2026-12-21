//! `step ReadText` as a remote program: units from the caret, after a
//! caret read in the same program, a span, and units after a movement;
//! and the program's typed call and its answer, as the recording writes
//! them.

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU32, NonZeroU64};

use verbatim_recording::ids::{LogId, ObjectId, ReaderRole, RefId};
use verbatim_recording::line::{Kind, Returned, Typed};
use verbatim_recording::memory::Memory;
use verbatim_windows_calls::api::program::{ProgramAnswer, ProgramFailure};
use verbatim_windows_calls::api::{Call, UiaCall};

use verbatim_model::{TextDetails, TextMovement, TextUnit};
use verbatim_protocol::peer::TextNodeRef;
use verbatim_protocol::peer::batch::{
    Caret, Done, Op, Point, PointOf, ReadText, StepOutcome, StepPlace, Subject,
};

use super::check_recorded;
use crate::common::{Api, MockApp};

fn read(
    subject: Subject<TextNodeRef>,
    at: Point,
    (unit, count, whole): (TextUnit, u16, bool),
) -> ReadText {
    ReadText {
        subject,
        at,
        movement: None,
        unit,
        count,
        details: TextDetails::NONE,
        whole,
        trim: false,
        char_offset: true,
    }
}

/// The program reads, as the calls do: the lines from the caret a caret
/// read before it in the same program found; two words as one span; and
/// characters after a movement from the end of the first read's line. Its
/// run is recorded as one typed call of its steps' shapes: its answer holds
/// each register read, each range named once and released after, and each
/// object the call names, the element it imports among them, is given by
/// an answer before it, and its first reference released after it. Every
/// clone of either is released too.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn contract() {
    let memory = Memory::install(LogId::Reader {
        role: ReaderRole::Outpost,
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
        peer: NonZeroU64::MIN,
    })
    .expect("the test's recorder");
    let mut app = MockApp::start(Api::Uia);
    app.apply("caret notes 3");
    let outcomes = check_recorded(&app, memory.recorder, |node| {
        let caret = Op::from(Caret {
            subject: node(),
            char_offset: false,
        });
        let at_caret = Point::Of(StepPlace(0), PointOf::Caret);
        let lines = read(node(), at_caret, (TextUnit::Line, 3, false));
        let words = read(node(), Point::Start, (TextUnit::Word, 2, true));
        let after = Point::Of(StepPlace(1), PointOf::ChunkEnd);
        let mut characters = read(node(), after, (TextUnit::Character, 3, false));
        characters.movement = Some(TextMovement {
            unit: TextUnit::Line,
            count: 1,
        });
        vec![
            caret,
            Op::from(lines),
            Op::from(words),
            Op::from(characters),
        ]
    });
    let texts: Vec<Vec<&str>> = outcomes
        .iter()
        .filter_map(|outcome| match outcome {
            StepOutcome::Done(Done::ReadText(read)) => Some(
                read.chunks
                    .iter()
                    .map(|chunk| chunk.text.as_str())
                    .collect(),
            ),
            StepOutcome::Done(_)
            | StepOutcome::Refused(_)
            | StepOutcome::NotThere(_)
            | StepOutcome::Failed(_)
            | StepOutcome::Skipped => None,
        })
        .collect();
    assert_eq!(texts.len(), 3, "{outcomes:?}");
    assert_eq!(texts[0].first(), Some(&"alpha line\n"), "{outcomes:?}");
    recorded_program(&memory);
}

/// Checks the remote program's typed `call` and its answer in `memory`.
fn recorded_program(memory: &Memory) {
    let log = memory.log().expect("the loader takes the log");
    let lines = &log.lines;
    // Each typed call's answer, by its call's line number.
    let answers: BTreeMap<NonZeroU64, (usize, &Returned)> = lines
        .iter()
        .enumerate()
        .filter_map(|(place, line)| {
            if let Kind::Returned(returned) = &line.line.kind {
                Some((returned.call, (place, returned)))
            } else {
                None
            }
        })
        .collect();
    // An object an answer gave.
    let given_before = |object: ObjectId, before: usize| {
        lines[..before].iter().any(|line| {
            let Kind::Typed(Typed(call)) = &line.line.kind else {
                return false;
            };
            answers.get(&line.n).is_some_and(|(_, returned)| {
                call.answered(&returned.answer)
                    .is_ok_and(|named| named.contains(&object))
            })
        })
    };
    let released = |reference: RefId, object: ObjectId, after: usize| {
        lines[after..].iter().any(|line| {
            matches!(&line.line.kind, Kind::Release(release)
                if release.reference == reference && release.object == object)
        })
    };
    // Its first reference after `after`, and each clone after its `copy`.
    let released_after = |object: ObjectId, after: usize| {
        released(RefId::first(object), object, after)
            && lines.iter().enumerate().all(|(place, line)| {
                let Kind::Copy(copied) = &line.line.kind else {
                    return true;
                };
                copied.object != object || released(copied.reference, object, place)
            })
    };
    let mut programs = 0;
    for (place, numbered) in lines.iter().enumerate() {
        let Kind::Typed(Typed(call)) = &numbered.line.kind else {
            continue;
        };
        let Call::Uia(UiaCall::Run {
            element,
            ranges,
            shapes,
        }) = call
        else {
            continue;
        };
        programs += 1;
        // Its steps' shapes, never its bytecode, and its imports by id: the
        // element, and the ranges found by calls.
        assert_eq!(shapes.len(), 4, "the program's steps: {shapes:?}");
        for object in std::iter::once(element).chain(ranges) {
            assert!(
                given_before(*object, place),
                "the object {object} was given before"
            );
            assert!(
                released_after(*object, place),
                "the object {object} is released"
            );
        }
        let Some((answer_at, returned)) = answers.get(&numbered.n) else {
            panic!("the program at line {} has no answer", numbered.n);
        };
        // Its answer: every register read, the text found, and each range
        // it gives named once and released after.
        let answer: ProgramAnswer<ObjectId> = serde_json::from_str::<
            Result<ProgramAnswer<ObjectId>, ProgramFailure>,
        >(returned.answer.text())
        .expect("a program's answer")
        .unwrap_or_else(|failure| panic!("the program failed: {failure}"));
        assert_eq!(answer.text, Ok(true), "the field has a text");
        assert_eq!(answer.steps.len(), 4, "a read per step: {answer:?}");
        let named = call
            .answered(&returned.answer)
            .expect("the answer's objects");
        assert!(!named.is_empty(), "the ranges the program gave back");
        let once: BTreeSet<_> = named.iter().collect();
        assert_eq!(once.len(), named.len(), "each object named once: {named:?}");
        for object in named {
            assert!(released_after(object, *answer_at), "{object} is released");
        }
    }
    assert!(programs > 0, "a program was recorded");
}
