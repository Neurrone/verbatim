//! Requests of the front entry and of records, each with its one ending,
//! and the held views.

use crate::Drain;
use crate::commands::Pressed;
use std::marker::PhantomData;
use std::time::Duration;

use verbatim_model::objects::FollowGroup;
use verbatim_model::{HANDLING_DEADLINE, UtteranceId};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::PropertyReads;
use verbatim_protocol::peer::batch::{
    Candidates, Done, MAX_NODES, Malformed, Relation, Results, StepOutcome, Subject,
};
use verbatim_protocol::peer::fixtures::focus_subject;
use verbatim_protocol::peer::{
    Checked, Id, Keeper, NoPlace, NodeRef, NotRead, Outcome, Plan, RequestNumber,
    ToAssignedOutpost, Unanswered, WINDOW, fixtures, step,
};
use verbatim_protocol::peer::{ListenerTell, UiaFocusTell};

use super::Did;
use super::{
    APP, OTHER, Rig, activated, ask, at, baseline, caret_key, caret_read, commit, ids, just_under,
    plan, says, unheld, watch, watches,
};
use crate::machinery::reducer::CHECK;
use crate::probe::{self, Job, Nothing, Woke};
use crate::{
    AppOutpost, Clipboard, Cx, Decision, Defect, Effect, GaveUp, Input, Peer, PlanFault, Speech,
    SpeechProgress, ToChild, WatchEnd, WorkDone,
};
use verbatim_protocol::peer::fixtures::Of;

/// The read of `node`.
fn read(node: u64) -> StepOutcome {
    let read = fixtures::node_read(node, 1, PropertyReads::default());
    StepOutcome::Done(Done::Read(read))
}

/// The answer of a read of one node, which it brings.
pub(super) fn found(node: u64) -> Outcome<Results> {
    let steps = vec![read(node)];
    super::answered(steps)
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
fn act(node: &NodeRef) -> step::Activate {
    let subject = match node {
        NodeRef::Uia(element) => {
            Subject::<verbatim_protocol::peer::UiaNodeRef>::from(element).into()
        }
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
        &["Late(RequestNumber(6))"] as &[&str],
        &["Late(RequestNumber(6))"] as &[&str],
        &["Late(RequestNumber(6))"] as &[&str],
        &[
            "Malformed(PeerGeneration(RequestNumber(4)), Some(Kind))",
            "Late(RequestNumber(6))",
        ] as &[&str],
        &["Late(RequestNumber(6))"] as &[&str],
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
        [
            "Malformed(PeerGeneration(RequestNumber(4)), Some(StepCount))",
            "Malformed(PeerGeneration(RequestNumber(4)), None)"
        ]
    );
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
}

/// Each brings an object, which its reader lets go of only once Core has
/// counted the message.
#[test]
fn a_message_that_is_late_or_does_not_decode_is_counted() {
    // What each pass logs, in order.
    let mut each_logged = [
        &[
            "Ended(Listener, PeerGeneration(RequestNumber(2)))",
            "Late(RequestNumber(6))",
        ] as &[&str],
        &["Malformed(PeerGeneration(RequestNumber(4)), None)"] as &[&str],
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
    let number = rig.last(APP);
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
    let late = format!("Late({number:?})");
    assert_eq!(
        rig.decided(),
        ["Ended(Listener, PeerGeneration(RequestNumber(2)))", &late]
    );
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
    assert_eq!(
        rig.decided(),
        ["Ended(Listener, PeerGeneration(RequestNumber(2)))"]
    );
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
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(4)))",
            "Exited(PeerGeneration(RequestNumber(4)), Deliberate(PipeClosed))",
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(6)))"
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
    let mut each_logged = [&["Aborted(RequestNumber(11))"] as &[&str], &[], &[]].into_iter();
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
    let tell = UiaFocusTell {
        checked: Checked {
            keyboard_focus: Some(Ok(false)),
            ..fixtures::checked()
        },
        ..fixtures::focus(1)
    };
    rig.heard(ListenerTell::UiaFocus(tell)).nothing();
    assert_eq!(rig.decided(), ["Refused(NoKeyboardFocus)"]);
    assert!(!rig.reducer.core().focus_waits());
}

#[test]
fn a_caret_watch_asked_behind_a_command_is_never_sent() {
    let mut rig = reading(watches);
    unheld(&mut rig, says("later")).nothing();
    let did = ["keys held 1", "say Withdrawn", "say later"];
    assert_eq!(rig.answer(APP, caret_read()), did);
    let aborted = Decision::Aborted(fixtures::request(11));
    assert_eq!(rig.decided(), super::lines(&[aborted]));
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
    assert_eq!(rig.decided(), ["Aborted(RequestNumber(11))"]);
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
    assert_eq!(
        rig.decided(),
        ["Ended(Listener, PeerGeneration(RequestNumber(2)))"]
    );
}

#[test]
fn a_records_request_wakes_it_with_each_ending() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(call(&mut rig), ["ask 40 Activate"]);
    rig.answer(APP, activated()).nothing();
    assert_eq!(rig.woke(), [Woke::Answered]);
    assert_eq!(call(&mut rig), ["ask 40 Activate"]);
    rig.answer(APP, Outcome::NotThere).nothing();
    assert_eq!(rig.woke(), [unanswered(Unanswered::NotThere)]);
    assert_eq!(call(&mut rig), ["ask 40 Activate"]);
    assert_eq!(
        rig.pass(HANDLING_DEADLINE),
        ["cancel 40 Withdrawn", "launch Listener"]
    );
    assert_eq!(rig.woke(), [unanswered(Unanswered::NotResponding)]);
    assert_eq!(call(&mut rig), ["ask 40 Activate"]);
    let outpost = rig.generation(APP);
    assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
    let serves = ["open 40", "launch Outpost"];
    assert_eq!(rig.pass(Duration::ZERO), serves);
    assert_eq!(rig.woke(), [unanswered(Unanswered::ReaderEnded)]);
    assert_eq!(
        rig.decided(),
        [
            "Ended(Listener, PeerGeneration(RequestNumber(2)))",
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(4)))",
            "Exited(PeerGeneration(RequestNumber(4)), Deliberate(PipeClosed))"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// A record's request waits for its reader to start as a job's does, and
/// ends unsent by its own endings alone.
#[test]
fn a_records_request_waiting_for_its_reader_is_sent_at_its_ready() {
    let mut rig = Rig::new();
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    call(&mut rig).nothing();
    rig.goes_to(&[2]);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Activate"]);
    rig.answer(APP, activated()).nothing();
    assert_eq!(rig.woke(), [Woke::Answered]);
}

#[test]
fn a_records_request_dropped_or_out_of_time_before_its_reader_starts_is_never_sent() {
    // What each pass logs, in order.
    let mut each_logged = [&[], &["Ended(Listener, PeerGeneration(RequestNumber(2)))", "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(4)))"] as &[&str]].into_iter();
    for dropped in [true, false] {
        let mut rig = Rig::new();
        assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
        call(&mut rig).nothing();
        if dropped {
            rig.change(|core| core.features.probe.keep_call(None))
                .nothing();
            assert_eq!(rig.woke(), []);
        } else {
            // The outpost, not launched by then, is given up and run again.
            let again = ["launch Listener", "open 40", "launch Outpost"];
            assert_eq!(rig.pass(HANDLING_DEADLINE), again);
            assert_eq!(rig.woke(), [unanswered(Unanswered::ReaderEnded)]);
        }
        assert_eq!(rig.ready(APP), ["assign 40"]);
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
    }
}

#[test]
fn a_records_request_on_a_hung_window_wakes_it() {
    let hung = [unanswered(Unanswered::NotResponding)];
    let mut rig = Rig::with(&[APP]);
    assert_eq!(call(&mut rig), ["ask 40 Activate"]);
    let refused = rig.last(APP);
    rig.step(Input::RefusedHung(refused)).nothing();
    assert_eq!(rig.woke(), hung);
    assert_eq!(call(&mut rig), ["ask 40 Activate"]);
    rig.hung.push(fixtures::window(1).handle);
    assert_eq!(rig.pass(CHECK), ["cancel 40 Withdrawn"]);
    assert_eq!(rig.woke(), hung);
}

#[test]
fn a_record_that_drops_its_request_cancels_it() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(call(&mut rig), ["ask 40 Activate"]);
    assert_eq!(
        rig.change(|core| core.features.probe.keep_call(None)),
        ["cancel 40 Withdrawn"]
    );
    rig.late().answer(APP, activated()).nothing();
    assert_eq!(rig.woke(), []);
    assert_eq!(rig.decided(), ["Late(RequestNumber(6))"]);
}

/// Has the probe's record watch a node of the application's, by this request.
pub(super) fn watch_node(rig: &mut Rig) -> RequestNumber {
    rig.up(APP);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let node = node(&mut cx).await;
            cx.watch(&node, FollowGroup::Base, probe::watched)
                .keep(|core, watch| core.features.probe.keep_follow(Some(watch)));
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Follow"]);
    rig.last(APP)
}

#[test]
fn an_event_under_the_desktops_watch_reaches_its_job() {
    let mut rig = Rig::listening_with(&[]);
    rig.tell(EventKind::UiaElementSelected, 7).nothing();
    assert_eq!(rig.woke(), []);
    let told = rig.read(|core| core.features.probe.told().to_vec());
    assert_eq!(
        format!("{told:?}"),
        r#"[Happened { kind: UiaElementSelected, to: Some("Id { keeper: Root, number: 7 } of PeerGeneration(RequestNumber(2))") }]"#
    );
}

/// What it is told before then is no ending, and reaches its job.
#[test]
fn a_watchs_ending_alone_is_logged_as_one() {
    let mut rig = Rig::new();
    let watch = watch_node(&mut rig);
    let tell = super::follow_change(EventKind::NameChange, 7);
    rig.followed_pumped(APP, watch, tell).nothing();
    let told = format!("{:?}", rig.reducer.core().features.probe.told());
    assert_eq!(
        told,
        r#"[Happened { kind: UiaPropertyChanged, to: Some("Id { keeper: Root, number: 7 } of PeerGeneration(RequestNumber(4))") }]"#
    );
    assert_eq!(rig.decided(), [""; 0]);
    rig.answer(APP, Outcome::Ended).nothing();
    let ended = Decision::WatchEnded(watch, WatchEnd::Followed);
    assert_eq!(rig.decided(), super::lines(&[ended]));
    assert_eq!(rig.woke(), []);
}

/// It ends once, and a second ending is late.
#[test]
fn a_watch_that_cannot_be_opened_ends_and_is_logged() {
    for (outcome, why) in [
        (
            Outcome::NotResponding,
            WatchEnd::Unanswered(Unanswered::NotResponding),
        ),
        (Outcome::Ended, WatchEnd::Followed),
        (
            Outcome::NotThere,
            WatchEnd::Unanswered(Unanswered::NotThere),
        ),
        (Outcome::Refused, WatchEnd::Refused),
        (activated(), WatchEnd::Unanswered(Unanswered::Malformed)),
    ] {
        let mut rig = Rig::new();
        let watch = watch_node(&mut rig);
        assert_eq!(rig.answer(APP, outcome), [""; 0], "it is not cancelled");
        let mut logged = vec![Decision::WatchEnded(watch, why)];
        if why == WatchEnd::Unanswered(Unanswered::Malformed) {
            let outpost = rig.generation(APP);
            logged.insert(0, Decision::Malformed(outpost, Some(Malformed::Kind)));
        }
        assert_eq!(rig.decided(), super::lines(&logged));
        rig.late().answer(APP, Outcome::Ended).nothing();
        assert_eq!(rig.decided(), super::lines(&[Decision::Late(watch)]));
        assert_eq!(rig.woke(), []);
    }
}

#[test]
fn dropping_a_follow_cancels_it() {
    let mut rig = Rig::new();
    watch_node(&mut rig);
    assert_eq!(
        rig.change(|core| core.features.probe.keep_follow(None)),
        ["cancel 40 Withdrawn"]
    );
    let open = &rig.peers[&rig.generation(APP)].open;
    assert_eq!(open.len(), 0);
}

#[test]
fn a_call_waiting_for_its_reader_is_sent_at_its_ready_unless_dropped() {
    for dropped in [false, true] {
        let mut rig = Rig::new();
        let serves = ["open 40", "launch Outpost"];
        assert_eq!(call(&mut rig), serves, "{dropped}");
        assert_eq!(rig.woke(), []);
        if dropped {
            rig.change(|core| core.features.probe.keep_call(None))
                .nothing();
        }
        let sent: &[&str] = if dropped {
            &["assign 40"]
        } else {
            &["assign 40", "ask 40 Activate"]
        };
        assert_eq!(rig.ready(APP), sent, "{dropped}");
    }
}

/// A node is kept while the job that read it has it, then while a record
/// does, and not after.
#[test]
fn a_reader_keeps_what_core_names_and_nothing_else() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            for _ in 0..2 {
                let node = node(&mut cx).await;
                commit(&mut cx, node);
            }
            ask(cx, APP, 1).await
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Follow", "ask 40 Read"]);
    assert_eq!(rig.keeps(APP), ids(&[1]));
    assert_eq!(
        rig.answer(APP, found(2)),
        ["ask 40 Follow", "ask 40 Activate", "cancel 40 Withdrawn"]
    );
    assert_eq!(rig.keeps(APP), ids(&[2]), "the record names it alone");
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    assert_eq!(
        rig.change(|core| core.commit_focus_fixture(None, fixtures::window(1))),
        ["cancel 40 Withdrawn"]
    );
    assert_eq!(rig.kept(APP), ids(&[]));
}

/// An event's element is kept while its job waits, and not once a newer one
/// replaces it.
#[test]
fn a_waiting_entrys_ids_are_kept_and_a_replaced_ones_are_not() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    rig.tell(EventKind::UiaElementSelected, 1).nothing();
    assert_eq!(rig.kept(Peer::Listener), ids(&[1]));
    rig.tell(EventKind::UiaElementSelected, 2).nothing();
    assert_eq!(rig.kept(Peer::Listener), ids(&[2]));
    assert_eq!(
        rig.decided(),
        ["Replaced(Listener(PeerGeneration(RequestNumber(2))))"]
    );
}

#[test]
fn a_dump_shows_where_the_front_waits_and_every_request_out() {
    let mut rig = Rig::with(&[APP]);
    let before = rig.reducer.dump().requests().to_vec();
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    let dump = rig.reducer.dump();
    let front = dump.front().expect("a job runs");
    assert_eq!(front.job(), "probe");
    assert_eq!(front.at().file(), super::RIG_FILE, "it waits in `ask`");
    let mut requests = dump.requests().to_vec();
    requests.retain(|number| !before.contains(number));
    assert_eq!(requests, [rig.last(APP)]);
}

/// Its job goes on, and has a copy until the second read.
#[test]
fn dropping_the_last_copy_frees_an_object() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let first = node(&mut cx).await;
            let copy = first.clone();
            drop(first);
            node(&mut cx).await;
            drop(copy);
            ask(cx, APP, 1).await
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Read"]);
    assert_eq!(rig.keeps(APP), ids(&[1]));
    assert_eq!(rig.answer(APP, found(2)), ["ask 40 Activate"]);
    assert_eq!(rig.keeps(APP), ids(&[]));
}

#[test]
fn dropping_a_whole_answer_frees_what_it_brought() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let mut plan = Plan::new();
            for _ in 0..2 {
                let read =
                    step::Read::<Nothing>::of(focus_subject::<verbatim_protocol::peer::NodeRef>());
                plan.add(read.with_node());
            }
            let answers = cx.ask(&at(APP, 1), plan).await;
            node(&mut cx).await;
            drop(answers);
            ask(cx, APP, 1).await
        }),
        ["ask 40 Read Read"]
    );
    let steps = vec![read(1), read(2)];
    assert_eq!(rig.answer(APP, super::answered(steps)), ["ask 40 Read"]);
    assert_eq!(rig.keeps(APP), ids(&[1, 2]));
    assert_eq!(rig.answer(APP, found(3)), ["ask 40 Activate"]);
    assert_eq!(rig.keeps(APP), ids(&[]));
}

/// The record takes another while a job still acts on the first.
#[test]
fn an_object_stays_while_a_job_uses_it_though_its_record_replaced_it() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let first = node(&mut cx).await;
            commit(&mut cx, first);
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Follow"]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let first = cx.read(|core| core.focus().node());
            let first = first.expect("the record keeps it");
            let second = node(&mut cx).await;
            commit(&mut cx, second);
            let mut question = first.plan();
            question
                .about_action(|subject| step::Activate { subject })
                .expect("the focus has an action");
            let _ = cx.ask_focus(question).await;
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(
        rig.answer(APP, found(2)),
        ["ask 40 Follow", "ask 40 Activate", "cancel 40 Withdrawn"]
    );
    assert_eq!(rig.named, ids(&[1]));
    assert_eq!(rig.keeps(APP), ids(&[1, 2]));
    rig.answer(APP, activated()).nothing();
    assert_eq!(rig.kept(APP), ids(&[2]));
}

/// Two elements of one watch are never taken for one.
#[test]
fn one_question_names_the_elements_of_two_events() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.tell(EventKind::UiaElementSelected, 1).nothing();
    rig.tell(EventKind::UiaElementSelected, 2).nothing();
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let elements = cx.read(|core| core.features.probe.elements().to_vec());
            let mut plan = Plan::new();
            for element in &elements {
                plan.add(step::Activate {
                    subject: Subject::<verbatim_protocol::peer::UiaNodeRef>::token(
                        element.0.clone(),
                        verbatim_protocol::peer::SubjectSeal::fixture(),
                    )
                    .into(),
                });
            }
            let _ = cx.ask(&elements[0].0, plan).await;
            Ok(())
        }),
        ["ask Listener Activate Activate"]
    );
    assert_eq!(rig.named, ids(&[1, 2]));
}

/// A question about the new focus also names the old focus's ancestors.
#[test]
fn a_question_is_judged_by_the_window_of_what_it_is_about() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let node = node(&mut cx).await;
            let (mut plan, _) = plan();
            plan.add(act(&node));
            let _ = cx.ask(&at(APP, 2), plan).await;
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Activate Activate"]);
    assert_eq!(rig.named, ids(&[1]));
    assert_eq!(rig.judged, Some(fixtures::window(2).handle));
}

/// The id of what another reader keeps.
fn elsewhere() -> Id {
    Id::mint(Keeper::Elsewhere, 0)
}

/// Both readers gave their node the same id.
#[test]
fn a_question_can_mention_another_readers_object() {
    let mut rig = Rig::with(&[APP, OTHER]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let first = node(&mut cx).await;
            let second = node_of(&mut cx, OTHER).await;
            let which = step::IsOneOf {
                subject: focus_subject(),
                candidates: Candidates::Equal(first, vec![second]),
            };
            let _ = cx.ask(&at(OTHER, 1), which).await;
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 50 Read"]);
    assert_eq!(rig.answer(OTHER, found(1)), ["ask 50 IsOneOf"]);
    assert_eq!(rig.named, [vec![elsewhere()], ids(&[1])].concat());
}

/// An application's node is named first, in a window of its own.
#[test]
fn a_question_about_the_desktop_is_judged_by_what_its_own_reader_keeps() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.tell(EventKind::UiaElementSelected, 7).nothing();
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let node = node(&mut cx).await;
            let elements = cx.read(|core| core.features.probe.elements().to_vec());
            let mut plan = Plan::new();
            plan.add(act(&node));
            plan.add(step::Activate {
                subject: Subject::<verbatim_protocol::peer::UiaNodeRef>::token(
                    elements[0].0.clone(),
                    verbatim_protocol::peer::SubjectSeal::fixture(),
                )
                .into(),
            });
            let _ = cx.ask(crate::machinery::thing::Thing::plain(), plan).await;
            Ok(())
        }),
        ["ask 40 Read"]
    );
    let read = fixtures::node_read(1, 2, PropertyReads::default());
    let steps = vec![StepOutcome::Done(Done::Read(read))];
    assert_eq!(
        rig.answer(APP, super::answered(steps)),
        ["ask Listener Activate Activate"]
    );
    assert_eq!(rig.named, [vec![elsewhere()], ids(&[7])].concat());
    assert_eq!(rig.judged, Some(fixtures::window(1).handle));
}

/// Two reads find one object under one id.
#[test]
fn an_id_that_arrives_twice_is_held_until_both_its_references_go() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let earlier = node(&mut cx).await;
            let later = node(&mut cx).await;
            let _ = cx.ask(&later, act(&later)).await;
            drop(later);
            let _ = cx.ask(&earlier, act(&earlier)).await;
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Read"]);
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Activate"]);
    assert_eq!(rig.answer(APP, activated()), ["ask 40 Activate"]);
    assert_eq!(rig.named, ids(&[1]));
    assert_eq!(rig.keeps(APP), ids(&[1]));
    rig.answer(APP, activated()).nothing();
    assert_eq!(rig.kept(APP), ids(&[]));
}

/// A job's question keeps its objects when the job has no other copy, and so
/// does a watch, until each ends.
#[test]
fn a_question_and_a_watch_keep_what_they_name() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let asked = act(&node(&mut cx).await);
            let _ = cx.ask(&at(APP, 1), asked).await;
            let watched = node(&mut cx).await;
            cx.watch(&watched, FollowGroup::Base, probe::watched)
                .keep(|core, watch| core.features.probe.keep_follow(Some(watch)));
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Activate"]);
    assert_eq!(rig.keeps(APP), ids(&[1]));
    assert_eq!(rig.kept(APP), ids(&[1]));
    assert_eq!(rig.answer(APP, activated()), ["ask 40 Read"]);
    assert_eq!(rig.keeps(APP), ids(&[]));
    assert_eq!(rig.answer(APP, found(2)), ["ask 40 Follow"]);
    assert_eq!(rig.kept(APP), ids(&[2]));
    assert_eq!(
        rig.change(|core| core.features.probe.keep_follow(None)),
        ["cancel 40 Withdrawn"]
    );
    assert_eq!(rig.kept(APP), ids(&[]));
}

/// One full read replaces another unlogged, and so does a third beside them.
#[test]
fn core_logs_once_for_each_run_of_a_reader_that_it_holds_too_many_objects() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let mut held = Vec::new();
            for read in 0..7 {
                let related = step::Related::<Nothing> {
                    subject: focus_subject(),
                    relation: Relation::ControllerFor,
                    set: PhantomData,
                };
                let found = cx.ask(&at(APP, 1), related).await;
                if read == 1 {
                    held.clear();
                }
                held.push(found);
            }
            Ok(())
        }),
        ["ask 40 Related"]
    );
    let nodes = u64::from(MAX_NODES);
    for read in 0..6 {
        let nodes = (0..nodes).map(|node| nodes * read + node);
        let nodes = nodes.map(|node| fixtures::node_read(node, 1, PropertyReads::default()));
        let steps = vec![StepOutcome::Done(Done::Related(nodes.collect()))];
        assert_eq!(rig.answer(APP, super::answered(steps)), ["ask 40 Related"]);
        // Logged once, as the count first passes the most.
        let logged: &[&str] = if read == 4 {
            &["ManyHeld(PeerGeneration(RequestNumber(4)), 16384)"]
        } else {
            &[]
        };
        assert_eq!(rig.decided(), logged, "{read}");
    }
    assert_eq!(
        rig.reducer.dump().held().last().map(|held| held.1),
        Some(5 * 4_096)
    );
}

/// A step naming another plan's step cannot be written: its job gives up
/// before it asks, and Core logs the defect (`docs/design/protocol.md`,
/// change 16).
#[test]
fn a_step_naming_another_plans_is_never_sent() {
    let mut rig = Rig::with(&[APP]);
    rig.defects = vec![Defect::Plan(PlanFault::no_place(NoPlace::OtherPlan))];
    rig.probe(|mut cx: Cx| async move {
        let mut other = Plan::new();
        let read = other.add(step::Read::<crate::probe::Nothing>::of(
            verbatim_protocol::peer::fixtures::focus_subject::<NodeRef>(),
        ));
        let (mut plan, _) = plan();
        plan.add(step::Read::<crate::probe::Nothing>::of(
            verbatim_protocol::peer::Subject::earlier(plan.earlier(&read)?),
        ));
        let got = cx.ask(&at(APP, 1), plan).await;
        cx.say(format!("{:?}", got.map(|_answers| ())));
        Ok(())
    })
    .nothing();
    assert_eq!(rig.defects, []);
    assert_eq!(rig.decided(), ["gave up probe: GaveUp(NoPlace(OtherPlan))"]);
}

#[test]
fn answers_read_through_another_plans_handle_are_a_defect() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let (_, other) = plan();
            let got = cx.ask(&at(APP, 1), plan().0).await;
            let got = got.expect("answered").get(other);
            cx.say(format!("{got:?}"));
            Ok(())
        }),
        ["ask 40 Activate"]
    );
    rig.defects = vec![Defect::Misread(rig.last(APP))];
    assert_eq!(rig.answer(APP, activated()), ["say Err(Failed(Defect))"]);
    assert_eq!(rig.defects, []);
}

/// A commit asks its follow, and then takes the node into its record.
#[test]
fn a_call_may_name_an_id_the_next_change_moves_into_a_record() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let node = node(&mut cx).await;
            commit(&mut cx, node);
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Follow"]);
    assert_eq!(rig.named, ids(&[1]));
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

#[test]
fn an_utterance_queues_the_jobs_of_its_own_marks() {
    let mut rig = Rig::new();
    assert_eq!(
        rig.does(|cx| {
            cx.say_marked(Speech::at_mark(probe::spoken(5)).then("text"))
                .keep(|core, speech| core.features.probe.keep_speech(5, speech));
            cx.say("unawaited");
        }),
        ["say text", "say unawaited"]
    );
    assert_eq!(rig.reducer.dump().utterances(), 1);
    for utterance in [UtteranceId(1), UtteranceId(2)] {
        rig.step(Input::SpeechProgress(SpeechProgress::Mark {
            utterance,
            mark: 0,
            reached: rig.now,
        }))
        .nothing();
        rig.step(Input::SpeechProgress(SpeechProgress::Ended { utterance }))
            .nothing();
    }
    assert_eq!(rig.woke(), [Woke::Spoken(5)]);
    assert_eq!(rig.reducer.dump().utterances(), 0);
}

/// An utterance whose marks' ticket is dropped leaves Core's records at
/// once, so a mark reached later queues nothing and no `Ended` is awaited.
#[test]
fn a_dropped_marks_ticket_removes_its_record() {
    let mut rig = Rig::new();
    assert_eq!(
        rig.does(|cx| drop(cx.say_marked(Speech::at_mark(probe::spoken(5)).then("text")))),
        ["say text"]
    );
    assert_eq!(rig.reducer.dump().utterances(), 0);
    let utterance = UtteranceId(1);
    rig.step(Input::SpeechProgress(SpeechProgress::Mark {
        utterance,
        mark: 0,
        reached: rig.now,
    }))
    .nothing();
    rig.step(Input::SpeechProgress(SpeechProgress::Ended { utterance }))
        .nothing();
    assert_eq!(rig.woke(), []);
    assert_eq!(rig.reducer.dump().utterances(), 0);
}

/// The node a record's read finds is its record's from the job that brings the
/// answer.
#[test]
fn a_records_answer_brings_its_ids() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.does(|cx| {
            let read =
                step::Read::<Nothing>::of(focus_subject::<verbatim_protocol::peer::NodeRef>())
                    .with_node();
            cx.call(&at(APP, 1), read, probe::found)
                .keep(|core, read| core.features.probe.keep_read(read));
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.keeps(APP), ids(&[]));
    rig.answer(APP, found(1)).nothing();
    assert_eq!(rig.keeps(APP), ids(&[1]), "until its job lets it go");
    assert_eq!(rig.woke(), [Woke::Answered]);
    assert_eq!(rig.kept(APP), ids(&[]));
}

/// A request out keeps what it names, though its record names it no more.
#[test]
fn a_records_request_keeps_the_ids_it_names() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let (mut plan, acts) = (Plan::new(), act(&node(&mut cx).await));
            plan.add(acts);
            cx.call(&at(APP, 1), plan, probe::answered)
                .keep(|core, call| core.features.probe.keep_call(Some(call)));
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Activate"]);
    assert_eq!(rig.kept(APP), ids(&[1]));
    assert_eq!(
        rig.change(|core| core.features.probe.keep_call(None)),
        ["cancel 40 Withdrawn"]
    );
    assert_eq!(rig.kept(APP), ids(&[]));
}

/// The record's question alone named the node.
#[test]
fn what_a_job_lets_go_of_ends_before_what_it_asks_next() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let (mut plan, acts) = (Plan::new(), act(&node(&mut cx).await));
            plan.add(acts);
            cx.call(&at(APP, 1), plan, probe::answered)
                .keep(|core, call| core.features.probe.keep_call(Some(call)));
            cx.change(|core| core.features.probe.keep_call(None));
            ask(cx, APP, 1).await
        }),
        ["ask 40 Read"]
    );
    let answer = fixtures::outpost(fixtures::ended(rig.last(APP), found(1)));
    let answer = Input::Outpost(rig.generation(APP), answer);
    let effects = rig.reducer.step(answer, rig.now).into_iter();
    let held = effects.filter_map(|effect| match effect {
        Effect::Send(sending) => match sending.message() {
            ToChild::Assigned(ToAssignedOutpost::Ask(ask)) => Some(ask.held.ids.len()),
            ToChild::Assigned(_) | ToChild::Listener(_) | ToChild::Unassigned(_) => None,
        },
        Effect::Watch(_)
        | Effect::ClosePipe(_)
        | Effect::Launch(..)
        | Effect::Open(..)
        | Effect::EndChild(_)
        | Effect::Say(..)
        | Effect::Profiles(_)
        | Effect::StopAllSpeech
        | Effect::DropStaleSpeech(_)
        | Effect::SendKeys(_)
        | Effect::Press(_)
        | Effect::Check(_)
        | Effect::Work(..)
        | Effect::AbandonWork(_)
        | Effect::Ready
        | Effect::OutpostEnded(..)
        | Effect::Answer(_)
        | Effect::AnswerAfterSpeech(_)
        | Effect::ShowMenu
        | Effect::Exit(_)
        | Effect::Log(..) => None,
    });
    assert_eq!(held.collect::<Vec<_>>(), [1, 0]);
}

/// A job that pumps still has what it read before.
#[test]
fn a_paused_jobs_ids_are_kept() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let node = node(&mut cx).await;
            cx.queue(Job::new("pumped", |cx| ask(cx, APP, 1)));
            cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
            drop(node);
            Ok(())
        }),
        ["ask 40 Read"]
    );
    assert_eq!(rig.answer(APP, found(1)), ["ask 40 Activate"]);
    assert_eq!(rig.keeps(APP), ids(&[1]));
}

/// Has a job read node 1, and then queue a job that waits for another
/// application and one that acts on the node.
fn queues_a_job_about_a_node(rig: &mut Rig) {
    rig.up(APP);
    rig.up(OTHER);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let node = node(&mut cx).await;
            cx.queue(Job::new("between", |cx| ask(cx, OTHER, 1)));
            cx.queue(Job::new("acts", move |mut cx: Cx| async move {
                let got = cx.ask(&node, act(&node)).await;
                cx.say(format!("{got:?}"));
                Ok(())
            }));
            Ok(())
        }),
        ["ask 40 Read"]
    );
    let did = rig.answer(APP, found(1));
    assert_eq!(rig.pumped(did), ["ask 50 Activate"]);
}

#[test]
fn a_queued_job_keeps_the_ids_it_names_until_it_ends() {
    let mut rig = Rig::new();
    queues_a_job_about_a_node(&mut rig);
    assert_eq!(rig.kept(APP), ids(&[1]));
    assert_eq!(
        rig.answer(OTHER, activated()),
        ["say Ok(None)", "ask 40 Activate"]
    );
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    assert_eq!(rig.kept(APP), ids(&[]));
}

/// It runs all the same, and gives up.
#[test]
fn a_queued_jobs_question_is_not_sent_when_the_reader_it_names_ends() {
    let mut rig = Rig::new();
    queues_a_job_about_a_node(&mut rig);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    assert_eq!(
        rig.answer(OTHER, activated()),
        ["say Ok(None)", "say Err(Unanswered(NotThere))"]
    );
    assert_eq!(
        rig.decided(),
        [
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(4)))",
            "Exited(PeerGeneration(RequestNumber(4)), Deliberate(PipeClosed))"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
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
        [
            "Ended(Outpost(ProcessRun { pid: Pid(40), created: 1 }), PeerGeneration(RequestNumber(4)))",
            "Exited(PeerGeneration(RequestNumber(4)), Deliberate(PipeClosed))"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}
