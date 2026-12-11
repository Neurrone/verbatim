//! The facts of windows and processes, composed from Windows' raw answers
//! (`docs/design/recording.md`, section 3.1): [`WindowsApi`] and
//! [`ProcessApi`] make each call and decide nothing, and these functions
//! decide what the answers mean, for the readers' `Platform` and Core's
//! shell alike, live and in the replay.

use verbatim_model::peer::window::ServingProcess;
use verbatim_model::peer::{AppName, ProcessKey, ProcessRun, Program, ProviderAnswer, ThreadId};
use verbatim_raw::api::{ProcessApi, WindowsApi};

use verbatim_model::{Pid, WindowHandle};

use crate::platform::{
    Ancestor, CallError, PlainFacts, PlainRead, Style, ThreadWindows, WindowFacts,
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

/// A process as read: the one rule of what its reads say.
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

/// What process `pid` is, read through `api`: opened, its exit code,
/// creation time and image read, and closed as its object drops.
///
/// # Errors
///
/// A read's miss.
pub fn process_state<A: ProcessApi>(api: &mut A, pid: Pid) -> Result<ProcessState, A::Miss> {
    let process = match api.open(&pid.0)? {
        Ok(process) => process,
        Err(E_ACCESSDENIED) => return Ok(ProcessState::Refused),
        Err(INVALID_PARAMETER) => return Ok(ProcessState::Ended),
        Err(code) => return Ok(ProcessState::Failed(code)),
    };
    let exit = api.exit_code(&process)?;
    let created = api.created(&process)?;
    let image = api.image(&process)?;
    Ok(match exit {
        Err(code) => ProcessState::Failed(code),
        Ok(exit) if exit != STILL_ACTIVE => ProcessState::Ended,
        Ok(_) => match created {
            Err(code) => ProcessState::Failed(code),
            Ok(created) => match image {
                Ok(image) => ProcessState::Running {
                    created,
                    image: image.lossy(),
                },
                Err(code) => ProcessState::Failed(code),
            },
        },
    })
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
pub fn program<A: ProcessApi>(api: &mut A, pid: Pid) -> Result<Option<Program>, A::Miss> {
    let unopenable = Program {
        key: ProcessKey::Unopenable(pid),
        name: AppName::NotRead,
    };
    Ok(match process_state(api, pid)? {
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
fn serving<A: WindowsApi>(
    api: &mut A,
    class: &str,
    process: u32,
) -> Result<ServingProcess, A::Miss> {
    if class != CONSOLE_WINDOW_CLASS {
        return Ok(ServingProcess::Process(Pid(process)));
    }
    Ok(api
        .console_host(&process)?
        .map_or(ServingProcess::UnreadConsole, |host| {
            ServingProcess::Process(Pid(host))
        }))
}

/// The thread that owns `window`, `None` for no window.
///
/// # Errors
///
/// A read's miss.
pub fn window_thread<A: WindowsApi>(
    api: &mut A,
    window: WindowHandle,
) -> Result<Option<ThreadId>, A::Miss> {
    if window.0 == 0 {
        return Ok(None);
    }
    Ok(ThreadId::new(api.owner(&isize::from(window))?.0))
}

/// The window with the keyboard focus on `thread`'s thread, the
/// foreground thread's for `None`, `None` when it has none or the thread
/// cannot be read.
///
/// # Errors
///
/// A read's miss.
pub fn thread_focus<A: WindowsApi>(
    api: &mut A,
    thread: Option<ThreadId>,
) -> Result<Option<WindowHandle>, A::Miss> {
    let read = api.gui_thread(&thread.map_or(0, ThreadId::get))?;
    Ok(read.and_then(|(_, focus)| handle(focus)))
}

/// The hung window a ghost window stands for, `None` for a window that is
/// no ghost.
///
/// # Errors
///
/// A read's miss.
pub fn hung_of_ghost<A: WindowsApi>(
    api: &mut A,
    window: WindowHandle,
) -> Result<Option<WindowHandle>, A::Miss> {
    Ok(handle(api.hung_of_ghost(&isize::from(window))?))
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
pub fn readability<A: WindowsApi>(
    api: &mut A,
    window: WindowHandle,
) -> Result<Readability, A::Miss> {
    if window.0 == 0 || !api.is_window(&isize::from(window))? {
        return Ok(Readability::Gone);
    }
    hang_state(api, window)
}

/// [`readability`] of a window just found to exist.
///
/// # Errors
///
/// A read's miss.
pub fn hang_state<A: WindowsApi>(
    api: &mut A,
    window: WindowHandle,
) -> Result<Readability, A::Miss> {
    if api.ghost_of(&isize::from(window))? != 0 {
        return Ok(Readability::Ghosted);
    }
    if api.hung_app(&isize::from(window))? {
        return Ok(Readability::Hung);
    }
    Ok(Readability::Readable)
}

/// A window's facts, `None` for one that does not exist.
///
/// # Errors
///
/// A read's miss.
pub fn window_facts<A: WindowsApi>(
    api: &mut A,
    window: WindowHandle,
) -> Result<Option<WindowFacts>, A::Miss> {
    if !api.is_window(&isize::from(window))? {
        return Ok(None);
    }
    // A window whose class Windows does not give has an unnamed class,
    // the empty name `Class::of` reads as `Class::Unnamed`, as NVDA's
    // `getClassName` gives an empty name; one with no owner thread is
    // none.
    let class = api.class_name(&isize::from(window))?.lossy();
    let (thread, process) = api.owner(&isize::from(window))?;
    let Some(thread) = ThreadId::new(thread) else {
        return Ok(None);
    };
    let program = Pid(process);
    let process = serving(api, &class, process)?;
    Ok(Some(WindowFacts {
        class,
        process,
        program,
        thread,
        visible: api.visible(&isize::from(window))?,
        topmost: window.0 != 0 && api.ex_style(&isize::from(window))? & TOPMOST != 0,
        style: Style::of(api.style(&isize::from(window))?),
    }))
}

/// A window's plain facts.
///
/// # Errors
///
/// A read's miss.
pub fn plain<A: WindowsApi>(api: &mut A, window: WindowHandle) -> Result<PlainRead, A::Miss> {
    if !api.is_window(&isize::from(window))? {
        return Ok(PlainRead::Gone);
    }
    let style = api.style(&isize::from(window))?;
    let text = api.text(&isize::from(window))?.lossy();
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
pub fn ancestor<A: WindowsApi>(
    api: &mut A,
    window: WindowHandle,
    which: Ancestor,
) -> Result<Option<WindowHandle>, A::Miss> {
    if window.0 == 0 {
        return Ok(None);
    }
    // `GetAncestor`'s `GA_` flags.
    let which: u32 = match which {
        Ancestor::Parent => 1,
        Ancestor::Root => 2,
        Ancestor::RootOwner => 3,
    };
    Ok(handle(api.ancestor(&isize::from(window), &which)?))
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
pub fn foreground_thread<A: WindowsApi>(api: &mut A) -> Result<Option<ThreadWindows>, A::Miss> {
    Ok(api.gui_thread(&0)?.map(|(active, focus)| ThreadWindows {
        active: handle(active),
        focus: handle(focus),
    }))
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use verbatim_raw::api::Objects;
    use verbatim_raw::utf16::Utf16;

    use super::*;

    /// A process API scripted with one process's answers.
    #[derive(Debug)]
    struct OneProcess {
        open: Result<(), i32>,
        exit: Result<u32, i32>,
        created: Result<u64, i32>,
        image: Result<&'static str, i32>,
    }

    impl Objects for OneProcess {
        type Element = Infallible;
        type Range = Infallible;
        type Object = Infallible;
        type Process = ();
        type Request = Infallible;
        type Walker = Infallible;
        type Condition = Infallible;
        type Pattern = Infallible;
        type Miss = Infallible;
    }

    impl ProcessApi for OneProcess {
        fn open(&mut self, _: &u32) -> Result<Result<(), i32>, Infallible> {
            Ok(self.open)
        }

        fn exit_code(&mut self, (): &()) -> Result<Result<u32, i32>, Infallible> {
            Ok(self.exit)
        }

        fn created(&mut self, (): &()) -> Result<Result<u64, i32>, Infallible> {
            Ok(self.created)
        }

        fn image(&mut self, (): &()) -> Result<Result<Utf16, i32>, Infallible> {
            Ok(self.image.map(Utf16::from))
        }
    }

    fn state(api: OneProcess) -> ProcessState {
        match process_state(&mut { api }, Pid(4)) {
            Ok(state) => state,
            Err(never) => match never {},
        }
    }

    #[test]
    fn a_process_read_says_what_its_calls_answered() {
        let opened = |exit, created, image| OneProcess {
            open: Ok(()),
            exit,
            created,
            image,
        };
        let unopened = |code| OneProcess {
            open: Err(code),
            ..opened(Ok(STILL_ACTIVE), Ok(7), Ok(""))
        };
        assert_eq!(
            state(opened(Ok(STILL_ACTIVE), Ok(7), Ok("C:\\x.exe"))),
            ProcessState::Running {
                created: 7,
                image: "C:\\x.exe".to_owned()
            }
        );
        assert_eq!(state(unopened(E_ACCESSDENIED)), ProcessState::Refused);
        assert_eq!(state(unopened(INVALID_PARAMETER)), ProcessState::Ended);
        assert_eq!(state(unopened(-9)), ProcessState::Failed(-9));
        assert_eq!(state(opened(Ok(0), Ok(7), Ok(""))), ProcessState::Ended);
        assert_eq!(
            state(opened(Ok(STILL_ACTIVE), Err(-5), Ok(""))),
            ProcessState::Failed(-5)
        );
        assert_eq!(
            state(opened(Ok(STILL_ACTIVE), Ok(7), Err(-6))),
            ProcessState::Failed(-6)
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
