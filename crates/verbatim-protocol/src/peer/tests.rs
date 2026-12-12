//! Tests of the messages' encoding and parse.

mod steps;
mod typed;

use super::batch::{
    self, Ancestry, BatchStep, Check, Condition, Done, Malformed, Point, PointOf, ReadSet,
    Redirect, StepHolds, StepOutcome, StepPlace, StepRefusal, Subject, SubjectSeal, WalkEnd,
};
use super::fixtures::{
    ended, focus_subject, msaa_node, node, node_read, request, result, sent, tell, window,
};
use super::plan::{Asks, Plan};
use super::set::{PropertySet, property_set, props};
use super::step::NodePlace;
use super::*;
use std::collections::BTreeSet;
use verbatim_model::steps::Relation;

use verbatim_model::objects::{
    ElementKey, FollowGroup, HeldIds, MsaaIds, Probe, ProviderAnswer, RuntimeId,
};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Pid, WindowHandle};

property_set! {
    /// What the tests read.
    struct Named, NamedFields { name: props::Name }
}

fn name(text: &str) -> PropertyReads {
    PropertyReads(vec![PropertyRead {
        id: PropertyId::Name,
        value: Ok(Some(PropertyValue::Text(text.to_owned()))),
    }])
}

/// A step's failure, as a reader answers one whose call timed out.
const FAILED: Failure = Failure::Call(AppFailure::TimedOut);

fn read() -> StepOutcome {
    StepOutcome::Done(Done::Read(node_read(7, 1, name("Save"))))
}

fn encoded(message: &impl serde::Serialize) -> String {
    serde_json::to_string(message).unwrap()
}

/// A request's answer, as its parse gives it.
fn answer_to<A: Asks>(
    asked: A,
    answer: Answer<batch::Results>,
) -> Result<Result<A::Answer, A::Failure>, Malformed> {
    answer_telling(asked, answer, Box::new(|| panic!("a misread")))
}

/// The same, which tells `misread` of one.
fn answer_telling<A: Asks>(
    asked: A,
    answer: Answer<batch::Results>,
    misread: Misread,
) -> Result<Result<A::Answer, A::Failure>, Malformed> {
    let prepared = asked.prepare();
    let Outcome::Result(results) = answer.outcome else {
        panic!("a result");
    };
    (prepared.parse)(results, misread)
}

/// Each message Core writes, to the listener and to an outpost in each of
/// its states, travels and returns the same (`docs/design/protocol.md`,
/// change 3).
#[test]
fn each_message_core_sends_travels_and_returns_the_same() {
    let held = HeldView {
        handled: Handled::Through(Position(std::num::NonZeroU64::MIN)),
        ids: BTreeSet::from([Id::mint(Keeper::Root, 7)]),
    };
    let number = request(3);
    let node = node(7, 1);
    let steps = || step::Read::<Named>::of(&node).prepare().steps;
    let ask = |ask| Ask {
        number,
        deadline: Some(Time(9)),
        held: held.clone(),
        ask,
    };
    let asked = |ask| Ask {
        number,
        deadline: Some(Time(9)),
        held: held.clone(),
        ask,
    };
    let cancel = || Cancel {
        cancelled: vec![(number, CancelReason::ForegroundStop)],
        held: held.clone(),
    };
    let listener = [
        ToListener::Ask(ask(ListenerAsk::Steps(
            batch::Batch::new(steps()).unwrap().into(),
        ))),
        ToListener::Ask(ask(ListenerAsk::Ping)),
        ToListener::Ask(ask(ListenerAsk::Barrier)),
        ToListener::Cancel(cancel()),
        ToListener::HeldView(held.clone()),
        ToListener::Exited(ProcessRun {
            pid: verbatim_model::Pid(7),
            created: 9,
        }),
    ];
    for message in listener {
        let text = encoded(&message);
        let back: ToListener = serde_json::from_str(&text).unwrap();
        assert_eq!(encoded(&back), text);
    }
    let assigned = [
        ToAssignedOutpost::Ask(asked(OutpostAsk::Steps(
            batch::Batch::new(steps()).unwrap(),
        ))),
        ToAssignedOutpost::Ask(asked(OutpostAsk::Follow(Follow::of(
            &sent::<UiaNodeRef>(7, 1),
            FollowGroup::Base,
        )))),
        ToAssignedOutpost::Ask(asked(OutpostAsk::Ping)),
        ToAssignedOutpost::Ask(asked(OutpostAsk::Barrier)),
        ToAssignedOutpost::Cancel(cancel()),
        ToAssignedOutpost::HeldView(held.clone()),
    ];
    for message in assigned {
        let text = encoded(&message);
        let back: ToAssignedOutpost = serde_json::from_str(&text).unwrap();
        assert_eq!(encoded(&back), text);
    }
    let unassigned = [
        ToUnassignedOutpost::Assign(Assignment {
            program: fixtures::RUN,
        }),
        ToUnassignedOutpost::Ping {
            number,
            deadline: None,
            handled: held.handled,
        },
        ToUnassignedOutpost::Handled(held.handled),
    ];
    for message in unassigned {
        let text = encoded(&message);
        let back: ToUnassignedOutpost = serde_json::from_str(&text).unwrap();
        assert_eq!(encoded(&back), text);
    }
}

/// A worker job's figures decode once, at Core's boundary: one whose end
/// passes the clock's last value is refused, a reader's defect; and an
/// answer's account is about 71 bytes, as the design gives it
/// (`docs/design/logging-latency.md`, section 5).
#[test]
fn a_worker_jobs_figures_decode_only_within_the_clock() {
    let worked = fixtures::worked(1_733_560_000_123_456, 7_778, 36);
    let spent = Spent::Worker(worked);
    let text = encoded(&spent);
    assert_eq!(
        text,
        r#"{"Worker":{"began":1733560000123456,"took_us":7778,"calls":36}}"#
    );
    assert_eq!(format!(r#""spent":{text}"#).len(), 71);
    assert_eq!(serde_json::from_str::<Spent>(&text).unwrap(), spent);
    let overflows = format!(r#"{{"began":{},"took_us":2,"calls":0}}"#, u64::MAX - 1);
    let refused = serde_json::from_str::<Worked>(&overflows).unwrap_err();
    assert!(
        refused.to_string().contains("clock's last value"),
        "{refused}"
    );
    assert_eq!(encoded(&Spent::NoWorker), r#""NoWorker""#);
}

/// A message an outpost's state cannot take does not decode in it: a
/// request or a held view before its program, a second program, and a
/// barrier while it has none (`docs/design/protocol.md`, change 3).
#[test]
fn a_message_an_outposts_state_cannot_take_does_not_decode() {
    let held = HeldView {
        handled: Handled::NoneYet,
        ids: BTreeSet::new(),
    };
    let asked = |ask| {
        encoded(&ToAssignedOutpost::Ask(Ask {
            number: request(3),
            deadline: None,
            held: held.clone(),
            ask,
        }))
    };
    let before = [
        asked(OutpostAsk::Steps(
            batch::Batch::new(
                step::Read::<Named>::of(focus_subject::<NodeRef>())
                    .prepare()
                    .steps,
            )
            .unwrap(),
        )),
        asked(OutpostAsk::Barrier),
        asked(OutpostAsk::Ping),
        encoded(&ToAssignedOutpost::HeldView(held.clone())),
    ];
    for text in before {
        let unassigned = serde_json::from_str::<ToUnassignedOutpost>(&text);
        assert!(unassigned.is_err(), "{text}: {unassigned:?}");
        let assigned = serde_json::from_str::<ToAssignedOutpost>(&text);
        assert!(assigned.is_ok(), "{text}: {assigned:?}");
    }
    let assign = encoded(&ToUnassignedOutpost::Assign(Assignment {
        program: fixtures::RUN,
    }));
    let again = serde_json::from_str::<ToAssignedOutpost>(&assign);
    assert!(again.is_err(), "{assign}: {again:?}");
}

/// The completion of a walk the listener ended at an MSAA window, and the
/// read of an MSAA focus with its list redirect and no walk, travel with
/// the verdicts they are given as they are sent and return the same; a
/// walk's end at an MSAA window and its probes are parsed into its line.
#[test]
fn the_focus_jobs_plans_and_a_walks_probes_travel_and_return_the_same() {
    let verdicts = || {
        vec![batch::Verdict {
            window: WindowHandle(9),
            backend: verbatim_model::Backend::Msaa,
        }]
    };
    let known = || vec![batch::Known::Node(node(8, 1))];
    let completion =
        plan::completion::<Named, Named>(WindowHandle(5), known(), 6).with_verdicts(verdicts);
    let object = plan::of_msaa_event::<Named>(msaa(0), Redirect::ListChild).with_verdicts(verdicts);
    // The set each reads, the node the walk ends at, and the walk's last
    // part: its depth, whether it includes its subject, and the verdicts.
    let set = r#""set":{"common":["Name"],"uia":["RuntimeId"],"msaa":["MsaaAddress"],"ia2":[]}"#;
    let until = r#""until":[{"Node":{"Uia":{"id":{"keeper":"Root","number":8},"window":{"handle":1,"top_level":1,"root_owner":1,"process":{"Process":{"Run":{"pid":40,"created":1}}},"program":{"Owner":{"key":{"Run":{"pid":40,"created":1}},"name":"NotRead"}},"thread":1}}}}]"#;
    let walk = |include| {
        format!(
            r#""depth":6,"include_subject":{include},"verdicts":[{{"window":9,"backend":"Msaa"}}],{set}}}}}}}]}}"#
        )
    };
    let completion_text = format!(
        r#"{{"steps":[{{"Read":{{"step":{{"subject":"Focus",{set}}}}}}},{{"Ancestors":{{"step":{{"subject":{{"MsaaWindow":5}},{until},{}"#,
        walk(true)
    );
    let object_text = format!(
        r#"{{"steps":[{{"Read":{{"step":{{"subject":{{"MsaaEvent":{{"ids":{{"window":1,"object":-4,"child":0}},"redirect":"ListChild"}}}},{set}}}}}}}]}}"#
    );
    let parts = [
        (completion.steps, completion_text),
        (object.steps, object_text),
    ];
    for (steps, whole) in parts {
        let batch = batch::Batch::new(steps).unwrap();
        let text = encoded(&batch);
        assert_eq!(text, whole);
        let back: batch::Batch = serde_json::from_str(&text).unwrap();
        assert_eq!(encoded(&back), text);
    }

    let probe = Probe {
        window: WindowHandle(9),
        thread: verbatim_model::ThreadId::new(2).unwrap(),
        answer: ProviderAnswer::NoProvider,
        began_us: 4,
    };
    let walked = Ancestry {
        ancestors: vec![node_read(7, 1, name("Notepad"))],
        end: WalkEnd::Msaa(WindowHandle(5)),
        probes: vec![probe],
    };
    let answer = result(request(3), StepOutcome::Done(Done::Ancestors(walked)));
    let text = encoded(&answer);
    let back: Answer<batch::Results> = serde_json::from_str(&text).unwrap();
    assert_eq!(encoded(&back), text);
    let ask = step::Ancestors::<Named> {
        subject: focus_subject(),
        until: Vec::new(),
        depth: 8,
        include_subject: true,
        set: std::marker::PhantomData,
    };
    let line = answer_to(ask, back).unwrap().unwrap();
    assert_eq!(line.end, WalkEnd::Msaa(WindowHandle(5)));
    assert_eq!(line.probes, [probe]);
}

#[test]
fn each_outcome_and_a_tell_travel_and_return_the_same() {
    let number = request(3);
    let event = || Box::new(tell(EventKind::UiaFocus, 5));
    let answers = || {
        [
            result(number, read()),
            ended(number, Outcome::Refused),
            ended(number, Outcome::NotThere),
            ended(number, Outcome::NotResponding),
            ended(number, Outcome::Ended),
        ]
    };
    for answer in answers() {
        let text = encoded(&fixtures::outpost(answer));
        let back: FromOutpost = serde_json::from_str(&text).unwrap();
        assert_eq!(encoded(&back), text);
    }
    for answer in answers() {
        let text = encoded(&fixtures::listener(answer));
        let back: FromListener = serde_json::from_str(&text).unwrap();
        assert_eq!(encoded(&back), text);
    }
    let told = [
        encoded(&FromListener::Event(event())),
        encoded(&FromListener::Process(ProcessKey::Run(fixtures::RUN))),
        encoded(&FromListener::Answer(Answer {
            number,
            outcome: Outcome::Result(ListenerResult::Idle),
            spent: Spent::NoWorker,
        })),
    ];
    for text in told {
        let back: FromListener = serde_json::from_str(&text).unwrap();
        assert_eq!(encoded(&back), text);
    }
    let text = encoded(&FromOutpost::Event {
        follow: number,
        tell: Box::new(OutpostTell::Uia(fixtures::uia(
            UiaEvent::ElementSelected,
            5,
        ))),
    });
    let back: FromOutpost = serde_json::from_str(&text).unwrap();
    assert_eq!(encoded(&back), text);
}

#[test]
fn an_answers_references_become_cores_own_and_travel_again_as_their_ids() {
    let reader = PeerGeneration(request(2));
    let mut brought = Vec::new();
    let event = FromListener::Event(Box::new(tell(EventKind::UiaFocus, 5)));
    let FromListener::Event(event) = event.parse(reader, None, &mut brought) else {
        panic!("an event");
    };
    let ListenerTell::UiaFocus(UiaFocusTell {
        element: Told::Element { token, .. },
        ..
    }) = &*event
    else {
        panic!("an element");
    };
    let [object] = brought.as_slice() else {
        panic!("{brought:?}");
    };
    let held = object.upgrade().unwrap();
    assert_eq!((held.id(), held.of()), (token.id(), reader));
    assert_eq!(
        format!("{:?}", held.window()),
        format!("{:?}", Some(&window(1)))
    );
    // Every copy shares the one record, which lives as long as any.
    drop(held);
    let copy = token.clone();
    drop(event);
    assert_eq!(object.strong_count(), 1);
    let read = step::Read::<Named>::of(Subject::<UiaNodeRef>::token(copy, SubjectSeal::fixture()));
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
    let run = |pid| ProcessRun {
        pid: Pid(pid),
        created: 1,
    };
    let outpost = Some(ProcessKey::Run(run(50)));
    for (about, process, program) in [
        (None, 40, Some(ProcessKey::Run(run(40)))),
        (None, 60, Some(ProcessKey::Run(run(60)))),
        (outpost, 60, outpost),
    ] {
        let told = UiaTell {
            process: ProcessKey::Run(run(process)),
            ..fixtures::uia(UiaEvent::ElementSelected, 5)
        };
        let mut brought = Vec::new();
        let reader = PeerGeneration(request(2));
        // The listener's event says its own; what a follow is about says
        // it for an outpost's.
        let kept: Box<dyn std::fmt::Debug> = match about {
            None => Box::new(
                FromListener::Event(Box::new(ListenerTell::Uia {
                    tell: told,
                    checked: fixtures::checked(),
                }))
                .parse(reader, about, &mut brought),
            ),
            Some(_) => Box::new(
                FromOutpost::Event {
                    follow: request(3),
                    tell: Box::new(OutpostTell::Uia(told)),
                }
                .parse(reader, about, &mut brought),
            ),
        };
        let read = fixtures::outpost(result(request(3), read()));
        let read = read.parse(reader, about, &mut brought);
        let of: Vec<_> = brought
            .iter()
            .filter_map(std::sync::Weak::upgrade)
            .collect();
        let of: Vec<_> = of.iter().map(|object| object.program()).collect();
        assert_eq!(of, [program, about], "{kept:?} {read:?}");
    }
}

/// An old focus has gone, and a selected item now has its runtime id.
#[test]
fn each_kept_element_answers_for_itself_alone() {
    let held = |number, run| {
        let mut element = sent::<TokenRef>(number, 1);
        element.names_ids(&mut |each| drop(each.hold(PeerGeneration(request(run)), None)));
        element
    };
    let (gone, selected) = (Ok(false), Ok(true));
    let kept: Kept = [(held(1, 2), gone), (held(2, 2), selected)]
        .into_iter()
        .collect();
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

fn refused(steps: Vec<batch::Op>) -> Malformed {
    batch::Batch::new(steps).unwrap_err()
}

#[test]
fn a_batch_that_breaks_a_rule_is_never_made() {
    // A step that gives no nodes and answers no test.
    let barrier = || {
        batch::Op::from(batch::TakeFocus {
            subject: Subject::<UiaNodeRef>::window(WindowHandle(1)).into(),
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
        subject: Subject::<UiaNodeRef>::window(WindowHandle(1)),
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
    assert!(serde_json::from_str::<batch::Chunk>(&chunk(2)).is_ok());
    let error = serde_json::from_str::<batch::Chunk>(&chunk(1)).unwrap_err();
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
    let line = answer_to(ask, answer).unwrap().unwrap();
    assert_eq!(line.end, WalkEnd::Top);
    assert_eq!(
        format!("{:?}", line.ancestors[0].window),
        format!("{:?}", window(1))
    );
    assert_eq!(
        line.ancestors[0]
            .read
            .name()
            .map(|name| name.map(String::as_str)),
        Ok(Some("Desktop"))
    );
}

/// An MSAA object's event, by its child id.
fn msaa(child: i32) -> MsaaIds {
    MsaaIds {
        window: WindowHandle(1),
        object: -4,
        child,
    }
}

/// The identity of an MSAA event of `ids`.
const fn msaa_identity(ids: MsaaIds) -> Identity {
    Identity::object(ids)
}

/// The identity of a node a read answers with these two answers: an MSAA
/// object's when it is held by ids, which answers no runtime id, and an
/// element's otherwise.
/// The read of `node`, named "Save", with `identity` its answers of the
/// identity's properties.
fn read_of(node: NodeRef, identity: &[PropertyRead]) -> batch::NodeRead {
    let mut read = node_read(7, 1, name("Save"));
    read.node = node;
    read.values.0.retain(|answer| answer.id == PropertyId::Name);
    read.values.0.extend_from_slice(identity);
    read
}

/// A runtime id's answer.
fn runtime(id: Option<&[i32]>) -> PropertyRead {
    PropertyRead {
        id: PropertyId::RuntimeId,
        value: Ok(id.map(|id| PropertyValue::RuntimeId(RuntimeId(id.to_vec())))),
    }
}

/// An MSAA address's answer.
fn address(held: Option<HeldIds>) -> PropertyRead {
    PropertyRead {
        id: PropertyId::MsaaAddress,
        value: Ok(held.map(PropertyValue::MsaaAddress)),
    }
}

fn identity_read(runtime_id: &[i32], held: Option<HeldIds>) -> Option<Identity> {
    let node = match held {
        Some(held) => read_of(msaa_node(7, 1), &[address(Some(held))]),
        None => read_of(node(7, 1), &[runtime(Some(runtime_id))]),
    };
    let ask = step::Read::<Named>::of(focus_subject::<NodeRef>()).with_node();
    let answer = result(request(3), StepOutcome::Done(Done::Read(node)));
    answer_to(ask, answer).unwrap().unwrap().identity
}

/// The identity of the last focus, read by the event's child id `child` and
/// held by `held_child`.
fn last_focus(child: i32, held_child: i32) -> Identity {
    let event = Some(msaa(child));
    identity_read(&[], Some(HeldIds { event, held_child })).unwrap()
}

#[test]
fn msaa_objects_are_the_same_only_by_equal_ids() {
    let of = |child| msaa_identity(msaa(child));
    assert!(!of(1).is(&of(2)));
    assert!(of(1).is(&of(1)));
}

/// A list gives a deleted item's child id to the next item.
#[test]
fn an_msaa_focus_repeats_only_one_held_by_no_child() {
    let event = msaa_identity(msaa(3));
    assert!(event.repeats(&last_focus(3, 0)));
    assert!(!event.repeats(&last_focus(3, 3)));
    assert!(!event.repeats(&last_focus(2, 0)));
    assert!(!event.repeats(&event), "a last focus that was never read");
}

#[test]
fn an_element_with_no_runtime_id_has_no_identity() {
    assert!(ElementKey::of(RuntimeId(Vec::new())).is_none());
    assert!(identity_read(&[], None).is_none());
}

#[test]
fn a_tell_of_an_element_with_an_empty_runtime_id_is_malformed() {
    let told = Told::Followed {
        runtime_id: ElementKey::of(RuntimeId(vec![42, 1])).unwrap(),
    };
    let text = serde_json::to_string(&told).unwrap();
    assert_eq!(text, r#"{"Followed":{"runtime_id":[42,1]}}"#);
    let empty = text.replace("[42,1]", "[]");
    let read = serde_json::from_str::<Told>(&empty).unwrap_err();
    assert!(
        read.to_string()
            .starts_with("an empty runtime id is no element's key"),
        "{read}"
    );
}

#[test]
fn a_node_read_has_the_identity_of_its_objects_events() {
    let event = msaa_identity(msaa(3));
    assert!(last_focus(3, 3).is(&event));
    let element = Told::Followed {
        runtime_id: ElementKey::of(RuntimeId(vec![42, 1])).unwrap(),
    }
    .identity();
    let read = identity_read(&[42, 1], None).unwrap();
    assert!(read.is(&element));
    assert!(!read.is(&event));
}

/// A node's identity is read from the property of its reference's API
/// alone: an element's runtime id, an MSAA object's address, and neither of
/// a plain window's. The other's is not asked, so an answer of it, or a
/// missing answer of its own, is malformed.
#[test]
fn a_node_reads_its_identity_by_its_references_api() {
    let ask = || step::Read::<Named>::of(focus_subject::<NodeRef>()).with_node();
    let parsed = |node: NodeRef, identity: &[PropertyRead]| {
        let answer = result(
            request(3),
            StepOutcome::Done(Done::Read(read_of(node, identity))),
        );
        answer_to(ask(), answer).map(|found| found.unwrap().identity)
    };
    let held = Some(HeldIds {
        event: Some(msaa(3)),
        held_child: 0,
    });
    let plain = || NodeRef::Window(sent(7, 1));
    let ia2 = || NodeRef::Msaa(MsaaNodeRef::Ia2(sent(7, 1)));
    let element = parsed(node(7, 1), &[runtime(Some(&[42, 1]))]);
    assert!(element.unwrap().unwrap().msaa_ids().is_none());
    let object = parsed(msaa_node(7, 1), &[address(held)]).unwrap().unwrap();
    assert_eq!(object.msaa_ids(), Some(msaa(3)));
    let object = parsed(ia2(), &[address(held)]).unwrap().unwrap();
    assert_eq!(object.msaa_ids(), Some(msaa(3)));
    assert!(parsed(plain(), &[]).unwrap().is_none());
    for (node, identity) in [
        (node(7, 1), vec![runtime(Some(&[42, 1])), address(held)]),
        (node(7, 1), vec![runtime(None), address(None)]),
        (node(7, 1), vec![address(held)]),
        (node(7, 1), vec![]),
        (msaa_node(7, 1), vec![runtime(None)]),
        (msaa_node(7, 1), vec![address(None), runtime(None)]),
        (msaa_node(7, 1), vec![]),
        (plain(), vec![runtime(None)]),
        (plain(), vec![address(None)]),
    ] {
        let malformed = parsed(node.clone(), &identity).err();
        assert_eq!(
            malformed,
            Some(Malformed::Properties),
            "{node:?} {identity:?}"
        );
    }
}

/// A property of another API is never asked, and so is none to the set:
/// a plain window's read of a set that asks a UI Automation property alone
/// parses with that property none, from an answer that has no read of it.
#[test]
fn a_property_not_of_a_nodes_api_is_none_to_its_set() {
    property_set! {
        /// A set of a UI Automation property and a common one.
        struct Mixed, MixedFields { name: props::Name, id: props::AutomationId }
    }
    let ask = step::Read::<Mixed>::of(focus_subject::<NodeRef>()).with_node();
    let read = read_of(NodeRef::Window(sent(7, 1)), &[]);
    let answer = result(request(3), StepOutcome::Done(Done::Read(read)));
    let found = answer_to(ask, answer).unwrap().unwrap();
    assert_eq!(found.read.name(), Ok(Some(&"Save".to_owned())));
    assert_eq!(found.read.id(), Ok(None));
    // An answer of it from a node that was not asked is malformed.
    let ask = step::Read::<Mixed>::of(focus_subject::<NodeRef>()).with_node();
    let mut read = read_of(NodeRef::Window(sent(7, 1)), &[]);
    read.values.0.push(PropertyRead {
        id: PropertyId::AutomationId,
        value: Ok(None),
    });
    let answer = result(request(3), StepOutcome::Done(Done::Read(read)));
    assert_eq!(answer_to(ask, answer).err(), Some(Malformed::Properties));
}

/// On the wire a node is its id and window under its API's tag, so the
/// reference itself says its API, and an `IAccessible2` object is an MSAA
/// one.
#[test]
fn a_node_travels_under_its_apis_tag() {
    let wire = |node: &NodeRef| serde_json::to_string(node).unwrap();
    let id = |text: &str| {
        let at = text.find("{\"id\"").unwrap();
        text[..at].to_owned()
    };
    let ia2 = NodeRef::Msaa(MsaaNodeRef::Ia2(sent(7, 1)));
    let nodes = [
        node(7, 1),
        msaa_node(7, 1),
        ia2,
        NodeRef::Window(sent(7, 1)),
    ];
    let tags: Vec<String> = nodes.iter().map(|node| id(&wire(node))).collect();
    assert_eq!(
        tags,
        [
            r#"{"Uia":"#,
            r#"{"Msaa":{"Plain":"#,
            r#"{"Msaa":{"Ia2":"#,
            r#"{"Window":"#
        ]
    );
    for node in nodes {
        let back: NodeRef = serde_json::from_str(&wire(&node)).unwrap();
        assert_eq!(wire(&back), wire(&node));
    }
}

/// A narrower reference widens to a `NodeRef` of the same API and object:
/// an action's node is a UI Automation or MSAA one, and an MSAA node keeps
/// whether it is `IAccessible2`.
#[test]
fn a_narrower_reference_widens_to_its_own_api() {
    let wire = |node: NodeRef| serde_json::to_string(&node).unwrap();
    let ia2 = MsaaNodeRef::from(sent::<Ia2NodeRef>(7, 1));
    let plain = MsaaNodeRef::from(sent::<PlainMsaaNodeRef>(8, 1));
    assert_eq!(
        (ia2.id(), plain.id()),
        (sent::<Ia2NodeRef>(7, 1).id(), sent::<Ia2NodeRef>(8, 1).id())
    );
    let uia = || sent::<UiaNodeRef>(9, 1);
    let widened = [
        (
            NodeRef::from(ActionNodeRef::from(uia())),
            NodeRef::from(uia()),
        ),
        (
            NodeRef::from(ActionNodeRef::from(ia2.clone())),
            NodeRef::from(ia2),
        ),
        (
            NodeRef::from(ActionNodeRef::from(plain.clone())),
            NodeRef::from(plain),
        ),
        (
            NodeRef::from(sent::<WindowNodeRef>(6, 1)),
            NodeRef::Window(sent(6, 1)),
        ),
    ];
    for (from, is) in widened {
        assert_eq!(wire(from), wire(is));
    }
}

/// A reader answers its node's identity property, with an identity's
/// value or none.
#[test]
fn a_node_read_without_its_identity_is_malformed() {
    let ask = || step::Read::<Named>::of(focus_subject::<NodeRef>()).with_node();
    let malformed = |node| {
        let answer = result(request(3), StepOutcome::Done(Done::Read(node)));
        answer_to(ask(), answer).unwrap_err()
    };
    let wrong = |id| PropertyRead {
        id,
        value: Ok(Some(PropertyValue::Flag(true))),
    };
    for (node, id) in [
        (node(7, 1), PropertyId::RuntimeId),
        (msaa_node(7, 1), PropertyId::MsaaAddress),
    ] {
        assert_eq!(malformed(read_of(node.clone(), &[])), Malformed::Properties);
        assert_eq!(
            malformed(read_of(node, &[wrong(id)])),
            Malformed::Properties
        );
    }
}

#[test]
fn a_set_answered_twice_for_one_property_is_refused() {
    let mut values = name("Save");
    values.0.extend(name("Open").0);
    assert_eq!(
        Named::parse(values).err(),
        Some(super::set::SetMismatch::Repeated(PropertyId::Name))
    );
    let built = Named::new(NamedFields { name: Ok(None) });
    assert_eq!(built.name(), Ok(None));
}

/// A property whose read failed keeps its failure through the set's parse,
/// so Core can tell it from none; a node whose identity reads failed has
/// no identity, as one with none.
#[test]
fn a_failed_property_read_is_kept_as_it_came() {
    let failed = PropertyReads(vec![PropertyRead {
        id: PropertyId::Name,
        value: Err(AppFailure::TimedOut),
    }]);
    let parsed = Named::parse(failed).unwrap();
    assert_eq!(parsed.name(), Err(AppFailure::TimedOut));
    let mut node = node_read(7, 1, name("Save"));
    for answer in node
        .values
        .0
        .iter_mut()
        .filter(|answer| answer.id != PropertyId::Name)
    {
        answer.value = Err(AppFailure::Unreadable);
    }
    let ask = step::Read::<Named>::of(focus_subject::<NodeRef>()).with_node();
    let answer = result(request(3), StepOutcome::Done(Done::Read(node)));
    let found = answer_to(ask, answer).unwrap().unwrap();
    assert!(found.identity.is_none());
}

/// Both ends give each message on the pipe the same position, the reader as
/// it sends it and Core as it steps it, and `beyond` counts the messages
/// after a handled one.
#[test]
fn both_ends_count_each_message_at_the_same_position() {
    let mut reader = Counted::default();
    let mut core = Counted::default();
    for _ in 0..5 {
        assert_eq!(reader.count(), core.count());
    }
    assert_eq!(reader.through(), core.through());
    assert_eq!(reader.beyond(Handled::NoneYet), 5);
    let second = Position(std::num::NonZeroU64::new(2).unwrap());
    assert_eq!(reader.beyond(Handled::Through(second)), 3);
}

/// A count gives the position it counted, the one `through` then names.
#[test]
fn a_count_gives_the_position_it_counted() {
    let mut counted = Counted::default();
    let first = Position(std::num::NonZeroU64::MIN);
    assert_eq!(counted.count(), first);
    let second = Position(std::num::NonZeroU64::new(2).unwrap());
    assert_eq!(counted.count(), second);
    assert_eq!(counted.through(), Handled::Through(second));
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

/// The proof travels as nothing, and comes back as itself.
#[test]
fn a_sealed_subject_travels_and_returns_the_same() {
    let subjects: [Subject<NodeRef>; 2] = [
        focus_subject(),
        Subject::<UiaNodeRef>::token(sent(7, 1), SubjectSeal::fixture()).into(),
    ];
    for subject in subjects {
        let sent = encoded(&subject);
        let back: Subject<NodeRef> = serde_json::from_str(&sent).unwrap();
        assert_eq!(encoded(&back), sent);
        assert_eq!(format!("{back:?}"), format!("{subject:?}"));
    }
}

/// A list of no run, and a program named by an empty name, are refused as
/// they are read, so no later code meets them (`docs/design/protocol.md`,
/// changes 4 and 19).
#[test]
fn an_empty_list_or_name_is_refused_as_it_is_read() {
    let runs: Result<NonEmpty<ProcessRun>, _> = serde_json::from_str("[]");
    assert!(runs.is_err(), "{runs:?}");
    let run = r#"[{"pid":40,"created":1}]"#;
    let runs: NonEmpty<ProcessRun> = serde_json::from_str(run).unwrap();
    assert_eq!(encoded(&runs), run);
    let name: Result<AppName, _> = serde_json::from_str(r#"{"Read":""}"#);
    assert!(name.is_err(), "{name:?}");
    let name: AppName = serde_json::from_str(r#"{"Read":"Notepad"}"#).unwrap();
    assert_eq!(name, AppName::of("notepad"));
}

/// A text read answers at least one unit: one with none does not decode,
/// and one with a unit does (`docs/design/protocol.md`, change 16).
#[test]
fn a_text_read_of_no_unit_does_not_decode() {
    let chunk = r#"{"unit":"Line","text":"a","start":{"id":{"keeper":"Root","number":1}},"offset":0,"languages":[],"formats":[],"first":true,"last":true,"truncated":false}"#;
    let read = |chunks: &str| {
        format!(r#"{{"moved":0,"chunks":[{chunks}],"padded":null,"char_offset":null}}"#)
    };
    let decoded = serde_json::from_str::<batch::Chunks>(&read(chunk));
    assert!(decoded.is_ok(), "{decoded:?}");
    assert!(serde_json::from_str::<batch::Chunks>(&read("")).is_err());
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

/// An unread console host is never the same process as another, not even
/// as another unread one: the one rule both the model and win32 use.
#[test]
fn an_unread_console_host_is_no_process_the_same_as_another() {
    use verbatim_model::window::{Same, ServingProcess};
    let process = |pid| ServingProcess::Process(verbatim_model::Pid(pid));
    assert_eq!(process(4).same_process(process(4)), Same::Yes);
    assert_eq!(process(4).same_process(process(8)), Same::No);
    for (one, other) in [
        (ServingProcess::UnreadConsole, ServingProcess::UnreadConsole),
        (ServingProcess::UnreadConsole, process(4)),
        (process(4), ServingProcess::UnreadConsole),
    ] {
        assert_eq!(one.same_process(other), Same::Unknown);
    }
}

/// A walk down that crosses into other windows is sent Core's standing
/// verdicts, as a walk up is, and one read raw is sent none
/// (`docs/design/live-focus.md`, section 13.5).
#[test]
fn a_walk_down_across_windows_is_sent_the_standing_verdicts() {
    let verdicts = || {
        vec![batch::Verdict {
            window: WindowHandle(9),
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
