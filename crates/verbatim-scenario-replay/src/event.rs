//! What Windows' callbacks give a reader, made from a recorded event. The
//! product's own callbacks for the rewrite are not written yet, and are to
//! share these rules.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::rc::Rc;

use verbatim_model::event_kind::{EVENT_KINDS, EventKind, EventKindEntry, Source, Teller};
use verbatim_model::peer::Time;
use verbatim_model::property::{Number, PropertyId, PropertyValue, PropertyValues};
use verbatim_model::request::{FollowGroup, MsaaIds};
use verbatim_model::tell::{Payload, TellWindow};
use verbatim_model::{Pid, WindowHandle};
use verbatim_reader_rules_rewrite::event::{
    About, Front, Heard, Msaa, Object, acceptance, named_window,
};
use verbatim_reader_rules_rewrite::platform::{Access, Platform, Transit, Value};
use verbatim_reader_rules_rewrite::world::{Element, WorldPlatform, running};
use verbatim_reader_rules_rewrite::{nearest_window, values};
use verbatim_world::format::{
    Event, EventKind as Recorded, Hwnd, ProcessEvent, Signal, Value as Changed,
};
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

/// UI Automation's number for the process id.
const PROCESS_ID: i32 = 30002;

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
    let change = match &event.kind {
        Recorded::Uia { signal, .. } => changed(signal),
        Recorded::Win { .. } => None,
    };
    assert!(
        change.is_some() || !has_payload(kind),
        "{kind:?} at {}",
        now.0
    );
    let (object, window, process, thread, (cached, payload)) = match &event.kind {
        Recorded::Uia { .. } => {
            // The check worker reads the parent's id, which is a call.
            let cached = entry.cached.iter().copied();
            let cached = cached.filter(|id| *id != PropertyId::ParentAutomationId);
            let cached: Vec<_> = cached.collect();
            let changed = change.map(|(property, _)| property);
            let all: Vec<_> = cached.iter().copied().chain(changed).collect();
            let mut cache = values::cache_for(&all);
            cache.push(PROCESS_ID);
            let element = platform.event_sender(number, &cache).ok()?;
            let runtime_id = platform.runtime_id(&element).ok()?;
            let window = values::own_window(platform, &element);
            let object = values::Object::Uia(element.clone());
            let of = (&object, window.unwrap_or(WindowHandle(0)));
            let process = match platform.cached(&element, PROCESS_ID, Access::Plain) {
                Ok(Value::I4(pid)) => u32::try_from(pid).ok().map(Pid),
                _ => None,
            };
            let cached = values::read(platform, of, &cached);
            let cached = cached.expect("a cache is never gone");
            let payload = change.map(|change| property_changed(platform, of, change));
            let element = Transit::of(element);
            let object = Object::Uia {
                element,
                runtime_id,
            };
            (object, window, process, None, (cached, payload))
        }
        Recorded::Win { object, thread, .. } => {
            let named = Some(WindowHandle(object.hwnd.0)).filter(|window| window.0 != 0);
            let (handle, window) = named_window(platform, kind, named)?;
            let ids = MsaaIds {
                window: handle,
                object: object.object,
                child: object.child,
            };
            let front = Front::read(platform);
            let object = Object::Msaa(Box::new(Msaa { ids, window, front }));
            let cached = PropertyValues::default();
            let thread = NonZeroU32::new(*thread);
            (object, Some(handle), None, thread, (cached, None))
        }
    };
    // An event whose process Windows does not name, as for a window that
    // has gone, is not heard: nothing tells Core of an event of a process it
    // was not told of.
    let process = process.or_else(|| platform.window(window?)?.process)?;
    let running = {
        let Pid(pid) = process;
        let recorded = server.borrow_mut().process(now, pid).ok();
        recorded
            .filter(|recorded| recorded.event == ProcessEvent::Start)
            .map(running)
    };
    let hung = window.filter(|window| is_hung(server, now, *window));
    let hung = hung.and_then(|window| match acceptance(platform, window) {
        TellWindow::Found(facts) => Some(facts),
        TellWindow::NoWindow | TellWindow::Failed => None,
    });
    let about = About {
        kind,
        process,
        running,
        thread,
        at: Time(now.0),
        hung,
        cached,
        payload: payload.unwrap_or(Payload::None),
    };
    Some(Heard { about, object })
}

/// A changed property with its recorded value. Core's states are made of
/// several properties, so theirs comes from the event's cache. Whether there
/// are suggestions is a call, which Core asks for.
fn property_changed(
    platform: &mut WorldPlatform,
    of: (&values::Object<WorldPlatform>, WindowHandle),
    (property, value): (PropertyId, &Changed),
) -> Payload {
    let value = match value {
        _ if property == PropertyId::States => {
            let states = values::read(platform, of, &[property]);
            states.ok().and_then(|mut states| states.0.pop()?.value)
        }
        Changed::Text(text) if !text.is_empty() => Some(PropertyValue::Text(text.clone())),
        Changed::R8(number) => Some(PropertyValue::Number(Number(number.0))),
        _ => None,
    };
    Payload::PropertyChanged { property, value }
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
    let window = match nearest_window(platform, &element) {
        Ok(Some(window)) => acceptance(platform, window),
        Ok(None) => TellWindow::NoWindow,
        Err(_) => TellWindow::Failed,
    };
    Some((window, heard))
}

/// Whether the recording says a window is hung.
pub(crate) fn is_hung(server: &RefCell<Server>, now: SimTime, window: WindowHandle) -> bool {
    let window = server.borrow_mut().window(now, Hwnd(window.0));
    window.is_ok_and(|window| window.hung)
}
