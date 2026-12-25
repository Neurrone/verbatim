//! The UI Automation events the listener hears across the desktop but the
//! focus's (`desktop_parts`), each raised by mockapp and heard by the
//! listener's registration, with what it tells.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{LiveSetting, NotificationKind, NotificationProcessing};
use verbatim_protocol::peer::{EventKind, UiaEvent};
use verbatim_reader_rules_rewrite::event::Said;
use verbatim_reader_rules_rewrite::registration::desktop_parts;

use crate::common::{Listener, MockApp};

/// Each kind, the node that raises it, UI Automation's number for its event
/// or property, and what it tells.
fn raised() -> Vec<(&'static str, i32, UiaEvent)> {
    let effect = |effect: &str| Ok(effect.to_owned());
    let percent = 4_300.try_into().expect("a percentage");
    let notification = UiaEvent::Notification {
        text: "Raised".to_owned(),
        kind: NotificationKind::ItemAdded,
        processing: NotificationProcessing::All,
        activity: "mockapp".to_owned(),
    };
    vec![
        ("notes", 20003, UiaEvent::MenuOpened),
        ("notes", 20012, UiaEvent::ElementSelected),
        ("notes", 20016, UiaEvent::WindowOpened),
        ("notes", 20035, notification),
        (
            "level",
            30047,
            UiaEvent::Progress {
                percent,
                place: Some((125, 210)),
            },
        ),
        ("notes", 20010, UiaEvent::SelectionAdded),
        ("notes", 20011, UiaEvent::SelectionRemoved),
        ("notes", 20024, UiaEvent::LiveRegionChanged),
        ("notes", 20000, UiaEvent::ToolTipOpened),
        ("notes", 20023, UiaEvent::SystemAlert),
        ("notes", 20008, UiaEvent::LayoutInvalidated),
        ("notes", 20026, UiaEvent::DragStarted),
        ("notes", 20027, UiaEvent::DragCancelled),
        ("notes", 20028, UiaEvent::DragCompleted),
        (
            "notes",
            30139,
            UiaEvent::DragEffect {
                effect: effect("Moves"),
            },
        ),
        (
            "notes",
            30142,
            UiaEvent::DropTargetEffect {
                effect: effect("Copies here"),
            },
        ),
        ("notes", 20036, UiaEvent::ActiveTextPosition),
    ]
}

/// Every kind the listener's global group tells is raised here.
fn kinds() -> Vec<EventKind> {
    let kinds: Vec<_> = raised().iter().map(|(_, _, event)| event.kind()).collect();
    let registered: Vec<_> = desktop_parts().iter().map(|part| part.kind).collect();
    assert_eq!(kinds, registered);
    kinds
}

/// Each event is heard once, as its own kind and with what it tells and
/// carries.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn delivered() {
    let mut app = MockApp::start_events();
    let listener = Listener::desktop();
    let kinds = kinds();
    for (node, number, expected) in raised() {
        app.apply(&format!("raise {node} {number}"));
        let heard = listener.uia_events(app.process(), &kinds, 1).remove(0);
        // How urgent it is comes with a live region's change alone.
        let live = heard.about.cached.answer(PropertyId::LiveSetting);
        let urgent = (expected == UiaEvent::LiveRegionChanged)
            .then_some(Ok(Some(PropertyValue::LiveSetting(LiveSetting::Polite))));
        assert_eq!(live.map(|read| read.value.clone()), urgent);
        assert_eq!(heard.about.said, Said::Uia(expected));
    }
}

/// Events raised one after another are heard in the order the application
/// raised them.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn order() {
    let mut app = MockApp::start_events();
    let listener = Listener::desktop();
    let kinds = kinds();
    for (node, number, _) in raised() {
        app.apply(&format!("raise {node} {number}"));
    }
    let heard = listener.uia_events(app.process(), &kinds, kinds.len());
    let heard: Vec<_> = heard.iter().map(|heard| heard.about.kind()).collect();
    assert_eq!(heard, kinds);
}
