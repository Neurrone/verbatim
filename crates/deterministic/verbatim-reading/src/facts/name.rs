//! What an object is called.

use super::{ObjectSays, OfObject, OfPlain};
use crate::platform::{Apis, Call, Field, MsaaObject, Platform, TextField, Value};
use crate::values::{Msaa, Plain};
use verbatim_model::objects::{CHILDID_SELF, objid};
use verbatim_model::property::props;
use verbatim_model::{Role, WindowHandle};
use verbatim_window_facts::Windows as _;

/// A combo box's name is not its edit field's too, whose own name NVDA drops.
impl OfObject for props::Name {
    const SAYS: ObjectSays = ObjectSays::CALLS_AND_CAN_MISS;

    fn read<P: Apis>(from: &mut Msaa<'_, P>) -> Call<Option<String>> {
        if from.in_named_combo_box()? {
            return Ok(Some(String::new()));
        }
        from.text(TextField::Name)
    }
}

/// The window's text, none when it is empty.
impl OfPlain for props::Name {
    fn read<P: Apis>(from: &mut Plain<'_, P>) -> Call<Option<String>> {
        Ok((!from.facts.text.is_empty()).then(|| from.facts.text.clone()))
    }
}

impl<P: Apis> Msaa<'_, P> {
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
            .text(TextField::Name)?
            .is_some_and(|name| !name.is_empty()))
    }
}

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
        .is_some_and(|ids| ids.object == objid::WINDOW && ids.child == CHILDID_SELF);
    let window_object = at_window
        && crate::platform::or_none(
            platform.field(object, Field::Role),
            "a window object's role read",
        ) == Some(Value::I4(
            verbatim_windows_calls::api::msaa::numbers::role::WINDOW,
        ));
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

#[cfg(test)]
mod tests;
