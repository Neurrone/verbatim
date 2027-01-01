//! Whether two nodes are one object, as NVDA compares them.

use verbatim_model::WindowHandle;
use verbatim_model::objects::{HeldIds, Ia2Key};

use super::Finder;
use crate::arena::Node;
use crate::platform::{Apis, Call, Field, MsaaObject, TextField, or_none};
use crate::values::Object;
use verbatim_window_facts::Read;

impl<P: Apis> Finder<'_, P> {
    /// Whether two objects are one `(IAccessible, childID)` pair, as
    /// comtypes compares NVDA's: one COM object, held by one child id.
    pub(crate) fn is_pair(&mut self, one: &MsaaObject<P>, other: &MsaaObject<P>) -> Read<bool> {
        Ok(one.child() == other.child() && self.platform.same_object(one, other)?)
    }

    /// Whether two nodes are the same object, by NVDA's equality.
    pub(crate) fn same(&mut self, one: &Node<P>, other: &Node<P>) -> Call<bool> {
        match (one.object(), other.object()) {
            (Object::Uia(one), Object::Uia(other)) => self.platform.same(one, other),
            (Object::Msaa(object), Object::Msaa(others)) => {
                Ok(self.equal((object, one.window.handle), (others, other.window.handle))?)
            }
            (Object::Uia(_), Object::Msaa(_)) | (Object::Msaa(_), Object::Uia(_)) => Ok(false),
        }
    }

    /// Whether two nodes are at one address: a runtime id, or an event's ids.
    pub(crate) fn at_address(&mut self, one: &Node<P>, other: &Node<P>) -> Call<bool> {
        match (one.object(), other.object()) {
            (Object::Msaa(one), Object::Msaa(other)) => {
                let event = self.platform.object_ids(one)?.event;
                Ok(event.is_some() && event == self.platform.object_ids(other)?.event)
            }
            _ => self.same(one, other),
        }
    }

    /// NVDA's equality of two MSAA objects, each with the window its node was
    /// read in (`IAccessible._isEqual`, `NVDAObjects/IAccessible/__init__.py`
    /// 911 to 959). Its windows and unique ids are those held, as NVDA's are
    /// kept from when each object was made; NVDA asks an `IAccessible2`
    /// object itself for its window, where a node's is oleacc's answer.
    pub(super) fn equal(
        &mut self,
        (one, window): (&MsaaObject<P>, WindowHandle),
        (other, other_window): (&MsaaObject<P>, WindowHandle),
    ) -> Read<bool> {
        if self.is_pair(one, other)? {
            return Ok(true);
        }
        if one.child() != other.child() {
            return Ok(false);
        }
        let key = |object: &MsaaObject<P>, window| {
            let unique_id = object.unique_id();
            object.is_ia2().then_some(Ia2Key { window, unique_id })
        };
        let keys = key(one, window).zip(key(other, other_window));
        if let Some(same) = keys.and_then(|(one, other)| one.same(other)) {
            return Ok(same);
        }
        Ok(window == other_window
            && events_agree(
                self.platform.object_ids(one)?,
                self.platform.object_ids(other)?,
            )
            && self.platform.object_identity(one)? == self.platform.object_identity(other)?
            // A field that cannot be read is one NVDA's object lacks.
            && [Field::Location, Field::Role, Field::Text(TextField::Name)]
                .into_iter()
                .all(|field| {
                    let taken = "an MSAA field compared for sameness";
                    or_none(self.platform.field(one, field), taken)
                        == or_none(self.platform.field(other, field), taken)
                }))
    }
}

/// Whether two MSAA objects' event ids allow them to be one: each of the
/// window, object and child ids is compared only when both objects came
/// with an event (`NVDAObjects/IAccessible/__init__.py` 929 to 946), as an
/// object reached by a walk has none.
fn events_agree(ids: HeldIds, others: HeldIds) -> bool {
    ids.event.zip(others.event).is_none_or(|(one, other)| {
        (one.window, one.object, one.child) == (other.window, other.object, other.child)
    })
}

#[cfg(test)]
mod tests {
    use verbatim_model::WindowHandle;
    use verbatim_model::objects::{EventIds, HeldIds, objid};

    use super::events_agree;

    /// An event's child id is not compared with an object that came with no
    /// event, whose own child id it may differ from once normalised.
    #[test]
    fn event_ids_are_compared_only_when_both_objects_have_them() {
        let event = |child| EventIds {
            window: Some(WindowHandle::of::<5>()),
            object: objid::CLIENT,
            child,
        };
        let held = |event| HeldIds {
            event,
            held_child: 0,
        };
        assert!(events_agree(held(Some(event(3))), held(None)));
        assert!(events_agree(held(None), held(Some(event(3)))));
        assert!(events_agree(held(Some(event(3))), held(Some(event(3)))));
        assert!(!events_agree(held(Some(event(3))), held(Some(event(4)))));
        let of_window = EventIds {
            object: objid::WINDOW,
            ..event(3)
        };
        assert!(!events_agree(held(Some(event(3))), held(Some(of_window))));
        // NVDA compares a window of 0 as any other, 0 with 0.
        let at_window_0 = |child| EventIds {
            window: None,
            ..event(child)
        };
        let windowless = held(Some(at_window_0(3)));
        assert!(events_agree(windowless, windowless));
        assert!(!events_agree(windowless, held(Some(at_window_0(4)))));
        assert!(!events_agree(windowless, held(Some(event(3)))));
    }
}
