//! The calls a reader makes, at the level of UI Automation's, MSAA's and
//! Windows' own (`docs/design/rewrite/design.md`, "Reader reducers and
//! workers"). The step executor is generic over [`Platform`], so it runs on
//! Windows and over a recorded world alike.

use std::fmt::Debug;

use verbatim_model::peer::{RequestNumber, ThreadId, Time};
use verbatim_model::property::RuntimeId;
use verbatim_model::request::{FollowGroup, HeldIds, MsaaIds, ProviderAnswer};
use verbatim_model::{Pid, WindowHandle};

use crate::execute::Segment;
use verbatim_model::peer::Program;

/// Why a call has no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallError {
    /// What it was made on is no longer there.
    Gone,
    /// It failed.
    Failed,
    /// It was not made: its worker's job was abandoned, so it makes no
    /// further call into the application. Not a fact about the
    /// application, so no step takes it for one.
    Refused,
}

/// A call's answer.
pub type Call<T> = Result<T, CallError>;

/// How much of a range's text a read takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextLength {
    /// At most this many UTF-16 units.
    Most(UnitCount),
    /// All of it.
    Whole,
}

impl TextLength {
    /// At most `count` UTF-16 units.
    ///
    /// # Errors
    ///
    /// [`CallError::Failed`] for a count past the most a platform reads at
    /// once; nothing is read.
    pub fn most(count: usize) -> Call<Self> {
        let count = i32::try_from(count).ok().ok_or(CallError::Failed)?;
        Ok(Self::Most(UnitCount(count)))
    }
}

/// A count of UTF-16 units every platform reads at once: from 0 to
/// `i32::MAX`, the most UI Automation's `GetText` takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitCount(i32);

impl UnitCount {
    /// The count, as UI Automation takes it.
    #[must_use]
    pub const fn signed(self) -> i32 {
        self.0
    }

    /// The count.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0.unsigned_abs()
    }
}

/// A value as an interface gave it.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// None: an empty variant, or a property or attribute not supported.
    Absent,
    /// A Boolean.
    Bool(bool),
    /// A 32-bit integer.
    I4(i32),
    /// A double.
    R8(f64),
    /// A string.
    Text(String),
    /// An array of integers.
    I4s(Vec<i32>),
    /// An array of doubles.
    R8s(Vec<f64>),
    /// UI Automation's value of an attribute that varies over a range.
    Mixed,
}

/// Whether a read takes UI Automation's default for a property the element
/// does not support.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// It does.
    Plain,
    /// It answers [`Value::Absent`] instead.
    IgnoreDefault,
}

/// A condition on an element, which makes a tree walker's view.
#[derive(Clone, Debug, PartialEq)]
pub enum Condition {
    /// Every element: the raw view.
    Raw,
    /// The control view's.
    Control,
    /// Those whose property has this value.
    Property(i32, Value),
    /// Those this does not hold for.
    Not(Box<Self>),
}

/// A tree walker's step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Walk {
    /// To the nearest ancestor in the view.
    Parent,
    /// To the first child.
    FirstChild,
    /// To the last child.
    LastChild,
    /// To the next sibling.
    Next,
    /// To the previous sibling.
    Previous,
    /// To the element itself, or its nearest ancestor in the view.
    Normalize,
}

/// One end of a range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Its start.
    Start,
    /// Its end.
    Finish,
}

/// A unit of UI Automation's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RangeUnit {
    /// A character.
    Character,
    /// A word.
    Word,
    /// A line.
    Line,
    /// A paragraph.
    Paragraph,
    /// A page.
    Page,
    /// The whole text.
    Document,
}

/// What Windows says of a window, with no call into its application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowFacts {
    /// Its class.
    pub class: String,
    /// The process that serves it, a console window's being its console
    /// host; `None` when it cannot be read.
    pub process: Option<Pid>,
    /// The process Windows names as its owner, a console window's being
    /// its client (`verbatim_model::peer::NodeWindow::program`); `None`
    /// when it cannot be read.
    pub program: Option<Pid>,
    /// The thread that owns it.
    pub thread: ThreadId,
    /// Whether it is visible.
    pub visible: bool,
    /// Whether it is topmost.
    pub topmost: bool,
    /// Whether it is Verbatim's hidden frame.
    pub hidden_frame: bool,
}

/// Which ancestor of a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ancestor {
    /// Its parent (`GA_PARENT`).
    Parent,
    /// Its top-level window (`GA_ROOT`).
    Root,
    /// The top of its owner chain (`GA_ROOTOWNER`).
    RootOwner,
}

/// A thread's windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThreadWindows {
    /// The active one.
    pub active: Option<WindowHandle>,
    /// The one with the keyboard focus.
    pub focus: Option<WindowHandle>,
}

/// An MSAA object's fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// `accRole`.
    Role,
    /// `accState`.
    State,
    /// `accName`.
    Name,
    /// `accValue`.
    Value,
    /// `accDescription`.
    Description,
    /// `accKeyboardShortcut`.
    Shortcut,
    /// `accLocation`: left, top, width and height.
    Location,
}

/// An event registration.
#[derive(Debug)]
pub enum Source<'a, E> {
    /// The desktop's, of the listener.
    Desktop,
    /// An element's, of an outpost, with its nearest window, which its
    /// events are judged by.
    Element(&'a E, WindowHandle, FollowGroup),
}

/// The calls a reader makes. A worker owns one; every answer is read when
/// its call is made.
// TODO(port): Uniscribe's `ScriptBreak`, the window messages with buffers
// that an edit control's text needs, and the default action (the editable
// text and commands phases).
#[expect(
    clippy::missing_errors_doc,
    reason = "every call fails alike, as `CallError` says"
)]
pub trait Platform: Sized {
    /// A UI Automation element, with what is cached of it.
    type Element: Clone + Debug;
    /// A UI Automation text range, which no call changes.
    type Range: Clone + Debug;
    /// An MSAA object.
    type Object: Clone + Debug;

    /// The time now.
    fn now(&mut self) -> Time;

    /// Answers steps that a remote program may run as one.
    fn run_segment(&mut self, segment: Segment<'_, Self>) {
        segment.by_calls(self);
    }

    /// The focused element, with `cache` cached.
    fn focused(&mut self, cache: &[i32]) -> Call<Self::Element>;
    /// A window's element.
    fn window_element(&mut self, window: WindowHandle, cache: &[i32]) -> Call<Self::Element>;
    /// The element with `cache` cached now.
    fn refresh(&mut self, element: &Self::Element, cache: &[i32]) -> Call<Self::Element>;
    /// A property as it is cached.
    fn cached(&mut self, element: &Self::Element, property: i32, access: Access) -> Call<Value>;
    /// A property now.
    fn current(&mut self, element: &Self::Element, property: i32, access: Access) -> Call<Value>;
    /// The elements a property names.
    fn elements(&mut self, element: &Self::Element, property: i32) -> Call<Vec<Self::Element>>;
    /// An element's runtime id.
    fn runtime_id(&mut self, element: &Self::Element) -> Call<RuntimeId>;
    /// Whether two elements are the same one.
    fn same(&mut self, one: &Self::Element, other: &Self::Element) -> Call<bool>;
    /// A tree walker's step, `None` at an edge.
    fn walk(
        &mut self,
        from: &Self::Element,
        to: Walk,
        view: &Condition,
        cache: &[i32],
    ) -> Call<Option<Self::Element>>;

    /// The whole text.
    fn document(&mut self, element: &Self::Element) -> Call<Self::Range>;
    /// The selected ranges.
    fn selection(&mut self, element: &Self::Element) -> Call<Vec<Self::Range>>;
    /// The visible ranges.
    fn visible(&mut self, element: &Self::Element) -> Call<Vec<Self::Range>>;
    /// A range's text, cut to `length`.
    fn text(&mut self, range: &Self::Range, length: TextLength) -> Call<Vec<u16>>;
    /// How far `end` of a range is past `other_end` of another, negative
    /// when before it.
    fn compare(
        &mut self,
        range: &Self::Range,
        end: End,
        other: &Self::Range,
        other_end: End,
    ) -> Call<i64>;
    /// The unit a range starts in.
    fn expand(&mut self, range: &Self::Range, unit: RangeUnit) -> Call<Self::Range>;
    /// A range moved by units, with how many it went.
    fn move_by(
        &mut self,
        range: &Self::Range,
        unit: RangeUnit,
        count: i32,
    ) -> Call<(Self::Range, i32)>;
    /// A range with its later end moved by characters.
    fn extend(&mut self, range: &Self::Range, characters: i32) -> Call<Self::Range>;
    /// A range with `end` moved to another range's.
    fn set_end(
        &mut self,
        range: &Self::Range,
        end: End,
        other: &Self::Range,
        other_end: End,
    ) -> Call<Self::Range>;
    /// An attribute over a range.
    fn attribute(&mut self, range: &Self::Range, attribute: i32) -> Call<Value>;
    /// The language tag of a Windows locale id, `None` for none.
    fn locale(&mut self, id: i32) -> Option<String>;
    /// Selects a range.
    fn select(&mut self, range: &Self::Range) -> Call<()>;
    /// Gives an element the keyboard focus, UI Automation's `SetFocus`.
    fn set_focus(&mut self, element: &Self::Element) -> Call<()>;
    /// Gives an MSAA object the keyboard focus, `accSelect` with
    /// `SELFLAG_TAKEFOCUS`.
    fn take_focus(&mut self, object: &Self::Object) -> Call<()>;

    /// Registers for events under a follow's number.
    fn register(&mut self, number: RequestNumber, source: Source<'_, Self::Element>) -> Call<()>;
    /// Removes a registration.
    fn unregister(&mut self, number: RequestNumber);

    /// A window's facts, `None` for one that does not exist.
    fn window(&mut self, window: WindowHandle) -> Option<WindowFacts>;
    /// A process as a message names it, its key and name read together;
    /// `None` once it has ended. One Windows lets no one open, or whose read
    /// failed while it may run, is `Unopenable`, never ended.
    fn program(&mut self, process: Pid) -> Option<Program>;
    /// A window's ancestor.
    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Option<WindowHandle>;
    /// The desktop window.
    fn desktop(&mut self) -> Option<WindowHandle>;
    /// The foreground window.
    fn foreground(&mut self) -> Option<WindowHandle>;
    /// The windows of the foreground's thread.
    fn foreground_thread(&mut self) -> Option<ThreadWindows>;
    /// What a window answers a probe for a UI Automation provider.
    fn provider(&mut self, window: WindowHandle) -> Call<ProviderAnswer>;
    /// Whether Windows calls a window's application hung (`IsHungAppWindow`),
    /// so that only plain calls may read it.
    fn hung(&mut self, window: WindowHandle) -> bool;
    /// A message's answer, for one that names no memory.
    fn message(&mut self, window: WindowHandle, message: u32, w: u64, l: i64) -> Call<i64>;

    /// The MSAA object an event names.
    fn object(&mut self, ids: MsaaIds) -> Call<Self::Object>;
    /// The window an object is in.
    fn object_window(&mut self, object: &Self::Object) -> Call<WindowHandle>;
    /// The ids an object is held by.
    fn object_ids(&mut self, object: &Self::Object) -> HeldIds;
    /// An object's identity string, `None` for one with none.
    fn object_identity(&mut self, object: &Self::Object) -> Option<Vec<u8>>;
    /// The window, object and child ids its identity string gives, as
    /// NVDA's `getIAccIdentity` reads them; `None` for an object whose
    /// server gives none.
    fn object_address(&mut self, object: &Self::Object) -> Option<MsaaIds>;
    /// Whether two are one COM object.
    fn same_object(&mut self, one: &Self::Object, other: &Self::Object) -> bool;
    /// A field of an object.
    fn field(&mut self, object: &Self::Object, field: Field) -> Call<Value>;
    /// An object's parent.
    fn object_parent(&mut self, object: &Self::Object) -> Call<Option<Self::Object>>;
    /// An object's children.
    fn object_children(&mut self, object: &Self::Object) -> Call<Vec<Self::Object>>;
    /// An object's focused object, itself when it has the focus.
    fn object_focus(&mut self, object: &Self::Object) -> Call<Option<Self::Object>>;
    /// The same COM object as its child `child`, with the event ids it was
    /// made by but that child, as NVDA makes an object of another's
    /// `IAccessible` and a child id: no call.
    fn object_child(&mut self, object: &Self::Object, child: i32) -> Self::Object;
}

/// An element on its way from one of a reader's threads to the worker that
/// takes it into its arena. The root passes it on and cannot open it.
#[derive(Clone, Debug)]
pub struct Transit<E>(E);

impl<E> Transit<E> {
    /// Puts an element on its way.
    pub const fn of(element: E) -> Self {
        Self(element)
    }

    pub(crate) fn arrive(self) -> E {
        self.0
    }
}
