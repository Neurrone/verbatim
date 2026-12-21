//! The `WinEvent` hook's filter, in neutral code: which kind a raw
//! `WinEvent` is to an install, which events NVDA's early filters drop,
//! the object an event is delivered on, and the kind a tell names,
//! and the listener's hooks,
//! each set through the recorded API with a sink that runs the filter
//! there. The filter's reads go through `WindowsApi`, recorded live and
//! answered from a recording in replay, so one copy of each rule runs live
//! and replayed.

use verbatim_log::{self as log, Category};
use verbatim_model::objects::{MsaaIds, objid};
use verbatim_model::{TraceId, WindowHandle};
use verbatim_protocol::peer::{EventKind, EventThread, Time, WinEvent as Told, WinEventTell};
use verbatim_windows_calls::api::{
    ClockApi, HookScope, Missed, MsaaCallback, WinEventApi, WinEventSink, WindowsApi,
};

use crate::platform::Read;

/// `CHILDID_SELF`.
pub const CHILDID_SELF: i32 = 0;

/// `EVENT_SYSTEM_ALERT`.
pub const EVENT_SYSTEM_ALERT: u32 = 0x0002;
/// `EVENT_SYSTEM_FOREGROUND`.
pub const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
/// `EVENT_SYSTEM_MENUSTART`.
pub const EVENT_SYSTEM_MENUSTART: u32 = 0x0004;
/// `EVENT_SYSTEM_MENUEND`.
pub const EVENT_SYSTEM_MENUEND: u32 = 0x0005;
/// `EVENT_SYSTEM_MENUPOPUPSTART`.
pub const EVENT_SYSTEM_MENUPOPUPSTART: u32 = 0x0006;
/// `EVENT_SYSTEM_MENUPOPUPEND`.
pub const EVENT_SYSTEM_MENUPOPUPEND: u32 = 0x0007;
/// `EVENT_SYSTEM_SWITCHEND`.
pub const EVENT_SYSTEM_SWITCHEND: u32 = 0x0015;
/// `EVENT_SYSTEM_SCROLLINGSTART`.
pub const EVENT_SYSTEM_SCROLLINGSTART: u32 = 0x0012;
/// `EVENT_SYSTEM_DESKTOPSWITCH`.
pub const EVENT_SYSTEM_DESKTOPSWITCH: u32 = 0x0020;
/// `EVENT_CONSOLE_CARET`.
pub const EVENT_CONSOLE_CARET: u32 = 0x4001;
/// `EVENT_CONSOLE_UPDATE_REGION`.
pub const EVENT_CONSOLE_UPDATE_REGION: u32 = 0x4002;
/// `EVENT_CONSOLE_UPDATE_SIMPLE`.
pub const EVENT_CONSOLE_UPDATE_SIMPLE: u32 = 0x4003;
/// `EVENT_CONSOLE_UPDATE_SCROLL`.
pub const EVENT_CONSOLE_UPDATE_SCROLL: u32 = 0x4004;
/// `EVENT_CONSOLE_LAYOUT`.
pub const EVENT_CONSOLE_LAYOUT: u32 = 0x4005;
/// `EVENT_OBJECT_DESTROY`.
pub const EVENT_OBJECT_DESTROY: u32 = 0x8001;
/// `EVENT_OBJECT_SHOW`.
pub const EVENT_OBJECT_SHOW: u32 = 0x8002;
/// `EVENT_OBJECT_HIDE`.
pub const EVENT_OBJECT_HIDE: u32 = 0x8003;
/// `EVENT_OBJECT_FOCUS`.
pub const EVENT_OBJECT_FOCUS: u32 = 0x8005;
/// `EVENT_OBJECT_SELECTION`.
pub const EVENT_OBJECT_SELECTION: u32 = 0x8006;
/// `EVENT_OBJECT_SELECTIONADD`.
pub const EVENT_OBJECT_SELECTIONADD: u32 = 0x8007;
/// `EVENT_OBJECT_SELECTIONREMOVE`.
pub const EVENT_OBJECT_SELECTIONREMOVE: u32 = 0x8008;
/// `EVENT_OBJECT_SELECTIONWITHIN`.
pub const EVENT_OBJECT_SELECTIONWITHIN: u32 = 0x8009;
/// `EVENT_OBJECT_STATECHANGE`.
pub const EVENT_OBJECT_STATECHANGE: u32 = 0x800A;
/// `EVENT_OBJECT_LOCATIONCHANGE`.
pub const EVENT_OBJECT_LOCATIONCHANGE: u32 = 0x800B;
/// `EVENT_OBJECT_NAMECHANGE`.
pub const EVENT_OBJECT_NAMECHANGE: u32 = 0x800C;
/// `EVENT_OBJECT_DESCRIPTIONCHANGE`.
pub const EVENT_OBJECT_DESCRIPTIONCHANGE: u32 = 0x800D;
/// `EVENT_OBJECT_VALUECHANGE`.
pub const EVENT_OBJECT_VALUECHANGE: u32 = 0x800E;
/// `EVENT_OBJECT_TEXTSELECTIONCHANGED`.
pub const EVENT_OBJECT_TEXTSELECTIONCHANGED: u32 = 0x8014;
/// `EVENT_OBJECT_LIVEREGIONCHANGED`.
pub const EVENT_OBJECT_LIVEREGIONCHANGED: u32 = 0x8019;
/// `IA2_EVENT_DOCUMENT_LOAD_COMPLETE` (`AccessibleEventID.idl`).
pub const IA2_EVENT_DOCUMENT_LOAD_COMPLETE: u32 = 0x105;
/// `IA2_EVENT_OBJECT_ATTRIBUTE_CHANGED`.
pub const IA2_EVENT_OBJECT_ATTRIBUTE_CHANGED: u32 = 0x110;
/// `IA2_EVENT_PAGE_CHANGED`.
pub const IA2_EVENT_PAGE_CHANGED: u32 = 0x111;
/// `IA2_EVENT_TEXT_CARET_MOVED`.
pub const IA2_EVENT_TEXT_CARET_MOVED: u32 = 0x11B;

/// A `WinEvent` as Windows delivered it to a hook, raw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawWinEvent {
    /// Its raw event id.
    pub event: u32,
    /// Its window.
    pub hwnd: isize,
    /// Its `idObject`.
    pub id_object: i32,
    /// Its `idChild`.
    pub id_child: i32,
}

/// Which MSAA change a `WinEvent` reports. Events outside this set are dropped
/// at the hook boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WinEventKind {
    /// `EVENT_OBJECT_FOCUS`.
    Focus,
    /// `EVENT_SYSTEM_FOREGROUND` — a new window became the foreground window.
    /// The focus listener subscribes to this globally (decision D13),
    /// absorbing the foreground trigger that previously ran inside Core.
    Foreground,
    /// `EVENT_OBJECT_VALUECHANGE`.
    ValueChange,
    /// `EVENT_OBJECT_STATECHANGE`.
    StateChange,
    /// `EVENT_OBJECT_NAMECHANGE`.
    NameChange,
    /// `EVENT_OBJECT_DESCRIPTIONCHANGE`.
    DescriptionChange,
    /// `EVENT_OBJECT_SELECTION`: an item became the selection. Only a
    /// plain selection announces a newly selected item; NVDA handles an
    /// item added to or removed from a selection, or a selection within a
    /// container, as a change of state, which Core does by the kind told.
    Selection,
    /// `EVENT_OBJECT_SELECTIONADD`: an item was added to a selection.
    SelectionAdd,
    /// `EVENT_OBJECT_SELECTIONREMOVE`: an item was removed from a
    /// selection.
    SelectionRemove,
    /// `EVENT_OBJECT_SELECTIONWITHIN`: the selection within a container
    /// changed.
    SelectionWithin,
    /// `EVENT_SYSTEM_MENUPOPUPSTART` — a popup menu just opened. NVDA
    /// announces menus from this event; announcing from anything slower (a
    /// foreground-change retry loop, measured live) leaves a noticeable
    /// pause between opening a menu and hearing it.
    MenuPopupStart,
    /// `EVENT_SYSTEM_MENUSTART`: menu mode began, as a menu bar or the
    /// system menu is entered. Only the focus listener hooks it, to tell
    /// Core, as NVDA hooks it (`IAccessibleHandler/internalWinEventHandler.py`
    /// 38).
    MenuStart,
    /// `EVENT_OBJECT_HIDE`: an object was hidden. Only the focus listener
    /// hooks it, to tell Core, as NVDA hooks it
    /// (`IAccessibleHandler/internalWinEventHandler.py` 47); Core's
    /// acceptance refuses it, as NVDA's does.
    Hide,
    /// `EVENT_SYSTEM_MENUEND` — menu mode ended. The focus listener
    /// forwards it to Core, which reads the real focus of the foreground
    /// application if no focus change follows, as NVDA reads the system's
    /// focus 50 ms after one when no valid focus event came with it and its
    /// focus has not changed.
    MenuEnd,
    /// `EVENT_SYSTEM_MENUPOPUPEND` — a popup menu closed, handled as
    /// [`WinEventKind::MenuEnd`] is.
    MenuPopupEnd,
    /// `EVENT_SYSTEM_SWITCHEND` — the Alt+Tab switcher closed. Handled like
    /// [`WinEventKind::MenuEnd`], as NVDA handles it.
    SwitchEnd,
    /// `EVENT_OBJECT_DESTROY` — an object, possibly a window, was destroyed.
    Destroy,
    /// `EVENT_SYSTEM_ALERT` — an alert was generated; toast notifications
    /// arrive this way (decision D14).
    Alert,
    /// `EVENT_OBJECT_LOCATIONCHANGE` or `EVENT_OBJECT_SHOW` on the system
    /// caret (`OBJID_CARET`): the caret moved, or was shown again after a
    /// move, which NVDA handles as a caret event on its focus, whatever API
    /// the focus is read through. The location changes of every other
    /// object are dropped at the hook. A caret show is this kind only for
    /// an install that asked for it, and is never [`WinEventKind::Show`].
    Caret,
    /// `EVENT_OBJECT_TEXTSELECTIONCHANGED`: a text control's selection, or
    /// its caret, changed.
    TextSelectionChange,
    /// `EVENT_OBJECT_SHOW` from a tooltip window (`tooltips_class32`), the
    /// only show events NVDA accepts from standard controls, for the help
    /// balloons it reports. Every other show event is dropped at the hook,
    /// as it would flood.
    Show,
    /// `EVENT_CONSOLE_UPDATE_REGION`, `EVENT_CONSOLE_UPDATE_SIMPLE`,
    /// `EVENT_CONSOLE_UPDATE_SCROLL`, or `EVENT_CONSOLE_LAYOUT`: the console
    /// host's text changed, scrolled, or was laid out anew.
    ConsoleUpdate,
    /// `EVENT_SYSTEM_FOREGROUND` on Program Manager's or the taskbar's window,
    /// which never reports a foreground change ([`WinEventKind::Foreground`]
    /// drops it, as NVDA does) but is still the window in front: only an
    /// install that asks for this kind receives it, as this kind, so that
    /// the focus listener can tell Core which window is in front for the
    /// keyboard hook.
    ShellForeground,
    /// `EVENT_CONSOLE_CARET`: the console host's cursor moved, or the moving
    /// end of a selection did. Its `idObject` holds flags
    /// (`CONSOLE_CARET_SELECTION`, `CONSOLE_CARET_VISIBLE`) and its
    /// `idChild` the cell, its column in the low word and its row in the
    /// high. The console host raises it on its cursor's blink timer, about
    /// every half second, when the cursor has moved since the last, and at
    /// once for a selection's move (Microsoft's documentation of
    /// `EVENT_CONSOLE_CARET`, "Event Constants").
    ConsoleCaret,
    /// `EVENT_SYSTEM_DESKTOPSWITCH`: the input desktop changed, to the
    /// secure desktop or back to the user's. The focus listener takes it
    /// globally, as NVDA does, to tell Core of the user's desktop's return.
    DesktopSwitch,
    /// `EVENT_OBJECT_NAMECHANGE` on the desktop window (`GetDesktopWindow`),
    /// which csrss.exe raises at each switch of virtual desktop: the virtual
    /// desktop's name changed. An install that asks for this kind hooks the
    /// name change scoped to csrss's process alone, the process that owns
    /// the desktop window, so that no other application's name change
    /// wakes the thread (ADR 0001, "Focus", "The desktop's return and
    /// name"); every other
    /// window's is dropped at the hook. It is never [`WinEventKind::NameChange`].
    DesktopName,
    /// `EVENT_OBJECT_SHOW` from a window of one of NVDA's show classes
    /// other than the tooltip's (`verbatim_window_classes::SHOW_CLASSES`), for a client or
    /// custom object: only an install that asks for this kind receives
    /// it, as this kind, so that the focus listener tells Core every show
    /// NVDA accepts (`eventHandler.py` 506 to 515), while an outpost's
    /// [`WinEventKind::Show`] stays the tooltip's alone.
    OtherShow,
}

/// Every raw `WinEvent` id Verbatim subscribes to, paired with its normalized
/// kind. An install subscribes to the subset whose kind the caller asked for;
/// a delivered event id maps back to its kind among the kinds the install
/// asked for. Each raw id appears once, checked as the
/// crate compiles, and each kind but [`WinEventKind::ConsoleUpdate`]'s has
/// one raw id, so a tell's kind is the hook's kind.
pub const SUBSCRIPTIONS: [(u32, WinEventKind); 27] = [
    (EVENT_OBJECT_FOCUS, WinEventKind::Focus),
    (EVENT_SYSTEM_FOREGROUND, WinEventKind::Foreground),
    (EVENT_OBJECT_VALUECHANGE, WinEventKind::ValueChange),
    (EVENT_OBJECT_STATECHANGE, WinEventKind::StateChange),
    (EVENT_OBJECT_NAMECHANGE, WinEventKind::NameChange),
    (
        EVENT_OBJECT_DESCRIPTIONCHANGE,
        WinEventKind::DescriptionChange,
    ),
    (EVENT_OBJECT_SELECTION, WinEventKind::Selection),
    (EVENT_OBJECT_SELECTIONADD, WinEventKind::SelectionAdd),
    (EVENT_OBJECT_SELECTIONREMOVE, WinEventKind::SelectionRemove),
    (EVENT_OBJECT_SELECTIONWITHIN, WinEventKind::SelectionWithin),
    (EVENT_SYSTEM_MENUPOPUPSTART, WinEventKind::MenuPopupStart),
    (EVENT_SYSTEM_MENUSTART, WinEventKind::MenuStart),
    (EVENT_SYSTEM_MENUPOPUPEND, WinEventKind::MenuPopupEnd),
    (EVENT_SYSTEM_MENUEND, WinEventKind::MenuEnd),
    (EVENT_SYSTEM_SWITCHEND, WinEventKind::SwitchEnd),
    (EVENT_OBJECT_DESTROY, WinEventKind::Destroy),
    (EVENT_SYSTEM_ALERT, WinEventKind::Alert),
    (EVENT_OBJECT_SHOW, WinEventKind::Show),
    (EVENT_OBJECT_HIDE, WinEventKind::Hide),
    (EVENT_OBJECT_LOCATIONCHANGE, WinEventKind::Caret),
    (
        EVENT_OBJECT_TEXTSELECTIONCHANGED,
        WinEventKind::TextSelectionChange,
    ),
    (EVENT_CONSOLE_UPDATE_REGION, WinEventKind::ConsoleUpdate),
    (EVENT_CONSOLE_UPDATE_SIMPLE, WinEventKind::ConsoleUpdate),
    (EVENT_CONSOLE_UPDATE_SCROLL, WinEventKind::ConsoleUpdate),
    (EVENT_CONSOLE_LAYOUT, WinEventKind::ConsoleUpdate),
    (EVENT_CONSOLE_CARET, WinEventKind::ConsoleCaret),
    (EVENT_SYSTEM_DESKTOPSWITCH, WinEventKind::DesktopSwitch),
];

/// The console host's outpost's subscription set, installed with the
/// console host's process id: the console's update and caret events, which
/// only the console host raises and its outpost keeps (Microsoft's
/// documentation of the console events, "Event Constants"). No other
/// outpost hooks a `WinEvent`.
pub const CONSOLE_SUBSCRIPTIONS: &[WinEventKind] =
    &[WinEventKind::ConsoleUpdate, WinEventKind::ConsoleCaret];

/// The focus listener's subscription set (ADR 0003, "Who holds what": the
/// listener holds every desktop-wide registration), installed with
/// `idProcess` zero: every kind it tells Core of, each event a tell
/// ([`tell_kind`]), the shows of every class NVDA accepts and the system
/// caret's show among them. The console host's five events are in the set
/// only for the keyboard hook's view of the foreground: the listener keeps them unhooked ([`suspend_kinds`]) except
/// while a console window in front has not yet named its thread through
/// one of them, and tells none of them, since the console host's outpost
/// keeps them. The desktop window's name change is hooked again scoped to
/// csrss's process ([`WinEventKind::DesktopName`]) for today's news of the
/// desktop. A text selection change, which NVDA takes from no `WinEvent`,
/// is not hooked. A value change is told like any other, and Core asks the
/// listener to read a classic progress bar's from it.
pub const LISTENER_SUBSCRIPTIONS: &[WinEventKind] = &[
    WinEventKind::Focus,
    WinEventKind::Foreground,
    WinEventKind::ValueChange,
    WinEventKind::StateChange,
    WinEventKind::NameChange,
    WinEventKind::DescriptionChange,
    WinEventKind::Selection,
    WinEventKind::SelectionAdd,
    WinEventKind::SelectionRemove,
    WinEventKind::SelectionWithin,
    WinEventKind::MenuStart,
    WinEventKind::MenuPopupStart,
    WinEventKind::MenuPopupEnd,
    WinEventKind::MenuEnd,
    WinEventKind::SwitchEnd,
    WinEventKind::Destroy,
    WinEventKind::Alert,
    WinEventKind::Show,
    WinEventKind::OtherShow,
    WinEventKind::Hide,
    WinEventKind::Caret,
    WinEventKind::ShellForeground,
    WinEventKind::ConsoleUpdate,
    WinEventKind::ConsoleCaret,
    WinEventKind::DesktopSwitch,
    WinEventKind::DesktopName,
];

/// One `WinEvent` as a hook delivers it.
///
/// Every hook that receives one event receives the same `kind`, address,
/// `thread`, and `time`, so two hooks' copies of one event are told apart
/// from other events by these alone, except from an identical event raised
/// by the same thread within the same tick of the clock (Microsoft's
/// documentation of `WinEventProc`, whose parameters these are).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WinEvent {
    /// What it reports.
    pub kind: WinEventKind,
    /// Its raw event id, which tells apart the events one kind stands for,
    /// such as a menu's end and a popup menu's.
    pub event: u32,
    /// Its window, `hwnd`.
    pub hwnd: isize,
    /// Its `idObject`; a window object stands for its client area, as NVDA
    /// treats it, except in a window's destruction.
    pub id_object: i32,
    /// Its `idChild`.
    pub id_child: i32,
    /// The thread that raised it, `idEventThread`: the window's real thread
    /// even for a console window, whose `GetWindowThreadProcessId` names its
    /// client's thread instead (NVDA's `consoleWindowsToThreadIDs`,
    /// `IAccessibleHandler/internalWinEventHandler.py`).
    pub thread: u32,
    /// When Windows raised it, `dwmsEventTime`, on the event clock (`GetTickCount`'s).
    pub time: u32,
    /// How many microseconds before the callback Windows raised it, to the
    /// event clock's millisecond (delivery to an out-of-context hook waits
    /// for the installing thread's message loop).
    pub raised_ago_us: u64,
}

/// Whether `class` is Program Manager's or the taskbar's, whose foreground
/// events NVDA never takes for a foreground change.
#[must_use]
pub fn is_shell_foreground_class(class: &str) -> bool {
    matches!(class, "Progman" | "Shell_TrayWnd")
}

/// The kind a tell of `event` names to Core (ADR 0003, "Properties, event
/// kinds and requests"), from its kind: `None` for the kinds the listener
/// tells nothing of ([`told`]).
#[must_use]
pub fn tell_kind(event: &WinEvent) -> Option<EventKind> {
    told(event.kind)
}

/// The kind a tell names of an event of `kind`, the filter's: none for a
/// kind told nothing of: the console host's five, which its outpost keeps,
/// a text selection change, the desktop window's name change hooked for
/// today's news of the desktop, which the desktop-wide name change tells,
/// and Program Manager's or the taskbar's foreground, which the listener's
/// hook drops as NVDA's does ([`listened`]).
#[must_use]
pub const fn told(kind: WinEventKind) -> Option<EventKind> {
    Some(match kind {
        WinEventKind::Focus => EventKind::MsaaFocus,
        WinEventKind::Foreground => EventKind::Foreground,
        WinEventKind::ValueChange => EventKind::ValueChange,
        WinEventKind::StateChange => EventKind::StateChange,
        WinEventKind::SelectionAdd => EventKind::SelectionAdd,
        WinEventKind::SelectionRemove => EventKind::SelectionRemove,
        WinEventKind::SelectionWithin => EventKind::SelectionWithin,
        WinEventKind::NameChange => EventKind::NameChange,
        WinEventKind::DescriptionChange => EventKind::DescriptionChange,
        WinEventKind::Selection => EventKind::Selection,
        WinEventKind::MenuStart => EventKind::MenuStart,
        WinEventKind::MenuPopupStart => EventKind::PopupStart,
        WinEventKind::MenuPopupEnd => EventKind::PopupEnd,
        WinEventKind::MenuEnd => EventKind::MenuEnd,
        WinEventKind::SwitchEnd => EventKind::SwitchEnd,
        WinEventKind::Destroy => EventKind::Destroy,
        WinEventKind::Alert => EventKind::Alert,
        WinEventKind::Show | WinEventKind::OtherShow => EventKind::Show,
        WinEventKind::Hide => EventKind::Hide,
        WinEventKind::Caret => EventKind::SystemCaret,
        WinEventKind::DesktopSwitch => EventKind::DesktopSwitch,
        WinEventKind::TextSelectionChange
        | WinEventKind::ConsoleUpdate
        | WinEventKind::ConsoleCaret
        | WinEventKind::DesktopName
        | WinEventKind::ShellForeground => return None,
    })
}

// Each raw event id appears once in `SUBSCRIPTIONS`, so it has one kind.
const _: () = {
    let mut rest = SUBSCRIPTIONS.as_slice();
    while let [(event, _), after @ ..] = rest {
        let mut others = after;
        while let [(other, _), more @ ..] = others {
            assert!(*event != *other);
            others = more;
        }
        rest = after;
    }
};

/// The `WinEvent`s the listener hooks, each by its raw id with the event it
/// is told as: every event of NVDA's map
/// (`IAccessibleHandler/internalWinEventHandler.py` 34 to 63, 217), its
/// location change taken for the system caret's alone. A desktop switch's
/// input desktop is read as it is heard ([`listened`]).
pub const LISTENER_EVENTS: [(u32, Told); 27] = [
    (
        EVENT_SYSTEM_DESKTOPSWITCH,
        Told::DesktopSwitch {
            input_desktop_open: false,
        },
    ),
    (EVENT_SYSTEM_FOREGROUND, Told::Foreground),
    (EVENT_SYSTEM_ALERT, Told::Alert),
    (EVENT_SYSTEM_MENUSTART, Told::MenuStart),
    (EVENT_SYSTEM_MENUEND, Told::MenuEnd),
    (EVENT_SYSTEM_MENUPOPUPSTART, Told::PopupStart),
    (EVENT_SYSTEM_MENUPOPUPEND, Told::PopupEnd),
    (EVENT_SYSTEM_SCROLLINGSTART, Told::ScrollingStart),
    (EVENT_SYSTEM_SWITCHEND, Told::SwitchEnd),
    (EVENT_OBJECT_FOCUS, Told::Focus),
    (EVENT_OBJECT_SHOW, Told::Show),
    (EVENT_OBJECT_HIDE, Told::Hide),
    (EVENT_OBJECT_DESTROY, Told::Destroy),
    (EVENT_OBJECT_DESCRIPTIONCHANGE, Told::DescriptionChange),
    (EVENT_OBJECT_LOCATIONCHANGE, Told::SystemCaret),
    (EVENT_OBJECT_NAMECHANGE, Told::NameChange),
    (EVENT_OBJECT_SELECTION, Told::Selection),
    (EVENT_OBJECT_SELECTIONADD, Told::SelectionAdd),
    (EVENT_OBJECT_SELECTIONREMOVE, Told::SelectionRemove),
    (EVENT_OBJECT_SELECTIONWITHIN, Told::SelectionWithin),
    (EVENT_OBJECT_STATECHANGE, Told::StateChange),
    (EVENT_OBJECT_VALUECHANGE, Told::ValueChange),
    (EVENT_OBJECT_LIVEREGIONCHANGED, Told::LiveRegionChange),
    (IA2_EVENT_TEXT_CARET_MOVED, Told::Ia2CaretMoved),
    (
        IA2_EVENT_DOCUMENT_LOAD_COMPLETE,
        Told::Ia2DocumentLoadComplete,
    ),
    (
        IA2_EVENT_OBJECT_ATTRIBUTE_CHANGED,
        Told::Ia2AttributeChanged,
    ),
    (IA2_EVENT_PAGE_CHANGED, Told::Ia2PageChanged),
];

// Each raw id is hooked once, so each has one event.
const _: () = {
    let mut rest = LISTENER_EVENTS.as_slice();
    while let [(event, _), after @ ..] = rest {
        let mut others = after;
        while let [(other, _), more @ ..] = others {
            assert!(*event != *other);
            others = more;
        }
        rest = after;
    }
};

/// The reads NVDA's `WinEvent` callback makes, each one call that sends no
/// application a message, and the desktop switch's input desktop, which
/// NVDA's pump reads (`IAccessibleHandler/__init__.py` 786 to 813).
pub trait HookReads {
    /// `IsWindow`.
    ///
    /// # Errors
    ///
    /// [`Missed`] for a replayed read the recording lacks, which stops the
    /// filter.
    fn is_window(&mut self, window: WindowHandle) -> Read<bool>;
    /// `GetDesktopWindow`, none for none.
    ///
    /// # Errors
    ///
    /// [`Missed`] for a replayed read the recording lacks, which stops the
    /// filter.
    fn desktop(&mut self) -> Read<Option<WindowHandle>>;
    /// The window's class, empty for none.
    ///
    /// # Errors
    ///
    /// [`Missed`] for a replayed read the recording lacks, which stops the
    /// filter.
    fn class(&mut self, window: WindowHandle) -> Read<String>;
    /// Whether the input desktop can be opened: the user's, not a secure
    /// one.
    ///
    /// # Errors
    ///
    /// [`Missed`] for a replayed read the recording lacks, which stops the
    /// filter.
    fn input_desktop_opens(&mut self) -> Read<bool>;
}

/// What the listener's hook tells of the raw `WinEvent` `raw`, by NVDA's
/// callback (`IAccessibleHandler/internalWinEventHandler.py` 66 to 196) in
/// its order: no object at or past `OBJID_ALERT`; a location change of the
/// caret's alone; a destroy, which reads nothing, of a window's own object
/// alone, the one NVDA acts on (`processDestroyWinEvent`,
/// `IAccessibleHandler/__init__.py` 911 to 940); a window's own object
/// taken as its client's; no window, or a gone window of an end, taken as
/// the desktop, and any other gone window's event dropped; then the drops
/// by the window's class: Excel's proxied UI Automation events, the IME
/// candidate window's menu events, Program Manager's and the taskbar's
/// foreground, and Windows Live Messenger's hidden window. `None` for an
/// event dropped, or of an id the listener does not hook. Every other fact
/// of the window is Core's drain's to read.
///
/// # Errors
///
/// A read's [`Missed`], which ends the filter at that read.
pub fn listened(raw: RawWinEvent, reads: &mut impl HookReads) -> Read<Option<(Told, MsaaIds)>> {
    let RawWinEvent {
        event,
        hwnd,
        id_object,
        id_child,
    } = raw;
    let Some((_, told)) = LISTENER_EVENTS.iter().find(|(id, _)| *id == event) else {
        return Ok(None);
    };
    if id_object <= objid::ALERT {
        return Ok(None);
    }
    if event == EVENT_OBJECT_LOCATIONCHANGE && id_object != objid::CARET {
        return Ok(None);
    }
    let own = id_object == objid::WINDOW && id_child == CHILDID_SELF;
    let window = WindowHandle::new(hwnd);
    if event == EVENT_OBJECT_DESTROY {
        let ids = |window| MsaaIds {
            window,
            object: objid::WINDOW,
            child: CHILDID_SELF,
        };
        return Ok(window
            .filter(|_| own)
            .map(|window| (Told::Destroy, ids(window))));
    }
    let object = if own { objid::CLIENT } else { id_object };
    let ends = matches!(
        event,
        EVENT_SYSTEM_SWITCHEND | EVENT_SYSTEM_MENUEND | EVENT_SYSTEM_MENUPOPUPEND
    );
    let exists = match window {
        Some(window) => reads.is_window(window)?,
        None => false,
    };
    let window = match window {
        Some(window) if exists => window,
        Some(_) if !ends => return Ok(None),
        Some(_) | None => match reads.desktop()? {
            Some(desktop) => desktop,
            None => return Ok(None),
        },
    };
    let class = reads.class(window)?;
    let menu = matches!(
        event,
        EVENT_SYSTEM_MENUSTART
            | EVENT_SYSTEM_MENUEND
            | EVENT_SYSTEM_MENUPOPUPSTART
            | EVENT_SYSTEM_MENUPOPUPEND
    );
    let dropped = (class == "EXCEL7" && object > 0)
        || (class == "Microsoft.IME.UIManager.CandidateWindow.Host" && menu)
        || (event == EVENT_SYSTEM_FOREGROUND && is_shell_foreground_class(&class))
        || class == "MSNHiddenWindowClass";
    if dropped {
        return Ok(None);
    }
    let told = if let Told::DesktopSwitch { .. } = told {
        Told::DesktopSwitch {
            input_desktop_open: reads.input_desktop_opens()?,
        }
    } else {
        *told
    };
    let ids = MsaaIds {
        window,
        object,
        child: id_child,
    };
    Ok(Some((told, ids)))
}

/// What a sink of the listener's hooks hands the root of `callback`, which
/// began `trace`: the event [`listened`] keeps, stamped with its thread and
/// the time; nothing
/// for an event dropped, or one whose filter stopped at a replayed read the
/// recording lacks, which the replay listed.
pub fn hooked_tell<A: WindowsApi + ClockApi>(
    api: &mut A,
    callback: MsaaCallback,
    trace: TraceId,
) -> Option<WinEventTell> {
    let MsaaCallback::WinEvent {
        event,
        window,
        object,
        child,
        thread,
        ..
    } = callback;
    let raw = RawWinEvent {
        event,
        hwnd: window,
        id_object: object,
        id_child: child,
    };
    let (told, ids) = listened(raw, &mut ApiReads::new(api)).ok()??;
    Some(WinEventTell {
        event: told,
        ids,
        thread: EventThread::of(thread),
        at: Time(api.now()),
        trace,
    })
}

/// Why the listener's hooks could not be set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HooksFailed {
    /// Windows refused the hook of `event`.
    Refused {
        /// The event.
        event: u32,
    },
    /// A replayed registration the recording lacks, listed.
    Missed(Missed),
}

/// One of the listener's desktop hooks, as its root's part holds it: the
/// raw event it is set for, over every process, and its recording id,
/// none in a process that records nothing, which writes no part. They are
/// set once at the listener's start and never change, so the root holds
/// them, and a replay's restore seeds its hooks from them. A saved hook
/// with no recording id is refused at the restore, never read as a hook
/// the replay cannot seed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "SavedHook")]
pub struct DesktopHook {
    /// The raw event.
    pub event: u32,
    /// The hook's recording id.
    pub hook: Option<verbatim_windows_calls::object::ObjectId>,
}

/// A desktop hook as its saved form reads, before its id is checked.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedHook {
    event: u32,
    hook: Option<verbatim_windows_calls::object::ObjectId>,
}

impl TryFrom<SavedHook> for DesktopHook {
    type Error = String;

    fn try_from(saved: SavedHook) -> Result<Self, String> {
        match saved.hook {
            Some(hook) => Ok(Self {
                event: saved.event,
                hook: Some(hook),
            }),
            None => Err(format!(
                "the desktop hook for event {:#x} has no recording id",
                saved.event
            )),
        }
    }
}

/// Sets the listener's hooks through `api`, one per raw event of
/// [`LISTENER_EVENTS`] over every process, as NVDA sets one per event
/// (`IAccessibleHandler/internalWinEventHandler.py` 214 to 224), each with
/// the sink `sink` makes, each with its event. On a failure the hooks
/// already set are removed, as they are dropped.
///
/// # Errors
///
/// [`HooksFailed`].
pub fn set_hooks<A: WinEventApi>(
    api: &mut A,
    sink: impl Fn() -> WinEventSink,
) -> Result<Vec<(u32, A::Hook)>, HooksFailed> {
    let mut hooks = Vec::new();
    for (event, _) in LISTENER_EVENTS {
        let set = api.set_win_event_hook(event, HookScope::AllProcesses, sink());
        let hook = set.map_err(|miss| HooksFailed::Missed(miss.into()))?;
        hooks.push((event, hook.ok_or(HooksFailed::Refused { event })?));
    }
    Ok(hooks)
}

/// The hook's reads through `api`'s [`WindowsApi`], each passing a
/// replay's miss on; a live read never misses.
pub struct ApiReads<'a, A> {
    api: &'a mut A,
}

impl<'a, A: WindowsApi> ApiReads<'a, A> {
    /// The reads through `api`.
    pub const fn new(api: &'a mut A) -> Self {
        Self { api }
    }
}

impl<A: WindowsApi> HookReads for ApiReads<'_, A> {
    fn is_window(&mut self, window: WindowHandle) -> Read<bool> {
        self.api.is_window(&window).map_err(Into::into)
    }

    fn desktop(&mut self) -> Read<Option<WindowHandle>> {
        self.api.desktop().map_err(Into::into)
    }

    fn class(&mut self, window: WindowHandle) -> Read<String> {
        let class = self.api.class_name(&window).map_err(Into::<Missed>::into)?;
        Ok(match class {
            Ok(class) => class.lossy(),
            // A window whose class Windows does not give, one gone, has
            // none, as NVDA's `getClassName` gives an empty name.
            Err(code) => {
                log::handled!(
                    Category::Events,
                    code,
                    "a window's class could not be read, taken as none"
                );
                String::new()
            }
        })
    }

    fn input_desktop_opens(&mut self) -> Read<bool> {
        self.api.input_desktop_opens().map_err(Into::into)
    }
}

#[cfg(test)]
mod hooks_tests {
    use std::num::NonZeroU32;

    use verbatim_windows_calls::api::{Call, Registration, Replayed, Source, WindowsCall};
    use verbatim_windows_calls::json::Json;
    use verbatim_windows_calls::object::ObjectId;
    use verbatim_windows_calls::object::ThreadNo;

    use super::*;

    /// Answers scripted by call, each used once in order; the calls made,
    /// and the hooks given sinks.
    #[derive(Debug, Default)]
    struct Script {
        answers: Vec<(Call, Json)>,
        made: Vec<Call>,
        hooked: Vec<ObjectId>,
        /// The clock's one reading, for a test that reads it.
        clock: Option<u64>,
    }

    impl Script {
        fn answers(mut self, call: Call, answer: &impl serde::Serialize) -> Self {
            self.answers.push((call, Json::of(answer).unwrap()));
            self
        }
    }

    impl Source for Script {
        fn answer(&mut self, call: &Call) -> Option<Json> {
            self.made.push(call.clone());
            let at = self.answers.iter().position(|(each, _)| each == call)?;
            Some(self.answers.remove(at).1)
        }

        fn unparsed(&mut self, call: &Call, error: &serde_json::Error) {
            panic!("{call:?}: {error}");
        }

        fn now(&mut self) -> u64 {
            self.clock
                .take()
                .expect("the clock is read once, by a test that sets it")
        }

        fn hooked(&mut self, hook: ObjectId, _: WinEventSink) {
            self.hooked.push(hook);
        }

        fn handled(&mut self, _: ObjectId, _: verbatim_windows_calls::api::ReplayedSink) {
            panic!("the hooks add no UI Automation handler");
        }

        fn refused(&mut self) -> bool {
            panic!("a hook's filter makes no counted call; the gate is never asked");
        }

        fn unwritten(&mut self) -> Option<std::io::Error> {
            panic!("a hook's filter writes nothing to Core");
        }

        fn blob(
            &mut self,
            call: &Call,
            hash: verbatim_windows_calls::blob::Hash,
        ) -> Option<std::sync::Arc<[u8]>> {
            panic!("{call:?}: a hook's filter reads no blob, yet named {hash}");
        }
    }

    fn id(n: u32) -> ObjectId {
        ObjectId {
            thread: ThreadNo(NonZeroU32::MIN),
            n: NonZeroU32::new(n).unwrap(),
        }
    }

    fn hook(event: u32, process: HookScope) -> Call {
        Call::Registration(Registration::WinEvent { event, process })
    }

    /// Every event the listener hooks, over every process, each answered
    /// with a new hook's id.
    fn every_event(mut script: Script) -> Script {
        for (n, (event, _)) in (1..).zip(LISTENER_EVENTS) {
            script = script.answers(hook(event, HookScope::AllProcesses), &Some(id(n)));
        }
        script
    }

    /// The listener's hooks are one per raw event NVDA hooks, over every
    /// process, in the list's order.
    #[test]
    fn the_listener_hooks_each_event_nvda_hooks() {
        let mut api = Replayed::new(every_event(Script::default()));
        let hooks = set_hooks(&mut api, || {
            WinEventSink::new(std::sync::Arc::default(), |_, _| {})
        })
        .unwrap();
        assert_eq!(hooks.len(), LISTENER_EVENTS.len());
        let calls: Vec<Call> = LISTENER_EVENTS
            .iter()
            .map(|(event, _)| hook(*event, HookScope::AllProcesses))
            .collect();
        assert_eq!(api.source().made, calls);
        let (events, hooks): (Vec<u32>, Vec<_>) = hooks.into_iter().unzip();
        assert_eq!(events, LISTENER_EVENTS.map(|(event, _)| event));
        assert_eq!(api.source().hooked, hooks);
    }

    /// A hook Windows refuses fails the setting, naming it; a registration
    /// the recording lacks is a miss.
    #[test]
    fn a_refused_or_missed_hook_fails_the_hooks() {
        let (first, _) = LISTENER_EVENTS[0];
        let script =
            Script::default().answers(hook(first, HookScope::AllProcesses), &None::<ObjectId>);
        let made = set_hooks(&mut Replayed::new(script), || {
            WinEventSink::new(std::sync::Arc::default(), |_, _| {})
        });
        assert_eq!(made.unwrap_err(), HooksFailed::Refused { event: first });
        let made = set_hooks(&mut Replayed::new(Script::default()), || {
            WinEventSink::new(std::sync::Arc::default(), |_, _| {})
        });
        assert!(matches!(made.unwrap_err(), HooksFailed::Missed(_)));
    }

    /// The hook's reads go through the API: a foreground of a window that
    /// exists reads it and its class; a read the recording lacks is passed
    /// on as a miss.
    #[test]
    fn the_hooks_reads_go_through_the_api_and_pass_a_miss_on() {
        let window = WindowHandle::of::<0x20>();
        let raw = RawWinEvent {
            event: EVENT_SYSTEM_FOREGROUND,
            hwnd: 0x20,
            id_object: objid::WINDOW,
            id_child: CHILDID_SELF,
        };
        let class: Result<verbatim_windows_calls::utf16::Utf16, i32> =
            Ok(verbatim_windows_calls::utf16::Utf16::from("Notepad"));
        let script = Script::default()
            .answers(Call::Windows(WindowsCall::IsWindow { window }), &true)
            .answers(Call::Windows(WindowsCall::ClassName { window }), &class);
        let mut api = Replayed::new(script);
        let kept = listened(raw, &mut ApiReads::new(&mut api)).unwrap();
        let ids = MsaaIds {
            window,
            object: objid::CLIENT,
            child: CHILDID_SELF,
        };
        assert_eq!(kept, Some((Told::Foreground, ids)));
        let mut api = Replayed::new(Script::default());
        let missed = listened(raw, &mut ApiReads::new(&mut api));
        assert!(missed.is_err());
    }

    /// A desktop switch of no window is the desktop's, told with whether
    /// the input desktop opens, the thread that raised it and the time the
    /// hook received it; an event over a read the recording lacks is not
    /// told.
    #[test]
    fn a_hooked_event_is_told_with_its_thread_and_time_unless_a_read_missed() {
        let desktop = WindowHandle::of::<0x10>();
        let callback = MsaaCallback::WinEvent {
            event: EVENT_SYSTEM_DESKTOPSWITCH,
            window: 0,
            object: objid::CLIENT,
            child: CHILDID_SELF,
            thread: 7,
            time: 0,
        };
        let class: Result<verbatim_windows_calls::utf16::Utf16, i32> =
            Ok(verbatim_windows_calls::utf16::Utf16::from("#32769"));
        let mut script = Script::default()
            .answers(Call::Windows(WindowsCall::Desktop {}), &Some(desktop))
            .answers(
                Call::Windows(WindowsCall::ClassName { window: desktop }),
                &class,
            )
            .answers(Call::Windows(WindowsCall::InputDesktopOpens {}), &false);
        script.clock = Some(1234);
        let mut api = Replayed::new(script);
        let told = hooked_tell(&mut api, callback, verbatim_protocol::peer::fixtures::TRACE);
        assert_eq!(
            told,
            Some(WinEventTell {
                event: Told::DesktopSwitch {
                    input_desktop_open: false
                },
                ids: MsaaIds {
                    window: desktop,
                    object: objid::CLIENT,
                    child: CHILDID_SELF,
                },
                thread: EventThread::of(7),
                at: Time(1234),
                trace: verbatim_protocol::peer::fixtures::TRACE,
            })
        );
        let script =
            Script::default().answers(Call::Windows(WindowsCall::Desktop {}), &Some(desktop));
        assert_eq!(
            hooked_tell(
                &mut Replayed::new(script),
                callback,
                verbatim_protocol::peer::fixtures::TRACE
            ),
            None
        );
    }

    /// A replayed event whose first read the recording lacks stops the
    /// filter there: the switch's end over a window it cannot read reads no
    /// desktop and no class after it, and is not told.
    #[test]
    fn a_first_read_missed_stops_the_filter() {
        let window = WindowHandle::of::<0x20>();
        let desktop = WindowHandle::of::<0x10>();
        let callback = MsaaCallback::WinEvent {
            event: EVENT_SYSTEM_SWITCHEND,
            window: 0x20,
            object: objid::WINDOW,
            child: CHILDID_SELF,
            thread: 7,
            time: 0,
        };
        let class: Result<verbatim_windows_calls::utf16::Utf16, i32> =
            Ok(verbatim_windows_calls::utf16::Utf16::from("#32769"));
        let script = Script::default()
            .answers(Call::Windows(WindowsCall::Desktop {}), &Some(desktop))
            .answers(
                Call::Windows(WindowsCall::ClassName { window: desktop }),
                &class,
            );
        let mut api = Replayed::new(script);
        let told = hooked_tell(&mut api, callback, verbatim_protocol::peer::fixtures::TRACE);
        assert_eq!(told, None);
        let made = vec![Call::Windows(WindowsCall::IsWindow { window })];
        assert_eq!(api.source().made, made);
    }
}

#[cfg(test)]
#[path = "win_event_filter_tests.rs"]
mod filter_tests;
