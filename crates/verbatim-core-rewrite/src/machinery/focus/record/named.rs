//! Which control of the focus ancestry an MSAA event is about, by the ids it
//! names, and what a change's read reaches it by.

use verbatim_model::objects::EventIds;
use verbatim_model::{Role, State, StateSet};
use verbatim_protocol::peer::{Identity, NodeApi, NodeRef};

use super::ancestry::AncestryEntry;
use super::kept_facts::Place;
use super::{Focus, Kept, Now, Reach};
use crate::machinery::as_of::AsOf;
use crate::machinery::commands::AncestryNode;
use crate::machinery::failure::OrEmpty as _;
use crate::machinery::foreground::Foreground;
use crate::objects::behaviours::Is;

impl Focus {
    /// The control of the live ancestry that an MSAA event of the ids `ids` is
    /// about, by the object NVDA's `liveNVDAObjectTable` finds: the focus,
    /// which an event is sent to whenever it equals it
    /// (`IAccessibleHandler/__init__.py` 681 to 691); then none for the
    /// foreground object, made after the ancestors, in whose place it is
    /// found (`eventHandler.py` 403, `NVDAObjects/IAccessible/__init__.py`
    /// 861); then the nearest ancestor of the ids, unless a later focus's walk
    /// met it ([`AncestryEntry::met_again`]). None for one with no node to read.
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
        if foreground.is_named_by(ids) {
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

    /// Whether the committed focus is a text read through MSAA that is not yet
    /// an edit field here, so that a change of its value is one of its text:
    /// `IAccessible2`'s, by its role or its editable state
    /// (`NVDAObjects/IAccessible/__init__.py` 595 to 597, whose
    /// `event_valueChange`, 2019 to 2023, says nothing), and any other of the
    /// edit field's role.
    // TODO(port): both as edit fields; and an MSAA edit field with neither
    // `IAccessible2` nor a caret of its own (`UnidentifiedEdit`), whose value
    // NVDA says.
    pub(in crate::machinery) fn is_unported_text(&self) -> bool {
        self.ancestry().is_some_and(|ancestry| {
            let focus = ancestry.focus();
            let ia2 = focus.api == NodeApi::Ia2;
            let editable = |states: &StateSet| states.contains(State::Editable);
            !focus.composed.has(Is::EditableText)
                && (ia2 || focus.api == NodeApi::Msaa)
                && (focus.read.role().or_empty() == Some(&Role::EditableText)
                    || (ia2 && focus.read.states().or_empty().is_some_and(editable)))
        })
    }

    /// The API that the ancestry entry `at` was read through, and its node when
    /// one is kept, while its commit is held.
    pub(in crate::machinery) fn reached_at(
        &self,
        at: &AsOf<Self, Place>,
    ) -> Option<(NodeApi, Option<NodeRef>)> {
        Some((self.entry(at)?.api, self.node_at(at)))
    }
}
