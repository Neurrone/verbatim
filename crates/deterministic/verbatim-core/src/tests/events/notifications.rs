//! Which UI Automation notifications are spoken, and what they stop.

use verbatim_model::{NotificationKind, NotificationProcessing};
use verbatim_protocol::peer::{
    DesktopEvent, FromListener, ListenerTell, NoWindow, ProcessKey, ProcessRun, fixtures,
};
use verbatim_rule_types::{Module, Origin};

use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::tests::rig::{Did, Rig, named};
use crate::tests::rules::{begin_module, ruled};
use crate::tests::{APP, inputs};

/// A notification of `text`, marked `processing`.
fn said(text: &str, processing: NotificationProcessing) -> DesktopEvent {
    DesktopEvent::Notification {
        text: text.to_owned(),
        kind: NotificationKind::Other,
        processing,
        activity: "AccSN1".to_owned(),
    }
}

/// One of an element in a window that `process` serves.
fn in_window(event: DesktopEvent, process: ProcessRun) -> ListenerTell {
    let mut tell = fixtures::uia(event, 7);
    tell.process = ProcessKey::Run(process);
    let checked = fixtures::checked();
    ListenerTell::Uia { tell, checked }
}

/// One of an element in no window, which `process` serves.
fn in_no_window(event: DesktopEvent, process: ProcessRun) -> ListenerTell {
    let program = named(ProcessKey::Run(process));
    let of = (NoWindow::InNone, program);
    ListenerTell::UiaInNoWindow(fixtures::uia_in_no_window(event, 7, of))
}

/// A later run of the application's process id.
fn another() -> ProcessRun {
    ProcessRun {
        created: APP.run().created + 1,
        ..APP.run()
    }
}

/// Core with the focus in the application.
fn focused() -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    inputs::first(&mut rig);
    rig
}

/// What Core did once told `tell`, judged by `module`, with the focus in the application,
/// and what it decided.
fn by_rules(module: Module, tell: ListenerTell) -> (Did, Vec<String>) {
    let mut rig = focused();
    let rules = begin_module(&mut rig, module);
    rig.decided();
    let tell = Box::new(tell);
    rig.tells(FromListener::Event { rules, tell }).nothing();
    (rig.pass(PUMP_MAX_DELAY), rig.decided())
}

/// The text of a notification is spoken when its program has the focus, in a window or in
/// none, and not when another has or nothing is focused.
#[test]
fn a_notification_is_spoken_while_its_program_has_the_focus() {
    let saved = || said("Saved", NotificationProcessing::All);
    for of in [in_window, in_no_window] {
        let mut rig = focused();
        assert_eq!(rig.heard_pumped(of(saved(), APP.run())), ["say Saved"]);
        rig.heard_pumped(of(saved(), another())).nothing();
        let mut unfocused = Rig::listening_with(&[APP]);
        unfocused.heard_pumped(of(saved(), APP.run())).nothing();
    }
}

/// One with no text says nothing and stops nothing, and one of spaces is "blank".
#[test]
fn a_notification_with_no_text_says_nothing() {
    let mut rig = focused();
    let mut told = |text| {
        let event = said(text, NotificationProcessing::MostRecent);
        rig.heard_pumped(in_window(event, APP.run()))
    };
    told("").nothing();
    assert_eq!(told(" "), ["stop all speech", "say Blank"]);
}

/// One marked "most recent" stops earlier speech, and any other is queued behind it.
#[test]
fn only_a_most_recent_notification_stops_earlier_speech() {
    let mut rig = focused();
    for (processing, stops) in [
        (NotificationProcessing::ImportantAll, false),
        (NotificationProcessing::ImportantMostRecent, true),
        (NotificationProcessing::All, false),
        (NotificationProcessing::MostRecent, true),
        (NotificationProcessing::CurrentThenMostRecent, false),
    ] {
        let did = rig.heard_pumped(in_window(said("Saved", processing), APP.run()));
        let expected: &[&str] = if stops {
            &["stop all speech", "say Saved"]
        } else {
            &["say Saved"]
        };
        assert_eq!(did, expected, "{processing:?}");
    }
}

/// One that a rule takes from any source is spoken whichever program has the focus, and
/// stops earlier speech as any other does.
#[test]
fn a_rule_has_another_programs_notification_spoken() {
    let allowing = |activity: &str| {
        let matched = format!(
            "backend = \"uia\"\n[event-rules.match]\nkind = \"notification\"\n\
             activity = \"{activity}\""
        );
        ruled(
            "\"any\"",
            &[("allow-any-source", matched)],
            Origin::Installed,
        )
    };
    let all = || said("Left half", NotificationProcessing::All);
    let newest = || said("Left half", NotificationProcessing::MostRecent);
    for of in [in_window, in_no_window] {
        let (did, _) = by_rules(allowing("AccSN1"), of(all(), another()));
        assert_eq!(did, ["say Left half"]);
        let (did, _) = by_rules(allowing("AccSN1"), of(newest(), another()));
        assert_eq!(did, ["stop all speech", "say Left half"]);
        let (did, _) = by_rules(allowing("else"), of(newest(), another()));
        did.nothing();
    }
}
