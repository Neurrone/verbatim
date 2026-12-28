//! The Win32 host window: registration, creation, the message loop, and
//! `WM_GETOBJECT` dispatch to whichever provider backend is active.
//!
//! The window thread is a single-threaded apartment (`COINIT_APARTMENTTHREADED`):
//! the provider COM objects it creates are apartment-bound
//! (`Agile = false`), so cross-process calls into them are marshaled back
//! onto this thread's message queue, which is why the message loop must
//! keep pumping for the whole process lifetime. Stdin commands arrive on a
//! separate thread (reading stdin blocks, which the message loop cannot
//! afford) and are delivered here over a channel, woken by a lightweight
//! posted message rather than by smuggling a pointer through `LPARAM`.

use std::fmt;
use std::io::Write as _;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use verbatim_model::Backend;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{RDW_ALLCHILDREN, RDW_UPDATENOW, RedrawWindow};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{
    IAccessible, LresultFromObject, UiaReturnRawElementProvider, UiaRootObjectId,
};
use windows::Win32::UI::Controls::EM_GETLINECOUNT;
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
    GetMessageW, GetWindowLongPtrW, HMENU, MSG, OBJID_CLIENT, PostMessageW, PostQuitMessage,
    RegisterClassExW, SW_SHOWNA, SetWindowLongPtrW, ShowWindow, TranslateMessage, WINDOW_EX_STYLE,
    WM_APP, WM_DESTROY, WM_GETOBJECT, WNDCLASSEXW, WS_CHILD, WS_OVERLAPPEDWINDOW,
};
use windows::core::{PCWSTR, w};
use windows_core::Interface;

use crate::hits;
use crate::stdin::{self, Command, TreeCommand};
use crate::tree::SharedTree;
use crate::{msaa, uia};

const CLASS_NAME: PCWSTR = w!("VerbatimMockAppWindow");

/// Posted by the stdin thread to wake the message loop and check the
/// command channel; carries no payload, so nothing crosses threads except
/// the wake-up itself.
const WM_APP_COMMAND_READY: u32 = WM_APP + 1;

/// Everything the window procedure needs, reachable from `GWLP_USERDATA`.
/// Intentionally leaked (`Box::leak`) for the process's lifetime: mockapp
/// exits shortly after the message loop ends, so there is nothing to free.
struct WindowContext {
    /// The backend the window answers as.
    backend: Backend,
    tree: SharedTree,
    receiver: Receiver<Command>,
}

/// Failure creating or running the host window.
#[derive(Debug)]
pub(crate) struct WindowError(String);

impl fmt::Display for WindowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for WindowError {}

impl From<windows::core::Error> for WindowError {
    fn from(error: windows::core::Error) -> Self {
        Self(error.to_string())
    }
}

/// Creates the host window, titled `title`, an overlapped window shown
/// and painted when `show` is set, prints `ready`, and runs the message loop until a
/// `quit` command (or the window otherwise closes). `backend` decides how
/// `WM_GETOBJECT` is answered. The nodes in `native` become real child
/// windows, whatever the backend.
pub(crate) fn run(
    backend: Backend,
    tree: SharedTree,
    native: Vec<crate::fixture::FixtureNode>,
    edit: &crate::edit::EditKind,
    title: &str,
    show: bool,
) -> Result<(), WindowError> {
    // SAFETY: called once, before any window is created on this thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;

    // SAFETY: retrieves this module's own instance handle; always sound.
    let hinstance = unsafe { GetModuleHandleW(None) }?;

    register_class(hinstance.into(), CLASS_NAME)?;

    let title_wide = to_wide(title);
    // SAFETY: `CLASS_NAME` names the class registered above; `title_wide`
    // is a live, NUL-terminated buffer for the duration of the call.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS_NAME,
            PCWSTR(title_wide.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            None,
            None::<HMENU>,
            Some(hinstance.into()),
            None,
        )
    }?;

    // MSAA has no text interface: the first node with text is served by a
    // real edit control, read through its messages, the classic one or, as
    // the fixture asks, Common Controls version 6's.
    if backend == Backend::Msaa {
        let text = tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .nodes
            .iter()
            .find_map(|node| node.text.clone());
        if let Some(text) = text {
            crate::edit::create(hwnd, &text, edit)?;
        }
    }
    // Real controls, read through their own MSAA implementations.
    for node in native {
        match node.native.as_deref() {
            Some("tree_view") => {
                crate::tree_view::create(hwnd, &node)?;
            }
            Some("list_view") => {
                crate::list_view::create(hwnd, &node)?;
            }
            Some("group_box") => crate::group_box::create(hwnd, &node)?,
            Some("check_box") => crate::dialog_control::check_box(hwnd, &node)?,
            Some("radio_buttons") => crate::dialog_control::radio_buttons(hwnd, &node)?,
            Some("combo_box") => crate::dialog_control::combo_box(hwnd, &node)?,
            Some("list_box") => crate::dialog_control::list_box(hwnd, &node)?,
            Some("slider") => crate::dialog_control::slider(hwnd, &node)?,
            Some("push_button") => crate::dialog_control::push_button(hwnd, &node)?,
            Some("progress_bar") => crate::dialog_control::progress_bar(hwnd, &node)?,
            other => {
                return Err(WindowError(format!(
                    "a fixture node is the native control {other:?}, which mockapp does not make"
                )));
            }
        }
    }

    let (sender, receiver) = mpsc::channel();
    let context = Box::leak(Box::new(WindowContext {
        backend,
        tree,
        receiver,
    }));
    // SAFETY: `hwnd` is the window just created on this thread; `context` is
    // leaked and lives for the process's remaining lifetime, so the stored
    // pointer stays valid for every later `WM_GETOBJECT`/`WM_APP_COMMAND_READY`.
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, std::ptr::from_ref(context) as isize);
    }
    if show {
        // SAFETY: `hwnd` is the window just created on this thread. The
        // return value is only whether it was visible before. The window is
        // not made this thread's active one, since Windows raises no event
        // as such a window comes to the front later (`verbatim-api-matrix`'s
        // `msaa/event_foreground.rs`) (Claude, 2026-12-24).
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNA) };
        // Painted before `ready`: the first paint waits for Windows' compositor,
        // 0.3 s and more, and a client's call made meanwhile waits with it.
        // SAFETY: `hwnd` is as above, and no region or rectangle is given.
        let painted =
            unsafe { RedrawWindow(Some(hwnd), None, None, RDW_ALLCHILDREN | RDW_UPDATENOW) };
        painted.ok()?;
    }

    println!("ready");
    std::io::stdout().flush().ok();

    let hwnd_value = hwnd.0 as isize;
    thread::Builder::new()
        .name("mockapp-stdin".to_owned())
        .spawn(move || {
            stdin::run(&sender, move || wake(hwnd_value));
        })
        .map_err(|error| WindowError(error.to_string()))?;

    let mut msg = MSG::default();
    // A standard Win32 message loop; `msg` is written by `GetMessageW`
    // before each dispatch.
    // SAFETY: `msg` is a local the call writes; no window filter.
    while unsafe { GetMessageW(&raw mut msg, None, 0, 0) }.as_bool() {
        // SAFETY: `msg` is the message just retrieved.
        let _ = unsafe { TranslateMessage(&raw const msg) };
        // SAFETY: as above.
        unsafe { DispatchMessageW(&raw const msg) };
    }
    Ok(())
}

fn wake(hwnd_value: isize) {
    let hwnd = HWND(hwnd_value as *mut std::ffi::c_void);
    // SAFETY: posting a payload-free message to a window that, by
    // construction, outlives the stdin thread (the process exits only after
    // the message loop returns).
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_APP_COMMAND_READY, WPARAM(0), LPARAM(0));
    }
}

fn register_class(
    hinstance: windows::Win32::Foundation::HINSTANCE,
    name: PCWSTR,
) -> windows::core::Result<()> {
    let class = WNDCLASSEXW {
        cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or(0),
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance,
        lpszClassName: name,
        ..Default::default()
    };
    // SAFETY: `class` is fully initialized above and outlives the call. A
    // second registration of the same name would fail, returning 0, which
    // is reported as an error; mockapp registers the class only once.
    let atom = unsafe { RegisterClassExW(&raw const class) };
    if atom == 0 {
        Err(windows::core::Error::from_thread())
    } else {
        Ok(())
    }
}

/// # Safety
///
/// Must only be installed as a window procedure via [`RegisterClassExW`];
/// Windows guarantees the parameters describe a live window and message.
unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_GETOBJECT => {
            hits::hit(hits::Method::GetObject);
            // SAFETY: `GWLP_USERDATA` was set right after `CreateWindowExW`
            // and never cleared, so any `WM_GETOBJECT` reaching this window
            // has a valid context pointer.
            if let Some(context) = unsafe { context_for(hwnd) } {
                return handle_get_object(hwnd, wparam, lparam, context);
            }
        }
        WM_APP_COMMAND_READY => {
            // SAFETY: see above.
            if let Some(context) = unsafe { context_for(hwnd) } {
                drain_commands(hwnd, context);
            }
            return LRESULT(0);
        }
        EM_GETLINECOUNT => {
            let lines = HOST_LINES.load(std::sync::atomic::Ordering::Relaxed);
            return LRESULT(isize::try_from(lines).unwrap_or(0));
        }
        // The host window's destruction ends mockapp; a child window of
        // its class going ends nothing.
        WM_DESTROY => {
            // SAFETY: reads `hwnd`'s style; always sound.
            let style = unsafe {
                GetWindowLongPtrW(hwnd, windows::Win32::UI::WindowsAndMessaging::GWL_STYLE)
            };
            if isize::try_from(WS_CHILD.0).is_ok_and(|child| style & child == 0) {
                // SAFETY: posting a plain quit message.
                unsafe { PostQuitMessage(0) };
            }
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: standard default handling for every message mockapp does not
    // special-case.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// How many lines the host window says it has (`host-caret`).
static HOST_LINES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Makes the host window's caret, which blinks, with `lines` lines, or hides it
/// (`host-caret`).
fn host_caret(hwnd: HWND, lines: Option<u32>) -> Result<(), String> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateCaret, HideCaret, ShowCaret};
    HOST_LINES.store(lines.unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
    let done = if lines.is_some() {
        // SAFETY: `hwnd` is this thread's own window.
        let made = unsafe { CreateCaret(hwnd, None, 2, 16) };
        // SAFETY: the caret is this thread's.
        made.and_then(|()| unsafe { ShowCaret(Some(hwnd)) })
    } else {
        // SAFETY: the caret is this thread's.
        unsafe { HideCaret(Some(hwnd)) }
    };
    done.map_err(|error| error.to_string())
}

/// # Safety
///
/// `hwnd` must be a window created by [`run`], so its `GWLP_USERDATA` either
/// holds a valid `WindowContext` pointer or is still zero (before setup).
unsafe fn context_for(hwnd: HWND) -> Option<&'static WindowContext> {
    // SAFETY: forwarded to the caller's contract.
    let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    if raw == 0 {
        None
    } else {
        // SAFETY: `raw` was written by `run` from a `Box::leak`'d, `'static`
        // `WindowContext`.
        Some(unsafe { &*(raw as *const WindowContext) })
    }
}

fn handle_get_object(
    hwnd: HWND,
    wparam: WPARAM,
    lparam: LPARAM,
    context: &WindowContext,
) -> LRESULT {
    // `lParam` carries `idObject` zero-extended into the full pointer width
    // (Windows does not sign-extend it), so recovering the standard negative
    // object ids (`OBJID_CLIENT` and friends) requires truncating back to
    // 32 bits and reinterpreting, not a checked conversion — `try_from`
    // would reject exactly the values this function needs to recognize.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "idObject is 32 bits by convention"
    )]
    let obj_id = lparam.0 as i32;
    match context.backend {
        Backend::Uia => {
            if obj_id == UiaRootObjectId
                && let Ok(simple) = uia::root_provider(context.tree.clone(), hwnd)
            {
                // SAFETY: `simple` is a live provider for the root node.
                return unsafe { UiaReturnRawElementProvider(hwnd, wparam, lparam, &simple) };
            }
        }
        Backend::Msaa => {
            if obj_id == OBJID_CLIENT.0 {
                let accessible: IAccessible = msaa::node_accessible(&context.tree, hwnd, 0);
                // SAFETY: `accessible` is a live provider for the root node.
                return unsafe { LresultFromObject(&IAccessible::IID, wparam, &accessible) };
            }
            if let Some(index) = msaa::index_from_objid(obj_id) {
                let valid = context
                    .tree
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .nodes
                    .len()
                    > index;
                if valid {
                    let accessible: IAccessible = msaa::node_accessible(&context.tree, hwnd, index);
                    // SAFETY: `accessible` is a live provider for a validated node.
                    return unsafe { LresultFromObject(&IAccessible::IID, wparam, &accessible) };
                }
            }
        }
    }
    // SAFETY: falls back to default handling for any object id mockapp does
    // not answer itself (in particular, the MSAA backend must never answer
    // the UIA root object id, so the arbitration probe sees no provider).
    unsafe { DefWindowProcW(hwnd, WM_GETOBJECT, wparam, lparam) }
}

fn drain_commands(hwnd: HWND, context: &'static WindowContext) {
    while let Ok(command) = context.receiver.try_recv() {
        if !apply(hwnd, context, command) {
            return;
        }
    }
}

/// Applies one command on the window thread and acknowledges it; false
/// once the command closed the window.
fn apply(hwnd: HWND, context: &'static WindowContext, command: Command) -> bool {
    let applied = match command {
        Command::Quit => {
            // SAFETY: `hwnd` is this window's own live handle.
            let _ = unsafe { DestroyWindow(hwnd) };
            return false;
        }
        Command::Slow(ms) => {
            hits::set_delay(ms);
            Ok(())
        }
        Command::AnswerProperty(property, answer) => {
            uia::answer_property(property, answer);
            Ok(())
        }
        Command::AnswerAccRole(answer) => {
            msaa::answer_acc_role(answer);
            Ok(())
        }
        Command::AnswerAccNavigate(answer) => {
            msaa::answer_acc_navigate(answer);
            Ok(())
        }
        Command::AnswerAccParent(window) => {
            msaa::answer_acc_parent(window);
            Ok(())
        }
        Command::Hold => {
            hits::hold_next();
            Ok(())
        }
        Command::Hang => {
            hits::hang(|command| answer(&apply_tree(hwnd, context, command)));
            return true;
        }
        Command::HostCaret(lines) => host_caret(hwnd, lines),
        Command::FocusEdit => crate::edit::find(hwnd)
            .ok_or_else(|| "the window hosts no edit control".to_owned())
            .and_then(crate::edit::focus),
        Command::PopupMenu(items) => match crate::menu::popup(hwnd, &items) {
            Ok(()) => return true,
            Err(error) => Err(error),
        },
        Command::FocusControl(control) => focus_control(hwnd, control),
        Command::FocusItem(row) => crate::list_view::focus_item(hwnd, row),
        Command::SelectItem(row, on) => crate::list_view::select_item(hwnd, row, on),
        Command::ThreadWindow => {
            match thread_window() {
                Ok(window) => acknowledge(&format!("thread-window {window}")),
                Err(error) => acknowledge(&format!("rejected: {error}")),
            }
            return true;
        }
        Command::CloseThreadWindow(window) => close_thread_window(window),
        Command::EditText(text) => crate::edit::find(hwnd)
            .ok_or_else(|| "the window hosts no edit control".to_owned())
            .map(|edit| crate::edit::set_text(edit, &text)),
        Command::Unrecognized(line) => Err(format!("unrecognized command: {line}")),
        Command::Tree(command) => apply_tree(hwnd, context, command),
    };
    answer(&applied);
    true
}

/// Applies a change to the tree by the window's backend.
fn apply_tree(
    hwnd: HWND,
    context: &'static WindowContext,
    command: TreeCommand,
) -> Result<(), String> {
    match context.backend {
        Backend::Uia => uia::apply_command(&context.tree, hwnd, command),
        Backend::Msaa => msaa::apply_command(&context.tree, hwnd, command),
    }
}

/// Acknowledges a command once it has taken effect, events raised, so a test
/// that waits for the line knows; one that cannot be applied, such as one
/// naming a node the fixture lacks, says why instead.
fn answer(applied: &Result<(), String>) {
    match applied {
        Ok(()) => acknowledge("applied"),
        Err(reason) => acknowledge(&format!("rejected: {reason}")),
    }
}

/// `focus-control`: gives `control`, the host window `host` or one of its
/// children, the keyboard focus.
fn focus_control(host: HWND, control: isize) -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
    use windows::Win32::UI::WindowsAndMessaging::IsChild;
    let window = HWND(control as *mut core::ffi::c_void);
    // SAFETY: reads the parents of any handle; always sound.
    if window != host && !unsafe { IsChild(host, window) }.as_bool() {
        return Err(format!("{control} is not one of the host's controls"));
    }
    // `SetFocus` answers the window that had it, none when none had, so its
    // failure is read from who has it after.
    // SAFETY: `window` is this thread's own.
    let _had = unsafe { SetFocus(Some(window)) };
    // SAFETY: GetFocus has no preconditions.
    if unsafe { GetFocus() } == window {
        Ok(())
    } else {
        Err(format!("{control} did not take the focus"))
    }
}

/// `thread-window`: a hidden top-level window of the system's `STATIC`
/// class on a new thread, which runs its message loop until mockapp exits;
/// the window's handle once it exists.
fn thread_window() -> Result<isize, String> {
    let (created, window) = mpsc::channel();
    thread::Builder::new()
        .name("mockapp-thread-window".to_owned())
        .spawn(move || {
            // SAFETY: a system class, no parent, and no creation data.
            let made = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("STATIC"),
                    PCWSTR::null(),
                    WS_OVERLAPPEDWINDOW,
                    0,
                    0,
                    10,
                    10,
                    None,
                    None::<HMENU>,
                    None,
                    None,
                )
            };
            let failed = made.is_err();
            let _ = created.send(made.map(|hwnd| hwnd.0 as isize).map_err(|e| e.to_string()));
            if failed {
                return;
            }
            let mut msg = MSG::default();
            // SAFETY: `msg` is a local the call writes; no window filter.
            while unsafe { GetMessageW(&raw mut msg, None, 0, 0) }.as_bool() {
                // SAFETY: `msg` is the message just retrieved.
                unsafe { DispatchMessageW(&raw const msg) };
            }
        })
        .map_err(|error| error.to_string())?;
    window
        .recv()
        .map_err(|_| "the window's thread ended before it made the window".to_owned())?
}

/// `close-thread-window`: sends `window`, which `thread-window` made, the
/// close request its close button sends, which its thread handles by
/// destroying it before the send returns.
fn close_thread_window(window: isize) -> Result<(), String> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowThreadProcessId, IsWindow, SendMessageW, WM_CLOSE,
    };
    let hwnd = HWND(window as *mut core::ffi::c_void);
    let mut process = 0;
    // SAFETY: reads the owner of any handle, writing only the local.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut process)) };
    if process != std::process::id() {
        return Err(format!("{window} is not one of mockapp's windows"));
    }
    // SAFETY: a window of this process, whose thread pumps its messages;
    // `WM_CLOSE` carries no pointer.
    unsafe { SendMessageW(hwnd, WM_CLOSE, None, None) };
    // SAFETY: tests any handle; always sound.
    if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return Err(format!("{window} did not close"));
    }
    Ok(())
}

/// Writes one acknowledgement line to stdout, where `ready` went, and
/// flushes it at once ([`hits::print_line`]).
pub(crate) fn acknowledge(line: &str) {
    hits::print_line(line);
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
