//! What an object is called.

use super::{ObjectSays, OfObject, OfPlain};
use crate::node::given;
use crate::platform::{Apis, Call, Field, MsaaObject, Platform, TextField, Value};
use crate::values::{Msaa, Plain, beside};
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
    /// a window, is a combo box whose name is not blank. A combo box whose name
    /// fails has none, as NVDA's getter has it (973 to 977).
    fn in_named_combo_box(&mut self) -> Call<bool> {
        if self.role_beside()? != Some(Role::EditableText) {
            return Ok(false);
        }
        let Some(mut above) = object_above(self.platform, self.object, self.window.handle())?
        else {
            return Ok(false);
        };
        let mut role = self.role_above(&above)?;
        if role == Some(Role::Window) {
            let next = match &above {
                Above::Object(parent, window) => object_above(self.platform, parent, *window)?,
                Above::Plain(window) => window_above(self.platform, *window)?,
            };
            let Some(next) = next else {
                return Ok(false);
            };
            role = self.role_above(&next)?;
            above = next;
        }
        let (Above::Object(parent, window), Some(Role::ComboBox)) = (above, role) else {
            return Ok(false);
        };
        let name = beside(self.other(&parent, window).text(TextField::Name))?;
        Ok(name.is_some_and(|name| !name.is_empty()))
    }

    fn role_above(&mut self, above: &Above<P>) -> Call<Option<Role>> {
        match above {
            Above::Object(object, window) => self.other(object, *window).role_beside(),
            Above::Plain(_) => Ok(Some(Role::Window)),
        }
    }
}

/// What is above an object, by NVDA's parent rules for MSAA.
enum Above<P: Apis> {
    /// This object, in this window.
    Object(MsaaObject<P>, WindowHandle),
    /// This window, whose own object cannot be fetched: NVDA's plain `Window`, whose
    /// role is a window's (`NVDAObjects/window/__init__.py` 193).
    Plain(WindowHandle),
}

/// What is above `object`, in `window`, by NVDA's parent rules for MSAA,
/// read as MSAA: a simple child's object at child 0, a window object's
/// parent window's client, else `accParent`, or what
/// [`window_above`] gives when that fails, gives none or gives one in no window
/// (`NVDAObjects/IAccessible/__init__.py` 1229 to 1261, `accParent` in
/// `IAccessibleHandler/__init__.py` 472 to 490). None at the top.
fn object_above<P: Apis>(
    platform: &mut Platform<P>,
    object: &MsaaObject<P>,
    window: WindowHandle,
) -> Call<Option<Above<P>>> {
    if platform.object_ids(object)?.held_child > 0 {
        let whole = platform.object_child(object, 0)?;
        return Ok(Some(Above::Object(whole, window)));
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
    if !window_object {
        let above = given(
            platform.object_parent(object),
            "an edit field's parent goes on by window",
        )?;
        if let Some(above) = above.flatten() {
            let of = platform.object_window(&above);
            if let Some(of) = given(of, "an edit field's parent in no window goes on by window")? {
                return Ok(Some(Above::Object(above, of)));
            }
        }
    }
    window_above(platform, window)
}

/// What is above `window`: its parent window's client object, or that window where the
/// object cannot be fetched (`NVDAObjects/window/__init__.py` 287 to 293,
/// `NVDAObjects/__init__.py` 262 to 270). None where that is the desktop or there is
/// none.
fn window_above<P: Apis>(
    platform: &mut Platform<P>,
    window: WindowHandle,
) -> Call<Option<Above<P>>> {
    let Some(parent) = platform.ancestor(window, crate::platform::Ancestor::Parent)? else {
        return Ok(None);
    };
    if platform.desktop()? == Some(parent) {
        return Ok(None);
    }
    let client = platform.object(crate::node::client_ids(parent));
    Ok(Some(
        match given(client, "a window above an edit field is plain")? {
            Some(client) => Above::Object(client, parent),
            None => Above::Plain(parent),
        },
    ))
}

#[cfg(test)]
mod tests;
