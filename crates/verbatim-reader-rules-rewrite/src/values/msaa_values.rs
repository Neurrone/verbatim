//! Each property's value read from an MSAA object.

use verbatim_model::objects::objid;
use verbatim_model::property::PropertyValue;
use verbatim_model::{Role, State, StateSet, WindowHandle};
use verbatim_protocol::peer::MsaaProperty;
use verbatim_windows_calls::api::msaa::IntegerMessage;

use super::roles::{role_of_msaa, states_of_msaa, transform_role_states};
use super::{facts, read_window, rect};
use crate::api_reads::{MsaaRead, PlacePart, msaa_read};
use crate::platform::{
    Apis, Call, CallError, CallErrorExt as _, Field, GoneBy, MsaaObject, Platform, Value, Windows,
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
    fn text(&mut self, field: Field) -> Call<Option<PropertyValue>> {
        Ok(match self.platform.field(self.object, field)? {
            Value::Text(text) if !text.is_empty() => Some(PropertyValue::Text(text)),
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
        let value = self.spoken_text(Field::Value)?;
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
        Ok(verbatim_window_classes::is_tree_view(&facts.class))
    }

    /// `field`, a name or a value, none when it is only white space
    /// (`NVDAObjects/IAccessible/__init__.py` 973 to 983).
    fn spoken_text(&mut self, field: Field) -> Call<Option<PropertyValue>> {
        Ok(match self.platform.field(self.object, field)? {
            Value::Text(text) if !text.chars().all(char::is_whitespace) => {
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
            .spoken_text(Field::Name)?
            .is_some())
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

    /// `accRole`, read once per read of the object.
    fn role_field(&mut self) -> Call<Option<i32>> {
        if let Some(read) = self.role_field {
            return read;
        }
        let read = self.number(Field::Role);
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

    /// The states, failed only by their own `accState` read.
    fn states(&mut self) -> Call<StateSet> {
        let states = self.state_field()?.map_or(StateSet::new(), states_of_msaa);
        let role = beside(self.role_field())?.map_or(Role::Unknown, role_of_msaa);
        let mut states = transform_role_states(role, states).1;
        if self.multiline_edit()? {
            states.insert(State::Multiline);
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
        if !self.is_client() {
            return Ok(false);
        }
        let facts = facts(self.platform, self.window)?;
        let class = verbatim_window_classes::normalize(&facts.class);
        Ok(EDITS.contains(&class) && facts.style.multiline())
    }

    /// Whether this is its window's client object at child 0 that is not
    /// `IAccessible2` ([`is_client_object`]). No call.
    fn is_client(&mut self) -> bool {
        !self.object.is_ia2() && is_client_object(self.platform, self.object)
    }

    /// Whether this is an edit control's client object, whose text the
    /// edit source reads ([`crate::edit::is_edit`]): its window's class is
    /// read only of a client object. No call into the application.
    fn is_edit(&mut self) -> Call<bool> {
        if !self.is_client() {
            return Ok(false);
        }
        let facts = facts(self.platform, self.window)?;
        Ok(crate::edit::is_edit(
            self.platform,
            self.object,
            &facts.class,
        ))
    }

    /// The child count of a generic client, which NVDA classes as content
    /// of unknown role when it has none (`ContentGenericClient`,
    /// `NVDAObjects/IAccessible/__init__.py` 760 to 777): read only of a
    /// client object whose MSAA role is client, its role read first, and
    /// none of any other, so no other object pays the call
    /// (`docs/design/live-focus.md`, section 13.7).
    // TODO(port): the editable state that only `IAccessible2` gives an MSAA
    // object (`IAccessibleHandler` `__init__.py` 246), once Verbatim reads
    // any object through it.
    fn client_children(&mut self) -> Call<Option<u32>> {
        /// `ROLE_SYSTEM_CLIENT`.
        const ROLE_CLIENT: i32 = 10;
        // The role first: a read of the focus has read it already.
        if self.role_field()? != Some(ROLE_CLIENT) || !self.is_client() {
            return Ok(None);
        }
        let count = self.platform.object_child_count(self.object)?;
        // NVDA's `max(accChildCount, 0)` (1191).
        Ok(Some(count.max(0).unsigned_abs()))
    }

    pub(super) fn read(&mut self, property: MsaaProperty) -> Call<Option<PropertyValue>> {
        Ok(match msaa_read(property).ok_or(CallError::Defect)? {
            MsaaRead::OfWindow(fact) => read_window(self.platform, self.window, fact)?,
            MsaaRead::Name => {
                if self.in_named_combo_box()? {
                    None
                } else {
                    self.spoken_text(Field::Name)?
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
            MsaaRead::FocusedWithin => Some(PropertyValue::Flag(self.focused_within()?)),
            MsaaRead::Address => {
                let ids = self.platform.object_ids(self.object);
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
            // NVDA's object speech reads the text of an object with one
            // (`speech/speech.py` 905 to 921): of MSAA objects, an edit
            // control's client object's, its `accState` this read's.
            MsaaRead::TextSummary => {
                if self.is_edit()? {
                    let states = self.state_field()?;
                    crate::edit::summary(self.platform, self.object, self.window, states)?
                        .map(PropertyValue::TextSummary)
                } else {
                    None
                }
            }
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
    // (`NVDAObjects/IAccessible/__init__.py` 1782 to 1816): IAccessible2's
    // group position, once an object is read through `IAccessible2`; the
    // encoded descriptions of the Qt class and the app modules that set
    // them; and the child id with its parent's child count, for
    // `allowIAccessibleChildIDAndChildCountForPositionInfo`, which no
    // class Verbatim reads sets, and `guessObjectPositionInformationWhenUnavailable`,
    // off by default and not in the settings file.
    fn read_place(&mut self) -> Call<Place> {
        const LIST_ITEM: i32 = 34;
        const CHECK_BUTTON: i32 = 44;
        const LIST_VIEW_ROLES: [i32; 3] = [LIST_ITEM, CHECK_BUTTON, ROLE_MENU_ITEM];
        let role = self.role_field()?;
        let facts = facts(self.platform, self.window)?;
        let class = verbatim_window_classes::normalize(&facts.class);
        let list_item = match role {
            Some(role) if class == "SysListView32" => LIST_VIEW_ROLES.contains(&role),
            Some(LIST_ITEM) => matches!(class, "ATL:SysListView32" | "TPTShellList"),
            Some(_) | None => false,
        };
        if list_item {
            return self.list_view_place();
        }
        if self.tree_view_item()? && self.child_id() > 0 {
            return self.tree_view_place();
        }
        Ok(Place::default())
    }

    /// The child id NVDA's object has: the event's, else the one it is
    /// held by.
    fn child_id(&mut self) -> i32 {
        let ids = self.platform.object_ids(self.object);
        ids.event.map_or(ids.held_child, |event| event.child)
    }

    /// `ListItemWithoutColumnSupport._get_positionInfo`
    /// (`NVDAObjects/IAccessible/sysListView32.py` 463 to 466): the child id
    /// and the list's `LVM_GETITEMCOUNT`.
    fn list_view_place(&mut self) -> Call<Place> {
        let index = u32::try_from(self.child_id()).ok();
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
    /// with `_get_treeview_hItem` (50 to 61) and `_get_treeview_level` (63
    /// and 64): the level is `accValue` as a whole number, and the index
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
        let child = self.child_id();
        let mapped = self.platform.message(
            self.window,
            IntegerMessage::TreeViewItemOfChild,
            u64::from(child.cast_unsigned()),
            0,
        )?;
        // A tree view before comctl 6 names its item by the child id.
        let item = if mapped == 0 {
            i64::from(child)
        } else {
            mapped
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
        let Some(facts) = self.platform.window(self.window) else {
            return Err(CallError::Gone(GoneBy::Check));
        };
        // NVDA asks by the child id of the event.
        let ids = self.platform.object_ids(self.object);
        let child = ids.event.map_or(ids.held_child, |event| event.child);
        if !verbatim_window_classes::is_tree_view(&facts.class) || child <= 0 {
            return Ok(None);
        }
        let child = u64::from(child.cast_unsigned());
        let item =
            self.platform
                .message(self.window, IntegerMessage::TreeViewItemOfChild, child, 0)?;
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

    fn focused_within(&mut self) -> Call<bool> {
        let mut at = Some(self.object.clone());
        while let Some(object) = at {
            if let Value::I4(states) = self.platform.field(&object, Field::State)?
                && states_of_msaa(states).contains(State::Focused)
            {
                return Ok(true);
            }
            // A simple child's parent is its object at child 0, as the
            // walk's (`node.rs`, `parent`).
            at = if self.platform.object_ids(&object).held_child > 0 {
                Some(self.platform.object_child(&object, 0))
            } else {
                self.platform.object_parent(&object)?
            };
        }
        Ok(false)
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
    if platform.object_ids(object).held_child > 0 {
        return Ok(Some((platform.object_child(object, 0), window)));
    }
    // A window's own object, NVDA's `WindowRoot`, as the walk judges it.
    let at_window = platform
        .object_address(object)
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
    let Some(parent) = platform.ancestor(window, crate::platform::Ancestor::Parent) else {
        return Ok(None);
    };
    if platform.desktop() == Some(parent) {
        return Ok(None);
    }
    let client = platform.object(crate::node::client_ids(parent))?;
    Ok(Some((client, parent)))
}

/// A field a role or a state set is judged beside: NVDA reads a failed
/// `accRole` or `accState` as 0 there
/// (`IAccessibleHandler.calculateNvdaRole`, `calculateNvdaStates`), so only
/// a refusal or a defect fails the property being read.
fn beside(read: Call<Option<i32>>) -> Call<Option<i32>> {
    match read {
        Ok(number) => Ok(number),
        Err(error @ (CallError::Refused | CallError::Defect)) => Err(error),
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
) -> bool {
    let ids = platform.object_ids(object);
    ids.held_child == 0
        && ids
            .event
            .is_some_and(|event| event.object == objid::CLIENT && event.child == 0)
}
