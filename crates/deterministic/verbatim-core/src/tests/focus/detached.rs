//! A focus whose reader ended: kept, then attached again at the new one.

use crate::tests::inputs::NodeRead;
use verbatim_model::window::ServingProcess;
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{
    Id, Keeper, ListenerTell, NodeWindow, Outcome, ProcessKey, ProgramOf, ReaderNodeRef, ReaderRef,
    ReaderTold, ServedBy, fixtures,
};

use super::{Held, ended, entered, gained, held, judged, keeps_a_call, kept, live};
use crate::tests::inputs::{
    control, first, focuses, gains, hears, identified, ids, reacted, refinds,
};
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
            "ended 40.1",
            "watch by request 2 of 40.1 ended Unanswered(ReaderEnded)",
            "exited 40.1 Deliberate(PipeClosed)"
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
            "ended 40.1",
            "watch by request 2 of 40.1 ended Unanswered(ReaderEnded)",
            "exited 40.1 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// The user stays in one field across its outpost's end: the new outpost
/// reports it focused, and the focus is live again under a new commit's
/// number, watched, with nothing said.
#[test]
fn a_detached_focus_is_attached_again_silently_at_its_programs_new_outpost() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let one = kept(&mut rig);
    rig.outpost_ends(APP).nothing();
    // The detach is no commit, and attaching it is one.
    assert_eq!(judged(&mut rig, &one), (true, true));
    assert_eq!(rig.outpost_runs_again(APP), ["ask 40 Read"]);
    assert_eq!(refinds(&mut rig, 1, 1), ["ask 40 Follow"]);
    assert_eq!(judged(&mut rig, &one), (true, false));
    assert_eq!(held(&mut rig), live(3, Some(1), &[1, 2, 3]));
    assert_eq!(reacted(&mut rig), []);
    assert_eq!(rig.read(|core| core.focus().kept_ids()), [None, None]);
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
    let said = ["work FocusWindow(Foreground)", "stop all speech", "say c1"];
    assert_eq!(rig.outpost_ends(APP), said);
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
    assert_eq!(rig.outpost_runs_again(APP), ["ask 40 Read"]);
    assert_eq!(refinds(&mut rig, 1, 1), ["ask 40 Follow"]);
    assert_eq!(held(&mut rig), live(3, Some(1), &[1, 2, 3]));
    // Attached silently.
    assert_eq!(reacted(&mut rig), []);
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
    rig.knows(APP);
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
    assert_eq!(rig.decided(), ["ended 40.1"]);
}

/// Another element focused, or a read that fails, leaves the focus detached.
#[test]
fn a_detached_focus_another_element_replaced_stays_detached() {
    let detached = Held {
        detached: true,
        node: None,
        ..live(2, None, &[1, 2, 3])
    };
    for answered in [Some(4), None] {
        let mut rig = Rig::listening_with(&[APP]);
        first(&mut rig);
        rig.outpost_ends(APP).nothing();
        assert_eq!(rig.outpost_runs_again(APP), ["ask 40 Read"]);
        match answered {
            Some(other) => refinds(&mut rig, other, 1).nothing(),
            None => rig.answer(APP, Outcome::NotThere).nothing(),
        }
        assert_eq!(held(&mut rig), detached, "{answered:?}");
        assert_eq!(reacted(&mut rig), [], "{answered:?}");
    }
}

/// `window`, as a window of the other application, in the top-level window `top`.
fn of_other(mut window: NodeWindow, top: u64) -> NodeWindow {
    window.top_level = fixtures::window(top).handle;
    window.root_owner = window.top_level;
    window.process = ServedBy::Process(ProcessKey::Run(OTHER.run()));
    window.program = ProgramOf::Owner(fixtures::program(OTHER.run()));
    window
}

/// The same control as control 1, with its runtime id, in the other
/// application's window 5, in the top-level window `top`, read with the node `number`: as
/// the listener reads it, or, with no other property, as its program finds it focused.
fn other_control(number: u64, top: u64, found: bool) -> NodeRead {
    let read = if found {
        identified(1, 5, crate::sim::no_properties())
    } else {
        control(1, 5)
    };
    let window = read.node.window().map(|window| of_other(window, top));
    NodeRead {
        node: ReaderNodeRef::Uia(ReaderRef::sent(Id::mint(Keeper::Root, number), window)),
        ..read
    }
}

/// The listener tells of a UI Automation focus on [`other_control`], by
/// the token 7, in the top-level window `top`, which is in front.
fn focuses_the_other(rig: &mut Rig, top: u64) -> Did {
    let mut tell = fixtures::focus(7);
    let window = of_other(fixtures::window(5), top);
    tell.element = ReaderTold::Element {
        token: ReaderRef::sent(Id::mint(Keeper::Root, 7), Some(window)),
        runtime_id: fixtures::element_key(&[42, 1]),
    };
    tell.process = ProcessKey::Run(OTHER.run());
    tell.window = crate::tests::drain::window(5, top, top);
    let facts = &mut tell.window;
    facts.window = fixtures::window_of_class(5, "RAIL_WINDOW").window;
    let others = ServingProcess::Process(OTHER.run().pid);
    facts.window.process = others;
    if top == 5 {
        facts.root = facts.window.clone();
        facts.root_owner = facts.window.clone();
    }
    rig.heard(ListenerTell::UiaFocus(tell))
}

/// The listener and the other application answer the reads of [`focuses_the_other`], with
/// no ancestors, the walk ended as `end`.
fn reads_the_other(rig: &mut Rig, top: u64, end: ReaderCrossingWalkEnd) -> Did {
    let steps = vec![
        StepOutcome::Done(Done::Read(other_control(7, top, false))),
        StepOutcome::Done(crate::tests::inputs::walk(Vec::new(), end)),
    ];
    let read = crate::tests::inputs::answered(steps);
    let mut did = rig.answer(Peer::Listener, read);
    let steps = vec![StepOutcome::Done(Done::Read(other_control(101, top, true)))];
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
    rig.outpost_ends(APP).nothing();
    assert_eq!(rig.outpost_runs_again(APP), ["ask 40 Read"]);
    let committed = [
        "ask Listener Read Ancestors",
        "cancel 40 Withdrawn",
        "ask 50 Read",
        "ask 50 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c1",
    ];
    focuses_the_other(&mut rig, 5).nothing();
    let mut did = rig.pass(verbatim_model::HANDLING_DEADLINE);
    did.push(reads_the_other(
        &mut rig,
        5,
        ReaderCrossingWalkEnd::Exhausted,
    ));
    assert_eq!(did, committed);
    rig.outpost_ends(OTHER).nothing();
    let detached = held(&mut rig);
    assert!(detached.detached);
    rig.late();
    refinds(&mut rig, 1, 1).nothing();
    assert_eq!(held(&mut rig), detached);
    assert_eq!(rig.decided(), ["late request 1 of 40.2"]);
}

#[test]
fn the_end_of_another_reader_leaves_the_focus_as_it_was() {
    // The reader that ends, how it is run again, and what is logged of it.
    let readers: [(Peer, &[&str], &str, &[&str]); 2] = [
        (Peer::Listener, &["launch Listener"], "Listener.1", &[]),
        (
            OTHER.peer(),
            &["open 50", "launch Outpost"],
            "50.1",
            &["50 Deliberate(PipeClosed)"],
        ),
    ];
    for (ends, serves, name, ending) in readers {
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
        let logged = ["ended", "exited"].map(|line| format!("{line} {name}"));
        let [ended, exited] = logged;
        let logged = [ended, format!("{exited} Deliberate(PipeClosed)")];
        assert_eq!(rig.decided(), logged, "{ends:?}");
        assert_eq!(rig.ended(), ending, "{ends:?}");
    }
}

/// The foreground object, kept from a focus of the one application, has a node of its
/// outpost; the focus is in a window of the other inside the same top-level window, which
/// its walk does not leave. The end of the one's outpost takes that node, and the focus
/// stays live.
#[test]
fn the_end_of_the_foreground_objects_reader_leaves_a_focus_of_another_program() {
    let mut rig = crate::tests::classic::in_containers_with_no_front();
    rig.up(OTHER);
    let top = crate::tests::msaa::WINDOW;
    let mut did = focuses_the_other(&mut rig, top);
    let cut = ReaderCrossingWalkEnd::ProcessBoundary;
    did.push(reads_the_other(&mut rig, top, cut));
    assert_eq!(did.said(), ["say c1"]);
    // The focus's entry, and the foreground object's, with its node.
    assert_eq!(rig.read(|core| core.holders.controls().len()), 2);
    assert_eq!(rig.kept(APP), ids(&[5]));
    let before = held(&mut rig);
    assert!(before.node.is_some() && !before.detached);
    rig.outpost_ends(APP).nothing();
    assert_eq!(held(&mut rig), before);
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
            "work FocusWindow(Foreground)",
            "stop all speech",
            "say c1"
        ]
    );
    let before = held(&mut rig);
    rig.outpost_ends(APP).nothing();
    assert_eq!(held(&mut rig), before);
}
