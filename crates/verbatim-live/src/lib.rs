//! The readers' API traits over Windows (`docs/design/recording.md`, "The
//! replay build's amendment"): [`Live`], whose every method is one call into
//! Windows or an application, answered raw, deciding nothing. Every
//! composition, parse and classification is `Platform`'s, in the logic tier,
//! which the live readers run over `Recorded<Live>` and the replay over
//! `Replayed`.
//!
//! The objects it hands out are newtypes with private fields and no method,
//! so another crate can hold, clone and drop one, never reach inside it. Its
//! code is safe: every unsafe call is in the wrapper crates it calls.

// Unit tests may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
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
        clippy::unwrap_used
    )
)]
#![forbid(unsafe_code)]

pub mod core_shell;
mod program;
pub mod reader;
mod start;

pub use start::{Line, Logged};

use std::convert::Infallible;

use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomationCondition, IUIAutomationElement, IUIAutomationElementArray,
    IUIAutomationTextPattern, IUIAutomationTextRange, IUIAutomationTreeWalker, NAVDIR_FIRSTCHILD,
    NAVDIR_LASTCHILD, NAVDIR_NEXT, NAVDIR_PREVIOUS, NotificationKind, NotificationProcessing,
    StructureChangeType, TextUnit as UiaUnit, TextUnit_Character, TextUnit_Document, TextUnit_Line,
    TextUnit_Page, TextUnit_Paragraph, TextUnit_Word, TreeScope as UiaTreeScope, TreeScope_Element,
    TreeScope_Subtree, UIA_EVENT_ID, UIA_PROPERTY_ID, UIA_TEXTATTRIBUTE_ID,
};
use windows::core::Interface;

use verbatim_ia2::{Accessible, Unanswered};
use verbatim_model::{Pid, ThreadId, WindowHandle};
use verbatim_protocol::api::msaa::{IntegerMessage, NavDir, Reached, Sent, TextField};
use verbatim_protocol::api::program::{ProgramAnswer, ProgramFailure, Shapes};
use verbatim_protocol::api::uia::{
    CachedFailure, ElementsOr, Endpoint, Probe, TextUnit, TreeStep, UiaAttributeId, UiaPropertyId,
};
use verbatim_protocol::api::{
    Ancestor, ClockApi, GuiThreadOf, Handled, LinkApi, MsaaApi, Objects, ProcessApi, Route,
    ThreadWindows, TreeScope, UiaApi, UiaCallback, UiaEventApi, UiaSink, WinEventApi, WinEventSink,
    WindowOwner, WindowsApi,
};
use verbatim_reader_rules_rewrite::platform::{Apis, Opens};
use verbatim_recording::raw::{Raw, RawAnswer};
use verbatim_recording::utf16::Utf16;
use verbatim_uia::text::{TextPatternExt, TextRangeExt};
use verbatim_uia::{ById, ByIdExt, CachedRead, CallFailure, IdRequest, InMta, Subscription, Uia};
use verbatim_win32::process::QueryHandle;
use verbatim_win32::threads::{MayBlock, Mta};

/// Windows, as the readers call it, on a thread in the apartment, with its
/// own client or the process's shared one.
pub struct Live {
    mta: Mta,
    uia: Uia,
    /// What the thread's calls are charged to, which its gate reads.
    charge: Charge,
    /// The remote programs this thread built.
    programs: program::Programs,
}

impl std::fmt::Debug for Live {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Live").finish_non_exhaustive()
    }
}

impl Live {
    /// Windows on this thread, which `mta` says is in the apartment, with a
    /// client of its own, as a worker's is.
    ///
    /// # Errors
    ///
    /// The COM error when the client cannot be made.
    pub fn new(mta: Mta, charge: Charge) -> windows::core::Result<Self> {
        Ok(Self::with_client(mta, Uia::new()?, charge))
    }

    /// Windows on this thread, which `mta` says is in the apartment, on the
    /// client `uia`, the process's shared one, so that no client is made
    /// per callback.
    #[must_use]
    pub fn with_client(mta: Mta, uia: Uia, charge: Charge) -> Self {
        Self {
            mta,
            uia,
            charge,
            programs: program::Programs::default(),
        }
    }

    /// Ends it, giving back its thread's proof of the apartment.
    #[must_use]
    pub fn end(self) -> Mta {
        self.mta
    }

    /// An element this thread received outside a call, in the apartment: an
    /// event's sender.
    fn element(&self, element: ById) -> Element {
        Element(InMta::new(&self.mta, element))
    }

    fn opened<'a>(&'a self, element: &'a Element) -> &'a ById {
        element.0.get(&self.mta)
    }
}

/// A UI Automation element, which crosses between the threads of the
/// apartment. One on its way to a worker or the registration thread is an
/// `UnopenedElement`, which only a thread where blocking is allowed opens,
/// with its `MayBlock`, since the element's last release can wait on its
/// application. A reader's main or hook thread, or a callback thread, has
/// none, so it cannot open one:
///
/// ```compile_fail
/// use verbatim_reader_rules_rewrite::platform::UnopenedElement;
/// use verbatim_live::Element;
///
/// fn on_the_main_thread(element: UnopenedElement<Element>) -> Element {
///     element.open(&())
/// }
/// ```
#[derive(Clone, Debug)]
pub struct Element(InMta<ById>);

/// A UI Automation text range.
#[derive(Clone, Debug)]
pub struct Range(IUIAutomationTextRange);

/// An MSAA object at a child id.
#[derive(Clone, Debug)]
pub struct Object(Accessible);

/// A process opened for query, closed when dropped.
#[derive(Debug)]
pub struct Process(QueryHandle);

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

impl Objects for Live {
    type Element = Element;
    type Range = Range;
    type Object = Object;
    type Process = Process;
    type Request = Request;
    type Walker = Walker;
    type Condition = Condition;
    type Pattern = Pattern;
    type Ending = std::convert::Infallible;
    type Blob = Vec<u8>;
    type Miss = Infallible;
}

// A worker's or the registration thread's proof opens an element there.
impl Opens<Element> for MayBlock {}

impl Apis for Live {
    type MayBlock = MayBlock;

    /// Has the registration thread run `release`, after everything asked of
    /// it before.
    fn blocking(release: Box<dyn FnOnce() + Send>) {
        verbatim_uia::Registration::release_queued(Box::new(move |_: &MayBlock| release()));
    }
}

/// A call's answer: its value, or its failure's `HRESULT`.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the API's answer, which only a replay can miss"
)]
fn code<T>(made: windows::core::Result<T>) -> Result<Result<T, i32>, Infallible> {
    Ok(made.map_err(|error| error.code().0))
}

/// The library's split of a failure, joined again: the API answers the code.
fn joined(failed: CallFailure) -> windows::core::Error {
    let (CallFailure::TimedOut(error) | CallFailure::Gone(error) | CallFailure::Other(error)) =
        failed;
    error
}

const fn unit(unit: TextUnit) -> UiaUnit {
    match unit {
        TextUnit::Character => TextUnit_Character,
        TextUnit::Word => TextUnit_Word,
        TextUnit::Line => TextUnit_Line,
        TextUnit::Paragraph => TextUnit_Paragraph,
        TextUnit::Page => TextUnit_Page,
        TextUnit::Document => TextUnit_Document,
    }
}

/// `E_INVALIDARG`, UI Automation's answer for a condition's value it does
/// not take.
const E_INVALIDARG: i32 = windows::Win32::Foundation::E_INVALIDARG.0;

/// A condition's value, given as its `VARIANT`'s tag and payload, as UI
/// Automation takes it.
fn variant(value: &Raw) -> Result<VARIANT, i32> {
    let Raw::Variant(answer) = value else {
        return Err(E_INVALIDARG);
    };
    let RawAnswer { vt, v } = answer.as_ref();
    match (*vt, v) {
        (11, Raw::Bool(value)) => Ok(VARIANT::from(*value)),
        (3, Raw::Int(value)) => i32::try_from(*value)
            .ok()
            .map(VARIANT::from)
            .ok_or(E_INVALIDARG),
        (5, Raw::Float(value)) => Ok(VARIANT::from(value.value())),
        (8, Raw::Str(text)) => Ok(VARIANT::from(windows::core::BSTR::from_wide(text.units()))),
        _ => Err(E_INVALIDARG),
    }
}

/// The elements an element array's or an element's `VARIANT` names, each
/// read with its failure kept; any other value raw.
fn named(read: &VARIANT) -> windows::core::Result<Option<Vec<IUIAutomationElement>>> {
    let verbatim_uia::Variant::Unknown(unknown) = verbatim_uia::Variant::of(read) else {
        return Ok(None);
    };
    if let Ok(array) = unknown.cast::<IUIAutomationElementArray>() {
        return verbatim_uia::elements_read(&array).map(Some);
    }
    Ok(unknown
        .cast::<IUIAutomationElement>()
        .ok()
        .map(|element| vec![element]))
}

impl UiaApi for Live {
    fn cache_request(
        &mut self,
        properties: &Vec<UiaPropertyId>,
    ) -> Result<Result<Request, i32>, Infallible> {
        let ids: Vec<i32> = properties.iter().map(|property| property.0).collect();
        code(self.uia.id_request(&ids).map(Request))
    }

    fn focused(&mut self, request: &Request) -> Result<Result<Element, i32>, Infallible> {
        code(
            self.uia
                .focused_by(&request.0)
                .map(|found| self.element(found)),
        )
    }

    fn root_element(&mut self, request: &Request) -> Result<Result<Element, i32>, Infallible> {
        code(
            self.uia
                .root_element_by(&request.0)
                .map(|root| self.element(root)),
        )
    }

    fn remove_all_event_handlers(&mut self) -> Result<Result<(), i32>, Infallible> {
        code(self.uia.remove_all_event_handlers())
    }

    fn element_from_handle(
        &mut self,
        window: &WindowHandle,
        request: &Request,
    ) -> Result<Result<Element, i32>, Infallible> {
        let found = self.uia.window_element_by(isize::from(*window), &request.0);
        code(found.map(|found| self.element(found)))
    }

    fn refill(
        &mut self,
        element: &Element,
        request: &Request,
    ) -> Result<Result<Element, i32>, Infallible> {
        let built = request.0.fill(self.opened(element).element());
        code(built.map(|built| self.element(built)))
    }

    fn cached(
        &mut self,
        element: &Element,
        property: &UiaPropertyId,
        ignore_default: &bool,
    ) -> Result<Result<Raw, CachedFailure>, Infallible> {
        Ok(
            match self.opened(element).cached(property.0, *ignore_default) {
                Ok(read) => Ok(verbatim_uia::raw_variant(&read)),
                Err(CachedRead::Failed(error)) => Err(CachedFailure::Failed(error.code().0)),
                Err(CachedRead::NotRequested) => Err(CachedFailure::NotRequested),
            },
        )
    }

    fn current(
        &mut self,
        element: &Element,
        property: &UiaPropertyId,
        ignore_default: &bool,
    ) -> Result<Result<Raw, i32>, Infallible> {
        let read = self
            .opened(element)
            .element()
            .current_value(property.0, *ignore_default);
        code(read.map(|read| verbatim_uia::raw_variant(&read)))
    }

    fn current_elements(
        &mut self,
        element: &Element,
        property: &UiaPropertyId,
    ) -> Result<Result<ElementsOr<Element>, i32>, Infallible> {
        let read = self
            .opened(element)
            .element()
            .current_value(property.0, false);
        code(read.and_then(|read| {
            Ok(match named(&read)? {
                Some(named) => ElementsOr::Elements(
                    named
                        .into_iter()
                        .map(|element| self.element(ById::delivered(element, &[])))
                        .collect(),
                ),
                None => ElementsOr::Value(verbatim_uia::raw_variant(&read)),
            })
        }))
    }

    fn runtime_id(&mut self, element: &Element) -> Result<Result<Vec<i32>, i32>, Infallible> {
        code(verbatim_uia::runtime_id(self.opened(element).element()))
    }

    fn compare_elements(
        &mut self,
        one: &Element,
        other: &Element,
    ) -> Result<Result<bool, i32>, Infallible> {
        let (one, other) = (self.opened(one).element(), self.opened(other).element());
        code(self.uia.compare_elements(one, other))
    }

    fn raw_view_walker(&mut self) -> Result<Result<Walker, i32>, Infallible> {
        code(self.uia.raw_view_walker().map(Walker))
    }

    fn control_view_walker(&mut self) -> Result<Result<Walker, i32>, Infallible> {
        code(self.uia.control_view_walker().map(Walker))
    }

    fn raw_condition(&mut self) -> Result<Result<Condition, i32>, Infallible> {
        code(self.uia.raw_condition().map(Condition))
    }

    fn control_condition(&mut self) -> Result<Result<Condition, i32>, Infallible> {
        code(self.uia.control_condition().map(Condition))
    }

    fn property_condition(
        &mut self,
        property: &UiaPropertyId,
        value: &Raw,
    ) -> Result<Result<Condition, i32>, Infallible> {
        let value = match variant(value) {
            Ok(value) => value,
            Err(code) => return Ok(Err(code)),
        };
        code(
            self.uia
                .property_condition(UIA_PROPERTY_ID(property.0), &value)
                .map(Condition),
        )
    }

    fn not_condition(
        &mut self,
        condition: &Condition,
    ) -> Result<Result<Condition, i32>, Infallible> {
        code(self.uia.not_condition(&condition.0).map(Condition))
    }

    fn tree_walker(&mut self, condition: &Condition) -> Result<Result<Walker, i32>, Infallible> {
        code(self.uia.walker(&condition.0).map(Walker))
    }

    fn walk(
        &mut self,
        walker: &Walker,
        from: &Element,
        to: &TreeStep,
        request: &Request,
    ) -> Result<Result<Option<Element>, i32>, Infallible> {
        let stepped = request.0.walk(&walker.0, self.opened(from).element(), *to);
        code(stepped.map(|found| found.map(|found| self.element(found))))
    }

    fn text_pattern(
        &mut self,
        element: &Element,
    ) -> Result<Result<Option<Pattern>, i32>, Infallible> {
        let found = verbatim_uia::text::text_pattern(self.opened(element).element());
        code(found.map(|found| found.map(Pattern)).map_err(joined))
    }

    fn document_range(&mut self, pattern: &Pattern) -> Result<Result<Range, i32>, Infallible> {
        code(pattern.0.document_range().map(Range))
    }

    fn selection(&mut self, pattern: &Pattern) -> Result<Result<Vec<Range>, i32>, Infallible> {
        code(
            pattern
                .0
                .selection()
                .map(|ranges| ranges.into_iter().map(Range).collect()),
        )
    }

    fn visible_ranges(&mut self, pattern: &Pattern) -> Result<Result<Vec<Range>, i32>, Infallible> {
        let ranges = pattern.0.visible_ranges();
        code(ranges.map(|ranges| ranges.into_iter().map(Range).collect()))
    }

    fn text(&mut self, range: &Range, most: &i32) -> Result<Result<Utf16, i32>, Infallible> {
        code(range.0.text(*most).map(Utf16::new))
    }

    fn compare_endpoints(
        &mut self,
        range: &Range,
        at: &Endpoint,
        other: &Range,
        other_end: &Endpoint,
    ) -> Result<Result<i32, i32>, Infallible> {
        code(range.0.compare_endpoints(*at, &other.0, *other_end))
    }

    fn clone_range(&mut self, range: &Range) -> Result<Result<Range, i32>, Infallible> {
        code(range.0.clone_range().map(Range))
    }

    fn expand_to_enclosing_unit(
        &mut self,
        range: &Range,
        to: &TextUnit,
    ) -> Result<Result<(), i32>, Infallible> {
        code(range.0.expand(unit(*to)))
    }

    fn move_by(
        &mut self,
        range: &Range,
        by: &TextUnit,
        count: &i32,
    ) -> Result<Result<i32, i32>, Infallible> {
        code(range.0.move_by(unit(*by), *count))
    }

    fn move_endpoint_by_unit(
        &mut self,
        range: &Range,
        at: &Endpoint,
        by: &TextUnit,
        count: &i32,
    ) -> Result<Result<i32, i32>, Infallible> {
        code(range.0.move_endpoint_by_unit(*at, unit(*by), *count))
    }

    fn move_endpoint_by_range(
        &mut self,
        range: &Range,
        at: &Endpoint,
        other: &Range,
        other_end: &Endpoint,
    ) -> Result<Result<(), i32>, Infallible> {
        code(range.0.move_endpoint_to(*at, &other.0, *other_end))
    }

    fn attribute_value(
        &mut self,
        range: &Range,
        attribute: &UiaAttributeId,
    ) -> Result<Result<Raw, i32>, Infallible> {
        let read = range.0.attribute(UIA_TEXTATTRIBUTE_ID(attribute.0));
        code(read.map(|read| verbatim_uia::raw_variant(&read)))
    }

    fn select(&mut self, range: &Range) -> Result<Result<(), i32>, Infallible> {
        code(range.0.select())
    }

    fn set_focus(&mut self, element: &Element) -> Result<Result<(), i32>, Infallible> {
        code(self.opened(element).element().set_focus())
    }

    fn locale_name(&mut self, locale: &u32) -> Result<Option<Utf16>, Infallible> {
        let name = verbatim_uia::text::locale_name(*locale);
        Ok(name.map(|name| Utf16::from(name.as_str())))
    }

    fn provider_probe(&mut self, window: &WindowHandle) -> Result<Probe, Infallible> {
        Ok(verbatim_uia::raw_probe_parts(isize::from(*window)))
    }

    fn run(
        &mut self,
        element: &Element,
        ranges: &Vec<Range>,
        shapes: &Shapes,
    ) -> Result<Result<ProgramAnswer<Range>, ProgramFailure>, Infallible> {
        let ranges: Vec<IUIAutomationTextRange> =
            ranges.iter().map(|range| range.0.clone()).collect();
        let element = self.opened(element).element();
        Ok(program::run(&self.programs, element, &ranges, shapes))
    }
}

/// What a step from an MSAA object reached, as the API answers it.
fn reached(reached: verbatim_ia2::Reached) -> Reached<Object> {
    match reached {
        verbatim_ia2::Reached::Nothing => Reached::Nothing,
        verbatim_ia2::Reached::Child(child) => Reached::Child(child),
        verbatim_ia2::Reached::Object(accessible) => Reached::Object(Object(accessible)),
        verbatim_ia2::Reached::Other => Reached::Other,
    }
}

const fn field(field: TextField) -> verbatim_ia2::TextField {
    match field {
        TextField::Name => verbatim_ia2::TextField::Name,
        TextField::Value => verbatim_ia2::TextField::Value,
        TextField::Description => verbatim_ia2::TextField::Description,
        TextField::Shortcut => verbatim_ia2::TextField::Shortcut,
    }
}

const fn message(message: IntegerMessage) -> verbatim_ia2::IntegerMessage {
    match message {
        IntegerMessage::TreeViewItemOfChild => verbatim_ia2::IntegerMessage::TreeViewItemOfChild,
        IntegerMessage::TreeViewNextItem => verbatim_ia2::IntegerMessage::TreeViewNextItem,
        IntegerMessage::ListViewItemCount => verbatim_ia2::IntegerMessage::ListViewItemCount,
    }
}

impl MsaaApi for Live {
    fn object_from_event(
        &mut self,
        window: &WindowHandle,
        object: &i32,
        child: &i32,
    ) -> Result<Result<(Object, i32), i32>, Infallible> {
        let made = Accessible::of_event(isize::from(*window), *object, *child);
        code(made.map(|accessible| {
            let child = accessible.child();
            (Object(accessible), child)
        }))
    }

    fn with_child(&mut self, object: &Object, child: &i32) -> Result<Object, Infallible> {
        Ok(Object(object.0.with_child(*child)))
    }

    fn window_of(
        &mut self,
        object: &Object,
    ) -> Result<Result<Option<WindowHandle>, i32>, Infallible> {
        code(
            object
                .0
                .window_read()
                .map(|window| window.and_then(WindowHandle::new)),
        )
    }

    fn query_identity(&mut self, object: &Object) -> Result<Result<bool, i32>, Infallible> {
        code(object.0.has_identity())
    }

    fn identity_string(
        &mut self,
        object: &Object,
    ) -> Result<Result<Option<Vec<u8>>, i32>, Infallible> {
        code(object.0.identity_string())
    }

    fn address_of(
        &mut self,
        identity: &Vec<u8>,
    ) -> Result<Result<Option<(isize, i32, i32)>, i32>, Infallible> {
        code(verbatim_ia2::address_of(identity))
    }

    fn canonical(&mut self, object: &Object) -> Result<Option<usize>, Infallible> {
        Ok(object.0.canonical())
    }

    fn text_field(
        &mut self,
        object: &Object,
        read: &TextField,
    ) -> Result<Result<Utf16, i32>, Infallible> {
        let text = object.0.text_field(field(*read));
        code(text.map(|text| Utf16::from(text.as_str())))
    }

    fn role(&mut self, object: &Object) -> Result<Result<Raw, i32>, Infallible> {
        code(
            object
                .0
                .role_value()
                .map(|role| verbatim_uia::raw_variant(&role)),
        )
    }

    fn state(&mut self, object: &Object) -> Result<Result<Raw, i32>, Infallible> {
        code(
            object
                .0
                .state_value()
                .map(|state| verbatim_uia::raw_variant(&state)),
        )
    }

    fn location(
        &mut self,
        object: &Object,
    ) -> Result<Result<(i32, i32, i32, i32), i32>, Infallible> {
        let rect = object.0.location_read();
        code(rect.map(|rect| (rect.left, rect.top, rect.width, rect.height)))
    }

    fn parent(&mut self, object: &Object) -> Result<Result<Option<Object>, i32>, Infallible> {
        code(object.0.parent().map(|parent| parent.map(Object)))
    }

    fn children(
        &mut self,
        object: &Object,
    ) -> Result<Result<Vec<Reached<Object>>, i32>, Infallible> {
        let children = object.0.children_reached();
        code(children.map(|children| children.into_iter().map(reached).collect()))
    }

    fn child_count(&mut self, object: &Object) -> Result<Result<i32, i32>, Infallible> {
        code(object.0.child_count())
    }

    fn focus(&mut self, object: &Object) -> Result<Result<Reached<Object>, i32>, Infallible> {
        code(object.0.focus_reached().map(reached))
    }

    fn navigate(
        &mut self,
        object: &Object,
        navdir: &NavDir,
    ) -> Result<Result<Reached<Object>, i32>, Infallible> {
        let navdir = match navdir {
            NavDir::Next => NAVDIR_NEXT,
            NavDir::Previous => NAVDIR_PREVIOUS,
            NavDir::FirstChild => NAVDIR_FIRSTCHILD,
            NavDir::LastChild => NAVDIR_LASTCHILD,
        };
        code(object.0.navigate_reached(navdir.cast_signed()).map(reached))
    }

    fn first_child(&mut self, object: &Object) -> Result<Result<Reached<Object>, i32>, Infallible> {
        code(object.0.first_child_reached().map(reached))
    }

    fn last_child(&mut self, object: &Object) -> Result<Result<Reached<Object>, i32>, Infallible> {
        code(object.0.last_child_reached().map(reached))
    }

    fn take_focus(&mut self, object: &Object) -> Result<Result<(), i32>, Infallible> {
        code(object.0.take_focus())
    }

    fn send_message(
        &mut self,
        window: &WindowHandle,
        sent: &IntegerMessage,
        w: &usize,
        l: &isize,
    ) -> Result<Sent, Infallible> {
        Ok(
            match verbatim_ia2::send_integers(isize::from(*window), message(*sent), *w, *l) {
                Ok(answer) => Sent::Answer(answer),
                Err(Unanswered::Failed(code)) => Sent::Failed(code.0),
                Err(Unanswered::Gone) => Sent::Gone,
                Err(Unanswered::Abandoned) => Sent::Abandoned,
            },
        )
    }
}

/// Windows' reads of windows and processes alone, on any thread, with no
/// apartment and no UI Automation client: Core's shell's, and [`Live`]'s.
#[derive(Clone, Copy, Debug, Default)]
pub struct System;

impl Objects for System {
    type Element = Infallible;
    type Range = Infallible;
    type Object = Infallible;
    type Process = Process;
    type Request = Infallible;
    type Walker = Infallible;
    type Condition = Infallible;
    type Pattern = Infallible;
    type Ending = std::convert::Infallible;
    type Blob = Vec<u8>;
    type Miss = Infallible;
}

impl WindowsApi for System {
    fn is_window(&mut self, window: &WindowHandle) -> Result<bool, Infallible> {
        Ok(verbatim_win32::window::window_exists(isize::from(*window)))
    }

    fn class_name(&mut self, window: &WindowHandle) -> Result<Utf16, Infallible> {
        let class = verbatim_win32::window::class_name(isize::from(*window));
        Ok(Utf16::from(class.as_deref().unwrap_or_default()))
    }

    fn owner(&mut self, window: &WindowHandle) -> Result<Option<WindowOwner>, Infallible> {
        let (thread, process) = verbatim_win32::window::owner_raw(isize::from(*window));
        Ok(ThreadId::new(thread)
            .zip(Pid::known(process))
            .map(|(thread, process)| WindowOwner { thread, process }))
    }

    fn console_host(&mut self, client: &Pid) -> Result<Option<Pid>, Infallible> {
        Ok(verbatim_win32::provider::console_host_of(client.0).and_then(Pid::known))
    }

    fn visible(&mut self, window: &WindowHandle) -> Result<bool, Infallible> {
        Ok(verbatim_win32::window::window_is_visible(isize::from(
            *window,
        )))
    }

    fn ex_style(&mut self, window: &WindowHandle) -> Result<u32, Infallible> {
        Ok(verbatim_win32::window::ex_style(isize::from(*window)))
    }

    fn style(&mut self, window: &WindowHandle) -> Result<isize, Infallible> {
        Ok(verbatim_win32::window::style(isize::from(*window)))
    }

    fn text(&mut self, window: &WindowHandle) -> Result<Utf16, Infallible> {
        Ok(Utf16::from(
            verbatim_win32::window::text_raw(isize::from(*window)).as_str(),
        ))
    }

    fn ancestor(
        &mut self,
        window: &WindowHandle,
        which: &Ancestor,
    ) -> Result<Option<WindowHandle>, Infallible> {
        let ancestor = verbatim_win32::window::ancestor_raw(isize::from(*window), *which);
        Ok(WindowHandle::new(ancestor))
    }

    fn desktop(&mut self) -> Result<Option<WindowHandle>, Infallible> {
        Ok(WindowHandle::new(verbatim_win32::window::desktop_window()))
    }

    fn foreground(&mut self) -> Result<Option<WindowHandle>, Infallible> {
        Ok(verbatim_win32::window::foreground_window_handle().and_then(WindowHandle::new))
    }

    fn gui_thread(&mut self, thread: &GuiThreadOf) -> Result<Option<ThreadWindows>, Infallible> {
        // Windows reads thread 0 as the foreground thread.
        let thread = match thread {
            GuiThreadOf::Foreground => 0,
            GuiThreadOf::Of(thread) => thread.get(),
        };
        let read = verbatim_win32::window::gui_thread_raw(thread);
        Ok(read.map(|(active, focus)| ThreadWindows {
            active: WindowHandle::new(active),
            focus: WindowHandle::new(focus),
        }))
    }

    fn ghost_of(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        Ok(verbatim_win32::window::ghost_of(isize::from(*window)).and_then(WindowHandle::new))
    }

    fn hung_of_ghost(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible> {
        let hung = verbatim_win32::window::hung_window_from_ghost(isize::from(*window));
        Ok(hung.and_then(WindowHandle::new))
    }

    fn hung_app(&mut self, window: &WindowHandle) -> Result<bool, Infallible> {
        Ok(verbatim_win32::window::hung_app(isize::from(*window)))
    }

    fn input_desktop_opens(&mut self) -> Result<bool, Infallible> {
        Ok(verbatim_win32::window::input_desktop_opens())
    }
}

impl ProcessApi for System {
    fn open(&mut self, pid: &Pid) -> Result<Result<Process, i32>, Infallible> {
        Ok(verbatim_win32::process::Live.open(pid)?.map(Process))
    }

    fn exit_code(&mut self, process: &Process) -> Result<Result<u32, i32>, Infallible> {
        verbatim_win32::process::Live.exit_code(&process.0)
    }

    fn created(&mut self, process: &Process) -> Result<Result<u64, i32>, Infallible> {
        verbatim_win32::process::Live.created(&process.0)
    }

    fn image(&mut self, process: &Process) -> Result<Result<Utf16, i32>, Infallible> {
        verbatim_win32::process::Live.image(&process.0)
    }

    fn wait(&mut self, process: &Process, timeout: &u32) -> Result<Result<bool, i32>, Infallible> {
        verbatim_win32::process::Live.wait(&process.0, timeout)
    }

    fn integrity(&mut self, process: &Process) -> Result<Option<u32>, Infallible> {
        verbatim_win32::process::Live.integrity(&process.0)
    }
}

/// Live's reads of windows and processes are [`System`]'s.
macro_rules! forward {
    ($api:ident { $(fn $method:ident(&mut self $(, $arg:ident: $ty:ty)*) -> $answer:ty;)* }) => {
        impl $api for Live {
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
    fn class_name(&mut self, window: &WindowHandle) -> Result<Utf16, Infallible>;
    fn owner(&mut self, window: &WindowHandle) -> Result<Option<WindowOwner>, Infallible>;
    fn console_host(&mut self, client: &Pid) -> Result<Option<Pid>, Infallible>;
    fn visible(&mut self, window: &WindowHandle) -> Result<bool, Infallible>;
    fn ex_style(&mut self, window: &WindowHandle) -> Result<u32, Infallible>;
    fn style(&mut self, window: &WindowHandle) -> Result<isize, Infallible>;
    fn text(&mut self, window: &WindowHandle) -> Result<Utf16, Infallible>;
    fn ancestor(&mut self, window: &WindowHandle, which: &Ancestor) -> Result<Option<WindowHandle>, Infallible>;
    fn desktop(&mut self) -> Result<Option<WindowHandle>, Infallible>;
    fn foreground(&mut self) -> Result<Option<WindowHandle>, Infallible>;
    fn gui_thread(&mut self, thread: &GuiThreadOf) -> Result<Option<ThreadWindows>, Infallible>;
    fn ghost_of(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible>;
    fn hung_of_ghost(&mut self, window: &WindowHandle) -> Result<Option<WindowHandle>, Infallible>;
    fn hung_app(&mut self, window: &WindowHandle) -> Result<bool, Infallible>;
    fn input_desktop_opens(&mut self) -> Result<bool, Infallible>;
});

forward!(ProcessApi {
    fn open(&mut self, pid: &Pid) -> Result<Result<Process, i32>, Infallible>;
    fn exit_code(&mut self, process: &Process) -> Result<Result<u32, i32>, Infallible>;
    fn created(&mut self, process: &Process) -> Result<Result<u64, i32>, Infallible>;
    fn image(&mut self, process: &Process) -> Result<Result<Utf16, i32>, Infallible>;
    fn wait(&mut self, process: &Process, timeout: &u32) -> Result<Result<bool, i32>, Infallible>;
    fn integrity(&mut self, process: &Process) -> Result<Option<u32>, Infallible>;
});

impl ClockApi for Live {
    fn now(&mut self) -> u64 {
        System.now()
    }
}

/// The run's clock (`verbatim_process::clock`).
impl ClockApi for System {
    fn now(&mut self) -> u64 {
        verbatim_process::clock::now_us()
    }
}

/// What a thread's counted calls are charged to, which its gate asks
/// before each (`docs/design/recording.md`, "The call gate and the call
/// counts").
#[derive(Debug)]
pub enum Charge {
    /// A worker's lease: its calls are made while the root holds it.
    Worker(Leased),
    /// A thread whose calls are always made: the registration thread's and
    /// a UI Automation callback's.
    Unleased,
    /// A thread that must stay responsive, the hook thread, which makes no
    /// counted call: one asked is refused, and each refusal is a defect.
    Refusing,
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
            Charge::Worker(Leased(lease)) => lease.strong_count() == 0,
            Charge::Unleased => false,
            Charge::Refusing => {
                tracing::error!(target: verbatim_model::DEFECT_TARGET,
                    thread = std::thread::current().name().unwrap_or(""),
                    "a counted call on a thread that must stay responsive was refused");
                true
            }
        })
    }
}

/// An event handler group.
#[derive(Debug)]
pub struct Group(verbatim_uia::HandlerGroup);

/// A focus handler registered on the client.
#[derive(Debug)]
pub struct Focus(verbatim_uia::FocusHandle);

/// A handler's invocation made a callback of the API's: its sender, which UI
/// Automation filled by `ids`, made an element of this callback thread, in
/// the apartment; none when the thread cannot join it, which is logged.
fn arrived(
    raw: &IUIAutomationElement,
    ids: &[i32],
    callback: impl FnOnce(Element) -> UiaCallback<Element>,
) -> Option<UiaCallback<Element>> {
    match Mta::join() {
        Ok(mta) => Some(callback(Element(InMta::new(
            &mta,
            ById::delivered(raw.clone(), ids),
        )))),
        Err(error) => {
            tracing::error!(target: verbatim_model::DEFECT_TARGET, %error,
                "a UI Automation callback's thread could not join the apartment; its event is dropped");
            None
        }
    }
}

/// The library's subscription for what `handled` names, each invocation
/// made a callback and handed to `sink`.
fn subscription(handled: &Handled, ids: &[i32], sink: UiaSink<Element>) -> Subscription {
    let ids: std::sync::Arc<[i32]> = ids.into();
    match handled {
        Handled::Event { event, .. } => {
            let event = *event;
            Subscription::Event {
                event: UIA_EVENT_ID(event),
                callback: std::sync::Arc::new(move |raw: &IUIAutomationElement| {
                    let made = arrived(raw, &ids, |sender| UiaCallback::Event { sender, event });
                    if let Some(made) = made {
                        sink.deliver(made);
                    }
                }),
            }
        }
        Handled::Properties { properties, .. } => Subscription::PropertyValues {
            properties: properties
                .iter()
                .map(|property| UIA_PROPERTY_ID(property.0))
                .collect(),
            callback: std::sync::Arc::new(
                move |raw: &IUIAutomationElement, property: i32, value: &VARIANT| {
                    let value = verbatim_uia::raw_variant(value);
                    let made = arrived(raw, &ids, |sender| UiaCallback::Property {
                        sender,
                        property: UiaPropertyId(property),
                        value,
                    });
                    if let Some(made) = made {
                        sink.deliver(made);
                    }
                },
            ),
        },
        Handled::Structure { .. } => Subscription::Structure {
            callback: std::sync::Arc::new(
                move |raw: &IUIAutomationElement, change: StructureChangeType| {
                    let made = arrived(raw, &ids, |sender| UiaCallback::Structure {
                        sender,
                        change: change.0,
                    });
                    if let Some(made) = made {
                        sink.deliver(made);
                    }
                },
            ),
        },
        Handled::Notification { .. } => Subscription::Notifications {
            callback: std::sync::Arc::new(
                move |raw: &IUIAutomationElement,
                      kind: NotificationKind,
                      processing: NotificationProcessing,
                      display: Option<String>,
                      activity: Option<String>| {
                    let text = |text: Option<String>| {
                        // The library reads an empty string as none.
                        Utf16::new(text.map_or_else(Vec::new, |text| text.encode_utf16().collect()))
                    };
                    let made = arrived(raw, &ids, |sender| UiaCallback::Notification {
                        sender,
                        kind: kind.0,
                        processing: processing.0,
                        display: text(display),
                        activity: text(activity),
                    });
                    if let Some(made) = made {
                        sink.deliver(made);
                    }
                },
            ),
        },
    }
}

/// The library's tree scope of `handled`.
const fn tree_scope(handled: &Handled) -> UiaTreeScope {
    let (Handled::Event { scope, .. }
    | Handled::Properties { scope, .. }
    | Handled::Structure { scope }
    | Handled::Notification { scope }) = handled;
    match scope {
        TreeScope::Element => TreeScope_Element,
        TreeScope::Subtree => TreeScope_Subtree,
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

impl UiaEventApi for Live {
    type Group = Group;
    type Handler = ();
    type Focus = Focus;
    type Sink = UiaSink<Element>;

    fn create_event_handler_group(&mut self) -> Result<Result<Group, i32>, Infallible> {
        code(self.uia.create_event_handler_group().map(Group))
    }

    fn add_handler(
        &mut self,
        group: &Group,
        handled: &Handled,
        request: &Request,
        route: Route,
        sink: UiaSink<Element>,
    ) -> Result<Result<(), i32>, Infallible> {
        let subscription = subscription(handled, request.0.ids(), sink);
        code(
            group
                .0
                .add(subscription, tree_scope(handled), &request.0, logged(route)),
        )
    }

    fn add_event_handler_group(
        &mut self,
        element: &Element,
        group: &Group,
    ) -> Result<Result<(), i32>, Infallible> {
        let element = self.opened(element).element();
        code(self.uia.add_event_handler_group(element, &group.0))
    }

    fn remove_event_handler_group(
        &mut self,
        element: &Element,
        group: &Group,
    ) -> Result<Result<(), i32>, Infallible> {
        let element = self.opened(element).element();
        code(self.uia.remove_event_handler_group(element, &group.0))
    }

    fn add_focus_handler(
        &mut self,
        request: &Request,
        sink: UiaSink<Element>,
    ) -> Result<Result<Focus, i32>, Infallible> {
        let ids: std::sync::Arc<[i32]> = request.0.ids().into();
        let callback = std::sync::Arc::new(move |raw: &IUIAutomationElement| {
            let made = arrived(raw, &ids, |sender| UiaCallback::Focus { sender });
            if let Some(made) = made {
                sink.deliver(made);
            }
        });
        code(
            self.uia
                .add_focus_handler(&request.0, callback, logged(Route::Desktop))
                .map(Focus),
        )
    }

    fn remove_focus_handler(&mut self, focus: &Focus) -> Result<Result<(), i32>, Infallible> {
        code(self.uia.remove_focus_handler(&focus.0))
    }
}

impl WinEventApi for Live {
    type Hook = Hook;

    fn set_win_event_hook(
        &mut self,
        event: u32,
        process: u32,
        sink: WinEventSink,
    ) -> Result<Option<Hook>, Infallible> {
        Ok(verbatim_ia2::sink_hook::set(event, process, sink).map(|hook| Hook { _hook: hook }))
    }
}
