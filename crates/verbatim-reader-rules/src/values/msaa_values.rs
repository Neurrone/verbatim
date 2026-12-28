//! Each property's value read from an MSAA object.

use verbatim_model::objects::objid;
use verbatim_model::property::{Attributes, PropertyValue};
use verbatim_model::{Role, State, StateSet, WindowHandle};
use verbatim_protocol::peer::{Ia2Property, MsaaProperty};
use verbatim_windows_calls::api::msaa::IntegerMessage;
use verbatim_windows_calls::gone::RPC_E_CALL_CANCELED;

use super::ia2_attributes::split;
use super::roles::{
    IA2_STATE_DEFUNCT, role_of_msaa, states_of_ia2, states_of_msaa, transform_role_states,
};
use super::{facts, read_window, rect};
use crate::api_reads::{Ia2Read, MsaaRead, PlacePart, ia2_read, msaa_read};
use crate::platform::{
    Apis, Call, CallError, CallErrorExt as _, Field, GoneBy, MsaaObject, Platform, Read, Value,
    Windows,
};

pub(super) struct Msaa<'a, P: Apis> {
    pub(super) platform: &'a mut Platform<P>,
    pub(super) object: &'a MsaaObject<P>,
    pub(super) window: WindowHandle,
    /// `accRole` as this read of the object made it, once: the role and
    /// the states are each judged beside the other.
    pub(super) role_field: Option<Call<Option<i32>>>,
    /// `accState` as this read made it, once, likewise.
    pub(super) state_field: Option<Call<Option<i32>>>,
    /// The item's place as this read made it, once, since its index and
    /// total are counted together.
    pub(super) place: Option<Call<Place>>,
    /// The tree view's own name for this item as this read asked it, once:
    /// its state, its place and its children are each asked by it.
    pub(super) tree_item: Option<Call<Option<i64>>>,
    /// `IAccessible2`'s attributes as this read made them, once: a level can
    /// be one of them.
    pub(super) attributes: Option<Call<Attributes>>,
}

/// An MSAA item's place among its siblings and its level, each none where
/// its class gives none: NVDA's `positionInfo`.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Place {
    index: Option<u32>,
    total: Option<u32>,
    level: Option<u32>,
}

impl<P: Apis> Msaa<'_, P> {
    /// `field`, a text: an empty one as it is, and none for no text or for
    /// one of only white space, as NVDA's getters give it
    /// (`NVDAObjects/IAccessible/__init__.py` 973 to 984 and 1174 to 1185).
    fn text(&mut self, field: Field) -> Call<Option<PropertyValue>> {
        Ok(match self.platform.field(self.object, field)? {
            Value::Text(text) if text.is_empty() || !text.chars().all(char::is_whitespace) => {
                Some(PropertyValue::Text(text))
            }
            Value::Absent
            | Value::Bool(_)
            | Value::I4(_)
            | Value::R8(_)
            | Value::Text(_)
            | Value::I4s(_)
            | Value::R8s(_)
            | Value::Mixed => None,
        })
    }

    /// The value: none for a tree view's item, NVDA's `TreeViewItem`
    /// (`NVDAObjects/IAccessible/sysTreeView32.py` 84 and 85), and none
    /// that is a whole number for an outline item, its `OutlineItem`
    /// (`NVDAObjects/IAccessible/__init__.py` 2437 to 2443).
    fn value(&mut self) -> Call<Option<PropertyValue>> {
        if self.tree_view_item()? {
            return Ok(None);
        }
        let value = self.text(Field::Value)?;
        if beside(self.role_field())? == Some(ROLE_OUTLINE_ITEM)
            && let Some(PropertyValue::Text(text)) = &value
            && text.trim().parse::<i128>().is_ok()
        {
            return Ok(None);
        }
        Ok(value)
    }

    /// Whether NVDA's `_staticMap` chooses `TreeViewItem` for this object:
    /// an outline item or menu item in a `SysTreeView32` window
    /// (`NVDAObjects/IAccessible/__init__.py` 2867 and 2868). Its role is
    /// judged beside, as the class choice reads it.
    fn tree_view_item(&mut self) -> Call<bool> {
        let role = beside(self.role_field())?;
        if !matches!(role, Some(ROLE_OUTLINE_ITEM | ROLE_MENU_ITEM)) {
            return Ok(false);
        }
        let facts = facts(self.platform, self.window)?;
        Ok(facts
            .class
            .name()
            .is_some_and(verbatim_window_classes::is_tree_view))
    }

    /// Whether this object is the edit field of a combo box with a name,
    /// whose own name NVDA drops (`NVDAObjects/IAccessible/__init__.py`
    /// 962 to 970): its parent, or that parent's parent when the parent is
    /// a window, is a combo box whose name is not blank.
    fn in_named_combo_box(&mut self) -> Call<bool> {
        if self.role_beside()? != Some(Role::EditableText) {
            return Ok(false);
        }
        let Some((mut parent, mut window)) = msaa_parent(self.platform, self.object, self.window)?
        else {
            return Ok(false);
        };
        let mut role = self.other(&parent, window).role_beside()?;
        if role == Some(Role::Window) {
            let Some(above) = msaa_parent(self.platform, &parent, window)? else {
                return Ok(false);
            };
            (parent, window) = above;
            role = self.other(&parent, window).role_beside()?;
        }
        if role != Some(Role::ComboBox) {
            return Ok(false);
        }
        Ok(self
            .other(&parent, window)
            .text(Field::Name)?
            .is_some_and(|name| name != PropertyValue::Text(String::new())))
    }

    /// The role judged beside another field: a failed `accRole` is none,
    /// as NVDA reads it as 0 there.
    fn role_beside(&mut self) -> Call<Option<Role>> {
        Ok(beside(self.role_field())?.map(role_of_msaa))
    }

    /// `object` in `window`, read by the same platform.
    fn other<'b>(&'b mut self, object: &'b MsaaObject<P>, window: WindowHandle) -> Msaa<'b, P> {
        Msaa {
            platform: self.platform,
            object,
            window,
            role_field: None,
            state_field: None,
            place: None,
            tree_item: None,
            attributes: None,
        }
    }

    fn number(&mut self, field: Field) -> Call<Option<i32>> {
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
    fn role_field(&mut self) -> Call<Option<i32>> {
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
    fn state_field(&mut self) -> Call<Option<i32>> {
        if let Some(read) = self.state_field {
            return read;
        }
        let read = self.number(Field::State);
        self.state_field = Some(read);
        read
    }

    /// The role, failed only by its own `accRole` read.
    fn role(&mut self) -> Call<Role> {
        let role = self.role_field()?.map_or(Role::Unknown, role_of_msaa);
        let states = beside(self.state_field())?.map_or(StateSet::new(), states_of_msaa);
        Ok(transform_role_states(role, states).0)
    }

    /// The states. An `accState` that failed is 0 (1081 to 1086), so what the
    /// window's style and `IAccessible2` add is read all the same.
    fn states(&mut self) -> Call<StateSet> {
        let states = beside(self.state_field())?.map_or(StateSet::new(), states_of_msaa);
        let role = beside(self.role_field())?.map_or(Role::Unknown, role_of_msaa);
        let mut states = transform_role_states(role, states).1;
        if self.multiline_edit()? {
            states.insert(State::Multiline);
        }
        if self.list_takes_several()? {
            states.insert(State::MultiSelectable);
        }
        let mut states = self.with_ia2_states(states)?;
        for state in beside(self.tree_view_check())?.unwrap_or_default().iter() {
            states.insert(state);
        }
        Ok(states)
    }

    /// What a tree view's item says of its check box: `TreeViewItem._get_states`
    /// (`sysTreeView32.py` 66 to 82), which `accState` does not say of a tree
    /// view that draws its own check boxes. The box is the item's state image,
    /// none for one that has no box: 1 not checked, 2 checked, 3 partly
    /// checked. NVDA asks every item, since no style tells such a tree view
    /// from one without boxes; the items of one with the control's own
    /// (`TVS_CHECKBOXES`) are check boxes to MSAA, and are not asked.
    fn tree_view_check(&mut self) -> Call<Option<StateSet>> {
        /// `TVIS_STATEIMAGEMASK`.
        const STATE_IMAGE: i64 = 0xF000;
        if !self.tree_view_item()? {
            return Ok(None);
        }
        let Some(item) = self.tree_item()? else {
            return Ok(None);
        };
        let state = self.platform.message(
            self.window,
            IntegerMessage::TreeViewItemState,
            item.cast_unsigned(),
            STATE_IMAGE,
        )?;
        let boxed = StateSet::new().with(State::Checkable);
        Ok(match (state >> 12) & 3 {
            1 => Some(boxed),
            2 => Some(boxed.with(State::Checked)),
            3 => Some(boxed.with(State::Mixed)),
            _ => None,
        })
    }

    /// The tree view's own name for this item, `_get_treeview_hItem` (50 to
    /// 61), asked once per read of the object; none for the tree view itself.
    fn tree_item(&mut self) -> Call<Option<i64>> {
        if let Some(read) = self.tree_item {
            return read;
        }
        let read = self.read_tree_item();
        self.tree_item = Some(read);
        read
    }

    fn read_tree_item(&mut self) -> Call<Option<i64>> {
        let child = self.child_id()?;
        if child == 0 {
            return Ok(None);
        }
        let mapped = self.platform.message(
            self.window,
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

    /// `states` with what `IAccessible2` adds, NVDA's `_get_states` from 1103 to
    /// 1140, for an object that has it.
    // TODO(port): the states its attributes tell, draggable, dragging, drop
    // target and sorted (1117 to 1135), which a candidate's read would pay a
    // call for; Core has the attributes of a focus and its ancestors (Claude,
    // 2026-12-25).
    fn with_ia2_states(&mut self, mut states: StateSet) -> Call<StateSet> {
        let Some(ia2) = self.object.ia2() else {
            return Ok(states);
        };
        // NVDA takes states it cannot ask as a defunct object's.
        let bits = beside(self.platform.ia2_states(ia2).map(Some))?.unwrap_or(IA2_STATE_DEFUNCT);
        for state in states_of_ia2(bits).iter() {
            states.insert(state);
        }
        let list = matches!(self.role_beside()?, Some(Role::List | Role::ListItem));
        if !list && states.contains(State::ReadOnly) {
            states.remove(State::Editable);
        }
        if states.contains(State::Autocomplete) {
            states.remove(State::HasPopup);
        }
        if states.contains(State::Mixed) {
            states.remove(State::Checked);
        }
        Ok(states)
    }

    /// Whether this is the client object, at child 0, of a standard edit
    /// window whose style takes several lines: NVDA applies its window
    /// classes to that object alone (`NVDAObjects/IAccessible/__init__.py`
    /// 761 to 769), and `EditBase` adds the state by `ES_MULTILINE`
    /// (`NVDAObjects/window/edit.py` 1030 to 1034, its classes at
    /// `NVDAObjects/window/__init__.py` 128 to 135). No call into the
    /// application.
    fn multiline_edit(&mut self) -> Call<bool> {
        const EDITS: [&str; 5] = [
            "Edit",
            "RichEdit",
            "RichEdit20",
            "REComboBox20W",
            "RICHEDIT50W",
        ];
        if !self.is_client()? {
            return Ok(false);
        }
        let facts = facts(self.platform, self.window)?;
        let class = facts.class.name().map(verbatim_window_classes::normalize);
        Ok(class.is_some_and(|class| EDITS.contains(&class)) && facts.style.multiline())
    }

    /// Whether this is a list whose window's style lets several of its items be
    /// selected, which `accState` does not say of a classic one: NVDA's
    /// `sysListView32.List` (388 to 393) by the absence of `LVS_SINGLESEL`, and
    /// its `List` for any other window (`NVDAObjects/IAccessible/__init__.py`
    /// 2446 to 2454) by `LBS_EXTENDEDSEL`. NVDA asks a list view for that second
    /// bit too, where it is `LVS_ALIGNLEFT` and says nothing of selection, so it
    /// is not asked here. No call into the application.
    fn list_takes_several(&mut self) -> Call<bool> {
        const LIST: i32 = 33;
        const GROUPING: i32 = 20;
        let Some(role @ (LIST | GROUPING)) = beside(self.role_field())? else {
            return Ok(false);
        };
        let facts = facts(self.platform, self.window)?;
        Ok(
            match facts.class.name().map(verbatim_window_classes::normalize) {
                Some("SysListView32") => facts.style.list_view_takes_several(),
                _ => role == LIST && facts.style.list_box_takes_several(),
            },
        )
    }

    /// Whether this is its window's client object at child 0 that is not
    /// `IAccessible2` ([`is_client_object`]). No call.
    fn is_client(&mut self) -> Read<bool> {
        Ok(!self.object.is_ia2() && is_client_object(self.platform, self.object)?)
    }

    /// The child count of a generic client, which NVDA classes as content of
    /// unknown role when it has none (`ContentGenericClient`,
    /// `NVDAObjects/IAccessible/__init__.py` 760 to 777): read only of a client
    /// object whose MSAA role is client, its role read first, and none of any
    /// other, so no other object pays the call.
    fn client_children(&mut self) -> Call<Option<u32>> {
        /// `ROLE_SYSTEM_CLIENT`.
        const ROLE_CLIENT: i32 = 10;
        // The role first: a read of the focus has read it already.
        if self.role_field()? != Some(ROLE_CLIENT) || !self.is_client()? {
            return Ok(None);
        }
        let count = self.platform.object_child_count(self.object)?;
        // NVDA's `max(accChildCount, 0)` (1191).
        Ok(Some(count.max(0).unsigned_abs()))
    }

    /// The lines at the caret of the window whose client object this is, the one
    /// object NVDA gives its window's classes
    /// (`NVDAObjects/IAccessible/__init__.py` 760 to 768), none for one whose class
    /// and role already make it drawn text (680 to 685).
    // TODO(port): a windowless rich edit (736 to 750), which NVDA does not ask.
    fn window_line_count(&mut self) -> Call<Option<u32>> {
        /// `ROLE_SYSTEM_TEXT`.
        const ROLE_TEXT: i32 = 42;
        if !self.is_client()? {
            return Ok(None);
        }
        if facts(self.platform, self.window)?.class.is("DirectUIHWND")
            && self.role_field()? == Some(ROLE_TEXT)
        {
            return Ok(None);
        }
        super::window_line_count(self.platform, self.window)
    }

    pub(super) fn read(&mut self, property: MsaaProperty) -> Call<Option<PropertyValue>> {
        Ok(match msaa_read(property).ok_or(CallError::Defect)? {
            MsaaRead::OfWindow(fact) => read_window(self.platform, self.window, fact)?,
            MsaaRead::Name => {
                if self.in_named_combo_box()? {
                    Some(PropertyValue::Text(String::new()))
                } else {
                    self.text(Field::Name)?
                }
            }
            MsaaRead::Value => self.value()?,
            MsaaRead::Description => self.text(Field::Description)?,
            MsaaRead::KeyboardShortcut => self.text(Field::Shortcut)?,
            // An entered list's shortcut alone is said (`speech/speech.py`
            // 969 to 976), so no other role's is read.
            MsaaRead::ListShortcut => {
                if self.role()? == Role::List {
                    self.text(Field::Shortcut)?
                } else {
                    None
                }
            }
            MsaaRead::Role => Some(PropertyValue::Role(if self.tree_view_item()? {
                // `TreeViewItem._get_role` (`sysTreeView32.py` 47 and 48).
                Role::TreeItem
            } else {
                self.role()?
            })),
            MsaaRead::State => Some(PropertyValue::States(self.states()?)),
            MsaaRead::Location => match self.platform.field(self.object, Field::Location)? {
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
            },
            MsaaRead::TreeViewChildCount => self.tree_children()?.map(PropertyValue::Count),
            MsaaRead::ClientChildCount => self.client_children()?.map(PropertyValue::Count),
            MsaaRead::WindowLineCount => self.window_line_count()?.map(PropertyValue::Count),
            MsaaRead::FocusInside => {
                let whole = self.platform.object_ids(self.object)?.held_child == 0;
                let inside = whole && self.platform.object_focus_inside(self.object)?;
                Some(PropertyValue::Flag(inside))
            }
            MsaaRead::Address => {
                let ids = self.platform.object_ids(self.object)?;
                Some(PropertyValue::MsaaAddress(ids))
            }
            MsaaRead::Place(part) => {
                let place = self.place()?;
                match part {
                    PlacePart::Index => place.index,
                    PlacePart::Total => place.total,
                    PlacePart::Level => place.level,
                }
                .map(PropertyValue::Count)
            }
        })
    }

    /// One of `IAccessible2`'s own properties; none for an object without it,
    /// which none is asked of. The unique id is the one the object holds.
    pub(super) fn read_ia2(&mut self, property: Ia2Property) -> Call<Option<PropertyValue>> {
        if !self.object.is_ia2() {
            return Ok(None);
        }
        Ok(match ia2_read(property).ok_or(CallError::Defect)? {
            Ia2Read::Attributes => Some(PropertyValue::Attributes(self.attributes()?)),
            Ia2Read::UniqueId => {
                (self.object.unique_id()).map(|id| PropertyValue::Integer(id.get()))
            }
        })
    }

    /// `IAccessible2`'s attributes, read once per read of the object, none for
    /// an object without it.
    fn attributes(&mut self) -> Call<Attributes> {
        if let Some(read) = &self.attributes {
            return read.clone();
        }
        let read = match self.object.ia2() {
            Some(ia2) => self.platform.ia2_attributes(ia2).map(|text| split(&text)),
            None => Ok(Attributes::default()),
        };
        self.attributes = Some(read.clone());
        read
    }

    /// An `IAccessible2` object's place (`_get_positionInfo`, 1782 to 1802): a
    /// number that is 0 or less is none, and a level it does not give is its
    /// attribute `level`.
    // TODO(port): NVDA gives no index and total to an object that has
    // `IAccessibleTableCell`, which no call here asks for: here to one whose
    // role is a cell's, a row's header or a column's (Claude, 2026-12-25).
    fn ia2_place(&mut self, ia2: &P::Ia2) -> Call<Place> {
        let (level, total, index) = self.platform.ia2_group_position(ia2)?;
        let given = |number: i32| u32::try_from(number).ok().filter(|&number| number != 0);
        let level = match given(level) {
            Some(level) => Some(level),
            // Attributes that cannot be read are none (1451 to 1454).
            None => match self.attributes() {
                Ok(attributes) => attributes
                    .text("level")
                    .and_then(|it| it.trim().parse().ok()),
                Err(error) => {
                    beside::<i32>(Err(error))?;
                    None
                }
            },
        };
        let cell = matches!(
            self.role_beside()?,
            Some(Role::Cell | Role::ColumnHeader | Role::RowHeader)
        );
        Ok(Place {
            index: given(index).filter(|_| !cell),
            total: given(total).filter(|_| !cell),
            level,
        })
    }

    /// The item's place, read once per read of the object.
    fn place(&mut self) -> Call<Place> {
        if let Some(read) = self.place {
            return read;
        }
        let read = self.read_place();
        self.place = Some(read);
        read
    }

    /// NVDA's `positionInfo` for the classes `_staticMap` gives one, by the
    /// window's class and the role (`NVDAObjects/IAccessible/__init__.py`
    /// 2862 to 2886), never by the child id alone, so that a list's scroll
    /// bar is no item.
    // TODO(port): `IAccessible._get_positionInfo`'s other routes
    // (`NVDAObjects/IAccessible/__init__.py` 1803 to 1816): the encoded descriptions of the Qt class and the app modules that set
    // them; and the child id with its parent's child count, for
    // `allowIAccessibleChildIDAndChildCountForPositionInfo`, which no
    // class Verbatim reads sets, and `guessObjectPositionInformationWhenUnavailable`,
    // off by default and not in the settings file.
    fn read_place(&mut self) -> Call<Place> {
        const LIST_ITEM: i32 = 34;
        const CHECK_BUTTON: i32 = 44;
        const LIST_VIEW_ROLES: [i32; 3] = [LIST_ITEM, CHECK_BUTTON, ROLE_MENU_ITEM];
        // One that failed is 0 (1046 to 1061), no list's item, and leaves an
        // `IAccessible2` object its own place.
        let role = beside(self.role_field())?;
        let facts = facts(self.platform, self.window)?;
        let class = facts.class.name().map(verbatim_window_classes::normalize);
        let list_item = match role {
            Some(role) if class == Some("SysListView32") => LIST_VIEW_ROLES.contains(&role),
            Some(LIST_ITEM) => matches!(class, Some("ATL:SysListView32" | "TPTShellList")),
            Some(_) | None => false,
        };
        if list_item {
            return self.list_view_place();
        }
        if self.tree_view_item()? && self.child_id()? > 0 {
            return self.tree_view_place();
        }
        match self.object.ia2() {
            Some(ia2) => self.ia2_place(ia2),
            None => Ok(Place::default()),
        }
    }

    /// The child id NVDA's object has: the event's, else the one it is
    /// held by.
    fn child_id(&mut self) -> Read<i32> {
        let ids = self.platform.object_ids(self.object)?;
        Ok(ids.event.map_or(ids.held_child, |event| event.child))
    }

    /// `ListItemWithoutColumnSupport._get_positionInfo`
    /// (`NVDAObjects/IAccessible/sysListView32.py` 463 to 466): the child id
    /// and the list's `LVM_GETITEMCOUNT`.
    fn list_view_place(&mut self) -> Call<Place> {
        let index = u32::try_from(self.child_id()?).ok();
        let total = self
            .platform
            .message(self.window, IntegerMessage::ListViewItemCount, 0, 0)?;
        Ok(Place {
            index,
            total: u32::try_from(total).ok(),
            level: None,
        })
    }

    /// `TreeViewItem._get_positionInfo` (`sysTreeView32.py` 189 to 214),
    /// with `_get_treeview_level` (63 and 64): the level is `accValue` as a whole number, and the index
    /// and total are counted by `TVM_GETNEXTITEM`, one message per sibling.
    fn tree_view_place(&mut self) -> Call<Place> {
        const NEXT: u64 = 1;
        const PREVIOUS: u64 = 2;
        let level = match self.platform.field(self.object, Field::Value)? {
            Value::Text(text) => text.trim().parse::<u32>().ok(),
            Value::Absent
            | Value::Bool(_)
            | Value::I4(_)
            | Value::R8(_)
            | Value::I4s(_)
            | Value::R8s(_)
            | Value::Mixed => None,
        };
        let Some(item) = self.tree_item()? else {
            return Ok(Place {
                level,
                ..Place::default()
            });
        };
        let mut index: u32 = 0;
        let mut at = item;
        while at > 0 {
            index = index.saturating_add(1);
            at = self.platform.message(
                self.window,
                IntegerMessage::TreeViewNextItem,
                PREVIOUS,
                at,
            )?;
        }
        let mut total = index.saturating_sub(1);
        let mut at = item;
        while at > 0 {
            total = total.saturating_add(1);
            at = self
                .platform
                .message(self.window, IntegerMessage::TreeViewNextItem, NEXT, at)?;
        }
        Ok(Place {
            index: Some(index),
            total: Some(total),
            level,
        })
    }

    /// `NVDAObjects/IAccessible/sysTreeView32.py` `_get_childCount`.
    fn tree_children(&mut self) -> Call<Option<u32>> {
        const NEXT: u64 = 1;
        const CHILD: u64 = 4;
        let Some(facts) = self.platform.window(self.window)? else {
            return Err(CallError::Gone(GoneBy::Check));
        };
        // NVDA asks by the child id of the event.
        if !facts
            .class
            .name()
            .is_some_and(verbatim_window_classes::is_tree_view)
            || self.child_id()? <= 0
        {
            return Ok(None);
        }
        let Some(item) = self.tree_item()? else {
            return Ok(None);
        };
        let mut next =
            self.platform
                .message(self.window, IntegerMessage::TreeViewNextItem, CHILD, item)?;
        let mut count: u32 = 0;
        while next != 0 {
            count = count.saturating_add(1);
            next =
                self.platform
                    .message(self.window, IntegerMessage::TreeViewNextItem, NEXT, next)?;
        }
        Ok(Some(count))
    }
}

/// `ROLE_SYSTEM_OUTLINEITEM`.
const ROLE_OUTLINE_ITEM: i32 = 36;
/// `ROLE_SYSTEM_MENUITEM`.
const ROLE_MENU_ITEM: i32 = 12;

/// The object above `object`, in `window`, by NVDA's parent rules for MSAA,
/// read as MSAA: a simple child's object at child 0, a window object's
/// parent window's client, else `accParent`, or the parent window's client
/// when that gives none (`NVDAObjects/IAccessible/__init__.py` 1229 to
/// 1261). None at the top.
fn msaa_parent<P: Apis>(
    platform: &mut Platform<P>,
    object: &MsaaObject<P>,
    window: WindowHandle,
) -> Call<Option<(MsaaObject<P>, WindowHandle)>> {
    if platform.object_ids(object)?.held_child > 0 {
        return Ok(Some((platform.object_child(object, 0)?, window)));
    }
    // A window's own object, NVDA's `WindowRoot`, as the walk judges it.
    let at_window = platform
        .object_address(object)?
        .is_some_and(|ids| ids.object == objid::WINDOW && ids.child == 0);
    let window_object = at_window
        && crate::platform::or_none(
            platform.field(object, Field::Role),
            "a window object's role read",
        ) == Some(Value::I4(crate::node::ROLE_WINDOW));
    let above = if window_object {
        None
    } else {
        platform.object_parent(object)?
    };
    if let Some(above) = above {
        let window = platform.object_window(&above)?;
        return Ok(Some((above, window)));
    }
    let Some(parent) = platform.ancestor(window, crate::platform::Ancestor::Parent)? else {
        return Ok(None);
    };
    if platform.desktop()? == Some(parent) {
        return Ok(None);
    }
    let client = platform.object(crate::node::client_ids(parent))?;
    Ok(Some((client, parent)))
}

/// A field a role or a state set is judged from: NVDA reads an `accRole` or
/// `accState` whose call failed as 0 (`NVDAObjects/IAccessible/__init__.py`
/// 1044 to 1061 and 1081 to 1086), one that finds the object gone among them.
/// A call cancelled is no such failure (`comtypesMonkeyPatches.py` 37 to 40),
/// and fails the property being read, as a refusal or a defect does. A window
/// message whose send failed is 0 to NVDA too (`watchdog.py` 429 to 445).
fn beside<T>(read: Call<Option<T>>) -> Call<Option<T>> {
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
    Ok(ids.held_child == 0
        && ids
            .event
            .is_some_and(|event| event.object == objid::CLIENT && event.child == 0))
}
