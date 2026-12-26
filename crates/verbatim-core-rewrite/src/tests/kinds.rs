//! The kinds of job, against each other and against what a job may wait for.

use crate::Drain;
use crate::commands::Pressed;
use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::tell::{EVENT_KINDS, Teller as Told};
use verbatim_protocol::peer::{PeerGeneration, ReaderUiaTell, fixtures, step};

use super::APP;
use super::inputs::{
    activated, ask, baseline, caret_key, caret_read, caret_step, says, unheld, watch, watches,
};
use super::rig::Did;
use super::rig::Rig;
use crate::machinery::kinds::{Kind, Stands, Teller};
use crate::probe::Job;
use crate::{Clipboard, Cx, Decision, GaveUp, Input, Peer, Wake};

/// One of each kind, the events those `teller` told.
fn kinds(teller: Teller) -> [Kind; 4] {
    let name = fixtures::uia(fixtures::changed(PropertyId::Name), 1);
    let name = Kind::of_event(teller, EventKind::UiaPropertyChanged, name.merge_key());
    [Kind::Command, Kind::Focus, name, Kind::Other]
}

/// A job of `kind` arrives as it would from outside.
#[track_caller]
fn arrives(rig: &mut Rig, kind: &Kind) -> Did {
    match kind {
        Kind::Command => unheld(rig, says("command")),
        Kind::Focus => rig.tell(EventKind::UiaFocus, 1),
        Kind::Event(..) => rig.tell(EventKind::UiaPropertyChanged, 1),
        Kind::Other => rig.step(Input::Probe(says("other"))),
    }
}

/// Waits for an answer of the application's.
async fn reads(cx: Cx) -> Result<(), GaveUp> {
    ask(cx, APP, 1).await
}

/// Waits for blocking work.
async fn works(mut cx: Cx) -> Result<(), GaveUp> {
    let _ = cx.blocking(Clipboard::read()).await;
    Ok(())
}

/// Waits for what is pending, which waits for an answer.
async fn pumps(mut cx: Cx) -> Result<(), GaveUp> {
    cx.queue(Job::new("pumped", reads));
    cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
    Ok(())
}

#[test]
fn a_waiting_job_is_replaced_by_a_newer_event_alone() {
    for older in 0..4 {
        for newer in 0..4 {
            let mut rig = Rig::listening_with(&[APP]);
            assert_eq!(rig.probe(reads), ["ask 40 Activate"]);
            let listener = Teller::Listener(rig.generation(Peer::Listener));
            let (older, newer) = (&kinds(listener)[older], &kinds(listener)[newer]);
            arrives(&mut rig, older).nothing();
            arrives(&mut rig, newer).nothing();
            let waiting = rig.reducer.dump().waiting();
            let logged = rig.decided();
            if let (Kind::Event(..), Kind::Event(..)) = (older, newer) {
                assert_eq!(
                    (waiting, logged),
                    (1, super::effects::lines(&[Decision::Replaced(listener)]))
                );
            } else {
                assert_eq!((waiting, logged), (2, vec![]), "{older:?}, {newer:?}");
            }
        }
    }
}

#[test]
fn a_caret_watch_is_the_one_wait_a_newer_job_ends() {
    type Waits = fn(&mut Rig) -> Did;
    let watched: &[&str] = &["ask 40 Caret", "keys held 1", "ask 40 Caret"];
    let waits: [(&str, Waits, &[&str]); 4] = [
        (
            "caret watch",
            |rig| caret_key(rig, watches).and(rig.answer(APP, caret_read())),
            watched,
        ),
        ("read", |rig| rig.probe(reads), &["ask 40 Activate"]),
        ("work", |rig| rig.probe(works), &["work ReadClipboard"]),
        ("paused", |rig| rig.probe(pumps), &["ask 40 Activate"]),
    ];
    for (name, wait, waited) in waits {
        for kind in 0..4 {
            let mut rig = Rig::listening_with(&[APP]);
            rig.focus_app();
            assert_eq!(wait(&mut rig), waited, "{name}");
            let kind = &kinds(Teller::Listener(rig.generation(Peer::Listener)))[kind];
            // Only a command ends a caret pass's ask: a focus waits for the
            // next pass.
            let withdraws = match kind {
                Kind::Command => true,
                Kind::Focus | Kind::Event(..) | Kind::Other => false,
            };
            let before = rig.reducer.dump();
            let arrived = arrives(&mut rig, kind);
            let after = rig.reducer.dump();
            if withdraws && name == "caret watch" {
                let ended = before.awaited().expect("it awaits the watch");
                assert_eq!(
                    rig.decided(),
                    super::effects::lines(&[Decision::Aborted(ended)])
                );
                let did = ["say Withdrawn", "say command", "cancel 40 Withdrawn"];
                assert_eq!(arrived, did, "{name}, {kind:?}");
                assert!(rig.idle());
            } else {
                assert_eq!(arrived, [""; 0], "{name}, {kind:?}");
                assert_eq!(rig.decided(), [""; 0], "{name}, {kind:?}");
                assert_eq!(after.front(), before.front(), "{name}, {kind:?}");
                assert_eq!(after.awaited(), before.awaited(), "{name}, {kind:?}");
                assert_eq!(after.paused(), before.paused(), "{name}, {kind:?}");
                assert_eq!(after.waiting(), 1, "{name}, {kind:?}");
            }
        }
    }
}

#[test]
fn a_caret_watch_with_reads_after_it_is_ended_by_a_command() {
    let mut rig = Rig::with(&[APP]);
    rig.focus_app();
    assert_eq!(
        caret_key(&mut rig, |mut cx| async move {
            let from = baseline(&mut cx).await;
            let focus = cx
                .read(|core| core.focus().node())
                .expect("a focus is committed");
            let _ = from;
            cx.send_caret_key()?;
            let mut question = focus.plan();
            question
                .about_text(caret_step)
                .expect("the focus has a text");
            question
                .about_text(|subject| step::Visible { subject })
                .expect("the focus has a text");
            let ended = cx.caret_pass(question).await;
            cx.say(format!("{:?}", ended.map(|_answers| ())));
            Ok(())
        }),
        ["ask 40 Caret"]
    );
    assert_eq!(
        rig.answer(APP, caret_read()),
        ["keys held 1", "ask 40 Caret Visible"]
    );
    let did = ["say Err(Withdrawn)", "say command", "cancel 40 Withdrawn"];
    assert_eq!(unheld(&mut rig, says("command")), did);
    assert_eq!(rig.decided(), ["aborted 9"]);
}

/// As NVDA does, it names the command, whichever came first.
#[test]
fn a_command_is_named_before_a_focus() {
    let mut rig = Rig::listening_with(&[APP]);
    rig.focus_app();
    assert_eq!(caret_key(&mut rig, watches), ["ask 40 Caret"]);
    arrives(&mut rig, &Kind::Focus).nothing();
    arrives(&mut rig, &Kind::Command).nothing();
    let did = [
        "keys held 1",
        "say Withdrawn",
        "ask Listener Read Ancestors",
    ];
    assert_eq!(rig.answer(APP, caret_read()), did);
    assert_eq!(rig.decided(), ["aborted 11"]);
}

#[test]
fn a_caret_watch_a_resumed_job_asks_behind_a_command_is_never_sent() {
    let mut rig = Rig::with(&[APP]);
    rig.focus_app();
    assert_eq!(
        caret_key(&mut rig, |mut cx| async move {
            let from = baseline(&mut cx).await;
            cx.queue(Job::new("pumped", reads));
            cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
            watch(&mut cx, from).await;
            Ok(())
        }),
        ["ask 40 Caret"]
    );
    assert_eq!(rig.answer(APP, caret_read()), ["ask 40 Activate"]);
    unheld(&mut rig, says("command")).nothing();
    let did = [
        "say Ok(None)",
        "keys held 1",
        "say Withdrawn",
        "say command",
    ];
    assert_eq!(rig.answer(APP, activated()), did);
    assert_eq!(rig.decided(), ["aborted 10"]);
}

#[test]
fn an_event_replaces_only_one_of_its_watch_and_key() {
    let told =
        |watch, tell: ReaderUiaTell| Kind::of_event(watch, tell.event.kind(), tell.merge_key());
    let changed = |property| fixtures::uia(fixtures::changed(property), 1);
    let watch = Teller::Follow(fixtures::request(1));
    let name = told(watch, changed(PropertyId::Name));
    assert!(name.replaces(&told(watch, changed(PropertyId::Name))));
    let others = [
        told(
            Teller::Follow(fixtures::request(2)),
            changed(PropertyId::Name),
        ),
        told(
            Teller::Listener(PeerGeneration(fixtures::request(1))),
            changed(PropertyId::Name),
        ),
        told(watch, changed(PropertyId::Value)),
    ];
    assert!(others.iter().all(|other| !name.replaces(other)));
    let foreground = fixtures::foreground(1).merge_key();
    let foreground = Kind::of_event(watch, EventKind::Foreground, foreground);
    assert!(!foreground.replaces(&foreground.clone()));
}

/// Only the change of a property told on a follow keeps the place of the one it
/// replaces: an MSAA event and each event the listener tells take the newer.
#[test]
fn only_a_followed_property_change_keeps_the_older_ones_place() {
    let listener = Teller::Listener(PeerGeneration(fixtures::request(1)));
    let follow = Teller::Follow(fixtures::request(1));
    let mut kept = Vec::new();
    for teller in [listener, follow] {
        for kind in EVENT_KINDS.iter().copied() {
            if Kind::of_event(teller, kind, None).stands() == Stands::InItsPlace {
                kept.push((teller, kind));
            }
        }
    }
    assert_eq!(kept, [(follow, EventKind::UiaPropertyChanged)]);
}

/// Two of one element that wait together both run, for each kind whose every
/// event NVDA says: its queue merges nothing (`eventHandler.py` 48 to 87), and
/// these speak at each: what the element is by then (`event_UIA_systemAlert`,
/// `event_UIA_dragDropEffect` and `event_UIA_dropTargetEffect`, whose
/// effects are read as each event is handled,
/// `NVDAObjects/UIA/__init__.py` 2516 to 2588; `event_liveRegionChange`,
/// `NVDAObjects/__init__.py` 1238; `ToolTip.event_show`,
/// `NVDAObjects/behaviors.py` 992). A change of a property says only what is
/// new, so the newer stands for both.
#[test]
fn two_waiting_events_that_each_speak_both_wait() {
    let waiting = |kind| {
        let mut rig = Rig::listening_with(&[APP]);
        assert_eq!(rig.probe(reads), ["ask 40 Activate"]);
        rig.tell(kind, 1).nothing();
        rig.tell(kind, 1).nothing();
        // A replaced one is logged so.
        let _ = rig.decided();
        rig.reducer.dump().waiting()
    };
    for kind in [
        EventKind::UiaSystemAlert,
        EventKind::UiaToolTipOpened,
        EventKind::UiaLiveRegionChanged,
        EventKind::UiaDragEffect,
        EventKind::UiaDropTargetEffect,
    ] {
        assert_eq!(waiting(kind), 2, "{kind:?}");
    }
    assert_eq!(waiting(EventKind::UiaPropertyChanged), 1);
}

/// Each UI Automation event the listener tells is queued as its row of the
/// table says, so that what waits for a focus sees each one.
#[test]
fn an_arrived_event_waits_as_a_focus_where_the_table_says_so() {
    let mut focuses = Vec::new();
    for kind in EVENT_KINDS.iter().copied() {
        if !matches!(
            kind.entry().teller,
            Told::ListenerFocusHandler | Told::ListenerGlobalGroup
        ) {
            continue;
        }
        let mut rig = Rig::listening_with(&[APP]);
        assert_eq!(rig.probe(reads), ["ask 40 Activate"]);
        let teller = Teller::Listener(rig.generation(Peer::Listener));
        rig.tell(kind, 1).nothing();
        assert_eq!(rig.reducer.dump().waiting(), 1, "{kind:?}");
        let waits = rig.reducer.focus_waits();
        let of_table = Kind::of_event(teller, kind, None);
        assert_eq!(waits, of_table == Kind::Focus, "{kind:?}");
        focuses.extend(waits.then_some(kind));
    }
    assert_eq!(focuses, [EventKind::UiaFocus]);
}

/// Only a focus asks for a pump at once, of the listener's events
/// (`internalWinEventHandler.py` 193, `eventHandler.py` 66); a destroy and a
/// console's events ask for none, as neither is taken.
#[test]
fn only_a_focus_asks_at_once_and_an_event_not_taken_asks_for_no_pump() {
    let (mut at_once, mut never) = (Vec::new(), Vec::new());
    for kind in EVENT_KINDS.iter().copied() {
        if kind.entry().teller == Told::OutpostTerminal {
            continue;
        }
        let mut rig = Rig::listening_with(&[APP]);
        let quiet = rig.reducer.next_due().map(Wake::at);
        let asked = rig.tell(kind, 1) != [""; 0];
        let _ = rig.decided();
        if asked {
            at_once.push(kind);
        } else if rig.reducer.next_due().map(Wake::at) == quiet {
            never.push(kind);
        }
    }
    assert_eq!(at_once, [EventKind::MsaaFocus, EventKind::UiaFocus]);
    let untaken = [
        EventKind::Destroy,
        EventKind::ConsoleCaret,
        EventKind::ConsoleUpdateRegion,
        EventKind::ConsoleUpdateSimple,
        EventKind::ConsoleUpdateScroll,
        EventKind::ConsoleLayout,
    ];
    assert_eq!(never, untaken);
}
