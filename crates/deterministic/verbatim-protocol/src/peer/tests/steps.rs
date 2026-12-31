//! The rules [`Batch::new`] checks of each step: its bounds, and which
//! earlier answers it may name.

use super::super::batch::{
    Activate, Batch, BatchStep, Before, Candidates, Caret, Check, ComparePoints, CompareSelection,
    Condition, FindText, Holds, IsOneOf, ListenerBatch, Locate, MAX_FIND_CALLS, MAX_FIND_MATCHES,
    MAX_UNITS, MAX_WHOLE_UNITS, Malformed, Move, MoveBySentence, Op, Point, PointOf, Read,
    ReadColours, ReadRange, ReadSet, ReadText, Select, StepHolds, StepPlace, Subject, TakeFocus,
    Test, TextCondition, Through, Visible,
};
use std::num::NonZeroU8;

use super::super::batch::Earlier;
use super::super::fixtures::{node, sent};
use super::super::walk::{
    Ancestors, Budget, DepthAndPause, NodeReads, PathFrom, RawPath, Subtree, UiaControllerFor,
    UpBy, WalkOrder, WalkStop,
};
use super::super::{
    Addressed, Anchor, Baseline, CoreRef, Matcher, ReaderRef, Slot, TextNodeRef, UiaNode,
};
use verbatim_model::property::props;
use verbatim_model::{Role, TextMovement, TextUnit, WindowHandle};

// The places of the steps [`earlier`] gives.
const READ: StepPlace = StepPlace(0);
const CARET: StepPlace = StepPlace(1);
const VISIBLE: StepPlace = StepPlace(2);
const TEXT: StepPlace = StepPlace(3);
const MOVE: StepPlace = StepPlace(4);
const BARRIER: StepPlace = StepPlace(5);
const TEST: StepPlace = StepPlace(6);

/// A window's element, a subject any step takes.
fn element<R: Slot>() -> Subject<R>
where
    Subject<CoreRef<UiaNode>>: Into<Subject<R>>,
{
    Subject::<CoreRef<UiaNode>>::window(WindowHandle::of::<1>()).into()
}

/// Every node the step at `of` answered.
const fn result<R: Slot>(of: StepPlace) -> Subject<R> {
    Subject::earlier(Earlier::fixture(of, None))
}

/// The anchor the steps name.
fn anchor() -> ReaderRef<Anchor> {
    sent(7, 1)
}

/// The selection they name.
fn baseline() -> ReaderRef<Baseline> {
    sent(8, 1)
}

fn read_text(subject: Subject<TextNodeRef>, at: Point, count: u16, whole: bool) -> ReadText {
    ReadText {
        subject,
        at,
        movement: None,
        unit: TextUnit::Line,
        count,
        whole,
        trim: false,
        char_offset: false,
    }
}

const fn moved(subject: Subject<TextNodeRef>, at: Point) -> Move {
    Move {
        subject,
        at,
        movement: TextMovement {
            unit: TextUnit::Word,
            count: 1,
        },
        char_offset: false,
    }
}

const fn caret(subject: Subject<TextNodeRef>) -> Caret {
    Caret {
        subject,
        char_offset: false,
    }
}

fn find(subject: Subject<TextNodeRef>, at: Point, read: u8, limit: u8, calls: u8) -> FindText {
    let at_least_one = |count| NonZeroU8::new(count).expect("a count of one or more");
    let (limit, calls) = (at_least_one(limit), at_least_one(calls));
    FindText {
        subject,
        at,
        needle: "text".to_owned(),
        backward: false,
        unit_start: None,
        read,
        limit,
        calls,
    }
}

/// One step of each kind that answers something a later step may name, a
/// barrier, which answers nothing one may, and a test, whose match a condition may.
fn earlier() -> Vec<Op> {
    vec![
        Read {
            subject: element(),
            set: ReadSet::new(),
        }
        .into(),
        caret(element()).into(),
        Visible { subject: element() }.into(),
        read_text(element(), Point::Start, 1, false).into(),
        moved(element(), Point::Start).into(),
        TakeFocus { subject: element() }.into(),
        Test {
            subject: element(),
            matcher: Matcher::is::<props::Role>(Role::Button),
        }
        .into(),
    ]
}

/// The batch of `op` after the earlier steps.
fn after_them(op: Op) -> Result<Batch, Malformed> {
    let steps = earlier().into_iter().chain([op]);
    Batch::new(steps.collect(), Vec::new())
}

/// Every kind of step with a subject, its subject the answer of `of`.
fn with_subject(of: StepPlace) -> Vec<Op> {
    let mut steps = vec![
        Read {
            subject: result(of),
            set: ReadSet::new(),
        }
        .into(),
        Test {
            subject: result(of),
            matcher: Matcher::is::<props::Role>(Role::Button),
        }
        .into(),
        PathFrom::Raw {
            start: result(of),
            path: RawPath::of([]),
            reads: NodeReads::always(ReadSet::new()),
        }
        .into(),
        UiaControllerFor {
            start: result(of),
            reads: NodeReads::always(ReadSet::new()),
        }
        .into(),
        Ancestors::Raw {
            start: result(of),
            up: UpBy::Parent,
            include_start: false,
            stop: WalkStop::default(),
            reads: NodeReads::always(ReadSet::new()),
        }
        .into(),
        Subtree::Raw {
            start: result(of),
            enter: None,
            levels: DepthAndPause::default(),
            order: WalkOrder::Depth,
            reads: NodeReads::always(ReadSet::new()),
            budget: Budget::MAX,
        }
        .into(),
        IsOneOf {
            subject: result(of),
            candidates: Candidates::Equal(node(9, 1), Vec::new()),
        }
        .into(),
        Activate {
            subject: result(of),
        }
        .into(),
        caret(result(of)).into(),
        CompareSelection {
            subject: result(of),
            before: Before::Baseline(baseline()),
            after: CARET,
            whole: true,
        }
        .into(),
        MoveBySentence {
            subject: result(of),
            from: anchor(),
            forward: true,
        }
        .into(),
        Visible {
            subject: result(of),
        }
        .into(),
        ReadColours {
            subject: result(of),
            screen: VISIBLE,
            top: TEXT,
        }
        .into(),
    ];
    steps.extend(with_points(of, &Point::Start, &Point::End));
    steps
}

/// Every kind of step with points, each with `point` in one place and
/// `other` in the rest.
fn with_points(of: StepPlace, point: &Point, other: &Point) -> Vec<Op> {
    let range = |start, end, through| ReadRange {
        subject: result(of),
        start,
        end,
        through,
        trim: false,
    };
    let (point, other) = (|| point.clone(), || other.clone());
    let past = |start, end| Some(Through { start, end });
    vec![
        read_text(result(of), point(), 1, false).into(),
        range(point(), other(), None).into(),
        range(other(), point(), None).into(),
        range(other(), other(), past(point(), other())).into(),
        range(other(), other(), past(other(), point())).into(),
        Select {
            subject: result(of),
            start: other(),
            end: point(),
            through: None,
        }
        .into(),
        Locate {
            subject: result(of),
            at: point(),
        }
        .into(),
        moved(result(of), point()).into(),
        find(result(of), point(), 1, 1, 1).into(),
        ComparePoints {
            subject: result(of),
            point: other(),
            than: point(),
        }
        .into(),
    ]
}

#[test]
fn a_subject_is_an_earlier_answer_of_nodes() {
    for op in with_subject(READ) {
        let kind = op.kind();
        assert_eq!(after_them(op).err(), None, "{kind:?}");
    }
    for op in with_subject(BARRIER) {
        let kind = op.kind();
        let refused = after_them(op).err();
        assert_eq!(refused, Some(Malformed::StepNamed), "{kind:?}");
    }
}

#[test]
fn every_point_a_step_names_is_one_its_earlier_step_answers() {
    let caret = Point::Of(CARET, PointOf::Caret);
    for op in with_points(READ, &caret, &Point::Start) {
        let label = format!("{op:?}");
        assert_eq!(after_them(op).err(), None, "{label}");
    }
    let none = Point::Of(BARRIER, PointOf::Caret);
    for op in with_points(READ, &none, &Point::Start) {
        let label = format!("{op:?}");
        let refused = after_them(op).err();
        assert_eq!(refused, Some(Malformed::StepNamed), "{label}");
    }
}

#[test]
fn each_point_comes_from_one_kind_of_step() {
    for (point, of) in [
        (PointOf::Caret, CARET),
        (PointOf::SelectionStart, CARET),
        (PointOf::SelectionEnd, CARET),
        (PointOf::ChunkStart, TEXT),
        (PointOf::ChunkEnd, TEXT),
        (PointOf::VisibleStart, VISIBLE),
        (PointOf::VisibleEnd, VISIBLE),
        (PointOf::Moved, MOVE),
    ] {
        for place in [CARET, VISIBLE, TEXT, MOVE] {
            let locate = Locate {
                subject: element(),
                at: Point::Of(place, point),
            };
            let made = after_them(locate.into()).is_ok();
            assert_eq!(made, place == of, "{point:?} of {place:?}");
        }
    }
}

#[test]
fn a_comparison_and_a_colour_read_name_the_steps_they_need() {
    let compare = |before, after| {
        let op = CompareSelection {
            subject: element(),
            before,
            after,
            whole: false,
        };
        after_them(op.into()).err()
    };
    let colours = |screen, top| {
        let op = ReadColours {
            subject: element(),
            screen,
            top,
        };
        after_them(op.into()).err()
    };
    let refused = Some(Malformed::StepNamed);
    assert_eq!(compare(Before::SelectionOf(CARET), CARET), None);
    assert_eq!(compare(Before::SelectionOf(TEXT), CARET), refused);
    assert_eq!(compare(Before::SelectionOf(CARET), TEXT), refused);
    assert_eq!(colours(VISIBLE, TEXT), None);
    assert_eq!(colours(TEXT, TEXT), refused);
    assert_eq!(colours(VISIBLE, VISIBLE), refused);
}

#[test]
fn a_condition_tests_an_earlier_answer_that_can_hold() {
    let when = |test| {
        let when = Some(TextCondition {
            test,
            negated: false,
        });
        let step = Visible { subject: element() };
        after_them(BatchStep { step, when }.into()).err()
    };
    let refused = Some(Malformed::StepNamed);
    for (on, check, expected) in [
        (READ, Check::Found, None),
        (CARET, Check::Found, None),
        (MOVE, Check::Found, None),
        (BARRIER, Check::Found, refused),
        (READ, Check::Matched, refused),
        (BARRIER, Check::Matched, refused),
        (TEST, Check::Matched, None),
    ] {
        let found = when(Holds::Step(StepHolds { on, check }));
        assert_eq!(found, expected, "{on:?} {check:?}");
        // A step with no text tests an earlier answer by the same rule.
        let test = StepHolds { on, check };
        let when = Some(Condition {
            test,
            negated: false,
        });
        let step = Activate { subject: element() };
        let found = after_them(BatchStep { step, when }.into()).err();
        assert_eq!(found, expected, "{on:?} {check:?}, with no text");
    }
    let caret = Point::Of(CARET, PointOf::Caret);
    let none = Point::Of(READ, PointOf::Caret);
    for (point, than, expected) in [
        (caret.clone(), Point::End, None),
        (none.clone(), Point::End, refused),
        (Point::Start, none, refused),
    ] {
        let label = format!("{point:?} {than:?}");
        let found = when(Holds::NotAfter { point, than });
        assert_eq!(found, expected, "{label}");
    }
}

/// A batch has at least one step and at most sixteen, and none names itself.
#[test]
fn a_batch_is_of_one_to_sixteen_steps_none_naming_itself() {
    let batch = |steps: Vec<Op>| Batch::new(steps, Vec::new()).err();
    let of = |count| batch((0..count).map(|_| caret(element()).into()).collect());
    assert_eq!(
        (of(0), of(17)),
        (Some(Malformed::StepCount), Some(Malformed::StepCount))
    );
    assert_eq!((of(1), of(16)), (None, None));
    // Of a kind that answers nodes, so that a later step may name it.
    let own = Read {
        subject: result(StepPlace(0)),
        set: ReadSet::new(),
    };
    assert_eq!(batch(vec![own.into()]), Some(Malformed::StepNamed));
}

/// Each step at a bound is taken, and past it refused.
#[test]
fn a_step_past_a_bound_is_refused() {
    let text = |count, whole| Op::from(read_text(element(), Point::Start, count, whole));
    let finds = |read, limit, calls| Op::from(find(element(), Point::Start, read, limit, calls));
    for (at, past) in [
        (text(1, false), text(0, false)),
        (text(MAX_UNITS, false), text(MAX_UNITS + 1, false)),
        (text(MAX_WHOLE_UNITS, true), text(MAX_WHOLE_UNITS + 1, true)),
        (finds(1, 1, 1), finds(0, 1, 1)),
        (
            finds(1, MAX_FIND_MATCHES, 1),
            finds(1, MAX_FIND_MATCHES + 1, 1),
        ),
        (finds(1, 1, MAX_FIND_CALLS), finds(1, 1, MAX_FIND_CALLS + 1)),
    ] {
        let label = format!("{past:?}");
        assert_eq!(after_them(at).err(), None, "{label}");
        let refused = after_them(past).err();
        assert_eq!(refused, Some(Malformed::Bounds), "{label}");
    }
}

/// A listener's batch travels as the batch it holds.
#[test]
fn a_listeners_batch_travels_as_its_batch() {
    let read = Batch::new(vec![Visible { subject: element() }.into()], Vec::new()).unwrap();
    let text = serde_json::to_string(&read).unwrap();
    let listener = ListenerBatch::from(Addressed::fixture(read));
    assert_eq!(serde_json::to_string(&listener).unwrap(), text);
    assert!(serde_json::from_str::<ListenerBatch>(&text).is_ok());
}
