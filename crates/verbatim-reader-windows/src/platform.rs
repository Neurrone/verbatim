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
use verbatim_model::peer::{AppFailure, AppName, ProcessKey, ProcessRun, Program, ThreadId, Time};
use verbatim_model::property::RuntimeId;
use verbatim_model::request::{HeldIds, MsaaIds, ProgramOf, ProviderAnswer};
use verbatim_model::{DEFECT_TARGET, Pid, WindowHandle};
use verbatim_reader_rules_rewrite::execute::Segment;
use verbatim_reader_rules_rewrite::platform::{
    Abandoned, Access, Ancestor, Call, CallError, Condition, End, Field, Opens, Platform,
    RangeUnit, TextLength, ThreadWindows, Value, Walk, WindowFacts, Windows,
};
use verbatim_uia::text::{Endpoint, TextPatternExt, TextRangeExt};
use verbatim_uia::{ById, ByIdExt, CallFailure, IdRequest, InMta, Step, Uia, Variant};
use verbatim_win32::process::ProcessRead;
use verbatim_win32::threads::{MayBlock, Mta};
use verbatim_win32::window_facts::{ReadOnce, SystemReads, WindowReads as _, node_window};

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
pub struct Element(InMta<ById>);

impl Element {
    /// An element made on this thread, in the apartment.
    #[must_use]
    pub const fn new(mta: &Mta, element: ById) -> Self {
        Self(InMta::new(mta, element))
    }

    /// The element, to call on this thread, in the apartment.
    pub(crate) fn of(&self, mta: &Mta) -> &ById {
        self.0.get(mta)
    }
}

/// An MSAA object, with the event ids it was made by, if any.
#[derive(Clone, Debug)]
pub struct Object {
    accessible: Accessible,
    event: Option<MsaaIds>,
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
        let request = self
            .uia
            .id_request(ids)
            .map_err(|error| failure(UIA, &error))?;
        self.requests.insert(ids.to_vec(), request.clone());
        Ok(request)
    }

    pub(crate) fn element(&self, element: ById) -> Element {
        Element::new(&self.mta, element)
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
                let walker = self
                    .uia
                    .raw_view_walker()
                    .map_err(|error| failure(UIA, &error))?;
                return Ok(self.raw.insert(walker).clone());
            }
            Condition::Control => {
                if let Some(walker) = &self.control {
                    return Ok(walker.clone());
                }
                let walker = self.uia.control_view_walker();
                let walker = walker.map_err(|error| failure(UIA, &error))?;
                return Ok(self.control.insert(walker).clone());
            }
            condition @ (Condition::Property(..) | Condition::Not(_)) => {
                let condition = self.condition(condition)?;
                self.uia.walker(&condition)
            }
        };
        made.map_err(|error| failure(UIA, &error))
    }

    fn condition(&self, condition: &Condition) -> Call<IUIAutomationCondition> {
        let made = match condition {
            Condition::Raw => self.uia.raw_condition(),
            Condition::Control => self.uia.control_condition(),
            Condition::Property(id, value) => {
                let value = variant(value)?;
                self.uia.property_condition(UIA_PROPERTY_ID(*id), &value)
            }
            Condition::Not(inner) => {
                let inner = self.condition(inner)?;
                self.uia.not_condition(&inner)
            }
        };
        made.map_err(|error| failure(UIA, &error))
    }

    /// The element's text pattern, `None` for an element with no text: a
    /// miss, which the text step's taker answers, not a failure.
    fn text_pattern(&self, element: &Element) -> Call<Option<IUIAutomationTextPattern>> {
        verbatim_uia::text::text_pattern(self.open(element).element()).map_err(|failed| {
            // The library's own split is decoded again on its error, as
            // every other call's is.
            let (CallFailure::TimedOut(error)
            | CallFailure::Gone(error)
            | CallFailure::Other(error)) = failed;
            failure(UIA, &error)
        })
    }

    /// `range` changed by `change` on a copy, since no call changes a
    /// `Platform::Range`.
    fn changed(
        range: &IUIAutomationTextRange,
        change: impl FnOnce(&IUIAutomationTextRange) -> windows::core::Result<()>,
    ) -> Call<IUIAutomationTextRange> {
        let copy = range.clone_range().map_err(|error| failure(UIA, &error))?;
        change(&copy).map_err(|error| failure(UIA, &error))?;
        Ok(copy)
    }

    fn reached(object: &Object, reached: Reached) -> Option<Object> {
        match reached {
            Reached::Nothing | Reached::Other => None,
            Reached::Child(child) => Some(Object {
                accessible: object.accessible.with_child(child),
                event: None,
            }),
            Reached::Object(accessible) => Some(Object {
                accessible,
                event: None,
            }),
        }
    }
}

// A worker's or the registration thread's proof opens an element there.
impl Opens<Element> for MayBlock {}

impl<M: Programs> Platform for WinPlatform<M> {
    type Element = Element;
    type Range = IUIAutomationTextRange;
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
        Time(verbatim_process::clock::now_us())
    }

    fn run_segment(&mut self, segment: Segment<'_, Self>) -> Result<(), Abandoned> {
        M::run_segment(self, segment)
    }

    fn focused(&mut self, cache: &[i32]) -> Call<Element> {
        let request = self.request(cache)?;
        let element = self
            .uia
            .focused_by(&request)
            .map_err(|error| failure(UIA, &error))?;
        Ok(self.element(element))
    }

    fn window_element(&mut self, window: WindowHandle, cache: &[i32]) -> Call<Element> {
        M::connects(window);
        let request = self.request(cache)?;
        let element = self.uia.window_element_by(isize::from(window), &request);
        Ok(self.element(element.map_err(|error| failure(UIA, &error))?))
    }

    fn refresh(&mut self, element: &Element, cache: &[i32]) -> Call<Element> {
        let request = self.request(cache)?;
        let built = request.fill(self.open(element).element());
        Ok(self.element(built.map_err(|error| failure(UIA, &error))?))
    }

    fn cached(&mut self, element: &Element, property: i32, access: Access) -> Call<Value> {
        let ignore = access == Access::IgnoreDefault;
        let read = self.open(element).cached(property, ignore);
        value(&read.map_err(|error| failure(UIA, &error))?)
    }

    fn current(&mut self, element: &Element, property: i32, access: Access) -> Call<Value> {
        let ignore = access == Access::IgnoreDefault;
        let read = self.open(element).element().current_value(property, ignore);
        value(&read.map_err(|error| failure(UIA, &error))?)
    }

    fn elements(&mut self, element: &Element, property: i32) -> Call<Vec<Element>> {
        let read = self.open(element).element().current_value(property, false);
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
        named
            .into_iter()
            .map(|named| {
                let built = request.fill(&named);
                Ok(self.element(built.map_err(|error| failure(UIA, &error))?))
            })
            .collect()
    }

    fn runtime_id(&mut self, element: &Element) -> Call<RuntimeId> {
        let read = verbatim_uia::runtime_id(self.open(element).element());
        Ok(RuntimeId(read.map_err(|error| failure(UIA, &error))?))
    }

    fn same(&mut self, one: &Element, other: &Element) -> Call<bool> {
        let (one, other) = (self.open(one).element(), self.open(other).element());
        let compared = self.uia.compare_elements(one, other);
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
        let stepped = request.walk(&walker, self.open(from).element(), step);
        Ok(stepped
            .map_err(|error| failure(UIA, &error))?
            .map(|element| self.element(element)))
    }

    fn document(&mut self, element: &Element) -> Call<Option<IUIAutomationTextRange>> {
        let Some(pattern) = self.text_pattern(element)? else {
            return Ok(None);
        };
        let range = pattern.document_range();
        range.map(Some).map_err(|error| failure(UIA, &error))
    }

    fn selection(&mut self, element: &Element) -> Call<Option<Vec<IUIAutomationTextRange>>> {
        let Some(pattern) = self.text_pattern(element)? else {
            return Ok(None);
        };
        let ranges = pattern.selection();
        ranges.map(Some).map_err(|error| failure(UIA, &error))
    }

    fn visible(&mut self, element: &Element) -> Call<Option<Vec<IUIAutomationTextRange>>> {
        let Some(pattern) = self.text_pattern(element)? else {
            return Ok(None);
        };
        let ranges = pattern.visible_ranges();
        ranges.map(Some).map_err(|error| failure(UIA, &error))
    }

    fn text(&mut self, range: &IUIAutomationTextRange, length: TextLength) -> Call<Vec<u16>> {
        // UI Automation takes -1 as no limit.
        let most = match length {
            TextLength::Most(most) => most.signed(),
            TextLength::Whole => -1,
        };
        range.text(most).map_err(|error| failure(UIA, &error))
    }

    fn compare(
        &mut self,
        range: &IUIAutomationTextRange,
        end: End,
        other: &IUIAutomationTextRange,
        other_end: End,
    ) -> Call<i64> {
        let compared = range.compare_endpoints(endpoint(end), other, endpoint(other_end));
        compared
            .map(i64::from)
            .map_err(|error| failure(UIA, &error))
    }

    fn expand(
        &mut self,
        range: &IUIAutomationTextRange,
        to: RangeUnit,
    ) -> Call<IUIAutomationTextRange> {
        Self::changed(range, |copy| copy.expand(unit(to)))
    }

    fn move_by(
        &mut self,
        range: &IUIAutomationTextRange,
        by: RangeUnit,
        count: i32,
    ) -> Call<(IUIAutomationTextRange, i32)> {
        let mut moved = 0;
        let copy = Self::changed(range, |copy| {
            moved = copy.move_by(unit(by), count)?;
            Ok(())
        })?;
        Ok((copy, moved))
    }

    fn extend(
        &mut self,
        range: &IUIAutomationTextRange,
        characters: i32,
    ) -> Call<IUIAutomationTextRange> {
        Self::changed(range, |copy| {
            copy.move_endpoint_by_unit(Endpoint::End, TextUnit_Character, characters)
                .map(drop)
        })
    }

    fn set_end(
        &mut self,
        range: &IUIAutomationTextRange,
        end: End,
        other: &IUIAutomationTextRange,
        other_end: End,
    ) -> Call<IUIAutomationTextRange> {
        Self::changed(range, |copy| {
            copy.move_endpoint_to(endpoint(end), other, endpoint(other_end))
        })
    }

    fn attribute(&mut self, range: &IUIAutomationTextRange, attribute: i32) -> Call<Value> {
        let read = range.attribute(UIA_TEXTATTRIBUTE_ID(attribute));
        value(&read.map_err(|error| failure(UIA, &error))?)
    }

    fn locale(&mut self, id: i32) -> Option<String> {
        verbatim_uia::text::locale_name(u32::try_from(id).ok()?)
    }

    fn select(&mut self, range: &IUIAutomationTextRange) -> Call<()> {
        range.select().map_err(|error| failure(UIA, &error))
    }

    fn set_focus(&mut self, element: &Element) -> Call<()> {
        self.open(element)
            .element()
            .set_focus()
            .map_err(|error| failure(UIA, &error))
    }

    fn take_focus(&mut self, object: &Object) -> Call<()> {
        object
            .accessible
            .take_focus()
            .map_err(|error| failure(MSAA, &error))
    }

    fn program(&mut self, process: Pid) -> Option<Program> {
        let unopenable = Program {
            key: ProcessKey::Unopenable(process),
            name: AppName::NotRead,
        };
        match verbatim_win32::process::read_process(process.0) {
            ProcessRead::Running { created, image } => Some(Program {
                key: ProcessKey::Run(ProcessRun {
                    pid: process,
                    created,
                }),
                name: AppName::of(&verbatim_win32::process::identity(&image)),
            }),
            ProcessRead::Refused => Some(unopenable),
            // The process may run: it is told as one whose facts are not
            // read, never as ended (Claude, 2026-12-07).
            ProcessRead::Failed(error) => {
                tracing::warn!(pid = process.0, %error, "a process could not be read");
                Some(unopenable)
            }
            ProcessRead::Ended => None,
        }
    }

    fn provider(&mut self, window: WindowHandle) -> Call<ProviderAnswer> {
        let probe = verbatim_uia::raw_probe(isize::from(window));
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
        verbatim_win32::window::hang_state(isize::from(window)).is_hung()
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
        match verbatim_ia2::send_integers(isize::from(window), sent, w, l) {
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
        let made = Accessible::of_event(isize::from(ids.window), ids.object, ids.child);
        Ok(Object {
            accessible: made.map_err(|error| failure(MSAA, &error))?,
            event: Some(ids),
        })
    }

    fn object_window(&mut self, object: &Object) -> Call<WindowHandle> {
        match object.accessible.window_read() {
            Ok(Some(window)) => Ok(WindowHandle::from(window)),
            // An object that names no window is one no reader can place.
            Ok(None) => Err(CallError::Failed(AppFailure::Unreadable)),
            Err(error) => Err(failure(MSAA, &error)),
        }
    }

    fn object_ids(&mut self, object: &Object) -> HeldIds {
        HeldIds {
            event: object.event,
            held_child: object.accessible.child(),
        }
    }

    fn object_identity(&mut self, object: &Object) -> Option<Vec<u8>> {
        identity(object)
    }

    fn object_address(&mut self, object: &Object) -> Option<MsaaIds> {
        let identity = identity(object)?;
        let (window, object, child) = verbatim_ia2::address_of(&identity)?;
        Some(MsaaIds {
            window: WindowHandle::from(window),
            object,
            child,
        })
    }

    fn same_object(&mut self, one: &Object, other: &Object) -> bool {
        match (one.accessible.canonical(), other.accessible.canonical()) {
            (Some(one), Some(other)) => one == other,
            _ => false,
        }
    }

    fn field(&mut self, object: &Object, field: Field) -> Call<Value> {
        let accessible = &object.accessible;
        let text = |field| {
            let read = accessible.text_field(field);
            Ok(Value::Text(read.map_err(|error| failure(MSAA, &error))?))
        };
        match field {
            Field::Name => text(TextField::Name),
            Field::Value => text(TextField::Value),
            Field::Description => text(TextField::Description),
            Field::Shortcut => text(TextField::Shortcut),
            Field::Role => value(
                &accessible
                    .role_value()
                    .map_err(|error| failure(MSAA, &error))?,
            ),
            Field::State => value(
                &accessible
                    .state_value()
                    .map_err(|error| failure(MSAA, &error))?,
            ),
            Field::Location => {
                let rect = accessible
                    .location_read()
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
        let parent = object
            .accessible
            .parent()
            .map_err(|error| failure(MSAA, &error))?;
        Ok(parent.map(|accessible| Object {
            accessible,
            event: None,
        }))
    }

    fn object_children(&mut self, object: &Object) -> Call<Vec<Object>> {
        let children = object.accessible.children_reached();
        let children = children.map_err(|error| failure(MSAA, &error))?;
        Ok(children
            .into_iter()
            .filter_map(|child| Self::reached(object, child))
            .collect())
    }

    fn object_focus(&mut self, object: &Object) -> Call<Option<Object>> {
        let focus = object.accessible.focus_reached();
        Ok(match focus.map_err(|error| failure(MSAA, &error))? {
            // The object itself has the focus.
            Reached::Child(verbatim_ia2::CHILDID_SELF) => Some(object.clone()),
            reached @ (Reached::Nothing
            | Reached::Child(_)
            | Reached::Object(_)
            | Reached::Other) => Self::reached(object, reached),
        })
    }

    fn object_child(&mut self, object: &Object, child: i32) -> Object {
        Object {
            accessible: object.accessible.with_child(child),
            event: object.event.map(|ids| MsaaIds { child, ..ids }),
        }
    }
}

/// The reads of windows alone, made on any thread: Core's shell's for
/// acceptance, and every platform's.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemWindows;

impl<M: Programs> Windows for WinPlatform<M> {
    fn window(&mut self, window: WindowHandle) -> Option<WindowFacts> {
        SystemWindows.window(window)
    }

    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Option<WindowHandle> {
        SystemWindows.ancestor(window, which)
    }

    fn desktop(&mut self) -> Option<WindowHandle> {
        SystemWindows.desktop()
    }

    fn foreground(&mut self) -> Option<WindowHandle> {
        SystemWindows.foreground()
    }

    fn foreground_thread(&mut self) -> Option<ThreadWindows> {
        SystemWindows.foreground_thread()
    }
}

impl Windows for SystemWindows {
    fn window(&mut self, window: WindowHandle) -> Option<WindowFacts> {
        let handle = isize::from(window);
        if !verbatim_win32::window::window_exists(handle) {
            return None;
        }
        let reads = ReadOnce::new(&SystemReads);
        // A window whose class Windows does not give is none, as is one
        // with no owner thread.
        let class = verbatim_win32::window::class_name(handle)?;
        let node = node_window(&reads, handle);
        let thread = ThreadId::new(node.thread)?;
        let program = match node.program {
            ProgramOf::Owner(pid) => Some(pid),
            ProgramOf::Unreadable | ProgramOf::NotRead => None,
        };
        Some(WindowFacts {
            class,
            process: node.process,
            program,
            thread,
            visible: verbatim_win32::window::window_is_visible(handle),
            topmost: reads.topmost(handle),
        })
    }

    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Option<WindowHandle> {
        let found = match which {
            Ancestor::Parent => verbatim_win32::window::parent(isize::from(window)),
            Ancestor::Root => verbatim_win32::window::top_level_of(isize::from(window)),
            Ancestor::RootOwner => verbatim_win32::window::root_owner_of(isize::from(window)),
        };
        handle(found)
    }

    fn desktop(&mut self) -> Option<WindowHandle> {
        handle(verbatim_win32::window::desktop_window())
    }

    fn foreground(&mut self) -> Option<WindowHandle> {
        handle(verbatim_win32::window::foreground_window_handle())
    }

    fn foreground_thread(&mut self) -> Option<ThreadWindows> {
        let thread = verbatim_win32::window::gui_thread(0)?;
        Some(ThreadWindows {
            active: thread.active.map(WindowHandle::from),
            focus: thread.focus.map(WindowHandle::from),
        })
    }
}

/// A window handle, `None` for Windows' 0.
fn handle(window: isize) -> Option<WindowHandle> {
    (window != 0).then_some(WindowHandle::from(window))
}

/// An MSAA object's identity string, `None` for one with none, or whose
/// read failed, which is logged here, its taker, as NVDA's identity read
/// takes a failure as none (`nvda/source/NVDAObjects/IAccessible/__init__.py`
/// 798 to 801).
fn identity(object: &Object) -> Option<Vec<u8>> {
    match object.accessible.identity_string() {
        Ok(identity) => identity,
        Err(error) => {
            failure(MSAA, &error).log_taken("an MSAA identity read is no identity");
            None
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
    if verbatim_win32::calls::is_abandoned(error) && verbatim_win32::calls::abandoned() {
        CallError::Refused
    } else if gone(error) {
        CallError::Gone
    } else {
        CallError::Failed(AppFailure::of_code(error.code().0))
    }
}

/// The trait's value of what a call answered.
pub(crate) fn value(read: &VARIANT) -> Call<Value> {
    value_of(Variant::of(read))
}

/// The trait's value of a parsed `VARIANT`: an object or another type is
/// none of the trait's values, so the read fails as one no reader can use.
fn value_of(read: Variant) -> Call<Value> {
    Ok(match read {
        Variant::Empty | Variant::NotSupported => Value::Absent,
        Variant::Mixed => Value::Mixed,
        Variant::Bool(value) => Value::Bool(value),
        Variant::I4(value) => Value::I4(value),
        Variant::R8(value) => Value::R8(value),
        Variant::Text(value) => Value::Text(value),
        Variant::I4s(values) => Value::I4s(values),
        Variant::R8s(values) => Value::R8s(values),
        Variant::Unknown(_) => return Err(CallError::Failed(AppFailure::Unreadable)),
        Variant::Other(kind) => {
            tracing::debug!(kind, "a value of a type the readers do not read");
            return Err(CallError::Failed(AppFailure::Unreadable));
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
