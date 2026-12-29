//! The kinds the listener's hook tells `WinEvent`s as, and NVDA's early
//! filters, each rule over the event's ids and its window's class.

use verbatim_model::WindowHandle;
use verbatim_model::objects::MsaaIds;

use super::*;

/// The listener hooks an event for each kind the protocol gives its hook to tell,
/// and for no other, and each comes from a `WinEvent`. A kind with no row in
/// [`LISTENER_EVENTS`] would never be heard.
#[test]
fn the_hook_tells_each_of_the_hooks_kinds_and_no_other() {
    use crate::event_source::{Source, source};
    use std::collections::BTreeSet;
    use verbatim_protocol::peer::{Teller, tell::EVENT_KINDS};
    let hooked = BTreeSet::from(LISTENER_EVENTS.map(|(_, told)| told.kind()));
    for kind in EVENT_KINDS {
        let of_the_hook = kind.entry().teller == Teller::ListenerHook;
        assert_eq!(hooked.contains(kind), of_the_hook, "{kind:?}");
        let win_event = matches!(source(*kind), Source::WinEvent | Source::WinEventOfObject);
        assert!(win_event || !of_the_hook, "{kind:?}");
    }
}

/// Each raw event the listener hooks, by its number in `winuser.h` or
/// `AccessibleEventID.idl`, and the kind it is told as. The list is written
/// out, so that a wrong row or number of the hook's table fails here.
#[test]
fn each_hooked_event_is_told_as_its_own_kind() {
    use verbatim_protocol::peer::EventKind;
    let mut hooked = LISTENER_EVENTS.map(|(event, told)| (event, told.kind()));
    hooked.sort_by_key(|(event, _)| *event);
    let expected = [
        (event::SYSTEM_ALERT, EventKind::Alert),
        (event::SYSTEM_FOREGROUND, EventKind::Foreground),
        (event::SYSTEM_MENUSTART, EventKind::MenuStart),
        (event::SYSTEM_MENUEND, EventKind::MenuEnd),
        (event::SYSTEM_MENUPOPUPSTART, EventKind::PopupStart),
        (event::SYSTEM_MENUPOPUPEND, EventKind::PopupEnd),
        (event::SYSTEM_SCROLLINGSTART, EventKind::ScrollingStart),
        (event::SYSTEM_SWITCHEND, EventKind::SwitchEnd),
        (event::SYSTEM_DESKTOPSWITCH, EventKind::DesktopSwitch),
        (0x0105, EventKind::Ia2DocumentLoadComplete),
        (0x0110, EventKind::Ia2AttributeChanged),
        (0x0111, EventKind::Ia2PageChanged),
        (0x011B, EventKind::Ia2CaretMoved),
        (event::OBJECT_DESTROY, EventKind::Destroy),
        (event::OBJECT_SHOW, EventKind::Show),
        (event::OBJECT_HIDE, EventKind::Hide),
        (event::OBJECT_FOCUS, EventKind::MsaaFocus),
        (event::OBJECT_SELECTION, EventKind::Selection),
        (event::OBJECT_SELECTIONADD, EventKind::SelectionAdd),
        (event::OBJECT_SELECTIONREMOVE, EventKind::SelectionRemove),
        (event::OBJECT_SELECTIONWITHIN, EventKind::SelectionWithin),
        (event::OBJECT_STATECHANGE, EventKind::StateChange),
        (event::OBJECT_LOCATIONCHANGE, EventKind::SystemCaret),
        (event::OBJECT_NAMECHANGE, EventKind::NameChange),
        (
            event::OBJECT_DESCRIPTIONCHANGE,
            EventKind::DescriptionChange,
        ),
        (event::OBJECT_VALUECHANGE, EventKind::ValueChange),
        (event::OBJECT_LIVEREGIONCHANGED, EventKind::LiveRegionChange),
    ];
    assert_eq!(hooked, expected);
}

/// The hook's reads, scripted: the windows that exist with their classes,
/// one that is there but has no class Windows gives, the desktop window, the input
/// desktop, and every read made, in order.
#[derive(Default)]
struct Desk {
    windows: Vec<(WindowHandle, &'static str)>,
    nameless: Option<WindowHandle>,
    desktop: Option<WindowHandle>,
    input_opens: bool,
    made: Vec<&'static str>,
}

impl HookReads for Desk {
    fn is_window(&mut self, window: WindowHandle) -> Read<bool> {
        self.made.push("is window");
        let named = self.windows.iter().any(|(each, _)| *each == window);
        Ok(named || self.nameless == Some(window))
    }

    fn desktop(&mut self) -> Read<Option<WindowHandle>> {
        self.made.push("desktop");
        Ok(self.desktop)
    }

    fn class(&mut self, window: WindowHandle) -> Read<Result<Class, i32>> {
        self.made.push("class");
        let class = self.windows.iter().find(|(each, _)| *each == window);
        Ok(class.map_or(Err(1400), |(_, class)| Ok(Class::of(*class))))
    }

    fn input_desktop_opens(&mut self) -> Read<bool> {
        self.made.push("input desktop");
        Ok(self.input_opens)
    }
}

/// The desktop window of the hook's tests.
const DESK: WindowHandle = WindowHandle::of::<0x10>();

/// Window 42, of class `class`, beside the desktop.
fn desk(class: &'static str) -> Desk {
    Desk {
        windows: vec![(WindowHandle::of::<42>(), class), (DESK, "#32769")],
        desktop: Some(DESK),
        ..Desk::default()
    }
}

/// What the hook tells of `event` on object `id_object`, child `id_child`
/// of window `hwnd`, over `reads`.
fn heard(
    reads: &mut Desk,
    event: u32,
    hwnd: isize,
    (id_object, id_child): (i32, i32),
) -> Option<(Told, MsaaIds)> {
    let raw = RawWinEvent {
        event,
        hwnd,
        id_object,
        id_child,
    };
    let kept = listened(raw, reads).expect("the scripted reads never miss");
    kept.map(|(told, ids, _)| (told, ids))
}

const fn ids(window: WindowHandle, object: i32, child: i32) -> MsaaIds {
    MsaaIds {
        window,
        object,
        child,
    }
}

/// A destroy reads nothing and is told only of a window's own object,
/// the one NVDA acts on; of any other object, or of no window, it is
/// dropped.
#[test]
fn a_destroy_reads_nothing_and_is_told_only_of_a_windows_own_object() {
    let mut reads = desk("Notepad");
    let told = heard(&mut reads, event::OBJECT_DESTROY, 42, (objid::WINDOW, 0));
    assert_eq!(
        told,
        Some((
            Told::Destroy,
            ids(WindowHandle::of::<42>(), objid::WINDOW, 0)
        ))
    );
    // A window already gone is told all the same.
    let told = heard(&mut reads, event::OBJECT_DESTROY, 77, (objid::WINDOW, 0));
    assert_eq!(
        told.map(|(_, ids)| ids.window),
        Some(WindowHandle::of::<77>())
    );
    for object in [(objid::CLIENT, 0), (objid::WINDOW, 3), (5, 0)] {
        assert_eq!(heard(&mut reads, event::OBJECT_DESTROY, 42, object), None);
    }
    assert_eq!(heard(&mut reads, event::OBJECT_DESTROY, 0, (0, 0)), None);
    assert!(reads.made.is_empty(), "{:?}", reads.made);
}

/// A window's own object is told as its client's; an object at or past
/// the alert's, and a location change but the caret's, are dropped
/// unread; an end whose window is gone, or an event of no window, is the
/// desktop's, and any other gone window's event is dropped.
#[test]
fn the_hooks_objects_and_windows_are_nvdas() {
    let mut reads = desk("Notepad");
    let told = heard(&mut reads, event::OBJECT_FOCUS, 42, (objid::WINDOW, 0));
    assert_eq!(
        told,
        Some((Told::Focus, ids(WindowHandle::of::<42>(), objid::CLIENT, 0)))
    );
    // Its class says that it is there.
    assert_eq!(reads.made, ["class"]);
    let mut reads = desk("Notepad");
    for object in [objid::ALERT, -11] {
        assert_eq!(
            heard(&mut reads, event::OBJECT_FOCUS, 42, (object, 0)),
            None
        );
    }
    let moved = heard(
        &mut reads,
        event::OBJECT_LOCATIONCHANGE,
        42,
        (objid::CLIENT, 0),
    );
    assert_eq!(moved, None);
    assert!(reads.made.is_empty(), "{:?}", reads.made);
    let caret = heard(
        &mut reads,
        event::OBJECT_LOCATIONCHANGE,
        42,
        (objid::CARET, 0),
    );
    assert_eq!(caret.map(|(told, _)| told), Some(Told::SystemCaret));
    for end in [
        event::SYSTEM_MENUEND,
        event::SYSTEM_MENUPOPUPEND,
        event::SYSTEM_SWITCHEND,
    ] {
        let mut reads = desk("Notepad");
        let told = heard(&mut reads, end, 77, (objid::CLIENT, 0));
        assert_eq!(told.map(|(_, ids)| ids.window), Some(DESK), "{end:#x}");
        assert_eq!(reads.made, ["class", "is window", "desktop", "class"]);
    }
    let mut reads = desk("Notepad");
    let gone = heard(&mut reads, event::OBJECT_FOCUS, 77, (objid::CLIENT, 0));
    assert_eq!(gone, None);
    assert_eq!(reads.made, ["class", "is window"]);
    let none = heard(
        &mut desk("Notepad"),
        event::SYSTEM_SWITCHEND,
        0,
        (objid::CLIENT, 0),
    );
    assert_eq!(none.map(|(_, ids)| ids.window), Some(DESK));
}

/// A window that is there and whose class Windows does not give is told with none, as
/// NVDA's empty name, and an end of it is its own.
#[test]
fn a_window_with_no_class_is_told_unnamed() {
    let window = WindowHandle::of::<43>();
    for event in [event::OBJECT_FOCUS, event::SYSTEM_MENUEND] {
        let mut reads = Desk {
            nameless: Some(window),
            ..desk("Notepad")
        };
        let raw = RawWinEvent {
            event,
            hwnd: 43,
            id_object: objid::CLIENT,
            id_child: 0,
        };
        let kept = listened(raw, &mut reads).expect("the scripted reads never miss");
        let (_, told, class) = kept.expect("the window is there");
        assert_eq!((told.window, class), (window, Some(Class::Unnamed)));
        assert_eq!(reads.made, ["class", "is window"]);
    }
}

/// A desktop switch carries whether the input desktop opens, read as it
/// is heard, as NVDA's `processDesktopSwitchWinEvent` reads it; it names
/// no window, so it names the desktop's.
#[test]
fn a_desktop_switch_carries_whether_the_input_desktop_opens() {
    for opens in [true, false] {
        let mut reads = Desk {
            input_opens: opens,
            ..desk("Notepad")
        };
        let told = heard(&mut reads, event::SYSTEM_DESKTOPSWITCH, 0, (0, 0));
        let switched = Told::DesktopSwitch {
            input_desktop_open: opens,
        };
        assert_eq!(told, Some((switched, ids(DESK, objid::CLIENT, 0))));
        assert_eq!(reads.made, ["desktop", "class", "input desktop"]);
    }
}

/// Every event the listener hooks is told as its own kind, and an id it does not
/// hook is dropped unread.
#[test]
fn each_listened_event_is_told_as_its_own_kind() {
    for (event, told) in LISTENER_EVENTS {
        let object = if event == event::OBJECT_LOCATIONCHANGE {
            objid::CARET
        } else {
            objid::CLIENT
        };
        let mut reads = desk("Notepad");
        let kept = heard(&mut reads, event, 42, (object, 0)).map(|(told, _)| told.kind());
        // A destroy of a client object is no window's own.
        let expected = (told != Told::Destroy).then(|| told.kind());
        assert_eq!(kept, expected, "{event:#x}");
    }
    let mut reads = desk("Notepad");
    assert_eq!(heard(&mut reads, 0x8000, 42, (objid::CLIENT, 0)), None);
    assert_eq!(reads.made, [""; 0]);
}
