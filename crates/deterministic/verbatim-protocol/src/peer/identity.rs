//! Which object an event or a read is about.

use super::batch::{Known, Malformed};
use super::program::NonEmpty;
use super::read::{PropertyReads, Reading};
use super::reference::{ReaderMsaaNodeRef, ReaderNodeRef};
use std::num::NonZeroI32;
use verbatim_model::WindowHandle;
use verbatim_model::objects::{
    CHILDID_SELF, ElementKey, EventIds, HeldIds, Ia2Key, MsaaIds, objid,
};
use verbatim_model::property::{OF_IDENTITY, PropertyValue};
use verbatim_windows_calls::failure::AppFailure;

/// Which object an event or a read is about. An object whose identity could not be
/// read, or that nothing tells from another, has none, and is the same as no
/// other: what may have none is compared by [`Identity::same`].
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Identity(Which);

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
enum Which {
    /// An element of UI Automation's.
    Element(ElementKey),
    /// An `IAccessible2` object with a unique id.
    Ia2 {
        /// Its window, within which the id is its own.
        window: WindowHandle,
        unique_id: NonZeroI32,
        /// Those that made it, or, for one reached from another object, its
        /// window's client object and its unique id, which its own events
        /// name (`NVDAObjects/IAccessible/__init__.py` 829 to 838).
        ids: EventIds,
        /// The child id its reader holds it by.
        held_child: i32,
    },
    /// An `IAccessible2` object with no unique id, told from others in its
    /// window by its event ids.
    Unnumbered {
        window: WindowHandle,
        ids: EventIds,
        /// The child id its reader holds it by.
        held_child: i32,
    },
    /// Any other MSAA object.
    Object {
        ids: EventIds,
        /// The child id its reader holds it by, `None` from an event.
        held_child: Option<i32>,
    },
    /// A plain window, told by its handle alone (`Window._isEqual`,
    /// `NVDAObjects/window/__init__.py` 187 to 188).
    Window(WindowHandle),
}

/// A part of an [`Identity`] to look it up by: two that are the same object share one
/// of their [keys](Identity::keys) at least, and two that share one may be different.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum IdentityKey {
    /// An element's runtime id.
    Element(ElementKey),
    /// The ids an MSAA object's events name it by.
    Events(EventIds),
    /// An `IAccessible2` object's window and its unique id there.
    Unique(WindowHandle, NonZeroI32),
    /// A plain window.
    Window(WindowHandle),
}

impl Identity {
    /// The element with this runtime id.
    pub(super) const fn element(runtime_id: ElementKey) -> Self {
        Self(Which::Element(runtime_id))
    }

    /// The plain window `handle` names, for a test: any other is read
    /// ([`Self::take`]).
    #[cfg(any(test, feature = "fixtures"))]
    #[must_use]
    pub const fn window(handle: WindowHandle) -> Self {
        Self(Which::Window(handle))
    }

    /// The MSAA object an event names, for what holds the event's ids alone. A
    /// feature's file that names it fails the sealing check
    /// (`xtask/src/sealing.rs`).
    #[must_use]
    pub const fn object(ids: MsaaIds) -> Self {
        Self(Which::Object {
            ids: ids.event_ids(),
            held_child: None,
        })
    }

    /// Takes `node`'s identity out of the values read of it: which of its
    /// properties gives it follows from the API its reference names, so
    /// that an identity's kind is the reference's, never held beside it. A
    /// UI Automation element is told by its runtime id, an MSAA object by
    /// its address and an `IAccessible2` one by its unique id too, and a plain
    /// window by its handle, which is no property; the property of another API is
    /// not asked of it.
    ///
    /// # Errors
    ///
    /// [`Malformed::Properties`] unless `values` answer its API's property,
    /// and no other's.
    pub(super) fn take(
        node: &ReaderNodeRef,
        values: &mut PropertyReads,
    ) -> Result<Option<Self>, Malformed> {
        let [runtime_id, held, unique_id] = OF_IDENTITY.map(|id| {
            let place = values.0.iter().position(|answer| answer.id == id);
            place.map(|place| values.0.remove(place).value)
        });
        let ia2 = matches!(node, ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Ia2(_)));
        if ia2 != unique_id.is_some() {
            return Err(Malformed::Properties);
        }
        let unique_id = match unique_id.map(|read| Self::read(Some(read))) {
            Some(read) => match read? {
                Some(PropertyValue::Integer(id)) => NonZeroI32::new(id),
                Some(_) => return Err(Malformed::Properties),
                None => None,
            },
            None => None,
        };
        let window = node.window().map(|window| window.handle).filter(|_| ia2);
        Ok(match (node, runtime_id, held) {
            (ReaderNodeRef::Uia(_), runtime_id @ Some(_), None) => match Self::read(runtime_id)? {
                Some(PropertyValue::RuntimeId(id)) => ElementKey::of(id).map(Self::element),
                Some(_) => return Err(Malformed::Properties),
                None => None,
            },
            (ReaderNodeRef::Msaa(_), None, held @ Some(_)) => match Self::read(held)? {
                Some(PropertyValue::MsaaAddress(HeldIds { event, held_child })) => {
                    match (window, unique_id, event) {
                        (Some(window), Some(unique_id), ids) => Some(Which::Ia2 {
                            window,
                            unique_id,
                            ids: ids.unwrap_or_else(|| {
                                let (object, child) = (objid::CLIENT, unique_id.get());
                                let ids = MsaaIds {
                                    window,
                                    object,
                                    child,
                                };
                                ids.event_ids()
                            }),
                            held_child,
                        }),
                        (Some(window), None, Some(ids)) => Some(Which::Unnumbered {
                            window,
                            ids,
                            held_child,
                        }),
                        (None, _, Some(ids)) => Some(Which::Object {
                            ids,
                            held_child: Some(held_child),
                        }),
                        // An `IAccessible2` object reached from another whose
                        // unique id is 0 or unread has no identity: NVDA's
                        // ids for it, child 0, would make every such object
                        // of one window the same.
                        (_, _, None) => None,
                    }
                    .map(Self)
                }
                Some(_) => return Err(Malformed::Properties),
                None => None,
            },
            (ReaderNodeRef::Window(node), None, None) => node
                .window()
                .map(|window| Self(Which::Window(window.handle))),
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

    /// Whether `one` and `other` are both known, and the same object by [`Self::is`].
    #[must_use]
    pub fn same(one: Option<&Self>, other: Option<&Self>) -> bool {
        one.zip(other).is_some_and(|(one, other)| one.is(other))
    }

    /// Whether both are the same object, as NVDA compares them
    /// (`compareElements` in `UIAHandler/__init__.py`, and
    /// `liveNVDAObjectTable` in `IAccessibleHandler/__init__.py`).
    ///
    /// Two `IAccessible2` objects are told apart by [`Ia2Key::same`], whatever
    /// ids reached them, and by their event ids where it does not say.
    ///
    /// "No" is not final for another MSAA object, which can be reached by other
    /// ids: NVDA then compares by calls (`processGenericWinEvent`), as
    /// [`step::IsOneOf`](super::step::IsOneOf) does.
    ///
    /// A classic control's UI Automation event names an element, while its node
    /// is an MSAA object, so this answers no. NVDA ignores that event
    /// (`isNativeUIAElement`).
    ///
    /// This is not the test for a repeated focus event, which is:
    ///
    /// - For an MSAA object, [`Identity::repeats`], or
    ///   [`Identity::may_repeat_item`] and what both read as.
    /// - For an element, that the event's
    ///   [`Checked::kept`](super::Checked::kept) answers
    ///   `Some(Read::Answered(true))` [of](super::Kept::of) the token of the
    ///   last focus accepted: its element still has the focus
    ///   (`HandleFocusChangedEvent` in `UIAHandler/__init__.py`).
    #[must_use]
    pub fn is(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Which::Element(one), Which::Element(other)) => one == other,
            (Which::Window(one), Which::Window(other)) => one == other,
            _ => (self.ia2().zip(other.ia2()))
                .and_then(|(one, other)| one.same(other))
                .unwrap_or_else(|| self.has_ids_of(other)),
        }
    }

    /// What to look it up by: each thing that alone can make it the
    /// [same](Self::is) as another.
    #[must_use]
    pub fn keys(&self) -> NonEmpty<IdentityKey> {
        match &self.0 {
            Which::Element(key) => NonEmpty::one(IdentityKey::Element(key.clone())),
            Which::Window(window) => NonEmpty::one(IdentityKey::Window(*window)),
            Which::Object { ids, .. } | Which::Unnumbered { ids, .. } => {
                NonEmpty::one(IdentityKey::Events(*ids))
            }
            Which::Ia2 {
                window,
                unique_id,
                ids,
                ..
            } => NonEmpty::of(
                IdentityKey::Unique(*window, *unique_id),
                [IdentityKey::Events(*ids)],
            ),
        }
    }

    /// What tells an `IAccessible2` object from another, `None` for anything
    /// else and for an event, which does not say what its object is.
    const fn ia2(&self) -> Option<Ia2Key> {
        let (window, unique_id) = match self.0 {
            Which::Ia2 {
                window, unique_id, ..
            } => (window, Some(unique_id)),
            Which::Unnumbered { window, .. } => (window, None),
            Which::Element(_) | Which::Object { .. } | Which::Window(_) => return None,
        };
        Some(Ia2Key { window, unique_id })
    }

    /// Whether both are MSAA objects with the same event ids.
    fn has_ids_of(&self, other: &Self) -> bool {
        self.event_ids()
            .is_some_and(|ids| other.event_ids() == Some(ids))
    }

    /// Whether a focus event on this MSAA object repeats the last focus
    /// accepted, whose identity is as it was read
    /// ([`Found::identity`](super::step::Found::identity)), not as its event
    /// gave it. A list gives a deleted item's child id to the next item, so
    /// a last focus held by a child id is never repeated
    /// (`isDuplicateIAccessibleEvent` in
    /// `NVDAObjects/IAccessible/__init__.py`). For an element it answers no:
    /// [`Identity::is`] names its test. A plain window repeats none.
    #[must_use]
    pub fn repeats(&self, last: &Self) -> bool {
        last.held_child().is_some_and(|child| child <= 0) && self.has_ids_of(last)
    }

    /// Whether a focus event on this MSAA object is at the ids of the last focus
    /// accepted where [`Identity::repeats`] cannot tell: that one is held by a
    /// child id, which may since be another item's, so what both read as
    /// decides.
    #[must_use]
    pub fn may_repeat_item(&self, last: &Self) -> bool {
        last.held_child().is_some_and(|child| child > 0) && self.has_ids_of(last)
    }

    /// Whether it is an MSAA object that its parent answers for, by a child id other than
    /// 0, as its reader holds it. One that an event alone named is not known to be.
    #[must_use]
    pub fn is_simple_child(&self) -> bool {
        self.held_child().is_some_and(|child| child != CHILDID_SELF)
    }

    /// The child id its reader holds an MSAA object by, `None` for one an event
    /// alone named and for anything else.
    const fn held_child(&self) -> Option<i32> {
        match self.0 {
            Which::Object { held_child, .. } => held_child,
            Which::Ia2 { held_child, .. } | Which::Unnumbered { held_child, .. } => {
                Some(held_child)
            }
            Which::Element(_) | Which::Window(_) => None,
        }
    }

    /// An MSAA object's ids: those its event named, or the address it was
    /// read at; `None` for an element or a plain window.
    #[must_use]
    pub const fn event_ids(&self) -> Option<EventIds> {
        match self.0 {
            Which::Ia2 { ids, .. } | Which::Object { ids, .. } | Which::Unnumbered { ids, .. } => {
                Some(ids)
            }
            Which::Element(_) | Which::Window(_) => None,
        }
    }

    /// The object as a walk up the tree stops at it, `None` for an MSAA
    /// object or a plain window, which a walk meets by its node.
    #[must_use]
    pub fn known(&self) -> Option<Known> {
        match &self.0 {
            Which::Element(key) => Some(Known::Runtime(key.runtime_id().clone())),
            Which::Ia2 { .. }
            | Which::Unnumbered { .. }
            | Which::Object { .. }
            | Which::Window(_) => None,
        }
    }
}
