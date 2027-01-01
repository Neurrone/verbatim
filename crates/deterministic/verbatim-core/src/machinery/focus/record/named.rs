//! Which control of the focus ancestry an MSAA event is about, by the ids it
//! names.

use verbatim_model::objects::EventIds;
use verbatim_protocol::peer::Identity;

use super::Focus;
use super::ancestry::AncestryEntry;
use super::kept_facts::Place;
use crate::machinery::commands_and_events::commands::AncestryNode;
use crate::machinery::focus::foreground_object::Foreground;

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
        let ancestry = self.now.as_ref()?;
        let named = |entry: &AncestryEntry| {
            let own = entry.control.identity.as_ref();
            own.and_then(Identity::event_ids) == Some(ids)
        };
        if named(&ancestry.focus) {
            return self.node().map(|node| AncestryNode::Focus(node.handle()));
        }
        if foreground.hides_ancestor(ids) {
            return None;
        }
        let mut above = (1..).zip(ancestry.entries().skip(1));
        let (place, entry) = above.find(|(_, entry)| named(entry))?;
        let found = ancestry.node(place).is_some() && !entry.met_again;
        found.then(|| AncestryNode::Ancestor(self.stamp(Place(place))))
    }
}
