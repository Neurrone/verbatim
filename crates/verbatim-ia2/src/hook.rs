//! Out-of-context `WinEvent` hooks.
//!
//! MSAA events reach a Verbatim process as `WinEvent`s. The hooks are
//! installed with `WINEVENT_OUTOFCONTEXT`, so callbacks are delivered
//! asynchronously on the thread that installed them — the event thread — via
//! its message loop, with no code injected into the target (decision D1). That thread never makes a blocking call into the target: the
//! callback only captures the event address and hands it on.
//!
//! Two callers install these, with two scopes (decision D13). A per-application
//! outpost installs its subscriptions with `idProcess` set to the target pid,
//! so it sees only that application's events, its focus, foreground, menu,
//! alert, and tooltip events included (`books/dev/src/reference/adr/0001-focus.md`, "One route per
//! application, and the marker"). The focus listener installs its subscriptions with
//! `idProcess` zero, so it sees those events across the whole desktop, reads
//! the owning pid from each with a hang-safe local call, and forwards a fact
//! to the target's outpost only while that outpost's own hook is not yet in;
//! the end of a menu or of the Alt+Tab switcher, which goes to Core, it
//! always takes. Which events an install subscribes to is the caller's
//! choice ([`WinEventHook::install`] takes the kind list).
//!
//! The Win32 `WINEVENTPROC` has no user-context argument, so the callback is
//! held in a thread-local. Because one process hosts one hook set on one
//! thread, a thread-local is exactly the right scope.
//!
//! With the `sync-marker` feature, which only tests turn on, a hook set
//! may also hear its own process's sync markers
//! (`WinEventHook::install_with_sync_marker`): `WinEvent`s that any
//! thread of the process raises so that the hook thread knows, when one
//! arrives, that every event raised before it has arrived too.

use std::cell::RefCell;
use std::rc::Rc;

use crate::com::CHILDID_SELF;
use verbatim_win32::window::handle_value;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::SystemInformation::GetTickCount;
#[cfg(feature = "sync-marker")]
use windows::Win32::System::Threading::GetCurrentProcessId;
#[cfg(feature = "sync-marker")]
use windows::Win32::UI::Accessibility::NotifyWinEvent;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
#[cfg(feature = "sync-marker")]
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, EVENT_AIA_START, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_CONSOLE_CARET, EVENT_CONSOLE_LAYOUT, EVENT_CONSOLE_UPDATE_REGION,
    EVENT_CONSOLE_UPDATE_SCROLL, EVENT_CONSOLE_UPDATE_SIMPLE, EVENT_OBJECT_DESCRIPTIONCHANGE,
    EVENT_OBJECT_DESTROY, EVENT_OBJECT_FOCUS, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE,
    EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_SELECTION, EVENT_OBJECT_SELECTIONADD,
    EVENT_OBJECT_SELECTIONREMOVE, EVENT_OBJECT_SELECTIONWITHIN, EVENT_OBJECT_SHOW,
    EVENT_OBJECT_STATECHANGE, EVENT_OBJECT_TEXTSELECTIONCHANGED, EVENT_OBJECT_VALUECHANGE,
    EVENT_SYSTEM_ALERT, EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MENUEND,
    EVENT_SYSTEM_MENUPOPUPEND, EVENT_SYSTEM_MENUPOPUPSTART, EVENT_SYSTEM_MENUSTART,
    EVENT_SYSTEM_SWITCHEND, GetDesktopWindow, GetForegroundWindow, GetWindowThreadProcessId,
    OBJID_ALERT, OBJID_CARET, OBJID_CLIENT, OBJID_MENU, OBJID_SYSMENU, OBJID_WINDOW,
    WINEVENT_OUTOFCONTEXT,
};
#[cfg(feature = "sync-marker")]
use windows::core::w;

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
    /// once for a selection's move (`books/dev/src/reference/crates/verbatim-outpost.md`,
    /// "Terminals").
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
const SUBSCRIPTIONS: [(u32, WinEventKind); 27] = [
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
/// only the console host raises and its outpost keeps
/// (`books/dev/src/reference/crates/verbatim-outpost.md`, "The console host's
/// events"). No other outpost hooks a `WinEvent`.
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
/// by the same thread within the same tick of the clock
/// (`books/dev/src/reference/crates/verbatim-outpost.md`, "The hand-over of an application's MSAA
/// events").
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
    /// When Windows raised it, `dwmsEventTime`, on [`event_clock`]'s clock.
    pub time: u32,
    /// How many milliseconds before the callback Windows raised it
    /// (delivery to an out-of-context hook waits for the installing
    /// thread's message loop).
    pub raised_ms_ago: u32,
}

/// Called on the installing thread for each in-scope event, with the class
/// of its window, `hwnd`, when the hook's filter read it for the event, so
/// that the event's handling reads it no more. It must not block: its job
/// is to enqueue the event for handling elsewhere.
pub type WinEventCallback = Box<dyn Fn(WinEvent, Option<&str>)>;

/// A [`WinEventCallback`] as its hook set keeps it, cloned out before it
/// is called.
type SharedCallback = Rc<dyn Fn(WinEvent, Option<&str>)>;

/// The `WinEvent` id of a sync marker ([`SyncMarker`]): an arbitrary id in
/// the range Windows sets aside for events defined outside it, by the
/// Accessibility Interoperability Alliance (`EVENT_AIA_START` to
/// `EVENT_AIA_END`). The marker hook is scoped to this process, so the same
/// id raised by another process is never taken for a marker, and a hook
/// set takes only the markers raised on its own window, so another hook
/// set's markers in this process are never taken for its own; another
/// process's global hook that asks for this id sees the markers, as it
/// would any process's events in that range.
#[cfg(feature = "sync-marker")]
const SYNC_MARKER_EVENT: u32 = EVENT_AIA_START + 0x05B1;

/// Called on the installing thread with the ticket of each sync marker
/// raised to its hook set ([`SyncMarker::raise`]), in the order the
/// markers arrive.
#[cfg(feature = "sync-marker")]
pub type SyncMarkerCallback = Box<dyn Fn(u64)>;

/// Raises sync markers, from any thread of the process, to the hook set
/// that made it ([`WinEventHook::install_with_sync_marker`]). A marker
/// is a `WinEvent` raised on a message-only window of the hook thread,
/// its ticket's high half in `idObject` and its low half in `idChild`.
///
/// It exists because a thread message posted to the hook thread may be
/// handled before a `WinEvent` raised before the post has been delivered
/// to that thread: `NotifyWinEvent` can return before an out-of-context
/// event reaches the hook thread. `WinEvent`s raised one after another,
/// by different threads and processes, have been seen to arrive in the
/// order raised (none of 1,100 standalone trials out of order, where a
/// posted message overtook the event in up to half), so a marker's
/// arrival is the evidence that every event raised before it has been
/// delivered.
#[cfg(feature = "sync-marker")]
#[derive(Clone, Copy, Debug)]
pub struct SyncMarker {
    /// The message-only window the markers are raised on, which the hook
    /// set destroys when it is dropped.
    hwnd: isize,
}

#[cfg(feature = "sync-marker")]
impl SyncMarker {
    /// Raises a marker carrying `ticket`. It returns at once; the hook
    /// set's thread hands the ticket to its marker callback once every
    /// event raised before this call has been delivered to it. A marker
    /// raised after the set was dropped never arrives.
    pub fn raise(self, ticket: u64) {
        // The ticket's two halves, put together again as it arrives.
        let [h0, h1, h2, h3, l0, l1, l2, l3] = ticket.to_be_bytes();
        let high = u32::from_be_bytes([h0, h1, h2, h3]);
        let low = u32::from_be_bytes([l0, l1, l2, l3]);
        // SAFETY: raising an event only names the window; Windows checks
        // the handle, and drops an event on one that has been destroyed.
        unsafe {
            NotifyWinEvent(
                SYNC_MARKER_EVENT,
                verbatim_win32::window::hwnd(self.hwnd),
                high.cast_signed(),
                low.cast_signed(),
            );
        }
    }
}

/// The clock `WinEvent`s are stamped with ([`WinEvent::time`]): milliseconds
/// since the system started, `GetTickCount`, which advances in ticks of
/// about 15.6 milliseconds and wraps after 49.7 days.
#[must_use]
pub fn event_clock() -> u32 {
    // SAFETY: GetTickCount has no preconditions.
    unsafe { GetTickCount() }
}

thread_local! {
    /// This thread's hook set, `None` while the thread has none: the one
    /// record of its hooks and of what they deliver to, which the hook
    /// procedure reads, as Windows gives it no context of its own.
    static HOOKS: RefCell<Option<HookSet>> = const { RefCell::new(None) };
}

/// A thread's live hooks ([`HOOKS`]): what they deliver to, the kinds they
/// were installed for, and each hook. Dropping it removes every hook.
struct HookSet {
    /// Called with each wanted event, cloned out of the set before it is
    /// called, so it may narrow the set ([`suspend_kinds`]).
    callback: SharedCallback,
    /// The kinds the set was installed for.
    kinds: Vec<WinEventKind>,
    /// The process the raw events' hooks are scoped to, 0 for every
    /// process, as `SetWinEventHook` takes it.
    target_pid: u32,
    /// Each raw event hooked now, with its hook.
    hooked: Vec<(u32, HWINEVENTHOOK)>,
    /// The hook for this process's sync markers, when the set hears them;
    /// never narrowed by [`suspend_kinds`].
    #[cfg(feature = "sync-marker")]
    marker: Option<Markers>,
    /// The hook of the desktop window's name change, scoped to csrss's
    /// process, when the set asked for [`WinEventKind::DesktopName`]; never
    /// narrowed by [`suspend_kinds`]. The events it delivers are told
    /// apart by it.
    desktop_name: Option<HWINEVENTHOOK>,
}

/// A hook set's sync markers: their hook, the window they are raised on,
/// and what each marker's ticket is handed to.
#[cfg(feature = "sync-marker")]
struct Markers {
    hook: HWINEVENTHOOK,
    window: HWND,
    on_marker: Rc<dyn Fn(u64)>,
}

impl Drop for HookSet {
    fn drop(&mut self) {
        for &(_, hook) in &self.hooked {
            unhook_event(hook);
        }
        #[cfg(feature = "sync-marker")]
        if let Some(markers) = &self.marker {
            unhook_event(markers.hook);
            destroy_marker_window(markers.window);
        }
        if let Some(hook) = self.desktop_name {
            unhook_event(hook);
        }
    }
}

/// The process that owns the desktop window, csrss.exe's in the session,
/// which raises its name change: `GetWindowThreadProcessId` of
/// `GetDesktopWindow()`, local calls.
fn desktop_window_process() -> Option<u32> {
    let mut pid = 0u32;
    // SAFETY: `GetDesktopWindow` has no preconditions.
    let desktop = unsafe { GetDesktopWindow() };
    // SAFETY: tolerates any handle; `pid` is a local out-parameter.
    unsafe { GetWindowThreadProcessId(desktop, Some(&raw mut pid)) };
    (pid != 0).then_some(pid)
}

/// Hooks this process's sync markers on the calling thread, and makes the
/// message-only window they are raised on: a marker raised with no window
/// is never delivered.
#[cfg(feature = "sync-marker")]
fn hook_sync_markers() -> Result<(HWINEVENTHOOK, HWND), String> {
    // SAFETY: a message-only window of a system class, with no parameter
    // that points anywhere; it belongs to the calling thread.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!(""),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
    }
    .map_err(|error| format!("the sync marker window could not be made: {error}"))?;
    // SAFETY: GetCurrentProcessId is always sound.
    let pid = unsafe { GetCurrentProcessId() };
    match hook_event(SYNC_MARKER_EVENT, pid) {
        Ok(hook) => Ok((hook, window)),
        Err(error) => {
            destroy_marker_window(window);
            Err(error)
        }
    }
}

/// Destroys the sync markers' window, which [`hook_sync_markers`] made on
/// the calling thread.
#[cfg(feature = "sync-marker")]
fn destroy_marker_window(window: HWND) {
    // SAFETY: the window was made on this thread and is destroyed once.
    unsafe {
        let _ = DestroyWindow(window);
    }
}

/// Hooks raw event `event` out of context, scoped to `target_pid`, on the
/// calling thread, delivering to [`win_event_proc`].
fn hook_event(event: u32, target_pid: u32) -> Result<HWINEVENTHOOK, String> {
    // SAFETY: a null module and out-of-context flag are the documented
    // combination for a hook with a same-process proc; `win_event_proc`
    // has the required signature.
    let hook = unsafe {
        SetWinEventHook(
            event,
            event,
            None,
            Some(win_event_proc),
            target_pid,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    if hook.0.is_null() {
        return Err(format!("SetWinEventHook failed for event {event}"));
    }
    Ok(hook)
}

/// Removes `hook`, which [`hook_event`] made.
fn unhook_event(hook: HWINEVENTHOOK) {
    // SAFETY: the handle came from a successful SetWinEventHook and is
    // removed once.
    unsafe {
        let _ = UnhookWinEvent(hook);
    }
}

/// A set of live out-of-context `WinEvent` hooks on the thread that
/// installed it. Dropping it removes the thread's hook set ([`HOOKS`]):
/// its hooks, and what they deliver to.
pub struct WinEventHook {
    /// The hooks are the installing thread's ([`HOOKS`]), so the set
    /// stays on that thread.
    _thread_bound: std::marker::PhantomData<*const ()>,
}

impl WinEventHook {
    /// Installs hooks for every event whose kind appears in `kinds`, scoped to
    /// `target_pid` (zero for a desktop-global hook), on the current thread,
    /// delivering to `callback`. Call this on the thread that runs the message
    /// loop. The console host's outpost passes [`CONSOLE_SUBSCRIPTIONS`]
    /// with the console host's process id; the focus listener passes
    /// [`LISTENER_SUBSCRIPTIONS`] with `target_pid` zero.
    /// One set of hooks at a time per thread: the thread's callback is
    /// shared by every hook on it. While the set lives, [`suspend_kinds`]
    /// unhooks some of its kinds and hooks them again.
    ///
    /// # Errors
    ///
    /// Returns an error string if this thread already has a set of hooks, or
    /// if any hook fails to install; any hooks already installed by this
    /// call are removed before returning.
    pub fn install(
        target_pid: u32,
        kinds: &[WinEventKind],
        callback: WinEventCallback,
    ) -> Result<Self, String> {
        Self::keep(|| HookSet::install(target_pid, kinds, Rc::from(callback)))
    }

    /// Makes this thread's hook set with `make`, unless the thread has one,
    /// and keeps it as the thread's ([`HOOKS`]) only once it is whole, so
    /// no part of it is ever added to a set already kept.
    fn keep(make: impl FnOnce() -> Result<HookSet, String>) -> Result<Self, String> {
        if HOOKS.with(|slot| slot.borrow().is_some()) {
            return Err("this thread already has a set of WinEvent hooks".to_owned());
        }
        let set = make()?;
        HOOKS.with(|slot| *slot.borrow_mut() = Some(set));
        Ok(Self {
            _thread_bound: std::marker::PhantomData,
        })
    }

    /// Installs the hooks as [`WinEventHook::install`] does, and with them
    /// a hook for this process's sync markers, which hands each marker's
    /// ticket to `on_marker` on this thread rather than to `callback`.
    /// Returns the set and what raises its markers. The marker hook is part
    /// of the one set: [`suspend_kinds`] leaves it alone, and dropping the
    /// set removes it.
    ///
    /// # Errors
    ///
    /// As [`WinEventHook::install`], and if the marker hook or the window
    /// the markers are raised on cannot be made, when the set installed is
    /// removed again.
    #[cfg(feature = "sync-marker")]
    pub fn install_with_sync_marker(
        target_pid: u32,
        kinds: &[WinEventKind],
        callback: WinEventCallback,
        on_marker: SyncMarkerCallback,
    ) -> Result<(Self, SyncMarker), String> {
        let mut hwnd = 0;
        let set = Self::keep(|| {
            let mut set = HookSet::install(target_pid, kinds, Rc::from(callback))?;
            // A failure drops `set`, which removes every hook it made.
            let (hook, window) = hook_sync_markers()?;
            hwnd = handle_value(window);
            set.marker = Some(Markers {
                hook,
                window,
                on_marker: Rc::from(on_marker),
            });
            Ok(set)
        })?;
        Ok((set, SyncMarker { hwnd }))
    }
}

impl HookSet {
    /// The hooks of [`WinEventHook::install`], delivering to `callback`;
    /// on a failure, those made are removed again as the set is dropped.
    fn install(
        target_pid: u32,
        kinds: &[WinEventKind],
        callback: SharedCallback,
    ) -> Result<Self, String> {
        let mut set = Self {
            callback,
            kinds: kinds.to_vec(),
            target_pid,
            hooked: Vec::with_capacity(SUBSCRIPTIONS.len()),
            #[cfg(feature = "sync-marker")]
            marker: None,
            desktop_name: None,
        };
        for (event, kind) in SUBSCRIPTIONS {
            if kinds.contains(&kind) {
                set.hooked.push((event, hook_event(event, target_pid)?));
            }
        }
        // The desktop window's name change, scoped to the process that owns
        // the desktop window, kept apart from the set's raw events.
        if kinds.contains(&WinEventKind::DesktopName) {
            let csrss = desktop_window_process()
                .ok_or_else(|| "the desktop window's process could not be read".to_owned())?;
            set.desktop_name = Some(hook_event(EVENT_OBJECT_NAMECHANGE, csrss)?);
        }
        Ok(set)
    }
}

impl Drop for WinEventHook {
    fn drop(&mut self) {
        // Taken out first, so the hooks are removed with no borrow held.
        let set = HOOKS.with(|slot| slot.borrow_mut().take());
        drop(set);
    }
}

/// Narrows the calling thread's set of hooks while it runs: every raw
/// event of the kinds it was installed for is hooked, except one whose
/// installed kinds are all in `suspended`, which is unhooked. An empty
/// `suspended` hooks every kind again. Events raised while their kind is
/// unhooked never reach the thread, and the thread is not woken for them.
/// Each raw event is hooked and unhooked on its own, within the one set,
/// so this is never a second set on the thread; it may be called from the
/// thread's own callback.
///
/// # Errors
///
/// Returns an error string if the thread has no set of hooks, or if a
/// hook fails to install; the hooks changed before the failure stay
/// changed, and a later call makes the rest.
pub fn suspend_kinds(suspended: &[WinEventKind]) -> Result<(), String> {
    // What changes, decided from the set and taken out of it: no borrow
    // of the set is held while Windows is called, so a hook procedure
    // running meanwhile reads the set as it stands.
    let (target_pid, wanted, unhooked) = HOOKS.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(set) = slot.as_mut() else {
            return Err("this thread has no set of WinEvent hooks".to_owned());
        };
        let mut wanted = Vec::new();
        let mut unhooked = Vec::new();
        for (event, _) in SUBSCRIPTIONS {
            let Some(kind) = kind_among(event, &set.kinds) else {
                continue;
            };
            let at = set.hooked.iter().position(|&(id, _)| id == event);
            match (!suspended.contains(&kind), at) {
                (true, None) => wanted.push(event),
                (false, Some(at)) => unhooked.push(set.hooked.swap_remove(at).1),
                _ => {}
            }
        }
        Ok((set.target_pid, wanted, unhooked))
    })?;
    for hook in unhooked {
        unhook_event(hook);
    }
    let mut hooked = Vec::with_capacity(wanted.len());
    let mut failed = None;
    for event in wanted {
        match hook_event(event, target_pid) {
            Ok(hook) => hooked.push((event, hook)),
            Err(error) => {
                failed = Some(error);
                break;
            }
        }
    }
    // The hooks made join the set; with no set left, they are removed.
    let orphaned = HOOKS.with(|slot| match slot.borrow_mut().as_mut() {
        Some(set) => {
            set.hooked.extend(hooked);
            Vec::new()
        }
        None => hooked,
    });
    for (_, hook) in orphaned {
        unhook_event(hook);
    }
    failed.map_or(Ok(()), Err)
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
    use verbatim_model::event_kind::EventKind;
    Some(match event.kind {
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
fn wanted_kind(
    (event, hwnd, id_object, id_child): (u32, isize, i32, i32),
    kinds: &[WinEventKind],
    class_of: impl Fn(isize) -> String,
    read: &mut Option<String>,
) -> Option<WinEventKind> {
    // The system caret's show is a caret event, as NVDA handles it, not a
    // tooltip's show.
    if event == EVENT_OBJECT_SHOW && id_object == OBJID_CARET.0 {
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
        && (id_object == OBJID_CLIENT.0 || id_object == OBJID_WINDOW.0 || id_object > 0)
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
fn shown_in_front(
    (event, hwnd, id_object, id_child): (u32, isize, i32, i32),
    kinds: &[WinEventKind],
    in_front: impl FnOnce() -> isize,
) -> bool {
    event == EVENT_OBJECT_SHOW
        && id_object == OBJID_WINDOW.0
        && id_child == CHILDID_SELF
        && kinds.contains(&WinEventKind::Show)
        && in_front() == hwnd
}

/// The object an event of `kind` on (`id_object`, `id_child`) is delivered
/// on. An event on a window object stands for its client area, as NVDA's
/// event hook treats it, so a window's foreground report and a focus on
/// its client area name one object. A window's destruction keeps the
/// window object, which is how its end is recognized. A console event's
/// ids are coordinates, counts, or flags, never an object, and are kept as
/// they are.
fn object_of(kind: WinEventKind, id_object: i32, id_child: i32) -> i32 {
    if !matches!(
        kind,
        WinEventKind::Destroy | WinEventKind::ConsoleUpdate | WinEventKind::ConsoleCaret
    ) && id_object == OBJID_WINDOW.0
        && id_child == CHILDID_SELF
    {
        OBJID_CLIENT.0
    } else {
        id_object
    }
}

/// Maps a raw event id to its [`WinEventKind`] when that kind is among
/// `kinds`.
fn kind_among(event: u32, kinds: &[WinEventKind]) -> Option<WinEventKind> {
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
fn is_wanted(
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
        return id_object == OBJID_CARET.0;
    }
    if id_object <= OBJID_ALERT.0 {
        return false;
    }
    if kind == WinEventKind::Focus
        && (id_object == OBJID_MENU.0 || id_object == OBJID_SYSMENU.0)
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
            (id_object == OBJID_CLIENT.0 || id_object == OBJID_WINDOW.0 || id_object > 0)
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

unsafe extern "system" fn win_event_proc(
    hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    thread: u32,
    time: u32,
) {
    #[cfg(feature = "sync-marker")]
    if event == SYNC_MARKER_EVENT {
        let ticket =
            (u64::from(id_object.cast_unsigned()) << 32) | u64::from(id_child.cast_unsigned());
        // The hook hears every marker of the process; only those raised on
        // this set's own window are its own.
        let on_marker = HOOKS.with(|slot| {
            slot.borrow()
                .as_ref()
                .and_then(|set| set.marker.as_ref())
                .filter(|markers| markers.window == hwnd)
                .map(|markers| Rc::clone(&markers.on_marker))
        });
        if let Some(on_marker) = on_marker {
            on_marker(ticket);
        }
        return;
    }
    // The WinEvent as it arrived, raw, with the hook that heard it
    // (`docs/design/recording.md`, section 3.2); its line's time is its
    // arrival. The filter's reads of Windows below are `call` lines.
    let recorder = verbatim_recording::recorder::get();
    recorder.callback("win_event", || {
        use verbatim_recording::raw::Raw;
        vec![
            Raw::handle(hook.0.addr().cast_signed()),
            Raw::Uint(u64::from(event)),
            Raw::handle(handle_value(hwnd)),
            Raw::Int(i64::from(id_object)),
            Raw::Int(i64::from(id_child)),
            Raw::Uint(u64::from(thread)),
            Raw::Uint(u64::from(time)),
        ]
    });
    // `time` is on the event clock.
    let raised_ms_ago = event_clock().wrapping_sub(time);
    // The window's class, when a filter read it.
    let mut class: Option<String> = None;
    // What the event is, and what it goes to, read from the set and taken
    // out of it before the callback runs.
    let Some((wanted, callback)) = HOOKS.with(|slot| {
        let slot = slot.borrow();
        let set = slot.as_ref()?;
        // The csrss-scoped hook's name changes are the desktop window's
        // alone.
        let wanted = if set.desktop_name == Some(hook) {
            let desktop = recorder.call(
                "desktop window",
                Vec::new,
                // SAFETY: `GetDesktopWindow` has no preconditions.
                || unsafe { GetDesktopWindow() },
                |desktop| verbatim_recording::raw::Raw::handle(handle_value(*desktop)),
            );
            (hwnd == desktop).then_some(WinEventKind::DesktopName)
        } else {
            let ids = (event, handle_value(hwnd), id_object, id_child);
            let in_front = || {
                recorder.call(
                    "foreground window",
                    Vec::new,
                    // SAFETY: `GetForegroundWindow` has no preconditions.
                    || handle_value(unsafe { GetForegroundWindow() }),
                    |window| verbatim_recording::raw::Raw::handle(*window),
                )
            };
            if shown_in_front(ids, &set.kinds, in_front) {
                Some(WinEventKind::Show)
            } else {
                wanted_kind(
                    ids,
                    &set.kinds,
                    |window| {
                        recorder.call(
                            "window class",
                            || vec![verbatim_recording::raw::Raw::handle(window)],
                            || crate::window::window_class_name(window),
                            |name| {
                                verbatim_recording::raw::Raw::Str(
                                    verbatim_recording::utf16::Utf16::from(name.as_str()),
                                )
                            },
                        )
                    },
                    &mut class,
                )
            }
        };
        Some((wanted, Rc::clone(&set.callback)))
    }) else {
        return;
    };
    if let Some(kind) = wanted {
        let id_object = object_of(kind, id_object, id_child);
        // Every wanted event's arrival with how long ago it was raised, so
        // a delay before it reached this process shows whatever becomes of
        // it, and its raw event id, which tells apart the events one kind
        // stands for, such as the four console updates.
        tracing::debug!(
            ?kind,
            event = format_args!("{event:#06x}"),
            hwnd = handle_value(hwnd),
            id_object,
            id_child,
            raised_ms_ago,
            "WinEvent received"
        );
        let delivered = WinEvent {
            kind,
            event,
            hwnd: handle_value(hwnd),
            id_object,
            id_child,
            thread,
            time,
            raised_ms_ago,
        };
        callback(delivered, class.as_deref());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// A hook set installed with sync markers holds its marker hook from
    /// the moment it is kept, and dropping it removes the hook and
    /// destroys the markers' window, leaving the thread with no set.
    #[cfg(feature = "sync-marker")]
    #[test]
    fn a_sync_marker_set_holds_its_marker_and_drops_it_with_the_set() {
        std::thread::spawn(|| {
            let (set, marker) = WinEventHook::install_with_sync_marker(
                // SAFETY: GetCurrentProcessId is always sound.
                unsafe { GetCurrentProcessId() },
                &[],
                Box::new(|_, _| {}),
                Box::new(|_| {}),
            )
            .expect("a hook set with sync markers");
            let kept = HOOKS.with(|slot| {
                slot.borrow()
                    .as_ref()
                    .and_then(|set| set.marker.as_ref())
                    .map(|markers| markers.window.0 as isize)
            });
            assert_eq!(kept, Some(marker.hwnd), "the set holds its marker");
            assert!(crate::window::window_exists(marker.hwnd));
            drop(set);
            assert!(HOOKS.with(|slot| slot.borrow().is_none()));
            assert!(
                !crate::window::window_exists(marker.hwnd),
                "the markers' window is destroyed with the set"
            );
        })
        .join()
        .expect("the hooking thread");
    }

    /// [`is_wanted`] for window `hwnd`, its class read from Windows.
    fn wanted(kind: WinEventKind, hwnd: HWND, id_object: i32, id_child: i32) -> bool {
        let hwnd = hwnd.0 as isize;
        let mut class = || crate::window::window_class_name(hwnd);
        is_wanted(kind, id_object, id_child, &mut class)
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
            (EVENT_SYSTEM_FOREGROUND, 42, OBJID_WINDOW.0, CHILDID_SELF),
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
                OBJID_CLIENT.0,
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
        let any = HWND::default();
        assert_eq!(
            kind_among(EVENT_OBJECT_LOCATIONCHANGE, LISTENER_SUBSCRIPTIONS),
            Some(WinEventKind::Caret)
        );
        assert!(wanted(
            WinEventKind::Caret,
            any,
            OBJID_CARET.0,
            CHILDID_SELF
        ));
        assert!(!wanted(
            WinEventKind::Caret,
            any,
            OBJID_WINDOW.0,
            CHILDID_SELF
        ));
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
                OBJID_CARET.0,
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
                front
            })
        };
        assert!(shown(OBJID_WINDOW.0, LISTENER_SUBSCRIPTIONS, 42));
        assert!(!shown(OBJID_WINDOW.0, LISTENER_SUBSCRIPTIONS, 7));
        assert!(!shown(OBJID_CLIENT.0, LISTENER_SUBSCRIPTIONS, 42));
        assert!(!shown(OBJID_WINDOW.0, CONSOLE_SUBSCRIPTIONS, 42));
        let delivered = object_of(WinEventKind::Show, OBJID_WINDOW.0, CHILDID_SELF);
        assert_eq!(delivered, OBJID_CLIENT.0);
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
        let client = OBJID_CLIENT.0;
        assert_eq!(
            kind(LISTENER_SUBSCRIPTIONS, TOOLTIP_CLASS, client),
            Some(WinEventKind::Show)
        );
        assert_eq!(
            kind(&[WinEventKind::Show], TOOLTIP_CLASS, client),
            Some(WinEventKind::Show)
        );
        for class in OTHER_SHOW_CLASSES {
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
            id_object: OBJID_CLIENT.0,
            id_child: CHILDID_SELF,
            thread: 7,
            time: 0,
            raised_ms_ago: 0,
        }
    }

    /// Each raw event the listener hooks is told as its own kind: the
    /// kinds one normalized kind stands for are told apart by the raw id.
    #[test]
    fn each_hooked_event_is_told_as_its_own_kind() {
        use verbatim_model::event_kind::EventKind;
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
                WinEventKind::ShellForeground,
                EVENT_SYSTEM_FOREGROUND,
                EventKind::ShellForeground,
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

    /// The console's five, the text selection change and the csrss-scoped
    /// name change are told as nothing.
    #[test]
    fn the_consoles_events_and_the_desktops_name_hook_are_told_as_nothing() {
        let told = |kind, event| tell_kind(&delivered(kind, event));
        for (kind, event) in [
            (WinEventKind::ConsoleUpdate, EVENT_CONSOLE_UPDATE_REGION),
            (WinEventKind::ConsoleCaret, EVENT_CONSOLE_CARET),
            (WinEventKind::DesktopName, EVENT_OBJECT_NAMECHANGE),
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
                (event, 42, OBJID_CLIENT.0, CHILDID_SELF),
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
                (EVENT_SYSTEM_MENUSTART, 42, OBJID_CLIENT.0, CHILDID_SELF),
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
                (EVENT_SYSTEM_FOREGROUND, 42, OBJID_WINDOW.0, CHILDID_SELF),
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
        // A window that is no tooltip: the null handle, whose class reads
        // as empty.
        assert!(!wanted(
            WinEventKind::Show,
            HWND::default(),
            OBJID_CLIENT.0,
            CHILDID_SELF
        ));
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
                OBJID_ALERT.0,
                &reads
            ),
            [WinEventKind::ConsoleUpdate]
        );
    }

    #[test]
    fn events_nvda_ignores_are_filtered_out() {
        let any = HWND::default();
        assert!(!wanted(WinEventKind::NameChange, any, OBJID_ALERT.0, 0));
        assert!(!wanted(
            WinEventKind::Focus,
            any,
            OBJID_MENU.0,
            CHILDID_SELF
        ));
        assert!(!wanted(
            WinEventKind::Focus,
            any,
            OBJID_SYSMENU.0,
            CHILDID_SELF
        ));
        assert!(
            wanted(WinEventKind::Focus, any, OBJID_MENU.0, 3),
            "a menu item"
        );
        assert!(wanted(
            WinEventKind::Focus,
            any,
            OBJID_CLIENT.0,
            CHILDID_SELF
        ));
    }
}
