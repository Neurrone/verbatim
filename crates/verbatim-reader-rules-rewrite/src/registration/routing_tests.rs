//! A handler's invocation routed to what its root is handed: an event and
//! a focus heard from the sender's cache, a followed property's change
//! with its value, and nothing for a property no follow asks, a kind no
//! handler is added for, or a sender whose runtime id is not read.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::fixtures::{TRACE, element_key};
use verbatim_protocol::peer::{AppName, ProcessKey, ProcessRun, Program, Time};
use verbatim_windows_calls::api::callback::UiaCallback;
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::raw::{Raw, RawAnswer};
use verbatim_windows_calls::utf16::Utf16;

use super::{Desktop, heard};
use crate::event::{Heard, Listened, Said, uia_cache};
use crate::platform::Value;
use crate::scripted::{Scripted, el, scripted};
use crate::values::uia::{NAME, RUNTIME_ID};
use verbatim_protocol::peer::UiaEvent;
use verbatim_windows_calls::object::ObjectId;

const NOTEPAD: Pid = Pid::of::<8120>();

/// A platform whose sender, Notepad's, answers from its cache each id an
/// event of `kind` telling `changed` caches, `runtime_id` its runtime id.
fn cached_sender(kind: EventKind, changed: Option<PropertyId>, runtime_id: &Value) -> Scripted {
    let mut script = scripted();
    for property in uia_cache(kind, changed) {
        script.world().caches("sender", property, &Value::Absent);
    }
    script
        .world()
        .caches("sender", UiaPropertyId(30002), &Value::I4(8120));
    script
        .world()
        .caches("sender", UiaPropertyId(30020), &Value::I4(31));
    script.world().caches("sender", RUNTIME_ID, runtime_id);
    script
}

/// [`cached_sender`] with a runtime id, and its window's and process's
/// facts.
fn sender(kind: EventKind, changed: Option<PropertyId>) -> Scripted {
    let mut script = cached_sender(kind, changed, &Value::I4s(vec![42, 1]));
    let notepad = Program {
        key: ProcessKey::Run(ProcessRun {
            pid: NOTEPAD,
            created: 1,
        }),
        name: AppName::of("notepad"),
    };
    script.world().program(NOTEPAD, Some(notepad));
    script.world().hung(WindowHandle::of::<31>(), false);
    script.world().now(Time(0));
    script
}

fn delivered(
    platform: &mut Scripted,
    kind: EventKind,
    callback: UiaCallback<ObjectId>,
) -> Option<Heard<ObjectId>> {
    match heard(platform.api(), Desktop, kind, callback, TRACE)? {
        Listened::Uia(heard) => Some(heard),
        Listened::WinEvent(tell) => panic!("a UI Automation handler heard {tell:?}"),
    }
}

/// A focus and an event are heard from the sender's cache, as their kind,
/// of the sender's process, with every call the platform answers made.
#[test]
fn a_focus_and_an_event_are_heard_from_the_senders_cache() {
    for (kind, callback) in [
        (
            EventKind::UiaFocus,
            UiaCallback::Focus {
                sender: el("sender"),
            },
        ),
        (
            EventKind::UiaMenuOpened,
            UiaCallback::Event {
                sender: el("sender"),
                event: 20003,
            },
        ),
    ] {
        let mut platform = sender(kind, None);
        let heard = delivered(&mut platform, kind, callback).expect("heard");
        assert_eq!((heard.about.kind(), heard.about.process), (kind, NOTEPAD));
        assert_eq!(heard.object.runtime_id, element_key(&[42, 1]));
        assert!(platform.world().done(), "{kind:?}: {platform:?}");
    }
}

/// A followed property's change is heard with its value, as the property
/// the follow tells Core of.
#[test]
fn a_followed_propertys_change_is_heard_with_its_value() {
    let kind = EventKind::UiaPropertyChanged;
    let mut platform = sender(kind, Some(PropertyId::Name));
    let heard = delivered(
        &mut platform,
        kind,
        UiaCallback::Property {
            sender: el("sender"),
            property: NAME,
            // A `VT_BSTR`, as UI Automation hands the new value.
            value: Raw::Variant(Box::new(RawAnswer {
                vt: 8,
                v: Raw::Str(Utf16::from("Saved")),
            })),
        },
    )
    .expect("heard");
    let Said::Uia(UiaEvent::PropertyChanged(change)) = &heard.about.said else {
        panic!("{:?}", heard.about.said);
    };
    assert_eq!(change.property().id(), PropertyId::Name);
    assert_eq!(
        change.value(),
        &Ok(Some(PropertyValue::Text("Saved".to_owned())))
    );
    assert!(platform.world().done(), "{platform:?}");
}

/// A change of a property no follow asks, and an invocation of a kind no
/// handler is added for, are dropped with no call made.
#[test]
fn an_invocation_no_handler_asks_is_dropped_unread() {
    let mut platform = scripted();
    let unasked = UiaCallback::Property {
        sender: el("sender"),
        // The control type, which no follow asks.
        property: UiaPropertyId(30003),
        value: Raw::Int(50004),
    };
    assert!(delivered(&mut platform, EventKind::UiaPropertyChanged, unasked).is_none());
    let structure = UiaCallback::Structure {
        sender: el("sender"),
        change: 0,
    };
    assert!(delivered(&mut platform, EventKind::UiaFocus, structure).is_none());
    assert!(platform.world().done(), "{platform:?}");
}

/// A sender with no runtime id is not heard: one UI Automation has none
/// for, whose cache answers that the property is not supported, as a simple
/// MSAA child whose parent cannot be read does
/// (`uia-facts/uia-answers-some-calls-in-the-client/`), and one whose id is
/// empty.
#[test]
fn a_sender_with_no_runtime_id_is_not_heard() {
    let kind = EventKind::UiaFocus;
    for none in [Value::Absent, Value::I4s(Vec::new())] {
        // Its process is known, so only the runtime id stops it.
        let mut platform = cached_sender(kind, None, &none);
        let focus = UiaCallback::Focus {
            sender: el("sender"),
        };
        let (heard, lines) =
            verbatim_test_log::logged(|| delivered(&mut platform, kind, focus).is_some());
        assert!(!heard, "{none:?}");
        assert!(
            !verbatim_test_log::kinds(&lines).contains(&verbatim_log::LineKind::Defect),
            "{none:?}: {lines:?}"
        );
    }
}

/// A follow's change is heard with its request and the facts of the
/// followed element's nearest window, read for it: here a window gone,
/// which has none.
#[test]
fn a_follows_event_is_heard_with_its_request_and_its_windows_facts() {
    let kind = EventKind::UiaPropertyChanged;
    let mut platform = sender(kind, Some(PropertyId::Name));
    platform.world().window(WindowHandle::of::<31>(), None);
    let number = verbatim_protocol::peer::fixtures::request(6);
    let callback = UiaCallback::Property {
        sender: el("sender"),
        property: NAME,
        value: Raw::Variant(Box::new(RawAnswer {
            vt: 8,
            v: Raw::Str(Utf16::from("Saved")),
        })),
    };
    let heard = heard(
        platform.api(),
        super::Follow(number, WindowHandle::of::<31>()),
        kind,
        callback,
        TRACE,
    )
    .expect("heard");
    assert_eq!(heard.number, number);
    assert!(matches!(heard.window, Ok(None)), "{:?}", heard.window);
    assert_eq!(
        (heard.heard.about.kind(), heard.heard.about.process),
        (kind, NOTEPAD)
    );
    assert!(platform.world().done(), "{platform:?}");
}
