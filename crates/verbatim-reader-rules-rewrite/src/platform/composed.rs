//! The deciding layer over the readers' API traits
//! (`docs/design/recording.md`, "The replay build's amendment"): every
//! composition of calls, every parse of a raw answer and every
//! classification of a failure, written once, so that the live readers,
//! the replay and the logic tests run the same code over
//! `Recorded<Live>`, `Replayed` and a scripted API.
//!
//! A replayed call the recording does not answer is a miss, which the
//! replay's source lists and which fails the scenario. Here it answers as a
//! failed call ([`CallError::Failed`]), so the replay runs on; a read with
//! no failure answers the "none" its read gives, each named where it is
//! taken.

mod msaa;
mod uia;

use std::collections::BTreeMap;
use std::fmt::{self, Debug};

use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::{AppFailure, Program};

use verbatim_model::ThreadId;
use verbatim_model::objects::{MsaaIds, ProviderAnswer};
use verbatim_model::{CallCounts, CallKind};
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::Time;
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::api::{
    ClockApi, Count, Counted, Gated, Held, Ia2Api, LinkApi, Missed, MsaaApi, Objects, ProcessApi,
    Recorded, Replayed, Source, UiaApi, UiaCacheApi, Unmade, WindowsApi,
};
use verbatim_windows_calls::object::ObjectId;

use super::{
    Ancestor, Call, CallError, Opens, PlainRead, ThreadWindows, WindowFacts, WindowReads, Windows,
};
use crate::answers::windows as facts;
use crate::answers::{self, Api};
use crate::execute::Segment;

pub use msaa::{ChildId, MsaaKind, MsaaObject};
pub use uia::cached;

/// The property a window's element is read with as a property names it.
const NATIVE_WINDOW: UiaPropertyId = UiaPropertyId(30020);

/// MSAA's `CHILDID_SELF`.
const CHILDID_SELF: i32 = 0;

/// What a UI Automation handler calls, none of it a call into an
/// application: its event's cache, Windows' facts of windows and processes,
/// and the clock. A rule written over it runs on a worker too, whose
/// [`Apis`] hold it.
pub trait CallbackApis:
    UiaCacheApi + WindowsApi + ProcessApi + ClockApi + Objects<Element: Send + 'static>
{
    /// Runs `release` on a thread that may block, after everything asked of
    /// that thread before.
    fn blocking(release: Box<dyn FnOnce() + Send>);

    /// Takes an element dropped unopened rather than opened
    /// ([`super::UnopenedElement`]): a defect, which it reports, and it
    /// releases the element on a thread that may block, never the dropping
    /// one.
    fn stray(element: Self::Element) {
        log::defect!(
            Category::Uia,
            "an unopened element was dropped on its way; a thread that may block releases it"
        );
        Self::blocking(Box::new(move || drop(element)));
    }
}

/// Every API a reader's worker and registration thread call: a handler's,
/// and those that call into applications.
pub trait Apis: CallbackApis + UiaApi + MsaaApi + Ia2Api + LinkApi {
    /// Proof that the thread may block, which opening an element takes
    /// ([`super::UnopenedElement::open`]): only a thread whose work may wait
    /// on an application has one, a worker's or the registration thread's,
    /// so a handler's API has none.
    type MayBlock: Opens<Self::Element> + Clone + Debug;
}

/// A replay's or a logic test's thread's proof that it may block: its
/// elements are recording ids, which hold nothing to release.
#[derive(Clone, Copy, Debug)]
pub struct ReplayMayBlock;

impl Opens<ObjectId> for ReplayMayBlock {}

/// A proof that opens an element opens it with its recording id.
impl<E, M: Opens<E>> Opens<Held<E>> for M {}

impl<S: Source> Apis for Replayed<S> {
    type MayBlock = ReplayMayBlock;
}

impl<S: Source> CallbackApis for Replayed<S> {
    /// Runs it now: the replay's one thread may block.
    fn blocking(release: Box<dyn FnOnce() + Send>) {
        release();
    }

    /// Counts the stray, for `rig::unstrayed`, the only reader of the
    /// count: a replayed element holds no reference to release.
    fn stray(_: ObjectId) {
        #[cfg(feature = "rig")]
        crate::rig::count_stray();
    }
}

impl<A: Apis + verbatim_windows_calls::api::Live> Apis for Recorded<A> {
    type MayBlock = A::MayBlock;
}

impl<A: CallbackApis + verbatim_windows_calls::api::Live> CallbackApis for Recorded<A> {
    fn blocking(release: Box<dyn FnOnce() + Send>) {
        A::blocking(release);
    }
}

/// A worker's gate lets a handler's calls through uncounted, so the rules
/// over them run on a worker's [`Platform::api`].
impl<A: CallbackApis, C> CallbackApis for Gated<A, C> {
    fn blocking(release: Box<dyn FnOnce() + Send>) {
        A::blocking(release);
    }

    fn stray(element: Self::Element) {
        A::stray(element);
    }
}

/// How a reader's platform runs its steps, and whether it may connect to an
/// application anew.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runs {
    /// The listener's and a root's: every step by calls, and
    /// no new connection to an application, since only an application's
    /// outpost connects to it anew (`books/dev/src/reference/uia-bugs.md`,
    /// "A new connection fails while another process's remote operation is
    /// queued").
    Listener,
    /// An outpost's worker's: it connects to its own application, and
    /// reads as `ReadsBy` says.
    Outpost(ReadsBy),
}

/// How an outpost's workers read, which `uia.remote_operations` chooses and
/// Core's shell passes as the absence or presence of `--classic-uia`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadsBy {
    /// Runs of text steps as remote programs, where the window's provider
    /// runs them, and every other step by calls.
    Programs,
    /// Every step by plain calls.
    Calls,
}

impl ReadsBy {
    /// How an outpost's workers read, which `uia.remote_operations`
    /// chooses and Core's shell passes as the absence or presence of
    /// `--classic-uia`.
    #[must_use]
    pub const fn chosen(remote_operations: bool) -> Self {
        if remote_operations {
            Self::Programs
        } else {
            Self::Calls
        }
    }
}

/// The calls a reader makes, composed over its APIs. A worker owns one;
/// every answer is read when its call is made.
// TODO(port): Uniscribe's `ScriptBreak`, the window messages with buffers
// that an edit control's text needs, and the default action (the editable
// text and commands phases).
pub struct Platform<A: Apis> {
    /// Its APIs behind its gate, which asks the worker's charge before each
    /// counted call and counts each it lets through
    /// (`docs/design/recording.md`, "The call gate and the call counts").
    api: Gated<A, Tally>,
    runs: Runs,
    /// The cache requests made, by the property ids they ask, so that a
    /// request is made once.
    requests: BTreeMap<Vec<UiaPropertyId>, A::Request>,
    /// The walkers of the raw and control views, made at their first use.
    raw: Option<A::Walker>,
    control: Option<A::Walker>,
    /// The windows whose providers run no remote program, by handle with
    /// their owning thread, so that a reused handle costs calls at most:
    /// the worker's own, kept until it ends.
    classic: BTreeMap<WindowHandle, ThreadId>,
}

impl<A: Apis + Debug> Debug for Platform<A> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Platform")
            .field("api", &self.api)
            .field("runs", &self.runs)
            .field("requests", &self.requests.len())
            .finish_non_exhaustive()
    }
}

/// The calls a platform's gate let through since they were last taken.
#[derive(Debug, Default)]
pub struct Tally(CallCounts);

impl Count for Tally {
    fn count(&mut self, counted: Counted) {
        match counted {
            Counted::Uia => self.0.record(CallKind::Uia),
            Counted::UiaConnecting => {
                self.0.record(CallKind::Uia);
                self.0.record_connection();
            }
            Counted::Msaa => self.0.record(CallKind::Msaa),
            Counted::WindowMessage => self.0.record(CallKind::WindowMessage),
        }
    }
}

/// How an MSAA object was acquired, which gives its event ids.
#[derive(Clone, Debug)]
enum Acquired {
    /// By an event's ids, which are its own.
    ByEvent(MsaaIds),
    /// From another object, by `accFocus`, `accParent`, or a child, with
    /// its identity string, read once as it is reached, as NVDA's object
    /// built with no event reads it as it is built and takes its event ids
    /// from it (`nvda/source/NVDAObjects/IAccessible/__init__.py` 798 to
    /// 808): the `accFocus` chain's key and its event ids both take it from
    /// here.
    Reached(Option<Vec<u8>>),
}

/// A miss, which the source listed, answered as a failed call.
fn missed(miss: impl Into<Missed>) -> CallError {
    let Missed = miss.into();
    CallError::Failed(AppFailure::Unreadable)
}

/// A gated call not made: the gate's refusal, or a miss answered as a
/// failed call.
fn unmade_error<M: Into<Missed>>(unmade: Unmade<M>) -> CallError {
    match unmade {
        Unmade::Refused => CallError::Refused,
        Unmade::Missed(miss) => missed(miss),
    }
}

#[expect(
    clippy::missing_errors_doc,
    reason = "every call fails alike, as `CallError` says"
)]
impl<A: Apis> Platform<A> {
    /// A platform over `api` that runs its steps as `runs` says.
    pub const fn new(api: A, runs: Runs) -> Self {
        Self {
            api: Gated::new(
                api,
                Tally(CallCounts {
                    uia: 0,
                    msaa: 0,
                    window_messages: 0,
                    connections: 0,
                }),
            ),
            runs,
            requests: BTreeMap::new(),
            raw: None,
            control: None,
            classic: BTreeMap::new(),
        }
    }

    /// Its APIs, behind its gate.
    pub const fn api(&mut self) -> &mut Gated<A, Tally> {
        &mut self.api
    }

    /// The calls its gate let through since they were last taken, taken
    /// around each entry a worker handles.
    pub fn take_counts(&mut self) -> CallCounts {
        std::mem::take(&mut self.api.count_mut().0)
    }

    /// How it runs its steps.
    pub const fn runs(&self) -> Runs {
        self.runs
    }

    /// Ends the platform, giving back its APIs.
    pub fn end(self) -> A {
        self.api.into_api()
    }

    /// A gated call's answer, its failure decoded once by the shared rule.
    fn answer<T>(api: Api, read: Result<Result<T, i32>, Unmade<A::Miss>>) -> Call<T> {
        match read {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(code)) => Err(answers::failure(api, code)),
            Err(unmade) => Err(unmade_error(unmade)),
        }
    }

    fn uia<T>(read: Result<Result<T, i32>, Unmade<A::Miss>>) -> Call<T> {
        Self::answer(Api::Uia, read)
    }

    fn msaa<T>(read: Result<Result<T, i32>, Unmade<A::Miss>>) -> Call<T> {
        Self::answer(Api::Msaa, read)
    }

    /// A UI Automation call made in this process, which the gate lets
    /// through uncounted: its answer, its failure decoded once.
    fn local<T>(read: Result<Result<T, i32>, A::Miss>) -> Call<T> {
        Self::answer(Api::Uia, read.map_err(Unmade::Missed))
    }

    /// Takes an element dropped unopened ([`CallbackApis::stray`]).
    pub fn stray(element: A::Element) {
        A::stray(element);
    }

    /// The time now.
    pub fn now(&mut self) -> Time {
        self.reads().now()
    }

    /// Its window, process and clock reads.
    pub const fn reads(&mut self) -> WindowReads<'_, Gated<A, Tally>> {
        WindowReads(&mut self.api)
    }

    /// Answers steps that a remote program may run as one.
    ///
    /// # Errors
    ///
    /// [`super::Abandoned`] when a call was refused: the run stops.
    pub fn run_segment(&mut self, segment: Segment<'_, A>) -> Result<(), super::Abandoned> {
        match self.runs {
            Runs::Outpost(ReadsBy::Programs) => crate::programs::run_segment(self, segment),
            Runs::Outpost(ReadsBy::Calls) | Runs::Listener => segment.by_calls(self),
        }
    }

    /// Whether `window`'s provider was found to run no remote program, and
    /// the window is still the one it was then: its owning thread the same.
    pub(crate) fn is_classic(&mut self, window: WindowHandle) -> bool {
        let Some(kept) = self.classic.get(&window).copied() else {
            return false;
        };
        self.window_thread(window) == Some(kept)
    }

    /// Keeps `window` as one whose provider runs no remote program. A
    /// window gone already is not kept: its handle names no thread to tell
    /// a reuse by.
    pub(crate) fn keep_classic(&mut self, window: WindowHandle) {
        if let Some(thread) = self.window_thread(window) {
            self.classic.insert(window, thread);
        }
    }

    /// The thread that owns `window`, none for no window. A miss answers
    /// none.
    fn window_thread(&mut self, window: WindowHandle) -> Option<ThreadId> {
        facts::window_thread(&mut self.api, window).unwrap_or_else(none)
    }

    /// The cache request of `ids`, made once.
    fn request(&mut self, ids: &[UiaPropertyId]) -> Call<A::Request> {
        if let Some(request) = self.requests.get(ids) {
            return Ok(request.clone());
        }
        let made = self.api.cache_request(&ids.to_vec());
        let request = Self::local(made)?;
        self.requests.insert(ids.to_vec(), request.clone());
        Ok(request)
    }

    /// Moves the focus to `object`, by `accSelect`.
    pub fn take_focus(&mut self, object: &MsaaObject<A>) -> Call<()> {
        let read = self.api.take_focus(object.object());
        Self::msaa(read)
    }

    /// The program process `process` runs, `None` for one that has ended.
    /// A miss answers one whose facts are not read, as a process that
    /// cannot be opened is told.
    pub fn program(&mut self, process: Pid) -> Option<Program> {
        self.reads().program(process)
    }

    /// What a window's provider is, by the raw probe.
    pub fn provider(&mut self, window: WindowHandle) -> Call<ProviderAnswer> {
        match self.api.provider_probe(&window) {
            Ok(probe) => facts::provider(window, probe),
            Err(unmade) => Err(unmade_error(unmade)),
        }
    }

    /// Whether a window counts as hung. A miss answers that it does not.
    pub fn hung(&mut self, window: WindowHandle) -> bool {
        self.reads().hung(window)
    }

    /// The window before `window` among its siblings.
    pub fn previous_window(&mut self, window: WindowHandle) -> Option<WindowHandle> {
        self.reads().previous_window(window)
    }

    /// Whether `window` may be a group box, by calls to Windows alone.
    pub fn may_be_group_box(&mut self, window: WindowHandle) -> bool {
        self.reads().may_be_group_box(window)
    }
}

impl<A: Apis> Windows for Platform<A> {
    fn window(&mut self, window: WindowHandle) -> Option<WindowFacts> {
        self.reads().window(window)
    }

    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Option<WindowHandle> {
        self.reads().ancestor(window, which)
    }

    fn desktop(&mut self) -> Option<WindowHandle> {
        self.reads().desktop()
    }

    fn foreground(&mut self) -> Option<WindowHandle> {
        self.reads().foreground()
    }

    fn foreground_thread(&mut self) -> Option<ThreadWindows> {
        self.reads().foreground_thread()
    }

    fn plain(&mut self, window: WindowHandle) -> PlainRead {
        self.reads().plain(window)
    }
}

/// A read with no failure answers none on a miss.
fn none<T>(miss: impl Into<Missed>) -> Option<T> {
    let Missed = miss.into();
    None
}
