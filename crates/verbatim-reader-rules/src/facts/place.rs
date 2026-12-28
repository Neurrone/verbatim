//! An item's place among its siblings and its level. UI Automation's are plain reads.

use super::{ObjectSays, OfObject};
use crate::platform::{Apis, Call, Field, Value};
use crate::values::msaa_values::ROLE_MENU_ITEM;
use crate::values::{Msaa, beside, facts};
use verbatim_model::Role;
use verbatim_model::property::props;
use verbatim_windows_calls::api::msaa::IntegerMessage;

/// An MSAA item's place among its siblings and its level, each none where
/// its class gives none: NVDA's `positionInfo`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Place {
    index: Option<u32>,
    total: Option<u32>,
    level: Option<u32>,
}

impl OfObject for props::PositionInSet {
    const SAYS: ObjectSays = ObjectSays {
        calls_the_object: true,
        can_miss: true,
    };

    fn read<P: Apis>(from: &mut Msaa<'_, P>) -> Call<Option<u32>> {
        Ok(from.place()?.index)
    }
}

impl OfObject for props::SetSize {
    const SAYS: ObjectSays = ObjectSays {
        calls_the_object: true,
        can_miss: true,
    };

    fn read<P: Apis>(from: &mut Msaa<'_, P>) -> Call<Option<u32>> {
        Ok(from.place()?.total)
    }
}

impl OfObject for props::Level {
    const SAYS: ObjectSays = ObjectSays {
        calls_the_object: true,
        can_miss: true,
    };

    fn read<P: Apis>(from: &mut Msaa<'_, P>) -> Call<Option<u32>> {
        Ok(from.place()?.level)
    }
}

impl<P: Apis> Msaa<'_, P> {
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
}

#[cfg(test)]
mod tests;
