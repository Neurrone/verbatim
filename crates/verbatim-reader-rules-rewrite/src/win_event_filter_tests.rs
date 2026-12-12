//! NVDA's early filters for `WinEvent`s and the kinds they are told as,
//! each rule over the event's ids and its window's class.

use std::cell::Cell;

use verbatim_model::WindowHandle;
use verbatim_model::objects::MsaaIds;

use super::*;

/// [`is_wanted`] for a window with no class, as Windows reads the null
/// handle's.
fn wanted(kind: WinEventKind, id_object: i32, id_child: i32) -> bool {
    is_wanted(kind, id_object, id_child, &mut String::new)
}

/// The kind, if any, an install of `kinds` keeps of the raw event
/// `event` on object `id_object` of window 42, of class `Edit`, each
/// class read counted in `reads`.
fn kinds_kept(
    kinds: &[WinEventKind],
    event: u32,
    id_object: i32,
    reads: &Cell<u32>,
) -> Vec<WinEventKind> {
    let class_of = |_| {
        reads.set(reads.get() + 1);
        "Edit".to_owned()
    };
    wanted_kind(
        (event, 42, id_object, CHILDID_SELF),
        kinds,
        class_of,
        &mut None,
    )
    .into_iter()
    .collect()
}

/// The focus listener reads a window's class once for its foreground
/// event, though both the shell's foreground
/// and the foreground change ask it.
#[test]
fn the_listener_reads_a_foreground_windows_class_once() {
    let reads = Cell::new(0);
    let kind = wanted_kind(
        (EVENT_SYSTEM_FOREGROUND, 42, objid::WINDOW, CHILDID_SELF),
        LISTENER_SUBSCRIPTIONS,
        |_| {
            reads.set(reads.get() + 1);
            "Notepad".to_owned()
        },
        &mut None,
    );
    assert_eq!(kind, Some(WinEventKind::Foreground));
    assert_eq!(reads.get(), 1);
}

/// The class the filter read for a value change on a custom object and
/// for a show is read once and handed on with the event, so that its
/// handling reads it no more; a value change on a client area reads
/// none.
#[test]
fn the_class_the_filter_read_is_handed_on_with_the_event() {
    let reads = Cell::new(0);
    let class_of = |_| {
        reads.set(reads.get() + 1);
        TOOLTIP_CLASS.to_owned()
    };
    for (event, id_object, kind, class) in [
        (
            EVENT_OBJECT_VALUECHANGE,
            1000,
            WinEventKind::ValueChange,
            Some(TOOLTIP_CLASS),
        ),
        (
            EVENT_OBJECT_SHOW,
            1000,
            WinEventKind::Show,
            Some(TOOLTIP_CLASS),
        ),
        (
            EVENT_OBJECT_VALUECHANGE,
            objid::CLIENT,
            WinEventKind::ValueChange,
            None,
        ),
    ] {
        reads.set(0);
        let mut read = None;
        assert_eq!(
            wanted_kind(
                (event, 42, id_object, CHILDID_SELF),
                LISTENER_SUBSCRIPTIONS,
                class_of,
                &mut read,
            ),
            Some(kind)
        );
        assert_eq!(read.as_deref(), class, "{event:#x} on {id_object}");
        assert_eq!(reads.get(), u32::from(class.is_some()));
    }
}

#[test]
fn only_the_carets_location_changes_are_wanted() {
    assert_eq!(
        kind_among(EVENT_OBJECT_LOCATIONCHANGE, LISTENER_SUBSCRIPTIONS),
        Some(WinEventKind::Caret)
    );
    assert!(wanted(WinEventKind::Caret, objid::CARET, CHILDID_SELF));
    assert!(!wanted(WinEventKind::Caret, objid::WINDOW, CHILDID_SELF));
}

/// The listener tells the caret's show for Core's caret rule, as a
/// caret event, with no class read.
#[test]
fn the_carets_show_is_a_caret_event() {
    let reads = Cell::new(0);
    assert_eq!(
        kinds_kept(
            LISTENER_SUBSCRIPTIONS,
            EVENT_OBJECT_SHOW,
            objid::CARET,
            &reads
        ),
        [WinEventKind::Caret]
    );
    assert_eq!(reads.get(), 0, "no class is read for the caret");
}

/// A window object's show is kept, delivered on its client object, only
/// while its window is in front, and only by an install hearing shows.
#[test]
fn a_window_objects_show_is_kept_only_for_the_window_in_front() {
    let shown = |object: i32, kinds: &[WinEventKind], front: isize| {
        shown_in_front((EVENT_OBJECT_SHOW, 42, object, CHILDID_SELF), kinds, || {
            WindowHandle::new(front)
        })
    };
    // An event on no window is not the window in front when none is.
    let nowhere = (EVENT_OBJECT_SHOW, 0, objid::WINDOW, CHILDID_SELF);
    assert!(!shown_in_front(nowhere, LISTENER_SUBSCRIPTIONS, || None));
    assert!(shown(objid::WINDOW, LISTENER_SUBSCRIPTIONS, 42));
    assert!(!shown(objid::WINDOW, LISTENER_SUBSCRIPTIONS, 7));
    assert!(!shown(objid::CLIENT, LISTENER_SUBSCRIPTIONS, 42));
    assert!(!shown(objid::WINDOW, CONSOLE_SUBSCRIPTIONS, 42));
    let delivered = object_of(WinEventKind::Show, objid::WINDOW, CHILDID_SELF);
    assert_eq!(delivered, objid::CLIENT);
}

/// The listener hears the shows of all six of NVDA's show classes, an
/// install that asks only for [`WinEventKind::Show`] the tooltip's
/// alone; a show of any other class reaches neither.
#[test]
fn the_listener_hears_every_show_class_and_a_show_install_the_tooltips() {
    let kind = |kinds: &[WinEventKind], class: &'static str, object: i32| {
        wanted_kind(
            (EVENT_OBJECT_SHOW, 42, object, CHILDID_SELF),
            kinds,
            move |_| class.to_owned(),
            &mut None,
        )
    };
    let client = objid::CLIENT;
    assert_eq!(
        kind(LISTENER_SUBSCRIPTIONS, TOOLTIP_CLASS, client),
        Some(WinEventKind::Show)
    );
    assert_eq!(
        kind(&[WinEventKind::Show], TOOLTIP_CLASS, client),
        Some(WinEventKind::Show)
    );
    for class in SHOW_CLASSES
        .into_iter()
        .filter(|class| *class != TOOLTIP_CLASS)
    {
        assert_eq!(
            kind(LISTENER_SUBSCRIPTIONS, class, client),
            Some(WinEventKind::OtherShow),
            "{class}"
        );
        assert_eq!(
            kind(LISTENER_SUBSCRIPTIONS, class, 3),
            Some(WinEventKind::OtherShow),
            "{class}"
        );
        // The title bar, neither a client nor a custom object.
        assert_eq!(kind(LISTENER_SUBSCRIPTIONS, class, -2), None, "{class}");
        assert_eq!(kind(&[WinEventKind::Show], class, client), None, "{class}");
    }
    assert_eq!(kind(LISTENER_SUBSCRIPTIONS, "Button", client), None);
}

fn delivered(kind: WinEventKind, event: u32) -> WinEvent {
    WinEvent {
        kind,
        event,
        hwnd: 42,
        id_object: objid::CLIENT,
        id_child: CHILDID_SELF,
        thread: 7,
        time: 0,
        raised_ms_ago: 0,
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

/// The input method's candidate window's menu events are not menus,
/// menu mode's start among them, as NVDA drops every menu event of it
/// (`IAccessibleHandler/internalWinEventHandler.py` 155 to 162); a
/// menu start of any other window and a hide are the listener's.
#[test]
fn the_listener_takes_a_menu_start_and_a_hide_but_not_the_input_methods_menus() {
    let kind = |event: u32, class: &'static str| {
        wanted_kind(
            (event, 42, objid::CLIENT, CHILDID_SELF),
            LISTENER_SUBSCRIPTIONS,
            move |_| class.to_owned(),
            &mut None,
        )
    };
    let ime = "Microsoft.IME.UIManager.CandidateWindow.Host";
    assert_eq!(kind(EVENT_SYSTEM_MENUSTART, ime), None);
    assert_eq!(kind(EVENT_SYSTEM_MENUPOPUPSTART, ime), None);
    assert_eq!(
        kind(EVENT_SYSTEM_MENUSTART, "Notepad"),
        Some(WinEventKind::MenuStart)
    );
    assert_eq!(kind(EVENT_OBJECT_HIDE, "Notepad"), Some(WinEventKind::Hide));
    assert_eq!(
        wanted_kind(
            (EVENT_SYSTEM_MENUSTART, 42, objid::CLIENT, CHILDID_SELF),
            &[WinEventKind::MenuPopupStart],
            |_| "Notepad".to_owned(),
            &mut None,
        ),
        None
    );
}

/// Program Manager's or the taskbar's foreground event is never a
/// foreground change; the listener, which asks for it, gets it as its
/// own kind, and an install that does not gets nothing. Any other
/// window's is a foreground change for both.
#[test]
fn the_shells_foreground_event_reaches_only_the_listener_as_its_own_kind() {
    let kind = |kinds: &[WinEventKind], class: &'static str| {
        wanted_kind(
            (EVENT_SYSTEM_FOREGROUND, 42, objid::WINDOW, CHILDID_SELF),
            kinds,
            move |_| class.to_owned(),
            &mut None,
        )
    };
    for class in ["Progman", "Shell_TrayWnd"] {
        assert_eq!(
            kind(LISTENER_SUBSCRIPTIONS, class),
            Some(WinEventKind::ShellForeground),
            "{class}"
        );
        assert_eq!(kind(&[WinEventKind::Foreground], class), None, "{class}");
    }
    assert_eq!(
        kind(LISTENER_SUBSCRIPTIONS, "Notepad"),
        Some(WinEventKind::Foreground)
    );
    assert_eq!(
        kind(&[WinEventKind::Foreground], "Notepad"),
        Some(WinEventKind::Foreground)
    );
}

#[test]
fn a_show_is_wanted_only_from_a_tooltip_window() {
    // A window that is no tooltip: one whose class reads as empty.
    assert!(!wanted(WinEventKind::Show, objid::CLIENT, CHILDID_SELF));
}

#[test]
fn a_console_scroll_of_ten_columns_left_is_kept() {
    // `EVENT_CONSOLE_UPDATE_SCROLL` carries its horizontal distance in
    // the object id: ten columns to the left is -10, `OBJID_ALERT`.
    let reads = Cell::new(0);
    assert_eq!(
        kinds_kept(
            CONSOLE_SUBSCRIPTIONS,
            EVENT_CONSOLE_UPDATE_SCROLL,
            objid::ALERT,
            &reads
        ),
        [WinEventKind::ConsoleUpdate]
    );
}

#[test]
fn events_nvda_ignores_are_filtered_out() {
    assert!(!wanted(WinEventKind::NameChange, objid::ALERT, 0));
    assert!(!wanted(WinEventKind::Focus, objid::MENU, CHILDID_SELF));
    assert!(!wanted(WinEventKind::Focus, objid::SYSMENU, CHILDID_SELF));
    assert!(wanted(WinEventKind::Focus, objid::MENU, 3), "a menu item");
    assert!(wanted(WinEventKind::Focus, objid::CLIENT, CHILDID_SELF));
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
    fn is_window(&mut self, window: WindowHandle) -> bool {
        self.made.push("is window");
        self.windows.iter().any(|(each, _)| *each == window)
    }

    fn desktop(&mut self) -> Option<WindowHandle> {
        self.made.push("desktop");
        self.desktop
    }

    fn class(&mut self, window: WindowHandle) -> String {
        self.made.push("class");
        let class = self.windows.iter().find(|(each, _)| *each == window);
        class.map_or_else(String::new, |(_, class)| (*class).to_owned())
    }

    fn input_desktop_opens(&mut self) -> bool {
        self.made.push("input desktop");
        self.input_opens
    }
}

/// The desktop window of the hook's tests.
const DESK: WindowHandle = WindowHandle(0x10);

/// Window 42, of class `class`, beside the desktop.
fn desk(class: &'static str) -> Desk {
    Desk {
        windows: vec![(WindowHandle(42), class), (DESK, "#32769")],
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
    listened(raw, reads)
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
        Some((Told::Destroy, ids(WindowHandle(42), objid::WINDOW, 0)))
    );
    // A window already gone is told all the same.
    let told = heard(&mut reads, EVENT_OBJECT_DESTROY, 77, (objid::WINDOW, 0));
    assert_eq!(told.map(|(_, ids)| ids.window), Some(WindowHandle(77)));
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
        Some((Told::Focus, ids(WindowHandle(42), objid::CLIENT, 0)))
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
