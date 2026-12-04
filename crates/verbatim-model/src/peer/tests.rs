//! Tests of the messages' encoding and parse.

mod steps;

use super::batch::{
    self, Ancestry, BatchStep, Check, Condition, Done, Following, Holds, Malformed, Point, PointOf,
    StepOutcome, StepPlace, StepRefusal, Subject, Vitals, WalkEnd,
};
use super::fixtures::{ended, id, item, minted, node_read, request, result, tell, window};
use super::plan::{Asks, OneShot, Plan, StepMiss};
use super::set::{PropertySet, property_set, props};
use super::*;
use crate::batch::Relation;
use crate::event_kind::EventKind;
use crate::property::{PropertyAnswer, PropertyId, PropertyValue, PropertyValues};
use crate::request::FollowGroup;

property_set! {
    /// What the tests read.
    struct Named, NamedFields { name: props::Name }
}

fn name(text: &str) -> PropertyValues {
    PropertyValues(vec![PropertyAnswer {
        id: PropertyId::Name,
        value: Some(PropertyValue::Text(text.to_owned())),
    }])
}

fn read(number: RequestNumber) -> StepOutcome {
    StepOutcome::Done(Done::Read(node_read(number, 1, name("Save"))))
}

fn node(number: u64) -> Minted {
    minted(IdKind::Node, number, 1)
}

fn encoded(message: &impl serde::Serialize) -> String {
    serde_json::to_string(message).unwrap()
}

/// Every answer of a request, with the one result its parse gives.
fn answer_to<A: OneShot>(
    asked: A,
    number: RequestNumber,
    answer: Answer,
) -> Result<A::Answer, Malformed> {
    answer_telling(asked, number, answer, Box::new(|| panic!("a misread")))
}

/// The same, which tells `misread` of one.
fn answer_telling<A: OneShot>(
    asked: A,
    number: RequestNumber,
    answer: Answer,
    misread: Misread,
) -> Result<A::Answer, Malformed> {
    let prepared = asked.prepare(request(99));
    let Part::Final(Outcome::Result(results)) = answer.parse()?.part else {
        panic!("a result");
    };
    (prepared.parse)(number, results, misread)
}

#[test]
fn each_message_core_sends_travels_and_returns_the_same() {
    let held = HeldView {
        handled: Handled::Through(Position(std::num::NonZeroU64::MIN)),
        ids: vec![Id::mint(IdKind::Node, 7)],
    };
    let number = request(3);
    let node = id::<Node>(request(2), 0);
    let steps = step::Read::<Named>::of(&node).prepare(request(4)).steps;
    let ids = vec![(node.place(), Id::mint(IdKind::Node, 7))];
    let messages = [
        ToPeer::Ask(Ask {
            number,
            due: Bound::At(Time(9)),
            held: held.clone(),
            ask: Asked::Batch(batch::Batch::new(ids, steps).unwrap()),
        }),
        ToPeer::Cancel(Cancel {
            cancelled: vec![(number, CancelReason::ForegroundStop)],
            held: held.clone(),
        }),
        ToPeer::Ack(held),
    ];
    for message in messages {
        let text = encoded(&message);
        assert_eq!(serde_json::from_str::<ToPeer>(&text).unwrap(), message);
    }
}

#[test]
fn each_outcome_and_a_tell_travel_and_return_the_same() {
    let number = request(3);
    let event = Item::Event(Box::new(tell(number, EventKind::UiaFocus, 5)));
    let answers = [
        result(number, vec![node(7)], read(number)),
        ended(number, Outcome::Refused(Refusal::Unsupported)),
        ended(number, Outcome::NotThere),
        ended(number, Outcome::NotResponding),
        ended(number, Outcome::Ended(EndReason::ProcessExited)),
        item(number, 1, event),
    ];
    for answer in answers {
        let text = encoded(&answer);
        let back: Answer = serde_json::from_str(&text).unwrap();
        assert_eq!(back.parse().unwrap(), answer);
    }
}

#[test]
fn a_lone_step_answers_its_own_type_or_its_miss() {
    let node_7 = id::<Node>(request(1), 0);
    let number = request(3);
    let ask = || step::Read::<Named>::of(&node_7);
    let found = answer_to(ask(), number, result(number, vec![node(7)], read(number)));
    let found = found.unwrap().unwrap();
    assert_eq!(found.name().map(String::as_str), Some("Save"));
    let refused = StepOutcome::Refused(StepRefusal::Unsupported);
    let refused = answer_to(ask(), number, result(number, vec![], refused));
    assert_eq!(
        refused.unwrap().unwrap_err(),
        StepMiss::Refused(StepRefusal::Unsupported)
    );
}

#[test]
fn a_plan_keeps_every_other_answer_when_one_step_misses() {
    let mut plan = Plan::new();
    let first = plan.add(step::Read::<Named>::of(Subject::Focus).with_node());
    let parent = plan.add(step::Related::<Named> {
        subject: plan.result(&first),
        relation: Relation::Parent,
        set: std::marker::PhantomData,
    });
    let number = request(3);
    let results = Outcome::Result(batch::Results {
        ids: vec![node(7)],
        steps: vec![read(number), StepOutcome::Failed],
    });
    let mut got = answer_to(plan, number, ended(number, results)).unwrap();
    assert_eq!(got.get(parent).unwrap_err(), StepMiss::Failed);
    assert_eq!(got.get(first).unwrap().node, Some(id(number, 0)));
}

#[test]
fn a_handle_of_another_plan_names_and_reads_nothing() {
    let mut mine = Plan::new();
    let own = mine.add(step::Barrier {});
    let other = Plan::new().add(step::Barrier {});
    assert_eq!(mine.place(&own), StepPlace(0));
    assert_eq!(mine.place(&other), StepPlace(u8::MAX));
    let vitals = Vitals {
        stalled: false,
        abandoned: 0,
    };
    let number = request(3);
    let done = StepOutcome::Done(Done::Barrier(vitals));
    let answer = result(number, vec![], done);
    let (misread, misreads) = std::sync::mpsc::channel();
    let misread = Box::new(move || misread.send(()).unwrap());
    let mut got = answer_telling(mine, number, answer, misread).unwrap();
    assert_eq!(got.get(other).unwrap_err(), StepMiss::OtherPlan);
    assert_eq!(misreads.try_iter().count(), 1);
    assert_eq!(got.get(own).unwrap(), vitals);
}

#[test]
fn an_answer_that_is_not_its_requests_is_malformed() {
    let number = request(3);
    let ask = || step::Read::<Named>::of(Subject::Focus);
    let malformed = |answer| answer_to(ask(), number, answer).unwrap_err();
    // Of another kind of step.
    let other = StepOutcome::Done(Done::Follow(Following::Opened));
    assert_eq!(malformed(result(number, vec![], other)), Malformed::Kind);
    // With other properties than the set's.
    let without = node_read(number, 1, PropertyValues::default());
    let without = StepOutcome::Done(Done::Read(without));
    assert_eq!(
        malformed(result(number, vec![node(7)], without)),
        Malformed::Properties
    );
    // Naming an id the answer does not bring, one of another kind, and one
    // of another answer.
    assert_eq!(
        malformed(result(number, vec![], read(number))),
        Malformed::IdNamed
    );
    let token = vec![minted(IdKind::Token, 7, 1)];
    assert_eq!(
        malformed(result(number, token, read(number))),
        Malformed::IdNamed
    );
    assert_eq!(
        malformed(result(number, vec![node(7)], read(request(4)))),
        Malformed::IdNamed
    );
    // With another number of steps.
    let none = Outcome::Result(batch::Results {
        ids: vec![],
        steps: vec![],
    });
    assert_eq!(malformed(ended(number, none)), Malformed::StepCount);
}

#[test]
fn a_follow_names_the_request_it_opens_and_its_update_answers_at_once() {
    let node_7 = id::<Node>(request(1), 0);
    let follow = || step::Follow::of(&node_7, FollowGroup::Base, None);
    let opening = follow().prepare(request(4)).steps;
    let batch::Op::Follow(opened) = &opening[0].op else {
        panic!("a follow");
    };
    assert_eq!(opened.number, request(4));
    let number = request(5);
    let updated = StepOutcome::Done(Done::Follow(Following::Updated));
    let answer = answer_to(follow().update(), number, result(number, vec![], updated));
    assert_eq!(answer.unwrap(), Ok(()));
}

fn refused(steps: Vec<BatchStep>) -> Malformed {
    batch::Batch::new(Vec::new(), steps).unwrap_err()
}

fn ops(ops: Vec<batch::Op>) -> Vec<BatchStep> {
    let step = |op| BatchStep { op, when: None };
    ops.into_iter().map(step).collect()
}

#[test]
fn a_batch_that_breaks_a_rule_is_never_made() {
    let barrier = || batch::Op::from(step::Barrier {});
    assert_eq!(refused(Vec::new()), Malformed::StepCount);
    assert_eq!(
        refused(ops((0..17).map(|_| barrier()).collect())),
        Malformed::StepCount
    );
    let depth = batch::Ancestors {
        subject: Subject::Focus,
        until: Vec::new(),
        depth: 65,
        set: Vec::new(),
    };
    assert_eq!(refused(ops(vec![depth.into()])), Malformed::Bounds);
    let named = batch::Activate {
        subject: (&id::<Node>(request(1), 0)).into(),
    };
    assert_eq!(refused(ops(vec![named.into()])), Malformed::IdNamed);
    // A step's own answer, and one that gives no nodes.
    let after = |of| {
        batch::Op::from(batch::Activate {
            subject: Subject::Result(StepPlace(of)),
        })
    };
    assert_eq!(refused(ops(vec![after(0)])), Malformed::StepNamed);
    assert_eq!(
        refused(ops(vec![barrier(), after(0)])),
        Malformed::StepNamed
    );
    let locate = batch::Locate {
        subject: Subject::Focus,
        at: Point::Of(StepPlace(0), PointOf::ChunkEnd),
    };
    assert_eq!(
        refused(ops(vec![barrier(), locate.into()])),
        Malformed::StepNamed
    );
    let mut conditional = ops(vec![barrier(), barrier()]);
    conditional[1].when = Some(Condition {
        test: Holds::Step {
            on: StepPlace(0),
            check: Check::Matched,
        },
        negated: false,
    });
    assert_eq!(refused(conditional), Malformed::StepNamed);
}

#[test]
fn a_batch_that_breaks_a_rule_does_not_decode() {
    let text = r#"{"ids":[],"steps":[]}"#;
    assert!(serde_json::from_str::<batch::Batch>(text).is_err());
}

#[test]
fn a_chunk_cut_inside_a_character_does_not_decode() {
    let chunk = |offset: u32| {
        format!(
            r#"{{"unit":"Line","text":"é","start":{{"of":1,"at":0}},"offset":{offset},
            "languages":[],"formats":[],"first":true,"last":true,"truncated":false}}"#
        )
    };
    assert!(serde_json::from_str::<batch::Chunk>(&chunk(2)).is_ok());
    assert!(serde_json::from_str::<batch::Chunk>(&chunk(1)).is_err());
}

#[test]
fn a_walks_ancestors_are_parsed_with_their_set() {
    let ask = step::Ancestors::<Named> {
        subject: Subject::Focus,
        until: Vec::new(),
        depth: 8,
        set: std::marker::PhantomData,
    };
    let number = request(3);
    let done = Done::Ancestors(Ancestry {
        ancestors: vec![node_read(number, 1, name("Desktop"))],
        end: WalkEnd::Top,
    });
    let answer = result(number, vec![node(7)], StepOutcome::Done(done));
    let line = answer_to(ask, number, answer).unwrap().unwrap();
    assert_eq!(line.end, WalkEnd::Top);
    assert_eq!(line.ancestors[0].window, window(1));
    assert_eq!(
        line.ancestors[0].read.name().map(String::as_str),
        Some("Desktop")
    );
}

#[test]
fn a_set_answered_twice_for_one_property_is_refused() {
    let mut values = name("Save");
    values.0.extend(name("Open").0);
    assert!(Named::parse(values).is_err());
    let built = Named::new(NamedFields { name: None });
    assert_eq!(built.name(), None);
}

/// Every order in which a reader coalesces or sends five messages, and Core
/// steps, drops as late or refuses each it was sent: both ends count the
/// same position, and a message coalesced away has none.
#[test]
fn both_ends_count_the_same_positions_whatever_becomes_of_each_message() {
    let on_the_pipe = [Fate::Stepped, Fate::Late, Fate::Refused];
    let choices = on_the_pipe.len() + 1;
    for seed in 0..choices.pow(5) {
        let mut reader = Counted::default();
        let mut core = Counted::default();
        let mut sent = 0;
        for place in 0..5 {
            match on_the_pipe.get(seed / choices.pow(place) % choices) {
                Some(fate) => {
                    reader.count(Fate::Sent);
                    core.count(*fate);
                    sent += 1;
                }
                None => reader.count(Fate::Coalesced),
            }
        }
        assert_eq!(reader.through(), core.through(), "seed {seed}");
        assert_eq!(reader.beyond(Handled::NoneYet), sent, "seed {seed}");
    }
}

#[test]
fn a_reader_releases_only_what_core_had_stepped_and_names_nowhere() {
    let position = |at: u64| Position(std::num::NonZeroU64::new(at).unwrap());
    let named = Id::mint(IdKind::Node, 1);
    let left_out = Id::mint(IdKind::Node, 2);
    let mut view = HeldView {
        handled: Handled::Through(position(2)),
        ids: vec![named],
    };
    assert!(view.keeps(named, position(1)));
    assert!(!view.keeps(left_out, position(2)));
    assert!(view.keeps(left_out, position(3)));
    view.handled = Handled::NoneYet;
    assert!(view.keeps(left_out, position(1)));
}
