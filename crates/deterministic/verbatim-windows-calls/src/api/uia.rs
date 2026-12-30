//! UI Automation's calls: each one call of the client, an element, a cache request,
//! a walker, a text pattern or a range, answered raw, a failure as its
//! `HRESULT` and a value as its `VARIANT`'s tag and payload.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use verbatim_model::WindowHandle;

use super::program::{Answered, ProgramFailure, Shapes, Text};
use super::{Arg, Held, Lent, P, Recorded, Records, Replays, Shape, ShapeIn, Wire, Writes};
use crate::blob::Hash;
use crate::object::ObjectId;
use crate::raw::{F64Bits, Raw};
use crate::utf16::Utf16;

pub mod numbers;

/// A UI Automation property id (`PROPERTYID`), written in a line as its
/// number. Any number may be one: UI Automation registers property ids at
/// run time (`IUIAutomationRegistrar::RegisterProperty`), and refuses an id
/// it does not know with `E_INVALIDARG`, which the call's failure carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UiaPropertyId(pub i32);

impl std::fmt::Display for UiaPropertyId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// A UI Automation text attribute id (`TEXTATTRIBUTEID`), written in a line
/// as its number, of the same shape as [`UiaPropertyId`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UiaAttributeId(pub i32);

impl std::fmt::Display for UiaAttributeId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// A tree walker's step (`IUIAutomationTreeWalker`'s methods).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreeStep {
    /// `GetParentElementBuildCache`.
    Parent,
    /// `GetFirstChildElementBuildCache`.
    FirstChild,
    /// `GetLastChildElementBuildCache`.
    LastChild,
    /// `GetNextSiblingElementBuildCache`.
    Next,
    /// `GetPreviousSiblingElementBuildCache`.
    Previous,
    /// `NormalizeElementBuildCache`.
    Normalize,
}

/// A text range's endpoint (`TextPatternRangeEndpoint`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Endpoint {
    /// `TextPatternRangeEndpoint_Start`.
    Start,
    /// `TextPatternRangeEndpoint_End`.
    End,
}

/// A text unit (`TextUnit`), of those the readers move by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextUnit {
    /// `TextUnit_Character`.
    Character,
    /// `TextUnit_Format`.
    Format,
    /// `TextUnit_Word`.
    Word,
    /// `TextUnit_Line`.
    Line,
    /// `TextUnit_Paragraph`.
    Paragraph,
    /// `TextUnit_Page`.
    Page,
    /// `TextUnit_Document`.
    Document,
}

/// Why a cached read gave no value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CachedFailure {
    /// `GetCachedPropertyValueEx` failed with this `HRESULT`.
    Failed(i32),
    /// The element's cache request did not ask the property, which the
    /// element itself says, with no call.
    NotRequested,
}

/// The value a property condition compares a property with, of the
/// `VARIANT` types UI Automation's conditions take, each written in a line
/// by its name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConditionValue {
    /// `VT_BOOL`.
    Bool(bool),
    /// `VT_I4`.
    I4(i32),
    /// `VT_R8`, by its bits.
    R8(F64Bits),
    /// `VT_BSTR`.
    Text(Utf16),
}

/// What the raw provider probe, `WM_GETOBJECT` sent with `UiaRootObjectId`,
/// answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Probe {
    /// `SendMessageTimeoutW` reported success: the window's answer.
    Answered(i64),
    /// It reported failure: `GetLastError`'s code after it, 0 when it set
    /// none.
    Failed(u32),
}

/// `ERROR_TIMEOUT`.
pub const ERROR_TIMEOUT: u32 = 1460;
/// `ERROR_INVALID_WINDOW_HANDLE`.
pub const ERROR_INVALID_WINDOW_HANDLE: u32 = 1400;
/// What a window with a native UI Automation provider answers the raw
/// probe's `WM_GETOBJECT`.
pub const PROVIDER_ANSWER: i64 = 0x1_0000;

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
pub const fn probed(probe: Probe) -> Probed {
    match probe {
        Probe::Answered(PROVIDER_ANSWER) => Probed::Provider,
        Probe::Answered(answer) => Probed::Answered(answer),
        Probe::Failed(ERROR_TIMEOUT) => Probed::TimedOut,
        Probe::Failed(ERROR_INVALID_WINDOW_HANDLE) => Probed::Gone,
        Probe::Failed(other) => Probed::Failed(other),
    }
}

/// What a property's value names: the elements of an element array, or one
/// element, or any other value raw.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElementsOr<E> {
    /// The elements it names, in order.
    Elements(Vec<E>),
    /// Another value, as its `VARIANT`.
    Value(Raw),
}

objects! {
    /// The objects UI Automation's calls hand out.
    pub trait UiaObjects {
        /// A UI Automation element.
        El => Element: Clone;
        /// A UI Automation text range.
        Rn => Range: Clone;
        /// A UI Automation cache request.
        Rq => Request: Clone;
        /// A UI Automation tree walker.
        Wk => Walker: Clone;
        /// A UI Automation condition.
        Cd => Condition: Clone;
        /// A UI Automation text pattern.
        Pt => Pattern: Clone;
    }
}

/// A list of ranges, as a remote program imports them.
impl<A: UiaObjects> Arg<A> for Vec<Rn> {
    fn inner(at: &Vec<Held<A::Range>>) -> Lent<'_, Vec<A::Range>> {
        Lent::Owned(at.iter().map(|at| at.inner.clone()).collect())
    }
}

/// A list of elements, as a remote program imports them.
impl<A: UiaObjects> Arg<A> for Vec<El> {
    fn inner(at: &Vec<Held<A::Element>>) -> Lent<'_, Vec<A::Element>> {
        Lent::Owned(at.iter().map(|at| at.inner.clone()).collect())
    }
}

/// The elements a property's value names, or another value ([`ElementsOr`]).
pub enum Named {}

impl Wire for Named {
    type Line = ElementsOr<ObjectId>;

    fn ids(at: &Self::Line, out: &mut Vec<ObjectId>) {
        if let ElementsOr::Elements(elements) = at {
            out.extend(elements);
        }
    }

    fn ids_mut(at: &mut Self::Line, change: &mut dyn FnMut(&mut ObjectId)) {
        if let ElementsOr::Elements(elements) = at {
            elements.iter_mut().for_each(change);
        }
    }

    fn blobs(_: &Self::Line, _: &mut Vec<Hash>) {}
}

impl<O: UiaObjects> Shape<O> for Named {
    type At = ElementsOr<O::Element>;
}

impl<A: UiaObjects> Records<A> for Named {
    fn held(at: ShapeIn<Self, A>, recorder: &'static dyn Writes) -> ShapeIn<Self, Recorded<A>> {
        match at {
            ElementsOr::Elements(elements) => {
                ElementsOr::Elements(<Vec<El> as Records<A>>::held(elements, recorder))
            }
            ElementsOr::Value(value) => ElementsOr::Value(value),
        }
    }

    fn wire(at: &ShapeIn<Self, Recorded<A>>) -> Option<Self::Line> {
        Some(match at {
            ElementsOr::Elements(elements) => {
                ElementsOr::Elements(<Vec<El> as Records<A>>::wire(elements)?)
            }
            ElementsOr::Value(value) => ElementsOr::Value(value.clone()),
        })
    }
}

impl<S> Replays<S> for Named {
    fn resolved(
        at: Self::Line,
        _: &mut dyn FnMut(Hash) -> Option<Arc<[u8]>>,
    ) -> Option<Self::Line> {
        Some(at)
    }
}

api! {
    /// The read of an element's cache, which calls nothing in an
    /// application: apart from [`UiaApi`], so that a UI Automation
    /// handler's API has it and none of the others.
    pub trait UiaCacheApi, calls UiaCacheCall, kinds UiaCacheKind, in UiaCache, open, over UiaObjects {
        /// `GetCachedPropertyValueEx`.
        Cached => fn cached(element: El, property: P<UiaPropertyId>, ignore_default: P<bool>) -> Result<P<Raw>, P<CachedFailure>>, reads;
    }
}

api! {
    /// UI Automation's calls but the read of an element's cache, which is
    /// [`UiaCacheApi`]'s.
    pub trait UiaApi, calls UiaCall, kinds UiaKind, in Uia, gated, over UiaObjects {
        /// `CreateCacheRequest` with these properties cached and the
        /// element mode full.
        CacheRequest => fn cache_request(properties: P<Vec<UiaPropertyId>>) -> Result<Rq, P<i32>>, reads, counts nothing;
        /// `GetFocusedElementBuildCache`.
        Focused => fn focused(request: Rq) -> Result<El, P<i32>>, reads, counts UiaConnecting;
        /// `GetRootElementBuildCache`, the desktop's root, which UI
        /// Automation serves in this process.
        RootElement => fn root_element(request: Rq) -> Result<El, P<i32>>, reads, counts nothing;
        /// `RemoveAllEventHandlers`, once the registration thread has
        /// finished: what a failed removal left live goes with it.
        RemoveAllEventHandlers => fn remove_all_event_handlers() -> Result<P<()>, P<i32>>, reads, counts nothing;
        /// `ElementFromHandleBuildCache`.
        ElementFromHandle => fn element_from_handle(window: P<WindowHandle>, request: Rq) -> Result<El, P<i32>>, reads, counts UiaConnecting;
        /// `BuildUpdatedCache` through the request, the one refill of an
        /// element `verbatim-uia` makes, so that its cache holds exactly
        /// what the request asks.
        Refill => fn refill(element: El, request: Rq) -> Result<El, P<i32>>, reads, counts Uia;
        /// `GetCurrentPropertyValueEx`.
        Current => fn current(element: El, property: P<UiaPropertyId>, ignore_default: P<bool>) -> Result<P<Raw>, P<i32>>, reads, counts Uia;
        /// `GetCurrentPropertyValueEx` of a property whose value names
        /// elements, each element read from its array by `GetElement`.
        CurrentElements => fn current_elements(element: El, property: P<UiaPropertyId>) -> Result<Named, P<i32>>, reads, counts Uia;
        /// `GetCachedPropertyValueEx` of a property whose value names
        /// elements, its default ignored, each element read from its array by
        /// `GetElement`: a read of the cache that calls nothing in an
        /// application, but not [`UiaCacheApi`]'s, since the elements it hands
        /// out are released only on a thread that may block, and an event's
        /// handler may not.
        CachedElements => fn cached_elements(element: El, property: P<UiaPropertyId>) -> Result<Named, P<CachedFailure>>, reads, counts nothing;
        /// `GetRuntimeId`.
        RuntimeId => fn runtime_id(element: El) -> Result<P<Vec<i32>>, P<i32>>, reads, counts nothing;
        /// `CompareElements`.
        CompareElements => fn compare_elements(one: El, other: El) -> Result<P<bool>, P<i32>>, reads, counts Uia;
        /// `get_RawViewWalker`.
        RawViewWalker => fn raw_view_walker() -> Result<Wk, P<i32>>, reads, counts nothing;
        /// `get_ControlViewWalker`.
        ControlViewWalker => fn control_view_walker() -> Result<Wk, P<i32>>, reads, counts nothing;
        /// `get_RawViewCondition`.
        RawCondition => fn raw_condition() -> Result<Cd, P<i32>>, reads, counts nothing;
        /// `get_ControlViewCondition`.
        ControlCondition => fn control_condition() -> Result<Cd, P<i32>>, reads, counts nothing;
        /// `CreatePropertyCondition`.
        PropertyCondition => fn property_condition(property: P<UiaPropertyId>, value: P<ConditionValue>) -> Result<Cd, P<i32>>, reads, counts nothing;
        /// `CreateNotCondition`.
        NotCondition => fn not_condition(condition: Cd) -> Result<Cd, P<i32>>, reads, counts nothing;
        /// `CreateTreeWalker`.
        TreeWalker => fn tree_walker(condition: Cd) -> Result<Wk, P<i32>>, reads, counts nothing;
        /// A walker's step, building `request`'s cache.
        Walk => fn walk(walker: Wk, from: El, step: P<TreeStep>, request: Rq) -> Result<Option<El>, P<i32>>, reads, counts Uia;
        /// `BuildUpdatedCache` of the children alone and `GetCachedChildren`: the
        /// element's children in `view`, each building `request`'s cache, in one call.
        ElementChildren => fn element_children(element: El, view: Cd, request: Rq) -> Result<Vec<El>, P<i32>>, reads, counts Uia;
        /// `GetCurrentPatternAs` of the text pattern, none when the element
        /// has none.
        TextPattern => fn text_pattern(element: El) -> Result<Option<Pt>, P<i32>>, reads, counts Uia;
        /// `get_DocumentRange`.
        DocumentRange => fn document_range(pattern: Pt) -> Result<Rn, P<i32>>, reads, counts Uia;
        /// `get_SupportedTextSelection`, its number.
        SupportedSelection => fn supported_selection(pattern: Pt) -> Result<P<i32>, P<i32>>, reads, counts Uia;
        /// `GetSelection`, its ranges read from their array.
        Selection => fn selection(pattern: Pt) -> Result<Vec<Rn>, P<i32>>, reads, counts Uia;
        /// `GetVisibleRanges`, its ranges read from their array.
        VisibleRanges => fn visible_ranges(pattern: Pt) -> Result<Vec<Rn>, P<i32>>, reads, counts Uia;
        /// `RangeFromChild`, none when the provider names no range.
        RangeFromChild => fn range_from_child(pattern: Pt, child: El) -> Result<Option<Rn>, P<i32>>, reads, counts Uia;
        /// `GetChildren`, each child with no cache. `GetChildrenBuildCache` is
        /// never called: a child that has gone makes it throw a C++ exception
        /// through its caller, which ends the process, where this call fails.
        ChildrenInRange => fn children_in_range(range: Rn) -> Result<Vec<El>, P<i32>>, reads, counts Uia;
        /// `GetEnclosingElementBuildCache`, building `request`'s cache, none
        /// when the provider names no element.
        EnclosingElement => fn enclosing_element(range: Rn, request: Rq) -> Result<Option<El>, P<i32>>, reads, counts Uia;
        /// `GetText`, -1 for no limit.
        Text => fn text(range: Rn, most: P<i32>) -> Result<P<Utf16>, P<i32>>, reads, counts Uia;
        /// `CompareEndpoints`.
        CompareEndpoints => fn compare_endpoints(range: Rn, end: P<Endpoint>, other: Rn, other_end: P<Endpoint>) -> Result<P<i32>, P<i32>>, reads, counts Uia;
        /// `Clone`.
        CloneRange => fn clone_range(range: Rn) -> Result<Rn, P<i32>>, reads, counts Uia;
        /// `ExpandToEnclosingUnit`, which changes the range.
        ExpandToEnclosingUnit => fn expand_to_enclosing_unit(range: Rn, unit: P<TextUnit>) -> Result<P<()>, P<i32>>, reads, counts Uia;
        /// `Move`, which changes the range.
        Move => fn move_by(range: Rn, unit: P<TextUnit>, count: P<i32>) -> Result<P<i32>, P<i32>>, reads, counts Uia;
        /// `MoveEndpointByUnit`, which changes the range.
        MoveEndpointByUnit => fn move_endpoint_by_unit(range: Rn, end: P<Endpoint>, unit: P<TextUnit>, count: P<i32>) -> Result<P<i32>, P<i32>>, reads, counts Uia;
        /// `MoveEndpointByRange`, which changes the range.
        MoveEndpointByRange => fn move_endpoint_by_range(range: Rn, end: P<Endpoint>, other: Rn, other_end: P<Endpoint>) -> Result<P<()>, P<i32>>, reads, counts Uia;
        /// `GetAttributeValue`.
        AttributeValue => fn attribute_value(range: Rn, attribute: P<UiaAttributeId>) -> Result<P<Raw>, P<i32>>, reads, counts Uia;
        /// `GetAttributeValues`, one value for each attribute asked, in their
        /// order.
        AttributeValues => fn attribute_values(range: Rn, attributes: P<Vec<UiaAttributeId>>) -> Result<P<Vec<Raw>>, P<i32>>, reads, counts Uia;
        /// `Select`.
        Select => fn select(range: Rn) -> Result<P<()>, P<i32>>, acts, counts Uia;
        /// `SetFocus`.
        SetFocus => fn set_focus(element: El) -> Result<P<()>, P<i32>>, acts, counts Uia;
        /// `LCIDToLocaleName`, none when it gives no name.
        LocaleName => fn locale_name(locale: P<u32>) -> P<Option<Utf16>>, reads, counts nothing;
        /// The raw provider probe.
        ProviderProbe => fn provider_probe(window: P<WindowHandle>) -> P<Probe>, reads, counts WindowMessage;
        /// A remote program of `shapes`, one text's steps, run on
        /// `element`'s text with `ranges` imported: built from its steps,
        /// run, and each of its registers read.
        Run => fn run(element: El, ranges: Vec<Rn>, shapes: P<Shapes>) -> Result<Answered, P<ProgramFailure>>, acts if shapes.act, counts Uia;
        /// The remote program that reads `elements`, headers of a table: each
        /// with `properties` cached and its text pattern's whole text, none for
        /// one with no such pattern; or none for one that it could not read.
        Headers => fn headers(elements: Vec<El>, properties: P<Vec<UiaPropertyId>>) -> Result<Vec<Option<(El, P<Text>)>>, P<ProgramFailure>>, reads, counts Uia;
    }
}
