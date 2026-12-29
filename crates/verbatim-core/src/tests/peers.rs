//! The peers' links: their starts, their ends, and how Core judges that
//! each lives.

mod exits;
mod registration;

use std::time::Duration;

use verbatim_model::objects::FollowGroup;
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::{
    MOST_ABANDONED, Malformed, Missing, Results, StepOutcome, Subject,
};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::step::Found;
use verbatim_protocol::peer::{FromListener, Id, Keeper, Outcome, ProcessKey, fixtures, step};

use super::effects::{Reply, at, just_under, plan};
use super::inputs::{activated, ask, says, vitals};
use super::requests::watch_node;
use super::rig::Did;
use super::rig::Rig;
use super::{APP, OTHER};
use crate::machinery::reducer::{PROBED_FOR, SILENT_FOR};
use crate::machinery::tickets::{Wake, after};
use crate::probe::{self, Nothing};
use crate::{Decision, Input, Peer};

#[test]
fn what_waited_for_a_starting_peer_is_sent_in_the_order_it_was_asked() {
    let mut rig = Rig::new();
    rig.knows(APP);
    assert_eq!(
        rig.does(|cx| {
            cx.call(&at(APP, 1), plan().0, probe::answered)
                .keep(|core, call| core.features.probe.keep_call(Some(call)));
            cx.call(&at(APP, 1), plan().0, probe::answered)
                .keep(|core, call| core.features.probe.keep_read(call));
        }),
        ["open 40", "launch Outpost"]
    );
    assert_eq!(
        rig.ready(APP),
        ["assign 40", "ask 40 Activate", "ask 40 Activate"]
    );
    let to = rig.generation(APP);
    let sent = rig.asked.iter().filter(|(peer, _)| *peer == to);
    let sent: Vec<_> = sent.map(|(_, number)| *number).collect();
    assert!(
        matches!(sent[..], [first, second] if first < second),
        "{sent:?}"
    );
}

#[test]
fn an_answer_from_a_peer_the_request_did_not_go_to_is_dropped() {
    let mut rig = Rig::with(&[APP, OTHER]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let number = rig.last(APP);
    rig.late().answers(OTHER, number, activated()).nothing();
    assert_eq!(rig.decided(), ["late request 1 of 40.1"]);
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
}

/// A request waits for its reader to start; at the start deadline the reader
/// is given up, which answers it, and the request is never sent.
#[test]
fn a_request_waiting_for_its_reader_is_answered_at_the_readers_start_deadline() {
    let mut rig = Rig::new();
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    rig.probe(|cx| ask(cx, APP, 1)).nothing();
    let given_up = [
        "say ReaderEnded",
        "launch Listener",
        "open 40",
        "launch Outpost",
    ];
    assert_eq!(rig.pass(verbatim_model::HANDLING_DEADLINE), given_up);
    assert_eq!(rig.ready(APP), ["assign 40"]);
    assert_eq!(rig.decided(), ["ended Listener.1", "ended 40.1"]);
}

/// A peer that fails is run again at once, then after a wait that doubles.
#[test]
fn a_peer_that_fails_before_its_ready_ends_what_waited_and_is_run_again() {
    let mut rig = Rig::new();
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    rig.probe(|cx| ask(cx, APP, 1)).nothing();
    let fail = |rig: &mut Rig| rig.launch_failed(rig.generation(APP));
    assert_eq!(fail(&mut rig), ["say ReaderEnded"]);
    let again = ["open 40", "launch Outpost"];
    assert_eq!(rig.pass(Duration::ZERO), again);
    for wait in [1, 2] {
        fail(&mut rig).nothing();
        rig.pass(just_under(Duration::from_secs(wait))).nothing();
        assert_eq!(rig.pass(Duration::from_micros(1)), again);
    }
    assert_eq!(rig.decided(), ["ended 40.1", "ended 40.2", "ended 40.3"]);
}

#[test]
fn a_peer_served_twice_is_run_once_and_answers_both_who_asked() {
    let mut rig = Rig::new();
    rig.knows(APP);
    // The first asks for the outpost, which the second waits for too.
    let serve: &[&str] = &["open 40", "launch Outpost"];
    for asked in [serve, &[]] {
        assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), asked);
    }
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Activate"]);
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "ask 40 Activate"]
    );
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
}

#[test]
fn a_peer_served_while_its_replacement_waits_is_run_once_the_wait_ends() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    // The second failure's replacement waits a second.
    rig.launch_failed(rig.generation(APP)).nothing();
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["say ReaderEnded"]);
    rig.pass(just_under(Duration::from_secs(1))).nothing();
    assert_eq!(
        rig.pass(Duration::from_micros(1)),
        ["open 40", "launch Outpost"]
    );
    assert_eq!(
        rig.decided(),
        [
            "ended 40.1",
            "exited 40.1 Deliberate(PipeClosed)",
            "ended 40.2"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// The wait stops doubling at 30 seconds, and a minute's run starts the
/// count again.
#[test]
fn a_peer_run_again_waits_at_most_30_seconds_and_a_minute_up_starts_the_count_again() {
    let mut rig = Rig::listening_with(&[APP, OTHER]);
    let fail = |rig: &mut Rig, wait| {
        let outpost = rig.generation(APP);
        assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
        rig.pass(just_under(Duration::from_secs(wait))).nothing();
        assert_eq!(
            rig.reducer.serving(APP.peer()),
            None,
            "waiting {wait} seconds"
        );
        assert_eq!(
            rig.pass(Duration::from_micros(1)),
            ["open 40", "launch Outpost"]
        );
        assert_eq!(rig.ready(APP), ["assign 40"]);
    };
    let outpost = rig.generation(APP);
    assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    assert_eq!(rig.ready(APP), ["assign 40"]);
    for wait in [1, 2, 4, 8, 16, 30, 30] {
        fail(&mut rig, wait);
    }
    rig.pass(Duration::from_mins(1)).nothing();
    let outpost = rig.generation(APP);
    assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    // The new generation is the one just run, which is opening its program.
    assert_eq!(rig.reducer.child_pid(APP.peer()), None);
    assert_eq!(
        rig.decided(),
        [
            "ended 40.1",
            "exited 40.1 Deliberate(PipeClosed)",
            "ended 40.2",
            "exited 40.2 Deliberate(PipeClosed)",
            "ended 40.3",
            "exited 40.3 Deliberate(PipeClosed)",
            "ended 40.4",
            "exited 40.4 Deliberate(PipeClosed)",
            "ended 40.5",
            "exited 40.5 Deliberate(PipeClosed)",
            "ended 40.6",
            "exited 40.6 Deliberate(PipeClosed)",
            "ended 40.7",
            "exited 40.7 Deliberate(PipeClosed)",
            "ended 40.8",
            "exited 40.8 Deliberate(PipeClosed)",
            "ended 40.9",
            "exited 40.9 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(
        rig.ended(),
        [
            "40 Deliberate(PipeClosed)",
            "40 Deliberate(PipeClosed)",
            "40 Deliberate(PipeClosed)",
            "40 Deliberate(PipeClosed)",
            "40 Deliberate(PipeClosed)",
            "40 Deliberate(PipeClosed)",
            "40 Deliberate(PipeClosed)",
            "40 Deliberate(PipeClosed)",
            "40 Deliberate(PipeClosed)"
        ]
    );
}

/// A new generation's messages are counted from its first, and the old
/// one's are dropped.
#[test]
fn a_new_generation_starts_afresh() {
    let mut rig = Rig::listening_with(&[]);
    rig.tell(EventKind::UiaElementSelected, 7).nothing();
    let old = rig.generation(Peer::Listener);
    assert_eq!(rig.step(Input::PipeEnded(old)), ["close gone"]);
    assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
    let late = fixtures::tell(EventKind::Selection, 8);
    let late = FromListener::Event {
        rules: verbatim_rule_types::RulesGeneration::FIRST,
        tell: Box::new(late),
    };
    rig.step(Input::Listener(old, late)).nothing();
    // It sends nothing.
    rig.deaf.insert(rig.generation(Peer::Listener));
    assert_eq!(rig.ready(Peer::Listener), ["ask Listener Barrier"]);
    let told = rig.read(|core| format!("{:?}", core.features.probe.told()));
    assert_eq!(
        told,
        format!(
            "[Happened {{ kind: UiaElementSelected, to: Some(\"Id {{ keeper: Root, number: 7 }} of {old:?}\") }}]"
        )
    );
    assert_eq!(
        rig.probe(|mut cx| async move {
            let _ = cx
                .ask(crate::machinery::thing::Thing::plain(), plan().0)
                .await;
            Ok(())
        }),
        ["ask Listener Activate"]
    );
    let new = rig.generation(Peer::Listener);
    let held = verbatim_protocol::peer::HeldView {
        handled: through_its_probe(),
        ids: std::collections::BTreeSet::new(),
    };
    assert_eq!(rig.peers[&new].held, held);
    assert_eq!(
        rig.decided(),
        [
            "ended Listener.1",
            "exited Listener.1 Deliberate(PipeClosed)"
        ]
    );
}

#[test]
fn a_peers_end_answers_its_requests_and_leaves_the_jobs_naming_its_objects() {
    let mut rig = Rig::listening_with(&[]);
    let watch = watch_node(&mut rig);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    rig.tell(EventKind::UiaElementSelected, 7).nothing();
    rig.step(Input::Probe(says("naming none"))).nothing();
    let listener = rig.generation(Peer::Listener);
    assert_eq!(rig.step(Input::PipeEnded(listener)), ["close gone"]);
    let outpost = rig.generation(APP);
    assert_eq!(
        rig.step(Input::PipeEnded(outpost)),
        [
            "close gone",
            "say ReaderEnded",
            "say naming none",
            "launch Listener"
        ]
    );
    let serves = ["open 40", "launch Outpost"];
    assert_eq!(rig.pass(Duration::ZERO), serves);
    let told = rig.read(|core| format!("{:?}", core.features.probe.told()));
    assert_eq!(
        told,
        format!(
            "[Happened {{ kind: UiaElementSelected, to: Some(\"Id {{ keeper: Root, number: 7 }} of {listener:?}\") }}]"
        )
    );
    let watch = format!(
        "watch by {} ended Unanswered(ReaderEnded)",
        rig.names.request(watch)
    );
    let logged = [
        "ended Listener.1",
        "exited Listener.1 Deliberate(PipeClosed)",
        "ended 40.1",
        &watch,
    ];
    assert_eq!(
        rig.decided(),
        [&logged[..], &["exited 40.1 Deliberate(PipeClosed)"]].concat()
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn a_readers_end_ends_its_follow_once() {
    for told in [false, true] {
        let mut rig = Rig::new();
        let follow = watch_node(&mut rig);
        if told {
            let tell = super::inputs::follow_change(EventKind::NameChange, 7);
            rig.followed(APP, follow, tell).nothing();
        }
        let outpost = rig.generation(APP);
        assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
        let late = fixtures::outpost(fixtures::ended(follow, Outcome::Ended));
        assert_eq!(
            rig.step(Input::Outpost(outpost, late)),
            ["open 40", "launch Outpost"]
        );
        let follow = rig.names.request(follow);
        let ended = format!("watch by {follow} ended Unanswered(ReaderEnded)");
        let late = format!("late {follow}");
        let logged = [
            "ended 40.1",
            &ended,
            "exited 40.1 Deliberate(PipeClosed)",
            &late,
        ];
        assert_eq!(rig.decided(), logged, "told {told}");
        assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"], "told {told}");
    }
}

/// An id of an ended generation names nothing of the next one's.
#[test]
fn an_old_generations_id_is_sent_as_one_that_names_nothing() {
    let mut rig = Rig::listening_with(&[]);
    rig.tell(EventKind::UiaElementSelected, 7).nothing();
    let listener = rig.generation(Peer::Listener);
    assert_eq!(rig.step(Input::PipeEnded(listener)), ["close gone"]);
    assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
    let did = rig.ready(Peer::Listener);
    super::startup::read_again_finds_none(&mut rig, &did);
    // The listener ends a question that names nothing of its own.
    let steps = vec![StepOutcome::NotThere(Missing::Id)];
    for (outcome, said) in [
        (super::inputs::answered(steps), "say Err(Step(NotThere))"),
        (Outcome::NotThere, "say Err(Unanswered(NotThere))"),
    ] {
        assert_eq!(
            rig.probe(|mut cx| async move {
                let token = cx.read(|core| core.features.probe.elements().to_vec());
                let token = token[0].0.clone();
                let activate = verbatim_protocol::peer::step::Activate {
                    subject: Subject::<
                        verbatim_protocol::peer::CoreRef<verbatim_protocol::peer::UiaNode>,
                    >::token(
                        &token, verbatim_protocol::peer::SubjectSeal::fixture()
                    )
                    .into(),
                };
                let got = cx
                    .ask(crate::machinery::thing::Thing::plain(), activate)
                    .await;
                cx.say(format!("{got:?}"));
                Ok(())
            }),
            ["ask Listener Activate"]
        );
        assert_eq!(rig.named, [Id::mint(Keeper::Elsewhere, 0)]);
        assert_eq!(rig.answer(Peer::Listener, outcome), [said]);
    }
    assert_eq!(
        rig.decided(),
        [
            "ended Listener.1",
            "exited Listener.1 Deliberate(PipeClosed)",
            "no object Gone"
        ]
    );
}

#[test]
fn a_silent_peer_is_probed_and_one_that_answers_is_kept() {
    let mut rig = Rig::listening_with(&[APP]);
    let outpost = rig.generation(APP);
    rig.silent.insert(outpost);
    rig.pass(just_under(SILENT_FOR)).nothing();
    assert_eq!(rig.pass(Duration::from_micros(1)), ["ask 40 Ping"]);
    rig.pass(just_under(PROBED_FOR)).nothing();
    rig.answer(APP, vitals(0)).nothing();
    rig.pass(just_under(SILENT_FOR)).nothing();
    assert_eq!(rig.generation(APP), outpost);
}

#[test]
fn a_probed_peer_that_stays_silent_is_ended_and_run_again() {
    let mut rig = Rig::with(&[APP]);
    rig.silent.insert(rig.generation(APP));
    assert_eq!(rig.pass(SILENT_FOR), ["ask 40 Ping"]);
    rig.pass(just_under(PROBED_FOR)).nothing();
    assert_eq!(
        rig.pass(Duration::from_micros(1)),
        ["close gone", "open 40", "launch Outpost"]
    );
    assert_eq!(
        rig.decided(),
        ["ended 40.1", "exited 40.1 Deliberate(PipeClosed)"]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn a_probed_peer_whose_answer_is_malformed_is_ended() {
    // What each pass logs, in order.
    let mut each_logged = [
        &[
            "malformed 40.1 Some(Kind)",
            "ended 40.1",
            "exited 40.1 Deliberate(PipeClosed)",
        ] as &[&str],
        &["ended 40.1", "exited 40.1 Deliberate(PipeClosed)"] as &[&str],
    ]
    .into_iter();
    let mut each_ended = [
        &["40 Deliberate(PipeClosed)"] as &[&str],
        &["40 Deliberate(PipeClosed)"] as &[&str],
    ]
    .into_iter();
    let empty = Results { steps: Vec::new() };
    let refused = Outcome::Refused;
    for outcome in [Outcome::Result(empty), refused] {
        let mut rig = Rig::with(&[APP]);
        rig.silent.insert(rig.generation(APP));
        assert_eq!(rig.pass(SILENT_FOR), ["ask 40 Ping"]);
        assert_eq!(rig.answer(APP, outcome), ["close gone"]);
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
        assert_eq!(rig.ended(), each_ended.next().expect("a pass"));
    }
}

/// A probed peer that sends anything is alive, and has as long again.
#[test]
fn a_probed_peer_that_sends_a_message_is_waited_for_again() {
    let mut rig = Rig::listening_with(&[]);
    let listener = rig.generation(Peer::Listener);
    rig.silent.insert(listener);
    assert_eq!(
        rig.pass(just_under(SILENT_FOR + PROBED_FOR)),
        ["ask Listener Ping"]
    );
    rig.tell(EventKind::UiaElementSelected, 7).nothing();
    rig.pass(just_under(PROBED_FOR)).nothing();
    assert_eq!(rig.generation(Peer::Listener), listener);
    let did = ["close gone", "launch Listener"];
    assert_eq!(rig.pass(Duration::from_micros(1)), did);
    assert_eq!(
        rig.decided(),
        [
            "ended Listener.1",
            "exited Listener.1 Deliberate(PipeClosed)"
        ]
    );
}

#[test]
fn a_peer_is_ended_for_its_vitals() {
    // What each pass logs, in order.
    let mut each_logged = [
        &[],
        &["ended 40.1", "exited 40.1 Deliberate(PipeClosed)"] as &[&str],
        &[
            "malformed 40.1 Some(Kind)",
            "ended 40.1",
            "exited 40.1 Deliberate(PipeClosed)",
        ] as &[&str],
    ]
    .into_iter();
    let mut each_ended = [
        &[],
        &["40 Deliberate(PipeClosed)"] as &[&str],
        &["40 Deliberate(PipeClosed)"] as &[&str],
    ]
    .into_iter();
    for (outcome, ended) in [
        (vitals(MOST_ABANDONED - 1), false),
        (vitals(MOST_ABANDONED), true),
        (Reply::from(activated()), true),
    ] {
        let mut rig = Rig::with(&[APP]);
        rig.silent.insert(rig.generation(APP));
        assert_eq!(rig.pass(SILENT_FOR), ["ask 40 Ping"]);
        let label = format!("{outcome:?}");
        let closed: &[&str] = if ended { &["close gone"] } else { &[] };
        assert_eq!(rig.answer(APP, outcome), closed, "{label}");
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
        assert_eq!(rig.ended(), each_ended.next().expect("a pass"));
    }
}

/// Core's shell, opening the program to run its outpost again, finds it
/// gone: the `Gone` path, with no failure counted and no run again.
#[test]
fn an_applications_exit_lets_go_of_its_outpost() {
    let mut rig = Rig::listening_with(&[APP, OTHER]);
    let outpost = rig.generation(APP);
    rig.unopenable.insert(40);
    assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
    assert_eq!(rig.pass(Duration::ZERO), ["open 40"]);
    rig.pass(Duration::from_mins(1)).nothing();
    assert!(rig.reducer.core().peers().wants(OTHER.peer()));
    assert!(!rig.reducer.core().peers().wants(APP.peer()));
    assert_eq!(
        rig.decided(),
        [
            "ended 40.1",
            "exited 40.1 Deliberate(PipeClosed)",
            "not opened 40.2 Gone"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// A peer's message after its end was judged counts for nothing, and the
/// next generation's positions count from none.
#[test]
fn a_message_of_an_ended_generation_is_dropped() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let (outpost, number) = (rig.generation(APP), rig.last(APP));
    assert_eq!(
        rig.step(Input::PipeEnded(outpost)),
        ["close gone", "say ReaderEnded"]
    );
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    assert_eq!(rig.ready(APP), ["assign 40"]);
    let answer = fixtures::outpost(fixtures::ended(number, activated()));
    rig.step(Input::Outpost(outpost, answer)).nothing();
    assert_eq!(
        rig.decided(),
        [
            "ended 40.1",
            "exited 40.1 Deliberate(PipeClosed)",
            "late request 1 of 40.1"
        ]
    );
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let held = &rig.peers[&rig.generation(APP)].held;
    assert_eq!(held.handled, through_its_probe());
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn a_starting_peer_whose_start_is_answered_malformed_is_ended_and_run_again() {
    let mut rig = Rig::new();
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    let outpost = rig.generation(APP);
    rig.silent.insert(outpost);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Ping"]);
    assert_eq!(rig.answer(APP, activated()), ["close gone"]);
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    assert_eq!(
        rig.decided(),
        rig.lines(&[
            Decision::Malformed(outpost, Some(Malformed::Kind)),
            Decision::Ended(APP.peer(), outpost),
            Decision::Exited(outpost, closed),
        ])
    );
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// The reducer's next wake is read after each step, so a time that has just
/// come is due again when something else falls due at it, as the
/// replacement of a peer whose child exits then does.
#[test]
fn a_time_that_has_come_is_asked_for_again() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.silent.insert(rig.generation(APP));
    assert_eq!(rig.pass(SILENT_FOR), ["ask 40 Ping"]);
    let due = after(rig.now, PROBED_FOR);
    rig.pass(just_under(PROBED_FOR)).nothing();
    assert_eq!(rig.reducer.next_due().map(Wake::at), Some(due));
    rig.now = due;
    let outpost = rig.generation(APP);
    let step = |rig: &mut Rig, input| -> Vec<String> {
        let effects = rig.reducer.step(input, due).into_effects();
        effects
            .into_iter()
            .filter_map(|effect| rig.effect(effect))
            .collect()
    };
    let closed = step(&mut rig, Input::Time);
    assert_eq!(closed.first().map(String::as_str), Some("close gone"));
    // The rig's shell would step the exit next; this test steps it itself.
    rig.shell.clear();
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    assert_eq!(step(&mut rig, Input::Exited(outpost, closed)), [""; 0]);
    // The replacement's timer falls due at the time that has just come.
    assert_eq!(rig.reducer.next_due().map(Wake::at), Some(due));
    assert_eq!(
        rig.decided(),
        rig.lines(&[
            Decision::Ended(APP.peer(), outpost),
            Decision::Exited(outpost, closed)
        ])
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// What a listener is asked as it starts: at its first `Ping`'s answer,
/// the `Barrier` that follows its desktop registration.
pub(super) fn opening() -> Vec<String> {
    vec!["ask Listener Barrier".to_owned()]
}

/// The listener that is starting becomes ready. What it is sent, which is left
/// to the test to answer.
#[track_caller]
pub(super) fn starts(rig: &mut Rig) -> Did {
    rig.deaf.insert(rig.generation(Peer::Listener));
    rig.ready(Peer::Listener)
}

/// Each pair writes its own messages, and an outpost's events name a
/// follow: a listener's message from an outpost, or an event naming a
/// request that is no follow, is a broken message, logged and taken by
/// nothing.
#[test]
fn a_message_its_pair_or_request_does_not_carry_is_refused() {
    let mut rig = Rig::listening_with(&[APP]);
    super::inputs::first(&mut rig);
    assert_eq!(rig.decided(), [""; 0]);
    let outpost = rig.generation(super::APP);
    let process = FromListener::Process(ProcessKey::Run(super::rig::run(77)));
    rig.step(Input::Listener(outpost, process)).nothing();
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let call = rig.last(APP);
    let tell = super::inputs::follow_change(EventKind::NameChange, 7);
    rig.followed(APP, call, tell).nothing();
    let malformed = Decision::Malformed(outpost, Some(Malformed::Kind));
    assert_eq!(rig.decided(), rig.lines(&[malformed.clone(), malformed]));
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
}

/// How far Core has handled a new generation's messages once it is up: its
/// first `Ping`'s answer, its only message so far.
fn through_its_probe() -> verbatim_protocol::peer::Handled {
    let first = verbatim_protocol::peer::Position(std::num::NonZeroU64::MIN);
    verbatim_protocol::peer::Handled::Through(first)
}

/// A starting child is asked only its first `Ping`, so an answer to any other
/// request is malformed.
#[test]
fn a_starting_childs_answer_to_another_request_is_malformed() {
    let mut rig = Rig::new();
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    let outpost = rig.generation(APP);
    rig.silent.insert(outpost);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Ping"]);
    let other = fixtures::outpost(fixtures::ended(fixtures::request(77), activated()));
    rig.step(Input::Outpost(outpost, other)).nothing();
    let malformed = Decision::Malformed(outpost, Some(Malformed::Kind));
    assert_eq!(rig.decided(), rig.lines(&[malformed]));
}

/// The listener takes no follow, which is the outposts' alone:
/// a watch of a plain window's node,
/// which no program serves, registers nothing and is never sent, so nothing is
/// refused or logged, and its ticket's end cancels nothing.
#[test]
fn a_watch_of_a_plain_windows_node_is_never_sent() {
    let mut rig = Rig::listening_with(&[]);
    let asked = rig.probe(|mut cx| async move {
        let read = step::Read::<Nothing>::of(focus_subject::<verbatim_protocol::peer::NodeRef>());
        let found = cx
            .ask(crate::machinery::thing::Thing::plain(), read.with_node())
            .await?;
        let Found { node, window, .. } = found;
        cx.watch(&node, FollowGroup::Base, probe::watched)
            .keep(move |core, watch| core.commit_focus_fixture(Some((node, watch)), window));
        Ok(())
    });
    assert_eq!(asked, ["ask Listener Read"]);
    let read = super::inputs::plain(fixtures::node_read(
        9,
        1,
        verbatim_protocol::peer::PropertyReads::default(),
    ));
    let read = super::inputs::answered(vec![StepOutcome::Done(
        verbatim_protocol::peer::batch::Done::Read(read),
    )]);
    rig.answer(Peer::Listener, read).nothing();
    assert_eq!(rig.decided(), [""; 0]);
    rig.change(|core| core.commit_focus_fixture(None, fixtures::window(9)))
        .nothing();
    assert_eq!(rig.decided(), [""; 0]);
}

/// The listener ending under a plain focus detaches it, and nothing re-takes
/// it: the listener's next start has no reattach, and an outpost starting later
/// has none either, since its window is served by no program, as NVDA's plain
/// object has no reader that ended.
#[test]
fn the_listener_ending_under_a_plain_focus_retakes_nothing() {
    let mut rig = Rig::listening_with(&[APP]);
    let asked = rig.probe(|mut cx| async move {
        let read = step::Read::<Nothing>::of(focus_subject::<verbatim_protocol::peer::NodeRef>());
        let found = cx
            .ask(crate::machinery::thing::Thing::plain(), read.with_node())
            .await?;
        let Found { node, window, .. } = found;
        cx.watch(&node, FollowGroup::Base, probe::watched)
            .keep(move |core, watch| core.commit_focus_fixture(Some((node, watch)), window));
        Ok(())
    });
    assert_eq!(asked, ["ask Listener Read"]);
    let read = super::inputs::plain(fixtures::node_read(
        9,
        1,
        verbatim_protocol::peer::PropertyReads::default(),
    ));
    let read = super::inputs::answered(vec![StepOutcome::Done(
        verbatim_protocol::peer::batch::Done::Read(read),
    )]);
    rig.answer(Peer::Listener, read).nothing();
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(Peer::Listener))),
        ["close gone"]
    );
    assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
    assert_eq!(
        rig.decided(),
        [
            "ended Listener.1",
            "exited Listener.1 Deliberate(PipeClosed)"
        ]
    );
    assert!(super::focus::held(&mut rig).detached);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    assert_eq!(rig.ready(APP), ["assign 40"]);
    let ended = ["ended 40.1", "exited 40.1 Deliberate(PipeClosed)"];
    assert_eq!(rig.decided(), ended);
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
    assert!(super::focus::held(&mut rig).detached);
}
