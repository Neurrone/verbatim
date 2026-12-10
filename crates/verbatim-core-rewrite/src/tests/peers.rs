//! The peers' links: their starts, their ends, and how Core judges that
//! each lives.

use std::collections::BTreeSet;
use std::time::Duration;

use verbatim_model::HANDLING_DEADLINE;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Filters, MOST_ABANDONED, Malformed, Missing, Results, Sealed, StepOutcome, Subject,
};
use verbatim_model::peer::end::{ChildEnd, ReaderEnd};
use verbatim_model::peer::step::Found;
use verbatim_model::peer::{
    FromListener, Id, Keeper, Outcome, PeerGeneration, ProcessKey, ProcessRun, fixtures, step,
};
use verbatim_model::request::FollowGroup;

use super::Did;
use super::requests::watch_node;
use super::{
    APP, OTHER, OWN, Reply, Rig, WATCHES_OWN, activated, ask, at, changed, just_under, plan, says,
    vitals,
};
use crate::machinery::reducer::{PROBED_FOR, SHUTDOWN_LIMIT, SILENT_FOR, TERMINATED_BOUND};
use crate::machinery::tickets::{Wake, after};
use crate::probe::{self, Nothing};
use crate::{Decision, Defect, Input, Peer};

#[test]
fn a_request_to_a_starting_peer_is_sent_at_its_ready() {
    let mut rig = Rig::new();
    assert_eq!(
        rig.probe(|cx| ask(cx, APP, 1)),
        ["open 40", "launch Outpost"]
    );
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Activate"]);
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
}

#[test]
fn what_waited_for_a_starting_peer_is_sent_in_the_order_it_was_asked() {
    let mut rig = Rig::new();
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
    assert_eq!(format!("{sent:?}"), "[RequestNumber(4), RequestNumber(6)]");
}

#[test]
fn an_answer_from_a_peer_the_request_did_not_go_to_is_dropped() {
    let mut rig = Rig::with(&[APP, OTHER]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let number = rig.last(APP);
    rig.late().answers(OTHER, number, activated()).nothing();
    assert_eq!(rig.decided(), ["late 8"]);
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
    assert_eq!(rig.decided(), ["ended Listener 2", "ended 40 4"]);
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
    assert_eq!(rig.decided(), ["ended 40 4", "ended 40 6", "ended 40 7"]);
}

#[test]
fn a_peer_served_twice_is_run_once_and_answers_both_who_asked() {
    let mut rig = Rig::new();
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
            "ended 40 4",
            "exited 4 Deliberate(PipeClosed)",
            "ended 40 6"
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
            "ended 40 6",
            "exited 6 Deliberate(PipeClosed)",
            "ended 40 10",
            "exited 10 Deliberate(PipeClosed)",
            "ended 40 12",
            "exited 12 Deliberate(PipeClosed)",
            "ended 40 16",
            "exited 16 Deliberate(PipeClosed)",
            "ended 40 20",
            "exited 20 Deliberate(PipeClosed)",
            "ended 40 28",
            "exited 28 Deliberate(PipeClosed)",
            "ended 40 40",
            "exited 40 Deliberate(PipeClosed)",
            "ended 40 62",
            "exited 62 Deliberate(PipeClosed)",
            "ended 40 84",
            "exited 84 Deliberate(PipeClosed)"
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
    rig.tell(EventKind::Selection, 7).nothing();
    let old = rig.generation(Peer::Listener);
    assert_eq!(rig.step(Input::PipeEnded(old)), ["close gone"]);
    assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
    let late = fixtures::tell(EventKind::Selection, 8);
    let late = FromListener::Event(Box::new(late));
    rig.step(Input::Listener(old, late)).nothing();
    // It sends nothing.
    rig.deaf.insert(rig.generation(Peer::Listener));
    assert_eq!(
        rig.ready(Peer::Listener),
        [
            WATCHES_OWN,
            "ask Listener SetFilters(Filters { kinds: {MsaaFocus, Foreground, MenuStart, MenuEnd, PopupStart, PopupEnd, SwitchEnd, DesktopSwitch, UiaFocus} })",
        ]
    );
    let told = rig.read(|core| format!("{:?}", core.features.probe.told()));
    assert_eq!(
        told,
        r#"[Happened { kind: Selection, to: Some("Id { keeper: Root, number: 7 } of PeerGeneration(RequestNumber(2))") }]"#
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
    let held = verbatim_model::peer::HeldView {
        handled: through_its_probe(),
        ids: std::collections::BTreeSet::new(),
    };
    assert_eq!(rig.peers[&new].held, held);
    assert_eq!(
        rig.decided(),
        ["ended Listener 2", "exited 2 Deliberate(PipeClosed)"]
    );
}

#[test]
fn a_peers_end_answers_its_requests_and_leaves_the_jobs_naming_its_objects() {
    let mut rig = Rig::listening_with(&[]);
    let watch = watch_node(&mut rig);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    rig.tell(EventKind::Selection, 7).nothing();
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
        r#"[Happened { kind: Selection, to: Some("Id { keeper: Root, number: 7 } of PeerGeneration(RequestNumber(2))") }]"#
    );
    let watch = format!(
        "watch {} ended Unanswered(ReaderEnded)",
        super::number(watch)
    );
    let logged = [
        "ended Listener 2",
        "exited 2 Deliberate(PipeClosed)",
        "ended 40 6",
        &watch,
    ];
    assert_eq!(
        rig.decided(),
        [&logged[..], &["exited 6 Deliberate(PipeClosed)"]].concat()
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn a_readers_end_ends_its_follow_once() {
    for told in [false, true] {
        let mut rig = Rig::new();
        let follow = watch_node(&mut rig);
        if told {
            let tell = fixtures::tell(EventKind::NameChange, 7);
            rig.followed(APP, follow, tell).nothing();
        }
        let outpost = rig.generation(APP);
        assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
        let late = fixtures::outpost(fixtures::ended(follow, Outcome::Ended));
        assert_eq!(
            rig.step(Input::Outpost(outpost, late)),
            ["open 40", "launch Outpost"]
        );
        let follow = super::number(follow);
        let ended = format!("watch {follow} ended Unanswered(ReaderEnded)");
        let late = format!("late {follow}");
        let logged = [
            "ended 40 4",
            &ended,
            "exited 4 Deliberate(PipeClosed)",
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
    rig.tell(EventKind::Selection, 7).nothing();
    let listener = rig.generation(Peer::Listener);
    assert_eq!(rig.step(Input::PipeEnded(listener)), ["close gone"]);
    assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
    assert_eq!(rig.ready(Peer::Listener), [WATCHES_OWN]);
    // The listener ends a question that names nothing of its own.
    let steps = vec![StepOutcome::NotThere(Missing::Id)];
    for (outcome, said) in [
        (super::answered(steps), "say Err(Step(NotThere))"),
        (Outcome::NotThere, "say Err(Unanswered(NotThere))"),
    ] {
        assert_eq!(
            rig.probe(|mut cx| async move {
                let token = cx.read(|core| core.features.probe.elements().to_vec());
                let token = token[0].0.clone();
                let activate = verbatim_model::peer::step::Activate {
                    subject: Subject::Token(token, Sealed::fixture()),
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
        ["ended Listener 2", "exited 2 Deliberate(PipeClosed)"]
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
    rig.answer(APP, vitals(false, 0)).nothing();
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
        ["ended 40 4", "exited 4 Deliberate(PipeClosed)"]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn a_probed_peer_whose_answer_is_malformed_is_ended() {
    // What each pass logs, in order.
    let mut each_logged = [
        &[
            "malformed 4 Some(Kind)",
            "ended 40 4",
            "exited 4 Deliberate(PipeClosed)",
        ] as &[&str],
        &["ended 40 4", "exited 4 Deliberate(PipeClosed)"] as &[&str],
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
    rig.tell(EventKind::Selection, 7).nothing();
    rig.pass(just_under(PROBED_FOR)).nothing();
    assert_eq!(rig.generation(Peer::Listener), listener);
    let did = ["close gone", "launch Listener"];
    assert_eq!(rig.pass(Duration::from_micros(1)), did);
    assert_eq!(
        rig.decided(),
        ["ended Listener 2", "exited 2 Deliberate(PipeClosed)"]
    );
}

#[test]
fn a_peer_is_ended_for_its_vitals() {
    // What each pass logs, in order.
    let mut each_logged = [
        &[],
        &["ended 40 4", "exited 4 Deliberate(PipeClosed)"] as &[&str],
        &["ended 40 4", "exited 4 Deliberate(PipeClosed)"] as &[&str],
        &[
            "malformed 4 Some(Kind)",
            "ended 40 4",
            "exited 4 Deliberate(PipeClosed)",
        ] as &[&str],
    ]
    .into_iter();
    let mut each_ended = [
        &[],
        &["40 Deliberate(PipeClosed)"] as &[&str],
        &["40 Deliberate(PipeClosed)"] as &[&str],
        &["40 Deliberate(PipeClosed)"] as &[&str],
    ]
    .into_iter();
    for (outcome, ended) in [
        (vitals(false, MOST_ABANDONED - 1), false),
        (vitals(false, MOST_ABANDONED), true),
        (vitals(true, 0), true),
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
            "ended 40 6",
            "exited 6 Deliberate(PipeClosed)",
            "not opened 40 10 Gone"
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
        ["ended 40 4", "exited 4 Deliberate(PipeClosed)", "late 6"]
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
        super::lines(&[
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
        let effects = rig.reducer.step(input, due);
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
        super::lines(&[
            Decision::Ended(APP.peer(), outpost),
            Decision::Exited(outpost, closed)
        ])
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// Filters that let events of these kinds through.
fn filters(kinds: &[EventKind]) -> Filters {
    Filters {
        kinds: kinds.iter().copied().collect(),
    }
}

/// The filters of a feature that has yet to change them.
pub(super) fn first() -> Filters {
    Filters::default()
}

#[track_caller]
fn set(rig: &mut Rig, filters: Filters) -> Did {
    rig.change(|core| core.features.probe.set_filters(filters))
}

/// What the listener is told when the features want `filters`: the reducer hears
/// of desktop switches whatever they want.
fn sent(mut filters: Filters) -> Filters {
    filters.kinds.extend(MACHINERYS);
    filters
}

/// The kinds the machinery takes whatever the features want: the desktop
/// switch, the focuses, and the foreground and menu kinds the drain reads.
const MACHINERYS: [EventKind; 9] = [
    EventKind::DesktopSwitch,
    EventKind::UiaFocus,
    EventKind::MsaaFocus,
    EventKind::Foreground,
    EventKind::MenuStart,
    EventKind::MenuEnd,
    EventKind::PopupStart,
    EventKind::PopupEnd,
    EventKind::SwitchEnd,
];

/// The listener's filters.
fn change(filters: Filters) -> String {
    format!("ask Listener SetFilters({:?})", sent(filters))
}

/// What a listener is told as it starts: at its launch, the runs Core
/// holds, its own and `watched`, and at its first `Ping`'s answer its
/// filters (`docs/design/protocol.md`, change 4).
pub(super) fn opening(filters: Filters, watched: &[ProcessRun]) -> Vec<String> {
    let runs = [OWN].into_iter().chain(watched.iter().copied());
    let runs = runs.map(|run| format!("{} created {}", run.pid.0, run.created));
    let watch = format!("watch Listener {}", runs.collect::<Vec<_>>().join(", "));
    vec![watch, change(filters)]
}

/// And so are the focuses, which the focus job, Core's own, takes, and the
/// foregrounds and the menu and task switcher events the drain reads, as
/// NVDA's hook takes every `WinEvent` (`docs/design/live-focus.md`, section
/// 6.2).
#[test]
fn desktop_switches_focuses_foregrounds_and_menus_are_told_though_no_feature_wants_them() {
    let mut rig = Rig::new();
    set(&mut rig, Filters::default()).nothing();
    let filters = Filters {
        kinds: BTreeSet::from(MACHINERYS),
    };
    let change = format!("ask Listener SetFilters({filters:?})");
    assert_eq!(starts(&mut rig), [WATCHES_OWN.to_owned(), change]);
}

/// The listener that is starting becomes ready. What it is sent, which is left
/// to the test to answer.
#[track_caller]
pub(super) fn starts(rig: &mut Rig) -> Did {
    rig.deaf.insert(rig.generation(Peer::Listener));
    rig.ready(Peer::Listener)
}

const RESTARTS: [&str; 2] = ["close gone", "launch Listener"];

#[test]
fn each_listener_is_told_the_runs_to_watch_and_then_its_filters_once() {
    let mut rig = Rig::new();
    assert_eq!(starts(&mut rig), opening(first(), &[]));
    let deadline = Some(after(rig.now, HANDLING_DEADLINE));
    assert_eq!(rig.deadlines.last(), Some(&deadline));
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(Peer::Listener))),
        ["close gone"]
    );
    assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
    assert_eq!(starts(&mut rig), opening(first(), &[]));
    rig.answer(Peer::Listener, changed()).nothing();
    rig.pass(Duration::from_mins(1)).nothing();
    assert_eq!(
        rig.decided(),
        ["ended Listener 2", "exited 2 Deliberate(PipeClosed)"]
    );
}

/// What the reducer logs as it ends the listener `listener` to run it again:
/// first that its answer was `malformed`, when it was.
fn run_again(listener: PeerGeneration, malformed: bool) -> Vec<Decision> {
    let logged = Decision::Malformed(listener, Some(Malformed::Kind));
    let ended = [
        Decision::Ended(Peer::Listener, listener),
        Decision::Exited(listener, ChildEnd::Deliberate(ReaderEnd::PipeClosed)),
    ];
    malformed
        .then_some(logged)
        .into_iter()
        .chain(ended)
        .collect()
}

/// Each way that a request ends without a result.
fn endings() -> [Outcome<Results>; 4] {
    [
        Outcome::NotThere,
        Outcome::NotResponding,
        Outcome::Refused,
        Outcome::Ended,
    ]
}

/// A listener that does not take its filters, at its start or later, is
/// ended, as one whose watch on the desktop failed was: nothing is heard
/// without them (`docs/design/protocol.md`, change 4).
#[test]
fn a_listener_that_does_not_take_its_filters_is_run_again_once() {
    let missing = vec![StepOutcome::NotThere(Missing::Object)];
    let wrong = [Vec::new(), missing].map(super::answered);
    let wrong = wrong.into_iter().chain([activated()]).map(Reply::from);
    let wrong = wrong.chain([vitals(false, 0)]);
    let answers = endings()
        .into_iter()
        .map(Reply::from)
        .chain(wrong)
        .map(Some);
    for outcome in answers.chain([None]) {
        let label = format!("{outcome:?}");
        let mut rig = Rig::new();
        assert_eq!(starts(&mut rig), opening(first(), &[]), "{label}");
        let listener = rig.generation(Peer::Listener);
        let wrong = matches!(
            outcome,
            Some(Reply::Steps(Outcome::Result(_)) | Reply::Pong(_))
        );
        let ended = match outcome {
            Some(outcome) => rig.answer(Peer::Listener, outcome),
            None => rig.pass(just_under(HANDLING_DEADLINE)),
        };
        let passed = ended.and(rig.pass(Duration::from_micros(1)));
        assert_eq!(
            rig.decided(),
            super::lines(&run_again(listener, wrong)),
            "{label}"
        );
        assert_eq!(passed, RESTARTS, "{label}");
        assert_eq!(starts(&mut rig), opening(first(), &[]), "{label}");
        rig.answer(Peer::Listener, changed()).nothing();
        rig.pass(Duration::from_mins(1)).nothing();
    }
}

#[test]
fn a_change_of_filters_answered_just_in_time_ends_nothing() {
    let mut rig = Rig::new();
    assert_eq!(starts(&mut rig), opening(first(), &[]));
    rig.pass(just_under(HANDLING_DEADLINE)).nothing();
    rig.answer(Peer::Listener, changed()).nothing();
    rig.pass(HANDLING_DEADLINE).nothing();
}

/// Each changes the kinds of event.
#[test]
fn the_filters_a_step_leaves_changed_are_sent_once() {
    let new = || filters(&[EventKind::UiaFocus, EventKind::Alert]);
    let mut rig = Rig::new();
    assert_eq!(starts(&mut rig), opening(first(), &[]));
    assert_eq!(set(&mut rig, new()), [change(new())]);
    assert_eq!(set(&mut rig, new()), [""; 0], "none changed");
    let twice = |rig: &mut Rig, last: Filters| {
        rig.does(|cx| {
            cx.change(|core| {
                core.features
                    .probe
                    .set_filters(filters(&[EventKind::NameChange]));
            });
            cx.change(|core| core.features.probe.set_filters(last));
        })
    };
    assert_eq!(twice(&mut rig, first()), [change(first())]);
    assert_eq!(twice(&mut rig, first()), [""; 0], "changed back");
}

#[test]
fn filters_changed_with_no_listener_up_are_in_the_next_opening() {
    let mut rig = Rig::new();
    let starting = || filters(&[EventKind::Alert]);
    set(&mut rig, starting()).nothing();
    assert_eq!(starts(&mut rig), opening(starting(), &[]));
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(Peer::Listener))),
        ["close gone"]
    );
    assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
    // The second failure's replacement waits a second.
    rig.launch_failed(rig.generation(Peer::Listener)).nothing();
    let waiting = || filters(&[EventKind::NameChange]);
    set(&mut rig, waiting()).nothing();
    assert_eq!(rig.pass(Duration::from_secs(1)), ["launch Listener"]);
    assert_eq!(starts(&mut rig), opening(waiting(), &[]));
    assert_eq!(
        rig.decided(),
        [
            "ended Listener 2",
            "exited 2 Deliberate(PipeClosed)",
            "ended Listener 6"
        ]
    );
}

/// The listener tells of it, before its first event, and Core has it
/// watch it.
#[track_caller]
fn tells_of(rig: &mut Rig, pid: u32) {
    let item = FromListener::Process(ProcessKey::Run(super::run(pid)));
    assert_eq!(rig.tells(item), [format!("watch Listener {pid} created 1")]);
}

/// A new listener watches every run Core holds, which the one before told
/// of and which had not exited (`docs/design/protocol.md`, change 4).
#[test]
fn a_new_listener_watches_the_programs_core_holds() {
    let mut rig = Rig::new();
    let exits = |rig: &mut Rig, pid| {
        let exited = FromListener::ProcessExited(super::run(pid));
        rig.tells(exited).nothing();
    };
    rig.listening();
    tells_of(&mut rig, 60);
    tells_of(&mut rig, 70);
    exits(&mut rig, 60);
    let first_listener = rig.generation(Peer::Listener);
    assert_eq!(rig.step(Input::PipeEnded(first_listener)), ["close gone"]);
    assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
    assert_eq!(starts(&mut rig), opening(first(), &[super::run(70)]));
    exits(&mut rig, 70);
    let second_listener = rig.generation(Peer::Listener);
    assert_eq!(rig.step(Input::PipeEnded(second_listener)), ["close gone"]);
    assert_eq!(rig.pass(Duration::from_secs(1)), ["launch Listener"]);
    assert_eq!(starts(&mut rig), opening(first(), &[]));
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    let ended = |listener| {
        [
            Decision::Ended(Peer::Listener, listener),
            Decision::Exited(listener, closed),
        ]
    };
    assert_eq!(
        rig.decided(),
        super::lines(&[ended(first_listener), ended(second_listener)].concat())
    );
}

/// A program told of just before its listener ends, whose record is made
/// in turn behind a job that waits, is in the next listener's watch,
/// written by the job at its start: the ended listener is sent none.
#[test]
fn a_program_told_of_as_its_listener_ends_is_watched_by_the_next() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let item = FromListener::Process(ProcessKey::Run(super::run(60)));
    rig.tells(item).nothing();
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(Peer::Listener))),
        ["close gone"]
    );
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
    assert_eq!(starts(&mut rig), opening(first(), &[super::run(60)]));
    assert_eq!(
        rig.decided(),
        ["ended Listener 2", "exited 2 Deliberate(PipeClosed)"]
    );
}

/// A program the starting listener tells of while a job waits has its
/// first record made by a job behind it, after the start's job wrote the
/// runs Core held: that job writes its run to the listener, which still
/// starts, its first `Ping` unanswered (`docs/design/protocol.md`,
/// change 4).
#[test]
fn a_programs_first_record_made_while_the_listener_starts_is_watched_by_it() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(Peer::Listener))),
        ["close gone"]
    );
    assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
    let starting = rig.generation(Peer::Listener);
    rig.silent.insert(starting);
    rig.deaf.insert(starting);
    assert_eq!(
        rig.ready(Peer::Listener),
        ["ask Listener Ping", WATCHES_OWN]
    );
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let item = FromListener::Process(ProcessKey::Run(super::run(60)));
    rig.tells(item).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "watch Listener 60 created 1"]
    );
    assert_eq!(
        rig.answer(Peer::Listener, vitals(false, 0)),
        [change(first())]
    );
    assert_eq!(
        rig.decided(),
        ["ended Listener 2", "exited 2 Deliberate(PipeClosed)"]
    );
}

/// Each pair writes its own messages, and an outpost's events name a
/// follow: a listener's message from an outpost, or an event naming a
/// request that is no follow, is a broken message, logged and taken by
/// nothing (`docs/design/protocol.md`, change 3).
#[test]
fn a_message_its_pair_or_request_does_not_carry_is_refused() {
    let mut rig = Rig::listening_with(&[APP]);
    super::first(&mut rig);
    assert_eq!(rig.decided(), [""; 0]);
    let outpost = rig.generation(super::APP);
    let process = FromListener::Process(ProcessKey::Run(super::run(77)));
    rig.step(Input::Listener(outpost, process)).nothing();
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let call = rig.last(APP);
    let tell = fixtures::tell(EventKind::NameChange, 7);
    rig.followed(APP, call, tell).nothing();
    let malformed = Decision::Malformed(outpost, Some(Malformed::Kind));
    assert_eq!(rig.decided(), super::lines(&[malformed.clone(), malformed]));
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
}

/// The listener's message that is no answer is taken while its child
/// starts, before its first `Ping`'s answer, and counted
/// (`docs/design/protocol.md`, sequence 14).
#[test]
fn a_starting_listeners_process_is_taken_and_counted() {
    let mut rig = Rig::new();
    let listener = rig.generation(Peer::Listener);
    rig.silent.insert(listener);
    assert_eq!(
        rig.ready(Peer::Listener),
        ["ask Listener Ping", WATCHES_OWN]
    );
    let told = FromListener::Process(ProcessKey::Run(super::run(60)));
    assert_eq!(rig.tells(told), ["watch Listener 60 created 1"]);
    rig.answer(Peer::Listener, vitals(false, 0)).nothing();
    let held = &rig.peers[&listener].held;
    let second = verbatim_model::peer::Position(std::num::NonZeroU64::new(2).expect("2"));
    assert_eq!(held.handled, verbatim_model::peer::Handled::Through(second));
}

/// A found window names the thread that owns it, which a reader reads with
/// the window: a tell whose found window names thread 0 is a broken
/// message, refused as it arrives, not a tell with no window.
#[test]
fn an_event_whose_found_window_names_no_thread_is_refused() {
    let mut rig = Rig::listening_with(&[APP]);
    super::first(&mut rig);
    assert_eq!(rig.decided(), [""; 0]);
    let listener = rig.generation(Peer::Listener);
    let mut threadless = fixtures::tell(EventKind::UiaFocus, 9);
    let Ok(Some(facts)) = &mut threadless.window else {
        unreachable!("a UI Automation focus's fixture names its window");
    };
    facts.window.thread = 0;
    rig.heard(threadless).nothing();
    assert_eq!(
        rig.decided(),
        super::lines(&[Decision::Malformed(listener, Some(Malformed::Window))])
    );
}

/// An event whose payload is not the one its kind brings is a broken
/// message, refused as it arrives, whichever follow carries it.
#[test]
fn an_event_whose_payload_disagrees_with_its_kind_is_refused() {
    let mut rig = Rig::listening_with(&[APP]);
    super::first(&mut rig);
    assert_eq!(rig.decided(), [""; 0]);
    let listener = rig.generation(Peer::Listener);
    let bare = fixtures::tell(EventKind::UiaNotification, 9);
    rig.heard(bare).nothing();
    assert_eq!(
        rig.decided(),
        super::lines(&[Decision::Malformed(listener, Some(Malformed::Kind))])
    );
}

/// A focus whose object is not of its own API is refused as it arrives,
/// whether or not it would have been dropped: a UI Automation focus naming
/// an MSAA object, in a window whose class says MSAA or UI Automation, and
/// an MSAA focus naming an element.
#[test]
fn a_focus_naming_an_object_of_another_api_is_refused() {
    let msaa = verbatim_model::request::MsaaIds {
        window: verbatim_model::WindowHandle(9),
        object: -4,
        child: 0,
    };
    let element = verbatim_model::peer::Told::Element {
        token: fixtures::sent(7, 1),
        runtime_id: verbatim_model::property::RuntimeId(vec![42, 7]),
    };
    let tells = [
        (
            EventKind::UiaFocus,
            verbatim_model::peer::Told::Msaa(msaa),
            "Edit",
        ),
        (
            EventKind::UiaFocus,
            verbatim_model::peer::Told::Msaa(msaa),
            "RAIL_WINDOW",
        ),
        (EventKind::MsaaFocus, element, "Edit"),
    ];
    for (kind, object, class) in tells {
        let mut rig = Rig::listening_with(&[APP]);
        let listener = rig.generation(Peer::Listener);
        let tell = verbatim_model::peer::Tell {
            object,
            window: Ok(Some(fixtures::window_of_class(9, class))),
            ..fixtures::tell(kind, 7)
        };
        rig.heard(tell).nothing();
        assert_eq!(
            rig.decided(),
            super::lines(&[Decision::Malformed(listener, Some(Malformed::Kind))]),
            "{kind:?} {class}"
        );
    }
}

/// How far Core has handled a new generation's messages once it is up: its
/// first `Ping`'s answer, its only message so far.
fn through_its_probe() -> verbatim_model::peer::Handled {
    let first = verbatim_model::peer::Position(std::num::NonZeroU64::MIN);
    verbatim_model::peer::Handled::Through(first)
}

/// A peer's end has two halves: its pipe's end answers its requests at
/// once, and its run again waits for its child's exit, so the address is
/// empty when the next child starts (`docs/design/protocol.md`, change 1).
#[test]
fn a_peers_run_again_waits_for_its_childs_exit() {
    let mut rig = Rig::listening_with(&[APP]);
    let outpost = rig.generation(APP);
    rig.lingering.insert(outpost);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    assert_eq!(
        rig.step(Input::PipeEnded(outpost)),
        ["close gone", "say ReaderEnded"]
    );
    rig.pass(just_under(SHUTDOWN_LIMIT)).nothing();
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    rig.step(Input::Exited(outpost, closed)).nothing();
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    assert_eq!(
        rig.decided(),
        super::lines(&[
            Decision::Ended(APP.peer(), outpost),
            Decision::Exited(outpost, closed)
        ])
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// An ending child that does not exit is ended at the shutdown limit, and
/// dropped at the bound after it; its late exit changes nothing.
#[test]
fn a_child_that_never_exits_is_ended_then_dropped_and_its_late_exit_changes_nothing() {
    let mut rig = Rig::listening_with(&[APP]);
    let outpost = rig.generation(APP);
    rig.lingering.insert(outpost);
    assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
    rig.pass(just_under(SHUTDOWN_LIMIT)).nothing();
    assert_eq!(rig.pass(Duration::from_micros(1)), ["end gone"]);
    rig.pass(just_under(TERMINATED_BOUND)).nothing();
    rig.defects.push(Defect::NeverExited(outpost));
    let again = ["open 40", "launch Outpost"];
    assert_eq!(rig.pass(Duration::from_micros(1)), again);
    assert_eq!(rig.ready(APP), ["assign 40"]);
    let next = rig.generation(APP);
    rig.step(Input::Exited(outpost, ChildEnd::EndedByCore))
        .nothing();
    assert_eq!(rig.generation(APP), next);
    let late = Decision::Exited(outpost, ChildEnd::EndedByCore);
    assert_eq!(
        rig.decided(),
        super::lines(&[Decision::Ended(APP.peer(), outpost), late])
    );
    assert_eq!(rig.defects, []);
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
    assert_eq!(rig.decided(), super::lines(&[malformed]));
}

/// What an ending child sends after its pipe was closed is dropped unread.
#[test]
fn a_frame_of_an_ending_child_is_dropped() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let (outpost, number) = (rig.generation(APP), rig.last(APP));
    rig.lingering.insert(outpost);
    assert_eq!(
        rig.step(Input::PipeEnded(outpost)),
        ["close gone", "say ReaderEnded"]
    );
    assert_eq!(rig.decided(), ["ended 40 4"]);
    let answer = fixtures::outpost(fixtures::ended(number, activated()));
    rig.step(Input::Outpost(outpost, answer)).nothing();
    assert_eq!(rig.decided(), [""; 0]);
}

/// A process launched for a generation Core gave up at its start deadline
/// is ended unwritten, its pipe closed.
#[test]
fn a_late_launch_is_ended() {
    let mut rig = Rig::new();
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    let late = rig.generation(APP);
    let given_up = ["launch Listener", "open 40", "launch Outpost"];
    assert_eq!(rig.pass(HANDLING_DEADLINE), given_up);
    let launched = rig.launched(late);
    assert_eq!(rig.step(launched), ["close gone", "end gone"]);
    assert_eq!(
        rig.decided(),
        [
            "ended Listener 2",
            "ended 40 4",
            "exited 4 Deliberate(PipeClosed)"
        ]
    );
}

/// Each way a child exits is logged; one that found Core's message
/// malformed is a defect of Core's, and one whose program is gone takes the
/// `Gone` path, with no run again.
#[test]
fn each_childs_end_is_logged_and_a_gone_program_is_forgotten() {
    for (end, again) in [
        (ChildEnd::Deliberate(ReaderEnd::PipeClosed), true),
        (ChildEnd::Deliberate(ReaderEnd::Malformed), true),
        (ChildEnd::Crashed(0xC000_0005), true),
        (ChildEnd::Unknown(7), true),
        (ChildEnd::Deliberate(ReaderEnd::ProgramGone), false),
    ] {
        let mut rig = Rig::listening_with(&[APP]);
        let outpost = rig.generation(APP);
        rig.lingering.insert(outpost);
        assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
        if end == ChildEnd::Deliberate(ReaderEnd::Malformed) {
            rig.defects.push(Defect::WroteMalformed(outpost));
        }
        rig.step(Input::Exited(outpost, end)).nothing();
        let runs: &[&str] = if again {
            &["open 40", "launch Outpost"]
        } else {
            &[]
        };
        assert_eq!(rig.pass(Duration::ZERO), runs, "{end:?}");
        assert_eq!(
            rig.reducer.core().peers().wants(APP.peer()),
            again,
            "{end:?}"
        );
        let logged = [
            Decision::Ended(APP.peer(), outpost),
            Decision::Exited(outpost, end),
        ];
        assert_eq!(rig.decided(), super::lines(&logged), "{end:?}");
        assert_eq!(rig.defects, [], "{end:?}");
        assert_eq!(rig.ended(), [format!("40 {end:?}")], "{end:?}");
    }
}

/// An exit stepped while the child is up, with no pipe's end before it,
/// ends its record alone: its pipe is closed for the shell, and it is run
/// again, as after a pipe's end.
#[test]
fn an_exit_with_no_pipes_end_before_it_ends_the_child() {
    let mut rig = Rig::listening_with(&[APP]);
    let outpost = rig.generation(APP);
    rig.lingering.insert(outpost);
    let end = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    assert_eq!(rig.step(Input::Exited(outpost, end)), ["close gone"]);
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    let logged = [
        Decision::Exited(outpost, end),
        Decision::Ended(APP.peer(), outpost),
    ];
    assert_eq!(rig.decided(), super::lines(&logged));
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// The listener takes no follow, which is the outposts' alone
/// (`docs/design/protocol.md`, change 3): a watch of a plain window's
/// node, which no program serves, registers nothing and is never sent, so nothing is
/// refused or logged, and its ticket's end cancels nothing
/// (`docs/design/live-focus.md`, section 8.5).
#[test]
fn a_watch_of_a_plain_windows_node_is_never_sent() {
    let mut rig = Rig::listening_with(&[]);
    let asked = rig.probe(|mut cx| async move {
        let read = step::Read::<Nothing>::of(Subject::Focus(Sealed::fixture()));
        let found = cx
            .ask(crate::machinery::thing::Thing::plain(), read.with_node())
            .await?;
        let Found { node, window, .. } = found;
        cx.watch(&node, FollowGroup::Base, probe::watched)
            .keep(move |core, watch| core.commit_focus_fixture(Some((node, watch)), window));
        Ok(())
    });
    assert_eq!(asked, ["ask Listener Read"]);
    let read = super::plain(fixtures::node_read(
        9,
        1,
        verbatim_model::peer::PropertyReads::default(),
    ));
    let read = super::answered(vec![StepOutcome::Done(
        verbatim_model::peer::batch::Done::Read(read),
    )]);
    rig.answer(Peer::Listener, read).nothing();
    assert_eq!(rig.decided(), [""; 0]);
    rig.change(|core| core.commit_focus_fixture(None, fixtures::window(9)))
        .nothing();
    assert_eq!(rig.decided(), [""; 0]);
}

/// The listener ending under a plain focus detaches it, and nothing re-takes
/// it: the listener's next start has no reattach, and an outpost starting
/// later has none either, since its window is served by no program, as
/// NVDA's plain object has no reader that ended
/// (`docs/design/live-focus.md`, section 8.5).
#[test]
fn the_listener_ending_under_a_plain_focus_retakes_nothing() {
    let mut rig = Rig::listening_with(&[APP]);
    let asked = rig.probe(|mut cx| async move {
        let read = step::Read::<Nothing>::of(Subject::Focus(Sealed::fixture()));
        let found = cx
            .ask(crate::machinery::thing::Thing::plain(), read.with_node())
            .await?;
        let Found { node, window, .. } = found;
        cx.watch(&node, FollowGroup::Base, probe::watched)
            .keep(move |core, watch| core.commit_focus_fixture(Some((node, watch)), window));
        Ok(())
    });
    assert_eq!(asked, ["ask Listener Read"]);
    let read = super::plain(fixtures::node_read(
        9,
        1,
        verbatim_model::peer::PropertyReads::default(),
    ));
    let read = super::answered(vec![StepOutcome::Done(
        verbatim_model::peer::batch::Done::Read(read),
    )]);
    rig.answer(Peer::Listener, read).nothing();
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(Peer::Listener))),
        ["close gone"]
    );
    assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
    assert_eq!(
        rig.decided(),
        ["ended Listener 2", "exited 2 Deliberate(PipeClosed)"]
    );
    assert!(super::focus::held(&mut rig).detached);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    assert_eq!(rig.ready(APP), ["assign 40"]);
    let ended = ["ended 40 6", "exited 6 Deliberate(PipeClosed)"];
    assert_eq!(rig.decided(), ended);
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
    assert!(super::focus::held(&mut rig).detached);
}
