//! What an event's handlers are given: the control it is about, [`On`], and
//! its kind with the data its handlers need, [`What`], which only Core makes
//! (`docs/design/rewrite/design.md`, "What an event carries"). A change is
//! diffed against what was last said of the control as its event starts.

use std::future::Future;
use std::pin::Pin;

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::batch::Subject;
use verbatim_model::peer::step::Read;
use verbatim_model::peer::{IdRef, Node, Unanswered};
use verbatim_model::property::{Property, PropertyAnswer, PropertyId, PropertyValues, props};
use verbatim_model::tell::Payload;
use verbatim_model::{NotificationKind, NotificationProcessing, StateSet};

use super::cx::Cx;
use super::driver::Decision;
use super::event::{Event, EventObject};
use super::failure::GaveUp;
use super::focus::{AncestorNode, FocusHandle, LineAt};
use crate::features::announcement::{self, Heard, Presented, Reported};
use crate::features::{FocusRead, FocusReadFields};

/// The control an event is about. Only Core makes a [`FocusHandle`] or an
/// [`AncestorNode`].
#[derive(Debug)]
pub enum On {
    /// The committed focus.
    Focus(FocusHandle),
    /// An ancestor of the committed focus.
    Ancestor(AncestorNode),
    /// The object an event of the desktop names.
    Element(EventObject),
    /// A node a reader keeps.
    Node(IdRef<Node>),
}

impl On {
    /// The focus line's entry it names, of the commit that made it.
    pub(crate) const fn line_entry(&self) -> Option<LineAt> {
        match self {
            Self::Focus(focus) => Some(focus.at()),
            Self::Ancestor(ancestor) => Some(ancestor.at()),
            Self::Element(_) | Self::Node(_) => None,
        }
    }
}

/// An event's kind, with what its handlers need. Each variant has its list
/// (`features/events.rs`).
#[derive(Debug)]
pub enum What {
    /// The focus moved to the control: `gainFocus`.
    GainFocus(Gained),
    /// The focus entered the control, an ancestor: `focusEntered`.
    FocusEntered(Entered),
    /// Its states changed: `stateChange`.
    StateChange(StateChange),
    /// Its name changed: `nameChange`.
    NameChange(NameChange),
    /// Its value changed: `valueChange`.
    ValueChange(ValueChange),
    /// Its description changed: `descriptionChange`.
    DescriptionChange(DescriptionChange),
    /// An alert: `alert`.
    Alert(Alert),
    /// It was selected: `selection`.
    Selection(Selection),
    /// It was added to a selection: `selectionAdd`.
    SelectionAdd(SelectionAdd),
    /// It was removed from a selection: `selectionRemove`.
    SelectionRemove(SelectionRemove),
    /// The selection within it changed: `selectionWithIn`.
    SelectionWithin(SelectionWithin),
    /// It was shown: `show`.
    Show(Show),
    /// It was hidden: `hide`.
    Hide(Hide),
    /// Its caret moved: `caret`.
    Caret(Caret),
    /// Its text changed: `textChange`.
    TextChange(TextChange),
    /// A UI Automation element was selected: `UIA_elementSelected`.
    ElementSelected(ElementSelected),
    /// A UI Automation window opened: `UIA_window_windowOpen`.
    WindowOpened(WindowOpened),
    /// A UI Automation notification: `UIA_notification`.
    Notification(Notification),
}

/// A kind's data: what each handler of its list is lent.
pub trait Carried: Sized + 'static {
    /// The kind's name in the log, NVDA's name for the event.
    const KIND: &'static str;

    /// Its [`Presented`], for a kind whose values come from it, which a hook's
    /// rewrite changes.
    fn presented_mut(&mut self) -> Option<&mut Presented> {
        None
    }

    /// Diffs its values again against `reported`, after a rewrite.
    fn diff(&mut self, _reported: Option<&Reported>) {}
}

/// A kind a handler may run with `Cx::run_control_handlers` or
/// `Cx::run_event`, whose data Core makes as it runs it.
pub trait Runnable: Carried + Into<What> {
    /// Makes the data: one read of the control for a kind with values, none
    /// for one that carries nothing.
    #[doc(hidden)]
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self>;
}

/// The making of a run event's data.
pub type Made<'a, E> = Pin<Box<dyn Future<Output = Result<E, GaveUp>> + 'a>>;

/// The focus committed, as its handlers are lent it.
#[derive(Debug)]
pub struct Gained {
    presented: Presented,
}

/// An ancestor the focus entered, as its handlers are lent it.
#[derive(Debug)]
pub struct Entered {
    presented: Presented,
}

/// A change of states.
#[derive(Debug)]
pub struct StateChange {
    presented: Presented,
    gained: StateSet,
    lost: StateSet,
}

/// A change of name.
#[derive(Debug)]
pub struct NameChange {
    presented: Presented,
    heard: Heard,
}

/// A change of value.
#[derive(Debug)]
pub struct ValueChange {
    presented: Presented,
    heard: Heard,
}

/// A change of description.
#[derive(Debug)]
pub struct DescriptionChange {
    presented: Presented,
    heard: Heard,
}

/// A UI Automation notification, as told.
#[derive(Debug)]
pub struct Notification {
    text: String,
    kind: NotificationKind,
    processing: NotificationProcessing,
    activity: String,
}

impl Notification {
    /// Its text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Its kind.
    #[must_use]
    pub const fn kind(&self) -> NotificationKind {
        self.kind
    }

    /// How it asks to be processed.
    #[must_use]
    pub const fn processing(&self) -> NotificationProcessing {
        self.processing
    }

    /// Its activity id.
    #[must_use]
    pub fn activity(&self) -> &str {
        &self.activity
    }
}

/// Made only by Core: the field that keeps a kind that carries nothing from
/// being made elsewhere.
#[derive(Debug)]
pub struct MadeByCore(());

/// An alert, which carries nothing.
#[derive(Debug)]
pub struct Alert(MadeByCore);
/// A selection, which carries nothing.
#[derive(Debug)]
pub struct Selection(MadeByCore);
/// An addition to a selection, which carries nothing.
#[derive(Debug)]
pub struct SelectionAdd(MadeByCore);
/// A removal from a selection, which carries nothing.
#[derive(Debug)]
pub struct SelectionRemove(MadeByCore);
/// A change of the selection within a control, which carries nothing.
#[derive(Debug)]
pub struct SelectionWithin(MadeByCore);
/// A control shown, which carries nothing.
#[derive(Debug)]
pub struct Show(MadeByCore);
/// A control hidden, which carries nothing.
#[derive(Debug)]
pub struct Hide(MadeByCore);
/// A caret moved, which carries nothing.
#[derive(Debug)]
pub struct Caret(MadeByCore);
/// A change of text, which carries nothing.
#[derive(Debug)]
pub struct TextChange(MadeByCore);
/// A UI Automation element selected, which carries nothing.
#[derive(Debug)]
pub struct ElementSelected(MadeByCore);
/// A UI Automation window opened, which carries nothing.
#[derive(Debug)]
pub struct WindowOpened(MadeByCore);

impl Gained {
    pub(crate) const fn new(presented: Presented) -> Self {
        Self { presented }
    }

    /// What the focus is presented as.
    #[must_use]
    pub const fn presented(&self) -> &Presented {
        &self.presented
    }
}

impl Entered {
    pub(crate) const fn new(presented: Presented) -> Self {
        Self { presented }
    }

    /// What the ancestor is presented as.
    #[must_use]
    pub const fn presented(&self) -> &Presented {
        &self.presented
    }
}

impl StateChange {
    fn of(presented: Presented, reported: Option<&Reported>) -> Self {
        let (gained, lost) = announcement::states_changed(reported, presented.states());
        Self {
            presented,
            gained,
            lost,
        }
    }

    /// The control's states now.
    #[must_use]
    pub const fn now(&self) -> StateSet {
        self.presented.states()
    }

    /// The states it has that were not said, as of the event's start.
    #[must_use]
    pub const fn gained(&self) -> StateSet {
        self.gained
    }

    /// The states said that it no longer has, as of the event's start.
    #[must_use]
    pub const fn lost(&self) -> StateSet {
        self.lost
    }

    /// What the control is presented as.
    #[must_use]
    pub const fn presented(&self) -> &Presented {
        &self.presented
    }
}

impl NameChange {
    fn of(presented: Presented, reported: Option<&Reported>) -> Self {
        let heard = announcement::name_heard(reported, &presented);
        Self { presented, heard }
    }

    /// The name now.
    #[must_use]
    pub fn now(&self) -> Option<&str> {
        self.presented.name()
    }

    /// Whether it was already said.
    #[must_use]
    pub const fn heard(&self) -> Heard {
        self.heard
    }

    /// What the control is presented as.
    #[must_use]
    pub const fn presented(&self) -> &Presented {
        &self.presented
    }
}

impl ValueChange {
    fn of(presented: Presented, reported: Option<&Reported>) -> Self {
        let heard = announcement::value_heard(reported, &presented);
        Self { presented, heard }
    }

    /// The value now.
    #[must_use]
    pub fn now(&self) -> Option<&str> {
        self.presented.value()
    }

    /// Whether it was already said.
    #[must_use]
    pub const fn heard(&self) -> Heard {
        self.heard
    }

    /// The control's states, which the progress bar tests.
    #[must_use]
    pub const fn states(&self) -> StateSet {
        self.presented.states()
    }

    /// What the control is presented as.
    #[must_use]
    pub const fn presented(&self) -> &Presented {
        &self.presented
    }
}

impl DescriptionChange {
    fn of(presented: Presented, reported: Option<&Reported>) -> Self {
        let heard = announcement::description_heard(reported, &presented);
        Self { presented, heard }
    }

    /// The description now.
    #[must_use]
    pub fn now(&self) -> Option<&str> {
        self.presented.description()
    }

    /// Whether it was already said.
    #[must_use]
    pub const fn heard(&self) -> Heard {
        self.heard
    }

    /// What the control is presented as.
    #[must_use]
    pub const fn presented(&self) -> &Presented {
        &self.presented
    }
}

impl Carried for Gained {
    const KIND: &'static str = "gainFocus";

    fn presented_mut(&mut self) -> Option<&mut Presented> {
        Some(&mut self.presented)
    }
}

impl Carried for Entered {
    const KIND: &'static str = "focusEntered";

    fn presented_mut(&mut self) -> Option<&mut Presented> {
        Some(&mut self.presented)
    }
}

impl Carried for StateChange {
    const KIND: &'static str = "stateChange";

    fn presented_mut(&mut self) -> Option<&mut Presented> {
        Some(&mut self.presented)
    }

    fn diff(&mut self, reported: Option<&Reported>) {
        (self.gained, self.lost) = announcement::states_changed(reported, self.presented.states());
    }
}

impl Carried for NameChange {
    const KIND: &'static str = "nameChange";

    fn presented_mut(&mut self) -> Option<&mut Presented> {
        Some(&mut self.presented)
    }

    fn diff(&mut self, reported: Option<&Reported>) {
        self.heard = announcement::name_heard(reported, &self.presented);
    }
}

impl Carried for ValueChange {
    const KIND: &'static str = "valueChange";

    fn presented_mut(&mut self) -> Option<&mut Presented> {
        Some(&mut self.presented)
    }

    fn diff(&mut self, reported: Option<&Reported>) {
        self.heard = announcement::value_heard(reported, &self.presented);
    }
}

impl Carried for DescriptionChange {
    const KIND: &'static str = "descriptionChange";

    fn presented_mut(&mut self) -> Option<&mut Presented> {
        Some(&mut self.presented)
    }

    fn diff(&mut self, reported: Option<&Reported>) {
        self.heard = announcement::description_heard(reported, &self.presented);
    }
}

impl Carried for Notification {
    const KIND: &'static str = "UIA_notification";
}

impl Carried for Alert {
    const KIND: &'static str = "alert";
}
impl Carried for Selection {
    const KIND: &'static str = "selection";
}
impl Carried for SelectionAdd {
    const KIND: &'static str = "selectionAdd";
}
impl Carried for SelectionRemove {
    const KIND: &'static str = "selectionRemove";
}
impl Carried for SelectionWithin {
    const KIND: &'static str = "selectionWithIn";
}
impl Carried for Show {
    const KIND: &'static str = "show";
}
impl Carried for Hide {
    const KIND: &'static str = "hide";
}
impl Carried for Caret {
    const KIND: &'static str = "caret";
}
impl Carried for TextChange {
    const KIND: &'static str = "textChange";
}
impl Carried for ElementSelected {
    const KIND: &'static str = "UIA_elementSelected";
}
impl Carried for WindowOpened {
    const KIND: &'static str = "UIA_window_windowOpen";
}

impl From<Gained> for What {
    fn from(data: Gained) -> Self {
        Self::GainFocus(data)
    }
}
impl From<Entered> for What {
    fn from(data: Entered) -> Self {
        Self::FocusEntered(data)
    }
}
impl From<StateChange> for What {
    fn from(data: StateChange) -> Self {
        Self::StateChange(data)
    }
}
impl From<NameChange> for What {
    fn from(data: NameChange) -> Self {
        Self::NameChange(data)
    }
}
impl From<ValueChange> for What {
    fn from(data: ValueChange) -> Self {
        Self::ValueChange(data)
    }
}
impl From<DescriptionChange> for What {
    fn from(data: DescriptionChange) -> Self {
        Self::DescriptionChange(data)
    }
}
impl From<Alert> for What {
    fn from(data: Alert) -> Self {
        Self::Alert(data)
    }
}
impl From<Selection> for What {
    fn from(data: Selection) -> Self {
        Self::Selection(data)
    }
}
impl From<SelectionAdd> for What {
    fn from(data: SelectionAdd) -> Self {
        Self::SelectionAdd(data)
    }
}
impl From<SelectionRemove> for What {
    fn from(data: SelectionRemove) -> Self {
        Self::SelectionRemove(data)
    }
}
impl From<SelectionWithin> for What {
    fn from(data: SelectionWithin) -> Self {
        Self::SelectionWithin(data)
    }
}
impl From<Show> for What {
    fn from(data: Show) -> Self {
        Self::Show(data)
    }
}
impl From<Hide> for What {
    fn from(data: Hide) -> Self {
        Self::Hide(data)
    }
}
impl From<Caret> for What {
    fn from(data: Caret) -> Self {
        Self::Caret(data)
    }
}
impl From<TextChange> for What {
    fn from(data: TextChange) -> Self {
        Self::TextChange(data)
    }
}
impl From<ElementSelected> for What {
    fn from(data: ElementSelected) -> Self {
        Self::ElementSelected(data)
    }
}
impl From<WindowOpened> for What {
    fn from(data: WindowOpened) -> Self {
        Self::WindowOpened(data)
    }
}

// Making a run event's data.

/// What the focus line kept of the control `on` names, and what was said
/// of it.
fn kept(cx: &Cx, at: LineAt) -> Option<Presented> {
    cx.with(false, |shared| {
        shared.core.focus.read_at(at).map(Presented::of)
    })
}

/// What was said of `on`, as Core diffs a change against it.
pub(super) fn reported<T>(cx: &Cx, on: &On, diff: impl FnOnce(Option<&Reported>) -> T) -> T {
    cx.with(false, |shared| {
        let at = on.line_entry();
        diff(at.and_then(|at| shared.core.focus.reported(at)))
    })
}

/// One read of the control `on` names: a fresh one where a reader keeps it,
/// else what the focus line kept.
async fn presented(cx: &mut Cx, on: &On) -> Result<Presented, GaveUp> {
    let fresh = match on {
        On::Focus(focus) => match focus.node() {
            Some(node) => {
                let mut plan = node.plan();
                let read = plan.about(Read::<FocusRead>::of);
                Some(cx.ask_focus(plan).await?.get(read)?)
            }
            None => None,
        },
        On::Ancestor(_) => None,
        On::Element(EventObject::Element(element)) => {
            let heard = cx.read_event::<FocusRead>(element, Vec::new(), 0).await?;
            Some(heard.element.read)
        }
        // Neither reader keeps such an object, so nothing can read it.
        // TODO(port): MSAA objects, read through their program's reader.
        On::Element(EventObject::Followed(_) | EventObject::Msaa(_)) => {
            return Err(Unanswered::NotThere.into());
        }
        On::Node(node) => {
            let read = Read::<FocusRead>::of(Subject::from(node));
            Some(cx.ask(node, read).await?)
        }
    };
    match (fresh, on.line_entry()) {
        (Some(read), _) => Ok(Presented::of(&read)),
        (None, Some(at)) => kept(cx, at).ok_or_else(|| Unanswered::NotThere.into()),
        (None, None) => Err(Unanswered::NotThere.into()),
    }
}

/// Makes a kind with values from one read and the diff.
fn with_values<'a, E: 'static>(
    cx: &'a mut Cx,
    on: &'a On,
    of: fn(Presented, Option<&Reported>) -> E,
) -> Made<'a, E> {
    Box::pin(async move {
        let presented = presented(cx, on).await?;
        Ok(reported(cx, on, |reported| of(presented, reported)))
    })
}

/// Makes a kind that carries nothing.
fn bare<'a, E: 'static>(made: fn(MadeByCore) -> E) -> Made<'a, E> {
    Box::pin(async move { Ok(made(MadeByCore(()))) })
}

impl Runnable for Entered {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        with_values(cx, on, |presented, _| Self::new(presented))
    }
}
impl Runnable for StateChange {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        with_values(cx, on, Self::of)
    }
}
impl Runnable for NameChange {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        with_values(cx, on, Self::of)
    }
}
impl Runnable for ValueChange {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        with_values(cx, on, Self::of)
    }
}
impl Runnable for DescriptionChange {
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self> {
        with_values(cx, on, Self::of)
    }
}
impl Runnable for Alert {
    fn make<'a>(_cx: &'a mut Cx, _on: &'a On) -> Made<'a, Self> {
        bare(Self)
    }
}
impl Runnable for Selection {
    fn make<'a>(_cx: &'a mut Cx, _on: &'a On) -> Made<'a, Self> {
        bare(Self)
    }
}
impl Runnable for SelectionAdd {
    fn make<'a>(_cx: &'a mut Cx, _on: &'a On) -> Made<'a, Self> {
        bare(Self)
    }
}
impl Runnable for SelectionRemove {
    fn make<'a>(_cx: &'a mut Cx, _on: &'a On) -> Made<'a, Self> {
        bare(Self)
    }
}
impl Runnable for SelectionWithin {
    fn make<'a>(_cx: &'a mut Cx, _on: &'a On) -> Made<'a, Self> {
        bare(Self)
    }
}
impl Runnable for Show {
    fn make<'a>(_cx: &'a mut Cx, _on: &'a On) -> Made<'a, Self> {
        bare(Self)
    }
}
impl Runnable for Hide {
    fn make<'a>(_cx: &'a mut Cx, _on: &'a On) -> Made<'a, Self> {
        bare(Self)
    }
}
impl Runnable for Caret {
    fn make<'a>(_cx: &'a mut Cx, _on: &'a On) -> Made<'a, Self> {
        bare(Self)
    }
}
impl Runnable for TextChange {
    fn make<'a>(_cx: &'a mut Cx, _on: &'a On) -> Made<'a, Self> {
        bare(Self)
    }
}
impl Runnable for ElementSelected {
    fn make<'a>(_cx: &'a mut Cx, _on: &'a On) -> Made<'a, Self> {
        bare(Self)
    }
}
impl Runnable for WindowOpened {
    fn make<'a>(_cx: &'a mut Cx, _on: &'a On) -> Made<'a, Self> {
        bare(Self)
    }
}

// Making a told event's data.

/// What a tell's kind becomes.
enum Becomes {
    /// A kind with values, made by its own constructor.
    Change(fn(Presented, Option<&Reported>) -> What),
    Bare(fn(MadeByCore) -> What),
    Notification,
    /// No list takes it: Core's own or not yet ported.
    Nothing,
}

impl What {
    /// The data of the event `event` tells, made at its turn from the values
    /// it carries and what the focus line keeps, with no read; `None` for a
    /// kind no list takes. A change told of a control of the focus line
    /// updates what the line keeps of it first. A control outside the line
    /// is presented with only the values its tell carries. A carried value
    /// Core cannot use is logged and leaves what was known.
    pub(crate) fn told(cx: &mut Cx, event: &Event<On>) -> Option<Self> {
        let made = MadeByCore(());
        let change = match becomes(event) {
            Becomes::Change(change) => change,
            Becomes::Bare(what) => return Some(what(made)),
            Becomes::Notification => return notification(event.payload()).map(Self::Notification),
            Becomes::Nothing => return None,
        };
        let mut told = event.cached().clone();
        if let Payload::PropertyChanged { property, value } = event.payload() {
            told.0.retain(|answer| answer.id != *property);
            told.0.push(PropertyAnswer {
                id: *property,
                value: value.clone(),
            });
        }
        let carries = Carries::of(cx, &told);
        let on = event.object();
        let at = on.line_entry();
        let presented = cx.with(true, |shared| {
            let read = at.and_then(|at| shared.core.focus.read_at_mut(at));
            read.map(|read| {
                *read = carries.update(read);
                Presented::of(read)
            })
        });
        let presented =
            presented.unwrap_or_else(|| Presented::of(&carries.update(&nothing_read())));
        Some(reported(cx, on, |reported| change(presented, reported)))
    }
}

const STATES: Becomes =
    Becomes::Change(|presented, reported| StateChange::of(presented, reported).into());
const NAME: Becomes =
    Becomes::Change(|presented, reported| NameChange::of(presented, reported).into());
const VALUE: Becomes =
    Becomes::Change(|presented, reported| ValueChange::of(presented, reported).into());
const DESCRIPTION: Becomes =
    Becomes::Change(|presented, reported| DescriptionChange::of(presented, reported).into());

/// What the kind of `event` becomes.
fn becomes(event: &Event<On>) -> Becomes {
    match event.kind() {
        EventKind::StateChange => STATES,
        EventKind::NameChange => NAME,
        EventKind::ValueChange => VALUE,
        EventKind::DescriptionChange => DESCRIPTION,
        EventKind::UiaPropertyChanged => match event.payload() {
            Payload::PropertyChanged { property, .. } => changed(*property),
            Payload::None
            | Payload::Notification { .. }
            | Payload::Progress { .. }
            | Payload::DesktopSwitch { .. } => Becomes::Nothing,
        },
        EventKind::Alert => Becomes::Bare(|made| Alert(made).into()),
        EventKind::Selection => Becomes::Bare(|made| Selection(made).into()),
        EventKind::SelectionAdd => Becomes::Bare(|made| SelectionAdd(made).into()),
        EventKind::SelectionRemove => Becomes::Bare(|made| SelectionRemove(made).into()),
        EventKind::SelectionWithin => Becomes::Bare(|made| SelectionWithin(made).into()),
        EventKind::Show => Becomes::Bare(|made| Show(made).into()),
        EventKind::Hide => Becomes::Bare(|made| Hide(made).into()),
        EventKind::SystemCaret | EventKind::UiaTextSelectionChanged => {
            Becomes::Bare(|made| Caret(made).into())
        }
        EventKind::UiaTextChanged => Becomes::Bare(|made| TextChange(made).into()),
        EventKind::UiaElementSelected => Becomes::Bare(|made| ElementSelected(made).into()),
        EventKind::UiaWindowOpened => Becomes::Bare(|made| WindowOpened(made).into()),
        EventKind::UiaNotification => Becomes::Notification,
        // Focuses, which Core's focus job takes.
        // TODO(port): the MSAA focus, the foreground, menus and the task
        // switcher, as focuses (ADR 0003, "A focus").
        EventKind::UiaFocus
        | EventKind::MsaaFocus
        | EventKind::Foreground
        | EventKind::ShellForeground
        | EventKind::MenuStart
        | EventKind::MenuEnd
        | EventKind::PopupStart
        | EventKind::PopupEnd
        | EventKind::SwitchEnd
        | EventKind::UiaMenuOpened
        // The machinery's own.
        | EventKind::DesktopSwitch
        | EventKind::Destroy
        | EventKind::HungWindow
        // TODO(port): the progress bar's and the terminal's intake.
        | EventKind::UiaProgress
        | EventKind::ConsoleCaret
        | EventKind::ConsoleUpdateRegion
        | EventKind::ConsoleUpdateSimple
        | EventKind::ConsoleUpdateScroll
        | EventKind::ConsoleLayout
        | EventKind::TerminalChanged => Becomes::Nothing,
    }
}

/// What a UI Automation property change becomes, by NVDA's
/// `UIAPropertyIdsToNVDAEventNames` (`UIAHandler/__init__.py` 227 to 239).
const fn changed(property: PropertyId) -> Becomes {
    match property {
        PropertyId::Name => NAME,
        PropertyId::Description => DESCRIPTION,
        PropertyId::Value | PropertyId::RangeValue => VALUE,
        PropertyId::States => STATES,
        PropertyId::Role
        | PropertyId::KeyboardShortcut
        | PropertyId::PositionInSet
        | PropertyId::SetSize
        | PropertyId::Level
        | PropertyId::Rect
        | PropertyId::ClassName
        | PropertyId::AutomationId
        | PropertyId::NativeWindow
        | PropertyId::Process
        | PropertyId::RuntimeId
        | PropertyId::HasKeyboardFocus
        | PropertyId::HasTextPattern
        | PropertyId::Cell
        | PropertyId::TableCounts
        | PropertyId::TextSummary
        | PropertyId::ValueFromSelection
        | PropertyId::Suggestions
        | PropertyId::HasValuePattern
        | PropertyId::WindowClass
        | PropertyId::ComboBoxList
        | PropertyId::ParentAutomationId
        | PropertyId::ChildCount
        | PropertyId::FocusedWithin
        | PropertyId::MsaaAddress
        | PropertyId::WindowShown
        | PropertyId::IsContent => Becomes::Nothing,
    }
}

/// A notification's data, from its tell's payload.
fn notification(payload: &Payload) -> Option<Notification> {
    match payload {
        Payload::Notification {
            text,
            kind,
            processing,
            activity,
        } => Some(Notification {
            text: text.clone(),
            kind: *kind,
            processing: *processing,
            activity: activity.clone(),
        }),
        Payload::None
        | Payload::PropertyChanged { .. }
        | Payload::Progress { .. }
        | Payload::DesktopSwitch { .. } => None,
    }
}

/// A read with no property known.
const fn nothing_read() -> FocusRead {
    FocusRead::new(FocusReadFields {
        name: None,
        role: None,
        value: None,
        states: None,
        description: None,
    })
}

/// The values a tell carries, each parsed once.
struct Carries {
    name: announcement::Change<Option<String>>,
    role: announcement::Change<Option<<props::Role as Property>::Value>>,
    value: announcement::Change<Option<String>>,
    states: announcement::Change<Option<StateSet>>,
    description: announcement::Change<Option<String>>,
}

impl Carries {
    /// What `told` carries, logging each value Core cannot use, which keeps
    /// what was known of it.
    fn of(cx: &Cx, told: &PropertyValues) -> Self {
        // A range value stands for the value when no value is told, as
        // NVDA's UIA `_get_value` rounds it when the control has no Value
        // (`NVDAObjects/UIA/__init__.py` 2370 to 2375).
        let now = match usable(cx, value::<props::Value>(told)) {
            announcement::Change::Keep => match usable(cx, range_value(told)) {
                announcement::Change::To(Some(range)) => announcement::Change::To(Some(range)),
                announcement::Change::To(None) | announcement::Change::Keep => {
                    announcement::Change::Keep
                }
            },
            carried @ announcement::Change::To(_) => carried,
        };
        Self {
            name: usable(cx, value::<props::Name>(told)),
            role: usable(cx, value::<props::Role>(told)),
            value: now,
            states: usable(cx, value::<props::States>(told)),
            description: usable(cx, value::<props::Description>(told)),
        }
    }

    /// `read`, with each property carried in place of its own.
    fn update(&self, read: &FocusRead) -> FocusRead {
        FocusRead::new(FocusReadFields {
            name: self.name.clone().or(read.name().cloned()),
            role: self.role.clone().or(read.role().copied()),
            value: self.value.clone().or(read.value().cloned()),
            states: self.states.clone().or(read.states().copied()),
            description: self.description.clone().or(read.description().cloned()),
        })
    }
}

/// `carried`, or for a value Core cannot use, logged, what was known.
fn usable<T>(
    cx: &Cx,
    carried: Result<announcement::Change<T>, Unusable>,
) -> announcement::Change<T> {
    carried.unwrap_or_else(|Unusable(property)| {
        cx.log(Decision::Unusable(property));
        announcement::Change::Keep
    })
}

/// A carried value of this property Core cannot use: of another type, or a
/// range value that is not a finite number.
struct Unusable(PropertyId);

/// What `told` carries for `P`: `Keep` when it carries none, and `To(None)`
/// when the control has none.
fn value<P: Property>(
    told: &PropertyValues,
) -> Result<announcement::Change<Option<P::Value>>, Unusable> {
    let Some(answer) = told.answer(P::ID) else {
        return Ok(announcement::Change::Keep);
    };
    match answer.value.clone() {
        Some(value) => P::take(value)
            .map(|value| announcement::Change::To(Some(value)))
            .ok_or(Unusable(P::ID)),
        None => Ok(announcement::Change::To(None)),
    }
}

/// The value a carried range value stands for: rounded half to even and
/// written as a whole number, as Python's `f"{round(x)}"` writes it.
fn range_value(told: &PropertyValues) -> Result<announcement::Change<Option<String>>, Unusable> {
    Ok(match value::<props::RangeValue>(told)? {
        announcement::Change::To(Some(range)) => {
            let rounded = range.0.round_ties_even();
            if !rounded.is_finite() {
                return Err(Unusable(PropertyId::RangeValue));
            }
            // Adding zero writes a negative zero as "0", as Python does.
            announcement::Change::To(Some(format!("{}", rounded + 0.0)))
        }
        announcement::Change::To(None) => announcement::Change::To(None),
        announcement::Change::Keep => announcement::Change::Keep,
    })
}
