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
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{
    IAccessible, LresultFromObject, UiaReturnRawElementProvider, UiaRootObjectId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, SetFocus, VIRTUAL_KEY, VK_CONTROL, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
    GetClassNameW, GetMessageW, GetWindowLongPtrW, HMENU, IsIconic, MSG, OBJID_CLIENT,
    PostMessageW, PostQuitMessage, RegisterClassExW, SW_SHOW, SW_SHOWMINNOACTIVE,
    SetWindowLongPtrW, SetWindowTextW, ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WM_ACTIVATE,
    WM_APP, WM_DESTROY, WM_GETOBJECT, WM_KEYDOWN, WNDCLASSEXW, WS_CAPTION, WS_CHILD,
    WS_OVERLAPPEDWINDOW, WS_POPUP, WS_SYSMENU,
};
use windows::core::{PCWSTR, w};
use windows_core::Interface;

use crate::hits::{self, WM_ADVISED_READ, WM_GET_OBJECTS_READ, WM_HITS_READ, WM_HITS_RESET};
use crate::stdin::{self, Command};
use crate::tree::SharedTree;
use crate::{msaa, uia};

const CLASS_NAME: PCWSTR = w!("VerbatimMockAppWindow");

/// `WM_GETTITLEBARINFOEX`, which UIA's MSAA proxy sends to read the
/// window's title bar; `windows` does not name it.
const WM_GETTITLEBARINFOEX: u32 = 0x033F;

/// Posted by the stdin thread to wake the message loop and check the
/// command channel; carries no payload, so nothing crosses threads except
/// the wake-up itself.
const WM_APP_COMMAND_READY: u32 = WM_APP + 1;

/// Posted to itself when the window is activated with commands armed by
/// `on-activate`, so they run once the messages of the activation have
/// been handled, rather than inside them, where a stall would also hold
/// whichever thread activated the window.
const WM_APP_ACTIVATE_ARMED: u32 = WM_APP + 5;

/// Posted to itself when a window whose fixture asks for it
/// (`focus_on_activate`) is activated, so its focused node's UIA focus
/// event is raised once the activation's messages have been handled.
const WM_APP_FOCUS_ON_ACTIVATE: u32 = WM_APP + 8;

thread_local! {
    /// The commands `on-activate` armed, in order, for the window thread.
    static ARMED: std::cell::RefCell<Vec<Command>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Everything the window procedure needs, reachable from `GWLP_USERDATA`.
/// Intentionally leaked (`Box::leak`) for the process's lifetime: mockapp
/// exits shortly after the message loop ends, so there is nothing to free.
struct WindowContext {
    /// The backend the window answers as; `None` for a plain Win32 window.
    backend: Option<Backend>,
    /// Whether a window on the UIA backend also answers MSAA's client
    /// object with the scripted root (the fixture's `msaa_client`).
    msaa_client: bool,
    /// Whether the window takes a dialog's keys (the fixture's
    /// `dialog_keys`).
    dialog_keys: bool,
    /// Whether the window raises its focused node's UIA focus event on each
    /// activation (the fixture's `focus_on_activate`).
    focus_on_activate: bool,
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

/// Creates the host window, titled `title` and of the window class `class`
/// (mockapp's own when `None`), a frameless pop-up window when `frameless`
/// is set and an overlapped one otherwise, shown when `show` is set, prints `ready`,
/// and runs the message loop until a `quit` command (or the window
/// otherwise closes). `backend` decides how `WM_GETOBJECT` is answered;
/// with none, the window answers nothing itself, as a plain Win32 window.
/// The nodes in `native` become real child windows, whatever the backend.
/// With `msaa_client`, a window on the UIA backend also answers MSAA's
/// client object with the scripted root; with `dialog_keys`, it takes a
/// dialog's keys; with `focus_on_activate`, it raises its focused node's
/// UIA focus event on each activation. With `owner`, the window is owned
/// by the top-level window of that exact title, which must exist, and is
/// a pop-up (a frameless window stays the strip it is).
pub(crate) fn run(
    backend: Option<Backend>,
    tree: SharedTree,
    native: Vec<crate::fixture::FixtureNode>,
    edit: &crate::edit::EditKind,
    (title, class, frameless): (&str, Option<&str>, bool),
    (show, owner): (bool, Option<&str>),
    (msaa_client, dialog_keys, focus_on_activate): (bool, bool, bool),
) -> Result<(), WindowError> {
    // SAFETY: called once, before any window is created on this thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;

    // SAFETY: retrieves this module's own instance handle; always sound.
    let hinstance = unsafe { GetModuleHandleW(None) }?;

    let class_wide = class.map(to_wide);
    let class_name = class_wide
        .as_ref()
        .map_or(CLASS_NAME, |wide| PCWSTR(wide.as_ptr()));
    register_class(hinstance.into(), class_name)?;

    let owner = owner.map(owner_window).transpose()?;
    let title_wide = to_wide(title);
    // A pop-up window takes no default place or size, so a frameless one
    // is given a strip's, as the taskbar is.
    let (style, x, y, width, height) = if frameless {
        (WS_POPUP, 0, 0, 640, 48)
    } else if owner.is_some() {
        // An owned dialog is a pop-up, as a Win32 dialog is: only a pop-up's
        // root owner is its owner (`GetAncestor` with `GA_ROOTOWNER`).
        (WS_POPUP | WS_CAPTION | WS_SYSMENU, 120, 120, 480, 320)
    } else {
        (
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
        )
    };
    // SAFETY: `class_name` names a class registered above, its buffer live
    // until the function returns; `title_wide` is a live, NUL-terminated
    // buffer for the duration of the call; `owner` is a live window.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            PCWSTR(title_wide.as_ptr()),
            style,
            x,
            y,
            width,
            height,
            owner,
            None::<HMENU>,
            Some(hinstance.into()),
            None,
        )
    }?;

    // MSAA has no text interface: the first node with text is served by a
    // real edit control, read through its messages, the classic one or, as
    // the fixture asks, Common Controls version 6's.
    if backend == Some(Backend::Msaa) {
        let text = tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .nodes
            .iter()
            .find_map(|node| node.text.clone());
        if let Some(text) = text {
            crate::edit::create(hwnd, &text, edit)?;
        }
        // A help balloon or tooltip in a window of the tooltip class, as a
        // real one is.
        crate::tip_window::create_all(&tree, hwnd)?;
    }
    // Real controls, read through their own MSAA implementations, and a
    // child window that is a UIA provider of its own.
    for node in native {
        let kind = node.native.clone();
        match kind.as_deref() {
            Some("tree_view") => {
                crate::tree_view::create(hwnd, &node)?;
            }
            Some("list_view") => {
                crate::list_view::create(hwnd, &node)?;
            }
            Some("group_box") => crate::buttons::create_group_box(hwnd, &node)?,
            Some("button") => crate::buttons::create_button(hwnd, &node)?,
            Some("uia_window") => crate::uia_window::create(hwnd, node)?,
            _ => {}
        }
    }

    let (sender, receiver) = mpsc::channel();
    let context = Box::leak(Box::new(WindowContext {
        backend,
        msaa_client,
        dialog_keys,
        focus_on_activate,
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
        // return value is only whether it was visible before.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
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

/// The top-level window titled exactly `title`, which an owned window is
/// made over.
fn owner_window(title: &str) -> Result<HWND, WindowError> {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    let title = to_wide(title);
    // SAFETY: `title` is a live, NUL-terminated buffer for the call.
    unsafe { FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) }
        .map_err(|error| WindowError(format!("no owner window of that title: {error}")))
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
            hits::hit_get_object(wparam.0, lparam.0);
            // SAFETY: `GWLP_USERDATA` was set right after `CreateWindowExW`
            // and never cleared, so any `WM_GETOBJECT` reaching this window
            // has a valid context pointer.
            if let Some(context) = unsafe { context_for(hwnd) } {
                let answer = handle_get_object(hwnd, wparam, lparam, context);
                if i32::try_from(lparam.0) == Ok(UiaRootObjectId) {
                    client_contacted(hwnd);
                }
                return answer;
            }
        }
        // Counted, then answered by the default procedure below, which
        // waits for the desktop's title bar information as any window's does.
        WM_GETTITLEBARINFOEX => hits::hit_title_bar_info(),
        // The hit counters' readout (see `crate::hits`), answered here so a
        // test's read is in order with every provider call, which this
        // thread also runs.
        WM_HITS_READ => {
            let count = hits::read(wparam.0);
            return LRESULT(isize::try_from(count).unwrap_or(isize::MAX));
        }
        WM_HITS_RESET => {
            hits::reset();
            return LRESULT(0);
        }
        WM_GET_OBJECTS_READ => {
            let count = hits::read_get_objects(wparam.0);
            return LRESULT(isize::try_from(count).unwrap_or(isize::MAX));
        }
        WM_ADVISED_READ => {
            let event = i32::try_from(wparam.0).unwrap_or(0);
            return LRESULT(isize::try_from(hits::advised(event)).unwrap_or(isize::MAX));
        }
        // A key an editor moves its caret with, on the focused text
        // (`uia::caret_key`), as the end-to-end suite presses them.
        WM_KEYDOWN => {
            // SAFETY: see above.
            if let Some(context) = unsafe { context_for(hwnd) }
                && context.backend == Some(Backend::Uia)
            {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "a key message's wParam is a 16-bit virtual-key code"
                )]
                let key = VIRTUAL_KEY(wparam.0 as u16);
                // SAFETY: reads this thread's keyboard state; always sound.
                let control = unsafe { GetKeyState(i32::from(VK_CONTROL.0)) } < 0;
                if context.dialog_keys {
                    // SAFETY: as above.
                    let shift = unsafe { GetKeyState(i32::from(VK_SHIFT.0)) } < 0;
                    match uia::dialog_key(&context.tree, hwnd, key, shift) {
                        uia::DialogKey::Ignored => {}
                        uia::DialogKey::Moved => return LRESULT(0),
                        uia::DialogKey::Pressed => {
                            // SAFETY: `hwnd` is this window's own live
                            // handle; destroying it ends the message loop.
                            let _ = unsafe { DestroyWindow(hwnd) };
                            return LRESULT(0);
                        }
                    }
                }
                match uia::caret_key(&context.tree, key, control) {
                    uia::KeyMoved::Ignored => {}
                    uia::KeyMoved::Kept => return LRESULT(0),
                    // An editor reports its caret once it has moved it.
                    uia::KeyMoved::Moved(index) => {
                        if let Err(error) = uia::raise_caret_moved(&context.tree, hwnd, index) {
                            eprintln!("mockapp: {error}");
                        }
                        return LRESULT(0);
                    }
                }
            }
        }
        // Any activation, `WA_ACTIVE` or `WA_CLICKACTIVE`, not `WA_INACTIVE`;
        // the focus is no trigger, since the window, restored from
        // minimized and brought forward as the agent does it, was seen to
        // take no keyboard focus.
        WM_ACTIVATE if wparam.0 & 0xFFFF != 0 => activated(hwnd),
        WM_APP_FOCUS_ON_ACTIVATE => {
            // SAFETY: see above.
            if let Some(context) = unsafe { context_for(hwnd) }
                && let Err(error) = uia::raise_focused(&context.tree, hwnd)
            {
                eprintln!("mockapp: {error}");
            }
            return LRESULT(0);
        }
        WM_APP_ACTIVATE_ARMED => {
            // SAFETY: see above.
            if let Some(context) = unsafe { context_for(hwnd) } {
                for command in ARMED.with(std::cell::RefCell::take) {
                    if !apply(hwnd, context, command) {
                        return LRESULT(0);
                    }
                }
            }
            return LRESULT(0);
        }
        WM_APP_COMMAND_READY => {
            // SAFETY: see above.
            if let Some(context) = unsafe { context_for(hwnd) } {
                drain_commands(hwnd, context);
            }
            return LRESULT(0);
        }
        // The host window's destruction ends mockapp; a child window of
        // its class (`child-window`) going ends nothing.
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

/// The window `hwnd` was activated: the commands `on-activate` armed, and
/// the focused node's focus event when the fixture asks for it
/// (`focus_on_activate`), are posted to run once the activation's messages
/// are handled.
fn activated(hwnd: HWND) {
    let mut posted = Vec::new();
    if ARMED.with(|armed| !armed.borrow().is_empty()) {
        posted.push(WM_APP_ACTIVATE_ARMED);
    }
    // SAFETY: `hwnd` is a window `run` created, whose context was set
    // right after it was.
    if let Some(context) = unsafe { context_for(hwnd) }
        && context.focus_on_activate
        && context.backend == Some(Backend::Uia)
    {
        let contact = CONTACT.get();
        if contact == Contact::Made {
            posted.push(WM_APP_FOCUS_ON_ACTIVATE);
        } else {
            CONTACT.set(Contact::AwaitedByFocus);
        }
    }
    for message in posted {
        // SAFETY: posting a payload-free message to this window.
        unsafe {
            let _ = PostMessageW(Some(hwnd), message, WPARAM(0), LPARAM(0));
        }
    }
}

/// Whether a UIA client has reached this window's provider yet: a focus
/// event raised before one has goes nowhere, so the first activation's
/// waits for it, as an application's focus follows the client's contact.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Contact {
    /// No client yet.
    None,
    /// No client yet, and an activation's focus waits for one.
    AwaitedByFocus,
    /// A client has asked for the root provider.
    Made,
}

thread_local! {
    static CONTACT: std::cell::Cell<Contact> = const { std::cell::Cell::new(Contact::None) };
}

/// A client asked for `hwnd`'s root provider: raises the focus that waited
/// for it, once the answer has been returned.
fn client_contacted(hwnd: HWND) {
    if CONTACT.replace(Contact::Made) == Contact::AwaitedByFocus {
        // SAFETY: posting a payload-free message to this window.
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_FOCUS_ON_ACTIVATE, WPARAM(0), LPARAM(0));
        }
    }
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
        None => {}
        Some(Backend::Uia) => {
            // A window whose root provider fails (`fail-window-element`)
            // still says it has one to a request that wants no provider,
            // as UIA answers for a provider that works, so the window keeps
            // its UIA verdict while no client can make its element.
            if obj_id == UiaRootObjectId && wparam.0 == 0 && uia::window_element_fails(hwnd) {
                return LRESULT(0x1_0000);
            }
            if obj_id == UiaRootObjectId
                && let Ok(simple) = uia::root_provider(context.tree.clone(), hwnd)
            {
                // SAFETY: `simple` is a live provider for the root node.
                return unsafe { UiaReturnRawElementProvider(hwnd, wparam, lparam, &simple) };
            }
            if obj_id == OBJID_CLIENT.0 && context.msaa_client {
                let accessible: IAccessible = msaa::node_accessible(&context.tree, hwnd, 0);
                // SAFETY: `accessible` is a live provider for the root node.
                return unsafe { LresultFromObject(&IAccessible::IID, wparam, &accessible) };
            }
        }
        Some(Backend::Msaa) => {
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
    if matches!(command, Command::Quit) {
        // SAFETY: `hwnd` is this window's own live handle.
        let _ = unsafe { DestroyWindow(hwnd) };
        return false;
    }
    if let Command::Stall(ms, inside) = command {
        // Acknowledged on stdout as it begins and as it ends, so a test
        // waits for the stall itself rather than guessing when this
        // thread takes it; the end carries the time it ended.
        acknowledge("stall started");
        let started = std::time::Instant::now();
        let length = std::time::Duration::from_millis(ms);
        let mut open = true;
        if let Some((at, inner)) = inside {
            std::thread::sleep(std::time::Duration::from_millis(at).min(length));
            open = apply(hwnd, context, *inner);
        }
        std::thread::sleep(length.saturating_sub(started.elapsed()));
        acknowledge(&format!(
            "stall ended {}",
            verbatim_process::clock::now_us()
        ));
        return open;
    }
    if let Command::SetTitle(title) = command {
        set_title(hwnd, context, title);
        return true;
    }
    if let Command::OnActivate(armed) = command {
        ARMED.with(|list| list.borrow_mut().push(*armed));
        acknowledge("applied");
        return true;
    }
    if let Command::Slow(ms) = command {
        hits::set_delay(ms);
        acknowledge("applied");
        return true;
    }
    if let Command::SlowPatterns(ms) = command {
        hits::set_pattern_delay(ms);
        acknowledge("applied");
        return true;
    }
    if let Command::RefuseText(refuse) = command {
        uia::refuse_text(refuse);
        acknowledge("applied");
        return true;
    }
    if let Command::AnswerProperty(property, answer) = command {
        uia::answer_property(property, answer);
        acknowledge("applied");
        return true;
    }
    if let Command::AnswerAccRole(answer) = command {
        msaa::answer_acc_role(answer);
        acknowledge("applied");
        return true;
    }
    if let Command::Hold = command {
        hits::hold_next();
        acknowledge("applied");
        return true;
    }
    if let Command::HoldMessage(message) = command {
        match crate::held_message::hold(hwnd, message) {
            Ok(()) => acknowledge("applied"),
            Err(reason) => acknowledge(&format!("rejected: {reason}")),
        }
        return true;
    }
    if let Command::WindowFocus = command {
        // SAFETY: `hwnd` is this thread's own live window. The previous
        // focus window the call answers is not needed.
        let _ = unsafe { SetFocus(Some(hwnd)) };
        // SAFETY: reads this thread's focus window; always sound.
        if unsafe { GetFocus() } == hwnd {
            acknowledge("applied");
        } else {
            acknowledge("rejected: the window did not take the focus");
        }
        return true;
    }
    if let Command::Minimize = command {
        acknowledge(minimize(hwnd));
        return true;
    }
    if let Command::ThreadWindow = command {
        match thread_window() {
            Ok(window) => acknowledge(&format!("thread-window {window}")),
            Err(error) => acknowledge(&format!("rejected: {error}")),
        }
        return true;
    }
    if let Command::CloseThreadWindow(window) = command {
        match close_thread_window(window) {
            Ok(()) => acknowledge("applied"),
            Err(error) => acknowledge(&format!("rejected: {error}")),
        }
        return true;
    }
    let applied = match command {
        Command::ChildWindow => child_window(hwnd, context).map_err(|error| error.to_string()),
        Command::DestroyChildWindow => destroy_child_window(hwnd),
        command @ (Command::Focus(_)
        | Command::SetFocus(_)
        | Command::SetName(..)
        | Command::SetValue(..)
        | Command::SetRange(..)
        | Command::SetDescription(..)
        | Command::SetControllerFor(..)
        | Command::SetStates(..)
        | Command::Select(_)
        | Command::Caret(..)
        | Command::CaretEvent(_)
        | Command::ConsoleCaret(..)
        | Command::SystemCaret(_)
        | Command::SetText(..)
        | Command::StaleFocusOnLeft
        | Command::EditFocus
        | Command::ListViewFocus(_)
        | Command::ListViewDelete(_)
        | Command::TextChanged(_)
        | Command::Screen(..)
        | Command::Wrap(..)
        | Command::ActiveTextPosition(..)
        | Command::Notify(_)
        | Command::Stall(..)
        | Command::OnActivate(_)
        | Command::Island(_)
        | Command::Slow(_)
        | Command::SlowPatterns(_)
        | Command::Flood(..)
        | Command::RefuseText(_)
        | Command::FailWindowElement
        | Command::AnswerProperty(..)
        | Command::AnswerAccRole(_)
        | Command::AnswerParent(..)
        | Command::SlowParent(..)
        | Command::SlowAccParent(..)
        | Command::FailAccParent(_)
        | Command::Move(..)
        | Command::FailAccLocation(_)
        | Command::Recreate(_)
        | Command::ReportWindow(_)
        | Command::TakeRuntimeId(..)
        | Command::ShareRuntimeId(..)
        | Command::ReplaceItems(_)
        | Command::Disconnect(_)
        | Command::DisconnectAtFirstChild(_)
        | Command::FocusChild(..)
        | Command::SetTitle(_)
        | Command::ClientName(_)
        | Command::ClientIdentity
        | Command::FormClient
        | Command::DisableClient
        | Command::AccFocusWindow(_)
        | Command::AccFocusStepwise
        | Command::ThreadWindow
        | Command::CloseThreadWindow(_)
        | Command::ChildClientIdentity
        | Command::WindowFocus
        | Command::Minimize
        | Command::Hold
        | Command::HoldMessage(_)
        | Command::Release
        | Command::AwaitAdvised(..)
        | Command::AwaitAdvisedAtLeast(..)
        | Command::Quit
        | Command::Unrecognized(_)) => apply_to_tree(hwnd, context, command),
    };
    // Acknowledged once it has taken effect, events raised, so a test
    // that waits for the line knows; a command that cannot be applied,
    // such as one naming a node the fixture lacks, says why instead.
    match applied {
        Ok(()) => acknowledge("applied"),
        Err(reason) => acknowledge(&format!("rejected: {reason}")),
    }
    true
}

/// Minimizes `hwnd`, this thread's own window, without activating another
/// (`minimize`), and answers its acknowledgement.
fn minimize(hwnd: HWND) -> &'static str {
    // SAFETY: `hwnd` is this thread's own live window; the answer, the
    // window's earlier visibility, is not needed.
    let _ = unsafe { ShowWindow(hwnd, SW_SHOWMINNOACTIVE) };
    // SAFETY: reads `hwnd`'s state; always sound.
    if unsafe { IsIconic(hwnd) }.as_bool() {
        "applied"
    } else {
        "rejected: the window was not minimized"
    }
}

/// Applies `command`, one that acts on a scripted tree, to the window's
/// tree through its backend, or, for `island`, to the `uia_window` child
/// window's tree.
fn apply_to_tree(hwnd: HWND, context: &WindowContext, command: Command) -> Result<(), String> {
    match command {
        Command::Unrecognized(line) => Err(format!("unrecognized command: {line}")),
        Command::Island(command) => match (context.backend, crate::uia_window::island()) {
            (Some(Backend::Uia), Some((tree, island))) => {
                uia::apply_command(tree, island, *command)
            }
            _ => Err("island needs the UIA backend and a uia_window child window".to_owned()),
        },
        command @ (Command::Focus(_)
        | Command::SetFocus(_)
        | Command::SetName(..)
        | Command::SetValue(..)
        | Command::SetRange(..)
        | Command::SetDescription(..)
        | Command::SetControllerFor(..)
        | Command::SetStates(..)
        | Command::Select(_)
        | Command::Caret(..)
        | Command::CaretEvent(_)
        | Command::ConsoleCaret(..)
        | Command::SystemCaret(_)
        | Command::SetText(..)
        | Command::StaleFocusOnLeft
        | Command::EditFocus
        | Command::ListViewFocus(_)
        | Command::ListViewDelete(_)
        | Command::TextChanged(_)
        | Command::Screen(..)
        | Command::Wrap(..)
        | Command::ActiveTextPosition(..)
        | Command::Notify(_)
        | Command::Stall(..)
        | Command::OnActivate(_)
        | Command::Slow(_)
        | Command::SlowPatterns(_)
        | Command::Flood(..)
        | Command::RefuseText(_)
        | Command::FailWindowElement
        | Command::AnswerProperty(..)
        | Command::AnswerAccRole(_)
        | Command::AnswerParent(..)
        | Command::SlowParent(..)
        | Command::SlowAccParent(..)
        | Command::FailAccParent(_)
        | Command::Move(..)
        | Command::FailAccLocation(_)
        | Command::Recreate(_)
        | Command::ReportWindow(_)
        | Command::TakeRuntimeId(..)
        | Command::ShareRuntimeId(..)
        | Command::ReplaceItems(_)
        | Command::Disconnect(_)
        | Command::DisconnectAtFirstChild(_)
        | Command::FocusChild(..)
        | Command::SetTitle(_)
        | Command::ClientName(_)
        | Command::ClientIdentity
        | Command::FormClient
        | Command::DisableClient
        | Command::AccFocusWindow(_)
        | Command::AccFocusStepwise
        | Command::ChildWindow
        | Command::DestroyChildWindow
        | Command::ThreadWindow
        | Command::CloseThreadWindow(_)
        | Command::ChildClientIdentity
        | Command::WindowFocus
        | Command::Minimize
        | Command::Hold
        | Command::HoldMessage(_)
        | Command::Release
        | Command::AwaitAdvised(..)
        | Command::AwaitAdvisedAtLeast(..)
        | Command::Quit) => match context.backend {
            Some(Backend::Uia) => uia::apply_command(&context.tree, hwnd, command),
            Some(Backend::Msaa) => msaa::apply_command(&context.tree, hwnd, command),
            None => Err("a plain Win32 window has no scripted tree".to_owned()),
        },
    }
}

/// `child-window`: a hidden child window of `hwnd`, of its class, whose
/// window procedure finds `context` as the host's does, so it answers
/// `WM_GETOBJECT` as the host does.
fn child_window(hwnd: HWND, context: &'static WindowContext) -> windows::core::Result<()> {
    let mut class = [0u16; 256];
    // SAFETY: `hwnd` is this thread's live window; the buffer outlives the
    // call, which writes at most its length.
    let length = unsafe { GetClassNameW(hwnd, &mut class) };
    if length == 0 {
        return Err(windows::core::Error::from_thread());
    }
    // SAFETY: retrieves this module's own instance handle; always sound.
    let hinstance = unsafe { GetModuleHandleW(None) }?;
    // SAFETY: `class` holds the host's registered class name, NUL-ended by
    // the call above; the parent is this thread's live window.
    let child = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class.as_ptr()),
            PCWSTR::null(),
            WS_CHILD,
            0,
            0,
            10,
            10,
            Some(hwnd),
            None::<HMENU>,
            Some(hinstance.into()),
            None,
        )
    }?;
    // SAFETY: `child` is the window just created on this thread; `context`
    // is the host's leaked context, live for the process's lifetime.
    unsafe {
        SetWindowLongPtrW(child, GWLP_USERDATA, std::ptr::from_ref(context) as isize);
    }
    Ok(())
}

/// `destroy-child-window`: destroys the child window of `hwnd`'s class that
/// `child-window` made, on this thread, which owns it.
fn destroy_child_window(hwnd: HWND) -> Result<(), String> {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowExW;
    let mut class = [0u16; 256];
    // SAFETY: `hwnd` is this thread's live window; the buffer outlives the
    // call, which writes at most its length.
    let length = unsafe { GetClassNameW(hwnd, &mut class) };
    if length == 0 {
        return Err(windows::core::Error::from_thread().to_string());
    }
    // SAFETY: a local search of `hwnd`'s children by the class name the
    // call above wrote, NUL-ended.
    let child = unsafe { FindWindowExW(Some(hwnd), None, PCWSTR(class.as_ptr()), PCWSTR::null()) }
        .map_err(|_| "there is no child window".to_owned())?;
    // SAFETY: `child` was made on this thread, as a child of `hwnd`.
    unsafe { DestroyWindow(child) }.map_err(|error| format!("destroying the child window: {error}"))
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

/// Waits on the window thread until `until`, answering its messages
/// meanwhile, as an application's message loop does between two pieces
/// of its work: every message but mockapp's own posted ones (`WM_APP` up
/// to the registered messages), which stay queued for the message loop, so
/// a command is never applied inside another. A high-resolution timer ends
/// the wait, finer than the system's clock tick.
pub(crate) fn wait_pumping(until: std::time::Instant) -> windows::core::Result<()> {
    use windows::Win32::Foundation::{CloseHandle, WAIT_FAILED};
    use windows::Win32::System::Threading::{
        CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, INFINITE, SetWaitableTimer,
        TIMER_ALL_ACCESS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        MSG_WAIT_FOR_MULTIPLE_OBJECTS_EX_FLAGS, MsgWaitForMultipleObjectsEx, PM_REMOVE,
        PeekMessageW, QS_ALLINPUT,
    };
    // SAFETY: an unnamed timer with default security; the handle is closed
    // below.
    let timer = unsafe {
        CreateWaitableTimerExW(
            None,
            PCWSTR::null(),
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS.0,
        )
    }?;
    let waited = (|| loop {
        let mut msg = MSG::default();
        // Registered messages start at 0xC000, past the `WM_APP` range.
        for (low, high) in [(0, WM_APP - 1), (0xC000, u32::MAX)] {
            // SAFETY: `msg` outlives the call, which writes it.
            while unsafe { PeekMessageW(&raw mut msg, None, low, high, PM_REMOVE) }.as_bool() {
                // SAFETY: `msg` was filled by `PeekMessageW` just above.
                let _ = unsafe { TranslateMessage(&raw const msg) };
                // SAFETY: as above.
                unsafe { DispatchMessageW(&raw const msg) };
            }
        }
        let left = until.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        // Relative due times are negative, in 100-nanosecond units.
        let due = -i64::try_from(left.as_nanos() / 100)
            .unwrap_or(i64::MAX)
            .max(1);
        // SAFETY: `timer` is the live timer made above; `due` outlives the
        // call.
        unsafe { SetWaitableTimer(timer, &raw const due, 0, None, None, false) }?;
        // SAFETY: `timer` is live for the call.
        let woke = unsafe {
            MsgWaitForMultipleObjectsEx(
                Some(&[timer]),
                INFINITE,
                QS_ALLINPUT,
                MSG_WAIT_FOR_MULTIPLE_OBJECTS_EX_FLAGS(0),
            )
        };
        if woke == WAIT_FAILED {
            return Err(windows::core::Error::from_thread());
        }
    })();
    // SAFETY: the timer made above, closed once.
    let _ = unsafe { CloseHandle(timer) };
    waited
}

/// Brackets a provider call that `command` makes late or fails with two
/// lines on stdout, `<command> started <us>` and `<command> ended <us>`,
/// each with the time in microseconds since the Unix epoch on the run's
/// clock, and blocks the calling thread, the window thread, for `ms`
/// milliseconds between them, so a test waits for the call itself.
pub(crate) fn announce_call(command: &str, ms: u64) {
    acknowledge(&format!(
        "{command} started {}",
        verbatim_process::clock::now_us()
    ));
    if ms > 0 {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
    acknowledge(&format!(
        "{command} ended {}",
        verbatim_process::clock::now_us()
    ));
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// `set-title <text>`: the window's text becomes `title`, and the root
/// node's name with it, acknowledged.
fn set_title(hwnd: HWND, context: &WindowContext, title: String) {
    let wide = to_wide(&title);
    // SAFETY: `hwnd` is this window's own live handle and `wide` a
    // live, NUL-terminated buffer for the call.
    let renamed = unsafe { SetWindowTextW(hwnd, PCWSTR(wide.as_ptr())) };
    // The root node, the window's own element, is named by its title,
    // as a UIA window's name follows its window text; no event is
    // raised, as none speaks for a window's rename.
    if let Some(root) = context
        .tree
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .nodes
        .first_mut()
    {
        root.name = Some(title);
    }
    acknowledge(&match renamed {
        Ok(()) => "applied".to_owned(),
        Err(error) => format!("rejected: {error}"),
    });
}
