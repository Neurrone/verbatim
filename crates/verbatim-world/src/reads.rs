//! Every read a reader can make, each written once: its semantics in
//! [`View`], and its name, its method on [`Server`] and its call through
//! the C interface from the one list in `reads!`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::clock::{Deed, SimTime};
use crate::format::{
    Caret, Clipboard, Desktop, Element, ElementId, EventKind, Foreground, GuiThread, Header, Hwnd,
    Link, List, Msaa, MsaaProps, ObjectId, Process, Property, Signal, Span, Unit, Value, Window,
    WorldTime,
};
use crate::server::{Missed, Server};
use crate::text::{Endpoint, Moved, Range, Text};
use crate::world::{ReadTimes, When, World};

/// Why a read has no answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// Windows answered that it is not available.
    Gone,
    /// The world does not hold the answer.
    Miss(Why),
}

/// What made a miss.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// Nothing of it was recorded.
    NeverRecorded,
    /// It was recorded only later than this.
    NotYetRecorded,
    /// The element was read without this property.
    PropertyNotRecorded,
    /// The element was read without this pattern.
    PatternNotRecorded,
    /// The text was read without this attribute there.
    AttributeNotRecorded,
    /// The text was read without this unit's boundaries.
    UnitNotRecorded,
    /// The link was not read.
    LinkNotRecorded,
    /// The list was not read whole.
    ListIncomplete,
    /// The cache request did not ask for it.
    NotCached,
    /// More than one element answers for the window.
    Ambiguous,
    /// Something changed after what was recorded: it names a thing that went
    /// or moved, or the thing raised an event.
    Stale,
    /// The element's parent does not list it.
    NotInParent,
    /// The text changed before the end of a range made earlier, and what
    /// becomes of such a range is the provider's own.
    TextChanged,
    /// The two ranges are in different elements' texts.
    OtherText,
    /// Providers differ here, and the recording has no rule for it.
    ProviderDecides,
    /// The offsets cut a character outside the basic plane in two.
    SplitsCharacter,
    /// The recorded reader did no such thing in this step, or no more of it;
    /// the first thing it did that is still to do, if any.
    NotExpected(Option<Deed>),
    /// The reader acted after the recorded reaction's first event was due.
    TooLate,
    /// The step ended without the reader doing it.
    NotDone,
}

impl From<Why> for Refusal {
    fn from(why: Why) -> Self {
        Self::Miss(why)
    }
}

type Answer<T> = Result<T, Refusal>;

/// Which value of a property or attribute a read gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// The ordinary read's.
    Plain,
    /// A read's that ignores the default value.
    IgnoreDefault,
    /// A remote program's.
    Remote,
}

/// What a reader asked to have cached with an element.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CacheRequest {
    /// The properties' names.
    pub properties: BTreeSet<String>,
    /// The patterns' names.
    pub patterns: BTreeSet<String>,
}

/// An element a reader holds with its cache, which never changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cached {
    /// The element.
    pub element: ElementId,
    /// Where its values are from.
    pub from: CachedFrom,
    /// What it holds.
    pub request: CacheRequest,
}

/// Where a cache's values are from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CachedFrom {
    /// The event it came with: it holds only what arrived with that.
    Event(usize),
    /// The recorder's read of the element that answered when the reader
    /// built it.
    Read(ReadTimes),
}

/// A condition on an element.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Condition {
    /// Every element, as in the raw view.
    All,
    /// The control view's.
    Control,
    /// The content view's.
    Content,
    /// The property has this value on an ordinary read.
    Property {
        /// Its name.
        name: String,
        /// The value.
        value: Value,
    },
    /// Not this.
    Not(Box<Condition>),
    /// Each of these.
    And(Vec<Condition>),
    /// Any of these.
    Or(Vec<Condition>),
}

/// A tree walker's step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Walk {
    /// To the nearest ancestor in the view.
    Parent,
    /// To the first child in the view.
    FirstChild,
    /// To the last child in the view.
    LastChild,
    /// To the next sibling in the view.
    Next,
    /// To the previous sibling in the view.
    Previous,
    /// To the element itself, or its nearest ancestor in the view.
    Normalize,
}

/// Which ancestor of a window `GetAncestor` gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ancestor {
    /// `GA_PARENT`.
    Parent,
    /// `GA_ROOT`.
    Root,
    /// `GA_ROOTOWNER`.
    RootOwner,
}

/// A window message's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageAnswer {
    /// What it returned.
    pub answer: i64,
    /// What it wrote to the sender's buffer.
    pub buffer: Option<Vec<u8>>,
}

/// The properties and patterns a cache's values are from.
type Values<'a> = (&'a BTreeMap<String, Property>, &'a BTreeMap<String, bool>);

/// The world as one read sees it.
pub(crate) struct View<'a> {
    pub(crate) world: &'a World,
    pub(crate) now: SimTime,
    pub(crate) at: WorldTime,
    /// When the recorded reader did what this one has still to do.
    pub(crate) untaken: Option<WorldTime>,
    /// Whether `at` is held ([`World::held`]).
    pub(crate) held: bool,
}

impl View<'_> {
    fn when(&self) -> When {
        When {
            at: self.at,
            untaken: self.untaken,
            held: self.held,
        }
    }
}

macro_rules! reads {
    ($($(#[$doc:meta])* $name:ident($($arg:ident: $type:ty),*) -> $answer:ty;)*) => {
        /// A read, named as its method on [`Server`] is.
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        #[expect(non_camel_case_types, reason = "a read's name is its method's")]
        #[expect(missing_docs, reason = "a read's fields are its method's arguments")]
        pub enum Read {
            $($(#[$doc])* $name { $($arg: $type),* },)*
        }

        impl Read {
            /// Every read's name.
            pub const NAMES: &[&str] = &[$(stringify!($name)),*];
        }

        /// The reads. Each refuses when the thing is gone, or on a miss,
        /// which it logs.
        #[expect(clippy::missing_errors_doc, reason = "the block's own documentation")]
        impl Server {
            $($(#[$doc])*
            pub fn $name(&mut self, now: SimTime, $($arg: $type),*) -> Result<$answer, Refusal> {
                let answer = self.view(now).$name($(&$arg),*);
                if let Err(Refusal::Miss(why)) = &answer {
                    self.log(now, Missed::Read(Read::$name { $($arg),* }), why.clone());
                }
                answer
            })*

            /// Makes a read by its name, its answer in JSON.
            pub(crate) fn read(&mut self, now: SimTime, read: Read) -> serde_json::Result<Json> {
                match read {
                    $(Read::$name { $($arg),* } => {
                        serde_json::to_value(self.$name(now, $($arg),*))
                    })*
                }
            }
        }
    };
}

reads! {
    /// The recording machine's facts.
    header() -> Header;
    /// The desktop's element.
    root() -> ElementId;
    /// The focused element.
    focused() -> ElementId;
    /// A window's element.
    element_from_window(hwnd: Hwnd) -> ElementId;
    /// When a read of the element begun now ends. Its answers are the ones
    /// it has then, whichever way a caller counts the time.
    element_read_ends(element: ElementId) -> SimTime;
    /// An element's runtime id.
    runtime_id(element: ElementId) -> Vec<i32>;
    /// Whether two elements are the same one, by their runtime ids.
    same_element(one: ElementId, other: ElementId) -> bool;
    /// A property's current value.
    property(element: ElementId, name: String, access: Access) -> Value;
    /// Whether the element supports a pattern now.
    pattern(element: ElementId, name: String) -> bool;
    /// Builds an element's cache.
    build_cache(element: ElementId, request: CacheRequest) -> Cached;
    /// The sender of an event [`Server::next`] released, with its cache as
    /// it arrived.
    event_sender(event: usize, request: CacheRequest) -> Cached;
    /// A property's cached value.
    cached_property(cached: Cached, name: String, access: Access) -> Value;
    /// Whether the cache says the element supports a pattern.
    cached_pattern(cached: Cached, name: String) -> bool;
    /// A tree walker's step in the view its condition gives, `None` when
    /// there is nothing there.
    walk(element: ElementId, to: Walk, view: Condition) -> Option<ElementId>;

    /// The whole of an element's text.
    document_range(element: ElementId) -> Range;
    /// The selected ranges.
    selection(element: ElementId) -> Vec<Range>;
    /// What can be selected in an element's text.
    supported_text_selection(element: ElementId) -> i32;
    /// The visible ranges.
    visible_ranges(element: ElementId) -> Vec<Range>;
    /// The caret, `None` where the provider gives none.
    caret(element: ElementId) -> Option<Caret>;
    /// A range's text, cut to `most` UTF-16 units.
    text(range: Range, most: Option<u32>) -> String;
    /// How far `end` of one range is past `other_end` of another: negative
    /// when before it.
    compare_endpoints(range: Range, end: Endpoint, other: Range, other_end: Endpoint) -> i64;
    /// The unit a range starts in.
    expand(range: Range, unit: Unit) -> Range;
    /// A range moved by units.
    move_range(range: Range, unit: Unit, count: i32) -> Moved;
    /// A range with one end moved by units.
    move_endpoint(range: Range, end: Endpoint, unit: Unit, count: i32) -> Moved;
    /// A range with one end moved to another range's.
    set_endpoint(range: Range, end: Endpoint, other: Range, other_end: Endpoint) -> Range;
    /// An attribute's value over a range.
    attribute(range: Range, name: String) -> Value;
    /// The innermost element that holds a range.
    enclosing_element(range: Range) -> ElementId;
    /// The elements embedded in a range.
    range_children(range: Range) -> Vec<ElementId>;

    /// A window's facts.
    window(hwnd: Hwnd) -> Window;
    /// Whether a window exists.
    is_window(hwnd: Hwnd) -> bool;
    /// The desktop's window.
    desktop_window() -> Hwnd;
    /// The foreground window, `None` when there is none.
    foreground_window() -> Option<Hwnd>;
    /// A thread's GUI state, the foreground thread's for 0.
    gui_thread(tid: u32) -> GuiThread;
    /// `GetParent`: a child window's parent, or a pop-up's owner.
    window_parent(hwnd: Hwnd) -> Option<Hwnd>;
    /// `GetAncestor`.
    window_ancestor(hwnd: Hwnd, which: Ancestor) -> Option<Hwnd>;
    /// `IsChild`.
    is_child(parent: Hwnd, hwnd: Hwnd) -> bool;
    /// A window message's answer, a pointer passed as 0, and the structure
    /// it names in `sent`, with its own pointers 0.
    message(hwnd: Hwnd, msg: u32, wparam: u64, lparam: i64, sent: Option<Vec<u8>>) -> MessageAnswer;
    /// A process's facts.
    process(pid: u32) -> Process;
    /// The input desktop.
    input_desktop() -> Desktop;
    /// The clipboard.
    clipboard() -> Clipboard;

    /// An MSAA object's fields.
    object(object: ObjectId) -> MsaaProps;
    /// When a read of the object begun now ends, as
    /// [`Server::element_read_ends`].
    object_read_ends(object: ObjectId) -> SimTime;
    /// An MSAA object's parent.
    object_parent(object: ObjectId) -> Option<ObjectId>;
    /// An MSAA object's children.
    object_children(object: ObjectId) -> Vec<ObjectId>;
    /// An MSAA object's focused object, itself when it has the focus.
    object_focus(object: ObjectId) -> Option<ObjectId>;
}

/// The `WinEvent`s of the foreground, a focus and the input desktop.
const FOREGROUND: u32 = 0x3;
const FOCUSED: u32 = 0x8005;
const DESKTOP_SWITCH: u32 = 0x20;
/// The `WinEvent` of a text's selection, and the message that asks for it.
const SELECTED: u32 = 0x8014;
const EM_GETSEL: u32 = 176;
/// The `WinEvents` of a window destroyed or hidden.
pub(crate) const DESTROYED: u32 = 0x8001;
const HIDDEN: u32 = 0x8003;
const LOCATION_CHANGED: u32 = 0x800B;
const OBJID_CARET: i32 = -8;

fn by_window(kind: &EventKind, hwnd: Hwnd) -> bool {
    matches!(kind, EventKind::Win { object, .. } if object.hwnd == hwnd)
}

/// Whether an event says that this happened to a window, not to a thing in it.
pub(crate) fn happened(kind: &EventKind, hwnd: Hwnd, what: u32) -> bool {
    by_window(kind, hwnd)
        && matches!(kind, EventKind::Win { event, object, .. }
            if (*event, object.object) == (what, 0))
}

fn is_one_of(kind: &EventKind, events: &[u32]) -> bool {
    matches!(kind, EventKind::Win { event, .. } if events.contains(event))
}

/// Whether an event says that the caret Windows shows in a window moved.
pub(crate) fn caret_moved(kind: &EventKind, hwnd: Hwnd) -> bool {
    by_window(kind, hwnd)
        && matches!(kind, EventKind::Win { event, object, .. }
            if (*event, object.object) == (LOCATION_CHANGED, OBJID_CARET))
}

pub(crate) fn by_element(kind: &EventKind, id: &ElementId) -> bool {
    matches!(kind, EventKind::Uia { sender, .. } if sender == id)
}

pub(crate) fn is_called(kind: &EventKind, event: &str) -> bool {
    matches!(kind, EventKind::Uia { signal: Signal::Event(name), .. } if name == event)
}

/// Whether this event says the focus left `found`: a focus event of another
/// element. It is the one rule for every read that found where the focus is;
/// a focus event of `found` itself says what that read found.
fn focus_left(kind: &EventKind, found: &ElementId) -> bool {
    is_called(kind, "AutomationFocusChanged") && !by_element(kind, found)
}

/// Checks what a recorded fact names, which is stale once that has gone.
/// What was never read shows nothing.
fn still<T>(named: &Answer<T>) -> Answer<()> {
    match named {
        Err(Refusal::Gone) => Err(Why::Stale.into()),
        Ok(_) | Err(Refusal::Miss(_)) => Ok(()),
    }
}

/// The window an element is.
pub(crate) fn window_of(element: &Element) -> Option<Hwnd> {
    match element.props.get("NativeWindowHandle")?.plain {
        Value::I4(hwnd) => Some(Hwnd(hwnd.cast_unsigned().into())),
        Value::Empty
        | Value::Bool(_)
        | Value::R8(_)
        | Value::Text(_)
        | Value::I4s(_)
        | Value::R8s(_)
        | Value::Element(_)
        | Value::Elements(_)
        | Value::NotSupported
        | Value::Mixed
        | Value::Failed(_)
        | Value::Other(_) => None,
    }
}

const WS_VISIBLE: u32 = 0x1000_0000;
const WS_CHILD: u32 = 0x4000_0000;
const WS_POPUP: u32 = 0x8000_0000;

impl<T: Clone> Link<T> {
    fn read(&self) -> Answer<Option<T>> {
        match self {
            Self::Unrecorded => Err(Why::LinkNotRecorded.into()),
            Self::Gone => Err(Refusal::Gone),
            Self::None => Ok(None),
            Self::Is(to) => Ok(Some(to.clone())),
        }
    }
}

impl<T> List<T> {
    fn read(&self) -> Answer<&[T]> {
        if self.complete {
            Ok(&self.items)
        } else {
            Err(Why::ListIncomplete.into())
        }
    }
}

impl Property {
    fn read(&self, access: Access) -> Value {
        match access {
            Access::Plain => &self.plain,
            Access::IgnoreDefault => &self.ex,
            Access::Remote => self.remote.as_ref().unwrap_or(&self.plain),
        }
        .clone()
    }
}

/// UI Automation.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "`reads!` passes every argument alike"
)]
impl<'a> View<'a> {
    #[expect(
        clippy::unnecessary_wraps,
        reason = "`reads!` takes every answer alike"
    )]
    fn header(&self) -> Answer<Header> {
        Ok(self.world.header.clone())
    }

    fn element(&self, id: &ElementId) -> Answer<&'a Element> {
        let raised = |t, to, read: &Option<Element>| {
            let began = read.as_ref().and_then(|read| read.began);
            let props = read.as_ref().map(|read| &read.props);
            let read_true = |name| {
                let value = props.and_then(|props| props.get(name));
                value.is_some_and(|is| is.plain == Value::Bool(true))
            };
            let (selected, focused) = (
                read_true("SelectionItemIsSelected"),
                read_true("HasKeyboardFocus"),
            );
            self.raised_by(began.unwrap_or(t), to, |kind| {
                if !by_element(kind, id) {
                    return focused && focus_left(kind, id);
                }
                // That it was selected, or gained the focus it has kept since,
                // is no news of one that was read so.
                let known = (selected && is_called(kind, "SelectionItem_ElementSelected"))
                    || (focused && is_called(kind, "AutomationFocusChanged"));
                !known
            })
        };
        let elements = &self.world.elements;
        let element = elements.read(id, self.when(), raised)?;
        element.as_ref().ok_or(Refusal::Gone)
    }

    /// Whether an event from this source came after `t` and by now.
    fn raised(&self, t: WorldTime, source: impl FnMut(&EventKind) -> bool) -> bool {
        self.raised_by(t, self.at, source)
    }

    /// Whether an event from this source came after `t` and by `to`.
    fn raised_by(
        &self,
        t: WorldTime,
        to: WorldTime,
        mut source: impl FnMut(&EventKind) -> bool,
    ) -> bool {
        let events = &self.world.events;
        let (_, after) = events.split_at(events.partition_point(|event| event.t <= t));
        let mut since = after.iter().take_while(|event| event.t <= to);
        since.any(|event| source(&event.kind))
    }

    fn only(&self, matches: impl Fn(&Element) -> bool) -> Answer<ElementId> {
        let all = self.world.elements.all(self.when()).flatten();
        let mut found = all.filter(|element| matches(element));
        let first = found.next().ok_or(Why::NeverRecorded)?;
        if found.next().is_some() {
            return Err(Why::Ambiguous.into());
        }
        self.element(&first.id)?;
        Ok(first.id.clone())
    }

    /// The one whose window is the desktop's, since an element whose window
    /// closed has no parent either.
    fn root(&self) -> Answer<ElementId> {
        let parentless = |element: &Element| element.raw_parent == Link::None;
        match self.only(parentless) {
            Err(Refusal::Miss(Why::Ambiguous)) => {
                let desktop = self.desktop_window()?;
                self.only(|element| parentless(element) && window_of(element) == Some(desktop))
            }
            root => root,
        }
    }

    fn focused(&self) -> Answer<ElementId> {
        let raised =
            |t, to, found: &ElementId| self.raised_by(t, to, |kind| focus_left(kind, found));
        let focused = self.world.focus.read(self.when(), raised)?;
        still(&self.element(focused))?;
        Ok(focused.clone())
    }

    fn element_from_window(&self, hwnd: &Hwnd) -> Answer<ElementId> {
        match self.only(|element| element.of == Some(*hwnd)) {
            Err(Refusal::Miss(Why::NeverRecorded)) => {
                self.only(|element| window_of(element) == Some(*hwnd))
            }
            element => element,
        }
    }

    /// The recorder's own wait before a read is none of the reader's.
    fn read_ends(&self, began: Option<WorldTime>, t1: WorldTime) -> SimTime {
        let began = began.map_or(self.at, |began| began.max(self.at));
        SimTime(self.now.0.saturating_add(t1.0.saturating_sub(began.0)))
    }

    fn element_read_ends(&self, id: &ElementId) -> Answer<SimTime> {
        let read = self.element(id)?;
        Ok(self.read_ends(read.began, read.t1))
    }

    /// UI Automation answers it itself, so one that went still has it. It
    /// never changes, so any read of the element begun by now says it.
    fn runtime_id(&self, id: &ElementId) -> Answer<Vec<i32>> {
        let element = match self.world.elements.before(id, self.at) {
            Some(element) => element,
            None => self.element(id)?,
        };
        Ok(element.runtime_id.clone())
    }

    fn same_element(&self, one: &ElementId, other: &ElementId) -> Answer<bool> {
        Ok(self.runtime_id(one)? == self.runtime_id(other)?)
    }

    fn property(&self, id: &ElementId, name: &str, access: &Access) -> Answer<Value> {
        self.value(&self.element(id)?.props, name, *access)
    }

    /// A property among those one read found.
    fn value(
        &self,
        props: &BTreeMap<String, Property>,
        name: &str,
        access: Access,
    ) -> Answer<Value> {
        let default = || self.world.header.defaults.get(name);
        let property = props.get(name).or_else(default);
        Ok(property.ok_or(Why::PropertyNotRecorded)?.read(access))
    }

    fn pattern(&self, id: &ElementId, name: &str) -> Answer<bool> {
        let pattern = self.element(id)?.patterns.get(name);
        Ok(*pattern.ok_or(Why::PatternNotRecorded)?)
    }

    fn build_cache(&self, id: &ElementId, request: &CacheRequest) -> Answer<Cached> {
        let element = self.element(id)?;
        Ok(Cached {
            element: id.clone(),
            from: CachedFrom::Read(ReadTimes(element.t0, element.t1)),
            request: request.clone(),
        })
    }

    fn event_sender(&self, event: &usize, request: &CacheRequest) -> Answer<Cached> {
        let line = self.world.events.get(*event).ok_or(Why::NeverRecorded)?;
        let EventKind::Uia { sender, .. } = &line.kind else {
            return Err(Why::NeverRecorded.into());
        };
        Ok(Cached {
            element: sender.clone(),
            from: CachedFrom::Event(*event),
            request: request.clone(),
        })
    }

    fn cached_property(&self, cached: &Cached, name: &str, access: &Access) -> Answer<Value> {
        if !cached.request.properties.contains(name) {
            return Err(Why::NotCached.into());
        }
        self.value(self.values(cached)?.0, name, *access)
    }

    fn cached_pattern(&self, cached: &Cached, name: &str) -> Answer<bool> {
        if !cached.request.patterns.contains(name) {
            return Err(Why::NotCached.into());
        }
        let pattern = self.values(cached)?.1.get(name);
        Ok(*pattern.ok_or(Why::PatternNotRecorded)?)
    }

    /// What a cache's values are from, which nothing since changes.
    fn values(&self, cached: &Cached) -> Answer<Values<'a>> {
        match cached.from {
            CachedFrom::Read(times) => {
                let element = self.world.elements.kept(&cached.element, times)?;
                let element = element.as_ref().ok_or(Refusal::Gone)?;
                Ok((&element.props, &element.patterns))
            }
            CachedFrom::Event(event) => match self.world.events.get(event).map(|line| &line.kind) {
                Some(EventKind::Uia {
                    cached, patterns, ..
                }) => Ok((cached, patterns)),
                _ => Err(Why::NeverRecorded.into()),
            },
        }
    }

    fn matches(&self, id: &ElementId, view: &Condition) -> Answer<bool> {
        Ok(match view {
            Condition::All => true,
            Condition::Control => self.element(id)?.view.control,
            Condition::Content => {
                let view = self.element(id)?.view;
                view.control && view.content
            }
            Condition::Property { name, value } => {
                self.property(id, name, &Access::Plain)? == *value
            }
            Condition::Not(not) => !self.matches(id, not)?,
            Condition::And(all) => {
                for one in all {
                    if !self.matches(id, one)? {
                        return Ok(false);
                    }
                }
                true
            }
            Condition::Or(any) => {
                for one in any {
                    if self.matches(id, one)? {
                        return Ok(true);
                    }
                }
                false
            }
        })
    }

    fn parent(&self, id: &ElementId) -> Answer<Option<ElementId>> {
        let parent = self.element(id)?.raw_parent.read()?;
        if let Some(parent) = &parent {
            still(&self.element(parent))?;
        }
        Ok(parent)
    }

    /// An element's children, unless one was read after the list that the
    /// list lacks.
    fn children(&self, id: &ElementId) -> Answer<&'a [ElementId]> {
        let element = self.element(id)?;
        let children = element.raw_children.read()?;
        let mut read = self.world.elements.all(self.when()).flatten();
        let added = read.any(|child| {
            child.t0 > element.t1
                && matches!(&child.raw_parent, Link::Is(parent) if parent == id)
                && !children.contains(&child.id)
        });
        if added {
            return Err(Why::Stale.into());
        }
        Ok(children)
    }

    /// Checks that a child its parent lists is still there.
    fn listed(&self, child: &ElementId, parent: &ElementId) -> Answer<()> {
        let child = self.element(child);
        if let Ok(child) = &child
            && let Link::Is(other) = &child.raw_parent
            && other != parent
        {
            return Err(Why::Stale.into());
        }
        still(&child)
    }

    fn above(&self, id: &ElementId, view: &Condition) -> Answer<Option<ElementId>> {
        let mut next = self.parent(id)?;
        while let Some(parent) = &next {
            if self.matches(parent, view)? {
                break;
            }
            next = self.parent(parent)?;
        }
        Ok(next)
    }

    /// The first of `parent`'s children `elements`, or the last for `back`, that the view holds;
    /// an element outside the view stands for its children.
    fn first_of(
        &self,
        elements: &[ElementId],
        parent: &ElementId,
        view: &Condition,
        back: bool,
    ) -> Answer<Option<ElementId>> {
        let in_order: Box<dyn Iterator<Item = &ElementId>> = if back {
            Box::new(elements.iter().rev())
        } else {
            Box::new(elements.iter())
        };
        for id in in_order {
            self.listed(id, parent)?;
            if self.matches(id, view)? {
                return Ok(Some(id.clone()));
            }
            let found = self.first_child(id, view, back)?;
            if found.is_some() {
                return Ok(found);
            }
        }
        Ok(None)
    }

    fn first_child(
        &self,
        id: &ElementId,
        view: &Condition,
        back: bool,
    ) -> Answer<Option<ElementId>> {
        self.first_of(self.children(id)?, id, view, back)
    }

    fn beside(&self, id: &ElementId, view: &Condition, back: bool) -> Answer<Option<ElementId>> {
        let mut from = id.clone();
        while let Some(parent) = self.parent(&from)? {
            let siblings = self.children(&parent)?;
            let place = (0..siblings.len()).find_map(|at| match siblings.split_at(at) {
                (before, [sibling, after @ ..]) if *sibling == from => Some((before, after)),
                _ => None,
            });
            let (before, after) = place.ok_or(Why::NotInParent)?;
            let rest = if back { before } else { after };
            let found = self.first_of(rest, &parent, view, back)?;
            if found.is_some() || self.matches(&parent, view)? {
                return Ok(found);
            }
            // A parent outside the view leaves its children among its own
            // siblings.
            from = parent;
        }
        Ok(None)
    }

    fn walk(&self, id: &ElementId, to: &Walk, view: &Condition) -> Answer<Option<ElementId>> {
        match to {
            Walk::Parent => self.above(id, view),
            Walk::FirstChild => self.first_child(id, view, false),
            Walk::LastChild => self.first_child(id, view, true),
            Walk::Next => self.beside(id, view, false),
            Walk::Previous => self.beside(id, view, true),
            Walk::Normalize if self.matches(id, view)? => Ok(Some(id.clone())),
            // UI Automation's answer where no ancestor matches.
            Walk::Normalize => self.above(id, view)?.ok_or(Refusal::Gone).map(Some),
        }
    }
}

/// UI Automation's text.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    clippy::ref_option,
    reason = "`reads!` passes every argument alike"
)]
impl<'a> View<'a> {
    fn text_of(&self, id: &ElementId) -> Answer<&'a Text> {
        self.element(id)?;
        let raised = |t, to, _: &_| self.raised_by(t, to, |kind| by_element(kind, id));
        let texts = &self.world.texts;
        Ok(texts.read(id, self.when(), raised)?)
    }

    /// The text a held range is in now, with its place in it.
    fn held(&self, range: &Range) -> Answer<(&'a Text, Span)> {
        let text = self.text_of(&range.element)?;
        let old = self.world.texts.kept(&range.element, range.text)?;
        if !text.keeps(range.span, old) {
            return Err(Why::TextChanged.into());
        }
        Ok((text, range.span))
    }

    fn range(text: &Text, span: Span) -> Range {
        Range {
            element: text.line.element.clone(),
            text: ReadTimes(text.line.t0, text.line.t1),
            span,
        }
    }

    fn ranges(text: &Text, spans: &[Span]) -> Vec<Range> {
        spans.iter().map(|span| Self::range(text, *span)).collect()
    }

    fn document_range(&self, element: &ElementId) -> Answer<Range> {
        let text = self.text_of(element)?;
        Ok(Self::range(text, Span(0, text.length())))
    }

    fn selection(&self, element: &ElementId) -> Answer<Vec<Range>> {
        let text = self.text_of(element)?;
        Ok(Self::ranges(text, text.line.selection.read()?))
    }

    fn supported_text_selection(&self, element: &ElementId) -> Answer<i32> {
        Ok((self.text_of(element)?.line.selects).ok_or(Why::AttributeNotRecorded)?)
    }

    fn visible_ranges(&self, element: &ElementId) -> Answer<Vec<Range>> {
        let text = self.text_of(element)?;
        Ok(Self::ranges(text, text.line.visible.read()?))
    }

    fn caret(&self, element: &ElementId) -> Answer<Option<Caret>> {
        self.text_of(element)?.line.caret.read()
    }

    fn text(&self, range: &Range, most: &Option<u32>) -> Answer<String> {
        let (text, span) = self.held(range)?;
        Ok(text.text(span, *most)?)
    }

    /// A range's text and place, with one end of another range in it.
    fn both(&self, range: &Range, other: &Range, end: Endpoint) -> Answer<(&'a Text, Span, u32)> {
        let (text, span) = self.held(range)?;
        if range.element != other.element {
            return Err(Why::OtherText.into());
        }
        Ok((text, span, self.held(other)?.1.end_of(end)))
    }

    fn compare_endpoints(
        &self,
        range: &Range,
        end: &Endpoint,
        other: &Range,
        other_end: &Endpoint,
    ) -> Answer<i64> {
        let (_, span, to) = self.both(range, other, *other_end)?;
        Ok(i64::from(span.end_of(*end)).saturating_sub(i64::from(to)))
    }

    fn expand(&self, range: &Range, unit: &Unit) -> Answer<Range> {
        let (text, span) = self.held(range)?;
        Ok(Self::range(text, text.expand(span, *unit)?))
    }

    fn move_range(&self, range: &Range, unit: &Unit, count: &i32) -> Answer<Moved> {
        let (text, span) = self.held(range)?;
        let (span, moved) = text.move_by(span, *unit, *count)?;
        let range = Self::range(text, span);
        Ok(Moved { range, moved })
    }

    fn move_endpoint(
        &self,
        range: &Range,
        end: &Endpoint,
        unit: &Unit,
        count: &i32,
    ) -> Answer<Moved> {
        let (text, span) = self.held(range)?;
        let (span, moved) = text.move_end(span, *end, *unit, *count)?;
        let range = Self::range(text, span);
        Ok(Moved { range, moved })
    }

    fn set_endpoint(
        &self,
        range: &Range,
        end: &Endpoint,
        other: &Range,
        other_end: &Endpoint,
    ) -> Answer<Range> {
        let (text, span, to) = self.both(range, other, *other_end)?;
        Ok(Self::range(text, span.with(*end, to)))
    }

    fn attribute(&self, range: &Range, name: &str) -> Answer<Value> {
        let (text, span) = self.held(range)?;
        Ok(text.attribute(span, name)?)
    }

    fn enclosing_element(&self, range: &Range) -> Answer<ElementId> {
        let (text, span) = self.held(range)?;
        let embedded = text.embedded(span)?;
        let mut inner = embedded.iter().rev();
        let holds = inner.find(|(_, at)| at.0 <= span.0 && span.1 <= at.1);
        Ok(holds
            .map_or(&range.element, |(element, _)| *element)
            .clone())
    }

    fn range_children(&self, range: &Range) -> Answer<Vec<ElementId>> {
        let (text, span) = self.held(range)?;
        let enclosing = self.enclosing_element(range)?;
        let mut children = Vec::new();
        for (element, _) in text.embedded(span)? {
            if self.parent(element)?.as_ref() == Some(&enclosing) {
                children.push(element.clone());
            }
        }
        Ok(children)
    }
}

/// Windows, processes and MSAA.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    clippy::ref_option,
    reason = "`reads!` passes every argument alike"
)]
impl<'a> View<'a> {
    fn window_line(&self, hwnd: &Hwnd) -> Answer<&'a Window> {
        // Its children's events say nothing of it.
        let by_itself = |kind: &EventKind| {
            by_window(kind, *hwnd)
                && matches!(kind, EventKind::Win { object, .. } if object.object == 0)
        };
        let raised = |t, to, _: &_| self.raised_by(t, to, by_itself);
        let windows = &self.world.windows;
        let window = windows.read(hwnd, self.when(), raised)?;
        window.as_ref().ok_or(Refusal::Gone)
    }

    fn window(&self, hwnd: &Hwnd) -> Answer<Window> {
        let mut window = self.window_line(hwnd)?.clone();
        // One that hid can be destroyed before it is read again.
        let hid = |kind: &EventKind| happened(kind, *hwnd, HIDDEN);
        if self.raised(window.ended.unwrap_or(window.t), hid) {
            window.visible = false;
            window.style &= !WS_VISIBLE;
        }
        Ok(window)
    }

    fn is_window(&self, hwnd: &Hwnd) -> Answer<bool> {
        match self.window_line(hwnd) {
            Ok(_) => Ok(true),
            Err(Refusal::Gone) => Ok(false),
            Err(_) if hwnd.0 == 0 => Ok(false),
            Err(miss) => Err(miss),
        }
    }

    fn desktop_window(&self) -> Answer<Hwnd> {
        let mut all = self.world.windows.all(self.when()).flatten();
        let desktop = all.find(|window| window.parent.is_none());
        Ok(desktop.ok_or(Why::NeverRecorded)?.hwnd)
    }

    fn foreground(&self) -> Answer<&'a Foreground> {
        let raised =
            |t, to, _: &_| self.raised_by(t, to, |kind| is_one_of(kind, &[FOREGROUND, FOCUSED]));
        let foreground = &self.world.foreground;
        Ok(foreground.read(self.when(), raised)?)
    }

    fn foreground_window(&self) -> Answer<Option<Hwnd>> {
        self.existing(self.foreground()?.hwnd)
    }

    /// A window that a recorded fact names.
    fn existing(&self, hwnd: Option<Hwnd>) -> Answer<Option<Hwnd>> {
        if let Some(hwnd) = &hwnd {
            still(&self.window_line(hwnd))?;
        }
        Ok(hwnd)
    }

    fn gui_thread(&self, tid: &u32) -> Answer<GuiThread> {
        let foreground = self.foreground()?;
        if *tid == 0 || foreground.tid == Some(*tid) {
            self.existing(foreground.hwnd)?;
            return Ok(foreground.gui_thread);
        }
        let raised = |t, to, _: &_| self.raised_by(t, to, |kind| is_one_of(kind, &[FOCUSED]));
        let threads = &self.world.threads;
        Ok(threads.read(tid, self.when(), raised)?.gui_thread)
    }

    fn window_parent(&self, hwnd: &Hwnd) -> Answer<Option<Hwnd>> {
        let window = self.window_line(hwnd)?;
        self.existing(if window.style & WS_CHILD != 0 {
            window.parent
        } else if window.style & WS_POPUP != 0 {
            window.owner
        } else {
            None
        })
    }

    fn window_ancestor(&self, hwnd: &Hwnd, which: &Ancestor) -> Answer<Option<Hwnd>> {
        let mut at = *hwnd;
        let Some(mut parent) = self.existing(self.window_line(hwnd)?.parent)? else {
            return Ok(None);
        };
        match which {
            Ancestor::Parent => return Ok(Some(parent)),
            Ancestor::Root => {
                while let Some(above) = self.existing(self.window_line(&parent)?.parent)? {
                    (at, parent) = (parent, above);
                }
            }
            Ancestor::RootOwner => {
                while let Some(above) = self.window_parent(&at)? {
                    at = above;
                }
            }
        }
        Ok(Some(at))
    }

    fn is_child(&self, parent: &Hwnd, hwnd: &Hwnd) -> Answer<bool> {
        let mut window = self.window_line(hwnd)?;
        while window.style & WS_CHILD != 0
            && let Some(above) = &self.existing(window.parent)?
        {
            if above == parent {
                return Ok(true);
            }
            window = self.window_line(above)?;
        }
        Ok(false)
    }

    fn message(
        &self,
        hwnd: &Hwnd,
        msg: &u32,
        wparam: &u64,
        lparam: &i64,
        sent: &Option<Vec<u8>>,
    ) -> Answer<MessageAnswer> {
        let key = (*hwnd, *msg, *wparam, *lparam, sent.clone());
        let raised = |t, to, _: &_| self.raised_by(t, to, |kind| by_window(kind, *hwnd));
        let messages = &self.world.messages;
        let line = messages.read(&key, self.when(), raised)?;
        // An edit control can close before its moved selection is read again.
        let selected = |kind: &EventKind| by_window(kind, *hwnd) && is_one_of(kind, &[SELECTED]);
        if *msg == EM_GETSEL && self.raised(line.ended.unwrap_or(line.t), selected) {
            return Err(Why::Stale.into());
        }
        Ok(MessageAnswer {
            answer: line.answer,
            buffer: line.buffer.clone(),
        })
    }

    fn process(&self, pid: &u32) -> Answer<Process> {
        let processes = &self.world.processes;
        let process = processes.read(pid, self.when(), |_, _, _| false)?;
        Ok(process.clone())
    }

    fn input_desktop(&self) -> Answer<Desktop> {
        let raised =
            |t, to, _: &_| self.raised_by(t, to, |kind| is_one_of(kind, &[DESKTOP_SWITCH]));
        let desktop = &self.world.desktop;
        Ok(desktop.read(self.when(), raised)?.clone())
    }

    fn clipboard(&self) -> Answer<Clipboard> {
        let clipboard = self.world.clipboard.at(self.at)?;
        clipboard.text.read()?;
        Ok(clipboard.clone())
    }

    fn msaa(&self, id: &ObjectId) -> Answer<&'a Msaa> {
        let by_object = |kind: &EventKind| match kind {
            EventKind::Win { object, .. } => object == id,
            EventKind::Uia { .. } => false,
        };
        let raised = |t, to, read: &Option<Msaa>| {
            let began = read.as_ref().and_then(|read| read.began);
            self.raised_by(began.unwrap_or(t), to, by_object)
        };
        let objects = &self.world.objects;
        let object = objects.read(id, self.when(), raised)?;
        object.as_ref().ok_or(Refusal::Gone)
    }

    fn object(&self, object: &ObjectId) -> Answer<MsaaProps> {
        Ok(self.msaa(object)?.props.clone())
    }

    fn object_read_ends(&self, object: &ObjectId) -> Answer<SimTime> {
        let read = self.msaa(object)?;
        Ok(self.read_ends(read.began, read.t1))
    }

    fn object_parent(&self, object: &ObjectId) -> Answer<Option<ObjectId>> {
        self.existing_object(self.msaa(object)?.parent.read()?)
    }

    fn object_children(&self, object: &ObjectId) -> Answer<Vec<ObjectId>> {
        let children = self.msaa(object)?.children.read()?;
        for child in children {
            still(&self.msaa(child))?;
        }
        Ok(children.to_vec())
    }

    /// An object that a recorded fact names.
    fn existing_object(&self, object: Option<ObjectId>) -> Answer<Option<ObjectId>> {
        if let Some(object) = &object {
            still(&self.msaa(object))?;
        }
        Ok(object)
    }

    fn object_focus(&self, object: &ObjectId) -> Answer<Option<ObjectId>> {
        self.existing_object(self.msaa(object)?.focus.read()?)
    }
}
