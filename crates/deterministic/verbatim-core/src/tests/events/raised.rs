//! An event a job queues, NVDA's `queueEvent`, and the check for one that
//! waits, its `isPendingEvents` (`eventHandler.py` 48 to 109).

use std::any::Any;
use std::time::Duration;

use verbatim_model::State;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::Done;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{EventKind, Unanswered};

use super::{passed, probe_passed, ran, top};
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::machinery::queue::last_focus::{
    CaretEvents, CaretTarget, LastQueuedFocus, QueuedObject,
};
use crate::probe::{self, Job};
use crate::tests::APP;
use crate::tests::drain::msaa_focus_committed;
use crate::tests::inputs::{
    NodeRead, control_of, finds, first, focuses, gains, has, hears, hears_element, identified,
    says, with_only,
};
use crate::tests::msaa::{ancestor, answers, client, drawn, msaa_focus, object, object_committed};
use crate::tests::rig::{Did, Rig};
use crate::{
    Caret, Cx, Decision, Ended, NameChange, On, Runnable, Show, Start, StateChange, Verdict,
};

/// The focus or an ancestor of it, the nearest 1.
fn entry(rig: &mut Rig, place: usize) -> On {
    rig.read(move |core| {
        let mut nodes = core.focus.ancestry_behaviours().into_iter();
        let (node, _) = nodes.nth(place).expect("an entry there");
        On::from(node)
    })
}

/// Control `number` of window 1, read with `states`.
fn read(number: u64, states: &[State]) -> NodeRead {
    let states = PropertyValue::States(states.iter().copied().collect());
    identified(
        number,
        1,
        control_of(number, [has(PropertyId::States, states)]),
    )
}

/// The application answers the read of control `number` with `states`.
#[track_caller]
fn states(rig: &mut Rig, number: u64, states: &[State]) -> Did {
    let read = with_only(
        read(number, states),
        &[PropertyId::Role, PropertyId::States],
    );
    answers(rig, vec![Done::Read(read)])
}

/// A job that is at the front while a focus joins, and then queues an event of
/// kind `E` about `on`, behind it.
#[track_caller]
fn raises_behind<E: Runnable>(rig: &mut Rig, on: On, joins: impl FnOnce(&mut Rig)) -> Did {
    let job = Job::new("probe", move |mut cx: Cx| async move {
        cx.sleep(Duration::from_millis(1)).await;
        cx.raise::<E>(on);
        Ok(())
    });
    rig.step(crate::Input::Probe(job)).nothing();
    joins(rig);
    rig.pass(Duration::from_millis(1))
}

/// Control `number` is committed over the held ancestry, its walk ended as
/// `end` says, once its focus's job has asked its first read.
#[track_caller]
fn commits(rig: &mut Rig, number: u64, end: ReaderCrossingWalkEnd) -> Did {
    assert_eq!(hears(rig, number, 1, &[], end), ["ask 40 Read"]);
    finds(rig, number, 1)
}

/// The log's line for a raised event dropped.
const LEFT: &str = "dropped LeftAncestry";

/// The read of a control, of an event run about it.
const READ: &str = "ask 40 Read";

/// Two events a job queues run behind what already waits, each reading its
/// object at its own turn, neither replacing the other, and each runs its
/// list from the top.
#[test]
fn a_raised_event_runs_behind_what_waits_and_reads_at_its_turn() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    ran(&mut rig);
    rig.does(|cx| {
        cx.queue(says("ahead"));
        for _ in 0..2 {
            let focus = cx.focus().expect("a focus");
            cx.raise::<StateChange>(focus);
        }
        cx.queue(says("behind"));
    })
    .nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["say ahead", READ]);
    assert_eq!(
        states(&mut rig, 1, &[State::Checked]),
        ["say Checked", READ]
    );
    let read = states(&mut rig, 1, &[State::Checked, State::Expanded]);
    assert_eq!(read, ["say Expanded", "say behind"]);
    let on = std::mem::discriminant(&entry(&mut rig, 0));
    let mut run = vec![Decision::Runs {
        event: 1,
        inside: None,
        kind: "stateChange",
        on,
        start: Start::Top,
    }];
    run.extend([
        passed(1, "hooks"),
        passed(1, "default::state_change"),
        probe_passed(1),
    ]);
    let twice = [run.clone(), run].concat();
    assert_eq!(ran(&mut rig), twice);
}

/// One about an object outside the focus ancestry reads that object.
#[test]
fn an_event_raised_on_an_events_object_reads_it_at_its_turn() {
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn raises(cx: &mut Cx, on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        let On::Element(crate::EventObject::Element(element)) = on else {
            panic!("an element");
        };
        let element =
            crate::EventElement::new(element.token().clone(), element.identity().cloned());
        cx.raise::<NameChange>(On::Element(crate::EventObject::Element(element)));
        Ok(Verdict::Pass)
    }
    let mut rig = super::rig(&[|cx, on, data| Box::pin(raises(cx, on, data))]);
    rig.tell_pumped(EventKind::UiaWindowOpened, 1).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), ["ask Listener Read PathFrom"]);
    hears_element(&mut rig, 1, 1).nothing();
    let ran = ran(&mut rig);
    assert!(
        matches!(ran[2], Decision::Runs { kind: "nameChange", inside: None, on, .. } if on == super::element()),
        "{ran:?}"
    );
}

/// The focus an event was raised on is an ancestor of the focus by the
/// event's turn: it is found again there, read afresh, and its changed
/// states are said, as NVDA's `event_stateChange` says a focus ancestor's.
#[test]
fn an_event_raised_on_a_focus_that_became_an_ancestor_says_its_changed_states() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let focus = entry(&mut rig, 0);
    let did = raises_behind::<StateChange>(&mut rig, focus, |rig| focuses(rig, 4, 1).nothing());
    assert_eq!(did, ["ask Listener Read Ancestors"]);
    let did = commits(&mut rig, 4, ReaderCrossingWalkEnd::Before(0));
    let lines = ["ask 40 Follow", "say c4", READ, "cancel 40 Withdrawn"];
    assert_eq!(did, lines);
    ran(&mut rig);
    assert_eq!(states(&mut rig, 1, &[State::Expanded]), ["say Expanded"]);
    assert_eq!(rig.decided(), [""; 0]);
}

/// The object an event was raised on is neither the focus nor an ancestor by
/// its turn, and the event is dropped, logged, with nothing read.
#[test]
fn an_event_raised_on_a_focus_since_left_is_dropped() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let focus = entry(&mut rig, 0);
    let did = raises_behind::<StateChange>(&mut rig, focus, |rig| focuses(rig, 4, 1).nothing());
    assert_eq!(did, ["ask Listener Read Ancestors"]);
    ran(&mut rig);
    let did = commits(&mut rig, 4, ReaderCrossingWalkEnd::Before(1));
    let lines = [
        "ask 40 Follow",
        "drop stale 1",
        "say c4",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(did, lines);
    assert_eq!(rig.decided(), [LEFT]);
    assert!(rig.idle());
}

/// An MSAA focus on the client object, whose ancestor 5 the application's
/// outpost keeps and nothing tells from another.
#[track_caller]
fn in_an_unnamed_ancestor(rig: &mut Rig) {
    assert_eq!(msaa_focus(rig, client(0), "Edit"), [READ]);
    drawn(rig, 20, client(0));
    let walked = crate::tests::inputs::walk(
        vec![ancestor(5, crate::tests::msaa::WINDOW, false)],
        ReaderCrossingWalkEnd::Exhausted,
    );
    let read = crate::tests::inputs::committed_read(object(20, client(0), true));
    let did = answers(rig, vec![read, walked]);
    assert_eq!(did, object_committed("c20"));
}

/// Control 7 takes the focus inside the ancestor 5 of [`in_an_unnamed_ancestor`],
/// which its walk meets by its node, so that the commit keeps the entry.
#[track_caller]
fn enters_the_unnamed_ancestor(rig: &mut Rig) -> Did {
    let heard = hears(rig, 7, 9, &[], ReaderCrossingWalkEnd::Before(1));
    assert_eq!(heard, [READ]);
    ran(rig);
    finds(rig, 7, 9)
}

/// The UI Automation focus of control 7 is told.
fn tells_7(rig: &mut Rig) -> Did {
    let window = verbatim_protocol::peer::fixtures::window_of_class(9, "RAIL_WINDOW");
    crate::tests::msaa::uia_tell(rig, 7, window, None)
}

/// An event raised on an ancestor with no identity runs, and reads it through its
/// own node, while its commit is held and once another commit that keeps the
/// ancestor has replaced it: NVDA keeps the ancestor's object in the ancestry
/// (`api.py` 126 to 140), by which its change is said
/// (`NVDAObjects/__init__.py` 1341 to 1356).
#[test]
fn an_event_raised_on_an_ancestor_with_no_identity_runs_after_a_commit_that_keeps_it() {
    #[track_caller]
    fn reads_5(rig: &mut Rig, states: &[State]) -> Did {
        let asked = rig.read.take().expect("a read was asked");
        assert!(asked.contains("number: 5 }"), "{asked}");
        let states = PropertyValue::States(states.iter().copied().collect());
        let read = control_of(5, [has(PropertyId::States, states)]);
        let read = verbatim_protocol::peer::fixtures::msaa_read(5, 9, read);
        let read = with_only(read, &[PropertyId::Role, PropertyId::States]);
        answers(rig, vec![Done::Read(read)])
    }
    let mut rig = Rig::listening_with(&[APP]);
    in_an_unnamed_ancestor(&mut rig);
    let ancestor_5 = entry(&mut rig, 1);
    rig.does(|cx| cx.raise::<StateChange>(ancestor_5)).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [READ]);
    assert_eq!(reads_5(&mut rig, &[State::Expanded]), ["say Expanded"]);

    let ancestor_5 = entry(&mut rig, 1);
    let did = raises_behind::<StateChange>(&mut rig, ancestor_5, |rig| tells_7(rig).nothing());
    assert_eq!(did, ["ask Listener Read Ancestors"]);
    let did = enters_the_unnamed_ancestor(&mut rig);
    assert_eq!(did, ["ask 40 Follow", "drop stale 1", "say c7", READ]);
    let read = reads_5(&mut rig, &[State::Expanded, State::Checked]);
    assert_eq!(read, ["say Checked"]);
    assert_eq!(rig.read(|core| core.focus().kept_ids().len()), 1);
}

/// An event raised on an ancestor with no identity is dropped once a commit has
/// left the ancestor, though the next walk read a control in the same window.
#[test]
fn an_event_raised_on_an_ancestor_with_no_identity_that_left_is_dropped() {
    let mut rig = Rig::listening_with(&[APP]);
    in_an_unnamed_ancestor(&mut rig);
    let ancestor_5 = entry(&mut rig, 1);
    let did = raises_behind::<StateChange>(&mut rig, ancestor_5, |rig| tells_7(rig).nothing());
    assert_eq!(did, ["ask Listener Read Ancestors"]);
    let above = ReaderCrossingWalkEnd::ProcessBoundary;
    assert_eq!(hears(&mut rig, 7, 9, &[], above), [READ]);
    ran(&mut rig);
    let did = finds(&mut rig, 7, 9);
    assert_eq!(did, ["ask 40 Follow", "drop stale 1", "say c7"]);
    assert_eq!(rig.decided(), [LEFT]);
}

/// Speech about an ancestor with no identity is kept by a commit that keeps the
/// ancestor, as NVDA finds its object among the focus's ancestors
/// (`isAncestorOfCurrentFocus`, `eventHandler.py` 237 to 238).
#[test]
fn speech_about_an_ancestor_with_no_identity_is_kept_while_it_is_an_ancestor() {
    let mut rig = Rig::listening_with(&[APP]);
    in_an_unnamed_ancestor(&mut rig);
    let On::Ancestor(ancestor_5) = entry(&mut rig, 1) else {
        panic!("an ancestor");
    };
    let did = rig.does(move |cx| cx.say_about_ancestor(&ancestor_5, "five"));
    assert_eq!(did, ["say five"]);
    assert_eq!(tells_7(&mut rig), ["ask Listener Read Ancestors"]);
    let did = enters_the_unnamed_ancestor(&mut rig);
    assert_eq!(did, ["ask 40 Follow", "drop stale 1", "say c7"]);
    assert_eq!(rig.read(|core| core.focus().kept_ids().len()), 1);
}

/// An ancestor the listener read has no node Core can read: an event with
/// values gives up, logged, and one that carries nothing runs.
#[test]
fn an_event_raised_on_an_ancestor_with_no_node_kept_gives_up_if_it_has_values() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    ran(&mut rig);
    let nearest = entry(&mut rig, 1);
    let again = entry(&mut rig, 1);
    let on = std::mem::discriminant(&nearest);
    rig.does(|cx| {
        cx.raise::<StateChange>(nearest);
        cx.raise::<Show>(again);
    })
    .nothing();
    rig.pass(PUMP_MAX_DELAY).nothing();
    let run = |kind| Decision::Runs {
        event: 1,
        inside: None,
        kind,
        on,
        start: Start::Top,
    };
    let mut expected = vec![
        run("stateChange"),
        Decision::Unmade {
            event: 1,
            why: Unanswered::NotThere.into(),
        },
        run("show"),
    ];
    expected.extend(top(1));
    assert_eq!(ran(&mut rig), expected);
}

/// Whether an event of kind `E` waits, about entry `place` when given.
#[track_caller]
fn waits<E: Runnable>(rig: &mut Rig, place: Option<usize>) -> bool {
    let on = place.map(|place| entry(rig, place));
    rig.doing(move |cx| cx.event_waits::<E>(on.as_ref()))
}

/// The check answers by name and by object, of an event waiting behind the
/// job that asks, and says no while the event itself runs, as NVDA counts it
/// out before it runs it (`eventHandler.py` 70 to 87).
#[test]
fn a_waiting_event_is_found_by_its_name_and_its_object_until_it_runs() {
    #[expect(clippy::unused_async, reason = "a script is a list's handler")]
    async fn asks(cx: &mut Cx, on: &On, _: &dyn Any) -> Result<Verdict, Ended> {
        let any = cx.event_waits::<StateChange>(None);
        let this = cx.event_waits::<StateChange>(Some(on));
        cx.say(format!("waits {any} {this}"));
        Ok(Verdict::Pass)
    }
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    assert!(!waits::<StateChange>(&mut rig, None));
    let focus = entry(&mut rig, 0);
    let nearest = entry(&mut rig, 1);
    let told = {
        let identity = |on: &On| match on {
            On::Focus(focus) => focus.identity().cloned(),
            On::Ancestor(_) | On::Element(_) => None,
        };
        On::Element(crate::EventObject::Followed(identity(&focus)))
    };
    let elsewhere = On::Element(crate::tests::msaa::named(client(3)));
    let nothing_tells = On::Element(crate::EventObject::Followed(None));
    let raised = entry(&mut rig, 0);
    let found = rig.doing(move |cx| {
        cx.raise::<StateChange>(raised);
        [
            cx.event_waits::<StateChange>(None),
            cx.event_waits::<StateChange>(Some(&focus)),
            // The same object, as an event of the desktop names it.
            cx.event_waits::<StateChange>(Some(&told)),
            cx.event_waits::<NameChange>(None),
            cx.event_waits::<NameChange>(Some(&focus)),
            cx.event_waits::<StateChange>(Some(&nearest)),
            cx.event_waits::<StateChange>(Some(&elsewhere)),
            cx.event_waits::<StateChange>(Some(&nothing_tells)),
        ]
    });
    assert_eq!(found, [true, true, true, false, false, false, false, false]);
    rig.done().nothing();
    probe::script([(|cx, on, data| Box::pin(asks(cx, on, data))) as probe::EntryScript]);
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [READ]);
    assert_eq!(states(&mut rig, 1, &[]), ["say waits false false"]);
}

/// An event raised on a focus is found by its object once that focus has
/// become an ancestor.
#[test]
fn a_waiting_event_is_found_by_its_object_after_another_commit() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let focus = entry(&mut rig, 0);
    let did = raises_behind::<StateChange>(&mut rig, focus, |rig| focuses(rig, 4, 1).nothing());
    assert_eq!(did, ["ask Listener Read Ancestors"]);
    probe::script([(|cx, _, _| {
        Box::pin(async move {
            let entries = cx.read_for(
                |core, &()| {
                    let nodes = core.focus.ancestry_behaviours().into_iter();
                    nodes.map(|(node, _)| On::from(node)).collect::<Vec<_>>()
                },
                (),
            );
            let waits = entries.iter();
            let waits: Vec<_> = waits
                .map(|on| cx.event_waits::<StateChange>(Some(on)))
                .collect();
            cx.say(format!("{waits:?}"));
            Ok(Verdict::Pass)
        })
    }) as probe::EntryScript]);
    let did = commits(&mut rig, 4, ReaderCrossingWalkEnd::Before(0));
    let waits = "say [false, true, false, false]";
    let lines = [
        "ask 40 Follow",
        "say c4",
        waits,
        READ,
        "cancel 40 Withdrawn",
    ];
    assert_eq!(did, lines);
    states(&mut rig, 1, &[]).nothing();
}

/// The MSAA caret's event is about the committed focus when that was the last
/// queued focus, and not when it was sent to one that nothing tells from
/// another and that was never committed.
#[test]
fn a_waiting_caret_event_is_about_the_focus_only_once_that_was_committed() {
    for committed in [true, false] {
        let mut rig = Rig::listening_with(&[APP]);
        msaa_focus_committed(&mut rig);
        let focus = entry(&mut rig, 0);
        if !committed {
            rig.change(|core| {
                let window = verbatim_model::WindowHandle::of::<9>();
                let lost =
                    QueuedObject::unnamed(window, None, CaretTarget::Judged(CaretEvents::Takes));
                LastQueuedFocus::set(core, lost);
            })
            .nothing();
        }
        // The caret event joins behind a job at the front, which then asks.
        let asks = Job::new("probe", move |mut cx: Cx| async move {
            cx.drain(crate::Drain::Only).await;
            let any = cx.event_waits::<Caret>(None);
            let focus = cx.event_waits::<Caret>(Some(&focus));
            cx.say(format!("waits {any} {focus}"));
            Ok(())
        });
        let caret = crate::tests::drain::ids(9, verbatim_model::objects::objid::CARET, 0);
        rig.heard(crate::tests::drain::win(EventKind::SystemCaret, caret))
            .nothing();
        let drains = rig.step(crate::Input::Probe(asks));
        assert_eq!(drains, [crate::tests::drain::reads(&[9])]);
        let said = format!("say waits true {committed}");
        assert_eq!(crate::tests::drain::accepts(&mut rig, &[9]), [said]);
        let dropped: &[&str] = if committed {
            &[]
        } else {
            &["dropped NotFocus"]
        };
        assert_eq!(rig.decided(), dropped);
    }
}

/// The MSAA caret's event is about the focus it was sent to, before that is
/// committed as after: focuses 4 and 5 wait ahead of it, and once 4 is
/// committed, a job between them is told that the event is about 5, by a handle
/// of when 5 was the focus before, and not about 4, as NVDA's
/// `isPendingEvents` counts an event by its object.
#[test]
fn a_waiting_caret_event_is_about_the_focus_it_was_sent_to() {
    let mut rig = Rig::listening_with(&[APP]);
    let every = ReaderCrossingWalkEnd::Exhausted;
    let did = gains(&mut rig, 5, (&[], every), 5);
    let lines = [
        "ask Listener Read Ancestors",
        READ,
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c5",
    ];
    assert_eq!(did, lines);
    let fifth = entry(&mut rig, 0);
    let did = gains(&mut rig, 1, (&[], every), 1);
    let lines = [
        "ask Listener Read Ancestors",
        READ,
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c1",
    ];
    assert_eq!(did, lines);
    let drains = Job::new("probe", |mut cx: Cx| async move {
        cx.sleep(Duration::from_millis(1)).await;
        cx.drain(crate::Drain::Only).await;
        Ok(())
    });
    let asks = Job::new("probe", move |mut cx: Cx| async move {
        let fourth = cx.focus().expect("a focus");
        let any = cx.event_waits::<Caret>(None);
        let of = [&fourth, &fifth].map(|on| cx.event_waits::<Caret>(Some(on)));
        cx.say(format!("waits {any} {of:?}"));
        Ok(())
    });
    rig.step(crate::Input::Probe(drains)).nothing();
    focuses(&mut rig, 4, 1).nothing();
    rig.step(crate::Input::Probe(asks)).nothing();
    focuses(&mut rig, 5, 1).nothing();
    let caret = crate::tests::drain::ids(9, verbatim_model::objects::objid::CARET, 0);
    rig.heard(crate::tests::drain::win(EventKind::SystemCaret, caret))
        .nothing();
    let did = rig.pass(Duration::from_millis(1));
    assert_eq!(did, [crate::tests::drain::reads(&[9])]);
    let did = crate::tests::drain::accepts(&mut rig, &[9]);
    assert_eq!(did, ["ask 40 Read"]);
    let did = crate::tests::drain::carets::no_ia2_object(&mut rig);
    assert_eq!(did, ["ask Listener Read Ancestors"]);
    let did = commits(&mut rig, 4, ReaderCrossingWalkEnd::Exhausted);
    let lines = [
        "ask 40 Follow",
        "drop stale 1",
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c4",
        "say waits true [false, true]",
        "ask Listener Read Ancestors",
    ];
    assert_eq!(did, lines);
}

/// The MSAA caret's event is found by any handle of the focus it was sent to:
/// one made before other focuses were committed, and the object as an event of
/// the desktop names it.
#[test]
fn a_waiting_caret_event_is_found_by_every_handle_of_its_focus() {
    let mut rig = Rig::listening_with(&[APP]);
    msaa_focus_committed(&mut rig);
    let older = entry(&mut rig, 0);
    first(&mut rig);
    assert_eq!(msaa_focus(&mut rig, client(0), "Edit"), [READ]);
    drawn(&mut rig, 20, client(0));
    let did = crate::tests::drain::answers_object(&mut rig, 20, client(0));
    let lines = [
        "drop stale 2",
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c20",
    ];
    assert_eq!(did, lines);
    let asks = Job::new("probe", move |mut cx: Cx| async move {
        cx.drain(crate::Drain::Only).await;
        let ids = |child| On::Element(crate::tests::msaa::named(client(child)));
        let waits = [older, ids(0), ids(3)].map(|on| cx.event_waits::<Caret>(Some(&on)));
        cx.say(format!("{waits:?}"));
        Ok(())
    });
    let caret = crate::tests::drain::ids(9, verbatim_model::objects::objid::CARET, 0);
    rig.heard(crate::tests::drain::win(EventKind::SystemCaret, caret))
        .nothing();
    let did = rig.step(crate::Input::Probe(asks));
    assert_eq!(did, [crate::tests::drain::reads(&[9])]);
    let said = crate::tests::drain::accepts(&mut rig, &[9]);
    assert_eq!(said, ["say [true, true, false]"]);
}

/// The MSAA caret's event sent to a focus that nothing tells from another is
/// about the committed focus when nothing tells that one from another either,
/// and is not about one that has an identity.
#[test]
fn a_waiting_caret_event_sent_to_an_unnamed_focus_is_about_an_unnamed_one() {
    for named in [true, false] {
        let mut rig = Rig::listening_with(&[APP]);
        assert_eq!(msaa_focus(&mut rig, client(0), "Edit"), [READ]);
        drawn(&mut rig, 20, client(0));
        let read = if named {
            object(20, client(0), true)
        } else {
            // Its address was read as none.
            let mut read = object(20, client(0), true);
            let mut held = read.values.0.iter_mut();
            let address = held.find(|each| each.id == PropertyId::MsaaAddress);
            address.expect("it is asked").value = Ok(None);
            read
        };
        let read = crate::tests::inputs::committed_read(read);
        let walked = crate::tests::inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
        let did = answers(&mut rig, vec![read, walked]);
        assert_eq!(did, object_committed("c20"));
        rig.change(move |core| {
            let window = verbatim_model::WindowHandle::of::<9>();
            let unnamed =
                QueuedObject::unnamed(window, None, CaretTarget::Judged(CaretEvents::Takes));
            // The focus held has an identity, so the unnamed one is another.
            if named {
                LastQueuedFocus::set(core, unnamed);
            } else {
                LastQueuedFocus::set_committed(core, unnamed);
            }
        })
        .nothing();
        let asks = Job::new("probe", |mut cx: Cx| async move {
            cx.drain(crate::Drain::Only).await;
            let focus = cx.focus().expect("a focus");
            let waits = cx.event_waits::<Caret>(Some(&focus));
            cx.say(format!("waits {waits}"));
            Ok(())
        });
        let caret = crate::tests::drain::ids(9, verbatim_model::objects::objid::CARET, 0);
        rig.heard(crate::tests::drain::win(EventKind::SystemCaret, caret))
            .nothing();
        let did = rig.step(crate::Input::Probe(asks));
        assert_eq!(did, [crate::tests::drain::reads(&[9])]);
        let said = crate::tests::drain::accepts(&mut rig, &[9]);
        assert_eq!(said, [format!("say waits {}", !named)]);
        let dropped: &[&str] = if named { &["dropped NotFocus"] } else { &[] };
        assert_eq!(rig.decided(), dropped);
    }
}

/// A feature's queued focus is the last queued focus as it joins, and the
/// focus job commits it.
#[test]
fn a_focus_a_job_queues_joins_as_the_last_queued_focus_and_is_committed() {
    let mut rig = Rig::listening_with(&[APP]);
    msaa_focus_committed(&mut rig);
    let before = rig.read(|core| core.queue.last_focus().shown());
    let group = crate::tests::msaa::candidate(21, client(3), true);
    let job = Job::new("probe", |mut cx: Cx| async move {
        let node = cx.read(|core| core.focus().node()).expect("a node");
        let mut plan = node.plan();
        let read = plan.about(|subject| {
            verbatim_protocol::peer::step::Read::<crate::features::CandidateRead>::of(subject)
                .with_node()
        });
        let found = cx.ask_node(plan).await?.get(read)?;
        let root = found.window.top_level;
        let queued = QueuedObject::of(&found, root, CaretTarget::Judged(CaretEvents::Takes));
        cx.queue_focus(queued, found.node);
        let waits = cx.queued(crate::machinery::queue::Jobs::focus_waits);
        cx.say(format!("waits {waits}"));
        Ok(())
    });
    assert_eq!(rig.step(crate::Input::Probe(job)), [READ]);
    let did = answers(&mut rig, vec![Done::Read(group)]);
    assert_eq!(did, ["say waits true", crate::tests::msaa::MSAA_READ]);
    let queued = rig.reducer.core().queue.last_focus().shown();
    assert_ne!(queued, before);
    assert!(queued.contains("child: 3"), "{queued}");
    let did = crate::tests::drain::answers_object(&mut rig, 21, client(3));
    assert_eq!(did, object_committed("c21"));
}
