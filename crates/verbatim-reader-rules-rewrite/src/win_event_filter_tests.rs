//! The kinds the listener's hook tells `WinEvent`s as, and NVDA's early
//! filters, each rule over the event's ids and its window's class.

use verbatim_model::WindowHandle;
use verbatim_model::objects::MsaaIds;

use super::*;

fn delivered(kind: WinEventKind, event: u32) -> WinEvent {
    WinEvent {
        kind,
        event,
        hwnd: 42,
        id_object: objid::CLIENT,
        id_child: CHILDID_SELF,
        thread: 7,
        time: 0,
        raised_ago_us: 0,
    }
}

/// Every kind the listener's hook tells is one the model gives the hook as
/// its teller, from a `WinEvent`: one teller for each event the hook hears,
/// since the console host's events, which its outpost tells, the hook tells
/// none of.
#[test]
fn the_hook_tells_only_the_hooks_kinds() {
    use crate::event_source::{Source, source};
    use verbatim_protocol::peer::Teller;
    let extra = [
        WinEventKind::ShellForeground,
        WinEventKind::OtherShow,
        WinEventKind::DesktopName,
    ];
    let mut told_any = 0;
    for kind in SUBSCRIPTIONS.iter().map(|(_, kind)| *kind).chain(extra) {
        let Some(told) = told(kind) else {
            continue;
        };
        told_any += 1;
        assert_eq!(told.entry().teller, Teller::ListenerHook, "{kind:?}");
        assert!(
            matches!(source(told), Source::WinEvent | Source::WinEventOfObject),
            "{kind:?}"
        );
    }
    assert!(told_any > 0);
    for kind in CONSOLE_SUBSCRIPTIONS {
        assert_eq!(told(*kind), None, "{kind:?}");
    }
}

/// Each raw event the listener hooks is told as its own kind: the
/// kinds one normalized kind stands for are told apart by the raw id.
#[test]
fn each_hooked_event_is_told_as_its_own_kind() {
    use verbatim_protocol::peer::EventKind;
    let told = |kind, event| tell_kind(&delivered(kind, event));
    for (kind, event, told_as) in [
        (
            WinEventKind::Focus,
            EVENT_OBJECT_FOCUS,
            EventKind::MsaaFocus,
        ),
        (
            WinEventKind::Foreground,
            EVENT_SYSTEM_FOREGROUND,
            EventKind::Foreground,
        ),
        (
            WinEventKind::MenuEnd,
            EVENT_SYSTEM_MENUEND,
            EventKind::MenuEnd,
        ),
        (
            WinEventKind::MenuPopupEnd,
            EVENT_SYSTEM_MENUPOPUPEND,
            EventKind::PopupEnd,
        ),
        (
            WinEventKind::MenuPopupStart,
            EVENT_SYSTEM_MENUPOPUPSTART,
            EventKind::PopupStart,
        ),
        (
            WinEventKind::MenuStart,
            EVENT_SYSTEM_MENUSTART,
            EventKind::MenuStart,
        ),
        (WinEventKind::Hide, EVENT_OBJECT_HIDE, EventKind::Hide),
        (
            WinEventKind::SwitchEnd,
            EVENT_SYSTEM_SWITCHEND,
            EventKind::SwitchEnd,
        ),
        (
            WinEventKind::StateChange,
            EVENT_OBJECT_STATECHANGE,
            EventKind::StateChange,
        ),
        (
            WinEventKind::SelectionAdd,
            EVENT_OBJECT_SELECTIONADD,
            EventKind::SelectionAdd,
        ),
        (
            WinEventKind::SelectionRemove,
            EVENT_OBJECT_SELECTIONREMOVE,
            EventKind::SelectionRemove,
        ),
        (
            WinEventKind::SelectionWithin,
            EVENT_OBJECT_SELECTIONWITHIN,
            EventKind::SelectionWithin,
        ),
        (
            WinEventKind::Selection,
            EVENT_OBJECT_SELECTION,
            EventKind::Selection,
        ),
        (
            WinEventKind::NameChange,
            EVENT_OBJECT_NAMECHANGE,
            EventKind::NameChange,
        ),
        (
            WinEventKind::ValueChange,
            EVENT_OBJECT_VALUECHANGE,
            EventKind::ValueChange,
        ),
        (
            WinEventKind::DescriptionChange,
            EVENT_OBJECT_DESCRIPTIONCHANGE,
            EventKind::DescriptionChange,
        ),
        (
            WinEventKind::Destroy,
            EVENT_OBJECT_DESTROY,
            EventKind::Destroy,
        ),
        (WinEventKind::Alert, EVENT_SYSTEM_ALERT, EventKind::Alert),
        (WinEventKind::Show, EVENT_OBJECT_SHOW, EventKind::Show),
        (WinEventKind::OtherShow, EVENT_OBJECT_SHOW, EventKind::Show),
        (
            WinEventKind::Caret,
            EVENT_OBJECT_LOCATIONCHANGE,
            EventKind::SystemCaret,
        ),
        (
            WinEventKind::Caret,
            EVENT_OBJECT_SHOW,
            EventKind::SystemCaret,
        ),
        (
            WinEventKind::DesktopSwitch,
            EVENT_SYSTEM_DESKTOPSWITCH,
            EventKind::DesktopSwitch,
        ),
    ] {
        assert_eq!(told(kind, event), Some(told_as), "{kind:?} {event:#x}");
    }
}

/// The console's five, the text selection change, the csrss-scoped name
/// change and the shell's foreground, which the listener's hook drops, are
/// told as nothing.
#[test]
fn the_consoles_events_and_the_desktops_name_hook_are_told_as_nothing() {
    let told = |kind, event| tell_kind(&delivered(kind, event));
    for (kind, event) in [
        (WinEventKind::ConsoleUpdate, EVENT_CONSOLE_UPDATE_REGION),
        (WinEventKind::ConsoleCaret, EVENT_CONSOLE_CARET),
        (WinEventKind::DesktopName, EVENT_OBJECT_NAMECHANGE),
        (WinEventKind::ShellForeground, EVENT_SYSTEM_FOREGROUND),
        (
            WinEventKind::TextSelectionChange,
            EVENT_OBJECT_TEXTSELECTIONCHANGED,
        ),
    ] {
        assert_eq!(told(kind, event), None, "{kind:?}");
    }
}

/// The listener hooks every raw event a tell is made of, and none of
/// the console host's five but for the keyboard hook's view.
#[test]
fn the_listener_hooks_every_kind_it_tells() {
    for (event, kind) in SUBSCRIPTIONS {
        let hooked = LISTENER_SUBSCRIPTIONS.contains(&kind);
        let told = tell_kind(&delivered(kind, event)).is_some();
        let console = matches!(
            kind,
            WinEventKind::ConsoleUpdate | WinEventKind::ConsoleCaret
        );
        assert_eq!(hooked, told || console, "{kind:?} {event:#x}");
    }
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
