//! The tell: an event a reader heard, as an item of the follow it was heard
//! under (`docs/design/rewrite/design.md`, "Items").

use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};
use verbatim_names_ids::NamesIds;

use super::identity::Identity;
use super::ids::{IdRef, Node, Token, names_no_ids};
use super::message::Time;
use super::program::ProcessKey;
use crate::WindowHandle;
use crate::event_kind::{EventKind, Merge};
use crate::property::{PropertyId, PropertyValues, RuntimeId};
use crate::request::{MsaaIds, Probe};
use crate::tell::{Payload, Read, TellWindow};

/// An event a reader heard.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Tell {
    /// What happened.
    pub kind: EventKind,
    /// The program that serves the object, as the reader's record of its
    /// process names it.
    pub process: ProcessKey,
    /// The thread that raised it, when one is known.
    pub thread: Option<NonZeroU32>,
    /// When the reader received it.
    pub at: Time,
    /// The object it names.
    pub object: Told,
    /// The values cached with it.
    pub cached: PropertyValues,
    /// What its kind brings beyond them.
    pub payload: Payload,
    /// The window it is judged by, with the facts it is judged on.
    pub window: TellWindow,
    /// What the listener found at delivery, for an event it checks.
    pub checked: Option<Checked>,
}

/// The object a tell names.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum Told {
    /// An element the reader keeps.
    Element {
        /// It.
        token: IdRef<Token>,
        /// Its runtime id.
        runtime_id: RuntimeId,
    },
    /// An element the reader keeps nothing for.
    Followed {
        /// Its runtime id.
        runtime_id: RuntimeId,
    },
    /// The node a follow follows.
    Node(IdRef<Node>),
    /// An MSAA object.
    Msaa(MsaaIds),
}

/// What a waiting event and a newer one that replaces it share. The readers
/// and Core's queue merge by it alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeKey {
    kind: EventKind,
    property: Option<PropertyId>,
    of: Merged,
}

/// What events are merged by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Merged {
    /// An element, made only by [`Merged::element`].
    Element(ElementKey),
    /// An MSAA object.
    Object(MsaaIds),
    /// The one node of their follow.
    Node,
    /// A window.
    Window(WindowHandle),
}

/// An element's runtime id, never empty: an element with an empty one is
/// told from no other, so its events are never merged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElementKey(RuntimeId);

impl Merged {
    /// The element with `runtime_id`, `None` for an empty one, which nothing
    /// merges by.
    #[must_use]
    pub fn element(runtime_id: RuntimeId) -> Option<Self> {
        (!runtime_id.0.is_empty()).then_some(Self::Element(ElementKey(runtime_id)))
    }
}

impl EventKind {
    /// The key of an event of this kind, `None` for one never merged.
    #[must_use]
    pub fn merge_key(self, payload: &Payload, of: Merged) -> Option<MergeKey> {
        let of = match (self.entry().merge, of) {
            (Merge::Never, _) => return None,
            (Merge::Window, Merged::Object(ids)) => Merged::Window(ids.window),
            (Merge::Object | Merge::Window, of) => of,
        };
        let property = match payload {
            Payload::PropertyChanged { property, .. } => Some(*property),
            _ => None,
        };
        Some(MergeKey {
            kind: self,
            property,
            of,
        })
    }
}

impl Tell {
    /// The program its elements are of.
    #[must_use]
    pub const fn program(&self) -> ProcessKey {
        self.process
    }

    /// Which object it is about, `None` when nothing tells it from another,
    /// and for a followed node, which its follow names.
    #[must_use]
    pub fn identity(&self) -> Option<Identity> {
        match &self.object {
            Told::Element { runtime_id, .. } | Told::Followed { runtime_id } => {
                Identity::element(runtime_id.clone())
            }
            Told::Msaa(ids) => Some(Identity::object(*ids)),
            Told::Node(_) => None,
        }
    }

    /// The event's key, `None` for one never merged, and for an element
    /// with an empty runtime id.
    #[must_use]
    pub fn merge_key(&self) -> Option<MergeKey> {
        let of = match &self.object {
            Told::Element { runtime_id, .. } | Told::Followed { runtime_id } => {
                Merged::element(runtime_id.clone())?
            }
            Told::Msaa(ids) => Merged::Object(*ids),
            Told::Node(_) => Merged::Node,
        };
        self.kind.merge_key(&self.payload, of)
    }
}

/// What the listener found at an event's delivery, by the calls NVDA's
/// handler for it makes.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Checked {
    /// The provider probe of its nearest window, when one was needed.
    pub probe: Option<Probe>,
    /// Whether the element has the keyboard focus, when read.
    pub keyboard_focus: Option<Read<bool>>,
    /// Of the elements kept with the event's runtime id.
    pub kept: Kept,
    /// Whether it has a previous sibling, when read.
    pub previous_sibling: Option<Read<bool>>,
}

/// For each element the listener keeps with an event's runtime id, whether it
/// still has the keyboard focus. Some came with other events than a focus, and
/// a runtime id can be used again, so each answers for itself alone.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Kept(Vec<(IdRef<Token>, Read<bool>)>);

impl Kept {
    /// Whether `element` still has the keyboard focus; `None` for one not
    /// among them.
    #[must_use]
    pub fn of(&self, element: &IdRef<Token>) -> Option<Read<bool>> {
        let mut kept = self.0.iter();
        kept.find_map(|(each, focused)| each.is(element).then_some(*focused))
    }
}

impl FromIterator<(IdRef<Token>, Read<bool>)> for Kept {
    fn from_iter<T: IntoIterator<Item = (IdRef<Token>, Read<bool>)>>(kept: T) -> Self {
        Self(kept.into_iter().collect())
    }
}

names_no_ids!(Time, Read<bool>);
