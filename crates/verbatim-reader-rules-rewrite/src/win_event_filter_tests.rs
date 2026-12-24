//! The kinds the listener's hook tells `WinEvent`s as, and NVDA's early
//! filters, each rule over the event's ids and its window's class.

use verbatim_model::WindowHandle;
use verbatim_model::objects::MsaaIds;

use super::*;

/// Every event the listener hooks is told as a kind the model gives the
/// hook as its teller, from a `WinEvent`.
#[test]
fn the_hook_tells_only_the_hooks_kinds() {
    use crate::event_source::{Source, source};
    use verbatim_protocol::peer::Teller;
    for (event, told) in LISTENER_EVENTS {
        let kind = told.kind();
        assert_eq!(kind.entry().teller, Teller::ListenerHook, "{event:#x}");
        assert!(
            matches!(source(kind), Source::WinEvent | Source::WinEventOfObject),
            "{event:#x}"
        );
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
        (0x0002, EventKind::Alert),
        (0x0003, EventKind::Foreground),
        (0x0004, EventKind::MenuStart),
        (0x0005, EventKind::MenuEnd),
        (0x0006, EventKind::PopupStart),
        (0x0007, EventKind::PopupEnd),
        (0x0012, EventKind::ScrollingStart),
        (0x0015, EventKind::SwitchEnd),
        (0x0020, EventKind::DesktopSwitch),
        (0x0105, EventKind::Ia2DocumentLoadComplete),
        (0x0110, EventKind::Ia2AttributeChanged),
        (0x0111, EventKind::Ia2PageChanged),
        (0x011B, EventKind::Ia2CaretMoved),
        (0x8001, EventKind::Destroy),
        (0x8002, EventKind::Show),
        (0x8003, EventKind::Hide),
        (0x8005, EventKind::MsaaFocus),
        (0x8006, EventKind::Selection),
        (0x8007, EventKind::SelectionAdd),
        (0x8008, EventKind::SelectionRemove),
        (0x8009, EventKind::SelectionWithin),
        (0x800A, EventKind::StateChange),
        (0x800B, EventKind::SystemCaret),
        (0x800C, EventKind::NameChange),
        (0x800D, EventKind::DescriptionChange),
        (0x800E, EventKind::ValueChange),
        (0x8019, EventKind::LiveRegionChange),
    ];
    assert_eq!(hooked, expected);
}

/// The hook's reads, scripted: the windows that exist with their classes,
/// the desktop window, the input desktop, and every read made, in order.
#[derive(Default)]
struct Desk {
    windows: Vec<(WindowHandle, &'static str)>,
    desktop: Option<WindowHandle>,
    input_opens: bool,
    made: Vec<&'static str>,
}

impl HookReads for Desk {
    fn is_window(&mut self, window: WindowHandle) -> Read<bool> {
        self.made.push("is window");
        Ok(self.windows.iter().any(|(each, _)| *each == window))
    }

    fn desktop(&mut self) -> Read<Option<WindowHandle>> {
        self.made.push("desktop");
        Ok(self.desktop)
    }

    fn class(&mut self, window: WindowHandle) -> Read<String> {
        self.made.push("class");
        let class = self.windows.iter().find(|(each, _)| *each == window);
        Ok(class.map_or_else(String::new, |(_, class)| (*class).to_owned()))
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
    listened(raw, reads).expect("the scripted reads never miss")
}

const fn ids(window: WindowHandle, object: i32, child: i32) -> MsaaIds {
    MsaaIds {
        window,
        object,
        child,
    }
}

/// NVDA's drops by the window's class
/// (`IAccessibleHandler/internalWinEventHandler.py` 137 to 170), each
/// beside an event it keeps: Excel's custom objects, the IME candidate
/// window's menu events, Program Manager's and the taskbar's foreground,
/// and Windows Live Messenger's hidden window.
#[test]
fn the_hook_drops_by_the_windows_class_as_nvda_does() {
    let client = (objid::CLIENT, CHILDID_SELF);
    let ime = "Microsoft.IME.UIManager.CandidateWindow.Host";
    let cases = [
        ("EXCEL7", EVENT_OBJECT_NAMECHANGE, (3, 0), false),
        ("EXCEL7", EVENT_OBJECT_NAMECHANGE, client, true),
        (ime, EVENT_SYSTEM_MENUSTART, client, false),
        (ime, EVENT_SYSTEM_MENUPOPUPSTART, client, false),
        (ime, EVENT_SYSTEM_MENUEND, client, false),
        (ime, EVENT_SYSTEM_MENUPOPUPEND, client, false),
        (ime, EVENT_OBJECT_NAMECHANGE, client, true),
        ("Progman", EVENT_SYSTEM_FOREGROUND, client, false),
        ("Shell_TrayWnd", EVENT_SYSTEM_FOREGROUND, client, false),
        ("Shell_TrayWnd", EVENT_OBJECT_NAMECHANGE, client, true),
        (
            "MSNHiddenWindowClass",
            EVENT_OBJECT_NAMECHANGE,
            client,
            false,
        ),
        (
            "MSNHiddenWindowClass",
            EVENT_SYSTEM_FOREGROUND,
            client,
            false,
        ),
        ("Notepad", EVENT_SYSTEM_FOREGROUND, client, true),
    ];
    for (class, event, object, kept) in cases {
        let told = heard(&mut desk(class), event, 42, object);
        assert_eq!(told.is_some(), kept, "{class} {event:#x} {object:?}");
    }
}

/// A destroy reads nothing and is told only of a window's own object,
/// the one NVDA acts on; of any other object, or of no window, it is
/// dropped.
#[test]
fn a_destroy_reads_nothing_and_is_told_only_of_a_windows_own_object() {
    let mut reads = desk("Notepad");
    let told = heard(&mut reads, EVENT_OBJECT_DESTROY, 42, (objid::WINDOW, 0));
    assert_eq!(
        told,
        Some((
            Told::Destroy,
            ids(WindowHandle::of::<42>(), objid::WINDOW, 0)
        ))
    );
    // A window already gone is told all the same.
    let told = heard(&mut reads, EVENT_OBJECT_DESTROY, 77, (objid::WINDOW, 0));
    assert_eq!(
        told.map(|(_, ids)| ids.window),
        Some(WindowHandle::of::<77>())
    );
    for object in [(objid::CLIENT, 0), (objid::WINDOW, 3), (5, 0)] {
        assert_eq!(heard(&mut reads, EVENT_OBJECT_DESTROY, 42, object), None);
    }
    assert_eq!(heard(&mut reads, EVENT_OBJECT_DESTROY, 0, (0, 0)), None);
    assert!(reads.made.is_empty(), "{:?}", reads.made);
}

/// A window's own object is told as its client's; an object at or past
/// the alert's, and a location change but the caret's, are dropped
/// unread; an end whose window is gone, or an event of no window, is the
/// desktop's, and any other gone window's event is dropped.
#[test]
fn the_hooks_objects_and_windows_are_nvdas() {
    let mut reads = desk("Notepad");
    let told = heard(&mut reads, EVENT_OBJECT_FOCUS, 42, (objid::WINDOW, 0));
    assert_eq!(
        told,
        Some((Told::Focus, ids(WindowHandle::of::<42>(), objid::CLIENT, 0)))
    );
    assert_eq!(reads.made, ["is window", "class"]);
    let mut reads = desk("Notepad");
    for object in [objid::ALERT, -11] {
        assert_eq!(heard(&mut reads, EVENT_OBJECT_FOCUS, 42, (object, 0)), None);
    }
    let moved = heard(
        &mut reads,
        EVENT_OBJECT_LOCATIONCHANGE,
        42,
        (objid::CLIENT, 0),
    );
    assert_eq!(moved, None);
    assert!(reads.made.is_empty(), "{:?}", reads.made);
    let caret = heard(
        &mut reads,
        EVENT_OBJECT_LOCATIONCHANGE,
        42,
        (objid::CARET, 0),
    );
    assert_eq!(caret.map(|(told, _)| told), Some(Told::SystemCaret));
    for end in [
        EVENT_SYSTEM_MENUEND,
        EVENT_SYSTEM_MENUPOPUPEND,
        EVENT_SYSTEM_SWITCHEND,
    ] {
        let told = heard(&mut desk("Notepad"), end, 77, (objid::CLIENT, 0));
        assert_eq!(told.map(|(_, ids)| ids.window), Some(DESK), "{end:#x}");
    }
    let gone = heard(
        &mut desk("Notepad"),
        EVENT_OBJECT_FOCUS,
        77,
        (objid::CLIENT, 0),
    );
    assert_eq!(gone, None);
    let none = heard(
        &mut desk("Notepad"),
        EVENT_SYSTEM_SWITCHEND,
        0,
        (objid::CLIENT, 0),
    );
    assert_eq!(none.map(|(_, ids)| ids.window), Some(DESK));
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
        let told = heard(&mut reads, EVENT_SYSTEM_DESKTOPSWITCH, 0, (0, 0));
        let switched = Told::DesktopSwitch {
            input_desktop_open: opens,
        };
        assert_eq!(told, Some((switched, ids(DESK, objid::CLIENT, 0))));
        assert_eq!(reads.made, ["desktop", "class", "input desktop"]);
    }
}

/// Every event NVDA hooks is told as its own kind, and an id it does not
/// hook is dropped unread.
#[test]
fn each_listened_event_is_told_as_its_own_kind() {
    for (event, told) in LISTENER_EVENTS {
        let object = if event == EVENT_OBJECT_LOCATIONCHANGE {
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
