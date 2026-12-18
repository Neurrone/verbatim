//! Requests of the front entry and of records, each with its one ending,
//! and the held views.

mod records;
mod references;
mod released;

use std::time::Duration;

use verbatim_model::HANDLING_DEADLINE;
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::PropertyReads;
use verbatim_protocol::peer::batch::{Done, Results, StepOutcome, Subject};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::{ListenerTell, ReaderUiaFocusTell};
use verbatim_protocol::peer::{
    NodeRef, NotRead, Outcome, ReaderChecked, RequestNumber, Unanswered, WINDOW, fixtures, step,
};

use super::APP;
use super::effects::{at, just_under, plan};
use super::inputs::{
    activated, ask, baseline, caret_key, caret_read, ids, says, unheld, watch, watches,
};
use super::rig::Did;
use super::rig::Rig;
use crate::machinery::reducer::CHECK;
use crate::probe::{self, Nothing, Woke};
use crate::{AppOutpost, Clipboard, Cx, Decision, GaveUp, Input, Peer, WorkDone};
use verbatim_protocol::peer::fixtures::Of;

pub(super) use records::watch_node;

/// The read of `node`.
fn read(node: u64) -> StepOutcome {
    let read = fixtures::node_read(node, 1, PropertyReads::default());
    StepOutcome::Done(Done::Read(read))
}

/// The answer of a read of one node, which it brings.
pub(super) fn found(node: u64) -> Outcome<Results> {
    let steps = vec![read(node)];
    super::inputs::answered(steps)
}

/// Has the application's outpost read a node.
async fn node(cx: &mut Cx) -> NodeRef {
    node_of(cx, APP).await
}

/// Has `app` read a node.
async fn node_of(cx: &mut Cx, app: AppOutpost) -> NodeRef {
    let read =
        step::Read::<Nothing>::of(focus_subject::<verbatim_protocol::peer::NodeRef>()).with_node();
    let found = cx.ask(&at(app, 1), read).await;
    found.expect("read").node
}

/// The act on `node`.
pub(super) fn act(node: &NodeRef) -> step::Activate {
    let subject = match node {
        NodeRef::Uia(element) => Subject::<
            verbatim_protocol::peer::CoreRef<verbatim_protocol::peer::UiaNode>,
        >::from(element)
        .into(),
        NodeRef::Msaa(object) => {
            Subject::<verbatim_protocol::peer::MsaaNodeRef>::from(object).into()
        }
        NodeRef::Window(_) => panic!("a plain window has no action"),
    };
    step::Activate { subject }
}

/// The application's record request, answered by the probe's record.
#[track_caller]
fn call(rig: &mut Rig) -> Did {
    rig.does(move |cx| {
        cx.call(&at(APP, 1), plan().0, probe::answered)
            .keep(|core, call| core.features.probe.keep_call(Some(call)));
    })
}

#[test]
fn every_ending_of_a_request_reaches_the_job_once() {
    // What each pass logs, in order.
    let mut each_logged = [
        &["late 6"] as &[&str],
        &["late 6"] as &[&str],
        &["late 6"] as &[&str],
        &["malformed 4 Some(Kind)", "late 6"] as &[&str],
        &["late 6"] as &[&str],
    ]
    .into_iter();
    for (outcome, said) in [
        (activated(), "say Ok(None)"),
        (Outcome::NotThere, "say NotThere"),
        (Outcome::NotResponding, "say NotResponding"),
        (Outcome::Refused, "say Malformed"),
        // A request whose work failed in its reader, answered as its
        // reader's end is.
        (Outcome::Ended, "say ReaderEnded"),
    ] {
        let mut rig = Rig::with(&[APP]);
        assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
        assert_eq!(rig.answer(APP, outcome), [said]);
        assert_eq!(
            rig.late().answer(APP, activated()),
            [""; 0],
            "an ended request takes nothing more"
        );
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

#[test]
fn an_answer_that_does_not_fit_is_refused_and_its_reader_kept() {
    let mut rig = Rig::with(&[APP]);
    let outpost = rig.generation(APP);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let empty = Results { steps: Vec::new() };
    assert_eq!(rig.answer(APP, Outcome::Result(empty)), ["say Malformed"]);
    rig.step(Input::Undecoded(outpost)).nothing();
    assert_eq!(
        rig.decided(),
        ["malformed 4 Some(StepCount)", "malformed 4 None"]
    );
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
}

/// Each brings an object, which its reader lets go of only once Core has
/// counted the message.
#[test]
fn a_message_that_is_late_or_does_not_decode_is_counted() {
    // What each pass logs, in order.
    let mut each_logged = [
        &["ended Listener 2", "late 6"] as &[&str],
        &["malformed 4 None"] as &[&str],
    ]
    .into_iter();
    let kept = [true, false].map(|late| {
        let mut rig = Rig::with(&[APP]);
        assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
        if late {
            assert_eq!(
                rig.pass(HANDLING_DEADLINE),
                [
                    "say NotResponding",
                    "cancel 40 Withdrawn",
                    "launch Listener"
                ]
            );
            rig.late().answer(APP, found(1)).nothing();
        } else {
            let from = rig.generation(APP);
            let mut answer = fixtures::outpost(fixtures::ended(rig.last(APP), found(1)));
            let of = Of::outpost(&answer);
            assert!(rig.peers.entry(from).or_default().send(&mut answer, of));
            rig.step(Input::Undecoded(from)).nothing();
        }
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
        rig.kept(APP)
    });
    assert_eq!(kept, [ids(&[]), ids(&[])]);
}

#[test]
fn a_request_past_its_due_time_is_cancelled_and_its_late_answer_dropped() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let number = super::rig::number(rig.last(APP));
    rig.pass(just_under(HANDLING_DEADLINE)).nothing();
    assert!(!rig.idle());
    assert_eq!(
        rig.pass(Duration::from_micros(1)),
        [
            "say NotResponding",
            "cancel 40 Withdrawn",
            "launch Listener"
        ]
    );
    rig.late().answer(APP, activated()).nothing();
    // The listener, launched but never ready here, is ended by then too.
    let late = format!("late {number}");
    assert_eq!(rig.decided(), ["ended Listener 2", &late]);
}

#[test]
fn a_chain_of_requests_shares_one_due_time_from_the_first() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx| async move {
            for _ in 0..2 {
                let _ = cx.ask(&at(APP, 1), plan().0).await;
            }
            let unsent = cx.ask(&at(APP, 1), plan().0).await;
            let unsent = format!("{:?}", unsent.map(|_| ()));
            cx.say(unsent);
            Ok(())
        }),
        ["ask 40 Activate"]
    );
    rig.pass(just_under(HANDLING_DEADLINE)).nothing();
    assert_eq!(rig.answer(APP, activated()), ["ask 40 Activate"]);
    assert_eq!(
        rig.pass(Duration::from_micros(1)),
        [
            "say Err(NotResponding)",
            "cancel 40 Withdrawn",
            "launch Listener"
        ]
    );
    assert_eq!(rig.decided(), ["ended Listener 2"]);
}

#[test]
fn the_windows_of_the_requests_out_are_checked_each_half_second() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let number = rig.last(APP);
    for checks in 1..3 {
        rig.pass(CHECK).nothing();
        assert_eq!(rig.checked, vec![vec![number]; checks]);
    }
    rig.hung.push(fixtures::window(1).handle);
    assert_eq!(
        rig.pass(CHECK),
        ["say NotResponding", "cancel 40 Withdrawn"]
    );
    rig.pass(CHECK * 2).nothing();
    assert_eq!(rig.checked, vec![vec![number]; 3], "none is out");
}

#[test]
fn a_request_refused_as_hung_was_never_sent() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let number = rig.last(APP);
    assert_eq!(rig.step(Input::RefusedHung(number)), ["say NotResponding"]);
}

#[test]
fn a_question_to_a_reader_that_waits_to_be_run_again_ends_at_once() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    assert_eq!(rig.pass(Duration::ZERO), ["open 40", "launch Outpost"]);
    // The second failure's replacement waits a second.
    rig.launch_failed(rig.generation(APP)).nothing();
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["say ReaderEnded"]);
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

/// The running job `script` of a held key, which first reads the caret.
fn reading<F: Future<Output = Result<(), GaveUp>> + 'static>(
    script: impl FnOnce(Cx) -> F + Send + 'static,
) -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    rig.focus_app();
    assert_eq!(caret_key(&mut rig, script), ["ask 40 Caret"]);
    rig
}

#[test]
fn a_command_alone_ends_a_caret_pass() {
    type Arrives = fn(&mut Rig) -> Did;
    // What each pass logs, in order.
    let mut each_logged = [&["aborted 11"] as &[&str], &[], &[]].into_iter();
    let arrivals: [(Arrives, _); 3] = [
        (|rig| unheld(rig, says("later")), Some("say later")),
        // A focus waits for the next pass, which sees it
        // (`editableText.py` 97).
        (|rig| rig.tell(EventKind::UiaFocus, 1), None),
        (|rig| rig.tell(EventKind::UiaElementSelected, 1), None),
    ];
    for (arrives, by) in arrivals {
        let mut rig = reading(watches);
        assert_eq!(arrives(&mut rig), [""; 0], "a read goes on");

        let mut rig = reading(watches);
        let did = ["keys held 1", "ask 40 Caret"];
        assert_eq!(rig.answer(APP, caret_read()), did);
        let took = arrives(&mut rig);
        match by {
            Some(then) => assert_eq!(took, ["say Withdrawn", then, "cancel 40 Withdrawn"]),
            None => assert_eq!(took, [""; 0]),
        }
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

/// NVDA drops a UI Automation focus whose element has no keyboard focus as
/// it arrives, before it is queued (`UIAHandler/__init__.py` 902 to 917), so
/// `isPendingEvents("gainFocus")`, which ends a caret wait at its next pass
/// (`editableText.py` 97), never counts it: it never waits.
#[test]
fn a_focus_the_focus_job_would_drop_ends_no_caret_watch() {
    let mut rig = reading(watches);
    let did = ["keys held 1", "ask 40 Caret"];
    assert_eq!(rig.answer(APP, caret_read()), did);
    let tell = ReaderUiaFocusTell {
        checked: ReaderChecked {
            keyboard_focus: Some(Ok(false)),
            ..fixtures::checked()
        },
        ..fixtures::focus(1)
    };
    rig.heard(ListenerTell::UiaFocus(tell)).nothing();
    assert_eq!(rig.decided(), ["refused NoKeyboardFocus"]);
    assert!(!rig.reducer.core().focus_waits());
}

#[test]
fn a_caret_watch_asked_behind_a_command_is_never_sent() {
    let mut rig = reading(watches);
    unheld(&mut rig, says("later")).nothing();
    let did = ["keys held 1", "say Withdrawn", "say later"];
    assert_eq!(rig.answer(APP, caret_read()), did);
    let aborted = Decision::Aborted(fixtures::request(11));
    assert_eq!(rig.decided(), super::effects::lines(&[aborted]));
}

/// The question is no watch, so the waiting command does not end it.
#[test]
fn a_job_may_ask_again_after_its_caret_watch_ended() {
    let mut rig = reading(|mut cx| async move {
        let from = baseline(&mut cx).await;
        watch(&mut cx, from).await;
        let _ = cx.blocking(Clipboard::read()).await;
        ask(cx, APP, 1).await
    });
    assert_eq!(
        rig.answer(APP, caret_read()),
        ["keys held 1", "ask 40 Caret"]
    );
    assert_eq!(
        unheld(&mut rig, says("later")),
        ["say Withdrawn", "work ReadClipboard", "cancel 40 Withdrawn"]
    );
    let work = rig.work.expect("work began");
    assert_eq!(
        rig.step(Input::worked(work, Some(WorkDone::Read(None)))),
        ["ask 40 Activate"]
    );
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)", "say later"]);
    assert_eq!(rig.decided(), ["aborted 11"]);
}

#[test]
fn a_job_that_asks_on_after_its_due_time_finishes() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx| async move {
            for _ in 0..2 {
                let _ = cx.ask(&at(APP, 1), plan().0).await;
            }
            ask(cx, APP, 1).await
        }),
        ["ask 40 Activate"]
    );
    rig.pass(just_under(HANDLING_DEADLINE)).nothing();
    assert_eq!(
        rig.pass(Duration::from_micros(1)),
        [
            "say NotResponding",
            "cancel 40 Withdrawn",
            "launch Listener"
        ]
    );
    assert_eq!(rig.decided(), ["ended Listener 2"]);
}

/// A reader with nothing asked of it hears how far Core is once its window
/// is full.
#[test]
fn a_full_window_is_acknowledged() {
    let mut rig = Rig::new();
    // It sends events alone.
    rig.deaf.insert(rig.generation(Peer::Listener));
    rig.listening();
    // Each event's job runs, and lets its element go, before the next.
    for number in 1..WINDOW {
        rig.tell_pumped(EventKind::UiaElementSelected, number)
            .nothing();
    }
    assert_eq!(
        rig.tell(EventKind::UiaElementSelected, WINDOW),
        ["held view Listener"]
    );
    let side = &rig.peers[&rig.generation(Peer::Listener)];
    let kept = format!("{:?}", side.kept);
    assert_eq!(
        kept,
        "{Id { keeper: Root, number: 62 }: Position(63), Id { keeper: Root, number: 63 }: Position(64), Id { keeper: Root, number: 64 }: Position(65)}",
        "the record names the probe's last two, and the last, whose job waits for its pump"
    );
}

/// An ask the shell refuses to send tells the reader nothing.
#[test]
fn a_full_window_is_acknowledged_after_an_ask_refused_as_hung() {
    let mut rig = Rig::new();
    // It sends events alone.
    rig.deaf.insert(rig.generation(Peer::Listener));
    rig.listening();
    for number in 1..WINDOW {
        rig.tell(EventKind::UiaElementSelected, number).nothing();
    }
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let elements = cx.read(|core| core.features.probe.elements().to_vec());
            let _ = cx.ask(&elements[0].0, plan().0).await;
            Ok(())
        }),
        ["ask Listener Activate"]
    );
    let refused = rig.last(Peer::Listener);
    rig.step(Input::RefusedHung(refused)).nothing();
    assert_eq!(
        rig.tell(EventKind::UiaElementSelected, WINDOW),
        ["held view Listener"]
    );
}

async fn copy(mut cx: Cx) -> Result<(), GaveUp> {
    let copied = cx.blocking(Clipboard::write("text".to_owned())).await;
    cx.say(format!("{copied:?}"));
    Ok(())
}

#[test]
fn blocking_work_answers_its_job() {
    for (ending, said) in [
        (Some(WorkDone::Written(())), "say Ok(())"),
        (None, "say Err(NotStarted)"),
    ] {
        let mut rig = Rig::new();
        assert_eq!(rig.probe(copy), ["work WriteClipboard(\"text\")"]);
        rig.pass(just_under(HANDLING_DEADLINE)).nothing();
        let work = rig.work.expect("work began");
        assert_eq!(rig.step(Input::worked(work, ending)), [said]);
    }
}

/// A request's failure as the probe's record is woken with it.
fn unanswered(why: Unanswered) -> Woke {
    Woke::Unanswered(NotRead::Unanswered(why))
}

/// Core awaits each request its peers hold open, and no other.
fn requests_agree(rig: &Rig, case: &str) {
    let core: std::collections::BTreeSet<RequestNumber> =
        rig.reducer.dump().requests().iter().copied().collect();
    let peers = rig
        .peers
        .values()
        .flat_map(|side| side.open.iter().copied());
    assert_eq!(core, peers.collect(), "{case}");
}

/// Through a watch opened, an answer, a cancel and a reader's end.
#[test]
fn core_and_its_peers_agree_on_the_requests_out() {
    let mut rig = Rig::new();
    watch_node(&mut rig);
    requests_agree(&rig, "a follow open");
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    requests_agree(&rig, "an ask out");
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    requests_agree(&rig, "answered");
    assert_eq!(
        rig.change(|core| core.features.probe.keep_follow(None)),
        ["cancel 40 Withdrawn"]
    );
    requests_agree(&rig, "the follow cancelled");
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let generation = rig.generation(APP);
    let ended = rig.step(Input::PipeEnded(generation));
    assert_eq!(ended, ["close gone", "say ReaderEnded"]);
    // Its process, and what it held open, are gone.
    rig.peers.remove(&generation);
    requests_agree(&rig, "its reader ended");
    assert_eq!(
        rig.decided(),
        ["ended 40 4", "exited 4 Deliberate(PipeClosed)"]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}
