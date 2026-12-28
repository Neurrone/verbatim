//! Each message between Core and a reader travels and returns the same, and is
//! counted at the same position at both ends.

use std::collections::BTreeSet;

use verbatim_model::WindowHandle;
use verbatim_model::objects::FollowGroup;
use verbatim_rule_types::{RulesGeneration, RulesInUse};

use super::identity::msaa;
use super::{Named, encoded, read};
use crate::peer::batch::{self, Redirect, Subject, SubjectSeal};
use crate::peer::fixtures::{ended, focus_subject, node, request, result, sent, tell, window};
use crate::peer::*;

/// Each message Core writes, to the listener and to an outpost in each of
/// its states, travels and returns the same.
#[test]
fn each_message_core_sends_travels_and_returns_the_same() {
    let held = HeldView {
        handled: Handled::Through(Position(std::num::NonZeroU64::MIN)),
        ids: BTreeSet::from([Id::mint(Keeper::Root, 7)]),
    };
    let number = request(3);
    let node = node(7, 1);
    let steps = || {
        let read = step::Read::<Named>::of(&node).prepare();
        read.into_batch().0.unwrap()
    };
    let ask = |ask| Ask {
        number,
        deadline: Some(Time(9)),
        held: held.clone(),
        ask,
        trace: fixtures::TRACE,
    };
    let asked = |ask| Ask {
        number,
        deadline: Some(Time(9)),
        held: held.clone(),
        ask,
        trace: fixtures::TRACE,
    };
    let cancel = || Cancel {
        cancelled: vec![(number, CancelReason::ForegroundStop)],
        held: held.clone(),
    };
    let listener = [
        ToListener::Ask(ask(ListenerAsk::Steps(Addressed::fixture(steps()).into()))),
        ToListener::Ask(ask(ListenerAsk::Ping)),
        ToListener::Ask(ask(ListenerAsk::Barrier)),
        ToListener::Cancel(cancel()),
        ToListener::HeldView(held.clone()),
        ToListener::Rules(fixtures::rules()),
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
        ToAssignedOutpost::Ask(asked(OutpostAsk::Steps(Addressed::fixture(steps())))),
        ToAssignedOutpost::Ask(asked(OutpostAsk::Follow(Addressed::fixture(
            Follow::fixture(&sent::<UiaNode>(7, 1), FollowGroup::Base),
        )))),
        ToAssignedOutpost::Ask(asked(OutpostAsk::Ping)),
        ToAssignedOutpost::Ask(asked(OutpostAsk::Barrier)),
        ToAssignedOutpost::Cancel(cancel()),
        ToAssignedOutpost::HeldView(held.clone()),
        ToAssignedOutpost::Rules((*fixtures::held_rules()).clone()),
    ];
    for message in assigned {
        let text = encoded(&message);
        let back: ToAssignedOutpost = serde_json::from_str(&text).unwrap();
        assert_eq!(encoded(&back), text);
    }
    let unassigned = [
        ToUnassignedOutpost::Assign(Assignment {
            program: fixtures::RUN,
            rules: fixtures::window_rules(),
        }),
        ToUnassignedOutpost::Ping {
            number,
            deadline: None,
            handled: held.handled,
            trace: fixtures::TRACE,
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
/// (ADR 0011, "Logging and latency").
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
/// barrier while it has none.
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
            trace: fixtures::TRACE,
        }))
    };
    let before = [
        asked(OutpostAsk::Steps(Addressed::fixture(
            step::Read::<Named>::of(focus_subject::<NodeRef>())
                .prepare()
                .into_batch()
                .0
                .unwrap(),
        ))),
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
        rules: fixtures::window_rules(),
    }));
    let again = serde_json::from_str::<ToAssignedOutpost>(&assign);
    assert!(again.is_err(), "{assign}: {again:?}");
}

/// The completion of a walk the listener ended at an MSAA window, and the
/// read of an MSAA focus with its list redirect and no walk, travel with
/// the verdicts they are given as they are sent and return the same.
#[test]
fn the_focus_jobs_plans_travel_and_return_the_same() {
    let verdicts = || {
        vec![batch::Verdict {
            window: WindowHandle::of::<9>(),
            backend: verbatim_model::Backend::Msaa,
        }]
    };
    let stop = || walk::WalkStop {
        before: vec![batch::Known::Node(node(8, 1))],
        at: None,
        most: Some(walk::Steps::of::<6>()),
    };
    let completion =
        plan::completion::<Named, Named>(WindowHandle::of::<5>(), stop()).with_verdicts(verdicts);
    let object = plan::of_msaa_event::<Named>(msaa(0), Redirect::ListChild).with_verdicts(verdicts);
    // The set each reads and the node the walk ends at.
    let set =
        r#"{"common":["Name"],"uia":["RuntimeId"],"msaa":["MsaaAddress"],"ia2":["Ia2UniqueId"]}"#;
    let before = r#"[{"Node":{"Uia":{"id":{"keeper":"Root","number":8},"window":{"handle":1,"top_level":1,"root_owner":1,"process":{"Process":{"Run":{"pid":40,"created":1}}},"program":{"Owner":{"key":{"Run":{"pid":40,"created":1}},"name":"NotRead"}},"thread":1}}}}]"#;
    let completion_text = format!(
        r#"{{"steps":[{{"Read":{{"step":{{"subject":"Focus","set":{set}}}}}}},{{"Ancestors":{{"step":{{"Raw":{{"start":{{"MsaaWindow":5}},"up":"Container","include_start":true,"stop":{{"before":{before},"at":null,"most":6}},"reads":{{"always":{set},"when":[]}}}}}}}}}}],"verdicts":[{{"window":9,"backend":"Msaa"}}]}}"#
    );
    let object_text = format!(
        r#"{{"steps":[{{"Read":{{"step":{{"subject":{{"MsaaEvent":{{"ids":{{"window":1,"object":-4,"child":0}},"redirect":"ListChild"}}}},"set":{set}}}}}}}],"verdicts":[]}}"#
    );
    let parts = [
        (completion.into_batch().0, completion_text),
        (object.into_batch().0, object_text),
    ];
    for (batch, whole) in parts {
        let batch = batch.unwrap();
        let text = encoded(&batch);
        assert_eq!(text, whole);
        let back: batch::Batch = serde_json::from_str(&text).unwrap();
        assert_eq!(encoded(&back), text);
    }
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
        encoded(&told(event())),
        encoded(&FromListener::Process(fixtures::program(fixtures::RUN))),
        encoded(&FromListener::RulesInUse(RulesInUse::only(
            RulesGeneration::FIRST,
        ))),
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
        tell: Box::new(ReaderOutpostTell::Uia(fixtures::uia(
            UiaEvent::ElementSelected,
            5,
        ))),
    });
    let back: FromOutpost = serde_json::from_str(&text).unwrap();
    assert_eq!(encoded(&back), text);
}

/// `tell`, judged by the first rules.
const fn told(tell: Box<ListenerTell>) -> FromListener {
    FromListener::Event {
        rules: RulesGeneration::FIRST,
        tell,
    }
}

/// The two messages an unstarted listener takes go to its pipe and back, and
/// no other of a listening one's reads as either: rules and a recording's
/// messages are alike in both stages.
#[test]
fn an_unstarted_listener_reads_its_rules_and_a_recordings_messages_alone() {
    let rules = encoded(&ToUnstartedListener::Rules(fixtures::rules()));
    let recording = encoded(&ToListener::Recording(
        crate::peer::recording::ToReader::StopRecording,
    ));
    for text in [&rules, &recording] {
        let back: ToUnstartedListener = serde_json::from_str(text).unwrap();
        assert_eq!(encoded(&back), **text);
    }
    let later = encoded(&ToListener::Rules(fixtures::rules()));
    assert_eq!(later, rules);
    let exited = encoded(&ToListener::Exited(fixtures::RUN));
    assert!(serde_json::from_str::<ToUnstartedListener>(&exited).is_err());
}

/// No message a reader writes Core reads as a frame that did not decode,
/// and such a frame reads as neither reader's message, so a `receive` line
/// tells which it holds. Each `match` gives a message of the next kind, so
/// a new kind joins this test before it compiles.
#[test]
fn no_message_reads_as_a_frame_that_did_not_decode() {
    let number = request(3);
    let refused = || ended(number, Outcome::Refused);
    let mut texts = Vec::new();
    let mut next = Some(fixtures::listener(refused()));
    while let Some(message) = next {
        texts.push(encoded(&message));
        next = match message {
            FromListener::Answer(_) => Some(told(Box::new(tell(EventKind::UiaFocus, 5)))),
            FromListener::Event { .. } => {
                Some(FromListener::Process(fixtures::program(fixtures::RUN)))
            }
            FromListener::Process(_) => Some(FromListener::RulesInUse(RulesInUse::only(
                RulesGeneration::FIRST,
            ))),
            FromListener::RulesInUse(_) => None,
        };
    }
    let mut next = Some(fixtures::outpost(refused()));
    while let Some(message) = next {
        texts.push(encoded(&message));
        next = match message {
            FromOutpost::Answer(_) => Some(FromOutpost::Event {
                follow: number,
                tell: Box::new(fixtures::followed(UiaEvent::ElementSelected, 5)),
            }),
            FromOutpost::Event { .. } => None,
        };
    }
    for text in texts {
        let read = serde_json::from_str::<UndecodedFrame>(&text);
        assert!(read.is_err(), "{text} reads as {read:?}");
    }
    let frame = UndecodedFrame {
        generation: PeerGeneration(number),
        undecoded: encoded(&fixtures::outpost(refused())),
    };
    let text = encoded(&frame);
    assert_eq!(
        serde_json::from_str::<UndecodedFrame>(&text).unwrap(),
        frame
    );
    assert!(serde_json::from_str::<FromListener>(&text).is_err());
    assert!(serde_json::from_str::<FromOutpost>(&text).is_err());
}

#[test]
fn an_answers_references_become_cores_own_and_travel_again_as_their_ids() {
    let reader = PeerGeneration(request(2));
    let mut objects = HeldObjects::of(reader);
    let ListenerTell::UiaFocus(event) = tell(EventKind::UiaFocus, 5) else {
        panic!("a focus");
    };
    let event = event.into_core(&mut objects.holding(None));
    let Told::Element { token, .. } = &event.element else {
        panic!("an element");
    };
    let only = BTreeSet::from([token.id()]);
    assert_eq!(objects.ids(), only);
    let held = token.object();
    assert_eq!((held.id(), held.of()), (token.id(), reader));
    assert_eq!(
        format!("{:?}", held.window()),
        format!("{:?}", Some(&window(1)))
    );
    // Every copy shares the one record, which lives as long as any.
    let copy = token.clone();
    drop(event);
    assert_eq!(objects.ids(), only);
    let read = step::Read::<Named>::of(Subject::<CoreRef<UiaNode>>::token(
        &copy,
        SubjectSeal::fixture(),
    ));
    drop(copy);
    assert_eq!(objects.ids(), only);
    let (batch, taken) = Addressed::to(reader, read.prepare().into_batch().0.unwrap());
    assert_eq!(taken.holds.len(), 1);
    assert_eq!(objects.ids(), only);
    drop(taken);
    assert_eq!(objects.ids(), BTreeSet::new());
    assert!(encoded(&batch).contains(r#"{"id":{"keeper":"Root","number":5},"window":null}"#));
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

/// A list of no run, and a program named by an empty name, are refused as
/// they are read, so no later code meets them.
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
