//! The kinds of kept focus, and
//! what judges each.

use verbatim_model::WindowHandle;
use verbatim_protocol::peer::batch::{Known, Subject};
use verbatim_protocol::peer::walk::{Steps, WalkStop};
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::{Identity, NodeRef, NodeWindow, Unanswered};

use super::{Ancestry, Focus, SEAL};
use crate::machinery::as_of::{AsOf, JudgesIs, JudgesStill};
use crate::machinery::cx::Judging;
use crate::machinery::focus::WatchPump;
use crate::machinery::started::StartedPlace;
use crate::machinery::thing::Thing;

/// An event's control that is the committed focus: its identity, and its
/// node if found. Judged by `is` and `still`.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Handled {
    pub(super) identity: Option<Identity>,
    pub(super) node: HandledNode,
}

/// The node of an event's control that is the committed focus.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum HandledNode {
    /// Its node.
    Node(#[serde(with = "crate::machinery::saved::held")] NodeRef),
    /// None was found, or its reader ended.
    NoNode,
    /// Its program stopped answering before it was found: the element of
    /// this window, the focus's own.
    Sought(Box<NodeWindow>),
}

/// The committed focus whose program stopped answering before its node was
/// found: how it is told, and its own window. Judged by `still`.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Sought {
    identity: Identity,
    window: Box<NodeWindow>,
}

/// The committed focus, as a caret key is bound to it.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CaretFocus(CaretNode);

/// What a caret key reads of the focus it is bound to.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery::focus) enum CaretNode {
    /// Its node.
    Found(#[serde(with = "crate::machinery::saved::held")] FocusNode),
    /// Its node is asked for again as the key's job runs
    /// ([`crate::Cx`]'s `caret_node`).
    Sought(#[serde(with = "crate::machinery::saved::held")] SoughtFocus),
}

/// A committed focus whose node is looked for. Only Core makes one.
pub type SoughtFocus = AsOf<Focus, Sought>;

/// The committed focus's identity and node. Judged by `is` and `still`.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Located {
    pub(super) identity: Option<Identity>,
    #[serde(with = "crate::machinery::saved::held")]
    pub(super) node: NodeRef,
}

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

/// Core's reference to one committed focus's node. Only Core makes one,
/// and no question names it but its own.
pub type FocusNode = AsOf<Focus, Located>;

/// The committed focus as an event's control, with its node when found.
/// Only Core makes one.
pub type FocusHandle = AsOf<Focus, Handled>;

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
    pub(super) ancestry: Box<Ancestry<()>>,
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
/// Implements `JudgesIs` for each kind that carries the focus's identity.
macro_rules! judges_is {
    ($($kind:ty),*) => {$(
        impl JudgesIs<$kind> for Focus {
            fn is(&self, kept: &AsOf<Self, $kind>, _: &Judging) -> bool {
                self.generation.still(kept, &SEAL)
                    || self.is_focus(kept.open(&SEAL).identity.as_ref())
            }
        }
    )*};
}

judges_is!(Handled, Located);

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

judges_still!((), Handled, Located, Sought, Place, WatchPump);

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

impl AsOf<Focus, NodeWindow> {
    /// What the reattach job asks: the detached focus's window.
    pub(in crate::machinery) fn asked(&self) -> Thing {
        Thing::from(self.open(&SEAL))
    }

    /// The detached focus's window.
    pub(in crate::machinery) fn window(&self) -> WindowHandle {
        self.open(&SEAL).handle
    }
}

impl SoughtFocus {
    /// What the search asks: the focus's window.
    pub(in crate::machinery::focus) fn asked(&self) -> Thing {
        Thing::from(&*self.open(&SEAL).window)
    }

    /// How the focus is told, and its window.
    pub(in crate::machinery::focus) fn sought(&self) -> (&Identity, WindowHandle) {
        let Sought { identity, window } = self.open(&SEAL);
        (identity, window.handle)
    }

    /// The focus as an event's control, found as `node`.
    pub(in crate::machinery::focus) fn found(&self, node: NodeRef) -> FocusHandle {
        let identity = Some(self.open(&SEAL).identity.clone());
        let node = HandledNode::Node(node);
        self.restamp(Handled { identity, node }, &SEAL)
    }
}

impl CaretFocus {
    /// Of a focus whose node is found.
    pub(crate) const fn found(node: FocusNode) -> Self {
        Self(CaretNode::Found(node))
    }

    /// Whether its node is still looked for.
    pub(crate) const fn is_sought(&self) -> bool {
        matches!(self.0, CaretNode::Sought(_))
    }

    /// Its node, or what looks for it.
    pub(in crate::machinery::focus) fn into_node(self) -> CaretNode {
        self.0
    }

    /// Its window, for the entry of a job bound to it.
    pub(crate) fn started_place(&self) -> StartedPlace {
        match &self.0 {
            CaretNode::Found(node) => node.started_place(),
            CaretNode::Sought(sought) => StartedPlace::of_window(&sought.open(&SEAL).window),
        }
    }
}

impl Next {
    /// The new focus as an event's control, `identity`, found as `node`:
    /// what its watch's events are about.
    pub(in crate::machinery::focus) fn handle(
        &self,
        identity: Option<Identity>,
        node: NodeRef,
    ) -> FocusHandle {
        handle(&self.0, identity, node)
    }
}

impl Reattach {
    /// As [`Next::handle`].
    pub(in crate::machinery::focus) fn handle(
        &self,
        identity: Option<Identity>,
        node: NodeRef,
    ) -> FocusHandle {
        handle(&self.at, identity, node)
    }
}

/// The focus a write stamped `at` makes, `identity`, found as `node`.
pub(super) fn handle(
    at: &AsOf<Focus, ()>,
    identity: Option<Identity>,
    node: NodeRef,
) -> FocusHandle {
    let node = HandledNode::Node(node);
    at.restamp(Handled { identity, node }, &SEAL)
}

impl FocusNode {
    /// Its node, for a test that watches it beside the focus's own watch.
    #[cfg(test)]
    pub(crate) fn test_node(&self) -> &NodeRef {
        &self.open(&SEAL).node
    }

    /// Its window, for the entry of a job bound to it.
    pub(crate) fn started_place(&self) -> StartedPlace {
        StartedPlace::of_node(&self.open(&SEAL).node)
    }

    /// A subject naming the focus's node, new for each step.
    pub(in crate::machinery::focus) fn subject(&self) -> Subject<NodeRef> {
        Subject::<NodeRef>::from(&self.open(&SEAL).node)
    }

    /// The focus's node, for a step that takes a narrower subject.
    pub(in crate::machinery::focus) fn node_ref(&self) -> &NodeRef {
        &self.open(&SEAL).node
    }

    /// What a question about it is about.
    pub(in crate::machinery::focus) fn thing(&self) -> Thing {
        Thing::from(&self.open(&SEAL).node)
    }
}

impl FocusHandle {
    /// Its node, when its program reports it focused and its reader runs.
    #[must_use]
    pub fn node(&self) -> Option<FocusNode> {
        let Handled {
            identity,
            node: HandledNode::Node(node),
        } = self.open(&SEAL)
        else {
            return None;
        };
        let (identity, node) = (identity.clone(), node.clone());
        Some(self.restamp(Located { identity, node }, &SEAL))
    }

    /// The focus as a caret key reads it, `None` when it has no node to read
    /// or to look for.
    #[must_use]
    pub fn caret_focus(&self) -> Option<CaretFocus> {
        let handled = self.open(&SEAL);
        match &handled.node {
            HandledNode::Node(_) => self.node().map(CaretFocus::found),
            HandledNode::NoNode => None,
            HandledNode::Sought(window) => {
                let identity = handled.identity.clone()?;
                let window = window.clone();
                let sought = Sought { identity, window };
                let sought = CaretNode::Sought(self.restamp(sought, &SEAL));
                Some(CaretFocus(sought))
            }
        }
    }

    /// Its identity, `None` when nothing tells it from another.
    pub(crate) fn identity(&self) -> Option<&Identity> {
        self.open(&SEAL).identity.as_ref()
    }

    /// Its ancestry entry, the focus's place in its commit's ancestry.
    pub(crate) fn at(&self) -> AsOf<Focus, Place> {
        self.restamp(Place(0), &SEAL)
    }
}

impl AncestorNode {
    /// Its place in the ancestry: 1 for the nearest ancestor.
    #[cfg(test)]
    pub(crate) fn place(&self) -> usize {
        self.open(&SEAL).0
    }
}
