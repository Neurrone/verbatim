//! The facts of windows and processes, composed from Windows' raw answers
//! (`docs/design/recording.md`, section 3.1): [`WindowsApi`] and
//! [`ProcessApi`] make each call and decide nothing, and these functions
//! decide what the answers mean, for the readers' `Platform` and Core's
//! shell alike, live and in the replay.

use verbatim_model::ThreadId;
use verbatim_model::objects::ProviderAnswer;
use verbatim_protocol::api::{ProcessApi, WindowsApi};
use verbatim_protocol::peer::window::ServingProcess;
use verbatim_protocol::peer::{AppName, ProcessKey, ProcessRun, Program};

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

/// What a run of a program is, by the one rule for "ended"
/// (`docs/design/recording.md`, "The items"): it has ended when its id opens
/// no process, or opens one created at another time, or a wait of zero on
/// it is signalled; otherwise it runs. A wait, not the exit code, since a
/// process may exit with `STILL_ACTIVE`'s code, 259.
#[derive(Debug)]
pub enum RunState<P> {
    /// It runs: the process, opened, which the caller holds, reads or drops.
    Runs(P),
    /// It has ended, or its id names another run.
    Ended,
    /// Windows lets this process not open it.
    Refused,
    /// A call failed with this code, which says nothing of whether it runs.
    Failed(i32),
}

/// What a process held open says of its exit, by the one rule for "ended"
/// ([`RunState`]): a wait of zero on it, and only once that is signalled,
/// its exit code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// The wait was not signalled: it runs.
    Runs,
    /// The wait was signalled, and it exited with this code.
    Exited(u32),
    /// The wait was signalled, so it has exited, but the read of its code
    /// failed with this code.
    CodeUnread(i32),
    /// The wait failed with this code, which says nothing of whether it
    /// runs.
    WaitFailed(i32),
}

impl Exit {
    /// Whether the process is known to have exited.
    #[must_use]
    pub const fn ended(self) -> bool {
        matches!(self, Self::Exited(_) | Self::CodeUnread(_))
    }
}

/// What `process`, held open, says of its exit ([`Exit`]).
///
/// # Errors
///
/// A read's miss.
pub fn exit<A: ProcessApi>(api: &mut A, process: &A::Process) -> Result<Exit, A::Miss> {
    Ok(match exited(api, process)? {
        Ok(false) => Exit::Runs,
        Ok(true) => match api.exit_code(process)? {
            Ok(code) => Exit::Exited(code),
            Err(code) => Exit::CodeUnread(code),
        },
        Err(code) => Exit::WaitFailed(code),
    })
}

/// An opening of a process: the process, or what its failure says.
#[derive(Debug)]
pub enum Opening<P> {
    /// It opened.
    Opened(P),
    /// Windows lets this process not open it.
    Refused,
    /// No process has the id.
    NoProcess,
    /// The open failed with this code.
    Failed(i32),
}

/// Opens process `pid`, its failure read by its code.
///
/// # Errors
///
/// A read's miss.
pub fn opening<A: ProcessApi>(api: &mut A, pid: Pid) -> Result<Opening<A::Process>, A::Miss> {
    Ok(match api.open(&pid.0)? {
        Ok(process) => Opening::Opened(process),
        Err(E_ACCESSDENIED) => Opening::Refused,
        Err(INVALID_PARAMETER) => Opening::NoProcess,
        Err(code) => Opening::Failed(code),
    })
}

/// Whether `process` has exited: a wait of zero on it, `Err` with the
/// wait's code when it failed.
///
/// # Errors
///
/// A read's miss.
pub fn exited<A: ProcessApi>(
    api: &mut A,
    process: &A::Process,
) -> Result<Result<bool, i32>, A::Miss> {
    api.wait(process, &0)
}

/// What the run `run` is, read through `api` by the one rule for "ended"
/// ([`RunState`]).
///
/// # Errors
///
/// A read's miss.
pub fn run_state<A: ProcessApi>(
    api: &mut A,
    run: ProcessRun,
) -> Result<RunState<A::Process>, A::Miss> {
    let process = match opening(api, run.pid)? {
        Opening::Opened(process) => process,
        Opening::Refused => return Ok(RunState::Refused),
        Opening::NoProcess => return Ok(RunState::Ended),
        Opening::Failed(code) => return Ok(RunState::Failed(code)),
    };
    match api.created(&process)? {
        Ok(created) if created == run.created => {}
        Ok(_) => return Ok(RunState::Ended),
        Err(code) => return Ok(RunState::Failed(code)),
    }
    Ok(match exited(api, &process)? {
        Ok(true) => RunState::Ended,
        Ok(false) => RunState::Runs(process),
        Err(code) => RunState::Failed(code),
    })
}

/// What process `pid` is, read through `api` by the same rule as
/// [`run_state`], its run not yet known: opened, waited on with a wait of
/// zero, its creation time and image read, and closed as its object drops.
///
/// # Errors
///
/// A read's miss.
pub fn process_state<A: ProcessApi>(api: &mut A, pid: Pid) -> Result<ProcessState, A::Miss> {
    let process = match opening(api, pid)? {
        Opening::Opened(process) => process,
        Opening::Refused => return Ok(ProcessState::Refused),
        Opening::NoProcess => return Ok(ProcessState::Ended),
        Opening::Failed(code) => return Ok(ProcessState::Failed(code)),
    };
    match exited(api, &process)? {
        Ok(true) => return Ok(ProcessState::Ended),
        Ok(false) => {}
        Err(code) => return Ok(ProcessState::Failed(code)),
    }
    let created = match api.created(&process)? {
        Ok(created) => created,
        Err(code) => return Ok(ProcessState::Failed(code)),
    };
    Ok(match api.image(&process)? {
        Ok(image) => ProcessState::Running {
            created,
            image: image.lossy(),
        },
        Err(code) => ProcessState::Failed(code),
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

pub use verbatim_protocol::api::uia::Probe as ProbeRaw;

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

    use verbatim_protocol::api::Objects;
    use verbatim_recording::utf16::Utf16;

    use super::*;

    /// A process API scripted with one process's answers.
    #[derive(Debug)]
    struct OneProcess {
        open: Result<(), i32>,
        /// A wait of zero's answer: whether it is signalled.
        exited: Result<bool, i32>,
        created: Result<u64, i32>,
        image: Result<&'static str, i32>,
        /// The exit code's answer.
        code: Result<u32, i32>,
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
        type Ending = Infallible;
        type Blob = Vec<u8>;
        type Miss = Infallible;
    }

    impl ProcessApi for OneProcess {
        fn open(&mut self, _: &u32) -> Result<Result<(), i32>, Infallible> {
            Ok(self.open)
        }

        fn exit_code(&mut self, (): &()) -> Result<Result<u32, i32>, Infallible> {
            assert!(
                matches!(self.exited, Ok(true)),
                "an exit code is read only once a wait is signalled"
            );
            Ok(self.code)
        }

        fn created(&mut self, (): &()) -> Result<Result<u64, i32>, Infallible> {
            Ok(self.created)
        }

        fn image(&mut self, (): &()) -> Result<Result<Utf16, i32>, Infallible> {
            Ok(self.image.map(Utf16::from))
        }

        fn wait(&mut self, (): &(), timeout: &u32) -> Result<Result<bool, i32>, Infallible> {
            assert_eq!(*timeout, 0, "every rule waits for no time");
            Ok(self.exited)
        }

        fn integrity(&mut self, (): &()) -> Result<Option<u32>, Infallible> {
            unreachable!("no rule here reads a level")
        }
    }

    fn state(api: OneProcess) -> ProcessState {
        match process_state(&mut { api }, Pid(4)) {
            Ok(state) => state,
            Err(never) => match never {},
        }
    }

    /// What `run_state` says of the run created at 7, with its process
    /// dropped.
    fn run(api: OneProcess) -> RunState<()> {
        let run = ProcessRun {
            pid: Pid(4),
            created: 7,
        };
        match run_state(&mut { api }, run) {
            Ok(state) => state,
            Err(never) => match never {},
        }
    }

    fn opened(exited: Result<bool, i32>, created: Result<u64, i32>) -> OneProcess {
        OneProcess {
            open: Ok(()),
            exited,
            created,
            image: Ok("C:\\x.exe"),
            code: Ok(259),
        }
    }

    fn held(exited: Result<bool, i32>, code: Result<u32, i32>) -> Exit {
        let mut api = OneProcess {
            code,
            ..opened(exited, Ok(7))
        };
        match exit(&mut api, &()) {
            Ok(exit) => exit,
            Err(never) => match never {},
        }
    }

    /// A held process's exit by the same rule: the wait says whether it
    /// ended, and a code of 259, `STILL_ACTIVE`'s, after a signalled wait is
    /// an exit with that code.
    #[test]
    fn a_held_process_has_exited_only_when_its_wait_is_signalled() {
        assert_eq!(held(Ok(false), Ok(259)), Exit::Runs);
        assert_eq!(held(Ok(true), Ok(259)), Exit::Exited(259));
        assert_eq!(held(Ok(true), Ok(0)), Exit::Exited(0));
        assert_eq!(held(Ok(true), Err(-3)), Exit::CodeUnread(-3));
        assert_eq!(held(Err(-4), Ok(0)), Exit::WaitFailed(-4));
        assert!(Exit::Exited(259).ended() && Exit::CodeUnread(-3).ended());
        assert!(!Exit::Runs.ended() && !Exit::WaitFailed(-4).ended());
    }

    fn unopened(code: i32) -> OneProcess {
        OneProcess {
            open: Err(code),
            ..opened(Ok(false), Ok(7))
        }
    }

    #[test]
    fn a_process_read_says_what_its_calls_answered() {
        assert_eq!(
            state(opened(Ok(false), Ok(7))),
            ProcessState::Running {
                created: 7,
                image: "C:\\x.exe".to_owned()
            }
        );
        assert_eq!(state(unopened(E_ACCESSDENIED)), ProcessState::Refused);
        assert_eq!(state(unopened(INVALID_PARAMETER)), ProcessState::Ended);
        assert_eq!(state(unopened(-9)), ProcessState::Failed(-9));
        assert_eq!(state(opened(Ok(true), Ok(7))), ProcessState::Ended);
        assert_eq!(state(opened(Err(-4), Ok(7))), ProcessState::Failed(-4));
        assert_eq!(state(opened(Ok(false), Err(-5))), ProcessState::Failed(-5));
        assert_eq!(
            state(OneProcess {
                image: Err(-6),
                ..opened(Ok(false), Ok(7))
            }),
            ProcessState::Failed(-6)
        );
        assert_eq!(identity("C:\\Windows\\Notepad.EXE"), "notepad");
    }

    /// The one rule for "ended": no process, another run, or a signalled
    /// wait; a process still running whose exit code would be 259 is told
    /// by its wait alone.
    #[test]
    fn a_run_has_ended_when_it_opens_no_process_another_run_or_a_signalled_one() {
        assert!(matches!(run(opened(Ok(false), Ok(7))), RunState::Runs(())));
        assert!(matches!(run(opened(Ok(true), Ok(7))), RunState::Ended));
        assert!(matches!(run(opened(Ok(false), Ok(8))), RunState::Ended));
        assert!(matches!(run(unopened(INVALID_PARAMETER)), RunState::Ended));
        assert!(matches!(run(unopened(E_ACCESSDENIED)), RunState::Refused));
        assert!(matches!(run(unopened(-9)), RunState::Failed(-9)));
        assert!(matches!(
            run(opened(Ok(false), Err(-5))),
            RunState::Failed(-5)
        ));
        assert!(matches!(run(opened(Err(-4), Ok(7))), RunState::Failed(-4)));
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
