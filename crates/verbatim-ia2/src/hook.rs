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
use verbatim_model::WindowHandle;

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
    GetDesktopWindow, GetForegroundWindow, GetWindowThreadProcessId, WINEVENT_OUTOFCONTEXT,
};
#[cfg(feature = "sync-marker")]
use windows::core::w;

pub use verbatim_reader_rules_rewrite::win_event::{
    CONSOLE_SUBSCRIPTIONS, LISTENER_SUBSCRIPTIONS, WinEvent, WinEventKind,
    is_shell_foreground_class,
};
use verbatim_reader_rules_rewrite::win_event::{
    FilterReads, Kept, RawWinEvent, SUBSCRIPTIONS, filter, kind_among,
};

/// The kind the old listener's tell of `event` names to the old Core, in
/// the old product's event-kind table, from its kind: `None`
/// for the kinds the listener tells nothing of, the console host's five,
/// which its outpost keeps, a text selection change, and the desktop
/// window's name change hooked for today's news of the desktop, which the
/// desktop-wide name change tells.
#[must_use]
pub fn tell_kind(event: &WinEvent) -> Option<verbatim_model_old::event_kind::EventKind> {
    told(event.kind)
}

/// The kind a tell names of an event of `kind`, the filter's: none for a
/// kind told nothing of.
#[must_use]
const fn told(kind: WinEventKind) -> Option<verbatim_model_old::event_kind::EventKind> {
    use verbatim_model_old::event_kind::EventKind;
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

/// The filter's reads of Windows, each one local call. The readers' hook
/// is `sink_hook`'s, whose filter reads through the recorded API; this one
/// serves the old listener and outposts and the tests' hooks, which are not
/// recorded.
struct Reads;

impl FilterReads for Reads {
    fn desktop(&mut self) -> Option<WindowHandle> {
        // SAFETY: `GetDesktopWindow` has no preconditions.
        WindowHandle::new(handle_value(unsafe { GetDesktopWindow() }))
    }

    fn foreground(&mut self) -> Option<WindowHandle> {
        // SAFETY: `GetForegroundWindow` has no preconditions.
        WindowHandle::new(handle_value(unsafe { GetForegroundWindow() }))
    }

    fn class(&mut self, window: WindowHandle) -> String {
        crate::window::window_class_name(isize::from(window))
    }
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
            set.desktop_name = Some(hook_event(
                verbatim_reader_rules_rewrite::win_event::EVENT_OBJECT_NAMECHANGE,
                csrss,
            )?);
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
    // `time` is on the event clock.
    let raised_ms_ago = event_clock().wrapping_sub(time);
    // What the event is, and what it goes to, read from the set and taken
    // out of it before the callback runs.
    let Some((kept, callback)) = HOOKS.with(|slot| {
        let slot = slot.borrow();
        let set = slot.as_ref()?;
        let raw = RawWinEvent {
            event,
            hwnd: handle_value(hwnd),
            id_object,
            id_child,
        };
        // Which hook heard it is the hook set's state.
        let desktop_name = set.desktop_name == Some(hook);
        let kept = filter(raw, &set.kinds, desktop_name, &mut Reads);
        Some((kept, Rc::clone(&set.callback)))
    }) else {
        return;
    };
    if let Some(Kept {
        kind,
        id_object,
        class,
    }) = kept
    {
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
    use crate::com::CHILDID_SELF;
    use verbatim_model::objects::objid;
    use verbatim_reader_rules_rewrite::win_event as neutral;
    use windows::Win32::UI::WindowsAndMessaging::{
        EVENT_CONSOLE_CARET, EVENT_CONSOLE_LAYOUT, EVENT_CONSOLE_UPDATE_REGION,
        EVENT_CONSOLE_UPDATE_SCROLL, EVENT_CONSOLE_UPDATE_SIMPLE, EVENT_OBJECT_DESCRIPTIONCHANGE,
        EVENT_OBJECT_DESTROY, EVENT_OBJECT_FOCUS, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE,
        EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_SELECTION, EVENT_OBJECT_SELECTIONADD,
        EVENT_OBJECT_SELECTIONREMOVE, EVENT_OBJECT_SELECTIONWITHIN, EVENT_OBJECT_SHOW,
        EVENT_OBJECT_STATECHANGE, EVENT_OBJECT_TEXTSELECTIONCHANGED, EVENT_OBJECT_VALUECHANGE,
        EVENT_SYSTEM_ALERT, EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_FOREGROUND,
        EVENT_SYSTEM_MENUEND, EVENT_SYSTEM_MENUPOPUPEND, EVENT_SYSTEM_MENUPOPUPSTART,
        EVENT_SYSTEM_MENUSTART, EVENT_SYSTEM_SWITCHEND, OBJID_ALERT, OBJID_CARET, OBJID_CLIENT,
        OBJID_CURSOR, OBJID_MENU, OBJID_SYSMENU, OBJID_WINDOW,
    };

    /// The neutral filter's numbers are Windows' own.
    #[test]
    fn the_neutral_filters_ids_are_windows_own() {
        assert_eq!(neutral::CHILDID_SELF, CHILDID_SELF);
        for (neutral, windows) in [
            (objid::WINDOW, OBJID_WINDOW.0),
            (objid::SYSMENU, OBJID_SYSMENU.0),
            (objid::MENU, OBJID_MENU.0),
            (objid::CLIENT, OBJID_CLIENT.0),
            (objid::CARET, OBJID_CARET.0),
            (objid::CURSOR, OBJID_CURSOR.0),
            (objid::ALERT, OBJID_ALERT.0),
        ] {
            assert_eq!(neutral, windows);
        }
        for (neutral, windows) in [
            (neutral::EVENT_SYSTEM_ALERT, EVENT_SYSTEM_ALERT),
            (neutral::EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (neutral::EVENT_SYSTEM_MENUSTART, EVENT_SYSTEM_MENUSTART),
            (neutral::EVENT_SYSTEM_MENUEND, EVENT_SYSTEM_MENUEND),
            (
                neutral::EVENT_SYSTEM_MENUPOPUPSTART,
                EVENT_SYSTEM_MENUPOPUPSTART,
            ),
            (
                neutral::EVENT_SYSTEM_MENUPOPUPEND,
                EVENT_SYSTEM_MENUPOPUPEND,
            ),
            (neutral::EVENT_SYSTEM_SWITCHEND, EVENT_SYSTEM_SWITCHEND),
            (
                neutral::EVENT_SYSTEM_DESKTOPSWITCH,
                EVENT_SYSTEM_DESKTOPSWITCH,
            ),
            (neutral::EVENT_CONSOLE_CARET, EVENT_CONSOLE_CARET),
            (
                neutral::EVENT_CONSOLE_UPDATE_REGION,
                EVENT_CONSOLE_UPDATE_REGION,
            ),
            (
                neutral::EVENT_CONSOLE_UPDATE_SIMPLE,
                EVENT_CONSOLE_UPDATE_SIMPLE,
            ),
            (
                neutral::EVENT_CONSOLE_UPDATE_SCROLL,
                EVENT_CONSOLE_UPDATE_SCROLL,
            ),
            (neutral::EVENT_CONSOLE_LAYOUT, EVENT_CONSOLE_LAYOUT),
            (neutral::EVENT_OBJECT_DESTROY, EVENT_OBJECT_DESTROY),
            (neutral::EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW),
            (neutral::EVENT_OBJECT_HIDE, EVENT_OBJECT_HIDE),
            (neutral::EVENT_OBJECT_FOCUS, EVENT_OBJECT_FOCUS),
            (neutral::EVENT_OBJECT_SELECTION, EVENT_OBJECT_SELECTION),
            (
                neutral::EVENT_OBJECT_SELECTIONADD,
                EVENT_OBJECT_SELECTIONADD,
            ),
            (
                neutral::EVENT_OBJECT_SELECTIONREMOVE,
                EVENT_OBJECT_SELECTIONREMOVE,
            ),
            (
                neutral::EVENT_OBJECT_SELECTIONWITHIN,
                EVENT_OBJECT_SELECTIONWITHIN,
            ),
            (neutral::EVENT_OBJECT_STATECHANGE, EVENT_OBJECT_STATECHANGE),
            (
                neutral::EVENT_OBJECT_LOCATIONCHANGE,
                EVENT_OBJECT_LOCATIONCHANGE,
            ),
            (neutral::EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
            (
                neutral::EVENT_OBJECT_DESCRIPTIONCHANGE,
                EVENT_OBJECT_DESCRIPTIONCHANGE,
            ),
            (neutral::EVENT_OBJECT_VALUECHANGE, EVENT_OBJECT_VALUECHANGE),
            (
                neutral::EVENT_OBJECT_TEXTSELECTIONCHANGED,
                EVENT_OBJECT_TEXTSELECTIONCHANGED,
            ),
        ] {
            assert_eq!(neutral, windows);
        }
    }

    /// A hook set installed with sync markers holds its marker hook from
    /// the moment it is kept, and dropping it removes the hook and
    /// destroys the markers' window, leaving the thread with no set.
    #[cfg(feature = "sync-marker")]
    #[test]
    fn a_sync_marker_set_holds_its_marker_and_drops_it_with_the_set() {
        use super::*;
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
}
