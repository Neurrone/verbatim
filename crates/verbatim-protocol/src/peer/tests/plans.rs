//! A plan's steps and a walk's ancestors: what each answers, and what a batch
//! that breaks a rule is refused for.

use verbatim_model::WindowHandle;
use verbatim_model::steps::Relation;

use super::{FAILED, Named, answer_telling, answer_to, name, read};
use crate::peer::batch::{
    self, Ancestry, BatchStep, Check, Condition, Done, Malformed, Point, PointOf, ReadSet,
    StepHolds, StepOutcome, StepPlace, StepRefusal, Subject, WalkEnd,
};
use crate::peer::fixtures::{ended, focus_subject, node, node_read, request, result, sent, window};
use crate::peer::plan::Plan;
use crate::peer::step::NodePlace;
use crate::peer::*;

/// An old focus has gone, and a selected item now has its runtime id.
#[test]
fn each_kept_element_answers_for_itself_alone() {
    let of = |run| PeerGeneration(request(run));
    let held = |number, run| fixtures::held(of(run), sent::<Token>(number, 1));
    let (gone, selected) = (Ok(false), Ok(true));
    let kept: ReaderKept = [(sent(1, 1), gone), (sent(2, 1), selected)]
        .into_iter()
        .collect();
    let kept = fixtures::held(of(2), kept);
    assert_eq!(kept.of(&held(1, 2)), Some(gone));
    assert_eq!(kept.of(&held(2, 2)), Some(selected));
    assert_eq!(kept.of(&held(1, 4)), None, "of another run");
}

#[test]
fn a_lone_step_answers_its_own_type_or_its_miss() {
    let node_7 = node(7, 1);
    let number = request(3);
    let ask = || step::Read::<Named>::of(&node_7);
    let found = answer_to(ask(), result(number, read()));
    let found = found.unwrap().unwrap();
    assert_eq!(
        found.name().map(|name| name.map(String::as_str)),
        Ok(Some("Save"))
    );
    let refused = StepOutcome::Refused(StepRefusal::Unsupported);
    let refused = answer_to(ask(), result(number, refused));
    assert_eq!(
        refused.unwrap().unwrap_err(),
        NotRead::Step(StepFailed::Refused(StepRefusal::Unsupported))
    );
}

#[test]
fn a_plan_keeps_every_other_answer_when_one_step_misses() {
    let mut plan = Plan::new();
    let first = plan.add(step::Read::<Named>::of(focus_subject::<NodeRef>()).with_node());
    let parent = plan.add(step::Related::<Named> {
        subject: plan.earlier(&first).unwrap().into(),
        relation: Relation::Parent,
        set: std::marker::PhantomData,
    });
    let number = request(3);
    let results = Outcome::Result(batch::Results {
        steps: vec![read(), StepOutcome::Failed(FAILED)],
    });
    let mut got = answer_to(plan, ended(number, results)).unwrap().unwrap();
    assert_eq!(got.get(parent).unwrap_err(), StepFailed::Failed(FAILED));
    assert_eq!(got.get(first).unwrap().node.id(), node(7, 1).id());
}

/// A read whose answer a later condition tests, and one that tests it, then
/// one that tests that. What the second and third answer, by each outcome:
/// `None` is a false condition, and nothing else.
#[test]
fn a_step_with_a_condition_answers_none_only_when_that_does_not_hold() {
    let skipped = || StepOutcome::Skipped;
    let failed = || StepOutcome::Failed(FAILED);
    let gone = || StepOutcome::NotThere(batch::Missing::Object);
    let none = Ok(false);
    for (outcomes, second, third) in [
        ([read(), read(), read()], Ok(true), Ok(true)),
        ([read(), skipped(), skipped()], none, none),
        ([read(), read(), skipped()], Ok(true), none),
        (
            [read(), failed(), read()],
            Err(StepFailed::Failed(FAILED)),
            Ok(true),
        ),
        (
            [read(), failed(), skipped()],
            Err(StepFailed::Failed(FAILED)),
            Err(StepFailed::Failed(FAILED)),
        ),
        (
            [gone(), skipped(), skipped()],
            Err(StepFailed::NotThere),
            Err(StepFailed::NotThere),
        ),
        (
            [failed(), skipped(), skipped()],
            Err(StepFailed::Failed(FAILED)),
            Err(StepFailed::Failed(FAILED)),
        ),
    ] {
        let label = format!("{outcomes:?}");
        let mut plan = Plan::new();
        let ask = || step::Read::<Named>::of(focus_subject::<NodeRef>());
        let found = |on| Condition {
            test: StepHolds {
                on,
                check: Check::Found,
            },
            negated: false,
        };
        let first = plan.add(ask());
        let holds = found(plan.place(&first).unwrap());
        let then = plan.add_if(ask(), holds);
        let holds = found(plan.place(&then).unwrap());
        let last = plan.add_if(ask(), holds);
        let steps = outcomes.into_iter().collect();
        let results = Outcome::Result(batch::Results { steps });
        let got = answer_to(plan, ended(request(3), results));
        let mut got = got.unwrap().unwrap();
        let mut got = |step| got.get(step).map(|read: Option<Named>| read.is_some());
        assert_eq!((got(then), got(last)), (second, third), "{label}");
    }
}
/// Only a reader that breaks the rules skips a step with no condition: its
/// answer is malformed, never taken for a false condition or a gone object.
#[test]
fn a_step_with_no_condition_is_never_taken_for_a_false_one() {
    let mut plan = Plan::new();
    plan.add(step::Read::<Named>::of(focus_subject::<NodeRef>()));
    let answer = result(request(3), StepOutcome::Skipped);
    assert_eq!(answer_to(plan, answer).unwrap_err(), Malformed::Kind);
}

/// A step past the last place a step can have is named by no later step.
#[test]
fn a_step_past_the_last_place_names_nothing() {
    let mut plan = Plan::new();
    let ask = || step::Read::<Named>::of(&node(7, 1));
    let handles: Vec<_> = (0..=256).map(|_| plan.add(ask())).collect();
    assert_eq!(plan.place(&handles[255]), Ok(StepPlace(255)));
    assert_eq!(plan.place(&handles[256]), Err(NoPlace::PastLast));
}

#[test]
fn a_handle_of_another_plan_names_and_reads_nothing() {
    let mut mine = Plan::new();
    let ask = || step::Read::<Named>::of(&node(7, 1));
    let own = mine.add(ask());
    let other = Plan::new().add(ask());
    assert_eq!(mine.place(&own), Ok(StepPlace(0)));
    assert_eq!(mine.place(&other), Err(NoPlace::OtherPlan));
    assert_eq!(mine.earlier(&other).err(), Some(NoPlace::OtherPlan));
    assert_eq!(
        mine.point(&other, PointOf::Caret).err(),
        Some(NoPlace::OtherPlan)
    );
    let answer = result(request(3), read());
    let (misread, misreads) = std::sync::mpsc::channel();
    let misread = Box::new(move || misread.send(()).unwrap());
    let mut got = answer_telling(mine, answer, misread).unwrap().unwrap();
    assert_eq!(
        got.get(other).unwrap_err(),
        StepFailed::Failed(Failure::Defect)
    );
    assert_eq!(misreads.try_iter().count(), 1);
    assert_eq!(
        got.get(own)
            .unwrap()
            .name()
            .map(|name| name.map(String::as_str)),
        Ok(Some("Save"))
    );
}

#[test]
fn an_answer_that_is_not_its_requests_is_malformed() {
    let number = request(3);
    let ask = || step::Read::<Named>::of(focus_subject::<NodeRef>());
    let malformed = |answer| answer_to(ask(), answer).unwrap_err();
    // Of another kind of step.
    let other = StepOutcome::Done(Done::TakeFocus(()));
    assert_eq!(malformed(result(number, other)), Malformed::Kind);
    // With other properties than the set's.
    let without = node_read(7, 1, PropertyReads::default());
    let without = StepOutcome::Done(Done::Read(without));
    assert_eq!(malformed(result(number, without)), Malformed::Properties);
    // With another number of steps.
    let none = Outcome::Result(batch::Results { steps: vec![] });
    assert_eq!(malformed(ended(number, none)), Malformed::StepCount);
}

pub(super) fn refused(steps: Vec<batch::Op>) -> Malformed {
    batch::Batch::new(steps).unwrap_err()
}

#[test]
fn a_batch_that_breaks_a_rule_is_never_made() {
    // A step that gives no nodes and answers no test.
    let barrier = || {
        batch::Op::from(batch::TakeFocus {
            subject: Subject::<TextNodeRef>::window(WindowHandle::of::<1>()).into(),
        })
    };
    assert_eq!(refused(Vec::new()), Malformed::StepCount);
    assert_eq!(
        refused((0..17).map(|_| barrier()).collect()),
        Malformed::StepCount
    );
    let depth = batch::Ancestors {
        subject: focus_subject(),
        until: Vec::new(),
        depth: 65,
        include_subject: false,
        verdicts: Vec::new(),
        set: ReadSet::new(),
    };
    assert_eq!(refused(vec![depth.into()]), Malformed::Bounds);
    // A step's own answer, and one that gives no nodes.
    let after = |of| {
        batch::Op::from(batch::Activate {
            subject: Subject::earlier(batch::Earlier::fixture(StepPlace(of), None)),
        })
    };
    let own = batch::Read {
        subject: Subject::earlier(batch::Earlier::fixture(StepPlace(0), None)),
        set: ReadSet::new(),
    };
    assert_eq!(refused(vec![own.into()]), Malformed::StepNamed);
    assert_eq!(refused(vec![barrier(), after(0)]), Malformed::StepNamed);
    let locate = batch::Locate {
        subject: Subject::<TextNodeRef>::window(WindowHandle::of::<1>()),
        at: Point::Of(StepPlace(0), PointOf::ChunkEnd),
    };
    assert_eq!(
        refused(vec![barrier(), locate.into()]),
        Malformed::StepNamed
    );
    // A barrier answers no test's match.
    let when = Some(Condition {
        test: StepHolds {
            on: StepPlace(0),
            check: Check::Matched,
        },
        negated: false,
    });
    let step = batch::Read {
        subject: focus_subject(),
        set: ReadSet::new(),
    };
    let conditional = vec![barrier(), BatchStep { step, when }.into()];
    assert_eq!(refused(conditional), Malformed::StepNamed);
}

/// A condition its step's kind does not take, a comparison of points on a
/// step with no text or any condition on a step that stands alone, does not
/// decode, as it cannot be written (`docs/design/protocol.md`, change 7).
#[test]
fn a_condition_its_step_does_not_take_does_not_decode() {
    const EMPTY: &str = r#"{"common":[],"uia":[],"msaa":[],"ia2":[]}"#;
    let not_after = r#"{"test":{"NotAfter":{"point":"Start","than":"End"}},"negated":false}"#;
    let found = r#"{"test":{"Step":{"on":0,"check":"Found"}},"negated":false}"#;
    let step = |op: &str, step: &str, when: &str| {
        format!(
            r#"{{"steps":[{{"Read":{{"step":{{"subject":"Focus","set":{EMPTY}}}}}}},{{"{op}":{{"step":{step},"when":{when}}}}}]}}"#
        )
    };
    let focus = r#"{"subject":{"UiaWindow":1}}"#;
    let read = &format!(r#"{{"subject":"Focus","set":{EMPTY}}}"#);
    // The same conditions on a text step decode.
    for when in [not_after, found] {
        let text = step("Visible", focus, when);
        let decoded = serde_json::from_str::<batch::Batch>(&text);
        assert!(decoded.is_ok(), "{text}: {decoded:?}");
    }
    for (op, step_text, when) in [("Read", read, not_after), ("Read", read, found)] {
        let text = step(op, step_text, when);
        assert!(
            serde_json::from_str::<batch::Batch>(&text).is_err(),
            "{text}"
        );
    }
    // A step with no text takes a test of an earlier step alone.
    let text = step(
        "Read",
        read,
        r#"{"test":{"on":0,"check":"Found"},"negated":false}"#,
    );
    let decoded = serde_json::from_str::<batch::Batch>(&text);
    assert!(decoded.is_ok(), "{text}: {decoded:?}");
}

#[test]
fn a_batch_that_breaks_a_rule_does_not_decode() {
    let text = r#"{"steps":[]}"#;
    let error = serde_json::from_str::<batch::Batch>(text).unwrap_err();
    let why = "the number of steps is not one the request may have";
    assert_eq!(error.to_string(), why);
}

#[test]
fn a_chunk_cut_inside_a_character_does_not_decode() {
    let chunk = |offset: u32| {
        format!(
            r#"{{"unit":"Line","text":"é","start":{{"id":{{"keeper":"Root","number":1}},"window":null}},"offset":{offset},
            "languages":[],"formats":[],"first":true,"last":true,"truncated":false}}"#
        )
    };
    assert!(serde_json::from_str::<batch::ReaderChunk>(&chunk(2)).is_ok());
    let error = serde_json::from_str::<batch::ReaderChunk>(&chunk(1)).unwrap_err();
    let why = "a chunk's offset is not a character boundary of its text";
    assert_eq!(error.to_string(), why);
}

#[test]
fn a_walks_ancestors_are_parsed_with_their_set() {
    let ask = step::Ancestors::<Named> {
        subject: focus_subject(),
        until: Vec::new(),
        depth: 8,
        include_subject: false,
        set: std::marker::PhantomData,
    };
    let number = request(3);
    let done = Done::Ancestors(Ancestry {
        ancestors: vec![node_read(7, 1, name("Desktop"))],
        end: WalkEnd::Top,
        probes: Vec::new(),
    });
    let answer = result(number, StepOutcome::Done(done));
    let walked = answer_to(ask, answer).unwrap().unwrap();
    assert_eq!(walked.end, WalkEnd::Top);
    assert_eq!(
        format!("{:?}", walked.ancestors[0].window),
        format!("{:?}", window(1))
    );
    assert_eq!(
        walked.ancestors[0]
            .read
            .name()
            .map(|name| name.map(String::as_str)),
        Ok(Some("Desktop"))
    );
}

/// A text read answers at least one unit: one with none does not decode,
/// and one with a unit does (`docs/design/protocol.md`, change 16).
#[test]
fn a_text_read_of_no_unit_does_not_decode() {
    let chunk = r#"{"unit":"Line","text":"a","start":{"id":{"keeper":"Root","number":1}},"offset":0,"languages":[],"formats":[],"first":true,"last":true,"truncated":false}"#;
    let read = |chunks: &str| {
        format!(r#"{{"moved":0,"chunks":[{chunks}],"padded":null,"char_offset":null}}"#)
    };
    let decoded = serde_json::from_str::<batch::ReaderChunks>(&read(chunk));
    assert!(decoded.is_ok(), "{decoded:?}");
    assert!(serde_json::from_str::<batch::ReaderChunks>(&read("")).is_err());
}

/// A walk down the tree parses only when each parent comes earlier in the
/// list under the same start, and the starts do not go back
/// (`docs/design/protocol.md`, change 16).
#[test]
fn a_walk_down_parses_only_with_each_parent_earlier_under_its_start() {
    let walk = || step::Descendants::<Named> {
        subject: focus_subject(),
        walk: batch::Walk {
            depth: 2,
            view: batch::View::Raw,
            matcher: None,
            prune: None,
            descend: None,
            include_subject: false,
            limit: 10,
            nodes: 10,
            windows: batch::Windows::Raw,
        },
        set: std::marker::PhantomData,
    };
    let answer = |places: &[(Option<u32>, u32)]| {
        let nodes = (1..)
            .zip(places)
            .map(|(number, &(parent, root))| batch::Descendant {
                node: node_read(number, 1, name("Item")),
                parent,
                root,
            })
            .collect();
        let walked = batch::Descended {
            nodes,
            complete: true,
            probes: Vec::new(),
        };
        result(request(3), StepOutcome::Done(Done::Descendants(walked)))
    };
    let tree = answer_to(
        walk(),
        answer(&[(None, 0), (Some(0), 0), (None, 1), (Some(2), 1)]),
    );
    let parents: Vec<_> = tree
        .unwrap()
        .unwrap()
        .nodes
        .iter()
        .map(|branch| branch.parent.map(NodePlace::get))
        .collect();
    assert_eq!(parents, [None, Some(0), None, Some(2)]);
    for wrong in [
        [(None, 0), (Some(1), 0)],
        [(None, 0), (Some(5), 0)],
        [(Some(0), 0), (None, 0)],
        [(None, 1), (None, 0)],
    ] {
        let parsed = answer_to(walk(), answer(&wrong));
        assert!(matches!(parsed, Err(Malformed::Tree)), "{wrong:?}");
    }
    let under_another = answer(&[(None, 0), (Some(0), 1)]);
    let parsed = answer_to(walk(), under_another);
    assert!(matches!(parsed, Err(Malformed::Tree)));
}

/// A walk down that crosses into other windows is sent Core's standing
/// verdicts, as a walk up is, and one read raw is sent none
/// (`docs/design/live-focus.md`, section 13.5).
#[test]
fn a_walk_down_across_windows_is_sent_the_standing_verdicts() {
    let verdicts = || {
        vec![batch::Verdict {
            window: WindowHandle::of::<9>(),
            backend: verbatim_model::Backend::Msaa,
        }]
    };
    let walk = |windows: batch::Windows| {
        let step = step::Descendants::<Named> {
            subject: focus_subject(),
            walk: batch::Walk {
                depth: 2,
                view: batch::View::Control,
                matcher: None,
                prune: None,
                descend: None,
                include_subject: false,
                limit: 10,
                nodes: 10,
                windows,
            },
            set: std::marker::PhantomData,
        };
        let sent = step.prepare().with_verdicts(verdicts);
        let [batch::Op::Descendants(sent)] = sent.steps.as_slice() else {
            panic!("{:?}", sent.steps);
        };
        format!("{:?}", sent.walk.windows)
    };
    let crossing = batch::Windows::Cross {
        verdicts: Vec::new(),
    };
    assert_eq!(
        walk(crossing),
        "Cross { verdicts: [Verdict { window: WindowHandle(9), backend: Msaa }] }"
    );
    assert_eq!(walk(batch::Windows::Raw), "Raw");
}
