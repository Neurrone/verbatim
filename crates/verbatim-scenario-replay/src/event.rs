//! What Windows' callbacks give a reader, made from a recorded event: the
//! kind and the sender found from the recording, the rest built as the
//! product's callbacks build it (`verbatim_reader_rules_rewrite::event`).

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use verbatim_model::WindowHandle;
use verbatim_model::event_kind::{EVENT_KINDS, EventKind, EventKindEntry, Source, Teller};
use verbatim_model::peer::window::TellWindow;
use verbatim_model::peer::{FollowGroup, MsaaIds};
use verbatim_model::property::PropertyId;
use verbatim_reader_rules_rewrite::event::{
    Heard, NotHeard, acceptance, uia_cache, uia_heard, win_heard,
};
use verbatim_reader_rules_rewrite::platform::Value;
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
/// `number`, a UI Automation one's sender in `nearest`, its follow's window,
/// when the callback is a follow's; `None` for an event of no such kind.
///
/// # Panics
///
/// When the event brings a payload other than a changed property, as a desktop
/// switch does, or a read of its cache is refused, which the world's
/// platform never does.
pub(crate) fn heard(
    server: &Rc<RefCell<Server>>,
    now: SimTime,
    kinds: &BTreeSet<EventKind>,
    (number, event): (usize, &Event),
    nearest: Option<WindowHandle>,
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
            let change = change.map(|(property, value)| (property, Ok(changed_value(value))));
            let heard = uia_heard(platform, kind, (sender, nearest), change);
            // As the reader's callback: an event whose sender is gone, or
            // has no runtime id or named process, is not heard.
            assert_ne!(
                heard.as_ref().err(),
                Some(&NotHeard::Refused),
                "the world's platform refuses no call"
            );
            heard.ok()
        }
        Recorded::Win { object, .. } => {
            assert!(!has_payload(kind), "{kind:?} at {}", now.0);
            let ids = MsaaIds {
                window: WindowHandle(object.hwnd.0),
                object: object.object,
                child: object.child,
            };
            win_heard(platform, kind, ids)
        }
    }
}

/// A changed property's recorded value, as a callback reads it.
fn changed_value(value: &Changed) -> Value {
    match value {
        Changed::Text(text) => Value::Text(text.clone()),
        Changed::R8(number) => Value::R8(number.0),
        Changed::Empty
        | Changed::Bool(_)
        | Changed::I4(_)
        | Changed::I4s(_)
        | Changed::R8s(_)
        | Changed::Element(_)
        | Changed::Elements(_)
        | Changed::NotSupported
        | Changed::Mixed
        | Changed::Failed(_)
        | Changed::Other(_) => Value::Absent,
    }
}

/// What an outpost's callback posts at `now` for an event of an element it
/// watches in nearest window `window`, as its registration was given it,
/// with that window's facts; `None` for one of no kind that `group` hears.
pub(crate) fn watched(
    server: &Rc<RefCell<Server>>,
    now: SimTime,
    (window, group): (WindowHandle, FollowGroup),
    event: (usize, &Event),
) -> Option<(TellWindow, Heard<Element>)> {
    let kinds = EVENT_KINDS.iter();
    let kinds = kinds.filter(|entry| entry.teller == Teller::OutpostFollowGroup);
    let kinds = kinds.map(|entry| entry.kind);
    let kinds =
        kinds.filter(|kind| *kind != EventKind::UiaTextChanged || group == FollowGroup::Extended);
    let heard = heard(server, now, &kinds.collect(), event, Some(window))?;
    let platform = &mut WorldPlatform::new(Rc::clone(server));
    platform.now = now;
    Some((Ok(acceptance(platform, window)), heard))
}

/// Whether the recording says a window is hung.
pub(crate) fn is_hung(server: &RefCell<Server>, now: SimTime, window: WindowHandle) -> bool {
    let window = server.borrow_mut().window(now, Hwnd(window.0));
    window.is_ok_and(|window| window.hung)
}

/// The recorder hears and caches what the replay takes from a recording: an
/// event it never registers is absent from the world, and neither reader
/// counts that as a miss.
#[cfg(all(test, windows))]
mod recorder {
    use verbatim_capture::names::{EVENT_CACHE, FIRST_PROPERTY, PROPERTIES};
    use verbatim_capture::uia::{GLOBAL_EVENTS, GLOBAL_PROPERTIES, LOCAL_EVENTS, LOCAL_PROPERTIES};

    use super::*;

    #[test]
    fn every_event_and_property_the_replay_takes_is_registered() {
        // The focus comes to a handler of its own, which `listen` adds.
        let events = GLOBAL_EVENTS.iter().chain(&LOCAL_EVENTS);
        let events: BTreeSet<_> = events.chain(&["AutomationFocusChanged"]).collect();
        let unheard = EVENTS.iter().filter(|(name, _)| !events.contains(name));
        let unheard: Vec<_> = unheard.collect();
        assert!(unheard.is_empty(), "not registered: {unheard:?}");
        let properties: BTreeSet<_> = GLOBAL_PROPERTIES.iter().chain(&LOCAL_PROPERTIES).collect();
        let unheard = FOCUS_PROPERTIES
            .iter()
            .filter(|(name, _)| !properties.contains(name));
        let unheard: Vec<_> = unheard.collect();
        assert!(unheard.is_empty(), "not registered: {unheard:?}");
    }

    /// What [`heard`] asks of a UI Automation event's sender is in what comes
    /// with each event.
    #[test]
    fn every_property_the_replay_reads_of_a_sender_comes_with_its_event() {
        let mut uncached = BTreeSet::new();
        for entry in EVENT_KINDS {
            let Source::Uia(source) = entry.source else {
                continue;
            };
            let changes: Vec<_> = if source == PROPERTY_CHANGED {
                FOCUS_PROPERTIES
                    .iter()
                    .map(|(_, property)| Some(*property))
                    .collect()
            } else {
                vec![None]
            };
            let caches = changes
                .into_iter()
                .map(|changed| uia_cache(entry.kind, changed));
            for id in caches.flatten() {
                let name = usize::try_from(id - FIRST_PROPERTY).ok();
                let name = name.and_then(|place| PROPERTIES.get(place));
                let name = name.expect("a property UI Automation names");
                if !EVENT_CACHE.contains(name) {
                    uncached.insert((*name, entry.kind));
                }
            }
        }
        assert!(uncached.is_empty(), "not cached: {uncached:?}");
    }
}
