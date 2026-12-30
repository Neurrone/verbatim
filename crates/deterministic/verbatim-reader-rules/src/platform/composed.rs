//! The deciding layer over the readers' API traits: every
//! composition of calls, every parse of a raw answer and every
//! classification of a failure, written once, so that the live readers,
//! the replay and the logic tests run the same code over
//! `Recorded<Live>`, `Replayed` and a scripted API.
//!
//! A replayed call the recording does not answer is a miss, which the
//! replay's source lists and which fails the scenario. Here it is passed
//! on: a call's as [`CallError::Missed`], and a read with no failure of its
//! own as the error of its [`Read`], never as a value the application
//! could have given.

mod edit;
mod msaa;
mod uia;

use std::convert::Infallible;

use std::collections::BTreeMap;
use std::fmt::{self, Debug};
use std::sync::Arc;

use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::{ProcessRun, Program, ProgramOf};
use verbatim_rule_matcher::Answer;
use verbatim_rule_types::WindowRules;

use verbatim_model::ThreadId;
use verbatim_model::objects::MsaaIds;
use verbatim_model::{Pid, ProgramVersion, WindowHandle};
use verbatim_protocol::peer::Time;
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::api::{
    ClockApi, Count, Counted, Gated, Held, Ia2Api, LinkApi, Missed, Misses, MsaaApi, ProcessApi,
    ProgramApi, Recorded, Replayed, Source, UiaApi, UiaCacheApi, UiaObjects, Unmade, WindowsApi,
    Witnessed,
};
use verbatim_windows_calls::counts::{CallCounts, CallKind};
use verbatim_windows_calls::ended::{RunState, run_state};
use verbatim_windows_calls::object::ObjectId;

use super::{
    Ancestor, Call, CallError, Opens, PlainRead, Read, ThreadWindows, WindowNow, WindowReads,
    Windows,
};
use crate::answers::windows::{self as facts, AskedProvider};
use crate::answers::{self, Api};
use crate::execute::Segment;
use crate::node::AnswerPrograms;

pub use edit::{LineCount, LineStart};
pub(crate) use msaa::ChildPlaces;
pub(crate) use msaa::saved_object;
pub use msaa::{ChildId, MsaaKind, MsaaObject};
pub use uia::{Connecting, cached};

/// What a UI Automation handler calls, none of it a call into an
/// application: its event's cache, Windows' facts of windows and processes,
/// and the clock. A rule written over it runs on a worker too, whose
/// [`Apis`] hold it.
pub trait CallbackApis:
    UiaCacheApi
    + WindowsApi
    + ProcessApi
    + ClockApi<Unread = <Self as Misses>::Miss>
    + UiaObjects<Element: Send + 'static>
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
/// and those that call into applications or may wait for the disk.
pub trait Apis: CallbackApis + ProgramApi + UiaApi + MsaaApi + Ia2Api + LinkApi {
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
    /// outpost connects to it anew: a new connection fails while another
    /// process's remote operation is queued.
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
// TODO(port): the default action (the review phase).
pub struct Platform<A: Apis> {
    /// Its APIs behind its gate, which asks the worker's charge before each
    /// counted call and counts each it lets through.
    api: Gated<A, Tally>,
    runs: Runs,
    /// The rules of the job it runs, none before the first that has any.
    rules: Option<Arc<WindowRules>>,
    /// The programs known to what it runs, a run or an answer of its own, to
    /// which each read of a program is added.
    programs: AnswerPrograms,
    /// Its call caches, which its worker's part holds.
    caches: Caches<A::Request, A::Walker>,
    /// The most instructions a read of a text's controls is lent.
    lends: u32,
}

/// A platform's call caches, kept until its worker ends and saved in the
/// worker's part, so that a worker and one restored from its part make the
/// same calls after it, as does a replay from the reader's start, which
/// writes no part (`books/dev/src/explanation/design/dumps.md`, "What is
/// saved"): a request or a walker as its recording id, as an element is.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(
    deny_unknown_fields,
    bound(
        serialize = "R: serde::Serialize, W: serde::Serialize",
        deserialize = "R: serde::Deserialize<'de>, W: serde::Deserialize<'de>"
    )
)]
pub(crate) struct Caches<R, W> {
    /// The cache requests made, by the property ids they ask, so that a
    /// request is made once.
    #[serde(with = "crate::saved::pairs")]
    requests: BTreeMap<Vec<UiaPropertyId>, R>,
    /// The walkers of the raw and control views, made at their first use.
    pub(super) raw: Option<W>,
    pub(super) control: Option<W>,
    /// The windows whose providers do not run every remote program, by handle
    /// with their owning thread, so that a reused handle costs calls at most.
    #[serde(with = "crate::saved::pairs")]
    classic: BTreeMap<WindowHandle, (ThreadId, Classic)>,
    /// The version of each program it was read for, `None` for one that gives
    /// none: it stays the same while the program runs.
    #[serde(with = "crate::saved::pairs")]
    versions: BTreeMap<ProcessRun, Option<ProgramVersion>>,
}

/// Which programs a window's provider was found not to run, whose steps are
/// read by calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Classic {
    /// Any.
    Every,
    /// One that reads a text's controls and formatting, which has instructions
    /// that no other has.
    Formatted,
}

impl<R, W> Caches<R, W> {
    const fn new() -> Self {
        Self {
            requests: BTreeMap::new(),
            raw: None,
            control: None,
            classic: BTreeMap::new(),
            versions: BTreeMap::new(),
        }
    }
}

impl<A: Apis + Debug> Debug for Platform<A> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Platform")
            .field("api", &self.api)
            .field("runs", &self.runs)
            .field("requests", &self.caches.requests.len())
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
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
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
    /// The same for a child with no object of its own, reached from the object that these
    /// ids of an event made. That object at child 0 is its parent, which no call says:
    /// Qt's objects have no identity string.
    ChildOf(MsaaIds, Option<Vec<u8>>),
}

/// A miss, which the source listed, passed on as [`CallError::Missed`].
fn missed(miss: impl Into<Missed>) -> CallError {
    CallError::Missed(miss.into())
}

/// A gated call not made: the gate's refusal, or a miss.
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
    /// A platform over `api` that runs its steps as `runs` says. An API
    /// whose calls no line of a recording holds does not compile here.
    pub fn new(api: A, runs: Runs) -> Self
    where
        A: Witnessed,
    {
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
            rules: None,
            programs: AnswerPrograms::default(),
            caches: Caches::new(),
            lends: u32::MAX,
        }
    }

    /// Lends no read of a text's controls more than `instructions`, so that the
    /// API matrix makes two runs join at each place they can.
    pub const fn lend_at_most(&mut self, instructions: u32) {
        self.lends = instructions;
    }

    /// Runs its steps as `runs` says from now on, so that the API matrix reads one
    /// element both ways.
    pub const fn run_as(&mut self, runs: Runs) {
        self.runs = runs;
    }

    /// Judges windows by `rules` from now on, and knows the programs `reads`
    /// holds: each job that judges any sets its own as it begins.
    pub fn judge_by(&mut self, rules: Arc<WindowRules>, reads: AnswerPrograms) {
        self.rules = Some(rules);
        self.read_by(reads);
    }

    /// Knows the programs `reads` holds, and none read before: for a job that
    /// places windows and judges none.
    pub(crate) fn read_by(&mut self, reads: AnswerPrograms) {
        self.programs = reads;
    }

    /// The programs known to what it runs.
    pub(crate) const fn programs(&self) -> &AnswerPrograms {
        &self.programs
    }

    /// Takes those, for the run they are of, as its job ends.
    pub(crate) fn take_programs(&mut self) -> AnswerPrograms {
        std::mem::take(&mut self.programs)
    }

    /// Knows the program that the window of a kept element is of, as it was
    /// read when that was placed, so that a run on the element reads it no more.
    pub(crate) fn knows(&mut self, owner: &ProgramOf) {
        if let ProgramOf::Owner(program) = owner {
            self.programs.add(program.key.pid(), Some(program.clone()));
        }
    }

    /// The rules of the job it runs.
    pub(super) const fn rules(&self) -> Option<&Arc<WindowRules>> {
        self.rules.as_ref()
    }

    /// `spare`, or the most a read of a text's controls is lent.
    pub(crate) fn lent(&self, spare: u32) -> u32 {
        spare.min(self.lends)
    }

    /// A platform over `api` with the caches a worker's part held.
    pub(crate) fn restored(api: A, runs: Runs, caches: Caches<A::Request, A::Walker>) -> Self
    where
        A: Witnessed,
    {
        Self {
            caches,
            ..Self::new(api, runs)
        }
    }

    /// Its call caches, which its worker's part holds.
    pub(crate) const fn caches(&self) -> &Caches<A::Request, A::Walker> {
        &self.caches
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

    /// The failure a call into the application gives for `code`, for one a
    /// remote program made.
    pub(crate) fn failed(code: i32) -> CallError {
        match Self::uia::<Infallible>(Ok(Err(code))) {
            Err(error) => error,
            Ok(never) => match never {},
        }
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
    ///
    /// # Errors
    ///
    /// Only a replayed read, when its turn holds no `clock` line for it.
    pub fn now(&mut self) -> Result<Time, A::Miss> {
        self.reads().now()
    }

    /// Its window, process and clock reads.
    pub const fn reads(&mut self) -> WindowReads<'_, Gated<A, Tally>> {
        WindowReads::new(&mut self.api)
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

    /// Which programs `window`'s provider was found not to run, none for a
    /// window that is no longer the one it was then: its owning thread another.
    pub(crate) fn classic(&mut self, window: WindowHandle) -> Read<Option<Classic>> {
        let Some((thread, classic)) = self.caches.classic.get(&window).copied() else {
            return Ok(None);
        };
        Ok((self.window_thread(window)? == Some(thread)).then_some(classic))
    }

    /// Keeps `window` as one whose provider does not run `classic`. A
    /// window gone already is not kept: its handle names no thread to tell
    /// a reuse by.
    pub(crate) fn keep_classic(&mut self, window: WindowHandle, classic: Classic) -> Read<()> {
        if let Some(thread) = self.window_thread(window)? {
            self.caches.classic.insert(window, (thread, classic));
        }
        Ok(())
    }

    /// The thread that owns `window`, none for no window.
    fn window_thread(&mut self, window: WindowHandle) -> Read<Option<ThreadId>> {
        facts::window_thread(&mut self.api, window).map_err(Into::into)
    }

    /// The cache request of `ids`, made once.
    fn request(&mut self, ids: &[UiaPropertyId]) -> Call<A::Request> {
        if let Some(request) = self.caches.requests.get(ids) {
            return Ok(request.clone());
        }
        let made = self.api.cache_request(&ids.to_vec());
        let request = Self::local(made)?;
        self.caches.requests.insert(ids.to_vec(), request.clone());
        Ok(request)
    }

    /// Moves the focus to `object`, by `accSelect`.
    pub fn take_focus(&mut self, object: &MsaaObject<A>) -> Call<()> {
        let read = self.api.take_focus(object.object());
        Self::msaa(read)
    }

    /// The program process `process` runs, `None` for one that has ended,
    /// read unless what it runs knows it.
    pub fn program(&mut self, process: Pid) -> Read<Option<Program>> {
        if let Some(known) = self.programs.of(process) {
            return Ok(known.clone());
        }
        let read = self.reads().program(process).map_err(Into::into)?;
        self.programs.add(process, read.clone());
        Ok(read)
    }

    /// The version of the program that `run` is of, `Is(None)` for one that
    /// gives none, read once. A failure is not kept, as in NVDA, whose
    /// `_setProductInfo` sets nothing when it raises
    /// (`nvda/source/appModuleHandler.py`).
    ///
    /// The read has no time limit, so while the disk does not answer, as for a
    /// program on a network drive that is gone, this worker waits, and its
    /// program's events with it. A read that fails is made again for each window
    /// whose probe no longer stands, which is at once if it took half a second.
    pub fn version(&mut self, run: ProcessRun) -> Read<Answer<Option<ProgramVersion>>> {
        if let Some(known) = self.caches.versions.get(&run) {
            return Ok(Answer::Is(known.clone()));
        }
        let failed = |code| {
            log::handled!(
                Category::Processes,
                pid = run.pid.get(),
                code,
                "the version of a process's program could not be read"
            );
            Ok(Answer::Unreadable)
        };
        match run_state(&mut self.api, run.pid, run.created).map_err(Into::into)? {
            RunState::Runs(process) => match self.api.version(&process).map_err(Into::into)? {
                Ok(version) => {
                    self.caches.versions.insert(run, version.clone());
                    Ok(Answer::Is(version))
                }
                Err(code) => failed(code),
            },
            RunState::Ended => Ok(Answer::Unreadable),
            RunState::Refused => {
                log::handled!(
                    Category::Processes,
                    pid = run.pid.get(),
                    "the version of a process's program was not read: Windows refused to open it"
                );
                Ok(Answer::Unreadable)
            }
            RunState::Failed(code) => failed(code),
        }
    }

    /// What a window's provider is, by the raw probe.
    pub fn provider(&mut self, window: WindowHandle) -> Call<AskedProvider> {
        match self.api.provider_probe(&window) {
            Ok(probe) => facts::provider(window, probe),
            Err(unmade) => Err(unmade_error(unmade)),
        }
    }

    /// Whether a window counts as hung.
    pub fn hung(&mut self, window: WindowHandle) -> Read<bool> {
        self.reads().hung(window).map_err(Into::into)
    }

    /// The window before `window` among its siblings.
    pub fn previous_window(&mut self, window: WindowHandle) -> Read<Option<WindowHandle>> {
        self.reads().previous_window(window).map_err(Into::into)
    }

    /// The window after `window` among its siblings.
    pub fn next_window(&mut self, window: WindowHandle) -> Read<Option<WindowHandle>> {
        self.reads().next_window(window).map_err(Into::into)
    }

    /// The first of `window`'s child windows.
    pub fn top_child(&mut self, window: WindowHandle) -> Read<Option<WindowHandle>> {
        self.reads().top_child(window).map_err(Into::into)
    }

    /// Whether a window is one NVDA steps to among windows, by calls to
    /// Windows alone ([`WindowReads::usable`]).
    pub fn usable(&mut self, window: WindowHandle) -> Read<bool> {
        self.reads().usable(window).map_err(Into::into)
    }

    /// Whether `window` may be a group box, by calls to Windows alone.
    pub fn may_be_group_box(&mut self, window: WindowHandle) -> Read<bool> {
        self.reads().may_be_group_box(window).map_err(Into::into)
    }
}

impl<A: Apis> Windows for Platform<A> {
    type Miss = Missed;

    fn window(&mut self, window: WindowHandle) -> Read<Option<WindowNow>> {
        self.reads().window(window).map_err(Into::into)
    }

    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Read<Option<WindowHandle>> {
        self.reads().ancestor(window, which).map_err(Into::into)
    }

    fn desktop(&mut self) -> Read<Option<WindowHandle>> {
        self.reads().desktop().map_err(Into::into)
    }

    fn foreground(&mut self) -> Read<Option<WindowHandle>> {
        self.reads().foreground().map_err(Into::into)
    }

    fn foreground_thread(&mut self) -> Read<Option<ThreadWindows>> {
        self.reads().foreground_thread().map_err(Into::into)
    }

    fn plain(&mut self, window: WindowHandle) -> Read<PlainRead> {
        self.reads().plain(window).map_err(Into::into)
    }
}

#[cfg(test)]
mod cache_tests {
    use verbatim_log::LineKind;
    use verbatim_model::{Pid, ProgramVersion, ThreadId, WindowHandle};
    use verbatim_protocol::peer::{AppName, ProcessKey, ProcessRun, Program};
    use verbatim_rule_matcher::Answer;
    use verbatim_test_log::logged;
    use verbatim_windows_calls::api::uia::numbers::property;

    use super::{Classic, ReplayMayBlock, Runs};
    use crate::crew::WorkerId;
    use crate::scripted::{Script, el, scripted};
    use crate::worker::Worker;

    /// A worker's part holds its call caches, each request and walker as
    /// its recording id, and writing it leaves them kept: a worker
    /// restored from the part holds the same caches and saves the same
    /// part.
    #[test]
    fn a_workers_part_holds_its_caches() {
        let mut platform = scripted();
        let requests = vec![property::NAME];
        let (window, thread) = (
            WindowHandle::of::<0x40>(),
            ThreadId::new(7).expect("a thread"),
        );
        platform
            .caches
            .requests
            .insert(requests.clone(), el("request"));
        platform.caches.raw = Some(el("raw"));
        platform.caches.control = Some(el("control"));
        let classic = (thread, Classic::Formatted);
        platform.caches.classic.insert(window, classic);
        let run = ProcessRun {
            pid: Pid::of::<9>(),
            created: 1,
        };
        let version = ProgramVersion::written("16.1");
        platform.caches.versions.insert(run, version.clone());
        let worker_id = WorkerId::mint(2);
        let worker = Worker::new(worker_id, platform, ReplayMayBlock);
        let part = worker.checkpoint().expect("its part");
        let kept = worker.platform.caches();
        assert_eq!(kept.requests.get(&requests), Some(&el("request")));
        assert_eq!(kept.classic.get(&window), Some(&classic));
        let api = scripted().end();
        let restored = Worker::restore(worker_id, api, Runs::Listener, ReplayMayBlock, &part)
            .expect("restored");
        let caches = restored.platform.caches();
        assert_eq!(caches.requests.get(&requests), Some(&el("request")));
        assert_eq!(caches.raw, Some(el("raw")));
        assert_eq!(caches.control, Some(el("control")));
        assert_eq!(caches.classic.get(&window), Some(&classic));
        assert_eq!(caches.versions.get(&run), Some(&version));
        assert_eq!(restored.checkpoint().expect("its part again"), part);
    }

    /// A program's version is read once for each run of a program, a program
    /// without one included, and a read that failed is made again.
    #[test]
    fn a_version_is_kept_for_its_run_and_a_failure_is_not() {
        let run = |created| ProcessRun {
            pid: Pid::of::<9>(),
            created,
        };
        let sixteen = ProgramVersion::written("16");
        let mut platform = scripted();
        let world = platform.world();
        // Each answer in turn: one read more or fewer gives another's.
        world.version(run(1), &Err(-1));
        world.version(run(1), &Ok(sixteen.clone()));
        world.version(run(2), &Ok(None));
        for (created, answer) in [
            (1, Answer::Unreadable),
            (1, Answer::Is(sixteen.clone())),
            (1, Answer::Is(sixteen)),
            (2, Answer::Is(None)),
            (2, Answer::Is(None)),
        ] {
            assert_eq!(platform.version(run(created)), Ok(answer), "{created}");
        }
        assert!(platform.world().done(), "{platform:?}");
    }

    /// A version not read is logged with its process, and with the code of a
    /// call that failed; a program that has ended is no failure.
    #[test]
    fn a_version_not_read_is_logged_unless_its_program_has_ended() {
        let pid = Pid::of::<9>();
        let run = ProcessRun { pid, created: 1 };
        let logs = |script: &dyn Fn(&mut Script), fields: Option<&[(&'static str, &str)]>| {
            let mut platform = scripted();
            script(platform.world());
            let (read, lines) = logged(|| platform.version(run));
            assert_eq!(read, Ok(Answer::Unreadable));
            assert!(platform.world().done(), "{platform:?}");
            let written: Vec<_> = lines
                .iter()
                .map(|line| (line.kind, line.fields.clone()))
                .collect();
            let wanted = fields.map(|fields| {
                let fields = fields
                    .iter()
                    .map(|(name, value)| (*name, (*value).to_owned()));
                (LineKind::DebugWarning, fields.collect())
            });
            assert_eq!(written, Vec::from_iter(wanted));
        };
        let refused = Program {
            key: ProcessKey::Unopenable(pid),
            name: AppName::NotRead,
        };
        let coded: &[_] = &[("pid", "9"), ("code", "-5")];
        logs(&|world| _ = world.version(run, &Err(-5)), Some(coded));
        logs(&|world| _ = world.unopened(pid, -5), Some(coded));
        logs(
            &|world| _ = world.program(pid, Some(refused.clone())),
            Some(&[("pid", "9")]),
        );
        logs(&|world| _ = world.program(pid, None), None);
    }
}
