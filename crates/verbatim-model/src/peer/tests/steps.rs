//! The rules [`Batch::new`] checks of each step: its bounds, and which
//! earlier answers it may name.

use super::super::batch::{
    Activate, Ancestors, Batch, BatchStep, Before, Candidates, Caret, CaretWait, Check,
    ComparePoints, CompareSelection, Condition, Descendants, EffectTest, FindText, Holds, IsOneOf,
    ListenerBatch, Locate, MAX_BOUND_US, MAX_DEPTH, MAX_FIND_CALLS, MAX_FIND_MATCHES, MAX_NODES,
    MAX_UNITS, MAX_WHOLE_UNITS, MIN_POLL_US, Malformed, Move, MoveBySentence, Op, Point, PointOf,
    Read, ReadColours, ReadRange, ReadText, Related, Sealed, Select, StepHolds, StepPlace, Subject,
    TakeFocus, Test, TextCondition, Through, View, Visible, WaitForCaret, Walk,
};
use super::super::fixtures::sent;
use super::super::{Anchor, Baseline, IdRef};
use crate::batch::Relation;
use crate::matcher::Matcher;
use crate::{TextDetails, TextMovement, TextUnit};

// The places of the steps [`earlier`] gives.
const READ: StepPlace = StepPlace(0);
const CARET: StepPlace = StepPlace(1);
const VISIBLE: StepPlace = StepPlace(2);
const TEXT: StepPlace = StepPlace(3);
const MOVE: StepPlace = StepPlace(4);
const BARRIER: StepPlace = StepPlace(5);

/// The anchor the steps name.
fn anchor() -> IdRef<Anchor> {
    sent(7, 1)
}

/// The selection they name.
fn baseline() -> IdRef<Baseline> {
    sent(8, 1)
}

fn read_text(subject: Subject, at: Point, count: u16, whole: bool) -> ReadText {
    ReadText {
        subject,
        at,
        movement: None,
        unit: TextUnit::Line,
        count,
        details: TextDetails::NONE,
        whole,
        trim: false,
        char_offset: false,
    }
}

const fn moved(subject: Subject, at: Point) -> Move {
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

const fn caret(subject: Subject) -> Caret {
    Caret {
        subject,
        adopt: None,
        char_offset: false,
    }
}

const fn walk(depth: u32, limit: u32, nodes: u32) -> Walk {
    Walk {
        depth,
        view: View::Control,
        matcher: None,
        prune: None,
        include_subject: false,
        limit,
        nodes,
    }
}

fn wait(poll_us: u32, bound_us: u32) -> CaretWait {
    CaretWait {
        from: baseline(),
        line: String::new(),
        offset: 0,
        word: None,
        effect: EffectTest {
            unit: true,
            line: true,
        },
        poll_us,
        bound_us,
        events: false,
    }
}

fn find(subject: Subject, at: Point, read: u8, limit: u8, calls: u8) -> FindText {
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

/// One step of each kind that answers something a later step may name, and
/// a barrier, which answers nothing one may.
fn earlier() -> Vec<Op> {
    let focus = || Subject::Focus(Sealed::fixture());
    vec![
        Read {
            subject: focus(),
            set: Vec::new(),
        }
        .into(),
        caret(focus()).into(),
        Visible { subject: focus() }.into(),
        read_text(focus(), Point::Start, 1, false).into(),
        moved(focus(), Point::Start).into(),
        TakeFocus { subject: focus() }.into(),
    ]
}

/// The batch of `op` after the earlier steps.
fn after_them(op: Op) -> Result<Batch, Malformed> {
    let steps = earlier().into_iter().chain([op]);
    Batch::new(steps.collect())
}

/// Every kind of step with a subject, its subject the answer of `of`.
fn with_subject(of: StepPlace) -> Vec<Op> {
    let subject = || Subject::Result(of);
    let mut steps = vec![
        Read {
            subject: subject(),
            set: Vec::new(),
        }
        .into(),
        Test {
            subject: subject(),
            matcher: Matcher::All(Vec::new()),
        }
        .into(),
        Related {
            subject: subject(),
            relation: Relation::Parent,
            set: Vec::new(),
        }
        .into(),
        Ancestors {
            subject: subject(),
            until: Vec::new(),
            depth: 1,
            include_subject: false,
            verdicts: Vec::new(),
            set: Vec::new(),
        }
        .into(),
        Descendants {
            subject: subject(),
            walk: walk(1, 1, 1),
            set: Vec::new(),
        }
        .into(),
        IsOneOf {
            subject: subject(),
            candidates: Candidates::Equal(sent(9, 1), Vec::new()),
        }
        .into(),
        Activate { subject: subject() }.into(),
        caret(subject()).into(),
        CompareSelection {
            subject: subject(),
            before: Before::Baseline(baseline()),
            after: CARET,
        }
        .into(),
        MoveBySentence {
            subject: subject(),
            from: anchor(),
            forward: true,
            details: TextDetails::NONE,
        }
        .into(),
        WaitForCaret {
            subject: subject(),
            wait: wait(MIN_POLL_US, 0),
        }
        .into(),
        Visible { subject: subject() }.into(),
        ReadColours {
            subject: subject(),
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
    let subject = || Subject::Result(of);
    let range = |start, end, through| ReadRange {
        subject: subject(),
        start,
        end,
        through,
        trim: false,
    };
    let (point, other) = (|| point.clone(), || other.clone());
    let past = |start, end| Some(Through { start, end });
    vec![
        read_text(subject(), point(), 1, false).into(),
        range(point(), other(), None).into(),
        range(other(), point(), None).into(),
        range(other(), other(), past(point(), other())).into(),
        range(other(), other(), past(other(), point())).into(),
        Select {
            subject: subject(),
            start: other(),
            end: point(),
            through: None,
        }
        .into(),
        Locate {
            subject: subject(),
            at: point(),
        }
        .into(),
        moved(subject(), point()).into(),
        find(subject(), point(), 1, 1, 1).into(),
        ComparePoints {
            subject: subject(),
            point: other(),
            than: point(),
        }
        .into(),
    ]
}

#[test]
fn a_subject_is_an_earlier_answer_of_nodes() {
    let kinds: std::collections::BTreeSet<_> = with_subject(READ).iter().map(Op::kind).collect();
    assert_eq!(kinds.len(), 20, "every kind with a subject");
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
                subject: Subject::Focus(Sealed::fixture()),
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
            subject: Subject::Focus(Sealed::fixture()),
            before,
            after,
        };
        after_them(op.into()).err()
    };
    let colours = |screen, top| {
        let op = ReadColours {
            subject: Subject::Focus(Sealed::fixture()),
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
        let step = Visible {
            subject: Subject::Focus(Sealed::fixture()),
        };
        after_them(BatchStep { step, when }.into()).err()
    };
    let refused = Some(Malformed::StepNamed);
    for (on, check, expected) in [
        (READ, Check::Found, None),
        (CARET, Check::Found, None),
        (MOVE, Check::Found, None),
        (BARRIER, Check::Found, refused),
        (READ, Check::Matched, refused),
    ] {
        let found = when(Holds::Step(StepHolds { on, check }));
        assert_eq!(found, expected, "{on:?} {check:?}");
        // A step with no text tests an earlier answer by the same rule.
        let test = StepHolds { on, check };
        let when = Some(Condition {
            test,
            negated: false,
        });
        let step = Activate {
            subject: Subject::Focus(Sealed::fixture()),
        };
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

/// Each step at a bound is taken, and past it refused.
#[test]
fn a_step_past_a_bound_is_refused() {
    let focus = || Subject::Focus(Sealed::fixture());
    let ancestors = |depth| {
        Op::from(Ancestors {
            subject: focus(),
            until: Vec::new(),
            depth,
            include_subject: false,
            verdicts: Vec::new(),
            set: Vec::new(),
        })
    };
    let descendants = |walk| {
        Op::from(Descendants {
            subject: focus(),
            walk,
            set: Vec::new(),
        })
    };
    let text = |count, whole| Op::from(read_text(focus(), Point::Start, count, whole));
    let waits = |poll, bound| {
        Op::from(WaitForCaret {
            subject: focus(),
            wait: wait(poll, bound),
        })
    };
    let finds = |read, limit, calls| Op::from(find(focus(), Point::Start, read, limit, calls));
    for (at, past) in [
        (ancestors(MAX_DEPTH), ancestors(MAX_DEPTH + 1)),
        (
            descendants(walk(MAX_DEPTH, 1, 1)),
            descendants(walk(MAX_DEPTH + 1, 1, 1)),
        ),
        (
            descendants(walk(1, MAX_NODES, MAX_NODES)),
            descendants(walk(1, 1, MAX_NODES + 1)),
        ),
        (descendants(walk(1, 2, 2)), descendants(walk(1, 3, 2))),
        (text(1, false), text(0, false)),
        (text(MAX_UNITS, false), text(MAX_UNITS + 1, false)),
        (text(MAX_WHOLE_UNITS, true), text(MAX_WHOLE_UNITS + 1, true)),
        (waits(MIN_POLL_US, 1), waits(MIN_POLL_US - 1, 1)),
        (
            waits(MIN_POLL_US, MAX_BOUND_US),
            waits(MIN_POLL_US, MAX_BOUND_US + 1),
        ),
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

/// A batch with the step only an outpost takes is no listener's: it cannot
/// be made one, and does not decode as one (`docs/design/protocol.md`,
/// change 3).
#[test]
fn a_batch_with_an_outposts_step_is_no_listeners() {
    let caret = WaitForCaret {
        subject: Subject::Focus(Sealed::fixture()),
        wait: wait(MIN_POLL_US, MAX_BOUND_US),
    };
    let batch = Batch::new(vec![caret.into()]).unwrap();
    let text = serde_json::to_string(&batch).unwrap();
    assert!(ListenerBatch::try_from(batch).is_err());
    assert!(serde_json::from_str::<ListenerBatch>(&text).is_err());
    assert!(serde_json::from_str::<Batch>(&text).is_ok());
    let read = Batch::new(vec![
        Visible {
            subject: Subject::Focus(Sealed::fixture()),
        }
        .into(),
    ])
    .unwrap();
    let text = serde_json::to_string(&read).unwrap();
    let listener = ListenerBatch::try_from(read).unwrap();
    assert_eq!(serde_json::to_string(&listener).unwrap(), text);
    assert!(serde_json::from_str::<ListenerBatch>(&text).is_ok());
}
