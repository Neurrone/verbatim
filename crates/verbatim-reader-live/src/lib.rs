//! The readers' API traits over Windows: [`Live`], whose every method is one call into
//! Windows or an application, answered raw, deciding nothing. Every
//! composition, parse and classification is `Platform`'s, in the logic tier,
//! which the live readers run over `Recorded<Live>` and the replay over
//! `Replayed`.
//!
//! The objects of applications it hands out are newtypes with private fields and no method,
//! so another crate can hold, clone and drop one, never reach inside it. Its
//! code is safe: every unsafe call is in the wrapper crates it calls.
//!
//! It is the one crate through which the readers' programs reach `verbatim-win32`,
//! `verbatim-process` and the wrappers of applications' calls. What something outside
//! Verbatim decides is a recorded call, and its live types are given to another crate
//! recorded alone ([`with_client`], [`in_handler`], [`system`](fn@system)). What writes no call line here:
//!
//! - its link to Core, its ports and its threads' inboxes, and the waits on them, with the
//!   clock reading that times each: what they bring and take is a hand-off, which has its
//!   own line, and a due is judged by its turn's recorded reading;
//! - a handler's thread's joining of the apartment, which is inside its event's
//!   `callback` line;
//! - the cancelling of a stuck call and the wait for its worker's thread, with the clock
//!   they are timed by: no root and no rule reads them, and the worker's recorded answer
//!   says what became of its call (`reader::worker::cancel`);
//! - how long an event waited for the hook's thread, which the text log alone tells;
//! - its log, its panic hook, exception filter and error mode, its crash link, its clock's
//!   start, its threads' priorities and its own end: the process's own set-up;
//! - what it reads before it has a recorder, its command line among it, which its
//!   `process` line holds.
//!
//! Tier: Windows-specific, in no role. Only the readers' binaries and the API matrix may depend on it, so the readers' logic crates and Core's shell never reach applications. Start reading at `lib.rs` for `Live`, then the `reader` module for the readers' Windows half; its threads are the readers' workers, the registration thread and the callback and hook threads described in their modules. A reader's panic hook is `verbatim_process::panics`' `Policy::Ends`, installed first by `reader::begin`; its main thread's serving, each worker's job and each registration item run under `catching` (`books/dev/src/explanation/design/containment.md`, "A panic in a reader"). A worker is a thread in a single-threaded apartment, which answers its messages while it waits for a job (`reader::worker::jobs`); the main, registration, callback and hook threads are never in one, and the registration thread registers only on elements it found itself. Every worker enables cancellation of its COM calls, and the main thread cancels an abandoned worker's call at once and every 50 ms until its thread ends, and every worker's at the clean end, from its wait's timeouts with no thread of its own (`reader::worker::cancel`). Between two turns the main thread writes the reader's root part when one is due and the root is quiet, then posts each worker holding its lease and the registration thread an unstamped `Checkpoint` item at which each writes its own part (`reader::shell::checkpoint`).

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
#![forbid(unsafe_code)]

mod msaa;
mod program;
pub use program::{elements, fields};
pub mod reader;
mod uia;

pub use verbatim_win32::system::system;

use std::convert::Infallible;

use verbatim_log::{self as log, Category};
use windows::Win32::UI::Accessibility::{
    IUIAutomationCondition, IUIAutomationTextPattern, IUIAutomationTextRange,
    IUIAutomationTreeWalker,
};

use verbatim_ia2::Accessible;
use verbatim_model::{Pid, ProgramVersion, WindowHandle};
use verbatim_reader_rules::platform::{Apis, CallbackApis};
use verbatim_recording::recorder::Recorder;
use verbatim_recording::utf16::Utf16;
use verbatim_uia::{ById, IdRequest, InMta, Uia};
use verbatim_win32::process::QueryHandle;
use verbatim_win32::system::System;
use verbatim_win32::threads::{MayBlock, Mta, Sta};
use verbatim_windows_calls::api::{
    Ancestor, ClockApi, Ends, GuiThreadOf, HookScope, LinkApi, Misses, MsaaObjects, ProcessApi,
    ProcessObjects, ProgramApi, Recorded, Route, ThreadWindows, UiaObjects, WinEventApi,
    WinEventSink, WindowOwner, WindowsApi,
};
use verbatim_windows_calls::failure::{Call, CallError};

pub use uia::{Focus, Group};

/// Windows as a UI Automation handler calls it, recorded.
pub type HandlerCalls = Recorded<CallbackCalls>;

/// Windows on a handler's thread, which `mta` says is in the apartment, each call
/// written by `recorder`.
#[must_use]
pub fn in_handler(mta: Mta, recorder: &'static Recorder) -> HandlerCalls {
    Recorded::new(CallbackCalls::new(mta), recorder)
}

/// Windows on this thread, whose apartment `charge` proves, with a client of its own,
/// each call written by `recorder`.
///
/// # Errors
///
/// The COM error when the client cannot be made.
pub fn with_client(
    charge: Charge,
    recorder: &'static Recorder,
) -> std::io::Result<reader::platform::WinApis> {
    Live::new(charge).map(|live| Recorded::new(live, recorder))
}

/// Windows, as the readers' workers and registration thread call it, on a
/// thread in an apartment, with a client of its own. Another crate is given it recorded
/// alone ([`with_client`]).
pub struct Live {
    uia: Uia,
    /// The thread's apartment, and what its calls are charged to, which its
    /// gate reads.
    charge: Charge,
    /// The remote programs this thread built.
    programs: program::Programs,
    header_programs: program::HeaderPrograms,
}

impl std::fmt::Debug for Live {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Live").finish_non_exhaustive()
    }
}

impl Live {
    /// Windows on this thread, whose apartment `charge` proves, with a client
    /// of its own, its making written by what records the thread's joining.
    ///
    /// # Errors
    ///
    /// The COM error when the client cannot be made.
    fn new(charge: Charge) -> std::io::Result<Self> {
        Ok(Self {
            uia: match &charge {
                Charge::Worker(sta, _) => Uia::joined(sta),
                Charge::Unleased(mta) => Uia::joined(mta),
            }?,
            charge,
            programs: program::Programs::default(),
            header_programs: program::HeaderPrograms::default(),
        })
    }

    /// What records its thread's COM set-up.
    fn recorder(&self) -> &'static Recorder {
        match &self.charge {
            Charge::Worker(sta, _) => sta.recorder(),
            Charge::Unleased(mta) => mta.recorder(),
        }
    }

    /// An element this thread's call answered.
    fn element(&self, element: ById) -> Element {
        Element(match &self.charge {
            Charge::Worker(sta, _) => InMta::new(sta, element),
            Charge::Unleased(mta) => InMta::new(mta, element),
        })
    }

    fn opened<'a>(&self, element: &'a Element) -> &'a ById {
        match &self.charge {
            Charge::Worker(sta, _) => element.0.get(sta),
            Charge::Unleased(mta) => element.0.get(mta),
        }
    }
}

/// Ends it and its client, giving back its thread's proof of the apartment.
impl Ends for Live {
    type Rest = Charge;

    fn end(self) -> Charge {
        let Self { uia, charge, .. } = self;
        match &charge {
            Charge::Worker(sta, _) => uia.end(sta),
            Charge::Unleased(mta) => uia.end(mta),
        }
        charge
    }
}

/// Windows as a UI Automation handler calls it, on a thread in the
/// apartment: its event's cache, the windows, the processes and the clock,
/// and no client, so that a handler can call nothing in an application. A
/// cached read is a call on the element:
///
/// ```
/// use verbatim_reader_live::{Element, HandlerCalls};
/// use verbatim_windows_calls::api::{Held, UiaCacheApi};
/// use verbatim_windows_calls::api::uia::numbers::property;
///
/// fn in_a_handler(calls: &mut HandlerCalls, sender: &Held<Element>) {
///     let _ = calls.cached(sender, &property::NAME, &true);
/// }
/// ```
///
/// A live read of a property is not its to make, nor is a step of the tree. Nor
/// is a call that may wait for the disk, though the process is in its hands:
///
/// ```compile_fail,E0599
/// use verbatim_reader_live::HandlerCalls;
/// use verbatim_win32::process::QueryHandle;
/// use verbatim_windows_calls::api::{Held, ProgramApi};
///
/// fn in_a_handler(calls: &mut HandlerCalls, process: &Held<QueryHandle>) {
///     let _ = calls.version(process);
/// }
/// ```
///
/// Another crate is given it recorded alone ([`in_handler`]).
#[derive(Debug)]
pub struct CallbackCalls {
    mta: Mta,
}

impl CallbackCalls {
    /// Windows on a handler's thread, which `mta` says is in the apartment.
    #[must_use]
    const fn new(mta: Mta) -> Self {
        Self { mta }
    }

    fn opened<'a>(&self, element: &'a Element) -> &'a ById {
        element.0.get(&self.mta)
    }
}

/// Ends it, giving back its thread's proof of the apartment.
impl Ends for CallbackCalls {
    type Rest = Mta;

    fn end(self) -> Mta {
        self.mta
    }
}

/// A UI Automation element, which crosses between the reader's threads.
/// One on its way to a worker, or to its release on the
/// registration thread, is an `UnopenedElement`, which only a thread where blocking is allowed opens,
/// with its `MayBlock`, since the element's last release can wait on its
/// application. A reader's main or hook thread, or a callback thread, has
/// none, so it cannot open one.
#[derive(Clone, Debug)]
pub struct Element(InMta<ById>);

/// A UI Automation text range.
#[derive(Clone, Debug)]
pub struct Range(IUIAutomationTextRange);

/// An MSAA object at a child id.
#[derive(Clone, Debug)]
pub struct Object(Accessible);

/// An object's `IAccessible2`.
#[derive(Clone, Debug)]
pub struct Ia2(verbatim_ia2::Ia2);

/// A UI Automation cache request.
#[derive(Clone, Debug)]
pub struct Request(IdRequest);

/// A `WinEvent` hook, removed when it is dropped, on the thread that set
/// it.
#[derive(Debug)]
pub struct Hook {
    /// Held for its drop, which removes the hook.
    _hook: verbatim_ia2::sink_hook::Hook,
}

/// A UI Automation tree walker.
#[derive(Clone, Debug)]
pub struct Walker(IUIAutomationTreeWalker);

/// A UI Automation condition.
#[derive(Clone, Debug)]
pub struct Condition(IUIAutomationCondition);

/// A UI Automation text pattern.
#[derive(Clone, Debug)]
pub struct Pattern(IUIAutomationTextPattern);

impl Misses for Live {
    type Miss = Infallible;
}

impl verbatim_windows_calls::api::Live for Live {}

impl UiaObjects for Live {
    type Element = Element;
    type Range = Range;
    type Request = Request;
    type Walker = Walker;
    type Condition = Condition;
    type Pattern = Pattern;
}

impl MsaaObjects for Live {
    type Object = Object;
    type Ia2 = Ia2;
}

impl ProcessObjects for Live {
    type Process = QueryHandle;
}

/// A handler is given elements and opens processes; it has no other object.
impl Misses for CallbackCalls {
    type Miss = Infallible;
}

impl verbatim_windows_calls::api::Live for CallbackCalls {}

impl UiaObjects for CallbackCalls {
    type Element = Element;
    type Range = Infallible;
    type Request = Infallible;
    type Walker = Infallible;
    type Condition = Infallible;
    type Pattern = Infallible;
}

impl ProcessObjects for CallbackCalls {
    type Process = QueryHandle;
}

impl ProgramApi for Live {
    fn version(
        &mut self,
        process: &QueryHandle,
    ) -> Result<Result<Option<ProgramVersion>, i32>, Infallible> {
        Ok(process.version())
    }
}

impl Apis for Live {
    type MayBlock = MayBlock;
}

/// Has the registration thread run `release`, after everything asked of it
/// before.
fn released(release: Box<dyn FnOnce() + Send>) {
    verbatim_uia::Registration::release_queued(Box::new(move |_: &MayBlock| release()));
}

impl CallbackApis for Live {
    fn blocking(release: Box<dyn FnOnce() + Send>) {
        released(release);
    }
}

impl CallbackApis for CallbackCalls {
    fn blocking(release: Box<dyn FnOnce() + Send>) {
        released(release);
    }
}

/// A call's answer: its value, or its failure's `HRESULT`.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the API's answer, which only a replay can miss"
)]
fn code<T>(made: Call<T>) -> Result<Result<T, i32>, Infallible> {
    Ok(made.map_err(failed))
}

/// The code a failed call answered, which the API gives and a recording
/// holds. A wrapper answers no other error: the gate that refuses a call
/// is above this API, so a refused one is never made here.
fn failed(error: CallError) -> i32 {
    error.code().unwrap_or_else(|| {
        log::defect!(Category::General, %error, "a wrapper's error has no code");
        0
    })
}

/// Windows as the listener's hook thread calls it: the `WinEvent` hooks, the windows,
/// the processes and the clock, and nothing that reaches an application.
#[derive(Clone, Copy, Debug)]
struct HookCalls;

impl Misses for HookCalls {
    type Miss = Infallible;
}

impl verbatim_windows_calls::api::Live for HookCalls {}

impl ProcessObjects for HookCalls {
    type Process = QueryHandle;
}

impl WinEventApi for HookCalls {
    type Hook = Hook;

    fn set_win_event_hook(
        &mut self,
        event: u32,
        process: HookScope,
        sink: WinEventSink,
    ) -> Result<Option<Hook>, Infallible> {
        // Windows reads process 0 as every process.
        let process = match process {
            HookScope::AllProcesses => 0,
            HookScope::One(process) => process.get(),
        };
        Ok(verbatim_ia2::sink_hook::set(event, process, sink).map(|hook| Hook { _hook: hook }))
    }
}

/// [`Live`]'s, [`CallbackCalls`]' and [`HookCalls`]' reads of windows, processes and
/// the clock are [`System`]'s.
macro_rules! forward {
    ($api:ident { $(fn $method:ident(&mut self $(, $arg:ident: $ty:ty)*) -> $answer:ty;)* }) => {
        forward!(@for Live, $api { $(fn $method($($arg: $ty),*) -> $answer;)* });
        forward!(@for CallbackCalls, $api { $(fn $method($($arg: $ty),*) -> $answer;)* });
        forward!(@for HookCalls, $api { $(fn $method($($arg: $ty),*) -> $answer;)* });
    };
    (@for $live:ident, $api:ident { $(fn $method:ident($($arg:ident: $ty:ty),*) -> $answer:ty;)* }) => {
        impl $api for $live {
            $(
                fn $method(&mut self $(, $arg: $ty)*) -> $answer {
                    $api::$method(&mut System $(, $arg)*)
                }
            )*
        }
    };
}

forward!(WindowsApi {
    fn is_window(&mut self, window: &WindowHandle) -> Result<bool, Infallible>;
    fn class_name(&mut self, window: &WindowHandle) -> Result<Result<Utf16, i32>, Infallible>;
    fn owner(&mut self, window: &WindowHandle) -> Result<Option<WindowOwner>, Infallible>;
    fn console_host(&mut self, client: &Pid) -> Result<Option<Pid>, Infallible>;
    fn visible(&mut self, window: &WindowHandle) -> Result<bool, Infallible>;
    fn ex_style(&mut self, window: &WindowHandle) -> Result<Result<u32, i32>, Infallible>;
    fn style(&mut self, window: &WindowHandle) -> Result<Result<isize, i32>, Infallible>;
    fn control_id(&mut self, window: &WindowHandle) -> Result<i32, Infallible>;
    fn text(&mut self, window: &WindowHandle) -> Result<Result<Utf16, i32>, Infallible>;
    fn ancestor(&mut self, window: &WindowHandle, which: &Ancestor) -> Result<Option<WindowHandle>, Infallible>;
    fn previous_window(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible>;
    fn next_window(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible>;
    fn top_child(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible>;
    fn desktop(&mut self) -> Result<Option<WindowHandle>, Infallible>;
    fn foreground(&mut self) -> Result<Option<WindowHandle>, Infallible>;
    fn gui_thread(&mut self, thread: &GuiThreadOf) -> Result<Option<ThreadWindows>, Infallible>;
    fn ghost_of(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible>;
    fn hung_of_ghost(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible>;
    fn hung_app(&mut self, window: &WindowHandle) -> Result<bool, Infallible>;
    fn input_desktop_opens(&mut self) -> Result<bool, Infallible>;
});

forward!(ProcessApi {
    fn open(&mut self, pid: &Pid) -> Result<Result<QueryHandle, i32>, Infallible>;
    fn exit_code(&mut self, process: &QueryHandle) -> Result<Result<u32, i32>, Infallible>;
    fn created(&mut self, process: &QueryHandle) -> Result<Result<u64, i32>, Infallible>;
    fn image(&mut self, process: &QueryHandle) -> Result<Result<Utf16, i32>, Infallible>;
    fn has_exited(&mut self, process: &QueryHandle) -> Result<Result<bool, i32>, Infallible>;
    fn integrity(&mut self, process: &QueryHandle) -> Result<Option<u32>, Infallible>;
});

impl ClockApi for Live {
    type Unread = Infallible;

    fn now(&mut self) -> Result<u64, Infallible> {
        System.now()
    }
}

impl ClockApi for CallbackCalls {
    type Unread = Infallible;

    fn now(&mut self) -> Result<u64, Infallible> {
        System.now()
    }
}

impl ClockApi for HookCalls {
    type Unread = Infallible;

    fn now(&mut self) -> Result<u64, Infallible> {
        System.now()
    }
}

/// What a thread's counted calls are charged to, which its gate asks
/// before each, with the proof of the apartment such a thread is in.
#[derive(Debug)]
pub enum Charge {
    /// A worker's lease: its calls are made while the root holds it. A
    /// worker is in a single-threaded apartment of its own
    /// (`reader::worker`).
    Worker(Sta, Leased),
    /// A thread whose calls are always made, in the multithreaded
    /// apartment: the registration thread's.
    Unleased(Mta),
}

impl Charge {
    /// Has the thread leave its apartment, once it holds no COM object.
    pub fn leave(self) {
        match self {
            Self::Worker(sta, _) => sta.leave(),
            Self::Unleased(mta) => mta.leave(),
        }
    }
}

/// The root's hold on a worker: while the root keeps it, the worker's calls
/// are made; once the root drops it, at the worker's abandonment or end,
/// every counted call the worker would make is refused, and not made.
#[derive(Debug)]
pub struct Lease {
    _held: std::sync::Arc<()>,
}

impl Lease {
    /// A new lease, and the worker's view of it.
    #[must_use]
    pub fn new() -> (Self, Leased) {
        let lease = std::sync::Arc::new(());
        let leased = Leased(std::sync::Arc::downgrade(&lease));
        (Self { _held: lease }, leased)
    }
}

/// A worker's view of its lease, which its gate reads.
#[derive(Debug)]
pub struct Leased(std::sync::Weak<()>);

impl LinkApi for Live {
    fn abandoned(&mut self) -> Result<bool, Infallible> {
        Ok(match &self.charge {
            Charge::Worker(_, Leased(lease)) => lease.strong_count() == 0,
            Charge::Unleased(_) => false,
        })
    }
}

/// The registration a route names in the library's log: the follow's
/// request number, or 0 for the desktop's, which no follow's number is.
const fn logged(route: Route) -> u64 {
    match route {
        Route::Desktop => 0,
        Route::Follow { number, .. } => number,
    }
}
