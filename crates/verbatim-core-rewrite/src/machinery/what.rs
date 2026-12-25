//! What an event's handlers are given: the control it is about, [`On`], and
//! its kind with the data its handlers need, [`What`], which only Core makes
//! (ADR 0007, "The rewrite", "How Core asks the readers"). A change is
//! diffed against what was last said of the control as its event starts.

mod run;
mod told;

use std::pin::Pin;

use verbatim_model::{NotificationKind, NotificationProcessing, StateSet};

use super::as_of::AsOf;
use super::commands::AncestryNode;
use super::cx::Cx;
use super::event::EventObject;
use super::failure::GaveUp;
use super::focus::{AncestorNode, Focus, FocusHandle, Place};
use super::named::Named;
use crate::features::announcement::{self, Heard, Presented, Reported, Shape};
use crate::objects::behaviours::Judged;

pub use run::RunKind;
pub(crate) use run::kept_behaviours;
#[cfg(test)]
pub(crate) use run::presented_at;
pub(crate) use run::reported;
#[cfg(test)]
pub(crate) use told::chosen_told;
pub(crate) use told::{Unclassed, class_cached};

/// The control an event is about. Only Core makes a [`FocusHandle`] or an
/// [`AncestorNode`].
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub enum On {
    /// The committed focus.
    Focus(#[serde(with = "crate::machinery::saved::held")] FocusHandle),
    /// An ancestor of the committed focus.
    Ancestor(#[serde(with = "crate::machinery::saved::held")] AncestorNode),
    /// The object an event of the desktop names.
    Element(EventObject),
}

impl On {
    /// The focus ancestry's entry it names, of the commit that made it.
    pub(crate) fn ancestry_entry(&self) -> Option<AsOf<Focus, Place>> {
        match self {
            Self::Focus(focus) => Some(focus.at()),
            Self::Ancestor(ancestor) => Some(ancestor.clone()),
            Self::Element(_) => None,
        }
    }
}

impl From<AncestryNode> for On {
    fn from(node: AncestryNode) -> Self {
        match node {
            AncestryNode::Focus(focus) => Self::Focus(focus),
            AncestryNode::Ancestor(ancestor) => Self::Ancestor(ancestor),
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
    /// NVDA's name for the event.
    const KIND: Named;

    /// Its [`Presented`], for a kind whose values come from it, which a hook's
    /// rewrite changes.
    fn presented_mut(&mut self) -> Option<&mut Presented> {
        None
    }

    /// Diffs its values again against `reported`, after a rewrite.
    fn diff(&mut self, _reported: Option<&Reported>) {}
}

/// A kind a handler may run with `Cx::run_control_handlers` or
/// `Cx::run_event`, or queue with `Cx::raise`, whose data Core makes as it
/// runs it.
pub trait Runnable: Carried + Into<What> {
    /// The kind, as an event queued holds it until its turn.
    #[doc(hidden)]
    const RUNS: RunKind;

    /// Makes the data, with the control's behaviours: one read of the
    /// control for a kind with values, none for one that carries nothing.
    #[doc(hidden)]
    fn make<'a>(cx: &'a mut Cx, on: &'a On) -> Made<'a, Self>;
}

/// The making of a run event's data, with its control's behaviours.
pub type Made<'a, E> = Pin<Box<dyn Future<Output = Result<(Judged, E), GaveUp>> + 'a>>;

/// The focus committed, as its handlers are lent it.
#[derive(Debug)]
pub struct Gained {
    presented: Presented,
    selected_alone: bool,
}

/// An ancestor the focus entered, as its handlers are lent it.
#[derive(Debug)]
pub struct Entered {
    presented: Presented,
    shape: Shape,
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
        Self {
            presented,
            selected_alone: false,
        }
    }

    /// The same, told whether it is the only item selected in its container.
    pub(crate) fn told_alone(self, selected_alone: bool) -> Self {
        Self {
            selected_alone,
            ..self
        }
    }

    /// Whether it is the only item selected in its container; false too where that
    /// decides nothing of what is said, or could not be read.
    #[must_use]
    pub const fn selected_alone(&self) -> bool {
        self.selected_alone
    }

    /// What the focus is presented as.
    #[must_use]
    pub const fn presented(&self) -> &Presented {
        &self.presented
    }
}

impl Entered {
    pub(crate) const fn new(presented: Presented, shape: Shape) -> Self {
        Self { presented, shape }
    }

    /// The same ancestor, presented as `presented`.
    pub(crate) fn presented_as(self, presented: Presented) -> Self {
        Self { presented, ..self }
    }

    /// What the presentability rules read of it beyond what it presents.
    #[must_use]
    pub const fn shape(&self) -> Shape {
        self.shape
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
    pub const fn now(&self) -> Option<&crate::features::announcement::Name> {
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
    const KIND: Named = Named::GainFocus;

    fn presented_mut(&mut self) -> Option<&mut Presented> {
        Some(&mut self.presented)
    }
}

impl Carried for Entered {
    const KIND: Named = Named::FocusEntered;

    fn presented_mut(&mut self) -> Option<&mut Presented> {
        Some(&mut self.presented)
    }
}

impl Carried for StateChange {
    const KIND: Named = Named::StateChange;

    fn presented_mut(&mut self) -> Option<&mut Presented> {
        Some(&mut self.presented)
    }

    fn diff(&mut self, reported: Option<&Reported>) {
        (self.gained, self.lost) = announcement::states_changed(reported, self.presented.states());
    }
}

impl Carried for NameChange {
    const KIND: Named = Named::NameChange;

    fn presented_mut(&mut self) -> Option<&mut Presented> {
        Some(&mut self.presented)
    }

    fn diff(&mut self, reported: Option<&Reported>) {
        self.heard = announcement::name_heard(reported, &self.presented);
    }
}

impl Carried for ValueChange {
    const KIND: Named = Named::ValueChange;

    fn presented_mut(&mut self) -> Option<&mut Presented> {
        Some(&mut self.presented)
    }

    fn diff(&mut self, reported: Option<&Reported>) {
        self.heard = announcement::value_heard(reported, &self.presented);
    }
}

impl Carried for DescriptionChange {
    const KIND: Named = Named::DescriptionChange;

    fn presented_mut(&mut self) -> Option<&mut Presented> {
        Some(&mut self.presented)
    }

    fn diff(&mut self, reported: Option<&Reported>) {
        self.heard = announcement::description_heard(reported, &self.presented);
    }
}

impl Carried for Notification {
    const KIND: Named = Named::Notification;
}

impl Carried for Alert {
    const KIND: Named = Named::Alert;
}
impl Carried for Selection {
    const KIND: Named = Named::Selection;
}
impl Carried for SelectionAdd {
    const KIND: Named = Named::SelectionAdd;
}
impl Carried for SelectionRemove {
    const KIND: Named = Named::SelectionRemove;
}
impl Carried for SelectionWithin {
    const KIND: Named = Named::SelectionWithin;
}
impl Carried for Show {
    const KIND: Named = Named::Show;
}
impl Carried for Hide {
    const KIND: Named = Named::Hide;
}
impl Carried for Caret {
    const KIND: Named = Named::Caret;
}
impl Carried for TextChange {
    const KIND: Named = Named::TextChange;
}
impl Carried for ElementSelected {
    const KIND: Named = Named::ElementSelected;
}
impl Carried for WindowOpened {
    const KIND: Named = Named::WindowOpened;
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
