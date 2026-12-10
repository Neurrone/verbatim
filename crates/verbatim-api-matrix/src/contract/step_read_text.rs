//! `step ReadText` as a remote program: units from the caret, after a
//! caret read in the same program, a span, and units after a movement;
//! and the program's `call` and `answer` lines, as the recording writes
//! them (`docs/design/recording.md`, section 3.1).

use std::collections::BTreeSet;
use std::num::{NonZeroU32, NonZeroU64};

use verbatim_recording::ids::{LogId, ObjectId, ReaderRole};
use verbatim_recording::line::Kind;
use verbatim_recording::memory::Memory;
use verbatim_recording::raw::Raw as Recorded;

use verbatim_model::peer::batch::{
    Caret, Done, Op, Point, PointOf, ReadText, StepOutcome, StepPlace, Subject,
};
use verbatim_model::{TextDetails, TextMovement, TextUnit};

use super::check;
use crate::common::{Api, MockApp};

fn read(subject: Subject, at: Point, (unit, count, whole): (TextUnit, u16, bool)) -> ReadText {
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
/// run is recorded: the program's answer holds its status, its extended
/// error and each operand it gave back, each range named once, and every
/// object the call names, the element it imports among them, is given by
/// an answer before it and released after it.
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
    let outcomes = check(&app, |node| {
        let caret = Op::from(Caret {
            subject: node(),
            adopt: None,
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

/// Every object a raw value names, in order.
fn objects(raw: &Recorded, named: &mut Vec<ObjectId>) {
    match raw {
        Recorded::Object(object) => named.push(*object),
        Recorded::List(items) => {
            for item in items {
                objects(item, named);
            }
        }
        Recorded::Int(_)
        | Recorded::Uint(_)
        | Recorded::Float(_)
        | Recorded::Bool(_)
        | Recorded::Str(_)
        | Recorded::Bytes(_)
        | Recorded::Hresult(_)
        | Recorded::Variant(_)
        | Recorded::Operand(_)
        | Recorded::Null
        | Recorded::NotSupported
        | Recorded::Unrecognized => {}
    }
}

/// Checks the remote program's `call` and `answer` lines in `memory`.
fn recorded_program(memory: &Memory) {
    let log = memory.log().expect("the loader takes the log");
    let lines = &log.lines;
    let at = |n: NonZeroU64| lines.iter().position(|line| line.n == n).expect("a line");
    let given_before = |object: ObjectId, before: usize| {
        lines[..before].iter().any(|line| {
            let Kind::Answer(answer) = &line.line.kind else {
                return false;
            };
            let mut named = Vec::new();
            objects(&answer.result, &mut named);
            named.contains(&object)
        })
    };
    let released_after = |object: ObjectId, after: usize| {
        lines[after..].iter().any(
            |line| matches!(&line.line.kind, Kind::Release(release) if release.object == object),
        )
    };
    let mut programs = 0;
    for (place, numbered) in lines.iter().enumerate() {
        let Kind::Call(call) = &numbered.line.kind else {
            continue;
        };
        if call.kind != "uia remote program" {
            continue;
        }
        programs += 1;
        let Some(answered) = lines[place..]
            .iter()
            .find_map(|line| {
                if let Kind::Answer(answer) = &line.line.kind
                    && answer.call == numbered.n
                {
                    Some((line.n, answer))
                } else {
                    None
                }
            })
        else {
            panic!("the program at line {} has no answer", numbered.n);
        };
        let (answer_n, answer) = answered;
        let answer_at = at(answer_n);
        // Its bytes, and its imports: the element first, by its id.
        let [Recorded::Bytes(_), Recorded::List(imports)] = call.args.as_slice() else {
            panic!("the program's arguments: {:?}", call.args);
        };
        let Some(Recorded::Object(element)) = imports.first() else {
            panic!("the program imports no element first: {imports:?}");
        };
        assert!(
            given_before(*element, place),
            "the element {element} was given before"
        );
        assert!(
            released_after(*element, place),
            "the element {element} is released"
        );
        // Its status and extended error, both success, and the operands
        // it gave back, each with its id.
        let Recorded::List(parts) = &answer.result else {
            panic!("the program's answer: {:?}", answer.result);
        };
        let [
            Recorded::Int(0),
            Recorded::Hresult(0),
            Recorded::List(operands),
        ] = parts.as_slice()
        else {
            panic!("the program's answer: {parts:?}");
        };
        assert!(!operands.is_empty(), "the operands given back");
        for operand in operands {
            assert!(
                matches!(operand, Recorded::List(pair) if matches!(pair.as_slice(), [Recorded::Uint(_), _])),
                "an operand by its id: {operand:?}"
            );
        }
        // Each object the answer gives is named once, and released after.
        let mut named = Vec::new();
        objects(&answer.result, &mut named);
        let once: BTreeSet<_> = named.iter().collect();
        assert_eq!(once.len(), named.len(), "each object named once: {named:?}");
        for object in named {
            assert!(released_after(object, answer_at), "{object} is released");
        }
    }
    assert!(programs > 0, "a program was recorded");
}
