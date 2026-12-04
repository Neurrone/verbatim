//! The peers' links: their starts, their ends, and how Core judges that
//! each lives.

use std::time::Duration;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{Done, MOST_ABANDONED, Results, StepOutcome};
use verbatim_model::peer::{EndReason, Item, Outcome, fixtures};
use verbatim_model::property::PropertyValues;

use super::{APP, OTHER, Rig, activated, ask, just_under, says, vitals};
use crate::machinery::driver::{PROBED_FOR, SILENT_FOR};
use crate::machinery::turn::after;
use crate::probe::Stage;
use crate::{Decision, Effect, Ended, EndedWaiting, Input, Peer};

#[test]
fn a_request_to_a_starting_peer_is_sent_at_its_ready() {
    let mut rig = Rig::new();
    rig.apply(|core| core.serve(APP));
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    assert_eq!(rig.took(), ["ask Supervisor Serve Outpost(Pid(40))"]);
    rig.ready(APP);
    assert_eq!(rig.took(), ["ask 40 Activate"]);
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say Ok(None)"]);
}

#[test]
fn a_request_waiting_for_its_peer_ends_unsent_when_its_window_leaves_the_front() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.apply(|core| core.serve(APP));
    rig.probe(|cx| ask(cx, Stage::Hanging, APP, 1));
    rig.took();
    rig.foreground(follow, 3);
    assert_eq!(rig.took(), ["say Ended(Aborted(ForegroundLeft))"]);
    rig.ready(APP);
    assert_eq!(rig.took(), [""; 0]);
}

#[test]
fn an_answer_from_a_peer_the_request_did_not_go_to_is_dropped() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.up(OTHER);
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    rig.took();
    let number = rig.last(APP);
    rig.send(rig.generation(OTHER), fixtures::ended(number, activated()));
    assert_eq!(rig.took(), [""; 0]);
    assert_eq!(rig.decisions.last(), Some(&Decision::Late(number)));
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say Ok(None)"]);
}

#[test]
fn a_request_unsent_at_its_due_time_is_never_sent() {
    let mut rig = Rig::new();
    rig.apply(|core| core.serve(APP));
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    rig.took();
    rig.pass(verbatim_model::HANDLING_DEADLINE);
    assert_eq!(
        rig.took().last().map(String::as_str),
        Some("say NotResponding")
    );
    rig.ready(APP);
    assert_eq!(rig.took(), [""; 0]);
}

/// A peer that fails is run again at once, then after a wait that doubles.
#[test]
fn a_peer_that_fails_before_its_ready_ends_what_waited_and_is_run_again() {
    let mut rig = Rig::new();
    rig.apply(|core| core.serve(APP));
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    rig.took();
    let fail = |rig: &mut Rig| {
        let serve = rig.generation(APP).0;
        let ended = Outcome::Ended(EndReason::ProcessExited);
        let supervisor = rig.generation(Peer::Supervisor);
        rig.send(supervisor, fixtures::ended(serve, ended));
    };
    fail(&mut rig);
    assert_eq!(rig.took(), ["say Ended(PeerEnded)"]);
    rig.pass(Duration::ZERO);
    let again = ["ask Supervisor Serve Outpost(Pid(40))"];
    assert_eq!(rig.took(), again);
    for wait in [1, 2] {
        fail(&mut rig);
        rig.pass(just_under(Duration::from_secs(wait)));
        assert_eq!(rig.took(), [""; 0]);
        rig.pass(Duration::from_micros(1));
        assert_eq!(rig.took(), again);
    }
}

#[test]
fn a_peer_served_twice_is_run_once_and_answers_both_who_asked() {
    let mut rig = Rig::new();
    for _ in 0..2 {
        rig.probe(|mut cx| async move {
            cx.apply(|core| core.serve(APP)).await;
            ask(cx, Stage::Read, APP, 1).await
        });
    }
    assert_eq!(rig.took(), ["ask Supervisor Serve Outpost(Pid(40))"]);
    rig.ready(APP);
    rig.answer(APP, activated());
    rig.answer(APP, activated());
    let each = ["ask 40 Activate", "say Ok(None)"];
    assert_eq!(rig.took(), [each, each].concat());
}

#[test]
fn a_peer_served_while_its_replacement_waits_is_run_once_the_wait_ends() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.step(Input::PipeEnded(rig.generation(APP)));
    rig.pass(Duration::ZERO);
    rig.took();
    // The second failure's replacement waits a second.
    rig.step(Input::PipeEnded(rig.generation(APP)));
    rig.apply(|core| core.serve(APP));
    rig.pass(just_under(Duration::from_secs(1)));
    assert_eq!(rig.took(), [""; 0]);
    rig.pass(Duration::from_micros(1));
    assert_eq!(rig.took(), ["ask Supervisor Serve Outpost(Pid(40))"]);
}

/// The wait stops doubling at 30 seconds, and a minute's run starts the
/// count again.
#[test]
fn a_peer_run_again_waits_at_most_30_seconds_and_a_minute_up_starts_the_count_again() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.up(OTHER);
    let fail = |rig: &mut Rig, wait| {
        let outpost = rig.generation(APP);
        rig.step(Input::PipeEnded(outpost));
        rig.pass(just_under(Duration::from_secs(wait)));
        assert_eq!(rig.driver.serving(APP), None, "waiting {wait} seconds");
        rig.pass(Duration::from_micros(1));
        rig.ready(APP);
    };
    let outpost = rig.generation(APP);
    rig.step(Input::PipeEnded(outpost));
    rig.pass(Duration::ZERO);
    rig.ready(APP);
    for wait in [1, 2, 4, 8, 16, 30, 30] {
        fail(&mut rig, wait);
    }
    rig.pass(Duration::from_mins(1));
    let outpost = rig.generation(APP);
    rig.step(Input::PipeEnded(outpost));
    rig.pass(Duration::ZERO);
    assert_ne!(rig.generation(APP), outpost);
}

/// A new generation's messages are counted from its first, and the old
/// one's are dropped.
#[test]
fn a_new_generation_starts_afresh() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.tell(follow, EventKind::UiaFocus, 7);
    let old = rig.generation(Peer::Listener);
    rig.step(Input::PipeEnded(old));
    rig.pass(Duration::ZERO);
    let late = fixtures::tell(follow, EventKind::UiaFocus, 8);
    let late = fixtures::item(follow, 2, Item::Event(Box::new(late)));
    rig.step(Input::Answer(old, late));
    rig.ready(Peer::Listener);
    assert_eq!(rig.apply(|core| core.features.probe.told().len()), 1);
    rig.probe(|cx| ask(cx, Stage::Read, Peer::Listener, 1));
    let new = rig.generation(Peer::Listener);
    let held = verbatim_model::peer::HeldView {
        handled: verbatim_model::peer::Handled::NoneYet,
        ids: Vec::new(),
    };
    assert_eq!(rig.peers[&new].held, held);
}

#[test]
fn a_peers_end_answers_its_requests_and_ends_the_entries_naming_its_ids() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    rig.tell(follow, EventKind::UiaFocus, 7);
    rig.step(Input::Probe(says("naming none")));
    rig.took();
    let listener = rig.generation(Peer::Listener);
    rig.step(Input::PipeEnded(listener));
    let ended = Decision::EndedWaiting(EndedWaiting::PeerEnded(listener));
    assert!(rig.decisions.contains(&ended));
    let outpost = rig.generation(APP);
    rig.step(Input::PipeEnded(outpost));
    assert_eq!(rig.took(), ["say Ended(PeerEnded)", "say naming none"]);
    assert_eq!(rig.apply(|core| core.features.probe.told().len()), 0);
    let gone = crate::probe::Woke::FollowEnded(verbatim_model::peer::Unanswered::Ended(
        EndReason::PeerEnded,
    ));
    assert_eq!(rig.woke(), [gone]);
}

/// An outpost's end leaves the waiting entries of other peers.
#[test]
fn a_peers_end_leaves_the_entries_naming_other_peers_ids() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    rig.tell(follow, EventKind::UiaFocus, 7);
    rig.step(Input::PipeEnded(rig.generation(APP)));
    assert_eq!(rig.apply(|core| core.features.probe.told().len()), 1);
}

/// An id of an ended generation names nothing of the next one's.
#[test]
fn an_old_generations_id_is_not_there_and_is_not_sent() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.tell(follow, EventKind::UiaFocus, 7);
    let listener = rig.generation(Peer::Listener);
    rig.step(Input::PipeEnded(listener));
    rig.pass(Duration::ZERO);
    rig.ready(Peer::Listener);
    assert_ne!(rig.generation(Peer::Listener), listener);
    rig.took();
    rig.probe(|mut cx| async move {
        let token = cx
            .apply(|core| core.hold(|core| core.features.probe.token()))
            .await
            .expect("the record names it");
        let activate = verbatim_model::peer::step::Activate {
            subject: (&token).into(),
        };
        let got = cx.ask(Stage::Read, Peer::Listener, activate).await;
        cx.apply(move |core| core.say(format!("{got:?}"))).await;
        Ended::Done
    });
    assert_eq!(rig.took(), ["say Err(NotThere)"]);
}

#[test]
fn a_silent_peer_is_probed_and_one_that_answers_is_kept() {
    let mut rig = Rig::new();
    rig.up(APP);
    let outpost = rig.generation(APP);
    rig.silent.insert(outpost);
    rig.pass(just_under(SILENT_FOR));
    assert_eq!(rig.took(), [""; 0]);
    rig.pass(Duration::from_micros(1));
    assert_eq!(rig.took(), ["ask 40 Barrier"]);
    rig.pass(just_under(PROBED_FOR));
    rig.answer(APP, vitals(false, 0));
    rig.pass(just_under(SILENT_FOR));
    assert_eq!(rig.took(), [""; 0]);
    assert_eq!(rig.generation(APP), outpost);
}

#[test]
fn a_probed_peer_that_stays_silent_is_ended_and_run_again() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.silent.insert(rig.generation(APP));
    rig.pass(SILENT_FOR);
    assert_eq!(rig.took(), ["ask 40 Barrier"]);
    rig.pass(just_under(PROBED_FOR));
    assert_eq!(rig.took(), [""; 0]);
    rig.pass(Duration::from_micros(1));
    assert_eq!(
        rig.took(),
        [
            "close gone",
            "cancel Supervisor Withdrawn",
            "ask Supervisor Serve Outpost(Pid(40))"
        ]
    );
}

/// A probed peer that sends anything is alive, and has as long again.
#[test]
fn a_probed_peer_that_sends_a_message_is_waited_for_again() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    let listener = rig.generation(Peer::Listener);
    rig.silent.insert(listener);
    rig.pass(just_under(SILENT_FOR + PROBED_FOR));
    rig.tell(follow, EventKind::UiaFocus, 7);
    rig.pass(just_under(PROBED_FOR));
    assert_eq!(rig.generation(Peer::Listener), listener);
    rig.took();
    rig.pass(Duration::from_micros(1));
    assert!(rig.took().contains(&"close gone".to_owned()));
}

#[test]
fn a_peer_is_ended_for_its_vitals() {
    for (outcome, ended) in [
        (vitals(false, MOST_ABANDONED - 1), false),
        (vitals(false, MOST_ABANDONED), true),
        (vitals(true, 0), true),
        (activated(), true),
    ] {
        let mut rig = Rig::new();
        rig.up(APP);
        rig.silent.insert(rig.generation(APP));
        rig.pass(SILENT_FOR);
        rig.took();
        let label = format!("{outcome:?}");
        rig.answer(APP, outcome);
        let closed = rig.took().contains(&"close gone".to_owned());
        assert_eq!(closed, ended, "{label}");
    }
}

#[test]
fn an_applications_exit_lets_go_of_its_outpost() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.up(OTHER);
    let pid = verbatim_model::Pid(40);
    rig.item(Peer::Listener, follow, Item::ProcessExited { pid });
    assert_eq!(rig.took(), ["cancel Supervisor Withdrawn"]);
    let outpost = rig.generation(APP);
    rig.step(Input::PipeEnded(outpost));
    rig.pass(Duration::from_secs(1));
    assert_eq!(rig.took(), [""; 0]);
    assert!(rig.driver.core().peers().wants(OTHER));
    assert!(!rig.driver.core().peers().wants(APP));
}

/// A peer's message after its end was judged counts for nothing, and the
/// next generation's positions count from none.
#[test]
fn a_message_of_an_ended_generation_is_dropped() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    let (outpost, number) = (rig.generation(APP), rig.last(APP));
    rig.step(Input::PipeEnded(outpost));
    rig.pass(Duration::ZERO);
    rig.ready(APP);
    rig.took();
    rig.step(Input::Answer(outpost, fixtures::ended(number, activated())));
    assert_eq!(rig.took(), [""; 0]);
    assert_eq!(rig.decisions.last(), Some(&Decision::Late(number)));
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    let held = &rig.peers[&rig.generation(APP)].held;
    assert_eq!(held.handled, verbatim_model::peer::Handled::NoneYet);
}

/// A read's answer naming an id it does not bring.
fn malformed(rig: &Rig, peer: Peer) -> Outcome {
    let read = fixtures::node_read(rig.last(peer), 1, PropertyValues::default());
    Outcome::Result(Results {
        ids: Vec::new(),
        steps: vec![StepOutcome::Done(Done::Read(read))],
    })
}

#[test]
fn a_probed_peer_whose_answer_is_malformed_is_ended() {
    let mut rig = Rig::new();
    rig.up(APP);
    let outpost = rig.generation(APP);
    rig.silent.insert(outpost);
    rig.pass(SILENT_FOR);
    let answer = malformed(&rig, APP);
    rig.answer(APP, answer);
    assert!(rig.decisions.contains(&Decision::Ended(APP, outpost)));
}

#[test]
fn a_starting_peer_whose_start_is_answered_malformed_is_ended_and_run_again() {
    let mut rig = Rig::new();
    rig.apply(|core| core.serve(APP));
    let serve = rig.generation(APP);
    let answer = malformed(&rig, Peer::Supervisor);
    rig.answer(Peer::Supervisor, answer);
    assert!(rig.decisions.contains(&Decision::Ended(APP, serve)));
    rig.took();
    rig.pass(Duration::ZERO);
    assert_eq!(rig.took(), ["ask Supervisor Serve Outpost(Pid(40))"]);
}

#[test]
fn a_second_ready_changes_nothing() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    rig.ready(APP);
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["say Ok(None)"]);
}

/// Windows may give a new application the process id of one whose outpost
/// is still ending.
#[test]
fn an_old_outposts_end_is_not_its_successors() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    let old = rig.generation(APP);
    let pid = verbatim_model::Pid(40);
    rig.item(Peer::Listener, follow, Item::ProcessExited { pid });
    rig.up(APP);
    let new = rig.generation(APP);
    assert_ne!(new, old);
    rig.step(Input::PipeEnded(old));
    rig.pass(Duration::from_secs(1));
    assert_eq!(rig.took(), [""; 0], "no third is run");
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["ask 40 Activate", "say Ok(None)"]);
    rig.step(Input::PipeEnded(new));
    rig.pass(Duration::ZERO);
    assert_eq!(rig.took(), ["ask Supervisor Serve Outpost(Pid(40))"]);
}

/// The shell waits once for each time it is told, so a time that has just
/// come is told again when something else falls due at it, as the
/// replacement of a peer ended then does.
#[test]
fn a_time_that_has_come_is_asked_for_again() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.silent.insert(rig.generation(APP));
    rig.pass(SILENT_FOR);
    let due = after(rig.now, PROBED_FOR);
    rig.pass(just_under(PROBED_FOR));
    assert_eq!(rig.wake_at, Some(due));
    let effects = rig.driver.step(Input::Time, due);
    assert!(effects.contains(&Effect::WakeAt(Some(due))));
}
