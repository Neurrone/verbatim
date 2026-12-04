//! Tests of the messages' encoding and parse.

mod steps;

use super::batch::{
    self, Ancestry, BatchStep, Check, Condition, Done, Holds, Malformed, Point, PointOf,
    StepOutcome, StepPlace, StepRefusal, Subject, Vitals, WalkEnd,
};
use super::fixtures::{ended, item, node_read, request, result, sent, tell, window};
use super::plan::{Asks, NoAnswer, OneShot, Plan};
use super::set::{PropertySet, property_set, props};
use super::*;
use crate::Pid;
use crate::batch::Relation;
use crate::event_kind::EventKind;
use crate::property::{PropertyAnswer, PropertyId, PropertyValue, PropertyValues};
use crate::request::FollowGroup;
use crate::tell::Read as Answered;
use std::collections::BTreeSet;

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

fn read() -> StepOutcome {
    StepOutcome::Done(Done::Read(node_read(7, 1, name("Save"))))
}

fn encoded(message: &impl serde::Serialize) -> String {
    serde_json::to_string(message).unwrap()
}

/// A request's answer, as its parse gives it.
fn answer_to<A: OneShot>(
    asked: A,
    answer: Answer,
) -> Result<Result<A::Answer, NoAnswer>, Malformed> {
    answer_telling(asked, answer, Box::new(|| panic!("a misread")))
}

/// The same, which tells `misread` of one.
fn answer_telling<A: OneShot>(
    asked: A,
    answer: Answer,
    misread: Misread,
) -> Result<Result<A::Answer, NoAnswer>, Malformed> {
    let prepared = asked.prepare();
    let Part::Final(Outcome::Result(results)) = answer.part else {
        panic!("a result");
    };
    (prepared.parse)(results, misread)
}

#[test]
fn each_message_core_sends_travels_and_returns_the_same() {
    let held = HeldView {
        handled: Handled::Through(Position(std::num::NonZeroU64::MIN)),
        ids: BTreeSet::from([Id::mint(Keeper::Root, 7)]),
    };
    let number = request(3);
    let node = sent::<Node>(7, 1);
    let steps = step::Read::<Named>::of(&node).prepare().steps;
    let messages = [
        ToPeer::Ask(Ask {
            number,
            due: Bound::At(Time(9)),
            held: held.clone(),
            ask: Asked::Batch(batch::Batch::new(steps).unwrap()),
        }),
        ToPeer::Cancel(Cancel {
            cancelled: vec![(number, CancelReason::ForegroundStop)],
            held: held.clone(),
        }),
        ToPeer::Ack(held),
    ];
    for message in messages {
        let text = encoded(&message);
        let back: ToPeer = serde_json::from_str(&text).unwrap();
        assert_eq!(encoded(&back), text);
    }
}

#[test]
fn each_outcome_and_a_tell_travel_and_return_the_same() {
    let number = request(3);
    let event = Item::Event(Box::new(tell(EventKind::UiaFocus, 5)));
    let answers = [
        result(number, read()),
        ended(number, Outcome::Refused(Refusal::Unsupported)),
        ended(number, Outcome::NotThere),
        ended(number, Outcome::NotResponding),
        ended(number, Outcome::Ended(EndReason::ProcessExited)),
        item(number, 1, event),
    ];
    for answer in answers {
        let text = encoded(&answer);
        let back: Answer = serde_json::from_str(&text).unwrap();
        assert_eq!(encoded(&back), text);
    }
}

#[test]
fn an_answers_references_become_cores_own_and_travel_again_as_their_ids() {
    let reader = PeerGeneration(request(2));
    let mut brought = Vec::new();
    let event = Item::Event(Box::new(tell(EventKind::UiaFocus, 5)));
    let told = item(request(3), 1, event).parse(reader, None, &mut brought);
    let Part::Item {
        item: Item::Event(event),
        ..
    } = told.part
    else {
        panic!("an event");
    };
    let Told::Element { token, .. } = &event.object else {
        panic!("an element");
    };
    let [object] = brought.as_slice() else {
        panic!("{brought:?}");
    };
    let held = object.upgrade().unwrap();
    assert_eq!((held.id(), held.of()), (token.id(), reader));
    assert_eq!(held.window(), Some(window(1)));
    // Every copy shares the one record, which lives as long as any.
    drop(held);
    let copy = token.clone();
    drop(event);
    assert_eq!(object.strong_count(), 1);
    let read = step::Read::<Named>::of(&copy);
    drop(copy);
    let mut steps = read.prepare().steps;
    let mut names = Vec::new();
    steps.names_ids(&mut |named| names.extend(named.release()));
    assert_eq!(names.len(), 1);
    assert_eq!(object.strong_count(), 1);
    drop(names);
    assert_eq!(object.strong_count(), 0);
    assert!(encoded(&steps).contains(r#"{"id":{"keeper":"Root","number":5},"window":null}"#));
}

/// An event of the listener's says whose its elements are, however the window
/// it names is served. What a request is about says it for all it brings.
#[test]
fn an_object_is_of_the_program_it_was_read_from() {
    let outpost = Role::Outpost(Pid(50)).program();
    for (about, process, program) in [
        (None, 40, Role::Outpost(Pid(40)).program()),
        (None, 60, Role::Outpost(Pid(60)).program()),
        (outpost, 60, outpost),
    ] {
        let told = Tell {
            process: Pid(process),
            ..tell(EventKind::UiaFocus, 5)
        };
        let told = item(request(3), 1, Item::Event(Box::new(told)));
        let read = result(request(3), read());
        let mut brought = Vec::new();
        let reader = PeerGeneration(request(2));
        let kept = [told, read].map(|answer| answer.parse(reader, about, &mut brought));
        let of: Vec<_> = brought
            .iter()
            .filter_map(std::sync::Weak::upgrade)
            .collect();
        let of: Vec<_> = of.iter().map(|object| object.program()).collect();
        assert_eq!(of, [program, about], "{kept:?}");
    }
    assert_eq!(Role::Listener.program(), None);
}

/// An old focus has gone, and a selected item now has its runtime id.
#[test]
fn each_kept_element_answers_for_itself_alone() {
    let held = |number, run| {
        let mut element = sent::<Token>(number, 1);
        element.names_ids(&mut |each| drop(each.hold(PeerGeneration(request(run)), None)));
        element
    };
    let (gone, selected) = (Answered::Answered(false), Answered::Answered(true));
    let kept: Kept = [(held(1, 2), gone), (held(2, 2), selected)]
        .into_iter()
        .collect();
    assert_eq!(kept.of(&held(1, 2)), Some(gone));
    assert_eq!(kept.of(&held(2, 2)), Some(selected));
    assert_eq!(kept.of(&held(1, 4)), None, "of another run");
}

#[test]
fn a_lone_step_answers_its_own_type_or_its_miss() {
    let node_7 = sent::<Node>(7, 1);
    let number = request(3);
    let ask = || step::Read::<Named>::of(&node_7);
    let found = answer_to(ask(), result(number, read()));
    let found = found.unwrap().unwrap();
    assert_eq!(found.name().map(String::as_str), Some("Save"));
    let refused = StepOutcome::Refused(StepRefusal::Unsupported);
    let refused = answer_to(ask(), result(number, refused));
    assert_eq!(refused.unwrap().unwrap_err(), NoAnswer::Unsupported);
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
        steps: vec![read(), StepOutcome::Failed],
    });
    let mut got = answer_to(plan, ended(number, results)).unwrap().unwrap();
    assert_eq!(got.get(parent).unwrap_err(), NoAnswer::Failed);
    assert_eq!(got.get(first).unwrap().node.id(), sent::<Node>(7, 1).id());
}

/// A read whose answer a later condition tests, and one that tests it, then
/// one that tests that. What the second and third answer, by each outcome:
/// `None` is a false condition, and nothing else.
#[test]
fn a_step_with_a_condition_answers_none_only_when_that_does_not_hold() {
    let skipped = || StepOutcome::Skipped;
    let failed = || StepOutcome::Failed;
    let gone = || StepOutcome::NotThere(batch::Missing::Object);
    let none = Ok(false);
    for (outcomes, second, third) in [
        ([read(), read(), read()], Ok(true), Ok(true)),
        ([read(), skipped(), skipped()], none, none),
        ([read(), read(), skipped()], Ok(true), none),
        ([read(), failed(), read()], Err(NoAnswer::Failed), Ok(true)),
        (
            [read(), failed(), skipped()],
            Err(NoAnswer::Failed),
            Err(NoAnswer::Failed),
        ),
        (
            [gone(), skipped(), skipped()],
            Err(NoAnswer::NotThere),
            Err(NoAnswer::NotThere),
        ),
        (
            [failed(), skipped(), skipped()],
            Err(NoAnswer::Failed),
            Err(NoAnswer::Failed),
        ),
    ] {
        let label = format!("{outcomes:?}");
        let mut plan = Plan::new();
        let ask = || step::Read::<Named>::of(Subject::Focus);
        let found = |on| Condition {
            test: Holds::Step {
                on,
                check: Check::Found,
            },
            negated: false,
        };
        let first = plan.add(ask());
        let holds = found(plan.place(&first));
        let then = plan.add_if(ask(), holds);
        let holds = found(plan.place(&then));
        let last = plan.add_if(ask(), holds);
        let steps = outcomes.into_iter().collect();
        let results = Outcome::Result(batch::Results { steps });
        let got = answer_to(plan, ended(request(3), results));
        let mut got = got.unwrap().unwrap();
        let mut got = |step| got.get(step).map(|read: Option<Named>| read.is_some());
        assert_eq!((got(then), got(last)), (second, third), "{label}");
    }
}

/// Only a reader that breaks the rules skips one.
#[test]
fn a_step_with_no_condition_is_never_taken_for_a_false_one() {
    let mut plan = Plan::new();
    let read = plan.add(step::Read::<Named>::of(Subject::Focus));
    let answer = result(request(3), StepOutcome::Skipped);
    let mut got = answer_to(plan, answer).unwrap().unwrap();
    assert_eq!(got.get(read).unwrap_err(), NoAnswer::NotThere);
}

#[test]
fn a_handle_of_another_plan_names_and_reads_nothing() {
    let mut mine = Plan::new();
    let own = mine.add(step::Ping {});
    let other = Plan::new().add(step::Ping {});
    assert_eq!(mine.place(&own), StepPlace(0));
    assert_eq!(mine.place(&other), StepPlace(u8::MAX));
    let vitals = Vitals {
        stalled: false,
        abandoned: 0,
    };
    let number = request(3);
    let done = StepOutcome::Done(Done::Ping(vitals));
    let answer = result(number, done);
    let (misread, misreads) = std::sync::mpsc::channel();
    let misread = Box::new(move || misread.send(()).unwrap());
    let mut got = answer_telling(mine, answer, misread).unwrap().unwrap();
    assert_eq!(got.get(other).unwrap_err(), NoAnswer::Malformed);
    assert_eq!(misreads.try_iter().count(), 1);
    assert_eq!(got.get(own).unwrap(), vitals);
}

#[test]
fn an_answer_that_is_not_its_requests_is_malformed() {
    let number = request(3);
    let ask = || step::Read::<Named>::of(Subject::Focus);
    let malformed = |answer| answer_to(ask(), answer).unwrap_err();
    // Of another kind of step.
    let other = StepOutcome::Done(Done::Follow(()));
    assert_eq!(malformed(result(number, other)), Malformed::Kind);
    // With other properties than the set's.
    let without = node_read(7, 1, PropertyValues::default());
    let without = StepOutcome::Done(Done::Read(without));
    assert_eq!(malformed(result(number, without)), Malformed::Properties);
    // With another number of steps.
    let none = Outcome::Result(batch::Results { steps: vec![] });
    assert_eq!(malformed(ended(number, none)), Malformed::StepCount);
}

#[test]
fn a_change_of_filters_is_answered_and_opens_no_follow() {
    let change = || step::ChangeFilters::new(filters());
    let changed = StepOutcome::Done(Done::Follow(()));
    let answer = answer_to(change(), result(request(5), changed));
    assert_eq!(answer.unwrap(), Ok(()));
    let batch = batch::Batch::new(change().prepare().steps).unwrap();
    assert!(batch.watch().is_none());
}

#[test]
fn a_follow_is_alone_in_its_batch() {
    let follows: [fn() -> batch::Followed; 3] = [
        || batch::Followed::Object {
            node: sent(7, 1),
            group: FollowGroup::Base,
            extra: None,
        },
        || batch::Followed::Desktop(filters()),
        || batch::Followed::Filters(filters()),
    ];
    for of in follows {
        let follow = || batch::Op::from(batch::Follow { of: of() });
        let ping = || batch::Op::from(step::Ping {});
        assert!(batch::Batch::new(ops(vec![follow()])).is_ok());
        for both in [vec![follow(), ping()], vec![ping(), follow()]] {
            assert_eq!(refused(ops(both)), Malformed::StepCount);
        }
    }
}

fn filters() -> batch::Filters {
    batch::Filters {
        kinds: Vec::new(),
        ignored: Vec::new(),
        known: Vec::new(),
    }
}

fn refused(steps: Vec<BatchStep>) -> Malformed {
    batch::Batch::new(steps).unwrap_err()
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
    let text = r#"{"steps":[]}"#;
    assert!(serde_json::from_str::<batch::Batch>(text).is_err());
}

#[test]
fn a_chunk_cut_inside_a_character_does_not_decode() {
    let chunk = |offset: u32| {
        format!(
            r#"{{"unit":"Line","text":"é","start":{{"id":{{"keeper":"Root","number":1}},"window":null}},"offset":{offset},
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
        ancestors: vec![node_read(7, 1, name("Desktop"))],
        end: WalkEnd::Top,
    });
    let answer = result(number, StepOutcome::Done(done));
    let line = answer_to(ask, answer).unwrap().unwrap();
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
    let named = Id::mint(Keeper::Root, 1);
    let left_out = Id::mint(Keeper::Root, 2);
    let mut view = HeldView {
        handled: Handled::Through(position(2)),
        ids: BTreeSet::from([named]),
    };
    assert!(view.keeps(named, position(1)));
    assert!(!view.keeps(left_out, position(2)));
    assert!(view.keeps(left_out, position(3)));
    view.handled = Handled::NoneYet;
    assert!(view.keeps(left_out, position(1)));
}
