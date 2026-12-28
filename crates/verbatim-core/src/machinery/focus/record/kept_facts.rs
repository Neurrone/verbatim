//! The kinds of kept focus, and
//! what judges each.

use verbatim_protocol::peer::batch::Known;
use verbatim_protocol::peer::walk::{Steps, WalkStop};
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::{Identity, NodeRef, Unanswered};

use super::{Ancestry, Focus, SEAL};
use crate::machinery::as_of::{AsOf, JudgesIs, JudgesStill};
use crate::machinery::control::{ControlRef, NodePlan, Reached};
use crate::machinery::cx::Judging;
use crate::machinery::focus::WatchPump;
use crate::machinery::object::Control;
use crate::machinery::started::{place_of_node, place_of_window};
use verbatim_control_protocol::JobPlace;

/// An entry's place in one commit's ancestry: 0 for the focus, 1 for the
/// nearest ancestor. A place has no identity, so it is judged by `still`
/// alone.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Place(pub(super) usize);

/// The place in the held ancestry of each stopping point a walk was given,
/// judged only inside the commit, which refuses a stale one.
#[derive(Debug)]
pub struct Held {
    pub(super) places: Vec<usize>,
}

/// The committed focus with its node, which it cannot lack. Only Core makes
/// one.
pub type FocusNode = AsOf<Focus, ControlRef>;

/// The committed focus as an event's control, with its node or why it has none.
/// Only Core makes one.
pub type FocusHandle = AsOf<Focus, ControlRef<Reached>>;

/// The committed focus whose node is looked for, with the identity that shows
/// an element to be it.
pub type SoughtFocus = AsOf<Focus, ControlRef<(), Identity>>;

/// An ancestor of the committed focus as an event's control: its place in
/// the ancestry of one commit. Only Core makes one.
pub type AncestorNode = AsOf<Focus, Place>;

/// One commit of the focus, with nothing of it: what a result about the
/// focus is kept for, dropped by the next commit. Only Core makes one.
pub type FocusCommit = AsOf<Focus, ()>;

impl<T> AsOf<Focus, T> {
    /// The commit it is of.
    pub(in crate::machinery) const fn commit(&self) -> FocusCommit {
        self.restamp((), &SEAL)
    }
}

/// The proof of a commit's bump of the generation, made only by
/// [`Focus::next`] as it bumps, and spent by [`Focus::commit`] in the same
/// step: what the commit hands out is stamped with it.
#[derive(Debug)]
pub(in crate::machinery::focus) struct Next(pub(super) AsOf<Focus, ()>);

/// The proof of a reattach's bump, made only by [`Focus::next_reattach`]
/// as it bumps and takes the detached ancestry, which it carries to
/// [`Focus::reattach`] in the same step, so a reattach has no ancestry to miss.
#[derive(Debug)]
pub(in crate::machinery::focus) struct Reattach {
    pub(super) at: AsOf<Focus, ()>,
    pub(super) ancestry: Box<Ancestry>,
}

/// What the focus job walks a focus's ancestry by, read once: the ancestry's
/// stopping points for the walk, with the place in the held ancestry of the
/// entry each names, kept.
#[derive(Debug)]
pub(in crate::machinery::focus) struct Walk {
    /// The ancestry's stopping points, for the walk.
    pub(super) before: Vec<Known>,
    /// The place of each.
    pub(in crate::machinery::focus) held: AsOf<Focus, Held>,
}

/// The most ancestors a walk up from a focus takes: NVDA's 100 objects, the
/// focus counted, past which it takes the desktop as the topmost
/// (`api.py` 109 to 147).
pub(in crate::machinery::focus) const MOST_ANCESTORS: Steps = Steps::of::<99>();

impl Walk {
    /// Where a walk that may take `most` ancestors more stops.
    pub(in crate::machinery::focus) fn stop(&self, most: Steps) -> WalkStop {
        WalkStop {
            before: self.before.clone(),
            at: None,
            most: Some(most),
        }
    }
}

/// `isLastFocusObj` (`eventHandler.py` 229 to 232), NVDA's
/// `obj == api.getFocusObject()`: the same commit, or the same control
/// committed since, by its identity. A kept focus with no identity is the
/// focus only while still.
impl<N> JudgesIs<ControlRef<N>> for Focus {
    fn is(&self, kept: &AsOf<Self, ControlRef<N>>, _: &Judging) -> bool {
        self.generation.still(kept, &SEAL) || self.is_focus(kept.control().identity())
    }
}

/// Implements `JudgesStill` for each kind judged by `still`.
macro_rules! judges_still {
    ($($kind:ty),*) => {$(
        impl JudgesStill<$kind> for Focus {
            fn still(&self, kept: &AsOf<Self, $kind>, _: &Judging) -> bool {
                self.generation.still(kept, &SEAL)
            }
        }
    )*};
}

judges_still!((), ControlRef, ControlRef<Reached>, ControlRef<(), Identity>, Place, WatchPump);

impl AsOf<Focus, Held> {
    /// The place in the held ancestry of the entry a walk that ended at `end`
    /// met, `None` when it met none.
    pub(in crate::machinery) fn met(
        &self,
        end: CrossingWalkEnd,
    ) -> Result<Option<usize>, Unanswered> {
        let places = &self.open(&SEAL).places;
        match end {
            CrossingWalkEnd::Before(stop) => {
                Ok(Some(*stop.of(places).ok_or(Unanswered::Malformed)?))
            }
            // A walk the listener ended at an MSAA window is completed before
            // it is judged; one ending below the top otherwise enters only the
            // ancestors read, and meets nothing.
            CrossingWalkEnd::Exhausted
            | CrossingWalkEnd::Matched
            | CrossingWalkEnd::Most
            | CrossingWalkEnd::ProcessBoundary
            | CrossingWalkEnd::Msaa(_)
            | CrossingWalkEnd::ParentFailed { .. }
            | CrossingWalkEnd::PlainFrom(_) => Ok(None),
        }
    }
}

impl AsOf<Focus, WatchPump> {
    /// The watch to pump.
    pub(in crate::machinery) const fn pump(&self) -> WatchPump {
        *self.open(&SEAL)
    }
}

impl<N, I> AsOf<Focus, ControlRef<N, I>> {
    /// The control, without its stamp: a feature asks by the focus itself.
    pub(in crate::machinery) const fn control(&self) -> &ControlRef<N, I> {
        self.open(&SEAL)
    }
}

impl<N> AsOf<Focus, ControlRef<N>> {
    /// Its ancestry entry, the focus's place in its commit's ancestry.
    pub(crate) fn at(&self) -> AncestorNode {
        self.restamp(Place(0), &SEAL)
    }
}

impl SoughtFocus {
    /// The same focus, found as `node`.
    pub(in crate::machinery::focus) fn found(&self, node: NodeRef) -> FocusNode {
        self.restamp(self.control().found(node), &SEAL)
    }
}

impl Next {
    /// The new focus `focus`, found as `node`: what its watch's events are
    /// about.
    pub(in crate::machinery::focus) fn found(&self, focus: &Control, node: NodeRef) -> FocusNode {
        self.0.restamp(focus.held(()).found(node), &SEAL)
    }
}

impl Reattach {
    /// As [`Next::found`], of the focus attached again.
    pub(in crate::machinery::focus) fn found(&self, node: NodeRef) -> FocusNode {
        let focus = self.ancestry.focus.control.held(());
        self.at.restamp(focus.found(node), &SEAL)
    }
}

impl FocusNode {
    /// Its node, for a test that watches it beside the focus's own watch.
    #[cfg(test)]
    pub(crate) fn test_node(&self) -> &NodeRef {
        self.control().node()
    }

    /// It as an event's control.
    pub(in crate::machinery::focus) fn handle(&self) -> FocusHandle {
        self.restamp(self.control().maybe_found(), &SEAL)
    }

    /// A question about it.
    #[must_use]
    pub fn plan(&self) -> NodePlan {
        self.control().plan()
    }
}

impl FocusHandle {
    /// Its identity, for a test.
    #[cfg(test)]
    pub(crate) fn identity(&self) -> Option<&verbatim_protocol::peer::Identity> {
        self.control().identity()
    }

    /// Its node, when its program reports it focused and its reader runs.
    #[must_use]
    pub fn node(&self) -> Option<FocusNode> {
        let reached = self.control().if_found()?;
        Some(self.restamp(reached, &SEAL))
    }

    /// It to be searched for, when its node is still looked for.
    pub(in crate::machinery::focus) fn sought(&self) -> Option<SoughtFocus> {
        Some(self.restamp(self.control().sought()?, &SEAL))
    }

    /// Its window, for the entry of a job bound to it.
    pub(crate) fn started_place(&self) -> JobPlace {
        match self.control().if_found() {
            Some(found) => place_of_node(found.node()),
            None => place_of_window(self.control().window()),
        }
    }
}

impl AncestorNode {
    /// Its place in the ancestry: 1 for the nearest ancestor.
    #[cfg(test)]
    pub(crate) fn place(&self) -> usize {
        self.open(&SEAL).0
    }
}
