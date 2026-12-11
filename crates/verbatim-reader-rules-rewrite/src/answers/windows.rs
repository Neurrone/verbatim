//! The facts of windows and processes, composed from Windows' raw answers
//! (`docs/design/recording.md`, section 3.1): the raw half makes each call
//! of [`RawWindows`] and decides nothing, and these functions decide what
//! the answers mean, for the readers' [`Windows`] and Core's shell alike,
//! live and in the replay.

use verbatim_model::peer::window::ServingProcess;
use verbatim_model::peer::{AppName, ProcessKey, ProcessRun, Program, ProviderAnswer, ThreadId};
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
pub trait RawWindows {
    /// `IsWindow`.
    fn exists(&mut self, window: WindowHandle) -> bool;
    /// `GetClassNameW`'s text, empty when it gives none.
    fn class_name(&mut self, window: WindowHandle) -> String;
    /// `GetWindowThreadProcessId`: the owning thread and process, zeros for
    /// no window.
    fn owner(&mut self, window: WindowHandle) -> (u32, u32);
    /// The console host serving console client `client`, `None` when it
    /// cannot be read.
    fn console_host(&mut self, client: u32) -> Option<u32>;
    /// `IsWindowVisible`.
    fn visible(&mut self, window: WindowHandle) -> bool;
    /// `GetWindowLongW(GWL_EXSTYLE)`.
    fn ex_style(&mut self, window: WindowHandle) -> u32;
    /// `GetWindowLongPtrW(GWL_STYLE)`.
    fn style(&mut self, window: WindowHandle) -> isize;
    /// `InternalGetWindowText`'s text.
    fn text(&mut self, window: WindowHandle) -> String;
    /// `GetAncestor`, 0 for none.
    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> isize;
    /// `GetDesktopWindow`.
    fn desktop(&mut self) -> isize;
    /// `GetForegroundWindow`, 0 for none.
    fn foreground(&mut self) -> isize;
    /// `GetGUIThreadInfo` of thread `thread`, 0 being the foreground
    /// thread: its active and focus windows, 0 for none, or `None` when the
    /// call failed.
    fn gui_thread(&mut self, thread: u32) -> Option<(isize, isize)>;
    /// `GhostWindowFromHungWindow`, 0 for none.
    fn ghost_of(&mut self, window: WindowHandle) -> isize;
    /// `HungWindowFromGhostWindow`, 0 for none.
    fn hung_of_ghost(&mut self, window: WindowHandle) -> isize;
    /// `IsHungAppWindow`.
    fn hung_app(&mut self, window: WindowHandle) -> bool;
    /// Process `pid` as Windows answers it, opened for limited query.
    fn process(&mut self, pid: Pid) -> ProcessRaw;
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
pub fn program(reads: &mut impl RawWindows, pid: Pid) -> Option<Program> {
    let unopenable = Program {
        key: ProcessKey::Unopenable(pid),
        name: AppName::NotRead,
    };
    match process_state(reads.process(pid)) {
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
    }
}

/// What the raw provider probe got from `SendMessageTimeoutW`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeRaw {
    /// The worker's gate refused it, so nothing was sent.
    Refused,
    /// It was sent: whether it returned nonzero, the window's answer, and
    /// the thread's last error after a failure.
    Sent {
        /// Whether it returned nonzero.
        sent: bool,
        /// The window's answer.
        answer: i64,
        /// The thread's last error, 0 after a success.
        last_error: u32,
    },
}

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

/// A window handle, `None` for Windows' 0.
fn handle(window: isize) -> Option<WindowHandle> {
    (window != 0).then_some(WindowHandle::from(window))
}

/// The process serving a window of class `class` owned by `process`: the
/// owner, but a console window's, whose owner is its client and whose
/// provider its console host, read from the client; a console window whose
/// host cannot be read is [`ServingProcess::UnreadConsole`], never the
/// client.
fn serving(reads: &mut impl RawWindows, class: &str, process: u32) -> ServingProcess {
    if class != CONSOLE_WINDOW_CLASS {
        return ServingProcess::Process(Pid(process));
    }
    reads
        .console_host(process)
        .map_or(ServingProcess::UnreadConsole, |host| {
            ServingProcess::Process(Pid(host))
        })
}

/// The thread that owns `window`, `None` for no window.
pub fn window_thread(reads: &mut impl RawWindows, window: WindowHandle) -> Option<ThreadId> {
    if window.0 == 0 {
        return None;
    }
    ThreadId::new(reads.owner(window).0)
}

/// The window with the keyboard focus on `thread`'s thread, the
/// foreground thread's for `None`, `None` when it has none or the thread
/// cannot be read.
pub fn thread_focus(reads: &mut impl RawWindows, thread: Option<ThreadId>) -> Option<WindowHandle> {
    let (_, focus) = reads.gui_thread(thread.map_or(0, ThreadId::get))?;
    handle(focus)
}

/// The hung window a ghost window stands for, `None` for a window that is
/// no ghost.
pub fn hung_of_ghost(reads: &mut impl RawWindows, window: WindowHandle) -> Option<WindowHandle> {
    handle(reads.hung_of_ghost(window))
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
pub fn readability(reads: &mut impl RawWindows, window: WindowHandle) -> Readability {
    if window.0 == 0 || !reads.exists(window) {
        return Readability::Gone;
    }
    hang_state(reads, window)
}

/// [`readability`] of a window just found to exist.
pub fn hang_state(reads: &mut impl RawWindows, window: WindowHandle) -> Readability {
    if reads.ghost_of(window) != 0 {
        return Readability::Ghosted;
    }
    if reads.hung_app(window) {
        return Readability::Hung;
    }
    Readability::Readable
}

/// The readers' and the shell's [`Windows`] over raw reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct Composed<R>(pub R);

impl<R: RawWindows> Windows for Composed<R> {
    fn window(&mut self, window: WindowHandle) -> Option<WindowFacts> {
        let reads = &mut self.0;
        if !reads.exists(window) {
            return None;
        }
        // A window whose class Windows does not give has an unnamed class,
        // the empty name `Class::of` reads as `Class::Unnamed`, as NVDA's
        // `getClassName` gives an empty name; one with no owner thread is
        // none.
        let class = reads.class_name(window);
        let (thread, process) = reads.owner(window);
        let thread = ThreadId::new(thread)?;
        let program = Pid(process);
        let process = serving(reads, &class, process);
        Some(WindowFacts {
            class,
            process,
            program,
            thread,
            visible: reads.visible(window),
            topmost: window.0 != 0 && reads.ex_style(window) & TOPMOST != 0,
            style: Style::of(reads.style(window)),
        })
    }

    fn plain(&mut self, window: WindowHandle) -> PlainRead {
        let reads = &mut self.0;
        if !reads.exists(window) {
            return PlainRead::Gone;
        }
        let style = reads.style(window);
        let text = reads.text(window);
        PlainRead::Found(PlainFacts {
            text: if text.trim().is_empty() {
                String::new()
            } else {
                text
            },
            visible: style & VISIBLE != 0,
            disabled: style & DISABLED != 0,
        })
    }

    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Option<WindowHandle> {
        if window.0 == 0 {
            return None;
        }
        handle(self.0.ancestor(window, which))
    }

    fn desktop(&mut self) -> Option<WindowHandle> {
        handle(self.0.desktop())
    }

    fn foreground(&mut self) -> Option<WindowHandle> {
        handle(self.0.foreground())
    }

    fn foreground_thread(&mut self) -> Option<ThreadWindows> {
        let (active, focus) = self.0.gui_thread(0)?;
        Some(ThreadWindows {
            active: handle(active),
            focus: handle(focus),
        })
    }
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
