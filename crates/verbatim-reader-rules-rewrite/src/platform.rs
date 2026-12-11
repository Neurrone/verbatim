//! The calls a reader makes, at the level of UI Automation's, MSAA's and
//! Windows' own (`docs/design/rewrite/design.md`, "Reader reducers and
//! workers"). The step executor is generic over [`Platform`], so it runs on
//! Windows and over a recorded world alike.

use std::fmt::Debug;

use verbatim_model::peer::ElementKey;
use verbatim_model::peer::window::ServingProcess;
use verbatim_model::peer::{AppFailure, NoAnswer, ThreadId, Time};
use verbatim_model::peer::{HeldIds, MsaaIds, ProviderAnswer};
use verbatim_model::{DEFECT_TARGET, Pid, WindowHandle};

use crate::execute::Segment;
use verbatim_model::peer::Program;

/// Why a call has no answer, inside a reader: never sent as it is
/// ([`CallError::sendable`]).
#[derive(serde::Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallError {
    /// What it was made on is no longer there.
    Gone,
    /// It failed, so: decoded once where the call was made.
    Failed(AppFailure),
    /// It was not made: its worker was abandoned, so it makes no further
    /// call into the application. No fact about the application, so no
    /// step takes it for one, and no message carries it.
    Refused,
    /// The reader broke its own rule, logged on its defect target where it
    /// was found.
    Defect,
}

/// A call refused because its worker was abandoned: what
/// [`CallError::sendable`] gives instead of a message's error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Abandoned;

impl CallError {
    /// The error as a message carries it.
    ///
    /// # Errors
    ///
    /// [`Abandoned`] for a refusal, which no message carries.
    pub const fn sendable(self) -> Result<NoAnswer, Abandoned> {
        match self {
            Self::Gone => Ok(NoAnswer::Gone),
            Self::Failed(why) => Ok(NoAnswer::Failed(why)),
            Self::Defect => Ok(NoAnswer::Defect),
            Self::Refused => Err(Abandoned),
        }
    }

    /// Logs a failure once, at debug, by the place that takes it, which
    /// `taken` names with what it did with it (`books/dev/src/reference/crates/verbatim-reader-rules-rewrite.md`, "The platform"). Gone is a
    /// race and is not logged; a refusal is no fact
    /// about the application; a defect was logged where it was found.
    pub fn log_taken(self, taken: &'static str) {
        if let Self::Failed(why) = self {
            tracing::debug!(?why, taken, "a call into an application failed");
        }
    }

    /// The error as a message carries it, from a thread whose call gate
    /// never refuses: a callback thread, which has none, or an event's
    /// check, which runs on a worker no request holds, so never one
    /// abandoned. A refusal there is a defect, logged here on the defect
    /// target and sent as [`NoAnswer::Defect`]; a failure is logged as
    /// [`Self::log_taken`] logs it.
    #[must_use]
    pub fn into_message(self, taken: &'static str) -> NoAnswer {
        self.log_taken(taken);
        self.sendable().unwrap_or_else(|Abandoned| {
            tracing::error!(target: DEFECT_TARGET, taken,
                "a call on a thread whose gate never refuses was refused");
            NoAnswer::Defect
        })
    }
}

/// A call's answer.
pub type Call<T> = Result<T, CallError>;

/// A call's answer, or none where a rule takes a call with no answer as
/// none, its failure logged once here as `taken` ([`CallError::log_taken`]).
pub(crate) fn or_none<T>(call: Call<T>, taken: &'static str) -> Option<T> {
    call.map_err(|error| error.log_taken(taken)).ok()
}

/// The runtime id an application answered, parsed once where it is read:
/// an empty one is an answer no element gives, so unreadable.
///
/// # Errors
///
/// [`AppFailure::Unreadable`] for an empty id.
pub fn element_key(answered: Vec<i32>) -> Call<ElementKey> {
    ElementKey::of(verbatim_model::peer::RuntimeId(answered))
        .ok_or(CallError::Failed(AppFailure::Unreadable))
}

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
    /// [`CallError::Defect`] for a count past the most a platform reads at
    /// once, which no caller passes: each bounds its count by the most a
    /// chunk or range holds. Nothing is read.
    pub fn most(count: usize) -> Call<Self> {
        let Ok(count) = i32::try_from(count) else {
            tracing::error!(target: DEFECT_TARGET, count, "a text count past the most read at once");
            return Err(CallError::Defect);
        };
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
    /// The whole text, `None` for an element with no text pattern.
    Document,
}

/// What Windows says of a window, with no call into its application.
#[derive(Clone, Debug)]
pub struct WindowFacts {
    /// Its class's name, empty when Windows gives none.
    pub class: String,
    /// The process that serves it, a console window's being its console
    /// host.
    pub process: ServingProcess,
    /// The process Windows names as its owner, a console window's being
    /// its client (`verbatim_model::peer::NodeWindow::program`).
    pub program: Pid,
    /// The thread that owns it.
    pub thread: ThreadId,
    /// Whether it is visible.
    pub visible: bool,
    /// Whether it is topmost.
    pub topmost: bool,
    /// Its style word (`GWL_STYLE`).
    pub style: Style,
}

/// A window's style word, as `GetWindowLongW(GWL_STYLE)` answers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style(pub u32);

impl Style {
    /// `WS_SYSMENU`.
    const SYSTEM_MENU: u32 = 0x0008_0000;
    /// `ES_MULTILINE`.
    const MULTILINE: u32 = 0x0004;

    /// The style of a window's 64-bit style word, its low 32 bits.
    #[must_use]
    pub const fn of(word: isize) -> Self {
        let bytes = word.to_le_bytes();
        Self(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    /// Whether it has a system menu.
    #[must_use]
    pub const fn system_menu(self) -> bool {
        self.0 & Self::SYSTEM_MENU != 0
    }

    /// Whether an edit control of this style takes several lines.
    #[must_use]
    pub const fn multiline(self) -> bool {
        self.0 & Self::MULTILINE != 0
    }
}

/// A window as NVDA's plain `Window` reads it, with calls to Windows that
/// send it no message: its text by `InternalGetWindowText` and its style
/// (`winUser.py` 652 to 655; `NVDAObjects/window/__init__.py` 299 to 306).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlainFacts {
    /// Its text, empty when it has none.
    pub text: String,
    /// Whether its style is visible (`WS_VISIBLE`).
    pub visible: bool,
    /// Whether its style is disabled (`WS_DISABLED`).
    pub disabled: bool,
}

impl PlainFacts {
    /// NVDA's read of a dead handle: no text, and a style of 0.
    pub const GONE: Self = Self {
        text: String::new(),
        visible: false,
        disabled: false,
    };
}

/// A plain read of a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlainRead {
    /// The window, so.
    Found(PlainFacts),
    /// No window has the handle (`IsWindow`).
    Gone,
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

/// A step from an MSAA object to another
/// ([`Platform::object_step`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// `accNavigate` in this direction from the object's child id.
    Navigate(Direction),
    /// `AccessibleChildren`'s first child of the object.
    FirstOfChildren,
    /// `accChildCount`, then `AccessibleChildren`'s last child.
    LastOfChildren,
}

/// An `accNavigate` direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// `NAVDIR_NEXT`.
    Next,
    /// `NAVDIR_PREVIOUS`.
    Previous,
    /// `NAVDIR_FIRSTCHILD`.
    FirstChild,
    /// `NAVDIR_LASTCHILD`.
    LastChild,
}

impl Direction {
    /// Its `NAVDIR_` number.
    #[must_use]
    pub const fn navdir(self) -> i32 {
        match self {
            Self::Next => 5,
            Self::Previous => 6,
            Self::FirstChild => 7,
            Self::LastChild => 8,
        }
    }
}

/// What a step from an MSAA object reached, as NVDA's
/// `IAccessibleHandler.accNavigate` and `accessibleChildren` give it: the
/// same object at a child id, or an object of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stepped<O> {
    /// Nothing, or an answer that names no `IAccessible`.
    Nothing,
    /// The object stepped from, at this child id.
    Child(i32),
    /// An object of its own, at its own child 0.
    Object(O),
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

/// The reads of windows alone: calls to Windows on window handles, which
/// never wait on an application, so a process that may not block on one
/// can make them (Core's shell, for acceptance).
pub trait Windows {
    /// A window's facts, `None` for one that does not exist.
    fn window(&mut self, window: WindowHandle) -> Option<WindowFacts>;
    /// A window's ancestor.
    fn ancestor(&mut self, window: WindowHandle, which: Ancestor) -> Option<WindowHandle>;
    /// The desktop window.
    fn desktop(&mut self) -> Option<WindowHandle>;
    /// The foreground window.
    fn foreground(&mut self) -> Option<WindowHandle>;
    /// The windows of the foreground's thread.
    fn foreground_thread(&mut self) -> Option<ThreadWindows>;
    /// A window's plain facts.
    fn plain(&mut self, window: WindowHandle) -> PlainRead;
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
pub trait Platform: Windows + Sized {
    /// A UI Automation element, with what is cached of it.
    type Element: Clone + Debug;
    /// A UI Automation text range, which no call changes.
    type Range: Clone + Debug;
    /// An MSAA object.
    type Object: Clone + Debug;
    /// Proof that the thread may block, which opening an element takes
    /// ([`UnopenedElement::open`]): only a thread whose work may wait on an
    /// application has one, a worker's or the registration thread's.
    type MayBlock: Opens<Self::Element> + Clone + Debug;

    /// Takes an element dropped unopened rather than opened
    /// ([`UnopenedElement`]): a defect, which it reports, and it releases the
    /// element on a thread that may block, never the dropping one.
    fn stray(element: Self::Element);

    /// The time now.
    fn now(&mut self) -> Time;

    /// Answers steps that a remote program may run as one.
    ///
    /// # Errors
    ///
    /// [`Abandoned`] when a call was refused: the run stops.
    fn run_segment(&mut self, segment: Segment<'_, Self>) -> Result<(), Abandoned> {
        segment.by_calls(self)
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
    /// An element's runtime id; an empty one is an unreadable answer, since
    /// every element UI Automation serves has one.
    fn runtime_id(&mut self, element: &Self::Element) -> Call<ElementKey>;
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

    /// The whole text, `None` for an element with no text pattern.
    fn document(&mut self, element: &Self::Element) -> Call<Option<Self::Range>>;
    /// The selected ranges, `None` for an element with no text pattern.
    fn selection(&mut self, element: &Self::Element) -> Call<Option<Vec<Self::Range>>>;
    /// The visible ranges, `None` for an element with no text pattern.
    fn visible(&mut self, element: &Self::Element) -> Call<Option<Vec<Self::Range>>>;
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

    /// A process as a message names it, its key and name read together;
    /// `None` once it has ended. One Windows lets no one open, or whose read
    /// failed while it may run, is `Unopenable`, never ended.
    fn program(&mut self, process: Pid) -> Option<Program>;
    /// What a window answers a probe for a UI Automation provider.
    fn provider(&mut self, window: WindowHandle) -> Call<ProviderAnswer>;
    /// Whether Windows calls a window's application hung (`IsHungAppWindow`),
    /// so that only plain calls may read it.
    fn hung(&mut self, window: WindowHandle) -> bool;
    /// Whether this process can open the input desktop now
    /// (`OpenInputDesktop`), NVDA's test after a desktop switch
    /// (`processDesktopSwitchWinEvent`): it can on the user's desktop and
    /// cannot on the secure desktop.
    fn input_desktop_opens(&mut self) -> bool;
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
    /// `accChildCount`: how many children an object says it has, as its
    /// server answers it.
    fn object_child_count(&mut self, object: &Self::Object) -> Call<i32>;
    /// An object's focused object, itself when it has the focus.
    fn object_focus(&mut self, object: &Self::Object) -> Call<Option<Self::Object>>;
    /// What a step from an object reaches: `accNavigate` from its child id,
    /// or `AccessibleChildren`'s first or last child.
    fn object_step(&mut self, object: &Self::Object, step: Step) -> Call<Stepped<Self::Object>>;
    /// The same COM object as its child `child`, with the event ids it was
    /// made by but that child, as NVDA makes an object of another's
    /// `IAccessible` and a child id: no call.
    fn object_child(&mut self, object: &Self::Object, child: i32) -> Self::Object;
}

/// A proof that the thread may block, which opens an element of `E`: its
/// platform's [`Platform::MayBlock`].
pub trait Opens<E> {}

/// An element on its way from one of a reader's threads to the thread that
/// makes its calls: the worker that takes it into its arena, or the
/// registration thread that registers on it or releases it. A root is
/// generic over its elements, so it passes one on and makes no call on it.
///
/// Its ways out are [`UnopenedElement::open`], on the thread that makes its calls,
/// and the registration thread's release, which opens it there. A drop
/// anywhere else would release the element on the dropping thread, which
/// may be one that must not block: it is a defect, which the drop hands to
/// its platform's [`Platform::stray`], which reports it and releases the
/// element on a thread that may block.
#[derive(serde::Serialize)]
pub struct UnopenedElement<E> {
    /// The element, until it is opened or strays: only [`UnopenedElement::open`]
    /// and the drop take it, and each ends the wrapper.
    element: Option<E>,
    /// Where it goes when dropped on its way: its platform's.
    #[serde(skip)]
    stray: fn(E),
}

impl<E> UnopenedElement<E> {
    /// Puts an element of platform `P` on its way.
    pub const fn of<P: Platform<Element = E>>(element: E) -> Self {
        Self {
            element: Some(element),
            stray: P::stray,
        }
    }

    /// An element on its way that strays to `stray`, for a test whose
    /// elements are no platform's.
    #[cfg(any(test, feature = "rig"))]
    pub const fn straying(element: E, stray: fn(E)) -> Self {
        Self {
            element: Some(element),
            stray,
        }
    }

    /// The element, on the thread that makes its calls, which may block,
    /// since the element's last release can wait on its application.
    ///
    /// # Panics
    ///
    /// Never: the element is taken only here and at the drop, each of which
    /// ends the wrapper.
    #[expect(
        clippy::expect_used,
        reason = "only this and the drop take the element, and each ends the wrapper"
    )]
    pub fn open(mut self, _: &impl Opens<E>) -> E {
        self.element.take().expect("an unopened element")
    }
}

impl<E> Drop for UnopenedElement<E> {
    fn drop(&mut self) {
        if let Some(element) = self.element.take() {
            (self.stray)(element);
        }
    }
}

impl<E: Clone> Clone for UnopenedElement<E> {
    fn clone(&self) -> Self {
        Self {
            element: self.element.clone(),
            stray: self.stray,
        }
    }
}

impl<E: Debug> Debug for UnopenedElement<E> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut tuple = formatter.debug_tuple("UnopenedElement");
        if let Some(element) = &self.element {
            tuple.field(element);
        }
        tuple.finish()
    }
}

#[cfg(test)]
mod unopened_tests {
    use std::cell::RefCell;

    use super::{Opens, UnopenedElement};

    /// A test thread's proof that it may block.
    struct MayBlock;

    impl Opens<String> for MayBlock {}

    thread_local! {
        static STRAYED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn stray(element: String) {
        STRAYED.with_borrow_mut(|strayed| strayed.push(element));
    }

    /// An element opened does not stray; one dropped on its way, or a copy
    /// dropped beside the one opened, strays to its platform's way.
    #[test]
    fn only_an_unopened_element_dropped_on_its_way_strays() {
        let opened = UnopenedElement::straying("opened".to_owned(), stray).open(&MayBlock);
        assert_eq!(opened, "opened");
        let copied = UnopenedElement::straying("copied".to_owned(), stray);
        assert_eq!(copied.clone().open(&MayBlock), "copied");
        drop(copied);
        drop(UnopenedElement::straying("dropped".to_owned(), stray));
        let strayed = STRAYED.with_borrow_mut(std::mem::take);
        assert_eq!(strayed, ["copied", "dropped"]);
    }
}

#[cfg(test)]
mod element_key_tests {
    use verbatim_model::peer::AppFailure;

    use super::{CallError, element_key};

    /// UI Automation gives every element it serves a runtime id, so an
    /// empty one is an unreadable answer, never an element's identity.
    #[test]
    fn an_empty_runtime_id_is_an_unreadable_answer() {
        assert_eq!(
            element_key(Vec::new()),
            Err(CallError::Failed(AppFailure::Unreadable))
        );
        let key = element_key(vec![42, 1]).unwrap();
        assert_eq!(key.runtime_id().0, [42, 1]);
    }
}
