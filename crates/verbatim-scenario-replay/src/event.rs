//! What Windows' callbacks give a reader, made from a recorded event: the
//! kind and the sender found from the recording, the rest built as the
//! product's callbacks build it (`verbatim_reader_rules_rewrite::event`).

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use verbatim_model::WindowHandle;
use verbatim_model::event_kind::{EVENT_KINDS, EventKind, EventKindEntry, Source, Teller};
use verbatim_model::property::PropertyId;
use verbatim_model::request::{FollowGroup, MsaaIds};
use verbatim_model::tell::TellWindow;
use verbatim_reader_rules_rewrite::event::{
    Heard, uia_cache, uia_heard, watched_window, win_heard,
};
use verbatim_reader_rules_rewrite::platform::Value;
use verbatim_reader_rules_rewrite::values;
use verbatim_reader_rules_rewrite::world::{Element, WorldPlatform};
use verbatim_world::format::{Event, EventKind as Recorded, Hwnd, Signal, Value as Changed};
use verbatim_world::{Server, SimTime};

/// UI Automation's numbers for the events a kind comes from, by the names a
/// recording has for them.
const EVENTS: &[(&str, i32)] = &[
    ("MenuOpened", 20003),
    ("AutomationFocusChanged", 20005),
    ("SelectionItem_ElementSelected", 20012),
    ("Text_TextSelectionChanged", 20014),
    ("Text_TextChanged", 20015),
    ("Window_WindowOpened", 20016),
];

/// UI Automation's number for a property's change.
const PROPERTY_CHANGED: i32 = 20004;

/// `FOCUS_PROPERTIES` in `crates/verbatim-uia/src/subscribe.rs`, by the names a
/// recording has for them, each with the property that Core is told of.
const FOCUS_PROPERTIES: &[(&str, PropertyId)] = &[
    ("Name", PropertyId::Name),
    ("ValueValue", PropertyId::Value),
    ("RangeValueValue", PropertyId::RangeValue),
    ("ToggleToggleState", PropertyId::States),
    ("IsEnabled", PropertyId::States),
    ("ExpandCollapseExpandCollapseState", PropertyId::States),
    ("HelpText", PropertyId::Description),
    ("ControllerFor", PropertyId::Suggestions),
];

/// The property Core is told of for a change, with its recorded value.
fn changed(signal: &Signal) -> Option<(PropertyId, &Changed)> {
    let Signal::Property { name, value } = signal else {
        return None;
    };
    let mut told = FOCUS_PROPERTIES.iter();
    told.find_map(|(each, property)| (each == name).then_some((*property, value)))
}

/// Whether an event of this kind brings a payload, which the listener is told
/// none of.
pub(crate) const fn has_payload(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::UiaNotification
            | EventKind::UiaProgress
            | EventKind::UiaPropertyChanged
            | EventKind::DesktopSwitch
    )
}

/// The kind a callback that hears `kinds` takes an event for.
fn entry(kinds: &BTreeSet<EventKind>, event: &Event) -> Option<&'static EventKindEntry> {
    let mut entries = EVENT_KINDS.iter();
    entries.find(|entry| {
        let of_source = match (entry.source, &event.kind) {
            (Source::WinEvent(wanted), Recorded::Win { event, .. }) => wanted == *event,
            (
                Source::WinEventOfObject {
                    event: wanted,
                    object: of,
                },
                Recorded::Win { event, object, .. },
            ) => (wanted, of) == (*event, object.object),
            (Source::Uia(PROPERTY_CHANGED), Recorded::Uia { signal, .. }) => {
                changed(signal).is_some()
            }
            (Source::Uia(wanted), Recorded::Uia { signal, .. }) => {
                matches!(signal, Signal::Event(name) if EVENTS.contains(&(name, wanted)))
            }
            _ => false,
        };
        // A window's destruction is not told (the crate's limits).
        of_source && entry.kind != EventKind::Destroy && kinds.contains(&entry.kind)
    })
}

/// What a callback that hears `kinds` posts at `now` for the recorded event
/// `number`; `None` for an event of no such kind.
///
/// # Panics
///
/// When the event brings a payload other than a changed property, as a desktop
/// switch does.
pub(crate) fn heard(
    server: &Rc<RefCell<Server>>,
    now: SimTime,
    kinds: &BTreeSet<EventKind>,
    (number, event): (usize, &Event),
) -> Option<Heard<Element>> {
    let platform = &mut WorldPlatform::new(Rc::clone(server));
    platform.now = now;
    let entry = entry(kinds, event)?;
    let kind = entry.kind;
    match &event.kind {
        Recorded::Uia { signal, .. } => {
            let change = changed(signal);
            assert!(
                change.is_some() || !has_payload(kind),
                "{kind:?} at {}",
                now.0
            );
            let cache = uia_cache(kind, change.map(|(property, _)| property));
            let sender = platform.event_sender(number, &cache).ok()?;
            let change = change.map(|(property, value)| (property, changed_value(value)));
            uia_heard(platform, kind, sender, change)
        }
        Recorded::Win { object, thread, .. } => {
            assert!(!has_payload(kind), "{kind:?} at {}", now.0);
            let ids = MsaaIds {
                window: WindowHandle(object.hwnd.0),
                object: object.object,
                child: object.child,
            };
            win_heard(platform, kind, ids, *thread)
        }
    }
}

/// A changed property's recorded value, as a callback reads it.
fn changed_value(value: &Changed) -> Value {
    match value {
        Changed::Text(text) => Value::Text(text.clone()),
        Changed::R8(number) => Value::R8(number.0),
        _ => Value::Absent,
    }
}

/// What an outpost's callback posts at `now` for an event of an element it
/// watches, with the facts of the element's nearest window; `None` for one of
/// no kind that `group` hears.
pub(crate) fn watched(
    server: &Rc<RefCell<Server>>,
    now: SimTime,
    group: FollowGroup,
    event: (usize, &Event),
) -> Option<(TellWindow, Heard<Element>)> {
    let kinds = EVENT_KINDS.iter();
    let kinds = kinds.filter(|entry| entry.teller == Teller::OutpostFollowGroup);
    let kinds = kinds.map(|entry| entry.kind);
    let kinds =
        kinds.filter(|kind| *kind != EventKind::UiaTextChanged || group == FollowGroup::Extended);
    let heard = heard(server, now, &kinds.collect(), event)?;
    let platform = &mut WorldPlatform::new(Rc::clone(server));
    platform.now = now;
    let cache = [values::uia::NATIVE_WINDOW];
    let element = platform.event_sender(event.0, &cache).ok()?;
    Some((watched_window(platform, &element), heard))
}

/// Whether the recording says a window is hung.
pub(crate) fn is_hung(server: &RefCell<Server>, now: SimTime, window: WindowHandle) -> bool {
    let window = server.borrow_mut().window(now, Hwnd(window.0));
    window.is_ok_and(|window| window.hung)
}
