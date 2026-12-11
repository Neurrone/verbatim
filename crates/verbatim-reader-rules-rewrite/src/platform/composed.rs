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

use std::collections::BTreeMap;
use std::fmt::{self, Debug};

use verbatim_protocol::peer::{AppFailure, Program};

use verbatim_model::ThreadId;
use verbatim_model::objects::{ElementKey, HeldIds, MsaaIds, ProviderAnswer};
use verbatim_model::{CallCounts, CallKind};
use verbatim_model::{DEFECT_TARGET, Pid, WindowHandle};
use verbatim_protocol::api::msaa::{IntegerMessage, Reached, TextField};
use verbatim_protocol::api::uia::{
    CachedFailure, ElementsOr, Endpoint, TextUnit, TreeStep, UiaAttributeId, UiaPropertyId,
};
use verbatim_protocol::api::{
    ClockApi, Count, Counted, Gated, Held, LinkApi, Missed, MsaaApi, Objects, ProcessApi, Recorded,
    Replayed, Source, UiaApi, Unmade, WindowsApi,
};
use verbatim_protocol::ids::ObjectId;
use verbatim_protocol::peer::{AppName, ProcessKey, Time};
use verbatim_protocol::raw::{F64Bits, Raw, RawAnswer};
use verbatim_protocol::utf16::Utf16;

use super::{
    Access, Ancestor, Call, CallError, Condition, Field, Opens, PlainRead, Step, Stepped,
    TextLength, ThreadWindows, Value, WindowFacts, Windows, element_key,
};
use crate::answers::windows as facts;
use crate::answers::{self, Api};
use crate::execute::Segment;

/// The property a window's element is read with as a property names it.
const NATIVE_WINDOW: UiaPropertyId = UiaPropertyId(30020);

/// MSAA's `CHILDID_SELF`.
const CHILDID_SELF: i32 = 0;

/// A `VARIANT`'s type tags, of the values a condition takes.
const VT_I4: u16 = 3;
const VT_R8: u16 = 5;
const VT_BSTR: u16 = 8;
const VT_BOOL: u16 = 11;

/// Every API a reader calls, with what a reader's threads need of its
/// objects.
pub trait Apis:
    UiaApi + MsaaApi + WindowsApi + ProcessApi + ClockApi + LinkApi + Objects<Element: Send + 'static>
{
    /// Proof that the thread may block, which opening an element takes
    /// ([`super::UnopenedElement::open`]): only a thread whose work may wait
    /// on an application has one, a worker's or the registration thread's.
    type MayBlock: Opens<Self::Element> + Clone + Debug;

    /// Runs `release` on a thread that may block, after everything asked of
    /// that thread before.
    fn blocking(release: Box<dyn FnOnce() + Send>);

    /// Takes an element dropped unopened rather than opened
    /// ([`super::UnopenedElement`]): a defect, which it reports, and it
    /// releases the element on a thread that may block, never the dropping
    /// one.
    fn stray(element: Self::Element) {
        tracing::error!(target: DEFECT_TARGET,
            "an unopened element was dropped on its way; a thread that may block releases it");
        Self::blocking(Box::new(move || drop(element)));
    }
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

impl<A: Apis + verbatim_protocol::api::Live> Apis for Recorded<A> {
    type MayBlock = A::MayBlock;

    fn blocking(release: Box<dyn FnOnce() + Send>) {
        A::blocking(release);
    }
}

/// How a reader's platform runs its steps, and whether it may connect to an
/// application anew.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runs {
    /// The listener's, a callback's and a root's: every step by calls, and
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

/// An MSAA object, with its child id and how it was acquired.
pub struct MsaaObject<A: Objects> {
    object: A::Object,
    child: i32,
    acquired: Acquired,
}

#[cfg(test)]
impl<A: Objects> MsaaObject<A> {
    /// An object as a test holds it: by an event's ids, or reached with no
    /// identity, at its held child id.
    pub(crate) fn held(object: A::Object, held: HeldIds) -> Self {
        let acquired = held
            .event
            .map_or(Acquired::Reached(None), Acquired::ByEvent);
        Self {
            object,
            child: held.held_child,
            acquired,
        }
    }
}

impl<A: Objects> Clone for MsaaObject<A> {
    fn clone(&self) -> Self {
        Self {
            object: self.object.clone(),
            child: self.child,
            acquired: self.acquired.clone(),
        }
    }
}

impl<A: Objects> Debug for MsaaObject<A> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MsaaObject")
            .field("object", &self.object)
            .field("child", &self.child)
            .field("acquired", &self.acquired)
            .finish()
    }
}

/// An MSAA object is written in a hand-off's content as its API object
/// (`docs/design/recording.md`, section 3.3).
impl<A: Objects> serde::Serialize for MsaaObject<A>
where
    A::Object: serde::Serialize,
{
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.object.serialize(serializer)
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

    /// Takes an element dropped unopened ([`Apis::stray`]).
    pub fn stray(element: A::Element) {
        A::stray(element);
    }

    /// The time now.
    pub fn now(&mut self) -> Time {
        Time(self.api.now())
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

    /// The focused element, with `cache` cached.
    pub fn focused(&mut self, cache: &[UiaPropertyId]) -> Call<A::Element> {
        let request = self.request(cache)?;
        let read = self.api.focused(&request);
        Self::uia(read)
    }

    /// A window's element, with `cache` cached: a new connection to its
    /// application.
    pub fn window_element(
        &mut self,
        window: WindowHandle,
        cache: &[UiaPropertyId],
    ) -> Call<A::Element> {
        if self.runs == Runs::Listener {
            // A defect, which an end-to-end run fails on; the call is still
            // made.
            tracing::error!(target: DEFECT_TARGET, window = window.0,
                "the listener made a new connection to an application (ElementFromHandle)");
        }
        let request = self.request(cache)?;
        let read = self.api.element_from_handle(&window, &request);
        Self::uia(read)
    }

    /// The element again, with `cache` cached anew.
    pub fn refresh(&mut self, element: &A::Element, cache: &[UiaPropertyId]) -> Call<A::Element> {
        let request = self.request(cache)?;
        let read = self.api.refill(element, &request);
        Self::uia(read)
    }

    /// A property's cached value.
    pub fn cached(
        &mut self,
        element: &A::Element,
        property: UiaPropertyId,
        access: Access,
    ) -> Call<Value> {
        let ignore = access == Access::IgnoreDefault;
        match self.api.cached(element, &property, &ignore) {
            Ok(Ok(read)) => answers::value(&read),
            Ok(Err(CachedFailure::Failed(code))) => Err(answers::failure(Api::Uia, code)),
            Ok(Err(CachedFailure::NotRequested)) => {
                tracing::error!(target: DEFECT_TARGET, property = property.0,
                    "a cached read of a property its request did not hold");
                Err(CallError::Defect)
            }
            Err(miss) => Err(missed(miss)),
        }
    }

    /// A property's current value.
    pub fn current(
        &mut self,
        element: &A::Element,
        property: UiaPropertyId,
        access: Access,
    ) -> Call<Value> {
        let ignore = access == Access::IgnoreDefault;
        let read = self.api.current(element, &property, &ignore);
        answers::value(&Self::uia(read)?)
    }

    /// The elements a property's current value names, each read with its
    /// own window cached.
    pub fn elements(
        &mut self,
        element: &A::Element,
        property: UiaPropertyId,
    ) -> Call<Vec<A::Element>> {
        let read = self.api.current_elements(element, &property);
        let named = match Self::uia(read)? {
            ElementsOr::Elements(named) => named,
            ElementsOr::Value(value) => {
                return match answers::value(&value)? {
                    Value::Absent => Ok(Vec::new()),
                    Value::Bool(_)
                    | Value::I4(_)
                    | Value::R8(_)
                    | Value::Text(_)
                    | Value::I4s(_)
                    | Value::R8s(_)
                    | Value::Mixed => Err(CallError::Failed(AppFailure::Unreadable)),
                };
            }
        };
        let request = self.request(&[NATIVE_WINDOW])?;
        let mut built = Vec::with_capacity(named.len());
        for named in &named {
            let read = self.api.refill(named, &request);
            built.push(Self::uia(read)?);
        }
        Ok(built)
    }

    /// An element's runtime id, as its key.
    pub fn runtime_id(&mut self, element: &A::Element) -> Call<ElementKey> {
        let read = self.api.runtime_id(element);
        element_key(Self::local(read)?)
    }

    /// Whether two elements are the same.
    pub fn same(&mut self, one: &A::Element, other: &A::Element) -> Call<bool> {
        let read = self.api.compare_elements(one, other);
        Self::uia(read)
    }

    /// A step through `view`'s tree, with `cache` cached.
    pub fn walk(
        &mut self,
        from: &A::Element,
        to: TreeStep,
        view: &Condition,
        cache: &[UiaPropertyId],
    ) -> Call<Option<A::Element>> {
        let walker = self.walker(view)?;
        let request = self.request(cache)?;
        let read = self.api.walk(&walker, from, &to, &request);
        Self::uia(read)
    }

    /// The walker of `view`, the raw and control views' made once.
    fn walker(&mut self, view: &Condition) -> Call<A::Walker> {
        match view {
            Condition::Raw => {
                if let Some(walker) = &self.raw {
                    return Ok(walker.clone());
                }
                let made = self.api.raw_view_walker();
                let walker = Self::local(made)?;
                Ok(self.raw.insert(walker).clone())
            }
            Condition::Control => {
                if let Some(walker) = &self.control {
                    return Ok(walker.clone());
                }
                let made = self.api.control_view_walker();
                let walker = Self::local(made)?;
                Ok(self.control.insert(walker).clone())
            }
            condition @ (Condition::Property(..) | Condition::Not(_)) => {
                let condition = self.condition(condition)?;
                let made = self.api.tree_walker(&condition);
                Self::local(made)
            }
        }
    }

    fn condition(&mut self, condition: &Condition) -> Call<A::Condition> {
        let made = match condition {
            Condition::Raw => self.api.raw_condition(),
            Condition::Control => self.api.control_condition(),
            Condition::Property(id, value) => {
                let value = variant(value)?;
                self.api.property_condition(id, &value)
            }
            Condition::Not(inner) => {
                let inner = self.condition(inner)?;
                self.api.not_condition(&inner)
            }
        };
        Self::local(made)
    }

    /// The element's text pattern, `None` for an element with no text: a
    /// miss, which the text step's taker answers, not a failure.
    fn text_pattern(&mut self, element: &A::Element) -> Call<Option<A::Pattern>> {
        let read = self.api.text_pattern(element);
        Self::uia(read)
    }

    /// The element's document range, `None` for an element with no text.
    pub fn document(&mut self, element: &A::Element) -> Call<Option<A::Range>> {
        let Some(pattern) = self.text_pattern(element)? else {
            return Ok(None);
        };
        let read = self.api.document_range(&pattern);
        Self::uia(read).map(Some)
    }

    /// The element's selection, `None` for an element with no text.
    pub fn selection(&mut self, element: &A::Element) -> Call<Option<Vec<A::Range>>> {
        let Some(pattern) = self.text_pattern(element)? else {
            return Ok(None);
        };
        let read = self.api.selection(&pattern);
        Self::uia(read).map(Some)
    }

    /// The element's visible ranges, `None` for an element with no text.
    pub fn visible(&mut self, element: &A::Element) -> Call<Option<Vec<A::Range>>> {
        let Some(pattern) = self.text_pattern(element)? else {
            return Ok(None);
        };
        let read = self.api.visible_ranges(&pattern);
        Self::uia(read).map(Some)
    }

    /// A range's text.
    pub fn text(&mut self, range: &A::Range, length: TextLength) -> Call<Vec<u16>> {
        // UI Automation takes -1 as no limit.
        let most = match length {
            TextLength::Most(most) => most.signed(),
            TextLength::Whole => -1,
        };
        let read = self.api.text(range, &most);
        Ok(Self::uia(read)?.units().to_vec())
    }

    /// Where an endpoint of `range` lies against one of `other`.
    pub fn compare(
        &mut self,
        range: &A::Range,
        end: Endpoint,
        other: &A::Range,
        other_end: Endpoint,
    ) -> Call<i64> {
        let read = self.api.compare_endpoints(range, &end, other, &other_end);
        Self::uia(read).map(i64::from)
    }

    /// `range` changed by `change` on a copy, since no call changes a
    /// range the steps hold.
    fn changed(
        &mut self,
        range: &A::Range,
        change: impl FnOnce(&mut Self, &A::Range) -> Call<()>,
    ) -> Call<A::Range> {
        let read = self.api.clone_range(range);
        let copy = Self::uia(read)?;
        change(self, &copy)?;
        Ok(copy)
    }

    /// `range` expanded to its enclosing unit.
    pub fn expand(&mut self, range: &A::Range, to: TextUnit) -> Call<A::Range> {
        self.changed(range, |platform, copy| {
            let read = platform.api.expand_to_enclosing_unit(copy, &to);
            Self::uia(read)
        })
    }

    /// `range` moved by `count` units, with how many it moved.
    pub fn move_by(&mut self, range: &A::Range, by: TextUnit, count: i32) -> Call<(A::Range, i32)> {
        let mut moved = 0;
        let copy = self.changed(range, |platform, copy| {
            let read = platform.api.move_by(copy, &by, &count);
            moved = Self::uia(read)?;
            Ok(())
        })?;
        Ok((copy, moved))
    }

    /// `range` with its end moved by `characters` characters.
    pub fn extend(&mut self, range: &A::Range, characters: i32) -> Call<A::Range> {
        self.changed(range, |platform, copy| {
            let read = platform.api.move_endpoint_by_unit(
                copy,
                &Endpoint::End,
                &TextUnit::Character,
                &characters,
            );
            Self::uia(read).map(drop)
        })
    }

    /// `range` with its endpoint `end` moved to `other`'s `other_end`.
    pub fn set_end(
        &mut self,
        range: &A::Range,
        end: Endpoint,
        other: &A::Range,
        other_end: Endpoint,
    ) -> Call<A::Range> {
        self.changed(range, |platform, copy| {
            let read = platform
                .api
                .move_endpoint_by_range(copy, &end, other, &other_end);
            Self::uia(read)
        })
    }

    /// A text attribute's value over `range`.
    pub fn attribute(&mut self, range: &A::Range, attribute: UiaAttributeId) -> Call<Value> {
        let read = self.api.attribute_value(range, &attribute);
        answers::value(&Self::uia(read)?)
    }

    /// The name of locale `id`, `None` for one with none. A miss answers
    /// none.
    pub fn locale(&mut self, id: i32) -> Option<String> {
        let id = u32::try_from(id).ok()?;
        match self.api.locale_name(&id) {
            Ok(name) => name.as_ref().map(Utf16::lossy),
            Err(miss) => {
                let Missed = miss.into();
                None
            }
        }
    }

    /// Selects `range`.
    pub fn select(&mut self, range: &A::Range) -> Call<()> {
        let read = self.api.select(range);
        Self::uia(read)
    }

    /// Moves the focus to `element`.
    pub fn set_focus(&mut self, element: &A::Element) -> Call<()> {
        let read = self.api.set_focus(element);
        Self::uia(read)
    }

    /// Moves the focus to `object`, by `accSelect`.
    pub fn take_focus(&mut self, object: &MsaaObject<A>) -> Call<()> {
        let read = self.api.take_focus(&object.object);
        Self::msaa(read)
    }

    /// The program process `process` runs, `None` for one that has ended.
    /// A miss answers one whose facts are not read, as a process that
    /// cannot be opened is told.
    pub fn program(&mut self, process: Pid) -> Option<Program> {
        facts::program(&mut self.api, process).unwrap_or_else(|miss| {
            let Missed = miss.into();
            Some(Program {
                key: ProcessKey::Unopenable(process),
                name: AppName::NotRead,
            })
        })
    }

    /// What a window's provider is, by the raw probe.
    pub fn provider(&mut self, window: WindowHandle) -> Call<ProviderAnswer> {
        match self.api.provider_probe(&window) {
            Ok(probe) => facts::provider(probe),
            Err(unmade) => Err(unmade_error(unmade)),
        }
    }

    /// Whether a window counts as hung. A miss answers that it does not.
    pub fn hung(&mut self, window: WindowHandle) -> bool {
        facts::hang_state(&mut self.api, window).map_or_else(
            |miss| {
                let Missed = miss.into();
                false
            },
            facts::Readability::is_hung,
        )
    }

    /// Whether this process can open the input desktop now
    /// (`OpenInputDesktop`), NVDA's test after a desktop switch
    /// (`processDesktopSwitchWinEvent`): it can on the user's desktop and
    /// cannot on the secure desktop. A miss answers that it does not open,
    /// as a failed open.
    pub fn input_desktop_opens(&mut self) -> bool {
        self.api.input_desktop_opens().unwrap_or_else(|miss| {
            let Missed = miss.into();
            false
        })
    }

    /// Sends a window a message whose parameters and answer are integers. A
    /// send that failed is the window's end when `IsWindow` says the window
    /// is gone, since `SMTO_ERRORONEXIT` fails a send whose window's thread
    /// ended, and the application's failure otherwise.
    pub fn message(
        &mut self,
        window: WindowHandle,
        sent: IntegerMessage,
        w: u64,
        l: i64,
    ) -> Call<i64> {
        // Conversions a 64-bit target never fails: a failure is a defect.
        let (Ok(w), Ok(l)) = (usize::try_from(w), isize::try_from(l)) else {
            tracing::error!(target: DEFECT_TARGET, w, l,
                "a window message's parameters do not fit the platform's");
            return Err(CallError::Defect);
        };
        match self.api.send_message(&window, &sent, &w, &l) {
            Ok(Ok(answer)) => i64::try_from(answer).map_err(|error| {
                tracing::error!(target: DEFECT_TARGET, answer, %error,
                    "a window message's answer does not fit an i64");
                CallError::Defect
            }),
            Ok(Err(code)) => match self.api.is_window(&window) {
                Ok(true) => Err(CallError::Failed(AppFailure::of_code(code))),
                Ok(false) => Err(CallError::Gone),
                Err(miss) => Err(missed(miss)),
            },
            Err(unmade) => Err(unmade_error(unmade)),
        }
    }

    /// The MSAA object an event's ids name.
    pub fn object(&mut self, ids: MsaaIds) -> Call<MsaaObject<A>> {
        let read = self
            .api
            .object_from_event(&ids.window, &ids.object, &ids.child);
        let (object, child) = Self::msaa(read)?;
        Ok(MsaaObject {
            object,
            child,
            acquired: Acquired::ByEvent(ids),
        })
    }

    /// The window an MSAA object is in.
    pub fn object_window(&mut self, object: &MsaaObject<A>) -> Call<WindowHandle> {
        let read = self.api.window_of(&object.object);
        // An object that names no window is one no reader can place.
        Self::msaa(read)?.ok_or(CallError::Failed(AppFailure::Unreadable))
    }

    /// An MSAA object's event ids and the child id it holds.
    pub fn object_ids(&mut self, object: &MsaaObject<A>) -> HeldIds {
        let event = match &object.acquired {
            Acquired::ByEvent(ids) => Some(*ids),
            Acquired::Reached(_) => self.object_address(object),
        };
        HeldIds {
            event,
            held_child: object.child,
        }
    }

    /// An MSAA object's identity string, `None` for one with none, or whose
    /// read failed.
    pub fn object_identity(&mut self, object: &MsaaObject<A>) -> Option<Vec<u8>> {
        match &object.acquired {
            Acquired::ByEvent(_) => self.read_identity(&object.object),
            Acquired::Reached(identity) => identity.clone(),
        }
    }

    /// The identity string `object` gives, read now: its query for
    /// `IAccIdentity`, then, when it has one, the string, each a call into
    /// the application, as NVDA's are
    /// (`nvda/source/IAccessibleHandler/__init__.py` 1110 to 1112). A
    /// failure is logged here, its taker, and is none, as NVDA's identity
    /// read takes a failure as none
    /// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 798 to 801). A
    /// miss answers none.
    fn read_identity(&mut self, object: &A::Object) -> Option<Vec<u8>> {
        match self.api.query_identity(object) {
            Ok(Ok(true)) => {}
            Ok(Ok(false)) => return None,
            Ok(Err(code)) => {
                answers::failure(Api::Msaa, code).log_taken("an MSAA identity read is no identity");
                return None;
            }
            Err(Unmade::Refused) => {
                CallError::Refused.log_taken("an MSAA identity read is no identity");
                return None;
            }
            Err(Unmade::Missed(miss)) => {
                let Missed = miss.into();
                return None;
            }
        }
        match self.api.identity_string(object) {
            Ok(Ok(identity)) => identity,
            Ok(Err(code)) => {
                answers::failure(Api::Msaa, code).log_taken("an MSAA identity read is no identity");
                None
            }
            Err(Unmade::Refused) => {
                CallError::Refused.log_taken("an MSAA identity read is no identity");
                None
            }
            Err(Unmade::Missed(miss)) => {
                let Missed = miss.into();
                None
            }
        }
    }

    /// The event ids an MSAA object's identity string names, `None` for
    /// none. A miss answers none.
    pub fn object_address(&mut self, object: &MsaaObject<A>) -> Option<MsaaIds> {
        let identity = self.object_identity(object)?;
        let (window, object, child) = match self.api.address_of(&identity) {
            Ok(Ok(address)) => address?,
            // Taken as no address, as NVDA takes any failure of its read.
            Ok(Err(code)) => {
                tracing::error!(target: DEFECT_TARGET, code,
                    "oleacc's services could not be made on a reader's thread");
                return None;
            }
            Err(miss) => {
                let Missed = miss.into();
                return None;
            }
        };
        Some(MsaaIds {
            window: WindowHandle::from(window),
            object,
            child,
        })
    }

    /// Whether two MSAA objects are the same, by their canonical
    /// `IUnknown`. A miss answers that they are not.
    pub fn same_object(&mut self, one: &MsaaObject<A>, other: &MsaaObject<A>) -> bool {
        let mut canonical = |object: &MsaaObject<A>| match self.api.canonical(&object.object) {
            Ok(address) => address,
            Err(miss) => {
                let Missed = miss.into();
                None
            }
        };
        match (canonical(one), canonical(other)) {
            (Some(one), Some(other)) => one == other,
            _ => false,
        }
    }

    /// An MSAA object's field.
    pub fn field(&mut self, object: &MsaaObject<A>, field: Field) -> Call<Value> {
        let text = |platform: &mut Self, field| {
            let read = platform.api.text_field(&object.object, &field);
            Ok(Value::Text(Self::msaa(read)?.lossy()))
        };
        match field {
            Field::Name => text(self, TextField::Name),
            Field::Value => text(self, TextField::Value),
            Field::Description => text(self, TextField::Description),
            Field::Shortcut => text(self, TextField::Shortcut),
            Field::Role => {
                let read = self.api.role(&object.object);
                answers::value(&Self::msaa(read)?)
            }
            Field::State => {
                let read = self.api.state(&object.object);
                answers::value(&Self::msaa(read)?)
            }
            Field::Location => {
                let read = self.api.location(&object.object);
                let (left, top, width, height) = Self::msaa(read)?;
                Ok(Value::I4s(vec![left, top, width, height]))
            }
        }
    }

    /// `object`, reached from another object, its identity read once.
    fn reached(&mut self, object: A::Object) -> MsaaObject<A> {
        let identity = self.read_identity(&object);
        MsaaObject {
            object,
            child: CHILDID_SELF,
            acquired: Acquired::Reached(identity),
        }
    }

    /// The child `child` of `object`, reached from it.
    fn reached_child(&mut self, object: &MsaaObject<A>, child: i32) -> MsaaObject<A> {
        match self.api.with_child(&object.object, &child) {
            Ok(made) => {
                let mut reached = self.reached(made);
                reached.child = child;
                reached
            }
            Err(miss) => miss_as_child(object, child, miss),
        }
    }

    /// What a step reached from `object`, as an object of its own.
    fn reach(
        &mut self,
        object: &MsaaObject<A>,
        reached: Reached<A::Object>,
    ) -> Option<MsaaObject<A>> {
        match reached {
            Reached::Nothing | Reached::Other => None,
            Reached::Child(child) => Some(self.reached_child(object, child)),
            Reached::Object(reached) => Some(self.reached(reached)),
        }
    }

    /// An MSAA object's parent.
    pub fn object_parent(&mut self, object: &MsaaObject<A>) -> Call<Option<MsaaObject<A>>> {
        let read = self.api.parent(&object.object);
        Ok(Self::msaa(read)?.map(|parent| self.reached(parent)))
    }

    /// An MSAA object's children: `accChildCount`, then, for a count above
    /// zero, `AccessibleChildren` of that many from the first, as NVDA's
    /// `accessibleChildren(ia, 0, ia.accChildCount)`. A failed count fails
    /// the read.
    pub fn object_children(&mut self, object: &MsaaObject<A>) -> Call<Vec<MsaaObject<A>>> {
        let count = self.api.child_count(&object.object);
        // A count of zero or below names no child, so nothing is asked.
        let Some(count) = usize::try_from(Self::msaa(count)?)
            .ok()
            .filter(|count| *count > 0)
        else {
            return Ok(Vec::new());
        };
        let read = self.api.children(&object.object, &0, &count);
        let children = Self::msaa(read)?;
        Ok(children
            .into_iter()
            .filter_map(|child| self.reach(object, child))
            .collect())
    }

    /// How many children an MSAA object has.
    pub fn object_child_count(&mut self, object: &MsaaObject<A>) -> Call<i32> {
        let read = self.api.child_count(&object.object);
        Self::msaa(read)
    }

    /// The object with the focus inside an MSAA object.
    pub fn object_focus(&mut self, object: &MsaaObject<A>) -> Call<Option<MsaaObject<A>>> {
        let read = self.api.focus(&object.object);
        Ok(match Self::msaa(read)? {
            // The object itself has the focus.
            Reached::Child(CHILDID_SELF) => Some(object.clone()),
            reached @ (Reached::Nothing
            | Reached::Child(_)
            | Reached::Object(_)
            | Reached::Other) => self.reach(object, reached),
        })
    }

    /// A step from an MSAA object.
    pub fn object_step(
        &mut self,
        object: &MsaaObject<A>,
        step: Step,
    ) -> Call<Stepped<MsaaObject<A>>> {
        let reached = match step {
            Step::Navigate(direction) => {
                let read = self.api.navigate(&object.object, &direction);
                Self::msaa(read)?
            }
            // NVDA's `accessibleChildren(obj, 0, 1)`.
            Step::FirstOfChildren => self.only_child(object, 0)?,
            Step::LastOfChildren => {
                // NVDA's `accChildCount`, then `accessibleChildren` from
                // the last place for one; a count that failed in the
                // application is none, as NVDA's `COMError` gives 0, but one
                // refused or missed is no fact about it.
                let count = match self.api.child_count(&object.object) {
                    Ok(Ok(count)) => count,
                    Ok(Err(_)) => 0,
                    Err(unmade) => return Err(unmade_error(unmade)),
                };
                match count.checked_sub(1).filter(|last| *last >= 0) {
                    Some(last) => self.only_child(object, last)?,
                    None => Reached::Nothing,
                }
            }
        };
        Ok(match reached {
            Reached::Nothing | Reached::Other => Stepped::Nothing,
            Reached::Child(child) => Stepped::Child(child),
            Reached::Object(reached) => Stepped::Object(self.reached(reached)),
        })
    }

    /// The one child `AccessibleChildren` gives from place `start`, nothing
    /// for none.
    fn only_child(&mut self, object: &MsaaObject<A>, start: i32) -> Call<Reached<A::Object>> {
        let read = self.api.children(&object.object, &start, &1);
        Ok(match Self::msaa(read)?.into_iter().next() {
            Some(child) => child,
            // No child at that place, as NVDA's empty list.
            None => Reached::Nothing,
        })
    }

    /// The MSAA object `object`'s `IAccessible` names at child id `child`,
    /// as NVDA makes an object of another's `IAccessible` and a child id:
    /// no call into the application.
    pub fn object_child(&mut self, object: &MsaaObject<A>, child: i32) -> MsaaObject<A> {
        let made = match self.api.with_child(&object.object, &child) {
            Ok(made) => made,
            Err(miss) => return miss_as_child(object, child, miss),
        };
        match &object.acquired {
            Acquired::ByEvent(ids) => MsaaObject {
                object: made,
                child,
                acquired: Acquired::ByEvent(MsaaIds { child, ..*ids }),
            },
            Acquired::Reached(_) => {
                let mut reached = self.reached(made);
                reached.child = child;
                reached
            }
        }
    }
}

/// A miss of an object at another child id, answered with the object
/// itself at that child id, so the replay runs on.
fn miss_as_child<A: Apis>(object: &MsaaObject<A>, child: i32, miss: A::Miss) -> MsaaObject<A> {
    let Missed = miss.into();
    MsaaObject {
        child,
        ..object.clone()
    }
}

impl<A: Apis> Windows for Platform<A> {
    /// A miss answers no window.
    fn window(&mut self, window: WindowHandle) -> Option<WindowFacts> {
        facts::window_facts(&mut self.api, window).unwrap_or_else(none)
    }

    /// A miss answers no ancestor.
    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Option<WindowHandle> {
        facts::ancestor(&mut self.api, window, which).unwrap_or_else(none)
    }

    /// A miss answers none.
    fn desktop(&mut self) -> Option<WindowHandle> {
        WindowsApi::desktop(&mut self.api).unwrap_or_else(none)
    }

    /// A miss answers none.
    fn foreground(&mut self) -> Option<WindowHandle> {
        WindowsApi::foreground(&mut self.api).unwrap_or_else(none)
    }

    /// A miss answers none.
    fn foreground_thread(&mut self) -> Option<ThreadWindows> {
        facts::foreground_thread(&mut self.api).unwrap_or_else(none)
    }

    /// A miss answers a window gone.
    fn plain(&mut self, window: WindowHandle) -> PlainRead {
        facts::plain(&mut self.api, window).unwrap_or_else(|miss| {
            let Missed = miss.into();
            PlainRead::Gone
        })
    }
}

/// A read with no failure answers none on a miss.
fn none<T>(miss: impl Into<Missed>) -> Option<T> {
    let Missed = miss.into();
    None
}

/// A condition's value as UI Automation takes it, as its `VARIANT`.
fn variant(value: &Value) -> Call<Raw> {
    let (vt, v) = match value {
        Value::Bool(value) => (VT_BOOL, Raw::Bool(*value)),
        Value::I4(value) => (VT_I4, Raw::Int(i64::from(*value))),
        Value::R8(value) => (VT_R8, Raw::Float(F64Bits::of(*value))),
        Value::Text(value) => (VT_BSTR, Raw::Str(Utf16::from(value.as_str()))),
        Value::Absent | Value::Mixed | Value::I4s(_) | Value::R8s(_) => {
            tracing::error!(target: DEFECT_TARGET, ?value,
                "a condition on a value UI Automation's conditions do not take");
            return Err(CallError::Defect);
        }
    };
    Ok(Raw::Variant(Box::new(RawAnswer { vt, v })))
}
