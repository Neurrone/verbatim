//! What a job keeps of a focus: a late result, its watch, and whether it is
//! still the focus.

use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{EventKind, fixtures, step};

use super::{
    Held, entered, fixture_entry, gained, held, judged, keeps_a_call, kept, live, stops_at,
};
use crate::features::FocusSlot;
use crate::tests::APP;
use crate::tests::inputs::{
    FOUND, control, first, focuses, gains, identified, ids, joined, reacted,
};
use crate::tests::rig::Rig;
use crate::{Decision, Input, NotKept, Peer, probe};

#[test]
fn a_late_result_for_the_focus_is_kept_until_another_object_is_committed() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    keeps_a_call(&mut rig);
    let kept = Held {
        late: vec![FocusSlot::Probe],
        ..live(2, Some(1), &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), kept);
    // The same object again keeps it.
    let did = gains(&mut rig, 1, (&[], ReaderCrossingWalkEnd::Before(1)), 1);
    assert_eq!(did, joined(&[], "c1"));
    let again = Held {
        late: vec![FocusSlot::Probe],
        ..live(3, Some(1), &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), again);
    let did = gains(&mut rig, 4, (&[], ReaderCrossingWalkEnd::Before(1)), 4);
    let dropped = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "drop stale 1 2",
        "say c4",
        "cancel 40 Withdrawn Withdrawn",
    ];
    assert_eq!(did, dropped);
    assert_eq!(held(&mut rig), live(4, Some(4), &[4, 2, 3]));
    assert_eq!(rig.woke(), []);
}

#[test]
fn a_late_result_for_an_older_commit_is_dropped_and_logged() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(
        rig.does(|cx| {
            let older = cx.read(|core| core.focus().node()).expect("a focus");
            cx.change(|core| core.commit_focus_fixture(None, fixtures::window(1)));
            cx.call_focus(
                &older,
                |asked| asked.about_action(|subject| step::Activate { subject }),
                |_act, got| probe::answered(got),
            )
            .expect("the focus has an action")
            .keep_for(FocusSlot::Probe);
        }),
        ["ask 40 Activate", "cancel 40 Withdrawn Withdrawn"]
    );
    // The old watch and the late call, cancelled together.
    assert_eq!(
        rig.decided(),
        crate::tests::effects::lines(&[Decision::NotFocused(NotKept::Late(FocusSlot::Probe))])
    );
    // A fixture commit leaves the last focus accepted as it was.
    let fixture = Held {
        node: None,
        ancestry: vec![fixture_entry()],
        queued: ids(&[1]).first().copied(),
        ..live(3, None, &[])
    };
    assert_eq!(held(&mut rig), fixture);
}

#[test]
fn an_item_of_the_focuss_watch_is_its_features_job() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let watch = rig.last(APP);
    let changed = fixtures::changed(PropertyId::Value);
    let did = rig.followed_pumped(APP, watch, fixtures::followed(changed.clone(), 7));
    assert_eq!(did, ["ask 40 Read"]);
    rig.answer(APP, verbatim_protocol::peer::Outcome::NotThere)
        .nothing();
    let watched = rig.read(|core| {
        let watched = core.features.probe.watched().iter();
        let watched = watched.map(|item| (item.at(), item.kind(), item.said().clone()));
        watched.collect::<Vec<_>>()
    });
    let item = (
        verbatim_protocol::peer::Time(0),
        EventKind::UiaPropertyChanged,
        crate::machinery::event::Said::Uia(changed),
    );
    assert_eq!(watched, [item]);
}

/// A fixture commit leaves the last focus accepted empty, so the walk stops
/// nowhere, and a return to the committed focus's window cuts and enters it.
#[test]
fn after_a_fixture_commit_the_walk_is_given_no_stops() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.change(|core| core.commit_focus_fixture(None, fixtures::window(1)))
        .nothing();
    let fixture = Held {
        node: None,
        ancestry: vec![fixture_entry()],
        ..live(2, None, &[])
    };
    assert_eq!(held(&mut rig), fixture);
    let did = gains(&mut rig, 1, (&[2], ReaderCrossingWalkEnd::Exhausted), 1);
    assert_eq!(did, FOUND);
    assert_eq!(rig.until, Some(stops_at(&[])));
    assert_eq!(held(&mut rig), live(3, Some(1), &[1, 2]));
    assert_eq!(reacted(&mut rig), [entered(2), gained(1, true)]);
}

/// So a fixture's handle is refused once a real commit follows it.
#[test]
fn each_commit_is_numbered_one_more_than_the_last() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.change(|core| core.commit_focus_fixture(None, fixtures::window(1)))
        .nothing();
    first(&mut rig);
    assert_eq!(held(&mut rig), live(3, Some(1), &[1, 2, 3]));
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
        ..live(3, None, &[1, 2, 3])
    };
    assert_eq!(held(&mut rig), detached);
    rig.change(|core| core.commit_focus_fixture(None, fixtures::window(1)))
        .nothing();
    let fixture = Held {
        node: None,
        ancestry: vec![fixture_entry()],
        queued: ids(&[1]).first().copied(),
        ..live(4, None, &[])
    };
    assert_eq!(held(&mut rig), fixture);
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

/// The listener keeps the last focus accepted's element, and nothing it read
/// for the job.
#[test]
fn the_listener_keeps_the_last_focus_accepteds_element_alone() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert_eq!(rig.kept(Peer::Listener), ids(&[1]));
    assert_eq!(
        gains(&mut rig, 4, (&[], ReaderCrossingWalkEnd::Before(1)), 4),
        [
            "ask Listener Read Ancestors",
            "ask 40 Read",
            "ask 40 Follow",
            "drop stale 1",
            "say c4",
            "cancel 40 Withdrawn"
        ]
    );
    assert_eq!(rig.kept(Peer::Listener), ids(&[4]));
}

/// Its node is the program's focus only when both have an identity and they
/// are the same object.
#[test]
fn a_focus_has_a_node_only_if_the_focused_element_is_its_own() {
    let unnamed = |number| fixtures::node_read(number, 1, crate::sim::no_properties());
    let found = |number| identified(number, 1, crate::sim::no_properties());
    let cases = [
        (true, Some(found(1)), true),
        (true, Some(found(2)), false),
        (true, Some(unnamed(1)), false),
        (false, Some(found(1)), false),
        (false, Some(unnamed(1)), false),
    ];
    for (identified_read, focused, has_node) in cases {
        let mut rig = Rig::listening_with(&[APP]);
        assert_eq!(focuses(&mut rig, 1, 1), ["ask Listener Read Ancestors"]);
        let mut element = control(1, 1);
        if !identified_read {
            let id = PropertyId::RuntimeId;
            let each = element.values.0.iter_mut().filter(|answer| answer.id == id);
            each.for_each(|answer| answer.value = Ok(None));
        }
        let steps = vec![
            StepOutcome::Done(Done::Read(element)),
            StepOutcome::Done(crate::tests::inputs::walk(
                Vec::new(),
                ReaderCrossingWalkEnd::Exhausted,
            )),
        ];
        assert_eq!(
            rig.answer(Peer::Listener, crate::tests::inputs::answered(steps)),
            ["ask 40 Read"]
        );
        let mut read = focused.expect("a read");
        read.node = fixtures::node(101, 1);
        let steps = vec![StepOutcome::Done(Done::Read(read))];
        let label = format!("{identified_read} {has_node}");
        // A focus with a node is watched.
        let watched = has_node.then_some("ask 40 Follow");
        let cut = ["work FocusWindow(Foreground)", "stop all speech", "say c1"];
        let did: Vec<_> = watched.into_iter().chain(cut).collect();
        let mut found = rig.answer(APP, crate::tests::inputs::answered(steps));
        if identified_read && !has_node {
            // Its window's element is asked for next, and is another too.
            assert_eq!(found, ["ask 40 Read"], "{label}");
            found = crate::tests::inputs::finds(&mut rig, 2, 1);
        }
        assert_eq!(found, did, "{label}");
        let found = has_node.then_some(1);
        let mut expected = live(2, found, &[1]);
        if !identified_read {
            expected.ancestry[0].identity = None;
        }
        assert_eq!(held(&mut rig), expected, "{label}");
    }
}

/// `is` is NVDA's `obj == api.getFocusObject()` (`eventHandler.py` 229 to
/// 232): the same control committed again is the focus, though not still of
/// its commit, and another control is neither.
#[test]
fn a_kept_focus_is_the_focus_while_its_control_is_and_still_only_in_its_commit() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let one = kept(&mut rig);
    assert_eq!(judged(&mut rig, &one), (true, true));
    let did = gains(&mut rig, 1, (&[], ReaderCrossingWalkEnd::Before(1)), 1);
    assert_eq!(did, joined(&[], "c1"));
    assert_eq!(judged(&mut rig, &one), (true, false));
    let again = kept(&mut rig);
    assert_eq!(judged(&mut rig, &again), (true, true));
    assert_eq!(
        gains(&mut rig, 4, (&[], ReaderCrossingWalkEnd::Before(1)), 4),
        joined(&[1, 2], "c4")
    );
    assert_eq!(judged(&mut rig, &one), (false, false));
    assert_eq!(judged(&mut rig, &again), (false, false));
    // The focus comes back to control 1: NVDA's `==` holds again.
    assert_eq!(
        gains(&mut rig, 1, (&[], ReaderCrossingWalkEnd::Before(1)), 1),
        joined(&[3], "c1")
    );
    assert_eq!(judged(&mut rig, &one), (true, false));
}

/// A kept focus with no identity is nothing another can be told from, so
/// it is the focus only while still of its commit.
#[test]
fn a_kept_focus_with_no_identity_is_the_focus_only_while_still() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.change(|core| core.commit_focus_fixture(None, fixtures::window(1)))
        .nothing();
    let unidentified = kept(&mut rig);
    assert_eq!(judged(&mut rig, &unidentified), (true, true));
    rig.change(|core| core.commit_focus_fixture(None, fixtures::window(1)))
        .nothing();
    assert_eq!(judged(&mut rig, &unidentified), (false, false));
}
