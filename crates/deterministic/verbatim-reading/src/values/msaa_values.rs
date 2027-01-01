//! Each property's value read from an MSAA object.

use super::roles::role_of_msaa;
use super::{AskedWindow, read_window, rect};
use crate::api_reads::{Ia2Read, MsaaRead, ia2_read, msaa_read};
use crate::facts::place::Place;
use crate::platform::{
    Apis, Call, CallError, CallErrorExt as _, Field, MsaaObject, Platform, TextField, Value,
};
use verbatim_model::objects::{CHILDID_SELF, objid};
use verbatim_model::property::{Attributes, PropertyValue};
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::{Ia2Property, MsaaProperty};
use verbatim_window_facts::Read;
use verbatim_windows_calls::api::msaa::IntegerMessage;
use verbatim_windows_calls::api::msaa::numbers::role;
use verbatim_windows_calls::gone::RPC_E_CALL_CANCELED;
use verbatim_windows_calls::property_rows::MsaaRow;

pub(crate) struct Msaa<'a, P: Apis> {
    pub(crate) platform: &'a mut Platform<P>,
    pub(crate) object: &'a MsaaObject<P>,
    /// Its window, asked once per read of the object.
    pub(crate) window: AskedWindow,
    /// `accRole` as this read of the object made it, once: the role and
    /// the states are each judged beside the other.
    pub(crate) role_field: Option<Call<Option<i32>>>,
    /// `accState` as this read made it, once, likewise.
    pub(crate) state_field: Option<Call<Option<i32>>>,
    /// The item's place as this read made it, once, since its index and
    /// total are counted together.
    pub(crate) place: Option<Call<Place>>,
    /// The tree view's own name for this item as this read asked it, once:
    /// its state, its place and its children are each asked by it.
    pub(crate) tree_item: Option<Call<Option<i64>>>,
    /// `IAccessible2`'s attributes as this read made them, once: a level can
    /// be one of them.
    pub(crate) attributes: Option<Call<Attributes>>,
}

impl<P: Apis> Msaa<'_, P> {
    /// `field`, a text: an empty one as it is, and none for no text or for
    /// one of only white space, as NVDA's getters give it
    /// (`NVDAObjects/IAccessible/__init__.py` 973 to 984 and 1174 to 1185).
    pub(crate) fn text(&mut self, field: TextField) -> Call<Option<String>> {
        Ok(
            match self.platform.field(self.object, Field::Text(field))? {
                Value::Text(text) if text.is_empty() || !text.chars().all(char::is_whitespace) => {
                    Some(text)
                }
                Value::Absent
                | Value::Bool(_)
                | Value::I4(_)
                | Value::R8(_)
                | Value::Text(_)
                | Value::I4s(_)
                | Value::R8s(_)
                | Value::Mixed => None,
            },
        )
    }

    /// Whether NVDA's `_staticMap` chooses `TreeViewItem` for this object:
    /// an outline item or menu item in a `SysTreeView32` window
    /// (`NVDAObjects/IAccessible/__init__.py` 2867 and 2868). Its role is
    /// judged beside, as the class choice reads it.
    pub(crate) fn tree_view_item(&mut self) -> Call<bool> {
        let role = beside(self.role_field())?;
        if !matches!(role, Some(role::OUTLINEITEM | role::MENUITEM)) {
            return Ok(false);
        }
        let window = self.window.seen(self.platform)?;
        Ok(crate::window_classes::is_tree_view(window.class()))
    }

    /// The role judged beside another field: a failed `accRole` is none,
    /// as NVDA reads it as 0 there.
    pub(crate) fn role_beside(&mut self) -> Call<Option<Role>> {
        Ok(beside(self.role_field())?.map(role_of_msaa))
    }

    /// `object` in `window`, read by the same platform.
    pub(crate) fn other<'b>(
        &'b mut self,
        object: &'b MsaaObject<P>,
        window: WindowHandle,
    ) -> Msaa<'b, P> {
        Msaa {
            platform: self.platform,
            object,
            window: AskedWindow::of(window),
            role_field: None,
            state_field: None,
            place: None,
            tree_item: None,
            attributes: None,
        }
    }

    pub(crate) fn number(&mut self, field: Field) -> Call<Option<i32>> {
        Ok(match self.platform.field(self.object, field)? {
            Value::I4(number) => Some(number),
            Value::Absent
            | Value::Bool(_)
            | Value::R8(_)
            | Value::Text(_)
            | Value::I4s(_)
            | Value::R8s(_)
            | Value::Mixed => None,
        })
    }

    /// The role's number, read once per read of the object, as NVDA's
    /// `IAccessibleRole` (1046 to 1061): `IAccessible2`'s for an object that has
    /// it, else, or when that is 0 or cannot be read, `accRole`.
    pub(crate) fn role_field(&mut self) -> Call<Option<i32>> {
        if let Some(read) = self.role_field {
            return read;
        }
        let of_ia2 = match self.object.ia2() {
            Some(ia2) => beside(self.platform.ia2_role(ia2).map(Some))?.filter(|&role| role != 0),
            None => None,
        };
        let read = match of_ia2 {
            Some(role) => Ok(Some(role)),
            None => self.number(Field::Role),
        };
        self.role_field = Some(read);
        read
    }

    /// `accState`, read once per read of the object.
    pub(crate) fn state_field(&mut self) -> Call<Option<i32>> {
        if let Some(read) = self.state_field {
            return read;
        }
        let read = self.number(Field::State);
        self.state_field = Some(read);
        read
    }

    /// The tree view's own name for this item, `_get_treeview_hItem` (50 to
    /// 61), asked once per read of the object; none for the tree view itself.
    pub(crate) fn tree_item(&mut self) -> Call<Option<i64>> {
        if let Some(read) = self.tree_item {
            return read;
        }
        let read = self.read_tree_item();
        self.tree_item = Some(read);
        read
    }

    fn read_tree_item(&mut self) -> Call<Option<i64>> {
        let child = self.child_id()?;
        if child == CHILDID_SELF {
            return Ok(None);
        }
        let mapped = self.platform.message(
            self.window.handle(),
            IntegerMessage::TreeViewItemOfChild,
            u64::from(child.cast_unsigned()),
            0,
        )?;
        // A tree view before comctl 6 names its item by the child id.
        Ok(Some(if mapped == 0 {
            i64::from(child)
        } else {
            mapped
        }))
    }

    /// Whether this is its window's client object at child 0 that is not
    /// `IAccessible2` ([`is_client_object`]). No call.
    pub(crate) fn is_client(&mut self) -> Read<bool> {
        Ok(!self.object.is_ia2() && is_client_object(self.platform, self.object)?)
    }

    pub(crate) fn read(&mut self, property: MsaaProperty) -> Call<Option<PropertyValue>> {
        Ok(match msaa_read(property).ok_or(CallError::Defect)? {
            MsaaRead::Rule(rule) => rule.read(self)?,
            MsaaRead::Row(MsaaRow::OfWindow(fact)) => {
                read_window(self.platform, &mut self.window, fact)?
            }
            MsaaRead::Row(MsaaRow::Text(field)) => self.text(field)?.map(PropertyValue::Text),
            MsaaRead::Row(MsaaRow::Location) => {
                match self.platform.field(self.object, Field::Location)? {
                    Value::I4s(sides) => {
                        let sides: Vec<f64> = sides.into_iter().map(f64::from).collect();
                        rect(&sides).map(PropertyValue::Rect)
                    }
                    Value::Absent
                    | Value::Bool(_)
                    | Value::I4(_)
                    | Value::R8(_)
                    | Value::Text(_)
                    | Value::R8s(_)
                    | Value::Mixed => None,
                }
            }
            MsaaRead::Row(MsaaRow::Address) => {
                let ids = self.platform.object_ids(self.object)?;
                Some(PropertyValue::MsaaAddress(ids))
            }
        })
    }

    /// One of `IAccessible2`'s own properties; none for an object without it,
    /// which none is asked of. The unique id is the one the object holds.
    pub(crate) fn read_ia2(&mut self, property: Ia2Property) -> Call<Option<PropertyValue>> {
        if !self.object.is_ia2() {
            return Ok(None);
        }
        Ok(match ia2_read(property).ok_or(CallError::Defect)? {
            Ia2Read::Rule(rule) => rule.read(self)?,
            Ia2Read::UniqueId => {
                (self.object.unique_id()).map(|id| PropertyValue::Integer(id.get()))
            }
        })
    }

    /// The child id NVDA's object has: the event's, else the one it is
    /// held by.
    pub(crate) fn child_id(&mut self) -> Read<i32> {
        let ids = self.platform.object_ids(self.object)?;
        Ok(ids.event.map_or(ids.held_child, |event| event.child))
    }
}

/// A field a role or a state set is judged from: NVDA reads an `accRole` or
/// `accState` whose call failed as 0 (`NVDAObjects/IAccessible/__init__.py`
/// 1044 to 1061 and 1081 to 1086), one that finds the object gone among them.
/// A call cancelled is no such failure (`comtypesMonkeyPatches.py` 37 to 40),
/// and fails the property being read, as a refusal or a defect does. A window
/// message whose send failed is 0 to NVDA too (`watchdog.py` 429 to 445).
pub(crate) fn beside<T>(read: Call<Option<T>>) -> Call<Option<T>> {
    match read {
        Ok(value) => Ok(value),
        Err(error) if error.code() == Some(RPC_E_CALL_CANCELED) => Err(error),
        Err(error @ (CallError::Refused | CallError::Defect | CallError::Missed(_))) => Err(error),
        Err(error @ (CallError::Gone(_) | CallError::Failed(_))) => {
            error.log_taken("read as 0 beside another MSAA field");
            Ok(None)
        }
    }
}

/// Whether `object` is its window's client object at child 0, as NVDA's
/// `event_objectID` and `event_childID` say (`NVDAObjects/IAccessible/__init__.py`
/// 760 to 763). No call into the application.
pub(crate) fn is_client_object<P: Apis>(
    platform: &mut Platform<P>,
    object: &MsaaObject<P>,
) -> Read<bool> {
    let ids = platform.object_ids(object)?;
    Ok(ids.held_child == CHILDID_SELF
        && ids
            .event
            .is_some_and(|event| event.object == objid::CLIENT && event.child == CHILDID_SELF))
}
