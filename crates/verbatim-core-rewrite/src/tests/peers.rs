//! The peers' links: their starts, their ends, and how Core judges that
//! each lives.

use std::collections::BTreeSet;
use std::time::Duration;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::{
    Filters, Followed, MOST_ABANDONED, Malformed, Missing, Results, Sealed, StepOutcome, Subject,
};
use verbatim_model::peer::{
    EndReason, Id, Item, Keeper, Outcome, PeerGeneration, ProcessKey, ProcessRun, Refusal,
    RequestNumber, Unanswered, fixtures,
};
use verbatim_model::tell::TellWindow;
use verbatim_model::{HANDLING_DEADLINE, Pid};

use super::Did;
use super::requests::watch_node;
use super::{APP, OTHER, Rig, activated, ask, at, changed, just_under, plan, says, vitals};
use crate::machinery::driver::{PROBED_FOR, SILENT_FOR};
use crate::machinery::tickets::after;
use crate::probe;
use crate::{Decision, Desktop, Effect, Input, Peer, WatchEnd};

#[test]
fn a_request_to_a_starting_peer_is_sent_at_its_ready() {
    let mut rig = Rig::new();
    assert_eq!(
        rig.probe(|cx| ask(cx, APP, 1)),
        ["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"]
    );
    assert_eq!(rig.ready(APP), ["ask 40 Activate"]);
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
        ["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"]
    );
    assert_eq!(rig.ready(APP), ["ask 40 Activate", "ask 40 Activate"]);
    let to = rig.generation(APP);
    let sent = rig.asked.iter().filter(|(peer, _)| *peer == to);
    let sent: Vec<_> = sent.map(|(_, number)| *number).collect();
    assert_eq!(format!("{sent:?}"), "[RequestNumber(4), RequestNumber(6)]");
}

#[test]
fn an_answer_from_a_peer_the_request_did_not_go_to_is_dropped() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.up(OTHER);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let number = rig.last(APP);
    rig.send(rig.generation(OTHER), fixtures::ended(number, activated()))
        .nothing();
    assert_eq!(rig.decisions.last(), Some(&Decision::Late(number)));
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
}

#[test]
fn a_request_unsent_at_its_due_time_is_never_sent() {
    let mut rig = Rig::new();
    assert_eq!(
        rig.does(|cx| cx.serve(APP)),
        ["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"]
    );
    rig.probe(|cx| ask(cx, APP, 1)).nothing();
    assert_eq!(
        rig.pass(verbatim_model::HANDLING_DEADLINE),
        ["say NotResponding"]
    );
    rig.ready(APP).nothing();
}

/// A peer that fails is run again at once, then after a wait that doubles.
#[test]
fn a_peer_that_fails_before_its_ready_ends_what_waited_and_is_run_again() {
    let mut rig = Rig::new();
    assert_eq!(
        rig.does(|cx| cx.serve(APP)),
        ["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"]
    );
    rig.probe(|cx| ask(cx, APP, 1)).nothing();
    let fail = |rig: &mut Rig| {
        let serve = rig.generation(APP).0;
        let ended = Outcome::Ended(EndReason::ProcessExited);
        let supervisor = rig.generation(Peer::Supervisor);
        rig.send(supervisor, fixtures::ended(serve, ended))
    };
    assert_eq!(fail(&mut rig), ["say ReaderEnded"]);
    let again = ["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"];
    assert_eq!(rig.pass(Duration::ZERO), again);
    for wait in [1, 2] {
        fail(&mut rig).nothing();
        rig.pass(just_under(Duration::from_secs(wait))).nothing();
        assert_eq!(rig.pass(Duration::from_micros(1)), again);
    }
}

#[test]
fn a_peer_served_twice_is_run_once_and_answers_both_who_asked() {
    let mut rig = Rig::new();
    // The first asks for the outpost, which the second waits for too.
    let serve: &[&str] = &["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"];
    for asked in [serve, &[]] {
        assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), asked);
    }
    assert_eq!(rig.ready(APP), ["ask 40 Activate"]);
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "ask 40 Activate"]
    );
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
}

#[test]
fn a_peer_served_while_its_replacement_waits_is_run_once_the_wait_ends() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.step(Input::PipeEnded(rig.generation(APP))).nothing();
    assert_eq!(
        rig.pass(Duration::ZERO),
        ["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"]
    );
    // The second failure's replacement waits a second.
    rig.step(Input::PipeEnded(rig.generation(APP))).nothing();
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["say ReaderEnded"]);
    rig.pass(just_under(Duration::from_secs(1))).nothing();
    assert_eq!(
        rig.pass(Duration::from_micros(1)),
        ["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"]
    );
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
        rig.step(Input::PipeEnded(outpost)).nothing();
        rig.pass(just_under(Duration::from_secs(wait))).nothing();
        assert_eq!(rig.driver.serving(APP), None, "waiting {wait} seconds");
        assert_eq!(
            rig.pass(Duration::from_micros(1)),
            ["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"]
        );
        rig.ready(APP).nothing();
    };
    let outpost = rig.generation(APP);
    rig.step(Input::PipeEnded(outpost)).nothing();
    assert_eq!(
        rig.pass(Duration::ZERO),
        ["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"]
    );
    rig.ready(APP).nothing();
    for wait in [1, 2, 4, 8, 16, 30, 30] {
        fail(&mut rig, wait);
    }
    rig.pass(Duration::from_mins(1)).nothing();
    let outpost = rig.generation(APP);
    rig.step(Input::PipeEnded(outpost)).nothing();
    assert_eq!(
        rig.pass(Duration::ZERO),
        ["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"]
    );
    // The new generation is the one just served.
    assert_eq!(rig.generation(APP).0, rig.last(Peer::Supervisor));
}

/// A new generation's messages are counted from its first, and the old
/// one's are dropped.
#[test]
fn a_new_generation_starts_afresh() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.tell(follow, EventKind::Selection, 7).nothing();
    let old = rig.generation(Peer::Listener);
    rig.step(Input::PipeEnded(old)).nothing();
    assert_eq!(rig.pass(Duration::ZERO), ["ask Supervisor Serve Listener"]);
    let late = fixtures::tell(EventKind::Selection, 8);
    let late = fixtures::item(follow, 2, Item::Event(Box::new(late)));
    rig.step(Input::Answer(old, late)).nothing();
    // It sends nothing.
    rig.deaf.insert(rig.generation(Peer::Listener));
    assert_eq!(
        rig.ready(Peer::Listener),
        [
            "ask Listener Desktop { filters: Filters { kinds: {MsaaFocus, DesktopSwitch, UiaFocus}, ignored: {} } }",
            "ask Listener Filters(Filters { kinds: {MsaaFocus, DesktopSwitch, UiaFocus}, ignored: {} })"
        ]
    );
    let told = rig.read(|core| format!("{:?}", core.features.probe.told()));
    assert_eq!(
        told,
        r#"[Happened { kind: Selection, to: Some("Id { keeper: Root, number: 7 } of PeerGeneration(RequestNumber(3))") }]"#
    );
    assert_eq!(
        rig.probe(|mut cx| async move {
            let _ = cx.ask(Desktop, plan().0).await;
            Ok(())
        }),
        ["ask Listener Activate"]
    );
    let new = rig.generation(Peer::Listener);
    let held = verbatim_model::peer::HeldView {
        handled: verbatim_model::peer::Handled::NoneYet,
        ids: std::collections::BTreeSet::new(),
    };
    assert_eq!(rig.peers[&new].held, held);
}

#[test]
fn a_peers_end_answers_its_requests_and_leaves_the_jobs_naming_its_objects() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    let watch = watch_node(&mut rig);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    rig.tell(follow, EventKind::Selection, 7).nothing();
    rig.step(Input::Probe(says("naming none"))).nothing();
    let listener = rig.generation(Peer::Listener);
    rig.step(Input::PipeEnded(listener)).nothing();
    let outpost = rig.generation(APP);
    assert_eq!(
        rig.step(Input::PipeEnded(outpost)),
        ["say ReaderEnded", "say naming none"]
    );
    let serves = [
        "ask Supervisor Serve Listener",
        "ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })",
    ];
    assert_eq!(rig.pass(Duration::ZERO), serves);
    let told = rig.read(|core| format!("{:?}", core.features.probe.told()));
    assert_eq!(
        told,
        r#"[Happened { kind: Selection, to: Some("Id { keeper: Root, number: 7 } of PeerGeneration(RequestNumber(3))") }]"#
    );
    assert_eq!(
        watches_ended(&rig),
        [(watch, WatchEnd::Unanswered(Unanswered::ReaderEnded))]
    );
}

/// The watches of records that ended, as logged.
fn watches_ended(rig: &Rig) -> Vec<(RequestNumber, WatchEnd)> {
    let decisions = rig.decisions.iter();
    let ended = decisions.filter_map(|decision| match decision {
        Decision::WatchEnded(watch, why) => Some((*watch, *why)),
        _ => None,
    });
    ended.collect()
}

/// Whether or not it was opened, which Core does not know.
#[test]
fn a_readers_end_ends_its_follow_once() {
    for told in [false, true] {
        let mut rig = Rig::new();
        let follow = watch_node(&mut rig);
        if told {
            let tell = fixtures::tell(EventKind::NameChange, 7);
            rig.item(APP, follow, Item::Event(Box::new(tell))).nothing();
        }
        let outpost = rig.generation(APP);
        rig.step(Input::PipeEnded(outpost)).nothing();
        let late = Outcome::Ended(EndReason::FollowEnded);
        assert_eq!(
            rig.step(Input::Answer(outpost, fixtures::ended(follow, late))),
            ["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"]
        );
        assert_eq!(
            watches_ended(&rig),
            [(follow, WatchEnd::Unanswered(Unanswered::ReaderEnded))]
        );
    }
}

/// Verbatim would hear nothing more from it.
#[test]
fn a_listener_that_ends_the_desktops_follow_is_ended_and_run_again() {
    let mut rig = Rig::new();
    rig.listening();
    assert_eq!(
        rig.answer(Peer::Listener, Outcome::Ended(EndReason::FollowEnded)),
        ["close gone", "cancel Supervisor Withdrawn"]
    );
    assert_eq!(rig.pass(Duration::ZERO), ["ask Supervisor Serve Listener"]);
}

/// An id of an ended generation names nothing of the next one's.
#[test]
fn an_old_generations_id_is_sent_as_one_that_names_nothing() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.tell(follow, EventKind::Selection, 7).nothing();
    let listener = rig.generation(Peer::Listener);
    rig.step(Input::PipeEnded(listener)).nothing();
    assert_eq!(rig.pass(Duration::ZERO), ["ask Supervisor Serve Listener"]);
    rig.ready(Peer::Listener).nothing();
    assert_eq!(rig.generation(Peer::Listener).0, rig.last(Peer::Supervisor));
    // The listener ends a question that names nothing of its own.
    let steps = vec![StepOutcome::NotThere(Missing::Id)];
    for (outcome, said) in [
        (
            Outcome::Result(Results { steps }),
            "say Err(Step(NotThere))",
        ),
        (Outcome::NotThere, "say Err(Unanswered(NotThere))"),
    ] {
        assert_eq!(
            rig.probe(|mut cx| async move {
                let token = cx.read(|core| core.features.probe.elements().to_vec());
                let token = token[0].0.clone();
                let activate = verbatim_model::peer::step::Activate {
                    subject: Subject::Token(token, Sealed::fixture()),
                };
                let got = cx.ask(Desktop, activate).await;
                cx.say(format!("{got:?}"));
                Ok(())
            }),
            ["ask Listener Activate"]
        );
        assert_eq!(rig.named, [Id::mint(Keeper::Elsewhere, 0)]);
        assert_eq!(rig.answer(Peer::Listener, outcome), [said]);
    }
}

#[test]
fn a_silent_peer_is_probed_and_one_that_answers_is_kept() {
    let mut rig = Rig::new();
    rig.up(APP);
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
    let mut rig = Rig::new();
    rig.up(APP);
    rig.silent.insert(rig.generation(APP));
    assert_eq!(rig.pass(SILENT_FOR), ["ask 40 Ping"]);
    rig.pass(just_under(PROBED_FOR)).nothing();
    assert_eq!(
        rig.pass(Duration::from_micros(1)),
        [
            "close gone",
            "cancel Supervisor Withdrawn",
            "ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"
        ]
    );
}

#[test]
fn a_probed_peer_whose_answer_is_malformed_is_ended() {
    let empty = Results { steps: Vec::new() };
    let refused = Outcome::Refused(Refusal::Malformed);
    for outcome in [Outcome::Result(empty), refused] {
        let mut rig = Rig::new();
        rig.up(APP);
        rig.silent.insert(rig.generation(APP));
        assert_eq!(rig.pass(SILENT_FOR), ["ask 40 Ping"]);
        assert_eq!(
            rig.answer(APP, outcome),
            ["close gone", "cancel Supervisor Withdrawn"]
        );
    }
}

/// A probed peer that sends anything is alive, and has as long again.
#[test]
fn a_probed_peer_that_sends_a_message_is_waited_for_again() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    let listener = rig.generation(Peer::Listener);
    rig.silent.insert(listener);
    assert_eq!(
        rig.pass(just_under(SILENT_FOR + PROBED_FOR)),
        ["ask Listener Ping"]
    );
    rig.tell(follow, EventKind::Selection, 7).nothing();
    rig.pass(just_under(PROBED_FOR)).nothing();
    assert_eq!(rig.generation(Peer::Listener), listener);
    let did = [
        "close gone",
        "cancel Supervisor Withdrawn",
        "ask Supervisor Serve Listener",
    ];
    assert_eq!(rig.pass(Duration::from_micros(1)), did);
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
        assert_eq!(rig.pass(SILENT_FOR), ["ask 40 Ping"]);
        let label = format!("{outcome:?}");
        let closed: &[&str] = if ended {
            &["close gone", "cancel Supervisor Withdrawn"]
        } else {
            &[]
        };
        assert_eq!(rig.answer(APP, outcome), closed, "{label}");
    }
}

/// The supervisor, asked to run it again, says that its program is gone.
#[test]
fn an_applications_exit_lets_go_of_its_outpost() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.up(OTHER);
    let outpost = rig.generation(APP);
    rig.step(Input::PipeEnded(outpost)).nothing();
    assert_eq!(
        rig.pass(Duration::ZERO),
        ["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"]
    );
    rig.answer(Peer::Supervisor, Outcome::NotThere).nothing();
    rig.pass(Duration::from_mins(1)).nothing();
    assert!(rig.driver.core().peers().wants(OTHER));
    assert!(!rig.driver.core().peers().wants(APP));
}

/// A peer's message after its end was judged counts for nothing, and the
/// next generation's positions count from none.
#[test]
fn a_message_of_an_ended_generation_is_dropped() {
    let mut rig = Rig::new();
    rig.up(APP);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let (outpost, number) = (rig.generation(APP), rig.last(APP));
    assert_eq!(rig.step(Input::PipeEnded(outpost)), ["say ReaderEnded"]);
    assert_eq!(
        rig.pass(Duration::ZERO),
        ["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"]
    );
    rig.ready(APP).nothing();
    rig.step(Input::Answer(outpost, fixtures::ended(number, activated())))
        .nothing();
    assert_eq!(rig.decisions.last(), Some(&Decision::Late(number)));
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let held = &rig.peers[&rig.generation(APP)].held;
    assert_eq!(held.handled, verbatim_model::peer::Handled::NoneYet);
}

#[test]
fn a_starting_peer_whose_start_is_answered_malformed_is_ended_and_run_again() {
    let mut rig = Rig::new();
    assert_eq!(
        rig.does(|cx| cx.serve(APP)),
        ["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"]
    );
    let serve = rig.generation(APP);
    rig.answer(Peer::Supervisor, activated()).nothing();
    assert_eq!(
        rig.decisions,
        [Decision::ServeEnded(serve), Decision::Ended(APP, serve)]
    );
    assert_eq!(
        rig.pass(Duration::ZERO),
        ["ask Supervisor Serve Outpost(ProcessRun { pid: Pid(40), created: 1 })"]
    );
}

#[test]
fn a_second_ready_changes_nothing() {
    let mut rig = Rig::new();
    rig.up(APP);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    rig.ready(APP).nothing();
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
}

/// The shell waits once for each time it is told, so a time that has just
/// come is told again when something else falls due at it, as the
/// replacement of a peer ended then does.
#[test]
fn a_time_that_has_come_is_asked_for_again() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.silent.insert(rig.generation(APP));
    assert_eq!(rig.pass(SILENT_FOR), ["ask 40 Ping"]);
    let due = after(rig.now, PROBED_FOR);
    rig.pass(just_under(PROBED_FOR)).nothing();
    assert_eq!(rig.wake_at, Some(due));
    rig.now = due;
    let outpost = rig.generation(APP);
    let effects = rig.driver.step(Input::Time, due);
    let did: Vec<_> = effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::WakeAt(at) => Some(format!("wake {at:?}")),
            effect => rig.effect(effect),
        })
        .collect();
    let wake = format!("wake {:?}", Some(due));
    assert_eq!(did, ["close gone", "cancel Supervisor Withdrawn", &wake]);
    assert_eq!(
        rig.decisions,
        [Decision::Ended(APP, outpost), Decision::ServeEnded(outpost)]
    );
}

/// Filters that let events of these kinds through, but not process `ignored`'s.
fn filters(kinds: &[EventKind], ignored: u32) -> Filters {
    Filters {
        kinds: kinds.iter().copied().collect(),
        ignored: BTreeSet::from([Pid(ignored)]),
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

/// What the listener is told when the features want `filters`: the driver hears
/// of desktop switches whatever they want.
fn sent(mut filters: Filters) -> Filters {
    filters.kinds.insert(EventKind::DesktopSwitch);
    filters.kinds.insert(EventKind::UiaFocus);
    filters.kinds.insert(EventKind::MsaaFocus);
    filters
}

/// A change of the listener's filters.
fn change(filters: Filters) -> String {
    format!("ask Listener {:?}", Followed::Filters(sent(filters)))
}

/// The opening of the watch on the desktop, with the change behind it, and
/// then the watch of the runs Core holds, `watched`, if any
/// (`docs/design/protocol.md`, change 4).
pub(super) fn opening(filters: Filters, watched: &[ProcessRun]) -> Vec<String> {
    let watch = Followed::Desktop {
        filters: sent(filters.clone()),
    };
    let mut did = vec![format!("ask Listener {watch:?}"), change(filters)];
    if !watched.is_empty() {
        let runs = watched.iter();
        let runs = runs.map(|run| format!("{} created {}", run.pid.0, run.created));
        did.push(format!(
            "watch Listener {}",
            runs.collect::<Vec<_>>().join(", ")
        ));
    }
    did
}

/// And so are UI Automation focuses, which the focus job, Core's own, takes.
#[test]
fn desktop_switches_and_focuses_are_told_though_no_feature_wants_them() {
    let mut rig = Rig::new();
    set(&mut rig, Filters::default()).nothing();
    let filters = Filters {
        kinds: BTreeSet::from([
            EventKind::DesktopSwitch,
            EventKind::UiaFocus,
            EventKind::MsaaFocus,
        ]),
        ignored: BTreeSet::new(),
    };
    let watch = Followed::Desktop {
        filters: filters.clone(),
    };
    let change = Followed::Filters(filters);
    let opening = [watch, change].map(|it| format!("ask Listener {it:?}"));
    assert_eq!(starts(&mut rig), opening);
}

/// The listener that is starting becomes ready. What it is sent, which is left
/// to the test to answer.
#[track_caller]
pub(super) fn starts(rig: &mut Rig) -> Did {
    rig.deaf.insert(rig.generation(Peer::Listener));
    rig.ready(Peer::Listener)
}

const RESTARTS: [&str; 3] = [
    "close gone",
    "cancel Supervisor Withdrawn",
    "ask Supervisor Serve Listener",
];

#[test]
fn each_listener_is_sent_the_desktops_watch_and_then_one_change() {
    let mut rig = Rig::new();
    assert_eq!(starts(&mut rig), opening(first(), &[]));
    let deadline = Some(after(rig.now, HANDLING_DEADLINE));
    assert_eq!(rig.deadlines.last(), Some(&deadline));
    rig.step(Input::PipeEnded(rig.generation(Peer::Listener)))
        .nothing();
    assert_eq!(rig.pass(Duration::ZERO), ["ask Supervisor Serve Listener"]);
    assert_eq!(starts(&mut rig), opening(first(), &[]));
    rig.answer(Peer::Listener, changed()).nothing();
    rig.pass(Duration::from_mins(1)).nothing();
}

/// What the driver logs as it ends the listener `listener` to run it again:
/// first that its answer was `malformed`, when it was.
fn run_again(listener: PeerGeneration, malformed: bool) -> Vec<Decision> {
    let logged = Decision::Malformed(listener, Some(Malformed::Kind));
    let ended = [
        Decision::Ended(Peer::Listener, listener),
        Decision::ServeEnded(listener),
    ];
    malformed
        .then_some(logged)
        .into_iter()
        .chain(ended)
        .collect()
}

/// Each way that a request ends without a result.
fn endings() -> [Outcome; 4] {
    [
        Outcome::NotThere,
        Outcome::NotResponding,
        Outcome::Refused(Refusal::Unsupported),
        Outcome::Ended(EndReason::FollowEnded),
    ]
}

#[test]
fn a_listener_whose_watch_on_the_desktop_ends_is_run_again_once() {
    for outcome in endings().into_iter().chain([changed()]) {
        let label = format!("{outcome:?}");
        let mut rig = Rig::new();
        assert_eq!(starts(&mut rig), opening(first(), &[]), "{label}");
        let listener = rig.generation(Peer::Listener);
        rig.answer(Peer::Listener, changed()).nothing();
        let watch = rig.asked[rig.asked.len() - 2].1;
        let wrong = matches!(outcome, Outcome::Result(_));
        assert_eq!(
            rig.send(listener, fixtures::ended(watch, outcome)),
            ["close gone", "cancel Supervisor Withdrawn"]
        );
        assert_eq!(rig.decisions, run_again(listener, wrong), "{label}");
        assert_eq!(rig.pass(Duration::ZERO), ["ask Supervisor Serve Listener"]);
        assert_eq!(starts(&mut rig), opening(first(), &[]), "{label}");
        rig.answer(Peer::Listener, changed()).nothing();
        rig.pass(Duration::from_mins(1)).nothing();
    }
}

#[test]
fn a_listener_that_does_not_take_a_change_of_filters_is_run_again_once() {
    let missing = vec![StepOutcome::NotThere(Missing::Object)];
    let wrong = [Vec::new(), missing].map(|steps| Outcome::Result(Results { steps }));
    let wrong = wrong.into_iter().chain([activated()]);
    let answers = endings().into_iter().chain(wrong).map(Some);
    for outcome in answers.chain([None]) {
        let label = format!("{outcome:?}");
        let mut rig = Rig::new();
        assert_eq!(starts(&mut rig), opening(first(), &[]), "{label}");
        let listener = rig.generation(Peer::Listener);
        let wrong = matches!(outcome, Some(Outcome::Result(_)));
        let ended = match outcome {
            Some(outcome) => rig.answer(Peer::Listener, outcome),
            None => rig.pass(just_under(HANDLING_DEADLINE)),
        };
        let passed = ended.and(rig.pass(Duration::from_micros(1)));
        assert_eq!(rig.decisions, run_again(listener, wrong), "{label}");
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

/// Each changes the kinds of event and the processes ignored.
#[test]
fn the_filters_a_step_leaves_changed_are_sent_once() {
    let new = || filters(&[EventKind::UiaFocus, EventKind::Alert], 60);
    let mut rig = Rig::new();
    assert_eq!(starts(&mut rig), opening(first(), &[]));
    assert_eq!(set(&mut rig, new()), [change(new())]);
    assert_eq!(set(&mut rig, new()), [""; 0], "none changed");
    let twice = |rig: &mut Rig, last: Filters| {
        rig.does(|cx| {
            cx.change(|core| core.features.probe.set_filters(filters(&[], 70)));
            cx.change(|core| core.features.probe.set_filters(last));
        })
    };
    assert_eq!(twice(&mut rig, first()), [change(first())]);
    assert_eq!(twice(&mut rig, first()), [""; 0], "changed back");
}

#[test]
fn filters_changed_with_no_listener_up_are_in_the_next_opening() {
    let mut rig = Rig::new();
    let starting = || filters(&[EventKind::Alert], 60);
    set(&mut rig, starting()).nothing();
    assert_eq!(starts(&mut rig), opening(starting(), &[]));
    rig.step(Input::PipeEnded(rig.generation(Peer::Listener)))
        .nothing();
    assert_eq!(rig.pass(Duration::ZERO), ["ask Supervisor Serve Listener"]);
    // The second failure's replacement waits a second.
    rig.step(Input::PipeEnded(rig.generation(Peer::Listener)))
        .nothing();
    let waiting = || filters(&[EventKind::NameChange], 70);
    set(&mut rig, waiting()).nothing();
    assert_eq!(
        rig.pass(Duration::from_secs(1)),
        ["ask Supervisor Serve Listener"]
    );
    assert_eq!(starts(&mut rig), opening(waiting(), &[]));
}

/// The run of process `pid`, as the listener knows it.
pub(super) fn program(pid: u32) -> ProcessRun {
    ProcessRun {
        pid: Pid(pid),
        created: 1,
    }
}

/// The listener tells of it, before its first event, and Core has it
/// watch it.
#[track_caller]
fn tells_of(rig: &mut Rig, watch: RequestNumber, pid: u32) {
    let item = Item::Process(ProcessKey::Run(program(pid)));
    assert_eq!(
        rig.item(Peer::Listener, watch, item),
        [format!("watch Listener {pid} created 1")]
    );
}

/// A new listener watches every run Core holds, which the one before told
/// of and which had not exited (`docs/design/protocol.md`, change 4).
#[test]
fn a_new_listener_watches_the_programs_core_holds() {
    let mut rig = Rig::new();
    let exits = |rig: &mut Rig, watch, pid| {
        let exited = Item::ProcessExited(program(pid));
        rig.item(Peer::Listener, watch, exited).nothing();
    };
    let watch = rig.listening();
    tells_of(&mut rig, watch, 60);
    tells_of(&mut rig, watch, 70);
    exits(&mut rig, watch, 60);
    let first_listener = rig.generation(Peer::Listener);
    rig.step(Input::PipeEnded(first_listener)).nothing();
    assert_eq!(rig.pass(Duration::ZERO), ["ask Supervisor Serve Listener"]);
    assert_eq!(starts(&mut rig), opening(first(), &[program(70)]));
    let watch = rig.asked[rig.asked.len() - 2].1;
    exits(&mut rig, watch, 70);
    let second_listener = rig.generation(Peer::Listener);
    rig.step(Input::PipeEnded(second_listener)).nothing();
    assert_eq!(
        rig.pass(Duration::from_secs(1)),
        ["ask Supervisor Serve Listener"]
    );
    assert_eq!(starts(&mut rig), opening(first(), &[]));
    let ended = |listener| Decision::Ended(Peer::Listener, listener);
    assert_eq!(
        rig.decisions,
        [ended(first_listener), ended(second_listener)]
    );
}

/// A program told of just before its listener ends, whose record is made
/// in turn behind a job that waits, is in the next listener's watch,
/// written by the job at its start: the ended listener is sent none.
#[test]
fn a_program_told_of_as_its_listener_ends_is_watched_by_the_next() {
    let mut rig = Rig::new();
    let watch = rig.listening();
    rig.up(APP);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let item = Item::Process(ProcessKey::Run(program(60)));
    rig.item(Peer::Listener, watch, item).nothing();
    rig.step(Input::PipeEnded(rig.generation(Peer::Listener)))
        .nothing();
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    assert_eq!(rig.pass(Duration::ZERO), ["ask Supervisor Serve Listener"]);
    assert_eq!(starts(&mut rig), opening(first(), &[program(60)]));
}

/// Each kind of item belongs to one kind of request: an outpost's watch
/// carries events only, so its `Process` or `Ready` is a broken message,
/// logged and taken by nothing.
#[test]
fn an_item_its_request_does_not_carry_is_refused() {
    let (mut rig, follow) = super::focus::rig();
    super::focus::first(&mut rig, follow);
    let watch = rig.last(super::APP);
    rig.decisions.clear();
    let outpost = rig.generation(super::APP);
    let process = Item::Process(ProcessKey::Run(program(77)));
    rig.item(super::APP, watch, process).nothing();
    rig.item(super::APP, watch, Item::Ready).nothing();
    let malformed = Decision::Malformed(outpost, Some(Malformed::Kind));
    assert_eq!(
        std::mem::take(&mut rig.decisions),
        [malformed.clone(), malformed]
    );
}

/// A found window names the thread that owns it, which a reader reads with
/// the window: a tell whose found window names thread 0 is a broken
/// message, refused as it arrives, not a tell with no window.
#[test]
fn an_event_whose_found_window_names_no_thread_is_refused() {
    let (mut rig, follow) = super::focus::rig();
    super::focus::first(&mut rig, follow);
    rig.decisions.clear();
    let listener = rig.generation(Peer::Listener);
    let mut threadless = fixtures::tell(EventKind::UiaFocus, 9);
    let TellWindow::Found(facts) = &mut threadless.window else {
        unreachable!("a UI Automation focus's fixture names its window");
    };
    facts.window.thread = 0;
    rig.item(Peer::Listener, follow, Item::Event(Box::new(threadless)))
        .nothing();
    assert_eq!(
        std::mem::take(&mut rig.decisions),
        [Decision::Malformed(listener, Some(Malformed::Window))]
    );
}

/// An event whose payload is not the one its kind brings is a broken
/// message, refused as it arrives, whichever follow carries it.
#[test]
fn an_event_whose_payload_disagrees_with_its_kind_is_refused() {
    let (mut rig, follow) = super::focus::rig();
    super::focus::first(&mut rig, follow);
    rig.decisions.clear();
    let listener = rig.generation(Peer::Listener);
    let bare = fixtures::tell(EventKind::UiaNotification, 9);
    rig.item(Peer::Listener, follow, Item::Event(Box::new(bare)))
        .nothing();
    assert_eq!(
        std::mem::take(&mut rig.decisions),
        [Decision::Malformed(listener, Some(Malformed::Kind))]
    );
}
