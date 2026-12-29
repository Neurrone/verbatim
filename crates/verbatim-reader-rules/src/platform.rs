//! The calls a reader makes, at the level of UI Automation's, MSAA's and
//! Windows' own (ADR 0007, "The rewrite", "The processes"). The step executor is generic over [`Platform`], so it runs on
//! Windows and over a recorded world alike.

use std::fmt::Debug;

use verbatim_log::{self as log, Category};
use verbatim_model::ThreadId;
use verbatim_model::class::Class;
use verbatim_model::objects::ElementKey;
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::window::Facet;
use verbatim_protocol::peer::{AppFailure, NoAnswer};
use verbatim_windows_calls::api::Missed;

pub use verbatim_windows_calls::failure::{Abandoned, Call, CallError, GoneBy};

/// What a reader does with a call's error, which is never sent as it is.
pub trait CallErrorExt: Sized {
    /// The error as a message carries it.
    ///
    /// # Errors
    ///
    /// [`Abandoned`] for a refusal, which no message carries.
    fn sendable(self) -> Result<NoAnswer, Abandoned>;

    /// Logs a failure once, as handled, by the place that takes it, which
    /// `taken` names with what it did with it. Gone is a
    /// race and is not logged; a refusal is no fact
    /// about the application; a defect was logged where it was found.
    fn log_taken(self, taken: &'static str);

    /// The error as a message carries it, from a thread whose call gate
    /// never refuses: a callback thread, which has none, or an event's
    /// check, which runs on a worker no request holds, so never one
    /// abandoned. A refusal there is a defect, logged here on the defect
    /// target and sent as [`NoAnswer::Defect`]; a failure is logged as
    /// [`Self::log_taken`] logs it.
    #[must_use]
    fn into_message(self, taken: &'static str) -> NoAnswer;
}

impl CallErrorExt for CallError {
    fn sendable(self) -> Result<NoAnswer, Abandoned> {
        match self {
            Self::Gone(_) => Ok(NoAnswer::Gone),
            Self::Failed(why) => Ok(NoAnswer::Failed(why)),
            // Only a replay misses, and its judge fails it for the miss; no
            // message carries a miss, so its reader's answer departs.
            Self::Defect | Self::Missed(_) => Ok(NoAnswer::Defect),
            Self::Refused => Err(Abandoned),
        }
    }

    fn log_taken(self, taken: &'static str) {
        if let Self::Failed(why) = self {
            log::handled!(
                Category::Uia,
                ?why,
                taken,
                "a call into an application failed"
            );
        }
    }

    fn into_message(self, taken: &'static str) -> NoAnswer {
        self.log_taken(taken);
        self.sendable().unwrap_or_else(|Abandoned| {
            log::defect!(
                Category::Uia,
                taken,
                "a call on a thread whose gate never refuses was refused"
            );
            NoAnswer::Defect
        })
    }
}

/// A call's answer, or none where a rule takes a call with no answer as
/// none, its failure logged once here as `taken` ([`CallErrorExt::log_taken`]).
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
    ElementKey::of(verbatim_model::objects::RuntimeId(answered))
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
            log::defect!(
                Category::Uia,
                count,
                "a text count past the most read at once"
            );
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

/// What a read answers for a property that the element lacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// [`Value::Absent`].
    AbsentIfLacking,
    /// UI Automation's default, which nothing tells from an answer of the
    /// application.
    DefaultIfLacking,
}

/// A condition on an element, which makes a tree walker's view.
#[derive(Clone, Debug, PartialEq)]
pub enum Condition {
    /// Every element: the raw view.
    Raw,
    /// The control view's.
    Control,
    /// Those whose property has this value.
    Property(UiaPropertyId, ConditionValue),
    /// Those this does not hold for.
    Not(Box<Self>),
}

/// A window as read now: what Windows says of it, with no call into its
/// application. The one description of a window here, which a message's facts
/// of a window are made from.
#[derive(Clone, Debug)]
pub struct WindowNow {
    /// Its class.
    pub class: Class,
    /// The process that serves it, a console window's being its console
    /// host.
    pub process: ServingProcess,
    /// The process Windows names as its owner, a console window's being
    /// its client (`verbatim_protocol::peer::NodeWindow::program`).
    pub program: Pid,
    /// The thread that owns it.
    pub thread: ThreadId,
    /// Whether it is visible.
    pub visible: bool,
    /// Whether it is topmost.
    pub topmost: bool,
    /// Its style word (`GWL_STYLE`).
    pub style: Style,
    /// Its control id, 0 for a window with none.
    pub control_id: i32,
}

impl WindowNow {
    /// It as a tell names it, `handle` being its own.
    #[must_use]
    pub fn facet(self, handle: WindowHandle) -> Facet {
        Facet {
            handle,
            class: self.class,
            process: self.process,
            thread: self.thread,
            control_id: self.control_id,
        }
    }
}

/// A window's style word, as `GetWindowLongW(GWL_STYLE)` answers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style(pub u32);

impl Style {
    /// `WS_SYSMENU`.
    const SYSTEM_MENU: u32 = 0x0008_0000;
    /// `ES_MULTILINE`.
    const MULTILINE: u32 = 0x0004;
    /// `LVS_SINGLESEL`.
    const LIST_VIEW_SINGLE: u32 = 0x0004;
    /// `LBS_EXTENDEDSEL`.
    const LIST_BOX_EXTENDED: u32 = 0x0800;
    /// `BS_GROUPBOX`.
    const GROUP_BOX: u32 = 0x0007;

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

    /// Whether a list view of this style lets several items be selected.
    #[must_use]
    pub const fn list_view_takes_several(self) -> bool {
        self.0 & Self::LIST_VIEW_SINGLE == 0
    }

    /// Whether a list box of this style lets several items be selected.
    #[must_use]
    pub const fn list_box_takes_several(self) -> bool {
        self.0 & Self::LIST_BOX_EXTENDED != 0
    }

    /// Whether a button of this style may be a group box, as NVDA tests it:
    /// by a bit shared with `BS_GROUPBOX`, which check boxes, radio buttons
    /// and default buttons have too
    /// (`nvda/source/IAccessibleHandler/__init__.py` 1147).
    #[must_use]
    pub const fn may_be_group_box(self) -> bool {
        self.0 & Self::GROUP_BOX != 0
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
    /// Whether its style has `ES_MULTILINE`, which says something else of a
    /// window that is no edit field.
    pub multiline: bool,
}

impl PlainFacts {
    /// NVDA's read of a dead handle: no text, and a style of 0.
    pub const GONE: Self = Self {
        text: String::new(),
        visible: false,
        disabled: false,
        multiline: false,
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

/// A step from an MSAA object to another
/// ([`Platform::object_step`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// `accNavigate` in this direction from the object's child id.
    Navigate(NavDir),
    /// `AccessibleChildren`'s first child of the object.
    FirstOfChildren,
    /// `accChildCount`, then `AccessibleChildren`'s last child.
    LastOfChildren,
}

/// What a step from an MSAA object reached, as NVDA's
/// `IAccessibleHandler.accNavigate` and `accessibleChildren` give it: a
/// child id, or an object of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stepped<O> {
    /// Nothing, an answer that names no `IAccessible`, or a call that failed.
    Nothing,
    /// A child id, never 0: of the object stepped from, or of its parent when
    /// that object, at child 0, was asked for a sibling.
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
///
/// Each read's error is its miss ([`Self::Miss`]).
pub trait Windows {
    /// What a read the recording does not answer gives: nothing a live
    /// read can ([`std::convert::Infallible`]), and the replay's
    /// [`Missed`].
    type Miss: Into<Missed> + Debug;
    /// A window's facts, `None` for one that does not exist.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn window(&mut self, window: WindowHandle) -> Result<Option<WindowNow>, Self::Miss>;
    /// A window's ancestor.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn ancestor(
        &mut self,
        window: WindowHandle,
        which: Ancestor,
    ) -> Result<Option<WindowHandle>, Self::Miss>;
    /// The desktop window.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn desktop(&mut self) -> Result<Option<WindowHandle>, Self::Miss>;
    /// The foreground window.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn foreground(&mut self) -> Result<Option<WindowHandle>, Self::Miss>;
    /// The windows of the foreground's thread.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn foreground_thread(&mut self) -> Result<Option<ThreadWindows>, Self::Miss>;
    /// A window's plain facts.
    ///
    /// # Errors
    ///
    /// Its miss.
    fn plain(&mut self, window: WindowHandle) -> Result<PlainRead, Self::Miss>;
}

/// A read of Windows with no failure of its own: its answer, or the
/// replay's [`Missed`], which no live read gives, passed on to a variant
/// its caller's caller handles.
pub type Read<T> = Result<T, Missed>;

use verbatim_windows_calls::api::msaa::NavDir;
use verbatim_windows_calls::api::uia::{ConditionValue, UiaPropertyId};
pub use verbatim_windows_calls::api::{Ancestor, ThreadWindows};

mod composed;
mod reads;
mod seen;

pub use composed::{
    Apis, CallbackApis, ChildId, LineCount, LineStart, MsaaKind, MsaaObject, Platform, ReadsBy,
    ReplayMayBlock, Runs, Tally, cached,
};
pub(crate) use composed::{Caches, Classic, saved_object};
pub use reads::WindowReads;
pub(crate) use seen::Walked;
pub use seen::{RealClass, SeenWindow};

/// A proof that the thread may block, which opens an element of `E`: its
/// platform's [`Apis::MayBlock`].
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
/// its platform's [`CallbackApis::stray`], which reports it and releases the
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
    /// Puts an element of `P` on its way.
    pub const fn of<P: CallbackApis<Element = E>>(element: E) -> Self {
        Self {
            element: Some(element),
            stray: P::stray,
        }
    }

    /// An element on its way restored from a saved form, straying to the
    /// restore's `stray` ([`crate::saved`]).
    pub(crate) const fn restored(element: E, stray: fn(E)) -> Self {
        Self {
            element: Some(element),
            stray,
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
    use verbatim_protocol::peer::AppFailure;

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
