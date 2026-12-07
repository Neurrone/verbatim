//! `WinEvent` hooks as they deliver: every event asked for, unfiltered, on
//! one thread running a message loop. Verbatim's hook code in `verbatim-ia2`
//! filters and normalizes, which a recording of what an application raises
//! must not.

use std::cell::RefCell;
use std::sync::mpsc;
use std::thread;

use verbatim_process::scheduling::{ThreadPriority, prioritize_current_thread};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::DataExchange::AddClipboardFormatListener;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG, TranslateMessage,
    WINDOW_EX_STYLE, WINDOW_STYLE, WINEVENT_OUTOFCONTEXT, WM_CLIPBOARDUPDATE,
};
use windows::core::w;

/// The events one hook asks for.
#[derive(Clone, Copy, Debug)]
pub struct Hook {
    /// The first event.
    pub first: u32,
    /// The last event.
    pub last: u32,
    /// The process, 0 for every one.
    pub pid: u32,
}

/// One `WinEvent` as its hook delivers it.
#[derive(Clone, Copy, Debug)]
pub struct RawEvent {
    /// The place of the hook in what was asked for.
    pub hook: usize,
    /// The raw event id.
    pub event: u32,
    /// `hwnd`.
    pub hwnd: isize,
    /// `idObject`.
    pub object: i32,
    /// `idChild`.
    pub child: i32,
    /// The thread that raised it.
    pub thread: u32,
    /// When Windows raised it, on `GetTickCount`'s clock.
    pub time: u32,
}

/// What the hook thread hears.
#[derive(Clone, Copy, Debug)]
pub enum Heard {
    /// A `WinEvent`.
    Event(RawEvent),
    /// The clipboard changed.
    Clipboard,
}

/// What the hook thread does with each: it must not block.
pub type Sink = Box<dyn Fn(Heard)>;

/// This thread's hooks, in the order asked for, with its sink.
struct Thread {
    hooks: Vec<isize>,
    sink: Sink,
}

thread_local! {
    static THREAD: RefCell<Option<Thread>> = const { RefCell::new(None) };
}

fn tell(heard: impl FnOnce(&Thread) -> Option<Heard>) {
    THREAD.with_borrow(|thread| {
        if let Some(thread) = thread
            && let Some(heard) = heard(thread)
        {
            (thread.sink)(heard);
        }
    });
}

/// The `WINEVENTPROC` every hook delivers to.
unsafe extern "system" fn deliver(
    hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    thread: u32,
    time: u32,
) {
    tell(|here| {
        let mut hooks = here.hooks.iter();
        Some(Heard::Event(RawEvent {
            hook: hooks.position(|one| *one == hook.0.expose_provenance().cast_signed())?,
            event,
            hwnd: hwnd.0.expose_provenance().cast_signed(),
            object,
            child,
            thread,
            time,
        }))
    });
}

fn install(hook: &Hook) -> Result<isize, String> {
    // SAFETY: a null module and the out-of-context flag are the documented
    // combination for a hook whose proc is in this process; `deliver` has
    // the required signature.
    let installed = unsafe {
        SetWinEventHook(
            hook.first,
            hook.last,
            None,
            Some(deliver),
            hook.pid,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    if installed.is_invalid() {
        return Err(format!("SetWinEventHook refused {hook:X?}"));
    }
    Ok(installed.0.expose_provenance().cast_signed())
}

/// Asks for the clipboard's changes, which are posted to this thread.
fn watch_clipboard() -> windows::core::Result<()> {
    // SAFETY: a message-only window of a system class, whose name outlives
    // the call.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
    }?;
    // SAFETY: the window just created.
    unsafe { AddClipboardFormatListener(window) }
}

/// Starts a thread at `priority` with these hooks, and the clipboard's
/// changes for `clipboard`, delivering to the sink `make_sink` builds there.
/// Returns once all are in; the thread runs until the process ends.
///
/// # Errors
///
/// Returns a message if the thread cannot start, its priority is refused,
/// or a hook is refused.
pub fn spawn_hook_thread(
    priority: ThreadPriority,
    hooks: Vec<Hook>,
    clipboard: bool,
    make_sink: impl FnOnce() -> Sink + Send + 'static,
) -> Result<(), String> {
    let (hooked, wait) = mpsc::channel();
    let run = move || {
        let installed = prioritize_current_thread(priority)
            .map_err(|error| format!("the WinEvent thread's priority was refused: {error}"))
            .and_then(|()| hooks.iter().map(install).collect::<Result<Vec<_>, _>>())
            .and_then(|hooks| {
                if clipboard {
                    watch_clipboard()
                        .map_err(|error| format!("the clipboard cannot be watched: {error}"))?;
                }
                Ok(hooks)
            });
        let hooks = match installed {
            Ok(hooks) => hooks,
            Err(error) => {
                let _ = hooked.send(Err(error));
                return;
            }
        };
        let sink = make_sink();
        // The hooks deliver only from the loop below.
        THREAD.set(Some(Thread { hooks, sink }));
        let _ = hooked.send(Ok(()));
        let mut message = MSG::default();
        // SAFETY: a local out-parameter; the loop only pumps this thread's
        // own queue.
        while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.as_bool() {
            if message.message == WM_CLIPBOARDUPDATE {
                tell(|_| Some(Heard::Clipboard));
            }
            // SAFETY: the message just retrieved.
            let _ = unsafe { TranslateMessage(&raw const message) };
            // SAFETY: as above.
            unsafe { DispatchMessageW(&raw const message) };
        }
    };
    thread::Builder::new()
        .name("verbatim-capture-winevent".to_owned())
        .spawn(run)
        .map_err(|error| format!("could not start the WinEvent thread: {error}"))?;
    #[expect(
        clippy::map_err_ignore,
        reason = "a failed receive says only that the thread ended, which the message names"
    )]
    let hooked = wait
        .recv()
        .map_err(|_| "the WinEvent thread ended before it hooked".to_owned());
    hooked?
}
