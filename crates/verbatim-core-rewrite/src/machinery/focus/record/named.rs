//! Which control of the focus ancestry an MSAA event is about, by the ids it
//! names, and what a change's read reaches it by.

use verbatim_model::objects::EventIds;
use verbatim_protocol::peer::{Identity, NodeApi};

use super::ancestry::AncestryEntry;
use super::kept_facts::Place;
use super::{Focus, Kept, Now, Reach};
use crate::machinery::as_of::AsOf;
use crate::machinery::commands::AncestryNode;
use crate::machinery::control::{ControlRef, Reached};
use crate::machinery::foreground::Foreground;

impl Focus {
    /// The control of the live ancestry that an MSAA event of the ids `ids` is
    /// about, by the object NVDA's `liveNVDAObjectTable` finds: the focus,
    /// which an event is sent to whenever it equals it
    /// (`IAccessibleHandler/__init__.py` 681 to 691); then none for the
    /// foreground object when it was read, made after the ancestors, in whose
    /// place it is found (`eventHandler.py` 403,
    /// `NVDAObjects/IAccessible/__init__.py` 861), while the ancestor NVDA falls
    /// back to (406 to 408) is itself found; then the nearest ancestor of the
    /// ids, unless a later focus's walk met it ([`AncestryEntry::met_again`]).
    /// None for one with no node to read.
    pub(in crate::machinery) fn named_by(
        &self,
        ids: EventIds,
        foreground: &Foreground,
    ) -> Option<AncestryNode> {
        let Now::Live(live) = &self.now else {
            return None;
        };
        let named = |entry: &AncestryEntry| {
            let own = entry.identity.as_ref();
            own.and_then(Identity::event_ids) == Some(ids)
        };
        if named(&live.ancestry.focus) {
            return matches!(live.reach, Reach::Watched { .. })
                .then(|| self.handle())
                .flatten()
                .map(AncestryNode::Focus);
        }
        if foreground.hides_ancestor(ids) {
            return None;
        }
        let mut ancestors = (1..).zip(&live.ancestry.ancestors);
        match ancestors.find(|(_, (entry, _))| named(entry))? {
            (place, (entry, Kept::Node(_))) if !entry.met_again => {
                Some(AncestryNode::Ancestor(self.stamp(Place(place))))
            }
            (_, (_, Kept::Node(_) | Kept::Unkept)) => None,
        }
    }

    /// Whether the committed focus is a text that is not yet an edit field here
    /// ([`AncestryEntry::unported_text`]), so that a change of its value is one
    /// of its text, and says nothing.
    pub(in crate::machinery) fn is_unported_text(&self) -> bool {
        self.ancestry()
            .is_some_and(|ancestry| ancestry.focus().unported_text)
    }

    /// The API that the ancestry entry `at` was read through, and its control,
    /// while its commit is held.
    pub(in crate::machinery) fn reached_at(
        &self,
        at: &AsOf<Self, Place>,
    ) -> Option<(NodeApi, ControlRef<Reached>)> {
        Some((self.entry(at)?.api, self.control_at(at)?))
    }
}
