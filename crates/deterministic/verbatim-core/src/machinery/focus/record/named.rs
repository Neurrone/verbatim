//! Which control of the focus ancestry an MSAA event is about, by the ids it
//! names.

use verbatim_model::objects::EventIds;
use verbatim_protocol::peer::Identity;

use super::FocusView;
use super::kept_facts::Place;
use crate::machinery::commands_and_events::commands::AncestryNode;

impl FocusView<'_> {
    /// The control of the live ancestry that an MSAA event of the ids `ids` is
    /// about, by the object NVDA's `liveNVDAObjectTable` finds: the focus,
    /// which an event is sent to whenever it equals it
    /// (`IAccessibleHandler/__init__.py` 681 to 691); then the newest control made with
    /// the ids, if that is an ancestor. None for one with no node to read.
    pub(in crate::machinery) fn named_by(self, ids: EventIds) -> Option<AncestryNode> {
        let ancestry = self.focus.now.as_ref()?;
        let identity = self
            .controls
            .read(&ancestry.focus)
            .control()
            .identity
            .as_ref();
        if identity.and_then(Identity::event_ids) == Some(ids) {
            return self.node().map(|node| AncestryNode::Focus(node.handle()));
        }
        let newest = self.controls.made_with(ids)?;
        let mut above = (1..).zip(ancestry.held().skip(1));
        let (place, held) = above.find(|(_, held)| held.number() == newest)?;
        let found = self.controls.read(held).node().is_some();
        found.then(|| AncestryNode::Ancestor(self.stamp(Place(place))))
    }
}
