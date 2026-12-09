//! The kinds of job, against each other and against what a job may wait for.

use crate::commands::Pressed;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::{AbortedBy, Outcome, PeerGeneration, Tell, Told, fixtures, step};
use verbatim_model::property::{PropertyId, RuntimeId};
use verbatim_model::tell::Payload;

use super::Did;
use super::{
    APP, Rig, activated, ask, baseline, caret_key, caret_read, caret_watch, says, unheld, watch,
    watches,
};
use crate::machinery::kinds::{Kind, Teller};
use crate::probe::Job;
use crate::{Clipboard, Cx, Decision, GaveUp, Input, Peer};

/// One of each kind, the events those `teller` told.
fn kinds(teller: Teller) -> [Kind; 4] {
    let name = fixtures::tell(EventKind::NameChange, 1);
    [
        Kind::Command,
        Kind::Focus,
        Kind::of_event(teller, &name, false),
        Kind::Other,
    ]
}

/// A job of `kind` arrives as it would from outside.
#[track_caller]
fn arrives(rig: &mut Rig, kind: &Kind) -> Did {
    match kind {
        Kind::Command => unheld(rig, says("command")),
        Kind::Focus => rig.tell(EventKind::UiaFocus, 1),
        Kind::Event(..) => rig.tell(EventKind::NameChange, 1),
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
    cx.run_pending(&Pressed::fixture()).await;
    Ok(())
}

#[test]
fn a_waiting_job_is_replaced_by_a_newer_event_alone() {
    for older in 0..4 {
        for newer in 0..4 {
            let mut rig = Rig::new();
            rig.listening();
            rig.up(APP);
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
                    (1, super::lines(&[Decision::Replaced(listener)]))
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
    let watched: &[&str] = &["ask 40 Caret", "keys held 1", "ask 40 WaitForCaret"];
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
            let mut rig = Rig::new();
            rig.listening();
            rig.up(APP);
            rig.focus_app();
            assert_eq!(wait(&mut rig), waited, "{name}");
            let kind = &kinds(Teller::Listener(rig.generation(Peer::Listener)))[kind];
            let by = match kind {
                Kind::Command => Some(AbortedBy::Command),
                Kind::Focus => Some(AbortedBy::Focus),
                Kind::Event(..) | Kind::Other => None,
            };
            let before = rig.reducer.dump();
            let arrived = arrives(&mut rig, kind);
            let after = rig.reducer.dump();
            if let Some(by) = by.filter(|_| name == "caret watch") {
                let ended = before.awaited().expect("it awaits the watch");
                assert_eq!(rig.decided(), super::lines(&[Decision::Aborted(ended, by)]));
                let then = match by {
                    AbortedBy::Command => "say command",
                    AbortedBy::Focus => "ask Listener Read Ancestors",
                };
                let did = [
                    format!("say Ended({by:?})"),
                    then.to_owned(),
                    "cancel 40 Withdrawn".to_owned(),
                ];
                assert_eq!(arrived, did, "{name}, {kind:?}");
                if by == AbortedBy::Focus {
                    // The focus job reads the focus's element, which is gone.
                    rig.answer(Peer::Listener, Outcome::NotThere).nothing();
                    let gave_up = "gave up focus after waiting: GaveUp(Unanswered(NotThere))";
                    assert_eq!(rig.decided(), [gave_up], "{name}, {kind:?}");
                }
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
    let mut rig = Rig::new();
    rig.up(APP);
    rig.focus_app();
    assert_eq!(
        caret_key(&mut rig, |mut cx| async move {
            let from = baseline(&mut cx).await;
            let focus = cx
                .read(|core| core.focus().node())
                .expect("a focus is committed");
            let (mut question, _watched) = focus.after_key(caret_watch(from));
            question.about(|subject| step::Visible { subject });
            let ended = cx.send_key_then_ask(question).await;
            cx.say(format!("{:?}", ended.map(|_answers| ())));
            Ok(())
        }),
        ["ask 40 Caret"]
    );
    assert_eq!(
        rig.answer(APP, caret_read()),
        ["keys held 1", "ask 40 WaitForCaret Visible"]
    );
    let did = [
        "say Err(Ended(Command))",
        "say command",
        "cancel 40 Withdrawn",
    ];
    assert_eq!(unheld(&mut rig, says("command")), did);
    assert_eq!(rig.decided(), ["aborted 9 by Command"]);
}

/// As NVDA does, it names the command, whichever came first.
#[test]
fn a_command_is_named_before_a_focus() {
    let mut rig = Rig::new();
    rig.listening();
    rig.up(APP);
    rig.focus_app();
    assert_eq!(caret_key(&mut rig, watches), ["ask 40 Caret"]);
    arrives(&mut rig, &Kind::Focus).nothing();
    arrives(&mut rig, &Kind::Command).nothing();
    let did = [
        "keys held 1",
        "say Ended(Command)",
        "ask Listener Read Ancestors",
    ];
    assert_eq!(rig.answer(APP, caret_read()), did);
    assert_eq!(rig.decided(), ["aborted 11 by Command"]);
}

#[test]
fn a_caret_watch_a_resumed_job_asks_behind_a_command_is_never_sent() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.focus_app();
    assert_eq!(
        caret_key(&mut rig, |mut cx| async move {
            let from = baseline(&mut cx).await;
            cx.queue(Job::new("pumped", reads));
            cx.run_pending(&Pressed::fixture()).await;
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
        "say Ended(Command)",
        "say command",
    ];
    assert_eq!(rig.answer(APP, activated()), did);
    assert_eq!(rig.decided(), ["aborted 10 by Command"]);
}

#[test]
fn an_event_replaces_only_one_of_its_watch_and_key() {
    let told = |watch, tell: Tell| Kind::of_event(watch, &tell, false);
    let changed = |property| {
        let payload = Payload::PropertyChanged {
            property,
            value: None,
        };
        Tell {
            payload,
            ..fixtures::tell(EventKind::UiaPropertyChanged, 1)
        }
    };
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
    let foreground = told(watch, fixtures::foreground(1));
    assert!(!foreground.replaces(&foreground.clone()));
}

/// An element with an empty runtime id is told from no other
/// (`Identity::element`), so two of its events never merge: NVDA's queue
/// merges nothing (`docs/parity/alerts.md`).
#[test]
fn an_event_of_an_element_with_an_empty_runtime_id_replaces_none() {
    let told = |tell: Tell| Kind::of_event(Teller::Follow(fixtures::request(1)), &tell, false);
    let nameless = || {
        let mut tell = fixtures::tell(EventKind::UiaPropertyChanged, 1);
        tell.payload = Payload::PropertyChanged {
            property: PropertyId::Name,
            value: None,
        };
        tell.object = Told::Element {
            token: fixtures::sent(1, 1),
            runtime_id: RuntimeId(Vec::new()),
        };
        tell
    };
    assert!(!told(nameless()).replaces(&told(nameless())));
}
