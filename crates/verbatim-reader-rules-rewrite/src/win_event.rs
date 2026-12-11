//! The `WinEvent` hook's filter, in neutral code: which kind a raw
//! `WinEvent` is to an install, which events NVDA's early filters drop,
//! the object an event is delivered on, and the kind a tell names
//! (`docs/design/recording.md`, section 3.2), and the listener's hooks,
//! each set through the recorded API with a sink that runs the filter
//! there. The filter's reads go through `WindowsApi`, recorded live and
//! answered from a recording in replay, so one copy of each rule runs live
//! and replayed.

use verbatim_model::WindowHandle;
use verbatim_windows_calls::api::{
    HookScope, Missed, WinEventApi, WinEventSink, WindowOwner, WindowsApi,
};

/// `CHILDID_SELF`.
pub const CHILDID_SELF: i32 = 0;
/// `OBJID_WINDOW`.
pub const OBJID_WINDOW: i32 = 0;
/// `OBJID_SYSMENU`.
pub const OBJID_SYSMENU: i32 = -1;
/// `OBJID_MENU`.
pub const OBJID_MENU: i32 = -3;
/// `OBJID_CLIENT`.
pub const OBJID_CLIENT: i32 = -4;
/// `OBJID_CARET`.
pub const OBJID_CARET: i32 = -8;
/// `OBJID_ALERT`.
pub const OBJID_ALERT: i32 = -10;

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

/// The filter's reads of Windows, each one call that sends no application
/// a message, made raw and recorded by the hook's callback.
pub trait FilterReads {
    /// `GetDesktopWindow`, none for none.
    fn desktop(&mut self) -> Option<WindowHandle>;
    /// `GetForegroundWindow`, none for none.
    fn foreground(&mut self) -> Option<WindowHandle>;
    /// The window's class, empty for none.
    fn class(&mut self, window: WindowHandle) -> String;
}

/// What the filter kept of an event: its kind, the object it is delivered
/// on, and its window's class when a filter read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    /// Its kind to the install.
    pub kind: WinEventKind,
    /// The object it is delivered on ([`object_of`]).
    pub id_object: i32,
    /// Its window's class, when a filter read it.
    pub class: Option<String>,
}

/// The hook's filter of `raw` for an install of `kinds`: what it keeps of
/// it, or `None` for an event dropped. `desktop_name` says the event came
/// from the install's hook scoped to csrss's process, whose name changes
/// are the desktop window's alone ([`WinEventKind::DesktopName`]).
pub fn filter(
    raw: RawWinEvent,
    kinds: &[WinEventKind],
    desktop_name: bool,
    reads: &mut impl FilterReads,
) -> Option<Kept> {
    let RawWinEvent {
        event,
        hwnd,
        id_object,
        id_child,
    } = raw;
    let mut class = None;
    let kind = if desktop_name {
        let window = WindowHandle::new(hwnd);
        (window.is_some() && window == reads.desktop()).then_some(WinEventKind::DesktopName)
    } else {
        let ids = (event, hwnd, id_object, id_child);
        let reads = std::cell::RefCell::new(reads);
        if shown_in_front(ids, kinds, || reads.borrow_mut().foreground()) {
            Some(WinEventKind::Show)
        } else {
            wanted_kind(
                ids,
                kinds,
                |window| {
                    WindowHandle::new(window)
                        .map_or_else(String::new, |window| reads.borrow_mut().class(window))
                },
                &mut class,
            )
        }
    }?;
    Some(Kept {
        kind,
        id_object: object_of(kind, id_object, id_child),
        class,
    })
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
    /// keyboard hook (`books/dev/src/explanation/architecture.md`, "Standing rules without a number").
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
    /// wakes the thread (`books/dev/src/reference/adr/0001-focus.md`, "The desktop's return and
    /// name"); every other
    /// window's is dropped at the hook. It is never [`WinEventKind::NameChange`].
    DesktopName,
    /// `EVENT_OBJECT_SHOW` from a window of one of NVDA's show classes
    /// other than the tooltip's ([`OTHER_SHOW_CLASSES`]), for a client or
    /// custom object: only an install that asks for this kind receives
    /// it, as this kind, so that the focus listener tells Core every show
    /// NVDA accepts (`eventHandler.py` 506 to 515), while an outpost's
    /// [`WinEventKind::Show`] stays the tooltip's alone.
    OtherShow,
}

/// Every raw `WinEvent` id Verbatim subscribes to, paired with its normalized
/// kind. An install subscribes to the subset whose kind the caller asked for;
/// [`kind_among`] maps a delivered event id back to its kind among the
/// kinds the install asked for. Each raw id appears once, checked as the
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
/// only for the keyboard hook's view of the foreground (`books/dev/src/explanation/architecture.md`, "Standing rules without a number"): the listener keeps them unhooked ([`suspend_kinds`]) except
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
    /// How many milliseconds before the callback Windows raised it
    /// (delivery to an out-of-context hook waits for the installing
    /// thread's message loop).
    pub raised_ms_ago: u32,
}

/// Whether `class` is Program Manager's or the taskbar's, whose foreground
/// events NVDA never takes for a foreground change.
#[must_use]
pub fn is_shell_foreground_class(class: &str) -> bool {
    matches!(class, "Progman" | "Shell_TrayWnd")
}

/// The window class of a standard tooltip, help balloons included.
pub const TOOLTIP_CLASS: &str = "tooltips_class32";

/// NVDA's show classes other than the tooltip's, whose shows it accepts
/// (`eventHandler.py` 506 to 515): [`WinEventKind::OtherShow`].
pub const OTHER_SHOW_CLASSES: [&str; 5] = [
    "Frame Notification Bar",
    "mscandui21.candidate",
    "mscandui40.candidate",
    "MSCandUIWindow_Candidate",
    "TTrayAlert",
];

/// The kind a tell of `event` names to Core (ADR 0003, "Properties, event
/// kinds and requests"), from its kind: `None`
/// for the kinds the listener tells nothing of, the console host's five,
/// which its outpost keeps, a text selection change, and the desktop
/// window's name change hooked for today's news of the desktop, which the
/// desktop-wide name change tells.
#[must_use]
pub fn tell_kind(event: &WinEvent) -> Option<verbatim_model::event_kind::EventKind> {
    told(event.kind)
}

/// The kind a tell names of an event of `kind`, the filter's: none for a
/// kind told nothing of.
#[must_use]
pub const fn told(kind: WinEventKind) -> Option<verbatim_model::event_kind::EventKind> {
    use verbatim_model::event_kind::EventKind;
    Some(match kind {
        WinEventKind::Focus => EventKind::MsaaFocus,
        WinEventKind::Foreground => EventKind::Foreground,
        WinEventKind::ShellForeground => EventKind::ShellForeground,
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
        | WinEventKind::DesktopName => return None,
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

/// The [`WinEventKind`] the raw event `event` on (`hwnd`, `id_object`,
/// `id_child`) has among `kinds`, if [`is_wanted`] keeps it, `None` for
/// events we do not want. A window's class is read from Windows with
/// `class_of`, at most once for the event and only when a filter asks it,
/// and left in `read` when it was.
pub fn wanted_kind(
    (event, hwnd, id_object, id_child): (u32, isize, i32, i32),
    kinds: &[WinEventKind],
    class_of: impl Fn(isize) -> String,
    read: &mut Option<String>,
) -> Option<WinEventKind> {
    // The system caret's show is a caret event, as NVDA handles it, not a
    // tooltip's show.
    if event == EVENT_OBJECT_SHOW && id_object == OBJID_CARET {
        return kinds
            .contains(&WinEventKind::Caret)
            .then_some(WinEventKind::Caret);
    }
    // Read at most once for the event.
    let mut class = || read.get_or_insert_with(|| class_of(hwnd)).clone();
    // Program Manager's or the taskbar's coming to the front, for an install
    // that asks for it, as its own kind.
    if event == EVENT_SYSTEM_FOREGROUND
        && kinds.contains(&WinEventKind::ShellForeground)
        && is_shell_foreground_class(&class())
    {
        return Some(WinEventKind::ShellForeground);
    }
    // A show of one of NVDA's other show classes, for an install that asks
    // for it, as its own kind, for a client or custom object as a
    // tooltip's show is kept.
    if event == EVENT_OBJECT_SHOW
        && kinds.contains(&WinEventKind::OtherShow)
        && (id_object == OBJID_CLIENT || id_object == OBJID_WINDOW || id_object > 0)
        && OTHER_SHOW_CLASSES.contains(&class().as_str())
    {
        return Some(WinEventKind::OtherShow);
    }
    kind_among(event, kinds).filter(|&kind| is_wanted(kind, id_object, id_child, &mut class))
}

/// Whether the raw event `event` on (`hwnd`, `id_object`, `id_child`) is a
/// window object's show of the window in front, which `in_front` reads,
/// for an install that hears shows: kept as a show, whatever its class,
/// and delivered on its client object ([`object_of`]), as Core reads a
/// dialog it postponed at its show
/// (`books/dev/src/explanation/design/focus.md`, "A dialog read once it is
/// shown"). The window in front is read as the callback runs, after the
/// event: a guess, which can only delay speech, since a show dropped
/// wrongly leaves the dialog for its next foreground report and one told
/// wrongly asks nothing.
#[must_use]
pub fn shown_in_front(
    (event, hwnd, id_object, id_child): (u32, isize, i32, i32),
    kinds: &[WinEventKind],
    in_front: impl FnOnce() -> Option<WindowHandle>,
) -> bool {
    event == EVENT_OBJECT_SHOW
        && id_object == OBJID_WINDOW
        && id_child == CHILDID_SELF
        && kinds.contains(&WinEventKind::Show)
        && WindowHandle::new(hwnd).is_some_and(|window| in_front() == Some(window))
}

/// The object an event of `kind` on (`id_object`, `id_child`) is delivered
/// on. An event on a window object stands for its client area, as NVDA's
/// event hook treats it, so a window's foreground report and a focus on
/// its client area name one object. A window's destruction keeps the
/// window object, which is how its end is recognized. A console event's
/// ids are coordinates, counts, or flags, never an object, and are kept as
/// they are.
#[must_use]
pub fn object_of(kind: WinEventKind, id_object: i32, id_child: i32) -> i32 {
    if !matches!(
        kind,
        WinEventKind::Destroy | WinEventKind::ConsoleUpdate | WinEventKind::ConsoleCaret
    ) && id_object == OBJID_WINDOW
        && id_child == CHILDID_SELF
    {
        OBJID_CLIENT
    } else {
        id_object
    }
}

/// Maps a raw event id to its [`WinEventKind`] when that kind is among
/// `kinds`.
#[must_use]
pub fn kind_among(event: u32, kinds: &[WinEventKind]) -> Option<WinEventKind> {
    SUBSCRIPTIONS
        .iter()
        .find_map(|&(id, kind)| (id == event && kinds.contains(&kind)).then_some(kind))
}

/// NVDA's early filters for `WinEvent`s, all local checks: a location
/// change matters only for the caret; object ids at or below `OBJID_ALERT`
/// are not accessible objects; a focus on a menu bar object itself is not a
/// real focus; Program Manager and the taskbar never report a foreground
/// change; the IME candidate window's menu events are not menus; and
/// Excel's `EXCEL7` window's events on its child objects, which are its UIA
/// events proxied into MSAA, are dropped before anything asks the window
/// for its provider, which freezes some builds of Excel 2016 (NVDA's
/// `winEventCallback`, `internalWinEventHandler.py` 139 to 150, and its
/// event limiter). `class` gives the window's class.
///
/// None of these applies to the console host's events, whose object and
/// child ids carry data rather than an object: a scroll's horizontal
/// distance, a cell, or flags. NVDA hooks them apart from its other events
/// (`winConsoleHandler.py`), where none of these filters runs, so a scroll
/// of ten or more columns to the left, whose object id is at or below
/// `OBJID_ALERT`, is kept. They have no console-specific check here: the
/// worker takes them only from the focused console terminal's window.
pub fn is_wanted(
    kind: WinEventKind,
    id_object: i32,
    id_child: i32,
    class: &mut impl FnMut() -> String,
) -> bool {
    if matches!(
        kind,
        WinEventKind::ConsoleUpdate | WinEventKind::ConsoleCaret | WinEventKind::DesktopSwitch
    ) {
        return true;
    }
    if kind == WinEventKind::Caret {
        return id_object == OBJID_CARET;
    }
    if id_object <= OBJID_ALERT {
        return false;
    }
    if kind == WinEventKind::Focus
        && (id_object == OBJID_MENU || id_object == OBJID_SYSMENU)
        && id_child == CHILDID_SELF
    {
        return false;
    }
    if id_object > 0 && &*class() == "EXCEL7" {
        return false;
    }
    match kind {
        WinEventKind::Foreground => !is_shell_foreground_class(&class()),
        WinEventKind::MenuStart
        | WinEventKind::MenuPopupStart
        | WinEventKind::MenuPopupEnd
        | WinEventKind::MenuEnd => &*class() != "Microsoft.IME.UIManager.CandidateWindow.Host",
        // NVDA accepts a show event only from a few window classes, of
        // which the tooltip is the standard control's, and only for a
        // client or custom object; a window object stands for the client.
        WinEventKind::Show => {
            (id_object == OBJID_CLIENT || id_object == OBJID_WINDOW || id_object > 0)
                && &*class() == TOOLTIP_CLASS
        }
        WinEventKind::Focus
        | WinEventKind::ValueChange
        | WinEventKind::StateChange
        | WinEventKind::NameChange
        | WinEventKind::DescriptionChange
        | WinEventKind::Selection
        | WinEventKind::SelectionAdd
        | WinEventKind::SelectionRemove
        | WinEventKind::SelectionWithin
        | WinEventKind::Hide
        | WinEventKind::SwitchEnd
        | WinEventKind::Destroy
        | WinEventKind::Alert
        | WinEventKind::Caret
        | WinEventKind::TextSelectionChange
        | WinEventKind::ConsoleUpdate
        | WinEventKind::ShellForeground
        | WinEventKind::ConsoleCaret
        | WinEventKind::DesktopSwitch
        | WinEventKind::DesktopName
        | WinEventKind::OtherShow => true,
    }
}

/// The `WinEvent` kinds the listener hooks: every kind it tells Core of
/// ([`tell_kind`]). The console host's events, which the
/// consoles' thread watch hooks, are later work with the terminal phase.
pub const LISTENER_KINDS: &[WinEventKind] = &[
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
    WinEventKind::DesktopSwitch,
];

/// What one of the listener's hooks was set for, which its sink knows: the
/// filter's "which hook heard it".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hooked {
    /// One raw event of the listener's kinds, over every process.
    Event,
    /// The desktop window's name change, scoped to the process that owns
    /// the desktop window, csrss's, which raises it.
    DesktopName,
}

/// Why the listener's hooks could not be set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HooksFailed {
    /// Windows named no process for the desktop window.
    NoDesktopProcess,
    /// Windows refused the hook of `event` scoped to `process`.
    Refused {
        /// The event.
        event: u32,
        /// The processes it was scoped to.
        process: HookScope,
    },
    /// A replayed read or registration the recording lacks, listed.
    Missed,
}

/// A replayed read or registration the recording lacks, listed.
fn missed(miss: impl Into<Missed>) -> HooksFailed {
    let Missed = miss.into();
    HooksFailed::Missed
}

/// Sets the hooks of `kinds` through `api`, each with the sink `sink`
/// makes for what it is set for: each raw event of the kinds over every
/// process, and with [`WinEventKind::DesktopName`] the desktop window's
/// name change scoped to the desktop window's process. On a failure the
/// hooks already set are removed, as they are dropped.
///
/// # Errors
///
/// [`HooksFailed`].
pub fn set_hooks<A: WinEventApi + WindowsApi>(
    api: &mut A,
    kinds: &[WinEventKind],
    sink: impl Fn(Hooked) -> WinEventSink,
) -> Result<Vec<A::Hook>, HooksFailed> {
    let mut hooks = Vec::new();
    let hook = |api: &mut A, event: u32, process: HookScope, hooked: Hooked| {
        api.set_win_event_hook(event, process, sink(hooked))
            .map_err(missed)?
            .ok_or(HooksFailed::Refused { event, process })
    };
    for (event, kind) in SUBSCRIPTIONS {
        if kinds.contains(&kind) {
            hooks.push(hook(api, event, HookScope::AllProcesses, Hooked::Event)?);
        }
    }
    if kinds.contains(&WinEventKind::DesktopName) {
        let desktop = api.desktop().map_err(missed)?;
        let owner = match desktop {
            Some(desktop) => api.owner(&desktop).map_err(missed)?,
            None => None,
        };
        let Some(WindowOwner { process, .. }) = owner else {
            return Err(HooksFailed::NoDesktopProcess);
        };
        hooks.push(hook(
            api,
            EVENT_OBJECT_NAMECHANGE,
            HookScope::One(process),
            Hooked::DesktopName,
        )?);
    }
    Ok(hooks)
}

/// The filter's reads through `api`'s [`WindowsApi`], keeping whether one
/// missed: the filter takes no miss of its own, so a read after a miss
/// answers nothing found, and the event filtered over it is dropped.
pub struct ApiReads<'a, A> {
    api: &'a mut A,
    missed: bool,
}

impl<'a, A: WindowsApi> ApiReads<'a, A> {
    /// The reads through `api`.
    pub const fn new(api: &'a mut A) -> Self {
        Self { api, missed: false }
    }

    /// Whether a read missed, which the replay listed.
    #[must_use]
    pub const fn missed(&self) -> bool {
        self.missed
    }

    /// What `read` found, or `nothing` after keeping its miss.
    fn or_nothing<T, E>(&mut self, read: Result<T, E>, nothing: T) -> T {
        read.unwrap_or_else(|_| {
            self.missed = true;
            nothing
        })
    }
}

impl<A: WindowsApi> FilterReads for ApiReads<'_, A> {
    fn desktop(&mut self) -> Option<WindowHandle> {
        let read = self.api.desktop();
        self.or_nothing(read, None)
    }

    fn foreground(&mut self) -> Option<WindowHandle> {
        let read = self.api.foreground();
        self.or_nothing(read, None)
    }

    fn class(&mut self, window: WindowHandle) -> String {
        let read = self.api.class_name(&window).map(|class| match class {
            Ok(class) => class.lossy(),
            // A window whose class Windows does not give, one gone, has
            // none, as NVDA's `getClassName` gives an empty name.
            Err(code) => {
                tracing::debug!(code, "a window's class could not be read, taken as none");
                String::new()
            }
        });
        self.or_nothing(read, String::new())
    }
}

#[cfg(test)]
mod hooks_tests {
    use std::cell::RefCell;
    use std::num::NonZeroU32;
    use std::rc::Rc;

    use verbatim_model::{Pid, ThreadId};
    use verbatim_protocol::ids::ThreadNo;
    use verbatim_protocol::line::Json;
    use verbatim_windows_calls::api::{Call, Registration, Replayed, Source, WindowsCall};
    use verbatim_windows_calls::object::ObjectId;

    use super::*;

    /// Answers scripted by call, each used once in order; the calls made,
    /// and the hooks given sinks.
    #[derive(Debug, Default)]
    struct Script {
        answers: Vec<(Call, Json)>,
        made: Vec<Call>,
        hooked: Vec<ObjectId>,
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
            panic!("no clock read");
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

    /// An install's kinds with the desktop's name change, which the
    /// listener's do not hold.
    const NAMED: &[WinEventKind] = &[WinEventKind::Focus, WinEventKind::DesktopName];

    /// Every event `kinds` hook, over every process, each answered with a
    /// new hook's id.
    fn every_event(mut script: Script, kinds: &[WinEventKind]) -> (Script, Vec<u32>) {
        let events: Vec<u32> = SUBSCRIPTIONS
            .iter()
            .filter(|(_, kind)| kinds.contains(kind))
            .map(|(event, _)| *event)
            .collect();
        for (n, event) in (1..).zip(&events) {
            script = script.answers(hook(*event, HookScope::AllProcesses), &Some(id(n)));
        }
        (script, events)
    }

    /// The listener's hooks are one per raw event of its kinds over every
    /// process, each with an `Event` sink, and no desktop name hook, its
    /// kinds holding none.
    #[test]
    fn the_listener_hooks_each_event_of_its_kinds() {
        let (script, events) = every_event(Script::default(), LISTENER_KINDS);
        let mut api = Replayed::new(script);
        let hooks = set_hooks(&mut api, LISTENER_KINDS, |hooked| {
            assert_eq!(hooked, Hooked::Event);
            WinEventSink::new(|_| {})
        })
        .unwrap();
        assert_eq!(hooks.len(), events.len());
        let calls: Vec<Call> = events
            .iter()
            .map(|event| hook(*event, HookScope::AllProcesses))
            .collect();
        assert_eq!(api.source().made, calls);
    }

    /// The desktop window the hook tests' Windows names.
    const DESKTOP: WindowHandle = WindowHandle(0x10);

    /// An install of the desktop's name change hooks it scoped to the
    /// desktop window's process, after its raw events, with a `DesktopName`
    /// sink.
    #[test]
    fn the_desktops_name_is_hooked_in_its_process() {
        let (script, events) = every_event(Script::default(), NAMED);
        let script = script
            .answers(Call::Windows(WindowsCall::Desktop {}), &Some(DESKTOP))
            .answers(
                Call::Windows(WindowsCall::Owner { window: DESKTOP }),
                &Some(WindowOwner {
                    thread: ThreadId::new(5).unwrap(),
                    process: Pid(600),
                }),
            )
            .answers(
                hook(EVENT_OBJECT_NAMECHANGE, HookScope::One(Pid(600))),
                &Some(id(99)),
            );
        let mut api = Replayed::new(script);
        let made = Rc::new(RefCell::new(Vec::new()));
        let sinks = Rc::clone(&made);
        let hooks = set_hooks(&mut api, NAMED, |hooked| {
            sinks.borrow_mut().push(hooked);
            WinEventSink::new(|_| {})
        })
        .unwrap();
        assert_eq!(hooks.len(), events.len() + 1);
        assert_eq!(hooks.last(), Some(&id(99)));
        let mut expected = vec![Hooked::Event; events.len()];
        expected.push(Hooked::DesktopName);
        assert_eq!(*made.borrow(), expected);
        assert_eq!(api.source().hooked, hooks);
        let mut calls: Vec<Call> = events
            .iter()
            .map(|event| hook(*event, HookScope::AllProcesses))
            .collect();
        calls.push(Call::Windows(WindowsCall::Desktop {}));
        calls.push(Call::Windows(WindowsCall::Owner { window: DESKTOP }));
        calls.push(hook(EVENT_OBJECT_NAMECHANGE, HookScope::One(Pid(600))));
        assert_eq!(api.source().made, calls);
    }

    /// A desktop window whose process Windows does not name sets no name
    /// hook, and the setting fails.
    #[test]
    fn a_desktop_with_no_process_fails_the_hooks() {
        let (script, _) = every_event(Script::default(), NAMED);
        let script = script
            .answers(Call::Windows(WindowsCall::Desktop {}), &Some(DESKTOP))
            .answers(
                Call::Windows(WindowsCall::Owner { window: DESKTOP }),
                &None::<WindowOwner>,
            );
        let made = set_hooks(&mut Replayed::new(script), NAMED, |_| {
            WinEventSink::new(|_| {})
        });
        assert_eq!(made.unwrap_err(), HooksFailed::NoDesktopProcess);
    }

    /// A desktop window Windows does not name sets no name hook and asks
    /// no owner, and the setting fails.
    #[test]
    fn no_desktop_window_fails_the_hooks() {
        let (script, events) = every_event(Script::default(), NAMED);
        let script = script.answers(
            Call::Windows(WindowsCall::Desktop {}),
            &None::<WindowHandle>,
        );
        let mut api = Replayed::new(script);
        let made = set_hooks(&mut api, NAMED, |_| WinEventSink::new(|_| {}));
        assert_eq!(made.unwrap_err(), HooksFailed::NoDesktopProcess);
        let mut calls: Vec<Call> = events
            .iter()
            .map(|event| hook(*event, HookScope::AllProcesses))
            .collect();
        calls.push(Call::Windows(WindowsCall::Desktop {}));
        assert_eq!(api.source().made, calls);
    }

    /// A hook Windows refuses fails the setting, naming it; a registration
    /// the recording lacks is a miss.
    #[test]
    fn a_refused_or_missed_hook_fails_the_hooks() {
        let first = SUBSCRIPTIONS
            .iter()
            .find(|(_, kind)| LISTENER_KINDS.contains(kind))
            .map(|(event, _)| *event)
            .unwrap();
        let script =
            Script::default().answers(hook(first, HookScope::AllProcesses), &None::<ObjectId>);
        let made = set_hooks(&mut Replayed::new(script), LISTENER_KINDS, |_| {
            WinEventSink::new(|_| {})
        });
        assert_eq!(
            made.unwrap_err(),
            HooksFailed::Refused {
                event: first,
                process: HookScope::AllProcesses
            }
        );
        let made = set_hooks(
            &mut Replayed::new(Script::default()),
            LISTENER_KINDS,
            |_| WinEventSink::new(|_| {}),
        );
        assert_eq!(made.unwrap_err(), HooksFailed::Missed);
    }

    /// The filter's reads through the API: a desktop name change on the
    /// desktop window is kept; a read the recording lacks is kept as a
    /// miss, so the event filtered over it is dropped.
    #[test]
    fn the_filters_reads_go_through_the_api_and_keep_a_miss() {
        let raw = RawWinEvent {
            event: EVENT_OBJECT_NAMECHANGE,
            hwnd: 0x10,
            id_object: OBJID_WINDOW,
            id_child: CHILDID_SELF,
        };
        let script =
            Script::default().answers(Call::Windows(WindowsCall::Desktop {}), &Some(DESKTOP));
        let mut api = Replayed::new(script);
        let mut reads = ApiReads::new(&mut api);
        let kept = filter(raw, NAMED, true, &mut reads);
        assert!(!reads.missed());
        assert_eq!(kept.map(|kept| kept.kind), Some(WinEventKind::DesktopName));
        let mut api = Replayed::new(Script::default());
        let mut reads = ApiReads::new(&mut api);
        let _ = filter(raw, NAMED, true, &mut reads);
        assert!(reads.missed());
    }
}

#[cfg(test)]
#[path = "win_event_filter_tests.rs"]
mod filter_tests;
