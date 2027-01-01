//! The guardian's hidden top-level window and its one wait
//! (ADR 0010, "The guardian"), and the system calls
//! the guardian makes once: the screen reader flag, the
//! console's control handler, the clock it judges hangs by and NVDA's
//! message box.
//!
//! The window is top-level, not message-only, because a message-only
//! window "does not receive broadcast messages" (Window Features): it is
//! told the session's end and the system's resume. Its procedure answers
//! `WM_QUERYENDSESSION` yes and queues what each message says for the
//! guardian's loop, which takes them after its wait; the one message it
//! acts on itself is a confirmed end of the session, since "the session can
//! end any time after all applications have returned from processing this
//! message" (`WM_ENDSESSION`).

use std::cell::{Cell, RefCell};
use std::io;
use std::marker::PhantomData;
use std::os::windows::io::AsRawHandle;
use std::sync::OnceLock;
use std::time::Duration;

use windows::Win32::Foundation::{
    HANDLE, HWND, LPARAM, LRESULT, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, ENDSESSION_CLOSEAPP, MB_OK,
    MSG, MWMO_INPUTAVAILABLE, MessageBoxW, MsgWaitForMultipleObjectsEx, PBT_APMRESUMEAUTOMATIC,
    PM_REMOVE, PeekMessageW, QS_ALLINPUT, RegisterClassW, SPI_SETSCREENREADER, SPIF_SENDCHANGE,
    SPIF_UPDATEINIFILE, SystemParametersInfoW, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_ENDSESSION, WM_POWERBROADCAST, WM_QUERYENDSESSION, WNDCLASSW,
};
use windows::core::{BOOL, HSTRING, w};

use verbatim_process::job::ProcessHandle;
use verbatim_recording::recorder::Recorder;
use verbatim_win32::signal::Signal;
use verbatim_win32::values::win32_error;
use verbatim_windows_calls::api::passed::ReaderFlagApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded};

/// A handle the guardian's wait waits on, borrowed for one wait.
#[derive(Clone, Copy, Debug)]
pub struct Waitable<'a> {
    handle: HANDLE,
    _borrowed: PhantomData<&'a ()>,
}

impl<'a> Waitable<'a> {
    /// A handle the caller holds.
    #[must_use]
    pub fn of(handle: &'a impl AsRawHandle) -> Self {
        Self {
            handle: HANDLE(handle.as_raw_handle()),
            _borrowed: PhantomData,
        }
    }

    /// An event.
    #[must_use]
    pub fn signal(signal: &'a Signal) -> Self {
        Self::of(signal.handle())
    }

    /// A process.
    #[must_use]
    pub fn process(process: &'a ProcessHandle) -> Self {
        Self::of(process.handle())
    }
}

/// What a message to the guardian's window says, queued for its loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionMessage {
    /// `WM_QUERYENDSESSION`, answered yes: the session may end.
    QueryEnd,
    /// `WM_ENDSESSION` with `ENDSESSION_CLOSEAPP`: Restart Manager is
    /// closing the guardian.
    CloseApp,
    /// `WM_ENDSESSION` with `wParam` false: the end was cancelled.
    Cancelled,
    /// `PBT_APMRESUMEAUTOMATIC`: the system resumed from sleep.
    Resumed,
}

/// What the guardian's wait returned for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Woken {
    /// The handle at this place in the list was signalled.
    Handle(usize),
    /// A message came.
    Message,
    /// The time ran out.
    Timeout,
}

/// The most handles one wait takes: `MAXIMUM_WAIT_OBJECTS` less the one
/// the message queue takes.
pub const MOST_WAITED: usize = 63;

thread_local! {
    /// What the window's procedure was told, for the loop to take.
    static TOLD: RefCell<Vec<SessionMessage>> = const { RefCell::new(Vec::new()) };
    /// What a confirmed end of the session runs, inside the procedure.
    static ON_END: Cell<Option<fn() -> !>> = const { Cell::new(None) };
}

/// The guardian's hidden top-level window, on the thread that made it,
/// which is the one its messages and its wait run on.
#[derive(Debug)]
pub struct GuardianWindow {
    window: HWND,
    /// The window and its queue belong to this thread.
    _thread: PhantomData<*const ()>,
}

impl GuardianWindow {
    /// Makes the window on this thread. `on_end` runs inside its procedure
    /// at a confirmed end of the session, and never returns, as the session
    /// may end the moment the procedure does: it clears the screen reader
    /// flag, writes the recording's `stopped` line and the log's last lines,
    /// and ends the process. The log's wait is bounded well within the 5
    /// seconds Windows gives the message (`verbatim_process_record::log::finish`).
    ///
    /// # Errors
    ///
    /// The error of a class or a window that cannot be made.
    pub fn create(on_end: fn() -> !) -> io::Result<Self> {
        ON_END.with(|slot| slot.set(Some(on_end)));
        // SAFETY: this executable's module handle.
        let instance = unsafe { GetModuleHandleW(None) }.map_err(win32_error)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance.into(),
            lpszClassName: w!("VerbatimGuardian"),
            ..WNDCLASSW::default()
        };
        // SAFETY: the class names a static string and a procedure that
        // lives for the process; registering it twice fails harmlessly,
        // and the window's creation below says whether it exists.
        let _ = unsafe { RegisterClassW(&raw const class) };
        // SAFETY: a hidden top-level window of that class, with no parent,
        // menu or creation data.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("VerbatimGuardian"),
                w!("Verbatim guardian"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                None,
            )
        }
        .map_err(win32_error)?;
        Ok(Self {
            window,
            _thread: PhantomData,
        })
    }

    /// Waits for one of `handles`, a message, or the time it is `due` by
    /// [`unbiased_now`], with `MsgWaitForMultipleObjectsEx`. It works out its own
    /// length, so that none comes from a time read before something that took long.
    ///
    /// # Errors
    ///
    /// The wait's or the clock's error, or more handles than one wait takes; an abandoned
    /// result, which only a mutex gives, is an error too.
    pub fn wait(&self, handles: &[Waitable<'_>], due: Option<Duration>) -> io::Result<Woken> {
        if handles.len() > MOST_WAITED {
            return Err(io::Error::other("more handles than one wait takes"));
        }
        let raw: Vec<HANDLE> = handles.iter().map(|waitable| waitable.handle).collect();
        let limit = match due {
            None => u32::MAX,
            Some(due) => {
                let left = due.saturating_sub(unbiased_now()?);
                u32::try_from(left.as_millis()).unwrap_or(u32::MAX - 1)
            }
        };
        // SAFETY: handles the caller holds for the wait's length.
        let waited = unsafe {
            MsgWaitForMultipleObjectsEx(Some(&raw), limit, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        let count = u32::try_from(raw.len()).unwrap_or(u32::MAX);
        let index = waited.0.wrapping_sub(WAIT_OBJECT_0.0);
        if waited == WAIT_TIMEOUT {
            Ok(Woken::Timeout)
        } else if waited == WAIT_FAILED {
            Err(io::Error::last_os_error())
        } else if index < count {
            Ok(Woken::Handle(verbatim_win32::values::usize_from(index)))
        } else if index == count {
            Ok(Woken::Message)
        } else {
            Err(io::Error::other(format!("a wait's result {}", waited.0)))
        }
    }

    /// Dispatches every message waiting, and gives what the window was
    /// told, in order.
    #[must_use]
    pub fn messages(&self) -> Vec<SessionMessage> {
        let mut message = MSG::default();
        // SAFETY: this thread's own queue; each message is dispatched as
        // taken.
        while unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            // SAFETY: a message just taken from this thread's queue.
            let _ = unsafe { TranslateMessage(&raw const message) };
            // SAFETY: as above.
            unsafe { DispatchMessageW(&raw const message) };
        }
        TOLD.with(|told| std::mem::take(&mut *told.borrow_mut()))
    }

    /// The window, for a test that sends it what Windows would.
    #[must_use]
    pub fn handle_value(&self) -> usize {
        self.window.0.expose_provenance()
    }
}

impl Drop for GuardianWindow {
    fn drop(&mut self) {
        // SAFETY: the window this value made, on its own thread.
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

/// The window's procedure.
unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let tell = |said: SessionMessage| TOLD.with(|told| told.borrow_mut().push(said));
    match message {
        WM_QUERYENDSESSION => {
            tell(SessionMessage::QueryEnd);
            return LRESULT(1);
        }
        WM_ENDSESSION => {
            if wparam.0 == 0 {
                tell(SessionMessage::Cancelled);
            // `lParam` is tested bit-wise, as the page says.
            } else if u32::try_from(lparam.0).unwrap_or(0) & ENDSESSION_CLOSEAPP != 0 {
                tell(SessionMessage::CloseApp);
            } else if let Some(on_end) = ON_END.with(Cell::get) {
                on_end();
            }
            return LRESULT(0);
        }
        WM_POWERBROADCAST if wparam.0 == usize::try_from(PBT_APMRESUMEAUTOMATIC).unwrap_or(0) => {
            tell(SessionMessage::Resumed);
            return LRESULT(1);
        }
        _ => {}
    }
    // SAFETY: the arguments this procedure was called with.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// Sets or clears Windows' screen reader flag, saving it in the user's
/// profile and telling every window, as NVDA does: a line of `recorder`.
///
/// # Errors
///
/// The call's error.
pub fn set_screen_reader_flag(on: bool, recorder: &'static Recorder) -> io::Result<()> {
    Recorded::new(RawFlag, recorder).set(on)
}

/// The flag's live call.
struct RawFlag;

impl Misses for RawFlag {
    type Miss = std::convert::Infallible;
}

impl Live for RawFlag {}

impl ReaderFlagApi for RawFlag {
    fn set(&mut self, on: bool) -> io::Result<()> {
        // SAFETY: `SPI_SETSCREENREADER` takes its value in `uiParam` and no
        // pointer.
        unsafe {
            SystemParametersInfoW(
                SPI_SETSCREENREADER,
                u32::from(on),
                None,
                SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            )
        }
        .map_err(win32_error)
    }
}

/// The interrupt time, which leaves out sleep and hibernation, as the
/// guardian's judgement times its reads (ADR 0010, "The guardian").
///
/// # Errors
///
/// The read's failure, which the page gives only for a null pointer.
pub fn unbiased_now() -> io::Result<Duration> {
    let mut ticks = 0u64;
    // SAFETY: `ticks` is a local the call fills.
    unsafe { QueryUnbiasedInterruptTime(&raw mut ticks) }
        .ok()
        .map_err(win32_error)?;
    // 100-nanosecond units.
    Ok(Duration::from_nanos(ticks.saturating_mul(100)))
}

/// Shows a modal message box with no owner, and returns once it is
/// dismissed.
pub fn show_message(text: &str, title: &str) {
    // SAFETY: borrowed strings that outlive the call.
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(title), MB_OK) };
}

/// What the console's control handler runs.
static ON_CONSOLE: OnceLock<fn()> = OnceLock::new();

/// Runs `on_close` when the console's Control+C, Control+Break or close
/// reaches this process, before its usual handling ends it.
///
/// # Errors
///
/// The call's error.
pub fn on_console_close(on_close: fn()) -> io::Result<()> {
    if ON_CONSOLE.set(on_close).is_err() {
        return Err(io::Error::other("the console's handler is set already"));
    }
    // SAFETY: a handler of the routine's signature that lives for the
    // process.
    unsafe { SetConsoleCtrlHandler(Some(console_control), true) }.map_err(win32_error)
}

unsafe extern "system" fn console_control(_event: u32) -> BOOL {
    if let Some(on_close) = ON_CONSOLE.get() {
        on_close();
    }
    false.into()
}
