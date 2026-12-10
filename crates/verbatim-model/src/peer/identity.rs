//! Which object an event or a read is about.

use super::batch::{Known, Malformed};
use super::failure::AppFailure;
use super::read::PropertyReads;
use super::tell::ElementKey;
use crate::property::{PropertyId, PropertyValue, RuntimeId};
use crate::request::{HeldIds, MsaaIds};

/// Which object an event or a read is about. An object that nothing tells
/// from another has none, and two identities are compared only with
/// [`Identity::is`], so that two such objects are never taken for one:
///
/// ```
/// use verbatim_model::peer::step::Found;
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
/// use verbatim_model::peer::step::Found;
///
/// fn same<S>(one: &Found<S>, other: &Found<S>) -> bool {
///     one.identity == other.identity
/// }
/// ```
#[derive(Clone, Debug)]
pub struct Identity(Which);

#[derive(Clone, Debug)]
enum Which {
    /// An element of UI Automation's.
    Element(ElementKey),
    /// An MSAA object.
    Object {
        ids: MsaaIds,
        /// The child id its reader holds it by, `None` from an event.
        held_child: Option<i32>,
    },
}

impl Identity {
    /// The properties a node's identity is read from.
    pub(super) const PROPERTIES: [PropertyId; 2] = [PropertyId::RuntimeId, PropertyId::MsaaAddress];

    /// The element with this runtime id, `None` for an empty one.
    pub(super) fn element(runtime_id: RuntimeId) -> Option<Self> {
        ElementKey::of(runtime_id).map(|key| Self(Which::Element(key)))
    }

    /// The MSAA object an event names.
    pub(super) const fn object(ids: MsaaIds) -> Self {
        Self(Which::Object {
            ids,
            held_child: None,
        })
    }

    /// Takes a node's identity out of the values read of it.
    ///
    /// # Errors
    ///
    /// [`Malformed::Properties`] unless `values` answer both of its
    /// properties.
    pub(super) fn take(values: &mut PropertyReads) -> Result<Option<Self>, Malformed> {
        let [runtime_id, held] = Self::PROPERTIES.map(|id| {
            let place = values.0.iter().position(|answer| answer.id == id);
            place.map(|place| values.0.remove(place).value)
        });
        // A failed read gives no identity, as none does: a node whose
        // runtime id could not be read is told from no other, as a value
        // read as empty is.
        let element = match runtime_id {
            Some(Ok(Some(PropertyValue::RuntimeId(id)))) => Self::element(id),
            Some(
                Ok(None) | Err(AppFailure::TimedOut | AppFailure::Unreadable | AppFailure::Code(_)),
            ) => None,
            _ => return Err(Malformed::Properties),
        };
        let object = match held {
            Some(Ok(Some(PropertyValue::MsaaAddress(HeldIds { event, held_child })))) => {
                event.map(|ids| {
                    let held_child = Some(held_child);
                    Self(Which::Object { ids, held_child })
                })
            }
            Some(
                Ok(None) | Err(AppFailure::TimedOut | AppFailure::Unreadable | AppFailure::Code(_)),
            ) => None,
            _ => return Err(Malformed::Properties),
        };
        Ok(element.or(object))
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
    pub const fn msaa_ids(&self) -> Option<MsaaIds> {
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
