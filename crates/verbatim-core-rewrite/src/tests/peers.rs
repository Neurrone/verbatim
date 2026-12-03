//! The peers' links: their starts, their ends, and how Core judges that
//! each lives.

use std::time::Duration;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::{EndReason, Item, Outcome, fixtures};

use super::{APP, OTHER, Rig, activated, ask, just_under, says, vitals};
use crate::machinery::driver::{MOST_ABANDONED, PROBED_FOR, SILENT_FOR};
use crate::probe::Stage;
use crate::{Decision, Ended, EndedWaiting, Input, Peer};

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
    let other = fixtures::foreground(follow, 3, &[]);
    rig.item(Peer::Listener, follow, Item::Event(Box::new(other)));
    assert_eq!(rig.took(), ["say Ended(Withdrawn(ForegroundLeft))"]);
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
fn a_peers_end_answers_its_requests_and_ends_the_entries_naming_its_ids() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    let tell = fixtures::tell(follow, EventKind::UiaFocus, 7);
    rig.item(Peer::Listener, follow, Item::Event(Box::new(tell)));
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

/// An id of an ended generation names nothing of the next one's.
#[test]
fn an_old_generations_id_is_not_there_and_is_not_sent() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    let tell = fixtures::tell(follow, EventKind::UiaFocus, 7);
    rig.item(Peer::Listener, follow, Item::Event(Box::new(tell)));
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
    let tell = fixtures::tell(follow, EventKind::UiaFocus, 7);
    rig.item(Peer::Listener, follow, Item::Event(Box::new(tell)));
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
    let held = &rig.held[&rig.generation(APP)];
    assert_eq!(held.handled, verbatim_model::peer::Handled::NoneYet);
}
