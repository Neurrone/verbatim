//! Which object an event or a read is about.

use super::batch::{Known, Malformed};
use super::read::{PropertyReads, Reading};
use super::reference::ReaderNodeRef;
use verbatim_model::objects::{ElementKey, EventIds, HeldIds, MsaaIds};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_windows_calls::failure::AppFailure;

/// Which object an event or a read is about. An object that nothing tells
/// from another has none, and two identities are compared only with
/// [`Identity::is`], so that two such objects are never taken for one:
///
/// ```
/// use verbatim_protocol::peer::step::Found;
///
/// fn same<S>(one: &Found<S>, other: &Found<S>) -> bool {
///     match (&one.identity, &other.identity) {
///         (Some(one), Some(other)) => one.is(other),
///         _ => false,
///     }
/// }
/// ```
///
/// ```compile_fail
/// use verbatim_protocol::peer::step::Found;
///
/// fn same<S>(one: &Found<S>, other: &Found<S>) -> bool {
///     one.identity == other.identity
/// }
/// ```
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Identity(Which);

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
enum Which {
    /// An element of UI Automation's.
    Element(ElementKey),
    /// An MSAA object.
    Object {
        ids: EventIds,
        /// The child id its reader holds it by, `None` from an event.
        held_child: Option<i32>,
    },
}

impl Identity {
    /// The properties a node's identity is read from.
    pub(super) const PROPERTIES: [PropertyId; 2] = [PropertyId::RuntimeId, PropertyId::MsaaAddress];

    /// The element with this runtime id.
    pub(super) const fn element(runtime_id: ElementKey) -> Self {
        Self(Which::Element(runtime_id))
    }

    /// The MSAA object an event names.
    pub(super) const fn object(ids: MsaaIds) -> Self {
        Self(Which::Object {
            ids: ids.event_ids(),
            held_child: None,
        })
    }

    /// Takes `node`'s identity out of the values read of it: which of its
    /// properties gives it follows from the API its reference names, so
    /// that an identity's kind is the reference's, never held beside it. A
    /// UI Automation element is told by its runtime id, an MSAA object by
    /// its address, and a plain window by neither; the property of another
    /// API is not asked of it.
    ///
    /// # Errors
    ///
    /// [`Malformed::Properties`] unless `values` answer its API's property,
    /// and no other's.
    pub(super) fn take(
        node: &ReaderNodeRef,
        values: &mut PropertyReads,
    ) -> Result<Option<Self>, Malformed> {
        let [runtime_id, held] = Self::PROPERTIES.map(|id| {
            let place = values.0.iter().position(|answer| answer.id == id);
            place.map(|place| values.0.remove(place).value)
        });
        Ok(match (node, runtime_id, held) {
            (ReaderNodeRef::Uia(_), runtime_id @ Some(_), None) => match Self::read(runtime_id)? {
                Some(PropertyValue::RuntimeId(id)) => ElementKey::of(id).map(Self::element),
                Some(_) => return Err(Malformed::Properties),
                None => None,
            },
            (ReaderNodeRef::Msaa(_), None, held @ Some(_)) => match Self::read(held)? {
                Some(PropertyValue::MsaaAddress(HeldIds { event, held_child })) => {
                    event.map(|ids| {
                        let held_child = Some(held_child);
                        Self(Which::Object { ids, held_child })
                    })
                }
                Some(_) => return Err(Malformed::Properties),
                None => None,
            },
            (ReaderNodeRef::Window(_), None, None) => None,
            (ReaderNodeRef::Uia(_) | ReaderNodeRef::Msaa(_) | ReaderNodeRef::Window(_), _, _) => {
                return Err(Malformed::Properties);
            }
        })
    }

    /// The value an identity's property read gives. A failed read gives
    /// none, as none does: a node whose identity could not be read is told
    /// from no other, as a value read as empty is.
    fn read(answered: Option<Reading>) -> Result<Option<PropertyValue>, Malformed> {
        match answered {
            Some(Ok(value)) => Ok(value),
            Some(Err(AppFailure::TimedOut | AppFailure::Unreadable | AppFailure::Code(_))) => {
                Ok(None)
            }
            None => Err(Malformed::Properties),
        }
    }

    /// Whether both are the same object, as NVDA compares them
    /// (`compareElements` in `UIAHandler/__init__.py`, and
    /// `liveNVDAObjectTable` in `IAccessibleHandler/__init__.py`).
    ///
    /// "No" is not final for an MSAA object, which can be reached by other
    /// ids: NVDA then compares by calls (`processGenericWinEvent`), as
    /// [`step::IsOneOf`](super::step::IsOneOf) does.
    ///
    /// A classic control's UI Automation event names an element, while its node
    /// is an MSAA object, so this answers no. NVDA ignores that event
    /// (`isNativeUIAElement`).
    ///
    /// This is not the test for a repeated focus event, which is:
    ///
    /// - For an MSAA object, [`Identity::repeats`].
    /// - For an element, that the event's
    ///   [`Checked::kept`](super::Checked::kept) answers
    ///   `Some(Read::Answered(true))` [of](super::Kept::of) the token of the
    ///   last focus accepted: its element still has the focus
    ///   (`HandleFocusChangedEvent` in `UIAHandler/__init__.py`).
    #[must_use]
    pub fn is(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Which::Element(one), Which::Element(other)) => one == other,
            (Which::Object { ids: one, .. }, Which::Object { ids: other, .. }) => one == other,
            _ => false,
        }
    }

    /// Whether a focus event on this MSAA object repeats the last focus
    /// accepted, whose identity is as it was read
    /// ([`Found::identity`](super::step::Found::identity)), not as its event
    /// gave it. A list gives a deleted item's child id to the next item, so
    /// a last focus held by a child id is never repeated
    /// (`isDuplicateIAccessibleEvent` in
    /// `NVDAObjects/IAccessible/__init__.py`). For an element it answers no:
    /// [`Identity::is`] names its test.
    #[must_use]
    pub fn repeats(&self, last: &Self) -> bool {
        match last.0 {
            Which::Object {
                held_child: Some(child),
                ..
            } => child <= 0 && self.is(last),
            Which::Element(_) | Which::Object { .. } => false,
        }
    }

    /// An MSAA object's ids: those its event named, or the address it was
    /// read at; `None` for an element.
    #[must_use]
    pub const fn event_ids(&self) -> Option<EventIds> {
        match self.0 {
            Which::Object { ids, .. } => Some(ids),
            Which::Element(_) => None,
        }
    }

    /// The object as a walk up the tree stops at it, `None` for an MSAA
    /// object, which a walk meets by its node.
    #[must_use]
    pub fn known(&self) -> Option<Known> {
        match &self.0 {
            Which::Element(key) => Some(Known::Runtime(key.runtime_id().clone())),
            Which::Object { .. } => None,
        }
    }
}
