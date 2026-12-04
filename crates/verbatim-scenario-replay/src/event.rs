//! What Windows' callbacks give the listener, made from a recorded event. The
//! product's own callback for the rewrite is not written yet, and is to share
//! these rules.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use verbatim_model::event_kind::{EVENT_KINDS, EventKind, EventKindEntry, Source};
use verbatim_model::peer::Time;
use verbatim_model::property::{PropertyId, PropertyValues};
use verbatim_model::request::MsaaIds;
use verbatim_model::tell::{Payload, TellWindow};
use verbatim_model::{Pid, WindowHandle};
use verbatim_reader_rules_rewrite::event::{
    About, Front, Heard, Msaa, Object, Running, acceptance, named_window,
};
use verbatim_reader_rules_rewrite::platform::{Access, Platform, Transit, Value};
use verbatim_reader_rules_rewrite::values;
use verbatim_reader_rules_rewrite::world::{Element, WorldPlatform};
use verbatim_world::format::{Event, EventKind as Recorded, Hwnd, ProcessEvent, Signal};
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

/// UI Automation's number for the process id.
const PROCESS_ID: i32 = 30002;

/// Whether an event of this kind brings a payload, which no event made here
/// has.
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
fn entry(
    platform: &mut WorldPlatform,
    kinds: &BTreeSet<EventKind>,
    event: &Event,
) -> Option<&'static EventKindEntry> {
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
            (Source::Uia(wanted), Recorded::Uia { signal, .. }) => {
                matches!(signal, Signal::Event(name) if EVENTS.contains(&(name, wanted)))
            }
            _ => false,
        };
        // A window's destruction is not told (the crate's limits).
        of_source
            && entry.kind != EventKind::Destroy
            && kinds.contains(&entry.kind)
            && match entry.kind {
                EventKind::Foreground => {
                    !(kinds.contains(&EventKind::ShellForeground) && of_shell(platform, event))
                }
                EventKind::ShellForeground => of_shell(platform, event),
                _ => true,
            }
    })
}

/// What a callback that hears `kinds` posts at `now` for the recorded event
/// `number`; `None` for an event of no such kind.
///
/// # Errors
///
/// The event's kind, when it brings a payload.
pub(crate) fn heard(
    server: &Rc<RefCell<Server>>,
    now: SimTime,
    kinds: &BTreeSet<EventKind>,
    (number, event): (usize, &Event),
) -> Result<Option<Heard<Element>>, EventKind> {
    let platform = &mut WorldPlatform::new(Rc::clone(server));
    platform.now = now;
    let entry = entry(platform, kinds, event);
    let Some(entry) = entry else {
        return Ok(None);
    };
    let kind = entry.kind;
    if has_payload(kind) {
        return Err(kind);
    }
    let (object, window, process, thread, cached) = match &event.kind {
        Recorded::Uia { .. } => {
            // The check worker reads the parent's id, which is a call.
            let cached = entry.cached.iter().copied();
            let cached = cached.filter(|id| *id != PropertyId::ParentAutomationId);
            let cached: Vec<_> = cached.collect();
            let mut cache = values::cache_for(&cached);
            cache.push(PROCESS_ID);
            let Ok(element) = platform.event_sender(number, &cache) else {
                return Ok(None);
            };
            let Ok(runtime_id) = platform.runtime_id(&element) else {
                return Ok(None);
            };
            let window = values::own_window(platform, &element);
            let object = values::Object::Uia(element.clone());
            let of = (&object, window.unwrap_or(WindowHandle(0)));
            let process = match platform.cached(&element, PROCESS_ID, Access::Plain) {
                Ok(Value::I4(pid)) => u32::try_from(pid).ok().map(Pid),
                _ => None,
            };
            let cached = values::read(platform, of, &cached);
            let cached = cached.expect("a cache is never gone");
            let element = Transit::of(element);
            let object = Object::Uia {
                element,
                runtime_id,
            };
            (object, window, process, 0, cached)
        }
        Recorded::Win { object, thread, .. } => {
            let named = Some(WindowHandle(object.hwnd.0)).filter(|window| window.0 != 0);
            let Some((handle, window)) = named_window(platform, kind, named) else {
                return Ok(None);
            };
            let ids = MsaaIds {
                window: handle,
                object: object.object,
                child: object.child,
            };
            let front = Front::read(platform);
            let object = Object::Msaa(Box::new(Msaa { ids, window, front }));
            let cached = PropertyValues::default();
            (object, Some(handle), None, *thread, cached)
        }
    };
    let process = process.or_else(|| platform.window(window?)?.process);
    let running = process.and_then(|Pid(pid)| {
        let process = server.borrow_mut().process(now, pid).ok()?;
        (process.event == ProcessEvent::Start).then(|| Running {
            created: process.created,
            identity: match process.refused {
                Some(_) => String::new(),
                None => process.identity,
            },
        })
    });
    let hung = window.filter(|window| is_hung(server, now, *window));
    let hung = hung.and_then(|window| match acceptance(platform, window) {
        TellWindow::Found(facts) => Some(facts),
        TellWindow::NoWindow | TellWindow::Failed => None,
    });
    let about = About {
        kind,
        // Windows' own answer for a window that has gone.
        process: process.unwrap_or(Pid(0)),
        running,
        thread,
        at: Time(now.0),
        hung,
        cached,
        payload: Payload::None,
    };
    Ok(Some(Heard { about, object }))
}

/// Whether the recording says a window is hung.
pub(crate) fn is_hung(server: &RefCell<Server>, now: SimTime, window: WindowHandle) -> bool {
    let window = server.borrow_mut().window(now, Hwnd(window.0));
    window.is_ok_and(|window| window.hung)
}

/// Whether an event is of Program Manager or the taskbar, as `verbatim-ia2`'s
/// `is_shell_foreground_class` says.
fn of_shell(platform: &mut WorldPlatform, event: &Event) -> bool {
    let Recorded::Win { object, .. } = &event.kind else {
        return false;
    };
    let window = platform.window(WindowHandle(object.hwnd.0));
    window.is_some_and(|window| matches!(&*window.class, "Progman" | "Shell_TrayWnd"))
}
