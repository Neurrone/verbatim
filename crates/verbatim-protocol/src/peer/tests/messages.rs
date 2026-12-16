//! Each message between Core and a reader travels and returns the same, and is
//! counted at the same position at both ends.

use std::collections::BTreeSet;

use verbatim_model::WindowHandle;
use verbatim_model::objects::{FollowGroup, Probe, ProviderAnswer};

use super::identity::msaa;
use super::{Named, answer_to, encoded, name, read};
use crate::peer::batch::{
    self, Ancestry, Done, Redirect, StepOutcome, Subject, SubjectSeal, WalkEnd,
};
use crate::peer::fixtures::{
    ended, focus_subject, node, node_read, request, result, sent, tell, window,
};
use crate::peer::*;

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
            pid: verbatim_model::Pid::of::<7>(),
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
/// walk's end at an MSAA window and its probes are parsed into its answer.
#[test]
fn the_focus_jobs_plans_and_a_walks_probes_travel_and_return_the_same() {
    let verdicts = || {
        vec![batch::Verdict {
            window: WindowHandle::of::<9>(),
            backend: verbatim_model::Backend::Msaa,
        }]
    };
    let known = || vec![batch::Known::Node(node(8, 1))];
    let completion = plan::completion::<Named, Named>(WindowHandle::of::<5>(), known(), 6)
        .with_verdicts(verdicts);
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
        window: WindowHandle::of::<9>(),
        thread: verbatim_model::ThreadId::new(2).unwrap(),
        answer: ProviderAnswer::NoProvider,
        began_us: 4,
    };
    let walked = Ancestry {
        ancestors: vec![node_read(7, 1, name("Notepad"))],
        end: WalkEnd::Msaa(WindowHandle::of::<5>()),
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
    let walked = answer_to(ask, back).unwrap().unwrap();
    assert_eq!(walked.end, WalkEnd::Msaa(WindowHandle::of::<5>()));
    assert_eq!(walked.probes, [probe]);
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
