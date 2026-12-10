//! The Windows `Platform`: the calls of
//! `verbatim_reader_rules_rewrite::platform::Platform`, each one call of UI
//! Automation, MSAA or Windows, its error parsed once into the trait's
//! `CallError` and its value into the trait's `Value`, and each Windows
//! function's 0 or empty answer for "none" into the trait's `None`
//! (`books/dev/src/reference/crates/verbatim-reader-windows.md`).

use std::collections::BTreeMap;

use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomationCondition, IUIAutomationElement, IUIAutomationElementArray,
    IUIAutomationTextPattern, IUIAutomationTextRange, IUIAutomationTreeWalker, TextUnit,
    TextUnit_Character, TextUnit_Document, TextUnit_Line, TextUnit_Page, TextUnit_Paragraph,
    TextUnit_Word, UIA_PROPERTY_ID, UIA_TEXTATTRIBUTE_ID,
};
use windows::core::Interface;

use verbatim_ia2::{Accessible, IntegerMessage, Reached, TextField, Unanswered};
use verbatim_model::peer::window::ServingProcess;
use verbatim_model::peer::{AppFailure, ElementKey, Program, Time};
use verbatim_model::peer::{HeldIds, MsaaIds, ProviderAnswer};
use verbatim_model::{DEFECT_TARGET, Pid, WindowHandle};
use verbatim_reader_rules_rewrite::execute::Segment;
use verbatim_reader_rules_rewrite::platform::{
    Abandoned, Access, Ancestor, Call, CallError, Condition, End, Field, Opens, PlainRead,
    Platform, RangeUnit, Step as ObjectStep, Stepped, TextLength, ThreadWindows, Value, Walk,
    WindowFacts, Windows, element_key,
};
use verbatim_recording::raw::Raw;
use verbatim_recording::recorder::ObjectRef;
use verbatim_recording::utf16::Utf16;
use verbatim_uia::text::{Endpoint, TextPatternExt, TextRangeExt};
use verbatim_uia::{ById, ByIdExt, CachedRead, CallFailure, IdRequest, InMta, Step, Uia, Variant};
use verbatim_win32::threads::{MayBlock, Mta};

use crate::events::Hearing;

/// The property a window's element is read with as a property names it.
const NATIVE_WINDOW: i32 = 30020;

/// How a platform answers the steps a remote program may run as one: the
/// listener's by calls alone, an outpost's by programs.
pub trait Programs: Sized {
    /// What a platform that runs its programs keeps for its life, made on
    /// its own thread: a worker's programs are made and run on the thread
    /// that made its client.
    type Cache: Default;

    /// Answers `segment`.
    ///
    /// # Errors
    ///
    /// [`Abandoned`] when a call was refused, which stops the run.
    fn run_segment(
        platform: &mut WinPlatform<Self>,
        segment: Segment<'_, WinPlatform<Self>>,
    ) -> Result<(), Abandoned>;

    /// Told that the executor makes a new connection to `window`'s
    /// application (`ElementFromHandle`), as it does next.
    fn connects(window: WindowHandle);
}

/// The listener's platform, and a callback's and a root's: every step by
/// calls, with no program cache, so the listener cannot build a program.
#[derive(Debug)]
pub struct CallsOnly;

impl Programs for CallsOnly {
    type Cache = ();

    fn run_segment(
        platform: &mut WinPlatform<Self>,
        segment: Segment<'_, WinPlatform<Self>>,
    ) -> Result<(), Abandoned> {
        segment.by_calls(platform)
    }

    /// Only an application's outpost connects to it anew, so the listener
    /// reads every focus from elements it holds (`books/dev/src/reference/uia-bugs.md`,
    /// "A new connection fails while another process's remote operation is
    /// queued"): a step that connects is a defect, which an end-to-end run
    /// fails on, and the call is still made.
    fn connects(window: WindowHandle) {
        tracing::error!(target: DEFECT_TARGET, window = window.0,
            "the listener made a new connection to an application (ElementFromHandle)");
    }
}

/// A UI Automation element, which crosses between the threads of the
/// apartment.
///
/// One on its way to a worker or the registration thread is an
/// `UnopenedElement`, which only a thread where blocking is allowed opens,
/// with its `MayBlock`, since the element's last release can wait on its
/// application. A reader's main or hook thread, or a callback thread, has
/// none, so it cannot open one, with nothing or any other value:
///
/// ```compile_fail
/// use verbatim_reader_rules_rewrite::platform::UnopenedElement;
/// use verbatim_reader_windows::platform::Element;
///
/// fn on_the_main_thread(element: UnopenedElement<Element>) -> Element {
///     element.open(&())
/// }
/// ```
#[derive(Clone, Debug)]
pub struct Element(InMta<ById>, Rid);

impl Element {
    /// An element this thread received, in the apartment, given its
    /// recording id.
    #[must_use]
    pub fn new(mta: &Mta, element: ById) -> Self {
        Self(InMta::new(mta, element), Rid::mint())
    }

    /// An event's sender, delivered to this thread, under the recording id
    /// its `callback` line gave it.
    #[must_use]
    pub(crate) fn delivered(mta: &Mta, element: ById) -> Self {
        Self(
            InMta::new(mta, element),
            Rid(verbatim_uia::delivered_sender()),
        )
    }

    /// Its recording id, raw.
    pub(crate) fn raw(&self) -> Raw {
        self.1.raw()
    }

    /// The element, to call on this thread, in the apartment.
    pub(crate) fn of(&self, mta: &Mta) -> &ById {
        self.0.get(mta)
    }
}

/// An MSAA object, with how it was acquired.
#[derive(Clone, Debug)]
pub struct Object {
    accessible: Accessible,
    acquired: Acquired,
    id: Rid,
}

/// A UI Automation text range, which no call changes, with its recording
/// id.
#[derive(Clone, Debug)]
pub struct Range {
    range: IUIAutomationTextRange,
    id: Rid,
}

impl Range {
    /// A range this thread received, given its recording id.
    pub(crate) fn new(range: IUIAutomationTextRange) -> Self {
        Self {
            range,
            id: Rid::mint(),
        }
    }

    /// Another reference to the same range, `range`, under this one's
    /// recording id.
    pub(crate) fn again(&self, range: IUIAutomationTextRange) -> Self {
        Self {
            range,
            id: self.id.clone(),
        }
    }

    /// The range, to call.
    #[must_use]
    pub const fn com(&self) -> &IUIAutomationTextRange {
        &self.range
    }

    /// Its recording id, raw.
    pub(crate) fn raw(&self) -> Raw {
        self.id.raw()
    }
}

/// An element, a range or an MSAA object is written in a hand-off's
/// content as its recording id (`docs/design/recording.md`, section 3.3).
impl serde::Serialize for Element {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.1.raw().serialize(serializer)
    }
}

impl serde::Serialize for Range {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.id.raw().serialize(serializer)
    }
}

impl serde::Serialize for Object {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.id.raw().serialize(serializer)
    }
}

/// One reference's recording id: minted by the thread that received the
/// reference, and written as a `release` line when the reference's wrapper
/// drops, on whatever thread, after the reference is released. A clone is
/// another reference to the same object, so it keeps the id and writes its
/// own release (`docs/design/recording.md`, section 3.1).
#[derive(Debug)]
pub(crate) struct Rid(ObjectRef);

impl Rid {
    /// The calling thread's next id.
    pub(crate) fn mint() -> Self {
        Self(verbatim_recording::recorder::get().mint())
    }

    /// The id, raw, or null where the process does not record.
    pub(crate) const fn raw(&self) -> Raw {
        match self.0 {
            ObjectRef::Id(id) => Raw::Object(id),
            ObjectRef::Off => Raw::Null,
        }
    }
}

impl Clone for Rid {
    fn clone(&self) -> Self {
        Self(self.0)
    }
}

impl Drop for Rid {
    fn drop(&mut self) {
        verbatim_recording::recorder::get().release(self.0);
    }
}

/// Makes `make`, a call into Windows or an application, written as a
/// `call` line of `kind` with the raw arguments `args`, and an `answer`
/// line with what `raw` reads of its answer, or its failure's code, never
/// the failure as decoded (`docs/design/recording.md`, section 3.1).
pub(crate) fn record<T>(
    kind: &str,
    args: impl FnOnce() -> Vec<Raw>,
    make: impl FnOnce() -> windows::core::Result<T>,
    raw: impl FnOnce(&T) -> Raw,
) -> windows::core::Result<T> {
    verbatim_recording::recorder::get().call(kind, args, make, |answer| match answer {
        Ok(answer) => raw(answer),
        Err(error) => Raw::Hresult(error.code().0),
    })
}

/// A window handle, raw.
fn window_raw(window: WindowHandle) -> Raw {
    Raw::handle(isize::from(window))
}

/// A string, raw.
fn text_raw(text: &str) -> Raw {
    Raw::Str(Utf16::from(text))
}

/// A cache request's property ids, raw.
fn ids_raw(ids: &[i32]) -> Raw {
    Raw::List(ids.iter().map(|id| Raw::Int(i64::from(*id))).collect())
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

/// The calls a reader makes on Windows. One is made on the thread that
/// makes its calls, in the apartment, with its own client and call caches.
pub struct WinPlatform<M: Programs> {
    mta: Mta,
    uia: Uia,
    /// The cache requests made, by the property ids they ask: a local
    /// object each, kept so that a request is built once.
    requests: BTreeMap<Vec<i32>, IdRequest>,
    /// The walkers of the raw and control views, built at their first use.
    raw: Option<IUIAutomationTreeWalker>,
    control: Option<IUIAutomationTreeWalker>,
    programs: M,
    /// What it keeps to run its programs.
    cache: M::Cache,
}

impl<M: Programs> std::fmt::Debug for WinPlatform<M> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WinPlatform")
            .field("requests", &self.requests.len())
            .finish_non_exhaustive()
    }
}

impl<M: Programs> WinPlatform<M> {
    /// A platform on this thread, which `mta` says is in the apartment,
    /// with a client of its own, as a worker's is.
    ///
    /// # Errors
    ///
    /// The COM error when the client cannot be made.
    pub fn new(mta: Mta, programs: M) -> windows::core::Result<Self> {
        Ok(Self::with_client(mta, Uia::new()?, programs))
    }

    /// A platform on this thread, which `mta` says is in the apartment,
    /// on the process's shared client, with empty call caches, as a
    /// callback's and the root's are, so that no client is made per event.
    #[must_use]
    pub fn shared<D>(mta: Mta, hearing: &Hearing<D>, programs: M) -> Self {
        let uia = hearing.client(&mta);
        Self::with_client(mta, uia, programs)
    }

    fn with_client(mta: Mta, uia: Uia, programs: M) -> Self {
        Self {
            mta,
            uia,
            requests: BTreeMap::new(),
            raw: None,
            control: None,
            programs,
            cache: M::Cache::default(),
        }
    }

    /// Ends the platform, giving back its thread's proof of the apartment,
    /// once it holds no object.
    #[must_use]
    pub fn end(self) -> Mta {
        self.mta
    }

    /// The programs it runs.
    pub const fn programs(&mut self) -> &mut M {
        &mut self.programs
    }

    /// What it keeps to run them.
    pub const fn cache(&mut self) -> &mut M::Cache {
        &mut self.cache
    }

    /// An element's UI Automation object, for a program to import.
    pub(crate) fn uia_element<'a>(&'a self, element: &'a Element) -> &'a IUIAutomationElement {
        self.open(element).element()
    }

    /// The cache request of `ids`, made once.
    fn request(&mut self, ids: &[i32]) -> Call<IdRequest> {
        if let Some(request) = self.requests.get(ids) {
            return Ok(request.clone());
        }
        let request = record(
            "uia cache request",
            || vec![ids_raw(ids)],
            || self.uia.id_request(ids),
            |_| Raw::Null,
        )
        .map_err(|error| failure(UIA, &error))?;
        self.requests.insert(ids.to_vec(), request.clone());
        Ok(request)
    }

    pub(crate) fn element(&self, element: ById) -> Element {
        Element::new(&self.mta, element)
    }

    /// An event's sender, delivered to this thread ([`Element::delivered`]).
    pub(crate) fn delivered(&self, element: ById) -> Element {
        Element::delivered(&self.mta, element)
    }

    fn open<'a>(&'a self, element: &'a Element) -> &'a ById {
        element.0.get(&self.mta)
    }

    /// The walker of `view`, the raw and control views' made once.
    fn walker(&mut self, view: &Condition) -> Call<IUIAutomationTreeWalker> {
        let made = match view {
            Condition::Raw => {
                if let Some(walker) = &self.raw {
                    return Ok(walker.clone());
                }
                let walker = record(
                    "uia raw view walker",
                    Vec::new,
                    || self.uia.raw_view_walker(),
                    |_| Raw::Null,
                )
                .map_err(|error| failure(UIA, &error))?;
                return Ok(self.raw.insert(walker).clone());
            }
            Condition::Control => {
                if let Some(walker) = &self.control {
                    return Ok(walker.clone());
                }
                let walker = record(
                    "uia control view walker",
                    Vec::new,
                    || self.uia.control_view_walker(),
                    |_| Raw::Null,
                );
                let walker = walker.map_err(|error| failure(UIA, &error))?;
                return Ok(self.control.insert(walker).clone());
            }
            condition @ (Condition::Property(..) | Condition::Not(_)) => {
                let condition = self.condition(condition)?;
                record(
                    "uia walker",
                    Vec::new,
                    || self.uia.walker(&condition),
                    |_| Raw::Null,
                )
            }
        };
        made.map_err(|error| failure(UIA, &error))
    }

    fn condition(&self, condition: &Condition) -> Call<IUIAutomationCondition> {
        let made = match condition {
            Condition::Raw => record(
                "uia raw condition",
                Vec::new,
                || self.uia.raw_condition(),
                |_| Raw::Null,
            ),
            Condition::Control => record(
                "uia control condition",
                Vec::new,
                || self.uia.control_condition(),
                |_| Raw::Null,
            ),
            Condition::Property(id, value) => {
                let value = variant(value)?;
                record(
                    "uia property condition",
                    || vec![Raw::Int(i64::from(*id)), verbatim_uia::raw_variant(&value)],
                    || self.uia.property_condition(UIA_PROPERTY_ID(*id), &value),
                    |_| Raw::Null,
                )
            }
            Condition::Not(inner) => {
                let inner = self.condition(inner)?;
                record(
                    "uia not condition",
                    Vec::new,
                    || self.uia.not_condition(&inner),
                    |_| Raw::Null,
                )
            }
        };
        made.map_err(|error| failure(UIA, &error))
    }

    /// The element's text pattern, `None` for an element with no text: a
    /// miss, which the text step's taker answers, not a failure.
    fn text_pattern(&self, element: &Element) -> Call<Option<(IUIAutomationTextPattern, Rid)>> {
        let found = record(
            "uia text pattern",
            || vec![element.raw()],
            || {
                verbatim_uia::text::text_pattern(self.open(element).element())
                    .map(|pattern| pattern.map(|pattern| (pattern, Rid::mint())))
                    // The library's own split is decoded again on its
                    // error, as every other call's is.
                    .map_err(|failed| {
                        let (CallFailure::TimedOut(error)
                        | CallFailure::Gone(error)
                        | CallFailure::Other(error)) = failed;
                        error
                    })
            },
            |pattern| pattern.as_ref().map_or(Raw::Null, |(_, id)| id.raw()),
        );
        found.map_err(|error| failure(UIA, &error))
    }

    /// `range` changed by `change` on a copy, since no call changes a
    /// `Platform::Range`.
    fn changed(
        range: &Range,
        change: impl FnOnce(&Range) -> windows::core::Result<()>,
    ) -> Call<Range> {
        let copy = record(
            "uia clone range",
            || vec![range.raw()],
            || range.com().clone_range().map(Range::new),
            Range::raw,
        );
        let copy = copy.map_err(|error| failure(UIA, &error))?;
        change(&copy).map_err(|error| failure(UIA, &error))?;
        Ok(copy)
    }

    fn reached(object: &Object, reached: Reached) -> Option<Object> {
        match reached {
            Reached::Nothing | Reached::Other => None,
            Reached::Child(child) => Some(Object::reached(object.accessible.with_child(child))),
            Reached::Object(accessible) => Some(Object::reached(accessible)),
        }
    }
}

// A worker's or the registration thread's proof opens an element there.
impl Opens<Element> for MayBlock {}

impl<M: Programs> Platform for WinPlatform<M> {
    type Element = Element;
    type Range = Range;
    type Object = Object;
    type MayBlock = MayBlock;

    /// Logs the defect, and has the registration thread release the
    /// element, which may block, after everything asked of it before: the
    /// dropping thread may be one that must not block, a root's or a
    /// callback's.
    fn stray(element: Element) {
        tracing::error!(target: DEFECT_TARGET,
            thread = ?std::thread::current().name(),
            "an unopened element was dropped on its way; the registration thread releases it");
        verbatim_uia::Registration::release_queued(Box::new(move |_: &MayBlock| drop(element)));
    }

    fn now(&mut self) -> Time {
        Time(verbatim_recording::recorder::get().now(verbatim_process::clock::now_us))
    }

    fn run_segment(&mut self, segment: Segment<'_, Self>) -> Result<(), Abandoned> {
        M::run_segment(self, segment)
    }

    fn focused(&mut self, cache: &[i32]) -> Call<Element> {
        let request = self.request(cache)?;
        let element = record(
            "uia focused",
            || vec![ids_raw(cache)],
            || {
                self.uia
                    .focused_by(&request)
                    .map(|found| self.element(found))
            },
            Element::raw,
        );
        element.map_err(|error| failure(UIA, &error))
    }

    fn window_element(&mut self, window: WindowHandle, cache: &[i32]) -> Call<Element> {
        M::connects(window);
        let request = self.request(cache)?;
        let element = record(
            "uia element from handle",
            || vec![window_raw(window), ids_raw(cache)],
            || {
                self.uia
                    .window_element_by(isize::from(window), &request)
                    .map(|found| self.element(found))
            },
            Element::raw,
        );
        element.map_err(|error| failure(UIA, &error))
    }

    fn refresh(&mut self, element: &Element, cache: &[i32]) -> Call<Element> {
        let request = self.request(cache)?;
        let built = record(
            "uia build updated cache",
            || vec![element.raw(), ids_raw(cache)],
            || {
                request
                    .fill(self.open(element).element())
                    .map(|built| self.element(built))
            },
            Element::raw,
        );
        built.map_err(|error| failure(UIA, &error))
    }

    fn cached(&mut self, element: &Element, property: i32, access: Access) -> Call<Value> {
        let ignore = access == Access::IgnoreDefault;
        let read = verbatim_recording::recorder::get().call(
            "uia cached",
            || {
                vec![
                    element.raw(),
                    Raw::Int(i64::from(property)),
                    Raw::Bool(ignore),
                ]
            },
            || self.open(element).cached(property, ignore),
            |read| match read {
                Ok(read) => verbatim_uia::raw_variant(read),
                Err(CachedRead::Failed(error)) => Raw::Hresult(error.code().0),
                Err(CachedRead::NotRequested) => text_raw("not in its cache request"),
            },
        );
        match read {
            Ok(read) => value(&read),
            Err(CachedRead::Failed(error)) => Err(failure(UIA, &error)),
            Err(CachedRead::NotRequested) => {
                tracing::error!(target: DEFECT_TARGET, property,
                    "a cached read of a property its request did not hold");
                Err(CallError::Defect)
            }
        }
    }

    fn current(&mut self, element: &Element, property: i32, access: Access) -> Call<Value> {
        let ignore = access == Access::IgnoreDefault;
        let read = record(
            "uia current",
            || {
                vec![
                    element.raw(),
                    Raw::Int(i64::from(property)),
                    Raw::Bool(ignore),
                ]
            },
            || self.open(element).element().current_value(property, ignore),
            verbatim_uia::raw_variant,
        );
        value(&read.map_err(|error| failure(UIA, &error))?)
    }

    fn elements(&mut self, element: &Element, property: i32) -> Call<Vec<Element>> {
        let read = record(
            "uia current",
            || {
                vec![
                    element.raw(),
                    Raw::Int(i64::from(property)),
                    Raw::Bool(false),
                ]
            },
            || self.open(element).element().current_value(property, false),
            verbatim_uia::raw_variant,
        );
        let named = match Variant::of(&read.map_err(|error| failure(UIA, &error))?) {
            Variant::Empty | Variant::NotSupported => Vec::new(),
            Variant::Unknown(unknown) => {
                if let Ok(array) = unknown.cast::<IUIAutomationElementArray>() {
                    verbatim_uia::elements_of(&array)
                } else if let Ok(element) = unknown.cast::<IUIAutomationElement>() {
                    vec![element]
                } else {
                    return Err(CallError::Failed(AppFailure::Unreadable));
                }
            }
            // An application that answers another value where elements are
            // named answers what no reader can use.
            Variant::Mixed
            | Variant::Bool(_)
            | Variant::I4(_)
            | Variant::R8(_)
            | Variant::Text(_)
            | Variant::I4s(_)
            | Variant::R8s(_)
            | Variant::Other(_) => return Err(CallError::Failed(AppFailure::Unreadable)),
        };
        // Each is read as a world holds it, with its own window cached.
        let request = self.request(&[NATIVE_WINDOW])?;
        let mut built = Vec::with_capacity(named.len());
        for (index, named) in (0u64..).zip(named) {
            let filled = record(
                "uia build updated cache of a named element",
                || {
                    vec![
                        element.raw(),
                        Raw::Int(i64::from(property)),
                        Raw::Uint(index),
                    ]
                },
                || request.fill(&named).map(|filled| self.element(filled)),
                Element::raw,
            );
            built.push(filled.map_err(|error| failure(UIA, &error))?);
        }
        Ok(built)
    }

    fn runtime_id(&mut self, element: &Element) -> Call<ElementKey> {
        let read = record(
            "uia runtime id",
            || vec![element.raw()],
            || verbatim_uia::runtime_id(self.open(element).element()),
            |id| Raw::List(id.iter().map(|part| Raw::Int(i64::from(*part))).collect()),
        );
        element_key(read.map_err(|error| failure(UIA, &error))?)
    }

    fn same(&mut self, one: &Element, other: &Element) -> Call<bool> {
        let compared = record(
            "uia compare elements",
            || vec![one.raw(), other.raw()],
            || {
                self.uia
                    .compare_elements(self.open(one).element(), self.open(other).element())
            },
            |same| Raw::Bool(*same),
        );
        compared.map_err(|error| failure(UIA, &error))
    }

    fn walk(
        &mut self,
        from: &Element,
        to: Walk,
        view: &Condition,
        cache: &[i32],
    ) -> Call<Option<Element>> {
        let walker = self.walker(view)?;
        let request = self.request(cache)?;
        let step = match to {
            Walk::Parent => Step::Parent,
            Walk::FirstChild => Step::FirstChild,
            Walk::LastChild => Step::LastChild,
            Walk::Next => Step::Next,
            Walk::Previous => Step::Previous,
            Walk::Normalize => Step::Normalize,
        };
        let stepped = record(
            "uia walk",
            || {
                vec![
                    from.raw(),
                    text_raw(&format!("{to:?}")),
                    text_raw(&format!("{view:?}")),
                    ids_raw(cache),
                ]
            },
            || {
                request
                    .walk(&walker, self.open(from).element(), step)
                    .map(|found| found.map(|element| self.element(element)))
            },
            |found| found.as_ref().map_or(Raw::Null, Element::raw),
        );
        stepped.map_err(|error| failure(UIA, &error))
    }

    fn document(&mut self, element: &Element) -> Call<Option<Range>> {
        let Some((pattern, id)) = self.text_pattern(element)? else {
            return Ok(None);
        };
        let range = record(
            "uia document range",
            || vec![id.raw()],
            || pattern.document_range().map(Range::new),
            Range::raw,
        );
        range.map(Some).map_err(|error| failure(UIA, &error))
    }

    fn selection(&mut self, element: &Element) -> Call<Option<Vec<Range>>> {
        let Some((pattern, id)) = self.text_pattern(element)? else {
            return Ok(None);
        };
        let ranges = record(
            "uia selection",
            || vec![id.raw()],
            || ranges_of(pattern.selection()),
            |ranges| Raw::List(ranges.iter().map(Range::raw).collect()),
        );
        ranges.map(Some).map_err(|error| failure(UIA, &error))
    }

    fn visible(&mut self, element: &Element) -> Call<Option<Vec<Range>>> {
        let Some((pattern, id)) = self.text_pattern(element)? else {
            return Ok(None);
        };
        let ranges = record(
            "uia visible ranges",
            || vec![id.raw()],
            || ranges_of(pattern.visible_ranges()),
            |ranges| Raw::List(ranges.iter().map(Range::raw).collect()),
        );
        ranges.map(Some).map_err(|error| failure(UIA, &error))
    }

    fn text(&mut self, range: &Range, length: TextLength) -> Call<Vec<u16>> {
        // UI Automation takes -1 as no limit.
        let most = match length {
            TextLength::Most(most) => most.signed(),
            TextLength::Whole => -1,
        };
        let text = record(
            "uia text",
            || vec![range.raw(), Raw::Int(i64::from(most))],
            || range.com().text(most),
            |text| Raw::Str(Utf16::new(text.clone())),
        );
        text.map_err(|error| failure(UIA, &error))
    }

    fn compare(&mut self, range: &Range, end: End, other: &Range, other_end: End) -> Call<i64> {
        let compared = record(
            "uia compare endpoints",
            || {
                vec![
                    range.raw(),
                    text_raw(&format!("{end:?}")),
                    other.raw(),
                    text_raw(&format!("{other_end:?}")),
                ]
            },
            || {
                range
                    .com()
                    .compare_endpoints(endpoint(end), other.com(), endpoint(other_end))
            },
            |compared| Raw::Int(i64::from(*compared)),
        );
        compared
            .map(i64::from)
            .map_err(|error| failure(UIA, &error))
    }

    fn expand(&mut self, range: &Range, to: RangeUnit) -> Call<Range> {
        Self::changed(range, |copy| {
            record(
                "uia expand to enclosing unit",
                || vec![copy.raw(), text_raw(&format!("{to:?}"))],
                || copy.com().expand(unit(to)),
                |()| Raw::Null,
            )
        })
    }

    fn move_by(&mut self, range: &Range, by: RangeUnit, count: i32) -> Call<(Range, i32)> {
        let mut moved = 0;
        let copy = Self::changed(range, |copy| {
            moved = record(
                "uia move",
                || {
                    vec![
                        copy.raw(),
                        text_raw(&format!("{by:?}")),
                        Raw::Int(i64::from(count)),
                    ]
                },
                || copy.com().move_by(unit(by), count),
                |moved| Raw::Int(i64::from(*moved)),
            )?;
            Ok(())
        })?;
        Ok((copy, moved))
    }

    fn extend(&mut self, range: &Range, characters: i32) -> Call<Range> {
        Self::changed(range, |copy| {
            record(
                "uia move endpoint by unit",
                || vec![copy.raw(), Raw::Int(i64::from(characters))],
                || {
                    copy.com()
                        .move_endpoint_by_unit(Endpoint::End, TextUnit_Character, characters)
                },
                |moved| Raw::Int(i64::from(*moved)),
            )
            .map(drop)
        })
    }

    fn set_end(&mut self, range: &Range, end: End, other: &Range, other_end: End) -> Call<Range> {
        Self::changed(range, |copy| {
            record(
                "uia move endpoint by range",
                || {
                    vec![
                        copy.raw(),
                        text_raw(&format!("{end:?}")),
                        other.raw(),
                        text_raw(&format!("{other_end:?}")),
                    ]
                },
                || {
                    copy.com()
                        .move_endpoint_to(endpoint(end), other.com(), endpoint(other_end))
                },
                |()| Raw::Null,
            )
        })
    }

    fn attribute(&mut self, range: &Range, attribute: i32) -> Call<Value> {
        let read = record(
            "uia attribute value",
            || vec![range.raw(), Raw::Int(i64::from(attribute))],
            || range.com().attribute(UIA_TEXTATTRIBUTE_ID(attribute)),
            verbatim_uia::raw_variant,
        );
        value(&read.map_err(|error| failure(UIA, &error))?)
    }

    fn locale(&mut self, id: i32) -> Option<String> {
        verbatim_recording::recorder::get().call(
            "locale name",
            || vec![Raw::Int(i64::from(id))],
            || verbatim_uia::text::locale_name(u32::try_from(id).ok()?),
            |name| name.as_deref().map_or(Raw::Null, text_raw),
        )
    }

    fn select(&mut self, range: &Range) -> Call<()> {
        let selected = record(
            "uia select",
            || vec![range.raw()],
            || range.com().select(),
            |()| Raw::Null,
        );
        selected.map_err(|error| failure(UIA, &error))
    }

    fn set_focus(&mut self, element: &Element) -> Call<()> {
        let set = record(
            "uia set focus",
            || vec![element.raw()],
            || self.open(element).element().set_focus(),
            |()| Raw::Null,
        );
        set.map_err(|error| failure(UIA, &error))
    }

    fn take_focus(&mut self, object: &Object) -> Call<()> {
        let taken = record(
            "msaa select take focus",
            || vec![object.id.raw()],
            || object.accessible.take_focus(),
            |()| Raw::Null,
        );
        taken.map_err(|error| failure(MSAA, &error))
    }

    fn program(&mut self, process: Pid) -> Option<Program> {
        verbatim_recording::recorder::get().call(
            "program",
            || vec![Raw::Uint(u64::from(process.0))],
            || verbatim_win32::process::program(process),
            |program| text_raw(&format!("{program:?}")),
        )
    }

    fn provider(&mut self, window: WindowHandle) -> Call<ProviderAnswer> {
        let probe = verbatim_recording::recorder::get().call(
            "uia provider probe",
            || vec![window_raw(window)],
            || verbatim_uia::raw_probe(isize::from(window)),
            |probe| match probe {
                verbatim_uia::RawProbe::Answered(answer) => Raw::handle(*answer),
                verbatim_uia::RawProbe::Failed(code) => Raw::Uint(u64::from(*code)),
                other @ (verbatim_uia::RawProbe::Provider
                | verbatim_uia::RawProbe::TimedOut
                | verbatim_uia::RawProbe::Gone
                | verbatim_uia::RawProbe::Abandoned) => text_raw(&format!("{other:?}")),
            },
        );
        // A failed probe answers as NVDA's check judges it; its code, a
        // Win32 error, is logged here, where it is taken, as an `HRESULT`
        // (`books/dev/src/reference/crates/verbatim-reader-windows.md`, "The Windows `Platform`").
        if let verbatim_uia::RawProbe::Failed(code) = probe {
            let code = windows::Win32::Foundation::WIN32_ERROR(code).to_hresult();
            let why = AppFailure::of_code(code.0);
            tracing::debug!(
                window = window.0,
                ?why,
                "the provider probe failed; it answers failed"
            );
        }
        probe.answer().map_err(|unprobed| match unprobed {
            verbatim_uia::Unprobed::Gone => CallError::Gone,
            verbatim_uia::Unprobed::Abandoned => CallError::Refused,
        })
    }

    fn hung(&mut self, window: WindowHandle) -> bool {
        verbatim_recording::recorder::get()
            .call(
                "hang state",
                || vec![window_raw(window)],
                || verbatim_win32::window::hang_state(isize::from(window)),
                |state| text_raw(&format!("{state:?}")),
            )
            .is_hung()
    }

    fn message(&mut self, window: WindowHandle, message: u32, w: u64, l: i64) -> Call<i64> {
        let Some(sent) = IntegerMessage::of(message) else {
            tracing::error!(target: DEFECT_TARGET, message,
                "a window message that is not one of integers was asked for");
            return Err(CallError::Defect);
        };
        // Conversions a 64-bit target never fails: a failure is a defect.
        let (Ok(w), Ok(l)) = (usize::try_from(w), isize::try_from(l)) else {
            tracing::error!(target: DEFECT_TARGET, w, l,
                "a window message's parameters do not fit the platform's");
            return Err(CallError::Defect);
        };
        let sent = verbatim_recording::recorder::get().call(
            "send message",
            || {
                vec![
                    window_raw(window),
                    Raw::Uint(u64::from(message)),
                    Raw::size(w),
                    Raw::handle(l),
                ]
            },
            || verbatim_ia2::send_integers(isize::from(window), sent, w, l),
            |sent| match sent {
                Ok(answer) => Raw::handle(*answer),
                Err(Unanswered::Failed(code)) => Raw::Hresult(code.0),
                Err(other @ (Unanswered::Gone | Unanswered::Abandoned)) => {
                    text_raw(&format!("{other:?}"))
                }
            },
        );
        match sent {
            Ok(answer) => i64::try_from(answer).map_err(|error| {
                tracing::error!(target: DEFECT_TARGET, answer, %error,
                    "a window message's answer does not fit an i64");
                CallError::Defect
            }),
            Err(Unanswered::Gone) => Err(CallError::Gone),
            Err(Unanswered::Failed(code)) => Err(CallError::Failed(AppFailure::of_code(code.0))),
            Err(Unanswered::Abandoned) => Err(CallError::Refused),
        }
    }

    fn object(&mut self, ids: MsaaIds) -> Call<Object> {
        let made = record(
            "msaa object from event",
            || {
                vec![
                    window_raw(ids.window),
                    Raw::Int(i64::from(ids.object)),
                    Raw::Int(i64::from(ids.child)),
                ]
            },
            || {
                Accessible::of_event(isize::from(ids.window), ids.object, ids.child).map(
                    |accessible| Object {
                        accessible,
                        acquired: Acquired::ByEvent(ids),
                        id: Rid::mint(),
                    },
                )
            },
            |object| object.id.raw(),
        );
        made.map_err(|error| failure(MSAA, &error))
    }

    fn object_window(&mut self, object: &Object) -> Call<WindowHandle> {
        let read = record(
            "msaa window from accessible object",
            || vec![object.id.raw()],
            || object.accessible.window_read(),
            |window| window.map_or(Raw::Null, Raw::handle),
        );
        match read {
            Ok(Some(window)) => Ok(WindowHandle::from(window)),
            // An object that names no window is one no reader can place.
            Ok(None) => Err(CallError::Failed(AppFailure::Unreadable)),
            Err(error) => Err(failure(MSAA, &error)),
        }
    }

    fn object_ids(&mut self, object: &Object) -> HeldIds {
        let event = match &object.acquired {
            Acquired::ByEvent(ids) => Some(*ids),
            Acquired::Reached(_) => self.object_address(object),
        };
        HeldIds {
            event,
            held_child: object.accessible.child(),
        }
    }

    fn object_identity(&mut self, object: &Object) -> Option<Vec<u8>> {
        identity(object)
    }

    fn object_address(&mut self, object: &Object) -> Option<MsaaIds> {
        let identity = identity(object)?;
        let address = verbatim_recording::recorder::get().call(
            "msaa address of identity",
            || vec![Raw::Bytes(verbatim_recording::raw::Bytes(identity.clone()))],
            || verbatim_ia2::address_of(&identity),
            |address| match address {
                Ok(Some((window, object, child))) => Raw::List(vec![
                    Raw::handle(*window),
                    Raw::Int(i64::from(*object)),
                    Raw::Int(i64::from(*child)),
                ]),
                Ok(None) => Raw::Null,
                Err(error) => Raw::Hresult(error.code().0),
            },
        );
        let (window, object, child) = match address {
            Ok(address) => address?,
            // Taken as no address, as NVDA takes any failure of its read.
            Err(error) => {
                tracing::error!(target: DEFECT_TARGET, %error,
                    "oleacc's services could not be made on a reader's thread");
                return None;
            }
        };
        Some(MsaaIds {
            window: WindowHandle::from(window),
            object,
            child,
        })
    }

    fn same_object(&mut self, one: &Object, other: &Object) -> bool {
        let canonical = |object: &Object| {
            verbatim_recording::recorder::get().call(
                "msaa canonical unknown",
                || vec![object.id.raw()],
                || object.accessible.canonical(),
                |address| address.map_or(Raw::Null, Raw::size),
            )
        };
        match (canonical(one), canonical(other)) {
            (Some(one), Some(other)) => one == other,
            _ => false,
        }
    }

    fn field(&mut self, object: &Object, field: Field) -> Call<Value> {
        let accessible = &object.accessible;
        let text = |field| {
            let read = record(
                "msaa text field",
                || vec![object.id.raw(), text_raw(&format!("{field:?}"))],
                || accessible.text_field(field),
                |text| text_raw(text),
            );
            Ok(Value::Text(read.map_err(|error| failure(MSAA, &error))?))
        };
        let variant = |kind, read: fn(&Accessible) -> windows::core::Result<VARIANT>| {
            let read = record(
                kind,
                || vec![object.id.raw()],
                || read(accessible),
                verbatim_uia::raw_variant,
            );
            value(&read.map_err(|error| failure(MSAA, &error))?)
        };
        match field {
            Field::Name => text(TextField::Name),
            Field::Value => text(TextField::Value),
            Field::Description => text(TextField::Description),
            Field::Shortcut => text(TextField::Shortcut),
            Field::Role => variant("msaa role", Accessible::role_value),
            Field::State => variant("msaa state", Accessible::state_value),
            Field::Location => {
                let rect = record(
                    "msaa location",
                    || vec![object.id.raw()],
                    || accessible.location_read(),
                    |rect| {
                        Raw::List(
                            [rect.left, rect.top, rect.width, rect.height]
                                .into_iter()
                                .map(|edge| Raw::Int(i64::from(edge)))
                                .collect(),
                        )
                    },
                )
                .map_err(|error| failure(MSAA, &error))?;
                Ok(Value::I4s(vec![
                    rect.left,
                    rect.top,
                    rect.width,
                    rect.height,
                ]))
            }
        }
    }

    fn object_parent(&mut self, object: &Object) -> Call<Option<Object>> {
        let parent = record(
            "msaa parent",
            || vec![object.id.raw()],
            || {
                object
                    .accessible
                    .parent()
                    .map(|parent| parent.map(Object::reached))
            },
            |parent| parent.as_ref().map_or(Raw::Null, |parent| parent.id.raw()),
        );
        parent.map_err(|error| failure(MSAA, &error))
    }

    fn object_children(&mut self, object: &Object) -> Call<Vec<Object>> {
        let children = record(
            "msaa children",
            || vec![object.id.raw()],
            || {
                object.accessible.children_reached().map(|children| {
                    children
                        .into_iter()
                        .map(|child| Self::reached(object, child))
                        .collect::<Vec<_>>()
                })
            },
            |children| {
                Raw::List(
                    children
                        .iter()
                        .map(|child| child.as_ref().map_or(Raw::Null, |child| child.id.raw()))
                        .collect(),
                )
            },
        );
        let children = children.map_err(|error| failure(MSAA, &error))?;
        Ok(children.into_iter().flatten().collect())
    }

    fn object_focus(&mut self, object: &Object) -> Call<Option<Object>> {
        let focus = record(
            "msaa focus",
            || vec![object.id.raw()],
            || {
                object
                    .accessible
                    .focus_reached()
                    .map(|reached| match reached {
                        // The object itself has the focus.
                        Reached::Child(verbatim_ia2::CHILDID_SELF) => Some(object.clone()),
                        reached @ (Reached::Nothing
                        | Reached::Child(_)
                        | Reached::Object(_)
                        | Reached::Other) => Self::reached(object, reached),
                    })
            },
            |focus| focus.as_ref().map_or(Raw::Null, |focus| focus.id.raw()),
        );
        focus.map_err(|error| failure(MSAA, &error))
    }

    fn object_step(&mut self, object: &Object, step: ObjectStep) -> Call<Stepped<Object>> {
        let kind = match step {
            ObjectStep::Navigate(_) => "msaa navigate",
            ObjectStep::FirstOfChildren => "msaa first of children",
            ObjectStep::LastOfChildren => "msaa last of children",
        };
        let stepped = record(
            kind,
            || match step {
                ObjectStep::Navigate(direction) => {
                    vec![object.id.raw(), Raw::Int(i64::from(direction.navdir()))]
                }
                ObjectStep::FirstOfChildren | ObjectStep::LastOfChildren => vec![object.id.raw()],
            },
            || {
                let reached = match step {
                    ObjectStep::Navigate(direction) => {
                        object.accessible.navigate_reached(direction.navdir())
                    }
                    ObjectStep::FirstOfChildren => object.accessible.first_child_reached(),
                    ObjectStep::LastOfChildren => object.accessible.last_child_reached(),
                };
                reached.map(|reached| match reached {
                    Reached::Nothing | Reached::Other => Stepped::Nothing,
                    Reached::Child(child) => Stepped::Child(child),
                    Reached::Object(accessible) => Stepped::Object(Object::reached(accessible)),
                })
            },
            |stepped| match stepped {
                Stepped::Nothing => Raw::Null,
                Stepped::Child(child) => Raw::Int(i64::from(*child)),
                Stepped::Object(reached) => reached.id.raw(),
            },
        );
        stepped.map_err(|error| failure(MSAA, &error))
    }

    fn object_child(&mut self, object: &Object, child: i32) -> Object {
        // No call into the application: the same `IAccessible` read at
        // another child id. It is written as a line all the same, so that
        // the recording knows the new object it names, as every object of a
        // recording comes from a line (`docs/design/recording.md`, 3.1).
        verbatim_recording::recorder::get().call(
            "msaa child",
            || vec![object.id.raw(), Raw::Int(i64::from(child))],
            || {
                let accessible = object.accessible.with_child(child);
                match &object.acquired {
                    Acquired::ByEvent(ids) => Object {
                        accessible,
                        acquired: Acquired::ByEvent(MsaaIds { child, ..*ids }),
                        id: Rid::mint(),
                    },
                    Acquired::Reached(_) => Object::reached(accessible),
                }
            },
            |made| made.id.raw(),
        )
    }
}

impl<M: Programs> Windows for WinPlatform<M> {
    fn window(&mut self, window: WindowHandle) -> Option<WindowFacts> {
        verbatim_recording::recorder::get().call(
            "window facts",
            || vec![window_raw(window)],
            || verbatim_win32::system_windows::SystemWindows.window(window),
            |facts| facts.as_ref().map_or(Raw::Null, window_facts_raw),
        )
    }

    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Option<WindowHandle> {
        verbatim_recording::recorder::get().call(
            "window ancestor",
            || vec![window_raw(window), text_raw(&format!("{which:?}"))],
            || verbatim_win32::system_windows::SystemWindows.ancestor(window, which),
            |found| found.map_or(Raw::Null, window_raw),
        )
    }

    fn desktop(&mut self) -> Option<WindowHandle> {
        verbatim_recording::recorder::get().call(
            "desktop window",
            Vec::new,
            || verbatim_win32::system_windows::SystemWindows.desktop(),
            |found| found.map_or(Raw::Null, window_raw),
        )
    }

    fn foreground(&mut self) -> Option<WindowHandle> {
        verbatim_recording::recorder::get().call(
            "foreground window",
            Vec::new,
            || verbatim_win32::system_windows::SystemWindows.foreground(),
            |found| found.map_or(Raw::Null, window_raw),
        )
    }

    fn foreground_thread(&mut self) -> Option<ThreadWindows> {
        verbatim_recording::recorder::get().call(
            "foreground thread's windows",
            Vec::new,
            || verbatim_win32::system_windows::SystemWindows.foreground_thread(),
            |found| {
                found.as_ref().map_or(Raw::Null, |thread| {
                    Raw::List(vec![
                        thread.active.map_or(Raw::Null, window_raw),
                        thread.focus.map_or(Raw::Null, window_raw),
                    ])
                })
            },
        )
    }

    fn plain(&mut self, window: WindowHandle) -> PlainRead {
        verbatim_recording::recorder::get().call(
            "plain window",
            || vec![window_raw(window)],
            || verbatim_win32::system_windows::SystemWindows.plain(window),
            |read| match read {
                PlainRead::Found(facts) => Raw::List(vec![
                    text_raw(&facts.text),
                    Raw::Bool(facts.visible),
                    Raw::Bool(facts.disabled),
                ]),
                PlainRead::Gone => Raw::Null,
            },
        )
    }
}

/// A window's facts as read, raw: its class, the process serving it (null
/// for a console whose host could not be read), its program's process, its
/// thread, its visible and topmost bits, and its style word.
fn window_facts_raw(facts: &WindowFacts) -> Raw {
    let process = match facts.process {
        ServingProcess::Process(pid) => Raw::Uint(u64::from(pid.0)),
        ServingProcess::UnreadConsole => Raw::Null,
    };
    Raw::List(vec![
        text_raw(&facts.class),
        process,
        Raw::Uint(u64::from(facts.program.0)),
        Raw::Uint(u64::from(facts.thread.get())),
        Raw::Bool(facts.visible),
        Raw::Bool(facts.topmost),
        Raw::Uint(u64::from(facts.style.0)),
    ])
}

/// The ranges a pattern's call answered, each given its recording id.
fn ranges_of(
    ranges: windows::core::Result<Vec<IUIAutomationTextRange>>,
) -> windows::core::Result<Vec<Range>> {
    ranges.map(|ranges| ranges.into_iter().map(Range::new).collect())
}

/// An MSAA object's identity string, `None` for one with none, or whose
/// read failed, which is logged here, its taker, as NVDA's identity read
/// takes a failure as none (`nvda/source/NVDAObjects/IAccessible/__init__.py`
/// 798 to 801).
fn identity(object: &Object) -> Option<Vec<u8>> {
    match &object.acquired {
        Acquired::ByEvent(_) => read_identity(&object.accessible),
        Acquired::Reached(identity) => identity.clone(),
    }
}

/// The identity string `accessible` gives, read now.
fn read_identity(accessible: &Accessible) -> Option<Vec<u8>> {
    let read = verbatim_recording::recorder::get().call(
        "msaa identity string",
        Vec::new,
        || accessible.identity_string(),
        |read| match read {
            Ok(Some(identity)) => Raw::Bytes(verbatim_recording::raw::Bytes(identity.clone())),
            Ok(None) => Raw::Null,
            Err(error) => Raw::Hresult(error.code().0),
        },
    );
    match read {
        Ok(identity) => identity,
        Err(error) => {
            failure(MSAA, &error).log_taken("an MSAA identity read is no identity");
            None
        }
    }
}

impl Object {
    /// `accessible`, reached from another object, its identity read once.
    fn reached(accessible: Accessible) -> Self {
        let identity = read_identity(&accessible);
        Self {
            accessible,
            acquired: Acquired::Reached(identity),
            id: Rid::mint(),
        }
    }
}

/// Whether a failed UI Automation call's element is gone.
pub(crate) const UIA: fn(&windows::core::Error) -> bool = verbatim_uia::element_is_gone;

/// Whether a failed MSAA call's object is gone.
const MSAA: fn(&windows::core::Error) -> bool = verbatim_ia2::is_gone;

/// What a failed call says, decoded once here for every call into an
/// application (`books/dev/src/reference/crates/verbatim-reader-windows.md`, "The Windows `Platform`"): refused
/// when the gate failed it and this thread's gate is dead, since an
/// application may answer the gate's `E_ABORT` itself; gone when `gone`
/// says its subject is; else the application's failure, by its code.
pub(crate) fn failure(
    gone: fn(&windows::core::Error) -> bool,
    error: &windows::core::Error,
) -> CallError {
    if verbatim_win32::calls::is_abandoned(error) && gate() {
        CallError::Refused
    } else if gone(error) {
        CallError::Gone
    } else {
        CallError::Failed(AppFailure::of_code(error.code().0))
    }
}

/// The calling thread's gate, read for an `E_ABORT` as a call of its own,
/// so that the recording keeps the reading `failure` decides on
/// (`docs/design/recording.md`, section 3.1).
fn gate() -> bool {
    verbatim_recording::recorder::get().call(
        "gate",
        Vec::new,
        verbatim_win32::calls::abandoned,
        |dead| verbatim_recording::raw::Raw::Bool(*dead),
    )
}

/// The trait's value of what a call answered.
pub(crate) fn value(read: &VARIANT) -> Call<Value> {
    value_of(Variant::of(read)).map_err(CallError::Failed)
}

/// A property's new value as a change event gives it: as [`value`], but
/// for no call, so only a value of a type no reader reads fails.
pub(crate) fn new_value(read: &VARIANT) -> Result<Value, AppFailure> {
    value_of(Variant::of(read))
}

/// The trait's value of a parsed `VARIANT`: an object or another type is
/// none of the trait's values, so the read fails as one no reader can use.
fn value_of(read: Variant) -> Result<Value, AppFailure> {
    Ok(match read {
        Variant::Empty | Variant::NotSupported => Value::Absent,
        Variant::Mixed => Value::Mixed,
        Variant::Bool(value) => Value::Bool(value),
        Variant::I4(value) => Value::I4(value),
        Variant::R8(value) => Value::R8(value),
        Variant::Text(value) => Value::Text(value),
        Variant::I4s(values) => Value::I4s(values),
        Variant::R8s(values) => Value::R8s(values),
        Variant::Unknown(_) => return Err(AppFailure::Unreadable),
        Variant::Other(kind) => {
            tracing::debug!(kind, "a value of a type the readers do not read");
            return Err(AppFailure::Unreadable);
        }
    })
}

/// A condition's value as UI Automation takes it.
fn variant(value: &Value) -> Call<VARIANT> {
    Ok(match value {
        Value::Bool(value) => VARIANT::from(*value),
        Value::I4(value) => VARIANT::from(*value),
        Value::R8(value) => VARIANT::from(*value),
        Value::Text(value) => VARIANT::from(windows::core::BSTR::from(value.as_str())),
        Value::Absent | Value::Mixed | Value::I4s(_) | Value::R8s(_) => {
            tracing::error!(target: DEFECT_TARGET, ?value,
                "a condition on a value UI Automation's conditions do not take");
            return Err(CallError::Defect);
        }
    })
}

const fn endpoint(end: End) -> Endpoint {
    match end {
        End::Start => Endpoint::Start,
        End::Finish => Endpoint::End,
    }
}

const fn unit(unit: RangeUnit) -> TextUnit {
    match unit {
        RangeUnit::Character => TextUnit_Character,
        RangeUnit::Word => TextUnit_Word,
        RangeUnit::Line => TextUnit_Line,
        RangeUnit::Paragraph => TextUnit_Paragraph,
        RangeUnit::Page => TextUnit_Page,
        RangeUnit::Document => TextUnit_Document,
    }
}

#[cfg(test)]
mod tests;
