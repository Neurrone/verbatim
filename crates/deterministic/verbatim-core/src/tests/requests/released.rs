//! Each way Core drops a reference unread, after which its reader is told
//! to let go of the object.
//! A late answer and a frame that does not decode are
//! [`a_message_that_is_late_or_does_not_decode_is_counted`](super::a_message_that_is_late_or_does_not_decode_is_counted).

use std::time::Duration;

use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::batch::{Candidates, Done, StepOutcome};
use verbatim_protocol::peer::fixtures::{self, focus_subject};
use verbatim_protocol::peer::{
    Cached, DesktopEvent, EventKind, Id, Keeper, ListenerTell, NodeWindow, Outcome, Plan,
    ProcessKey, ReaderChecked, ReaderDesktopElement, ReaderNodeRef, ReaderOutpostTell, ReaderRef,
    ReaderTerminalTell, ServedBy, step,
};

use super::{act, found, node, read};
use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::probe::Nothing;
use crate::tests::effects::at;
use crate::tests::inputs::{answered, ask, checked, first, focus_of, ids};
use crate::tests::rig::Rig;
use crate::tests::{APP, OTHER};
use crate::{Cx, Defect, Input, Peer};

/// The first of its nodes was held before the fault in the second was found.
#[test]
fn a_malformed_answers_nodes_are_let_go_of() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let mut plan = Plan::new();
            for _ in 0..2 {
                let read =
                    step::Read::<Nothing>::of(focus_subject::<verbatim_protocol::peer::NodeRef>());
                plan.add(read.with_node());
            }
            let got = cx.ask(&at(APP, 1), plan).await;
            cx.say(format!("{:?}", got.map(|_answers| ())));
            ask(cx, APP, 1).await
        }),
        ["ask 40 Read Read"]
    );
    let steps = vec![read(1), StepOutcome::Done(Done::TakeFocus(()))];
    assert_eq!(
        rig.answer(APP, answered(steps)),
        ["say Err(Malformed)", "ask 40 Activate"]
    );
    assert_eq!(rig.keeps(APP), ids(&[]));
    assert_eq!(rig.decided(), ["malformed 40.1 Some(Kind)"]);
}

/// Nothing of Core's takes the node a terminal's change names, nor the
/// elements the listener checked beside an event other than a focus: the
/// event's own element is held alone.
#[test]
fn what_no_reader_of_a_tell_takes_is_let_go_of() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let watch = rig.last(APP);
    let before = rig.kept(APP);
    let terminal = ReaderTerminalTell {
        node: fixtures::sent(30, 1),
        cached: Cached::default(),
        window: Ok(None),
        process: ProcessKey::Run(fixtures::RUN),
        stamp: fixtures::STAMP,
    };
    rig.followed(APP, watch, ReaderOutpostTell::Terminal(terminal))
        .nothing();
    assert_eq!(rig.kept(APP), before);
    let before = rig.kept(Peer::Listener);
    let kept = [(fixtures::sent(31, 1), Ok(true))].into_iter().collect();
    rig.heard(ListenerTell::Uia {
        tell: fixtures::uia(DesktopEvent::ElementSelected, 32),
        checked: ReaderChecked {
            kept,
            ..checked(None)
        },
    })
    .nothing();
    assert_eq!(
        rig.kept(Peer::Listener),
        [before, ids(&[32])].concat(),
        "the event's own element alone"
    );
}

/// A focus the arrival refuses becomes no job, so it ends no caret wait:
/// NVDA drops one whose element has no keyboard focus before it is queued
/// (`UIAHandler/__init__.py` 902 to 917), and `isPendingEvents("gainFocus")`
/// (`editableText.py` 97) never counts it.
#[test]
fn a_refused_events_elements_are_let_go_of() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let before = rig.kept(Peer::Listener);
    let unfocused = ReaderChecked {
        keyboard_focus: Some(Ok(false)),
        kept: [(fixtures::sent(33, 1), Ok(false))].into_iter().collect(),
        ..checked(None)
    };
    let tell = focus_of(34, 1, Some(unfocused));
    rig.heard(ListenerTell::UiaFocus(tell)).nothing();
    assert_eq!(rig.decided(), ["refused NoKeyboardFocus"]);
    assert_eq!(rig.kept(Peer::Listener), before);
}

/// An event whose tell lacks what its kind brings, or names a kept element in no window,
/// is its reader's defect: nothing is queued for it, and its element is let go of.
#[test]
fn an_event_whose_tell_breaks_its_readers_rule_is_let_go_of() {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let watch = rig.last(APP);
    let (listeners, outposts) = (rig.kept(Peer::Listener), rig.kept(APP));
    let uia = |tell| ListenerTell::Uia {
        tell,
        checked: checked(None),
    };
    let selected = || fixtures::uia(DesktopEvent::ElementSelected, 35);
    let live = || fixtures::uia(DesktopEvent::LiveRegionChanged, 35);
    let mut uncached = selected();
    uncached.cached = Cached::default();
    let mut unranked = live();
    unranked.cached = selected().cached;
    let mut unplaced = selected();
    let ReaderDesktopElement::Element { token, .. } = &mut unplaced.element else {
        panic!("a kept element");
    };
    *token = ReaderRef::sent(Id::mint(Keeper::Root, 35), None);
    for (tell, defect) in [
        (uncached, Defect::Uncached),
        (unranked, Defect::Uncached),
        (unplaced, Defect::Unplaced),
    ] {
        rig.defects.push(defect);
        rig.heard(uia(tell)).nothing();
        assert_eq!(rig.kept(Peer::Listener), listeners);
    }
    let mut change = fixtures::followed_tell(fixtures::changed(PropertyId::Name), 36);
    change.cached = Cached::default();
    rig.defects.push(Defect::Uncached);
    rig.followed(APP, watch, ReaderOutpostTell::Uia(change))
        .nothing();
    assert_eq!(rig.kept(APP), outposts);
    rig.pass(PUMP_MAX_DELAY).nothing();
}

/// The question alone has the node: one its reader refuses, and one about a
/// window no reader serves, which is never sent.
#[test]
fn a_question_refused_or_never_sent_lets_go_of_what_it_names() {
    let unserved = NodeWindow {
        process: ServedBy::Unreadable,
        ..fixtures::window(1)
    };
    for (about, sent) in [(at(APP, 1), true), (unserved, false)] {
        let mut rig = Rig::with(&[APP, OTHER]);
        let script = move |mut cx: Cx| async move {
            let asked = act(&node(&mut cx).await);
            let got = cx.ask(&about, asked).await;
            cx.say(format!("{:?}", got.map(|_answer| ())));
            ask(cx, OTHER, 1).await
        };
        assert_eq!(rig.probe(script), ["ask 40 Read"]);
        if sent {
            assert_eq!(rig.answer(APP, found(1)), ["ask 40 Activate"]);
            assert_eq!(rig.keeps(APP), ids(&[1]));
            let refused = ["say Err(Unanswered(Malformed))", "ask 50 Activate"];
            assert_eq!(rig.answer(APP, Outcome::Refused), refused);
            assert_eq!(rig.decided(), ["malformed 40.1 Some(Kind)"]);
        } else {
            let unsent = ["say Err(Unanswered(NotThere))", "ask 50 Activate"];
            assert_eq!(rig.answer(APP, found(1)), unsent);
        }
        assert_eq!(rig.kept(APP), ids(&[]), "{sent}");
    }
}

/// A record still has the element of the run that ended, which what Core
/// holds of the next run does not name, though that run can give the same
/// id to another object. What a question about such an object, or naming
/// one, does is in [`things`](crate::tests::things) and
/// [`peers`](crate::tests::peers).
#[test]
fn an_ended_readers_element_in_a_record_is_held_of_no_later_run() {
    let mut rig = Rig::listening_with(&[]);
    rig.tell(EventKind::UiaElementSelected, 7).nothing();
    let ended = rig.generation(Peer::Listener);
    assert_eq!(rig.kept(Peer::Listener), ids(&[7]));
    assert_eq!(rig.step(Input::PipeEnded(ended)), ["close gone"]);
    assert_eq!(rig.pass(Duration::ZERO), ["launch Listener"]);
    let did = rig.ready(Peer::Listener);
    crate::tests::startup::read_again_finds_none(&mut rig, &did);
    let kept = rig.read(|core| core.features.probe.elements()[0].0.object().of());
    assert_eq!(kept, ended, "the record has it yet");
    assert_eq!(rig.kept(Peer::Listener), ids(&[]));
    assert_eq!(
        rig.decided(),
        [
            "ended Listener.1",
            "exited Listener.1 Deliberate(PipeClosed)",
            "no object Gone"
        ]
    );
}

/// A question that names an object by a reader's own id, which no reference
/// of Core's gave, is asked as of one nowhere, and logged as a defect.
#[test]
fn a_readers_own_id_in_a_question_is_a_defect_and_names_nothing() {
    let mut rig = Rig::with(&[APP]);
    // The probe's ask is the next that Core numbers.
    let last = rig.reducer.core().last_minted().0;
    let number = verbatim_protocol::peer::RequestNumber(last.saturating_add(1));
    rig.defects = vec![Defect::Unheld(number)];
    assert_eq!(
        rig.probe(|mut cx: Cx| async move {
            let own: ReaderNodeRef = fixtures::node(1, 1);
            let which = step::IsOneOf {
                subject: focus_subject(),
                candidates: Candidates::Equal(own, Vec::new()),
            };
            let _ = cx.ask(&at(APP, 1), which).await;
            Ok(())
        }),
        ["ask 40 IsOneOf"]
    );
    assert_eq!(rig.last(APP), number);
    assert_eq!(rig.defects, []);
    assert_eq!(rig.named, [Id::mint(Keeper::Elsewhere, 0)]);
}

/// A reader's backlog dropped with a request in it leaves what awaits the
/// request waiting for good, which is logged as a defect.
#[test]
fn a_request_dropped_with_its_readers_backlog_is_a_defect() {
    let mut rig = Rig::new();
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    rig.probe(|cx| ask(cx, APP, 1)).nothing();
    let number = rig.reducer.core().last_minted();
    rig.reducer.lose_backlog(rig.generation(APP));
    rig.defects = vec![Defect::Lost(number)];
    rig.step(Input::Time).nothing();
    assert_eq!(rig.defects, []);
}
