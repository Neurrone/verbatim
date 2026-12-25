//! A focus whose reader ended: kept, then attached again at the new one.

use crate::tests::inputs::NodeRead;
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{
    Id, Keeper, ListenerTell, NodeWindow, Outcome, ProcessKey, ProgramOf, ReaderNodeRef, ReaderRef,
    ReaderTold, ServedBy, fixtures, step,
};

use super::{Held, ended, entered, gained, held, judged, keeps_a_call, kept, live, stops_at};
use crate::features::FocusSlot;
use crate::tests::inputs::{control, first, focuses, gains, hears, identified, reacted, refinds};
use crate::tests::rig::{Did, Rig};
use crate::tests::things::asks;
use crate::tests::{APP, OTHER};
use crate::{Input, Peer, Thing, probe};

/// A question about a node of a reader whose pipe is closed is answered
/// as about a node not there, the same while its child has not exited and
/// once it has; a question about its program waits for the next run.
#[test]
fn a_question_about_a_node_of_a_closed_reader_is_not_there_before_and_after_its_exit() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let node = rig
        .read(|core| core.focus().node())
        .expect("the focus was found");
    let outpost = rig.generation(APP);
    rig.lingering.insert(outpost);
    assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
    let about = Thing::from(node.test_node());
    assert_eq!(asks(&mut rig, about.clone()), ["say Err(NotThere)"]);
    let program = crate::tests::effects::at(APP, 1);
    let waits = asks(&mut rig, Thing::from(&program));
    assert_eq!(waits, ["say Err(ReaderEnded)"]);
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    rig.step(Input::Exited(outpost, closed)).nothing();
    let runs = ["open 40", "launch Outpost"];
    assert_eq!(rig.pass(std::time::Duration::ZERO), runs);
    assert_eq!(asks(&mut rig, about), ["say Err(NotThere)"]);
    assert_eq!(
        rig.decided(),
        [
            "ended 40 6",
            "watch 10 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn the_end_of_the_focuss_reader_detaches_it_and_keeps_its_ancestry() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    keeps_a_call(&mut rig);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    assert_eq!(
        rig.pass(std::time::Duration::ZERO),
        ["open 40", "launch Outpost"]
    );
    let detached = Held {
        detached: true,
        node: None,
        ..live(2, None, &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), detached);
    // The focus's watch and the late call were the application's.
    assert_eq!(rig.woke(), [probe::Woke::Unanswered(ended())]);
    assert_eq!(
        rig.decided(),
        [
            "ended 40 6",
            "watch 10 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

#[test]
fn after_a_detach_a_focus_in_the_same_window_meets_the_kept_ancestors() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    assert_eq!(
        rig.pass(std::time::Duration::ZERO),
        ["open 40", "launch Outpost"]
    );
    // The new outpost reports another element focused, so the focus stays
    // detached.
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    refinds(&mut rig, 9, 1).nothing();
    let did = gains(&mut rig, 4, (&[], ReaderCrossingWalkEnd::Before(1)), 4);
    assert_eq!(rig.until, Some(stops_at(&[1, 2, 3])));
    assert_eq!(
        did,
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "drop stale 1",
            "say c4"
        ]
    );
    assert_eq!(held(&mut rig), live(3, Some(4), &[4, 2, 3]));
    assert_eq!(reacted(&mut rig), [gained(4, true)]);
    assert_eq!(
        rig.decided(),
        [
            "ended 40 6",
            "watch 10 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// The focus's outpost ends and is run again, and the new outpost is up.
fn rerun(rig: &mut Rig) {
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    assert_eq!(
        rig.pass(std::time::Duration::ZERO),
        ["open 40", "launch Outpost"]
    );
}

/// The user stays in one field across its outpost's end: the new outpost
/// reports it focused, and the focus is live again under a new commit's
/// number, watched, with nothing said.
#[test]
fn a_detached_focus_is_attached_again_silently_at_its_programs_new_outpost() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    rerun(&mut rig);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    assert_eq!(refinds(&mut rig, 1, 1), ["ask 40 Follow"]);
    assert_eq!(held(&mut rig), live(3, Some(1), &[1, 2, 3]));
    assert_eq!(reacted(&mut rig), []);
    assert_eq!(rig.read(|core| core.focus().kept_ids()), [None, None]);
    assert_eq!(
        rig.decided(),
        [
            "ended 40 6",
            "watch 10 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// The focus's outpost ends while the focus job asks it for its focus: the
/// focus is committed with no node, as its reader ended, and its program's
/// new outpost attaches it again silently, as it does a focus detached
/// after its commit. A restarted Core starts as this one does, with no
/// focus, so this is also the outcome of a restart's first focus read whose
/// outpost ends unanswered (`books/dev/src/reference/adr/0010-the-guardian.md`).
#[test]
fn a_focus_committed_as_its_outpost_ends_is_attached_at_the_new_outpost() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let walked = hears(&mut rig, 1, 1, &[2, 3], ReaderCrossingWalkEnd::Exhausted);
    assert_eq!(walked, ["ask 40 Read"]);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        [
            "close gone",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
        ]
    );
    assert_eq!(
        rig.pass(std::time::Duration::ZERO),
        ["open 40", "launch Outpost"]
    );
    let detached = Held {
        detached: true,
        node: None,
        ..live(2, None, &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), detached);
    // The commit is told as any is.
    assert_eq!(
        reacted(&mut rig),
        [entered(3), entered(2), gained(1, false)]
    );
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    assert_eq!(refinds(&mut rig, 1, 1), ["ask 40 Follow"]);
    assert_eq!(held(&mut rig), live(3, Some(1), &[1, 2, 3]));
    // Attached silently.
    assert_eq!(reacted(&mut rig), []);
    assert_eq!(
        rig.decided(),
        ["ended 40 6", "exited 6 Deliberate(PipeClosed)"]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// A restart's likelier sequence: Core starts with no outpost, so the
/// focus job waits for the one its first focus read launches, which ends
/// before it is ready. The focus is committed with no node and its name as
/// the listener read it is spoken; the program's next outpost attaches it
/// again silently, the outcome
/// `books/dev/src/reference/adr/0010-the-guardian.md` states.
#[test]
fn a_first_focus_whose_outpost_ends_before_it_is_ready_is_attached_at_the_next() {
    let mut rig = Rig::listening_with(&[]);
    assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
    let walked = hears(&mut rig, 1, 1, &[2, 3], ReaderCrossingWalkEnd::Exhausted);
    assert_eq!(walked, ["open 40", "launch Outpost"]);
    assert_eq!(
        rig.launch_failed(rig.generation(APP)),
        ["work FocusWindow(Foreground)", "stop all speech", "say c1"]
    );
    assert_eq!(
        rig.pass(std::time::Duration::ZERO),
        ["open 40", "launch Outpost"]
    );
    let detached = Held {
        detached: true,
        node: None,
        ..live(2, None, &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), detached);
    assert_eq!(
        reacted(&mut rig),
        [entered(3), entered(2), gained(1, false)]
    );
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    assert_eq!(refinds(&mut rig, 1, 1), ["ask 40 Follow"]);
    assert_eq!(held(&mut rig), live(3, Some(1), &[1, 2, 3]));
    // Attached silently.
    assert_eq!(reacted(&mut rig), []);
    assert_eq!(rig.decided(), ["ended 40 8"]);
}

/// Another element focused, or a read that fails, leaves the focus detached.
#[test]
fn a_detached_focus_another_element_replaced_stays_detached() {
    // What each pass logs, in order.
    let mut each_logged = [
        &[
            "ended 40 6",
            "watch 10 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)",
        ] as &[&str],
        &[
            "ended 40 6",
            "watch 10 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)",
        ] as &[&str],
    ]
    .into_iter();
    let mut each_ended = [
        &["40 Deliberate(PipeClosed)"] as &[&str],
        &["40 Deliberate(PipeClosed)"] as &[&str],
    ]
    .into_iter();
    let detached = Held {
        detached: true,
        node: None,
        ..live(2, None, &[1, 2, 3])
    };
    for answered in [Some(4), None] {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        rerun(&mut rig);
        assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
        match answered {
            Some(other) => refinds(&mut rig, other, 1).nothing(),
            None => rig.answer(APP, Outcome::NotThere).nothing(),
        }
        assert_eq!(held(&mut rig), detached, "{answered:?}");
        assert_eq!(reacted(&mut rig), [], "{answered:?}");
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
        assert_eq!(rig.ended(), each_ended.next().expect("a pass"));
    }
}

/// `window`, as a window of the other application.
fn of_other(mut window: NodeWindow) -> NodeWindow {
    window.process = ServedBy::Process(ProcessKey::Run(OTHER.run()));
    window.program = ProgramOf::Owner(fixtures::program(OTHER.run()));
    window
}

/// The same control as control 1, with its runtime id, in the other
/// application's window 5, read with the node `number`: as the listener
/// reads it, or, with no other property, as its program finds it focused.
fn other_control(number: u64, found: bool) -> NodeRead {
    let read = if found {
        identified(1, 5, crate::sim::no_properties())
    } else {
        control(1, 5)
    };
    let window = read.node.window().map(of_other);
    NodeRead {
        node: ReaderNodeRef::Uia(ReaderRef::sent(Id::mint(Keeper::Root, number), window)),
        ..read
    }
}

/// The listener tells of a UI Automation focus on [`other_control`], by
/// the token 7, while the reattach job waits at the front: the focus job
/// runs once the reattach job's question is withdrawn at the handling
/// deadline, and the listener and the other application answer its reads,
/// with no ancestors.
fn focuses_the_other(rig: &mut Rig) -> Did {
    let mut tell = fixtures::focus(7);
    let window = of_other(fixtures::window(5));
    tell.element = ReaderTold::Element {
        token: ReaderRef::sent(Id::mint(Keeper::Root, 7), Some(window)),
        runtime_id: fixtures::element_key(&[42, 1]),
    };
    tell.process = ProcessKey::Run(OTHER.run());
    tell.window = fixtures::window_of_class(5, "RAIL_WINDOW");
    let facts = &mut tell.window;
    for facet in [&mut facts.window, &mut facts.root, &mut facts.root_owner] {
        facet.process = verbatim_model::window::ServingProcess::Process(OTHER.run().pid);
    }
    rig.heard(ListenerTell::UiaFocus(tell)).nothing();
    let mut did = rig.pass(verbatim_model::HANDLING_DEADLINE);
    let ancestry = crate::tests::inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
    let steps = vec![
        StepOutcome::Done(Done::Read(other_control(7, false))),
        StepOutcome::Done(ancestry),
    ];
    let read = crate::tests::inputs::answered(steps);
    did.push(rig.answer(Peer::Listener, read));
    let steps = vec![StepOutcome::Done(Done::Read(other_control(101, true)))];
    did.push(rig.answer(OTHER, crate::tests::inputs::answered(steps)));
    did
}

/// A focus told while the reattach job waits commits only once the job's
/// question is withdrawn, which ends the job: the outpost's late answer,
/// though it reads the element the focus holds once it is detached again,
/// changes nothing. The job holds the front from its read of the focus to
/// its answer, so no commit comes between them.
#[test]
fn a_reattach_answered_after_another_commit_changes_nothing() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.up(OTHER);
    first(&mut rig);
    rerun(&mut rig);
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    let committed = [
        "ask Listener Read Ancestors",
        "cancel 40 Withdrawn",
        "ask 50 Read",
        "ask 50 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c1",
    ];
    assert_eq!(focuses_the_other(&mut rig), committed);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(OTHER))),
        ["close gone"]
    );
    let reruns = ["open 50", "launch Outpost"];
    assert_eq!(rig.pass(std::time::Duration::ZERO), reruns);
    let detached = held(&mut rig);
    assert!(detached.detached);
    rig.late();
    refinds(&mut rig, 1, 1).nothing();
    assert_eq!(held(&mut rig), detached);
    assert_eq!(
        rig.decided(),
        [
            "ended 40 6",
            "watch 12 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)",
            "ended 50 8",
            "watch 28 ended Unanswered(ReaderEnded)",
            "exited 8 Deliberate(PipeClosed)",
            "late 16"
        ]
    );
    assert_eq!(
        rig.ended(),
        ["40 Deliberate(PipeClosed)", "50 Deliberate(PipeClosed)"]
    );
}

#[test]
fn the_end_of_another_reader_leaves_the_focus_as_it_was() {
    // What each pass logs, in order.
    let mut each_logged = [
        &["ended Listener 2", "exited 2 Deliberate(PipeClosed)"] as &[&str],
        &["ended 50 8", "exited 8 Deliberate(PipeClosed)"] as &[&str],
    ]
    .into_iter();
    let mut each_ended = [&[], &["50 Deliberate(PipeClosed)"] as &[&str]].into_iter();
    // The reader that ends, and how it is run again.
    let readers: [(Peer, &[&str]); 2] = [
        (Peer::Listener, &["launch Listener"]),
        (OTHER.peer(), &["open 50", "launch Outpost"]),
    ];
    for (ends, serves) in readers {
        let mut rig = Rig::listening_with(&[APP]);
        rig.up(OTHER);
        first(&mut rig);
        let mut before = held(&mut rig);
        assert_eq!(
            rig.step(Input::PipeEnded(rig.generation(ends))),
            ["close gone"],
            "{ends:?}"
        );
        let passed = rig.pass(std::time::Duration::ZERO);
        assert_eq!(passed, serves, "{ends:?}");
        // The listener's end empties the last queued focus of its element,
        // so no record names an ended generation's id.
        if ends == Peer::Listener {
            before.queued = None;
        }
        assert_eq!(held(&mut rig), before, "{ends:?}");
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
        assert_eq!(rig.ended(), each_ended.next().expect("a pass"));
    }
}

#[test]
fn the_end_of_the_readers_run_leaves_an_unfound_focus_as_it_was() {
    let mut rig = Rig::listening_with(&[APP]);
    let did = gains(&mut rig, 1, (&[2], ReaderCrossingWalkEnd::Exhausted), 9);
    assert_eq!(
        did,
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Read",
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
        ]
    );
    let before = held(&mut rig);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    assert_eq!(
        rig.pass(std::time::Duration::ZERO),
        ["open 40", "launch Outpost"]
    );
    assert_eq!(held(&mut rig), before);
    assert_eq!(
        rig.decided(),
        ["ended 40 6", "exited 6 Deliberate(PipeClosed)"]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// The detach is the peers' job, behind the job that asked, so the handle is
/// carried out of it, as no feature may.
#[test]
fn a_late_result_for_a_detached_focus_is_dropped_and_logged() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let focus = rig.read(|core| core.focus().node());
    let focus = focus.expect("a focus");
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    // The application's reader is run again at once.
    let serves = ["open 40", "launch Outpost"];
    assert_eq!(rig.pass(std::time::Duration::ZERO), serves);
    let detached = Held {
        detached: true,
        node: None,
        ..live(2, None, &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), detached);
    // The question waits for the reader.
    rig.does(move |cx| {
        let mut asked = focus.plan();
        asked
            .about_action(|subject| step::Activate { subject })
            .expect("the focus has an action");
        cx.call_focus(asked, probe::answered)
            .keep_for(FocusSlot::Probe);
    })
    .nothing();
    assert_eq!(
        rig.decided(),
        [
            "ended 40 6",
            "watch 10 ended Unanswered(ReaderEnded)",
            "exited 6 Deliberate(PipeClosed)",
            "not focused Late(Probe)"
        ]
    );
    assert_eq!(held(&mut rig), detached);
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// A detach writes no new commit, so what was kept of it is still of it;
/// attaching it again at the new outpost is a commit.
#[test]
fn a_detach_keeps_the_generation_and_a_reattach_bumps_it() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let one = kept(&mut rig);
    rerun(&mut rig);
    assert!(rig.read(|core| core.focus().detached()));
    assert_eq!(judged(&mut rig, &one), (true, true));
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    assert_eq!(refinds(&mut rig, 1, 1), ["ask 40 Follow"]);
    assert!(!rig.read(|core| core.focus().detached()));
    assert_eq!(judged(&mut rig, &one), (true, false));
    let ended = [
        "ended 40 6",
        "watch 10 ended Unanswered(ReaderEnded)",
        "exited 6 Deliberate(PipeClosed)",
    ];
    assert_eq!(rig.decided(), ended);
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}
