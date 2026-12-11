//! The facts of windows and processes, composed from Windows' raw answers
//! (`docs/design/recording.md`, section 3.1): the raw half makes each call
//! of [`RawWindows`] and decides nothing, and these functions decide what
//! the answers mean, for the readers' [`Windows`] and Core's shell alike,
//! live and in the replay.

use verbatim_model::peer::window::ServingProcess;
use verbatim_model::peer::{AppName, ProcessKey, ProcessRun, Program, ProviderAnswer, ThreadId};
use verbatim_raw::api::Missed;

use verbatim_model::{Pid, WindowHandle};

use crate::platform::{
    Ancestor, CallError, PlainFacts, PlainRead, Style, ThreadWindows, WindowFacts, Windows,
};

/// The class of a console window, whose provider is its console host.
pub const CONSOLE_WINDOW_CLASS: &str = "ConsoleWindowClass";

/// `WS_VISIBLE`.
const VISIBLE: isize = 0x1000_0000;
/// `WS_DISABLED`.
const DISABLED: isize = 0x0800_0000;
/// `WS_EX_TOPMOST`.
const TOPMOST: u32 = 0x0000_0008;

/// `E_ACCESSDENIED`: Windows will not let this process open another.
pub const E_ACCESSDENIED: i32 = 0x8007_0005_u32.cast_signed();
/// `ERROR_INVALID_PARAMETER` as an `HRESULT`: `OpenProcess`'s answer for
/// an id no process holds.
const INVALID_PARAMETER: i32 = 0x8007_0057_u32.cast_signed();
/// `STILL_ACTIVE`, the exit code of a process that runs.
const STILL_ACTIVE: u32 = 259;

/// `ERROR_TIMEOUT`.
const ERROR_TIMEOUT: u32 = 1460;
/// `ERROR_INVALID_WINDOW_HANDLE`.
const ERROR_INVALID_WINDOW_HANDLE: u32 = 1400;
/// What a window with a native UI Automation provider answers the raw
/// probe's `WM_GETOBJECT`.
const PROVIDER_ANSWER: i64 = 0x1_0000;

/// Windows' reads of windows and processes, each one call that sends no
/// application a message, answered raw: the raw half makes each and
/// decides nothing, and a recording holds each.
#[expect(
    clippy::missing_errors_doc,
    reason = "every read misses alike, as `Miss` says"
)]
pub trait RawWindows {
    /// What a read that cannot be answered gives: nothing a live read can,
    /// and the replay's miss.
    type Miss;

    /// `IsWindow`.
    fn exists(&mut self, window: WindowHandle) -> Result<bool, Self::Miss>;
    /// `GetClassNameW`'s text, empty when it gives none.
    fn class_name(&mut self, window: WindowHandle) -> Result<String, Self::Miss>;
    /// `GetWindowThreadProcessId`: the owning thread and process, zeros for
    /// no window.
    fn owner(&mut self, window: WindowHandle) -> Result<(u32, u32), Self::Miss>;
    /// The console host serving console client `client`, `None` when it
    /// cannot be read.
    fn console_host(&mut self, client: u32) -> Result<Option<u32>, Self::Miss>;
    /// `IsWindowVisible`.
    fn visible(&mut self, window: WindowHandle) -> Result<bool, Self::Miss>;
    /// `GetWindowLongW(GWL_EXSTYLE)`.
    fn ex_style(&mut self, window: WindowHandle) -> Result<u32, Self::Miss>;
    /// `GetWindowLongPtrW(GWL_STYLE)`.
    fn style(&mut self, window: WindowHandle) -> Result<isize, Self::Miss>;
    /// `InternalGetWindowText`'s text.
    fn text(&mut self, window: WindowHandle) -> Result<String, Self::Miss>;
    /// `GetAncestor`, 0 for none.
    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Result<isize, Self::Miss>;
    /// `GetDesktopWindow`.
    fn desktop(&mut self) -> Result<isize, Self::Miss>;
    /// `GetForegroundWindow`, 0 for none.
    fn foreground(&mut self) -> Result<isize, Self::Miss>;
    /// `GetGUIThreadInfo` of thread `thread`, 0 being the foreground
    /// thread: its active and focus windows, 0 for none, or `None` when the
    /// call failed.
    fn gui_thread(&mut self, thread: u32) -> Result<Option<(isize, isize)>, Self::Miss>;
    /// `GhostWindowFromHungWindow`, 0 for none.
    fn ghost_of(&mut self, window: WindowHandle) -> Result<isize, Self::Miss>;
    /// `HungWindowFromGhostWindow`, 0 for none.
    fn hung_of_ghost(&mut self, window: WindowHandle) -> Result<isize, Self::Miss>;
    /// `IsHungAppWindow`.
    fn hung_app(&mut self, window: WindowHandle) -> Result<bool, Self::Miss>;
    /// Process `pid` as Windows answers it, opened for limited query.
    fn process(&mut self, pid: Pid) -> Result<ProcessRaw, Self::Miss>;
}

/// What Windows answered of a process: the open's failure code, or, once
/// open, its exit code, creation time and image, each read or its code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcessRaw {
    /// `OpenProcess` failed with this `HRESULT`.
    Unopened(i32),
    /// It opened.
    Opened {
        /// `GetExitCodeProcess`'s code, or its failure.
        exit: Result<u32, i32>,
        /// `GetProcessTimes`'s creation time, in 100 ns, or its failure.
        created: Result<u64, i32>,
        /// `QueryFullProcessImageNameW`'s path, or its failure.
        image: Result<String, i32>,
    },
}

/// A process as read: the one rule of what a raw read says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcessState {
    /// It runs.
    Running {
        /// When Windows says it was created, in its own count of 100 ns.
        created: u64,
        /// Its executable's full path.
        image: String,
    },
    /// Windows lets this process not open it.
    Refused,
    /// No process has the id, or it has exited.
    Ended,
    /// A call failed with this code, which says nothing of whether it runs.
    Failed(i32),
}

/// What `raw` says of a process.
#[must_use]
pub fn process_state(raw: ProcessRaw) -> ProcessState {
    match raw {
        ProcessRaw::Unopened(E_ACCESSDENIED) => ProcessState::Refused,
        ProcessRaw::Unopened(INVALID_PARAMETER) => ProcessState::Ended,
        ProcessRaw::Unopened(code) => ProcessState::Failed(code),
        ProcessRaw::Opened {
            exit,
            created,
            image,
        } => match exit {
            Err(code) => ProcessState::Failed(code),
            Ok(exit) if exit != STILL_ACTIVE => ProcessState::Ended,
            Ok(_) => match created {
                Err(code) => ProcessState::Failed(code),
                Ok(created) => match image {
                    Ok(image) => ProcessState::Running { created, image },
                    Err(code) => ProcessState::Failed(code),
                },
            },
        },
    }
}

/// The name an executable's path gives its program: the file's name,
/// lowercase, without `.exe`.
#[must_use]
pub fn identity(image: &str) -> String {
    let file = image.rsplit('\\').next().unwrap_or(image).to_lowercase();
    match file.strip_suffix(".exe") {
        Some(stem) => stem.to_owned(),
        None => file,
    }
}

/// The program process `pid` runs, as Core and the readers name it: its
/// run and name; one Windows will not let this process open, or whose read
/// failed, is told as one whose facts are not read, never as ended
/// (Claude, 2026-12-07). `None` for a process that has ended.
///
/// # Errors
///
/// A read's miss.
pub fn program<R: RawWindows>(reads: &mut R, pid: Pid) -> Result<Option<Program>, R::Miss> {
    let unopenable = Program {
        key: ProcessKey::Unopenable(pid),
        name: AppName::NotRead,
    };
    Ok(match process_state(reads.process(pid)?) {
        ProcessState::Running { created, image } => Some(Program {
            key: ProcessKey::Run(ProcessRun { pid, created }),
            name: AppName::of(&identity(&image)),
        }),
        ProcessState::Refused => Some(unopenable),
        ProcessState::Failed(code) => {
            tracing::warn!(pid = pid.0, code, "a process could not be read");
            Some(unopenable)
        }
        ProcessState::Ended => None,
    })
}

pub use verbatim_raw::api::uia::Probe as ProbeRaw;

/// What a raw probe found, the one rule over its raw answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probed {
    /// The window answered exactly the provider's answer.
    Provider,
    /// The window answered something else.
    Answered(i64),
    /// The window did not answer in time, or Windows judged it hung.
    TimedOut,
    /// The window, or its thread, is gone.
    Gone,
    /// The message failed with this Win32 error, or with none set (0).
    Failed(u32),
}

/// What a sent probe found.
#[must_use]
pub fn probed(sent: bool, answer: i64, last_error: u32) -> Probed {
    if sent {
        return if answer == PROVIDER_ANSWER {
            Probed::Provider
        } else {
            Probed::Answered(answer)
        };
    }
    match last_error {
        ERROR_TIMEOUT => Probed::TimedOut,
        ERROR_INVALID_WINDOW_HANDLE => Probed::Gone,
        other => Probed::Failed(other),
    }
}

/// What a probe of a window says of its provider.
///
/// # Errors
///
/// [`CallError::Gone`] for a window gone, [`CallError::Refused`] for a
/// probe the gate refused.
pub fn provider(raw: ProbeRaw) -> Result<ProviderAnswer, CallError> {
    let (sent, answer, last_error) = match raw {
        ProbeRaw::Sent {
            sent,
            answer,
            last_error,
        } => (sent, answer, last_error),
        ProbeRaw::Refused => return Err(CallError::Refused),
    };
    Ok(match probed(sent, answer, last_error) {
        Probed::Provider => ProviderAnswer::Provider,
        Probed::Answered(_) => ProviderAnswer::NoProvider,
        Probed::TimedOut => ProviderAnswer::TimedOut,
        Probed::Failed(code) => {
            tracing::debug!(code, "the provider probe failed; it answers failed");
            ProviderAnswer::Failed
        }
        Probed::Gone => return Err(CallError::Gone),
    })
}

/// The process serving a window of class `class` owned by `process`: the
/// owner, but a console window's, whose owner is its client and whose
/// provider its console host, read from the client; a console window whose
/// host cannot be read is [`ServingProcess::UnreadConsole`], never the
/// client.
fn serving<R: RawWindows>(
    reads: &mut R,
    class: &str,
    process: u32,
) -> Result<ServingProcess, R::Miss> {
    if class != CONSOLE_WINDOW_CLASS {
        return Ok(ServingProcess::Process(Pid(process)));
    }
    Ok(reads
        .console_host(process)?
        .map_or(ServingProcess::UnreadConsole, |host| {
            ServingProcess::Process(Pid(host))
        }))
}

/// The thread that owns `window`, `None` for no window.
///
/// # Errors
///
/// A read's miss.
pub fn window_thread<R: RawWindows>(
    reads: &mut R,
    window: WindowHandle,
) -> Result<Option<ThreadId>, R::Miss> {
    if window.0 == 0 {
        return Ok(None);
    }
    Ok(ThreadId::new(reads.owner(window)?.0))
}

/// The window with the keyboard focus on `thread`'s thread, the
/// foreground thread's for `None`, `None` when it has none or the thread
/// cannot be read.
///
/// # Errors
///
/// A read's miss.
pub fn thread_focus<R: RawWindows>(
    reads: &mut R,
    thread: Option<ThreadId>,
) -> Result<Option<WindowHandle>, R::Miss> {
    let read = reads.gui_thread(thread.map_or(0, ThreadId::get))?;
    Ok(read.and_then(|(_, focus)| handle(focus)))
}

/// The hung window a ghost window stands for, `None` for a window that is
/// no ghost.
///
/// # Errors
///
/// A read's miss.
pub fn hung_of_ghost<R: RawWindows>(
    reads: &mut R,
    window: WindowHandle,
) -> Result<Option<WindowHandle>, R::Miss> {
    Ok(handle(reads.hung_of_ghost(window)?))
}

/// Whether a window can be read, by the system's judgement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readability {
    /// No window has the handle.
    Gone,
    /// A ghost window stands in for it.
    Ghosted,
    /// The system reports its application hung.
    Hung,
    /// It can be read.
    Readable,
}

impl Readability {
    /// Whether the window counts as hung: hung or ghosted.
    #[must_use]
    pub const fn is_hung(self) -> bool {
        match self {
            Self::Ghosted | Self::Hung => true,
            Self::Gone | Self::Readable => false,
        }
    }
}

/// Whether `window` can be read: no window, or no longer one; a ghost
/// window stands in for it; or the system reports its application hung,
/// tested in that order.
///
/// # Errors
///
/// A read's miss.
pub fn readability<R: RawWindows>(
    reads: &mut R,
    window: WindowHandle,
) -> Result<Readability, R::Miss> {
    if window.0 == 0 || !reads.exists(window)? {
        return Ok(Readability::Gone);
    }
    hang_state(reads, window)
}

/// [`readability`] of a window just found to exist.
///
/// # Errors
///
/// A read's miss.
pub fn hang_state<R: RawWindows>(
    reads: &mut R,
    window: WindowHandle,
) -> Result<Readability, R::Miss> {
    if reads.ghost_of(window)? != 0 {
        return Ok(Readability::Ghosted);
    }
    if reads.hung_app(window)? {
        return Ok(Readability::Hung);
    }
    Ok(Readability::Readable)
}

/// The readers' and the shell's [`Windows`] over raw reads: Windows' own,
/// which cannot miss, or the replay's untyped ones, whose misses the replay
/// lists. A miss is answered here, the one composing layer, as `Platform`
/// answers a typed one (`docs/design/recording.md`, "The replay build's
/// amendment"): as no window, or a window gone.
#[derive(Clone, Copy, Debug, Default)]
pub struct Composed<R>(pub R);

impl<R: RawWindows<Miss: Into<Missed>>> Windows for Composed<R> {
    /// A miss answers no window.
    fn window(&mut self, window: WindowHandle) -> Option<WindowFacts> {
        window_facts(&mut self.0, window).unwrap_or_else(none)
    }

    /// A miss answers a window gone.
    fn plain(&mut self, window: WindowHandle) -> PlainRead {
        plain(&mut self.0, window).unwrap_or_else(|miss| {
            let Missed = miss.into();
            PlainRead::Gone
        })
    }

    /// A miss answers no ancestor.
    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Option<WindowHandle> {
        ancestor(&mut self.0, window, which).unwrap_or_else(none)
    }

    /// A miss answers none.
    fn desktop(&mut self) -> Option<WindowHandle> {
        self.0.desktop().map_or_else(none, handle)
    }

    /// A miss answers none.
    fn foreground(&mut self) -> Option<WindowHandle> {
        self.0.foreground().map_or_else(none, handle)
    }

    /// A miss answers none.
    fn foreground_thread(&mut self) -> Option<ThreadWindows> {
        foreground_thread(&mut self.0).unwrap_or_else(none)
    }
}

/// A miss's answer: none.
fn none<T>(miss: impl Into<Missed>) -> Option<T> {
    let Missed = miss.into();
    None
}

/// A window's facts, `None` for one that does not exist.
///
/// # Errors
///
/// A read's miss.
pub fn window_facts<R: RawWindows>(
    reads: &mut R,
    window: WindowHandle,
) -> Result<Option<WindowFacts>, R::Miss> {
    if !reads.exists(window)? {
        return Ok(None);
    }
    // A window whose class Windows does not give has an unnamed class,
    // the empty name `Class::of` reads as `Class::Unnamed`, as NVDA's
    // `getClassName` gives an empty name; one with no owner thread is
    // none.
    let class = reads.class_name(window)?;
    let (thread, process) = reads.owner(window)?;
    let Some(thread) = ThreadId::new(thread) else {
        return Ok(None);
    };
    let program = Pid(process);
    let process = serving(reads, &class, process)?;
    Ok(Some(WindowFacts {
        class,
        process,
        program,
        thread,
        visible: reads.visible(window)?,
        topmost: window.0 != 0 && reads.ex_style(window)? & TOPMOST != 0,
        style: Style::of(reads.style(window)?),
    }))
}

/// A window's plain facts.
///
/// # Errors
///
/// A read's miss.
pub fn plain<R: RawWindows>(reads: &mut R, window: WindowHandle) -> Result<PlainRead, R::Miss> {
    if !reads.exists(window)? {
        return Ok(PlainRead::Gone);
    }
    let style = reads.style(window)?;
    let text = reads.text(window)?;
    Ok(PlainRead::Found(PlainFacts {
        text: if text.trim().is_empty() {
            String::new()
        } else {
            text
        },
        visible: style & VISIBLE != 0,
        disabled: style & DISABLED != 0,
    }))
}

/// A window's ancestor, `None` for none.
///
/// # Errors
///
/// A read's miss.
pub fn ancestor<R: RawWindows>(
    reads: &mut R,
    window: WindowHandle,
    which: Ancestor,
) -> Result<Option<WindowHandle>, R::Miss> {
    if window.0 == 0 {
        return Ok(None);
    }
    Ok(handle(reads.ancestor(window, which)?))
}

/// A window handle Windows answered, `None` for its 0.
#[must_use]
pub fn handle(window: isize) -> Option<WindowHandle> {
    (window != 0).then_some(WindowHandle::from(window))
}

/// The foreground thread's active and focus windows, `None` when they
/// cannot be read.
///
/// # Errors
///
/// A read's miss.
pub fn foreground_thread<R: RawWindows>(reads: &mut R) -> Result<Option<ThreadWindows>, R::Miss> {
    Ok(reads.gui_thread(0)?.map(|(active, focus)| ThreadWindows {
        active: handle(active),
        focus: handle(focus),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_read_says_what_its_calls_answered() {
        let opened = |exit, created, image| ProcessRaw::Opened {
            exit,
            created,
            image,
        };
        let running = opened(Ok(STILL_ACTIVE), Ok(7), Ok("C:\\x.exe".to_owned()));
        assert_eq!(
            process_state(running),
            ProcessState::Running {
                created: 7,
                image: "C:\\x.exe".to_owned()
            }
        );
        assert_eq!(
            process_state(ProcessRaw::Unopened(E_ACCESSDENIED)),
            ProcessState::Refused
        );
        assert_eq!(
            process_state(ProcessRaw::Unopened(INVALID_PARAMETER)),
            ProcessState::Ended
        );
        assert_eq!(
            process_state(opened(Ok(0), Ok(7), Ok(String::new()))),
            ProcessState::Ended
        );
        assert_eq!(
            process_state(opened(Ok(STILL_ACTIVE), Err(-5), Ok(String::new()))),
            ProcessState::Failed(-5)
        );
        assert_eq!(identity("C:\\Windows\\Notepad.EXE"), "notepad");
    }

    #[test]
    fn a_probe_is_a_provider_only_by_its_answer_and_gone_or_refused_tells_nothing() {
        let sent = |sent, answer, last_error| ProbeRaw::Sent {
            sent,
            answer,
            last_error,
        };
        assert_eq!(
            provider(sent(true, PROVIDER_ANSWER, 0)),
            Ok(ProviderAnswer::Provider)
        );
        assert_eq!(provider(sent(true, 0, 0)), Ok(ProviderAnswer::NoProvider));
        assert_eq!(
            provider(sent(false, 0, ERROR_TIMEOUT)),
            Ok(ProviderAnswer::TimedOut)
        );
        assert_eq!(provider(sent(false, 0, 5)), Ok(ProviderAnswer::Failed));
        assert_eq!(
            provider(sent(false, 0, ERROR_INVALID_WINDOW_HANDLE)),
            Err(CallError::Gone)
        );
        assert_eq!(provider(ProbeRaw::Refused), Err(CallError::Refused));
    }
}
