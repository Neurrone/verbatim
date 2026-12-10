//! The tell: an event a reader heard, as an item of the follow it was heard
//! under (`docs/design/rewrite/design.md`, "Items").

use serde::{Deserialize, Serialize};
use verbatim_names_ids::NamesIds;

use super::failure::NoAnswer;
use super::identity::Identity;
use super::ids::{IdRef, Node, Token, names_no_ids};
use super::message::{Time, Worked};
use super::program::ProcessKey;
use super::read::{PropertyReads, Reading};
use super::window::TellWindow;
use crate::event_kind::{EventKind, Merge};
use crate::property::{PropertyId, RuntimeId};
use crate::request::{MsaaIds, Probe};
use crate::{NotificationKind, NotificationProcessing, Percent, WindowHandle};

/// An event a reader heard.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Tell {
    /// What happened.
    pub kind: EventKind,
    /// The program that serves the object, as the reader's record of its
    /// process names it.
    pub process: ProcessKey,
    /// When the reader received it.
    pub at: Time,
    /// The object it names.
    pub object: Told,
    /// The values cached with it.
    pub cached: PropertyReads,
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
/// told from no other, so it has no identity and its events are never
/// merged. The one parse of the rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RuntimeId", into = "RuntimeId")]
pub struct ElementKey(RuntimeId);

impl TryFrom<RuntimeId> for ElementKey {
    type Error = &'static str;

    fn try_from(runtime_id: RuntimeId) -> Result<Self, Self::Error> {
        Self::of(runtime_id).ok_or("an empty runtime id is no element's key")
    }
}

impl From<ElementKey> for RuntimeId {
    fn from(key: ElementKey) -> Self {
        key.0
    }
}

impl ElementKey {
    /// The key of `runtime_id`, `None` for an empty one.
    #[must_use]
    pub fn of(runtime_id: RuntimeId) -> Option<Self> {
        (!runtime_id.0.is_empty()).then_some(Self(runtime_id))
    }

    /// Its runtime id.
    #[must_use]
    pub const fn runtime_id(&self) -> &RuntimeId {
        &self.0
    }
}

impl Merged {
    /// The element with `runtime_id`, `None` for an empty one, which nothing
    /// merges by.
    #[must_use]
    pub fn element(runtime_id: RuntimeId) -> Option<Self> {
        ElementKey::of(runtime_id).map(Self::Element)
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
            Payload::None
            | Payload::Notification { .. }
            | Payload::Progress { .. }
            | Payload::DesktopSwitch { .. } => None,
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
    /// Whether the element has the keyboard focus, when read, or why the
    /// read has no answer.
    pub keyboard_focus: Option<Result<bool, NoAnswer>>,
    /// Of the elements kept with the event's runtime id.
    pub kept: Kept,
    /// The one worker job that made the calls
    /// (`docs/design/logging-latency.md`, section 5).
    pub worked: Worked,
}

/// For each element the listener keeps with an event's runtime id, whether it
/// still has the keyboard focus. Some came with other events than a focus, and
/// a runtime id can be used again, so each answers for itself alone.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Kept(Vec<(IdRef<Token>, Result<bool, NoAnswer>)>);

impl Kept {
    /// Whether `element` still has the keyboard focus, or why its read has
    /// no answer; `None` for one not among them.
    #[must_use]
    pub fn of(&self, element: &IdRef<Token>) -> Option<Result<bool, NoAnswer>> {
        let mut kept = self.0.iter();
        kept.find_map(|(each, focused)| each.is(element).then_some(*focused))
    }
}

impl FromIterator<(IdRef<Token>, Result<bool, NoAnswer>)> for Kept {
    fn from_iter<T: IntoIterator<Item = (IdRef<Token>, Result<bool, NoAnswer>)>>(kept: T) -> Self {
        Self(kept.into_iter().collect())
    }
}

/// What a kind of event brings beyond its object and cached properties.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Payload {
    /// Nothing more.
    None,
    /// A property changed, to the value it carries.
    PropertyChanged {
        /// The property.
        property: PropertyId,
        /// Its new value, `Ok(None)` when it has none, or why its read
        /// failed.
        value: Reading,
    },
    /// A UI Automation notification.
    Notification {
        /// Its text.
        text: String,
        /// Its kind.
        kind: NotificationKind,
        /// How it asks to be processed.
        processing: NotificationProcessing,
        /// Its activity id.
        activity: String,
    },
    /// A UI Automation progress bar's range value changed, as its event's
    /// cache gave it: parsed once by the listener's callback, which tells
    /// only an on-screen progress bar whose range is a number.
    Progress {
        /// Its percentage.
        percent: Percent,
        /// The centre of its rectangle, by which its last percentage is
        /// kept; (0, 0) when it reports none.
        place: (i32, i32),
    },
    /// The input desktop changed.
    DesktopSwitch {
        /// Whether the new input desktop can be opened: the user's, not a
        /// secure one.
        input_desktop_open: bool,
    },
}

names_no_ids!(Time, Payload, Worked);
