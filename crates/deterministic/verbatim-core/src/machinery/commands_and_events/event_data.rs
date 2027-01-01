//! What an event's handlers are given: the control it is about, [`On`], and
//! the data its kind's handlers need, [`Carried`], which only Core makes
//! (ADR 0007, "The rewrite", "How Core asks the readers"). A change is
//! diffed against what was last said of the control as its event starts.

pub(crate) mod bare;
pub(crate) mod carrying;
mod run;
mod told;

use std::marker::PhantomData;
use std::pin::Pin;

use verbatim_model::StateSet;
use verbatim_model::property::props;

use super::commands::AncestryNode;
use super::event::EventObject;
use super::event_names::{ChangedProperty, Named};
use super::events::Entry;
use crate::control_behaviours::behaviours::Judged;
use crate::features::announcement::{self, Heard, Presented, Reported, Shape};
use crate::features::events as lists;
use crate::machinery::cx::Cx;
use crate::machinery::focus::still_current::AsOf;
use crate::machinery::focus::{AncestorNode, Focus, FocusHandle, Place};
use crate::machinery::jobs::failure::GaveUp;

pub use bare::*;
pub use carrying::*;
pub use run::RunKind;
pub(crate) use run::kept_behaviours;
pub(crate) use run::reported;
#[cfg(test)]
pub(crate) use told::chosen_told;
pub(crate) use told::{Unclassed, class_cached, told, with_type_told};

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

/// A kind's data: what each handler of its list is lent.
pub trait Carried: Sized + Send + 'static {
    /// NVDA's name for the event.
    const KIND: Named;

    /// What runs for it (`features/events.rs`).
    #[doc(hidden)]
    const LIST: &'static [Entry<Self>];

    /// Its [`Presented`], for a kind whose values come from it, which a hook's
    /// rewrite changes.
    fn presented_mut(&mut self) -> Option<&mut Presented> {
        None
    }

    /// Judges its values against `said` from now on, after a rewrite.
    fn judge_by(&mut self, _said: Option<Reported>) {}
}

/// A kind a handler may run with `Cx::run_control_handlers` or
/// `Cx::run_event`, or queue with `Cx::raise`, whose data Core makes as it
/// runs it.
pub trait Runnable: Carried {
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
    announce: Announce,
}

/// What a focus says of its own control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Announce {
    /// All that it is presented as.
    Whole,
    /// The same but "selected": it is the only item selected in its container.
    SelectedAlone,
    /// Nothing, by a rule.
    // TODO(port): with the rule's `Silence`, by which braille shows a control that is
    // left out of speech alone.
    LeftOut,
}

/// How much of the announcement of a focus a rule leaves out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Silence {
    /// It is neither spoken nor shown in braille: the rules' `silent`.
    Everywhere,
    /// It is not spoken: the rules' `silent-in-speech`.
    InSpeech,
}

/// An ancestor the focus entered, as its handlers are lent it.
#[derive(Debug)]
pub struct Entered {
    presented: Presented,
    shape: Shape,
}

/// A property whose change is an event with a list of its own.
pub trait Changing: Sized + Send + 'static {
    /// The property.
    const CHANGED: ChangedProperty;

    /// What runs for its change.
    #[doc(hidden)]
    const LIST: &'static [Entry<ChangeOf<Self>>];
}

impl Changing for props::States {
    const CHANGED: ChangedProperty = ChangedProperty::States;
    const LIST: &'static [Entry<ChangeOf<Self>>] = lists::STATE_CHANGE;
}

impl Changing for props::Name {
    const CHANGED: ChangedProperty = ChangedProperty::Name;
    const LIST: &'static [Entry<ChangeOf<Self>>] = lists::NAME_CHANGE;
}

impl Changing for props::Value {
    const CHANGED: ChangedProperty = ChangedProperty::Value;
    const LIST: &'static [Entry<ChangeOf<Self>>] = lists::VALUE_CHANGE;
}

impl Changing for props::Description {
    const CHANGED: ChangedProperty = ChangedProperty::Description;
    const LIST: &'static [Entry<ChangeOf<Self>>] = lists::DESCRIPTION_CHANGE;
}

/// A change of the property `P`: what the control is presented as, beside what
/// was last said of it as the event starts, by which the change is judged.
#[derive(Debug)]
pub struct ChangeOf<P> {
    presented: Presented,
    said: Option<Reported>,
    of: PhantomData<P>,
}

/// A change of states.
pub type StateChange = ChangeOf<props::States>;
/// A change of name.
pub type NameChange = ChangeOf<props::Name>;
/// A change of value.
pub type ValueChange = ChangeOf<props::Value>;
/// A change of description.
pub type DescriptionChange = ChangeOf<props::Description>;

impl Gained {
    pub(crate) const fn new(presented: Presented) -> Self {
        Self {
            presented,
            announce: Announce::Whole,
        }
    }

    /// The same, which says `announce`.
    pub(crate) fn saying(self, announce: Announce) -> Self {
        Self { announce, ..self }
    }

    /// What it says of its own control.
    pub(crate) const fn announce(&self) -> Announce {
        self.announce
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

impl<P> ChangeOf<P> {
    const fn new(presented: Presented, said: Option<Reported>) -> Self {
        Self {
            presented,
            said,
            of: PhantomData,
        }
    }

    /// What the control is presented as.
    #[must_use]
    pub const fn presented(&self) -> &Presented {
        &self.presented
    }
}

impl<P: Changing> ChangeOf<P> {
    /// Whether the property, as presented, was already said as of the event's
    /// start.
    #[must_use]
    pub fn heard(&self) -> Heard {
        announcement::heard(self.said.as_ref(), P::CHANGED, &self.presented)
    }
}

impl StateChange {
    /// The states it has that were not said, as of the event's start.
    #[must_use]
    pub fn gained(&self) -> StateSet {
        announcement::states_changed(self.said.as_ref(), self.presented.states()).0
    }

    /// The states said that it no longer has, as of the event's start.
    #[must_use]
    pub fn lost(&self) -> StateSet {
        announcement::states_changed(self.said.as_ref(), self.presented.states()).1
    }
}

impl Carried for Gained {
    const KIND: Named = Named::GainFocus;
    const LIST: &'static [Entry<Self>] = lists::GAIN_FOCUS;

    fn presented_mut(&mut self) -> Option<&mut Presented> {
        Some(&mut self.presented)
    }
}

impl Carried for Entered {
    const KIND: Named = Named::FocusEntered;
    const LIST: &'static [Entry<Self>] = lists::FOCUS_ENTERED;

    fn presented_mut(&mut self) -> Option<&mut Presented> {
        Some(&mut self.presented)
    }
}

impl<P: Changing> Carried for ChangeOf<P> {
    const KIND: Named = Named::Change(P::CHANGED);
    const LIST: &'static [Entry<Self>] = P::LIST;

    fn presented_mut(&mut self) -> Option<&mut Presented> {
        Some(&mut self.presented)
    }

    fn judge_by(&mut self, said: Option<Reported>) {
        self.said = said;
    }
}
