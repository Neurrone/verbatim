//! Window queries made with local calls only: none of them sends the
//! window a message or calls into another process, so they are safe on any
//! thread and cannot block on a hung application, and they are not counted
//! (`books/dev/src/reference/performance.md`, "What counts as a call"). Window handles are
//! `isize`, and every function tolerates any handle value, failing on one
//! that names no window. A function that may find no window or thread
//! answers `None`; only [`window_class_name`], which the old crates alone
//! read, answers an empty string for no window. The outposts, the focus listener,
//! the MSAA client and Core's supervisor all read windows through them.

use std::ffi::c_void;
use std::sync::{Arc, OnceLock};

use windows::Win32::Foundation::{
    CloseHandle, GetLastError, HWND, LPARAM, RECT, SetLastError, WIN32_ERROR,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::Controls::{COMBOBOXINFO, GetComboBoxInfo};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{
    ES_MULTILINE, EnumWindows, GA_PARENT, GA_ROOT, GA_ROOTOWNER, GET_ANCESTOR_FLAGS,
    GET_WINDOW_CMD, GUITHREADINFO, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW,
    GetDesktopWindow, GetForegroundWindow, GetGUIThreadInfo, GetPropW, GetTopWindow, GetWindow,
    GetWindowLongPtrW, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId,
    InternalGetWindowText, IsChild, IsHungAppWindow, IsWindow, IsWindowVisible, WS_EX_TOPMOST,
};
use windows::core::{BOOL, HSTRING, s, w};

use verbatim_model::HIDDEN_FRAME_WINDOW_PROP;
use verbatim_reader_rules::class::WindowClasses;

use crate::provider::{served_by, serving};
use crate::window_facts::{Owner, SystemReads};
use verbatim_model::ThreadId;
use verbatim_protocol::peer::window::Same;

/// The `HWND` for a handle value, the form this crate's callers pass
/// windows in.
#[must_use]
pub fn hwnd(handle: isize) -> HWND {
    HWND(std::ptr::with_exposed_provenance_mut::<c_void>(
        handle.cast_unsigned(),
    ))
}

/// The handle value of `window`, the form this crate's callers pass
/// windows in.
#[must_use]
pub fn handle_value(window: HWND) -> isize {
    window.0.expose_provenance().cast_signed()
}

/// Whether `handle` is a window that exists.
#[must_use]
pub fn window_exists(handle: isize) -> bool {
    // SAFETY: IsWindow tolerates any handle.
    unsafe { IsWindow(Some(hwnd(handle))) }.as_bool()
}

/// `handle`'s window text, read with `InternalGetWindowText`, which never
/// sends the window a message. `None` when the window has no text.
#[must_use]
pub fn window_text(handle: isize) -> Option<String> {
    let mut buffer = [0u16; 512];
    // SAFETY: the buffer outlives the call, which writes at most its length.
    let length = unsafe { InternalGetWindowText(hwnd(handle), &mut buffer) };
    let length = usize::try_from(length).ok()?;
    let text = String::from_utf16_lossy(buffer.get(..length.min(buffer.len()))?);
    (!text.trim().is_empty()).then_some(text)
}

/// Whether `handle` is a visible window; false for one that names no
/// window.
#[must_use]
pub fn window_is_visible(handle: isize) -> bool {
    // SAFETY: IsWindowVisible tolerates any handle.
    unsafe { IsWindowVisible(hwnd(handle)) }.as_bool()
}

/// Whether `handle` is an enabled window; false for one that names no
/// window.
#[must_use]
pub fn is_enabled(handle: isize) -> bool {
    // SAFETY: IsWindowEnabled tolerates any handle.
    unsafe { IsWindowEnabled(hwnd(handle)) }.as_bool()
}

/// Whether `child` is a window inside `parent` (`IsChild`).
#[must_use]
pub fn is_child(parent: isize, child: isize) -> bool {
    // SAFETY: IsChild tolerates any pair of handles.
    unsafe { IsChild(hwnd(parent), hwnd(child)) }.as_bool()
}

/// The desktop window's handle.
#[must_use]
pub fn desktop_window() -> isize {
    // SAFETY: GetDesktopWindow has no preconditions.
    handle_value(unsafe { GetDesktopWindow() })
}

/// The window's class name, empty when it has none or names no window.
#[must_use]
pub fn window_class_name(handle: isize) -> String {
    // The old pipeline's readers take a miss as an empty class.
    class_name(handle).unwrap_or_default()
}

/// The window's class name; `None` when `GetClassNameW` gives none, as it
/// does for a handle that names no window. Every class has a name, so an
/// empty answer is that miss.
#[must_use]
pub fn class_name(handle: isize) -> Option<String> {
    let mut buffer = [0u16; 256];
    // SAFETY: GetClassNameW writes at most the local buffer's length and
    // returns the count written, zero for an invalid handle.
    let len = unsafe { GetClassNameW(hwnd(handle), &mut buffer) };
    let len = usize::try_from(len).ok().filter(|len| *len != 0)?;
    buffer.get(..len).map(String::from_utf16_lossy)
}

/// The window of the drop-down list of combo box `handle`, by
/// `GetComboBoxInfo`, which sends the combo box a message: a call into its
/// application. `None` when the call fails or names no list.
#[must_use]
pub fn combo_box_list(handle: isize) -> Option<isize> {
    let mut info = COMBOBOXINFO {
        cbSize: u32::try_from(std::mem::size_of::<COMBOBOXINFO>()).ok()?,
        ..COMBOBOXINFO::default()
    };
    // SAFETY: GetComboBoxInfo writes only the local structure, whose size
    // it is given, and fails for a window that is no combo box.
    unsafe { GetComboBoxInfo(hwnd(handle), &raw mut info) }.ok()?;
    let list = handle_value(info.hwndList);
    (list != 0).then_some(list)
}

/// `handle`'s classes as the class verdict judges them: its own, normalized
/// as NVDA normalizes it, and its root ancestor's. An invalid handle has
/// no root, whose class reads as empty, as an invalid handle's own does.
#[must_use]
pub fn window_classes(handle: isize) -> WindowClasses {
    let root = top_level_of(handle).map_or_else(String::new, window_class_name);
    WindowClasses::new(&window_class_name(handle), &root)
}

/// The thread that owns `handle`, `None` for no window. Batch limits are
/// counted per application UI thread, as NVDA counts them.
#[must_use]
pub fn window_thread(handle: isize) -> Option<ThreadId> {
    if handle == 0 {
        return None;
    }
    // SAFETY: GetWindowThreadProcessId tolerates any handle, returning 0 for
    // an invalid one.
    ThreadId::new(unsafe { GetWindowThreadProcessId(hwnd(handle), None) })
}

/// Whether the window is a standard or rich edit control made multi-line
/// (`ES_MULTILINE`), which NVDA's edit control class reports as the
/// multi-line state. Any class with "edit" in its name counts, so the
/// Windows Forms and rich edit classes do too.
#[must_use]
pub fn is_multiline_edit(handle: isize) -> bool {
    if !window_class_name(handle)
        .to_ascii_lowercase()
        .contains("edit")
    {
        return false;
    }
    // An `i32` style bit always fits a pointer-sized style.
    isize::try_from(ES_MULTILINE).is_ok_and(|multiline| style(handle) & multiline != 0)
}

/// The window's style (`GWL_STYLE`), zero for one that names no window.
#[must_use]
pub fn style(handle: isize) -> isize {
    // SAFETY: a local read of the window's style; any handle is tolerated.
    unsafe { GetWindowLongPtrW(hwnd(handle), GWL_STYLE) }
}

/// The window's rectangle in screen coordinates (`GetWindowRect`), `None`
/// for one that names no window.
#[must_use]
pub fn rect(handle: isize) -> Option<RECT> {
    let mut rect = RECT::default();
    // SAFETY: a local out-parameter; any handle is tolerated, failing.
    unsafe { GetWindowRect(hwnd(handle), &raw mut rect) }.ok()?;
    Some(rect)
}

/// The window's parent (`GetAncestor` with `GA_PARENT`), `None` for none.
#[must_use]
pub fn parent(handle: isize) -> Option<isize> {
    ancestor(handle, GA_PARENT)
}

/// The window's first child window in z-order (`GetTopWindow`), `None`
/// for none.
#[must_use]
pub fn top_child(handle: isize) -> Option<isize> {
    // SAFETY: GetTopWindow tolerates any handle.
    unsafe { GetTopWindow(Some(hwnd(handle))) }
        .ok()
        .map(handle_value)
        .filter(|&window| window != 0)
}

/// The window related to `handle` by `command` (`GetWindow`), `None` for
/// none.
#[must_use]
pub fn related(handle: isize, command: GET_WINDOW_CMD) -> Option<isize> {
    // SAFETY: GetWindow tolerates any handle, failing at an edge.
    unsafe { GetWindow(hwnd(handle), command) }
        .ok()
        .map(handle_value)
        .filter(|&window| window != 0)
}

/// `handle`'s ancestor by `flags` (`GetAncestor`), 0 for none.
fn ancestor(handle: isize, flags: GET_ANCESTOR_FLAGS) -> Option<isize> {
    // SAFETY: GetAncestor tolerates any handle, returning null for an
    // invalid one.
    let above = unsafe { GetAncestor(hwnd(handle), flags) };
    (!above.0.is_null()).then(|| handle_value(above))
}

/// `GetAncestor` of `handle` by `which`, raw: 0 for none.
#[must_use]
pub fn ancestor_raw(
    handle: isize,
    which: verbatim_reader_rules_rewrite::platform::Ancestor,
) -> isize {
    use verbatim_reader_rules_rewrite::platform::Ancestor;
    let flags = match which {
        Ancestor::Parent => GA_PARENT,
        Ancestor::Root => GA_ROOT,
        Ancestor::RootOwner => GA_ROOTOWNER,
    };
    ancestor(handle, flags).unwrap_or(0)
}

/// `GetAncestor` of `handle` with the raw `GA_` flag `flags`: 0 for none,
/// as Windows answers an unknown flag too.
#[must_use]
pub fn ancestor_by_flag(handle: isize, flags: u32) -> isize {
    ancestor(handle, GET_ANCESTOR_FLAGS(flags)).unwrap_or(0)
}

/// `GetWindowThreadProcessId` of `handle`, raw: its thread and process,
/// zeros for no window.
#[must_use]
pub fn owner_raw(handle: isize) -> (u32, u32) {
    let owner = window_owner(handle);
    (owner.thread(), owner.process())
}

/// The `HRESULT` of this thread's last error.
fn last_error() -> i32 {
    // SAFETY: reads this thread's last error; no arguments.
    unsafe { GetLastError() }.to_hresult().0
}

/// Clears this thread's last error, so that one read after a call is the
/// call's own.
fn clear_last_error() {
    // SAFETY: sets this thread's last error; no other effect.
    unsafe { SetLastError(WIN32_ERROR(0)) };
}

/// `GetClassNameW` of `handle`, or its failure: the last error's
/// `HRESULT`, 0 when it set none. Every class has a name, so an empty
/// answer is the failure.
///
/// # Errors
///
/// The failure, as said.
pub fn class_name_read(handle: isize) -> Result<String, i32> {
    let mut buffer = [0u16; 256];
    clear_last_error();
    // SAFETY: GetClassNameW writes at most the local buffer's length and
    // returns the count written, zero on failure.
    let len = unsafe { GetClassNameW(hwnd(handle), &mut buffer) };
    match usize::try_from(len).ok().and_then(|len| buffer.get(..len)) {
        Some(class) if !class.is_empty() => Ok(String::from_utf16_lossy(class)),
        Some(_) | None => Err(last_error()),
    }
}

/// `GetWindowLongW(GWL_EXSTYLE)` of `handle`, or its failure: a 0 with
/// the last error set, as its `HRESULT`.
///
/// # Errors
///
/// The failure, as said.
pub fn ex_style_read(handle: isize) -> Result<u32, i32> {
    clear_last_error();
    // SAFETY: GetWindowLongW reads a window's style word; an invalid
    // handle fails it, setting the last error.
    let style = unsafe { GetWindowLongW(hwnd(handle), GWL_EXSTYLE) }.cast_unsigned();
    match (style, last_error()) {
        (0, error) if error != 0 => Err(error),
        _ => Ok(style),
    }
}

/// `GetWindowLongPtrW(GWL_STYLE)` of `handle`, or its failure: a 0 with
/// the last error set, as its `HRESULT`.
///
/// # Errors
///
/// The failure, as said.
pub fn style_read(handle: isize) -> Result<isize, i32> {
    clear_last_error();
    // SAFETY: a local read of the window's style; an invalid handle fails
    // it, setting the last error.
    let style = unsafe { GetWindowLongPtrW(hwnd(handle), GWL_STYLE) };
    match (style, last_error()) {
        (0, error) if error != 0 => Err(error),
        _ => Ok(style),
    }
}

/// `InternalGetWindowText` of `handle`, or its failure: no text with the
/// last error set, as its `HRESULT`.
///
/// # Errors
///
/// The failure, as said.
pub fn text_read(handle: isize) -> Result<String, i32> {
    let mut buffer = [0u16; 512];
    clear_last_error();
    // SAFETY: the buffer outlives the call, which writes at most its length.
    let length = unsafe { InternalGetWindowText(hwnd(handle), &mut buffer) };
    // A length the buffer cannot hold is an answer the call never gives,
    // a failure with whatever error it left.
    let written = usize::try_from(length)
        .ok()
        .and_then(|length| buffer.get(..length));
    match (written, last_error()) {
        (Some([]), error) if error != 0 => Err(error),
        (Some(text), _) => Ok(String::from_utf16_lossy(text)),
        (None, error) => Err(error),
    }
}

/// `IsHungAppWindow` of `handle`.
#[must_use]
pub fn hung_app(handle: isize) -> bool {
    // SAFETY: IsHungAppWindow tolerates any handle.
    unsafe { IsHungAppWindow(hwnd(handle)) }.as_bool()
}

/// `GetGUIThreadInfo` of `thread`, 0 being the foreground thread's, raw:
/// its active and focus windows, 0 for none, `None` when the call failed.
#[must_use]
pub fn gui_thread_raw(thread: u32) -> Option<(isize, isize)> {
    let mut info = GUITHREADINFO {
        cbSize: u32::try_from(size_of::<GUITHREADINFO>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: `info` has cbSize set before the call; the call fails safely.
    unsafe { GetGUIThreadInfo(thread, &raw mut info) }.ok()?;
    Some((handle_value(info.hwndActive), handle_value(info.hwndFocus)))
}

/// Whether `handle` is Core's hidden main frame: it carries the marker
/// property (decision D9; see [`verbatim_model::HIDDEN_FRAME_WINDOW_PROP`])
/// and belongs to Core's process. Any process can set the property on its
/// own windows, so the owner is checked too; Core is this outpost's parent,
/// which launched it.
#[must_use]
pub fn window_is_hidden_frame(handle: isize) -> bool {
    let name = HSTRING::from(HIDDEN_FRAME_WINDOW_PROP);
    // SAFETY: GetPropW reads a window property by name; an invalid or
    // property-less window yields a null handle.
    let value = unsafe { GetPropW(hwnd(handle), &name) };
    !value.0.is_null() && core_pid().is_some_and(|core| window_owner(handle).process() == core)
}

/// Core's process id: this process's parent, read once. `None` when it
/// cannot be read.
fn core_pid() -> Option<u32> {
    static CORE: OnceLock<Option<u32>> = OnceLock::new();
    *CORE.get_or_init(parent_pid)
}

/// This process's parent's id, from a snapshot of the running processes.
/// Core's outposts end with Core (they run in its kill-on-close job), so
/// the id cannot have been reused while this process runs under Core.
fn parent_pid() -> Option<u32> {
    // SAFETY: a process snapshot has no preconditions; the handle is owned
    // here and closed below.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
    let own = std::process::id();
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(0),
        ..Default::default()
    };
    let mut parent = None;
    // SAFETY: `snapshot` is the valid snapshot just taken; `entry` has its
    // `dwSize` set, as the call requires.
    let mut has_entry = unsafe { Process32FirstW(snapshot, &raw mut entry) }.is_ok();
    while has_entry {
        if entry.th32ProcessID == own {
            parent = Some(entry.th32ParentProcessID);
            break;
        }
        // SAFETY: as above; the call overwrites `entry` with the next
        // process.
        has_entry = unsafe { Process32NextW(snapshot, &raw mut entry) }.is_ok();
    }
    // SAFETY: the snapshot handle is owned here and closed once.
    let _ = unsafe { CloseHandle(snapshot) };
    parent
}

/// Whether `handle` is Core's hidden main frame or a child window of it. The
/// marker is set on the frame only, so a control hosted in its own child
/// window inside the frame is caught through its top-level window. Core's
/// hidden frame must never be announced: it transits real focus while
/// Verbatim's menu and settings dialog open.
#[must_use]
pub fn window_belongs_to_hidden_frame(handle: isize) -> bool {
    if window_is_hidden_frame(handle) {
        return true;
    }
    top_level_of(handle).is_some_and(|root| root != handle && window_is_hidden_frame(root))
}

/// The system's foreground window, `None` when no window has the
/// foreground.
#[must_use]
pub fn foreground_window_handle() -> Option<isize> {
    // SAFETY: GetForegroundWindow has no preconditions.
    let front = unsafe { GetForegroundWindow() };
    (!front.0.is_null()).then(|| handle_value(front))
}

/// `target_pid`'s top-level window for a tree dump: the foreground window
/// when it serves ([`served_by`]) and is not Core's hidden frame, else its
/// first visible top-level window, skipping the hidden frame. Local calls
/// only.
#[must_use]
pub fn main_window_of(target_pid: u32) -> Option<isize> {
    foreground_window_handle()
        .filter(|&front| served_by(front, target_pid) && !window_is_hidden_frame(front))
        .or_else(|| {
            top_level_windows(target_pid)
                .into_iter()
                .find(|&window| !window_is_hidden_frame(window) && window_is_visible(window))
        })
}

/// `handle`'s top-level window (`GetAncestor` with `GA_ROOT`), `None` for
/// an invalid handle.
#[must_use]
pub fn top_level_of(handle: isize) -> Option<isize> {
    ancestor(handle, GA_ROOT)
}

/// The top of window `handle`'s owner chain (`GetAncestor` with
/// `GA_ROOTOWNER`), a local call; the window itself when it has no owner,
/// and `None` for an invalid handle.
#[must_use]
pub fn root_owner_of(handle: isize) -> Option<isize> {
    ancestor(handle, GA_ROOTOWNER)
}

/// Whether a window can be read, by Windows' own state: the one answer
/// both readers judge a window by, read at the moment of each decision
/// ([`readability`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readability {
    /// It can be read.
    Readable,
    /// It is no window, or no longer one: a call into it fails by itself,
    /// so it is never judged hung.
    Gone,
    /// A ghost window stands in for it, which Windows shows only for a
    /// hung window: it counts as hung.
    Ghosted,
    /// The system reports its application hung (`IsHungAppWindow`).
    Hung,
}

impl Readability {
    /// Why a window of this answer cannot be read, `None` when it can.
    #[must_use]
    pub const fn reason(self) -> Option<&'static str> {
        match self {
            Self::Readable => None,
            Self::Gone => Some("no window"),
            Self::Ghosted => Some("a ghost window stands in for it"),
            Self::Hung => Some("its application is not responding"),
        }
    }

    /// Whether the window counts as hung: hung or ghosted.
    #[must_use]
    pub const fn is_hung(self) -> bool {
        matches!(self, Self::Ghosted | Self::Hung)
    }
}

/// Whether window `handle` can be read, by the system's judgement: it is no
/// window, or no longer one; a ghost window stands in for it; or the system
/// reports its application hung, tested in that order. The window itself is
/// tested, not its top-level window, as NVDA tests the window an event
/// names (`_shouldSkipEventForHungWindow`, `UIAHandler/utils.py` 438, and
/// `winEventToNVDAEvent`, `IAccessibleHandler/__init__.py` 570). Every
/// check is a local call.
#[must_use]
pub fn readability(handle: isize) -> Readability {
    // SAFETY: IsWindow tolerates any handle.
    if handle == 0 || !unsafe { IsWindow(Some(hwnd(handle))) }.as_bool() {
        return Readability::Gone;
    }
    hang_state(handle)
}

/// [`readability`] of `handle`, a window just found to exist: whether a
/// ghost window stands in for it, then whether the system reports its
/// application hung, as [`readability`] tests them after `IsWindow`, for a
/// caller that has just read `IsWindow` itself. Local calls.
#[must_use]
pub fn hang_state(handle: isize) -> Readability {
    if ghost_of(handle).is_some() {
        return Readability::Ghosted;
    }
    // SAFETY: IsHungAppWindow tolerates any handle.
    if unsafe { IsHungAppWindow(hwnd(handle)) }.as_bool() {
        return Readability::Hung;
    }
    Readability::Readable
}

/// The ghost window that stands in for `handle`, none when none does. A
/// local call.
#[must_use]
pub fn ghost_of(handle: isize) -> Option<isize> {
    // SAFETY: the function takes any window handle and returns null when no
    // ghost window stands in for it.
    let ghost = handle_value(unsafe { ghost_window_from_hung_window()?(hwnd(handle)) });
    (ghost != 0).then_some(ghost)
}

/// Why an event's own window, `handle`, cannot be read, or `None` when it
/// can ([`readability`]). NVDA drops such an event after accepting it and
/// before it creates its object, in that order (`winEventToNVDAEvent`,
/// `source/IAccessibleHandler/__init__.py`), since creating it would call
/// into an application that does not answer. Local calls.
#[must_use]
pub fn event_window_unreadable(handle: isize) -> Option<&'static str> {
    readability(handle).reason()
}

/// `GhostWindowFromHungWindow`, an undocumented export of user32 that NVDA
/// uses where present (`source/winBindings/user32.py`): the window that
/// stands in for a hung window, or null. Looked up once.
fn ghost_window_from_hung_window() -> Option<unsafe extern "system" fn(HWND) -> HWND> {
    static FUNCTION: OnceLock<Option<unsafe extern "system" fn(HWND) -> HWND>> = OnceLock::new();
    *FUNCTION.get_or_init(|| {
        // SAFETY: user32 is loaded in every process that has windows,
        // which this one does through its hooks; the handle is not freed.
        let user32 = unsafe { GetModuleHandleW(w!("user32.dll")) }.ok()?;
        // SAFETY: a lookup by a NUL-terminated name in a loaded module.
        let function = unsafe { GetProcAddress(user32, s!("GhostWindowFromHungWindow")) }?;
        // SAFETY: the export takes a window handle and returns one
        // (`HWND GhostWindowFromHungWindow(HWND)`), the signature NVDA
        // declares for it; both are pointer-sized.
        Some(unsafe {
            std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                unsafe extern "system" fn(HWND) -> HWND,
            >(function)
        })
    })
}

/// The hung window a ghost window `handle` stands in for, by
/// `HungWindowFromGhostWindow`, an undocumented export of user32 that NVDA
/// uses where present (`source/winBindings/user32.py`): `None` for a window
/// that is not a ghost, or where the export is missing. A ghost's own
/// process is the desktop window manager's, so a window in front is mapped
/// through this before its application is judged. A local call; the
/// export is looked up once.
#[must_use]
pub fn hung_window_from_ghost(handle: isize) -> Option<isize> {
    static FUNCTION: OnceLock<Option<unsafe extern "system" fn(HWND) -> HWND>> = OnceLock::new();
    let function = (*FUNCTION.get_or_init(|| {
        // SAFETY: user32 is loaded in every process that has windows; the
        // handle is not freed.
        let user32 = unsafe { GetModuleHandleW(w!("user32.dll")) }.ok()?;
        // SAFETY: a lookup by a NUL-terminated name in a loaded module.
        let function = unsafe { GetProcAddress(user32, s!("HungWindowFromGhostWindow")) }?;
        // SAFETY: the export takes a window handle and returns one
        // (`HWND HungWindowFromGhostWindow(HWND)`), the signature NVDA
        // declares for it; both are pointer-sized.
        Some(unsafe {
            std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                unsafe extern "system" fn(HWND) -> HWND,
            >(function)
        })
    }))?;
    // SAFETY: the function takes any window handle and returns null when
    // it is not a ghost window.
    let hung = handle_value(unsafe { function(hwnd(handle)) });
    (hung != 0).then_some(hung)
}

/// The window with the keyboard focus right now (falling back to the active
/// window), whatever process it belongs to.
#[must_use]
pub fn focus_window() -> Option<isize> {
    // SAFETY: `info` has cbSize set before the call; the call fails safely.
    unsafe {
        let mut info = GUITHREADINFO {
            cbSize: u32::try_from(size_of::<GUITHREADINFO>()).unwrap_or(0),
            ..Default::default()
        };
        GetGUIThreadInfo(0, &raw mut info).ok()?;
        let window = if info.hwndFocus.0.is_null() {
            info.hwndActive
        } else {
            info.hwndFocus
        };
        (!window.0.is_null()).then_some(handle_value(window))
    }
}

/// A GUI thread's active window and the window with its keyboard focus,
/// each `None` for none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuiThread {
    /// Its active window.
    pub active: Option<isize>,
    /// Its window with the keyboard focus.
    pub focus: Option<isize>,
}

/// Whose windows a read of a thread's windows names: the foreground
/// thread's, as Windows reads thread 0, or one thread's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuiOf {
    /// The thread that has the foreground.
    Foreground,
    /// This thread.
    Thread(ThreadId),
}

impl GuiOf {
    /// The thread `GetGUIThreadInfo` is given.
    const fn id(self) -> u32 {
        match self {
            Self::Foreground => 0,
            Self::Thread(thread) => thread.get(),
        }
    }
}

/// The windows of `of`'s thread (`GetGUIThreadInfo`), read in one call;
/// `None` when the thread cannot be read. A local call.
#[must_use]
pub fn gui_thread(of: GuiOf) -> Option<GuiThread> {
    let mut info = GUITHREADINFO {
        cbSize: u32::try_from(size_of::<GUITHREADINFO>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: `info` has cbSize set before the call; the call fails safely.
    unsafe { GetGUIThreadInfo(of.id(), &raw mut info) }.ok()?;
    let window = |handle: HWND| (!handle.0.is_null()).then_some(handle_value(handle));
    Some(GuiThread {
        active: window(info.hwndActive),
        focus: window(info.hwndFocus),
    })
}

/// The window with the keyboard focus on `of`'s thread
/// (`GetGUIThreadInfo`'s `hwndFocus`), `None` when it has none or the
/// thread cannot be read. A local call.
#[must_use]
pub fn thread_focus_window(of: GuiOf) -> Option<isize> {
    gui_thread(of)?.focus
}

/// Whether the window in front belongs to the same application as `handle`
/// but another UI thread: the user has moved on from `handle` to a window
/// that could answer reads a slow `handle` is holding up, in its outpost's
/// worker or in its application's reading thread in the focus listener.
/// NVDA's watchdog asks whether the user has moved on from the window it is
/// waiting on (`_shouldRecoverAfterMinTimeout`), because its one core thread
/// serves every application; an outpost, or a reading thread, serves one,
/// so only that application's other threads are held up. The application
/// is the window's provider process ([`serving`]), so a console
/// window is its console host's, never its client's. `false` when either
/// window's owner or provider cannot be told, so a console window whose
/// host cannot be read ([`serving`] answers `UnreadConsole`) is never moved
/// on from, nor moved on to. Console
/// host's Find, Properties and Defaults windows are on the console
/// window's real thread, which `GetWindowThreadProcessId` reports as the
/// client's for the console window, so with one of them in front a slow
/// read of the console window is abandoned, as NVDA's watchdog abandons
/// it. Local calls only.
#[must_use]
pub fn front_is_another_thread_of_its_application(handle: isize) -> bool {
    focus_window().is_some_and(|front| is_another_thread_of_its_application(handle, front))
}

/// Whether `other` is served by the same process as `handle`, by
/// [`serving`], on another UI thread than `handle`'s: with `other`
/// the window in front, as [`front_is_another_thread_of_its_application`]
/// reads it or a caller's own reader of it gives it, whether the user has
/// moved on from `handle`. `false` when either window's owner or provider
/// cannot be told. The providers are read only for windows on different
/// threads: `GetClassNameW` and `GetWindowThreadProcessId` for each, and
/// for a console window its client's `OpenProcess`,
/// `NtQueryInformationProcess` and `CloseHandle`.
#[must_use]
pub fn is_another_thread_of_its_application(handle: isize, other: isize) -> bool {
    let thread = window_owner(handle).thread();
    let other_thread = window_owner(other).thread();
    thread != 0
        && other_thread != 0
        && other_thread != thread
        && serving(&SystemReads, handle, None).same_process(serving(&SystemReads, other, None))
            == Same::Yes
}

/// The thread and process that own `handle`, zeros for an invalid window:
/// crate-private, so that the process serving a window is read only by
/// its one rule ([`serving`]) and a window's thread by
/// [`window_thread`].
pub(crate) fn window_owner(handle: isize) -> Owner {
    let mut pid = 0u32;
    // SAFETY: GetWindowThreadProcessId tolerates any handle, returning 0 for
    // an invalid one.
    let thread = unsafe { GetWindowThreadProcessId(hwnd(handle), Some(&raw mut pid)) };
    Owner::new(thread, pid)
}

/// The top-level windows of `target_pid` ([`served_by`]).
#[must_use]
pub fn top_level_windows(target_pid: u32) -> Vec<isize> {
    struct Search {
        target_pid: u32,
        windows: Vec<isize>,
    }
    unsafe extern "system" fn visit(window: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` is the search passed below, alive for the call.
        let search = unsafe {
            &mut *std::ptr::with_exposed_provenance_mut::<Search>(lparam.0.cast_unsigned())
        };
        // A panic here would abort the process at the callback's boundary;
        // caught, it ends the enumeration instead.
        let visited = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let window = handle_value(window);
            if served_by(window, search.target_pid) {
                search.windows.push(window);
            }
        }));
        BOOL::from(visited.is_ok())
    }
    let mut search = Search {
        target_pid,
        windows: Vec::new(),
    };
    // SAFETY: `visit` reads only the search state, which outlives the
    // synchronous EnumWindows call.
    unsafe {
        let _ = EnumWindows(
            Some(visit),
            LPARAM((&raw mut search).expose_provenance().cast_signed()),
        );
    }
    search.windows
}

/// Whether `window` has the topmost extended style: a local call, false
/// for no window.
#[must_use]
pub fn is_topmost(window: isize) -> bool {
    if window == 0 {
        return false;
    }
    // SAFETY: GetWindowLongW reads a window's style word; an invalid
    // handle yields 0.
    let style = unsafe { GetWindowLongW(hwnd(window), GWL_EXSTYLE) };
    style.cast_unsigned() & WS_EX_TOPMOST.0 != 0
}

/// The active window of the thread that has the keyboard input
/// (`GetGUIThreadInfo`), `None` for none or when it cannot be read: a
/// local call.
#[must_use]
pub fn active_window() -> Option<isize> {
    gui_thread(GuiOf::Foreground)?.active
}

/// Reads the foreground window's handle. An outpost reads the system's
/// (`GetForegroundWindow`); a test whose application cannot take the
/// foreground on the desktop it runs on supplies its own
/// (the outpost's and the focus reader's `set_foreground_reader`).
pub type ForegroundReader = Arc<dyn Fn() -> isize + Send + Sync>;

/// Whether a window can be read: each reader's one judge of it, which it
/// asks at the moment of each decision. An outpost and the focus listener
/// ask the system ([`readability`]); a test that cannot wait for Windows to
/// judge an application hung supplies its own (the outpost's and the focus
/// reader's `set_window_readability_reader`).
pub type WindowReadabilityReader = Arc<dyn Fn(isize) -> Readability + Send + Sync>;

/// Whether this process can open the input desktop now, NVDA's test after a
/// desktop switch (`processDesktopSwitchWinEvent`): it can on the user's
/// desktop, and cannot on the secure desktop. `OpenInputDesktop` with no
/// access asked, then `CloseDesktop`; local calls.
#[must_use]
pub fn input_desktop_opens() -> bool {
    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, DESKTOP_ACCESS_FLAGS, DESKTOP_CONTROL_FLAGS, OpenInputDesktop,
    };
    // SAFETY: no pointer is passed; the call fails safely on a desktop this
    // process may not open.
    let Ok(desktop) =
        (unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_ACCESS_FLAGS(0)) })
    else {
        return false;
    };
    // SAFETY: the handle was opened above and is closed once.
    let _ = unsafe { CloseDesktop(desktop) };
    true
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;

    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WS_OVERLAPPED,
    };
    use windows::core::w;

    use verbatim_reader_rules::CONSOLE_WINDOW_CLASS;

    use super::*;

    /// A message-only window owned by the calling thread: never on any
    /// desktop, so a test run puts no window on the one it runs on.
    fn create_window() -> isize {
        // SAFETY: a predefined class, the message-only parent, no menu or
        // creation data; the window is destroyed by the thread that created
        // it.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("verbatim-win32 test window"),
                WS_OVERLAPPED,
                0,
                0,
                10,
                10,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .expect("create a window");
        window.0 as isize
    }

    fn destroy_window(handle: isize) {
        // SAFETY: called on the thread that created `handle`.
        unsafe { DestroyWindow(hwnd(handle)) }.expect("destroy a window");
    }

    /// A destroyed window is gone, never hung: its call fails by itself.
    #[test]
    fn the_reader_answers_gone_not_hung_for_a_destroyed_window() {
        let window = create_window();
        assert_eq!(readability(window), Readability::Readable);
        destroy_window(window);
        assert_eq!(readability(window), Readability::Gone);
        assert!(!readability(window).is_hung());
    }

    /// A window's class is read as long as it lives, and none after.
    #[test]
    fn a_destroyed_windows_class_is_none() {
        let window = create_window();
        assert_eq!(class_name(window).as_deref(), Some("Static"));
        destroy_window(window);
        assert_eq!(class_name(window), None);
        assert_eq!(class_name(0), None);
    }

    /// A live window's class, styles and text are read; a destroyed one's
    /// each fail with `ERROR_INVALID_WINDOW_HANDLE`, never a value.
    #[test]
    fn a_destroyed_windows_reads_fail_and_a_live_ones_answer() {
        let window = create_window();
        assert_eq!(class_name_read(window).as_deref(), Ok("Static"));
        assert!(ex_style_read(window).is_ok());
        assert!(style_read(window).is_ok_and(|style| style != 0));
        assert_eq!(
            text_read(window).as_deref(),
            Ok("verbatim-win32 test window")
        );
        destroy_window(window);
        let invalid = windows::Win32::Foundation::ERROR_INVALID_WINDOW_HANDLE
            .to_hresult()
            .0;
        assert_eq!(class_name_read(window), Err(invalid));
        assert_eq!(ex_style_read(window), Err(invalid));
        assert_eq!(style_read(window), Err(invalid));
        assert_eq!(text_read(window), Err(invalid));
    }

    #[test]
    fn only_a_live_window_can_be_read_for_an_event() {
        let window = create_window();
        assert_eq!(event_window_unreadable(window), None);
        destroy_window(window);
        assert_eq!(event_window_unreadable(window), Some("no window"));
        assert_eq!(event_window_unreadable(0), Some("no window"));
    }

    #[test]
    fn a_console_window_is_its_console_hosts_not_its_clients() {
        verbatim_test_console::Console::with(|console| {
            let client = window_owner(console.window).process();
            assert_ne!(
                client, console.host,
                "Windows names the client as its owner"
            );
            assert!(served_by(console.window, console.host));
            assert!(!served_by(console.window, client));
            // Only their console windows: other top-level windows, such as
            // a thread's IME window, are not at issue.
            let consoles = |pid| {
                top_level_windows(pid)
                    .into_iter()
                    .filter(|&window| window_class_name(window) == CONSOLE_WINDOW_CLASS)
                    .collect::<Vec<_>>()
            };
            assert_eq!(consoles(console.host), [console.window]);
            assert_eq!(consoles(client), Vec::<isize>::new());
        });
    }

    #[test]
    fn any_other_window_is_its_owners() {
        let window = create_window();
        let served = served_by(window, std::process::id());
        destroy_window(window);
        assert!(served);
    }

    #[test]
    fn only_a_window_on_another_thread_of_the_application_counts_as_moved_on() {
        let slow = create_window();
        let same_thread = create_window();
        let (created, receive) = mpsc::channel();
        let (finish, finished) = mpsc::channel::<()>();
        let other_thread = thread::spawn(move || {
            let window = create_window();
            created.send(window).expect("hand over the window");
            finished.recv().expect("wait for the checks");
            destroy_window(window);
        });
        let other = receive.recv().expect("the window of the other thread");

        assert!(is_another_thread_of_its_application(slow, other));
        assert!(!is_another_thread_of_its_application(slow, same_thread));
        assert!(!is_another_thread_of_its_application(slow, slow));
        assert!(
            !is_another_thread_of_its_application(slow, 0),
            "a window whose owner cannot be told never counts"
        );

        finish.send(()).expect("release the other thread");
        other_thread.join().expect("the other thread ends");
        destroy_window(same_thread);
        destroy_window(slow);
    }

    #[test]
    fn a_console_window_and_its_clients_own_window_are_not_one_application() {
        verbatim_test_console::Console::with_client_window(|console| {
            let (console_thread, client) = {
                let owner = window_owner(console.window);
                (owner.thread(), owner.process())
            };
            let (window_thread, window_owner_pid) = {
                let owner = window_owner(console.client_window);
                (owner.thread(), owner.process())
            };
            assert_eq!(
                window_owner_pid, client,
                "Windows names the client as both windows' owner"
            );
            assert_ne!(
                window_thread, console_thread,
                "the client's window is on another thread than the console window's"
            );

            assert!(
                !is_another_thread_of_its_application(console.client_window, console.window),
                "a console window in front is its console host's"
            );
            assert!(
                !is_another_thread_of_its_application(console.window, console.client_window),
                "a console window being read is its console host's"
            );
        });
    }
}

/// The window reads in the old protocol's forms, 0 for no window or thread:
/// only the old crates read them, and they go with those crates.
pub mod old {
    use super::GuiOf;

    /// [`super::window_thread`], 0 for none.
    #[must_use]
    pub fn window_thread(handle: isize) -> u32 {
        super::window_thread(handle).map_or(0, verbatim_model::ThreadId::get)
    }

    /// [`super::parent`], 0 for none.
    #[must_use]
    pub fn parent(handle: isize) -> isize {
        super::parent(handle).unwrap_or(0)
    }

    /// [`super::top_level_of`], 0 for none.
    #[must_use]
    pub fn top_level_of(handle: isize) -> isize {
        super::top_level_of(handle).unwrap_or(0)
    }

    /// [`super::root_owner_of`], 0 for none.
    #[must_use]
    pub fn root_owner_of(handle: isize) -> isize {
        super::root_owner_of(handle).unwrap_or(0)
    }

    /// [`super::foreground_window_handle`], 0 for none.
    #[must_use]
    pub fn foreground_window_handle() -> isize {
        super::foreground_window_handle().unwrap_or(0)
    }

    /// [`super::thread_focus_window`] of thread `thread`, the foreground's
    /// for 0, as Windows reads it.
    #[must_use]
    pub fn thread_focus_window(thread: u32) -> Option<isize> {
        let of = match verbatim_model::ThreadId::new(thread) {
            Some(thread) => GuiOf::Thread(thread),
            None => GuiOf::Foreground,
        };
        super::thread_focus_window(of)
    }
}
