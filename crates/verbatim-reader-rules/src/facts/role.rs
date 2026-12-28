//! What kind of control an object is.

use super::{ObjectSays, OfCache, OfObject, OfPlain, Reads};
use crate::platform::{Apis, Call, CallbackApis};
use crate::values::roles::{role_of_msaa, role_of_type, states_of_msaa, transform_role_states};
use crate::values::{Cached, Msaa, Plain, PlainField, beside, number_of, text_of, uia};
use verbatim_model::property::props;
use verbatim_model::{Role, StateSet};
use verbatim_windows_calls::api::Witnessed;
use verbatim_windows_calls::api::uia::UiaPropertyId;

/// What the role rule ([`Cached::role`]) reads.
pub(crate) const ROLE: &[UiaPropertyId] = &[
    uia::CONTROL_TYPE,
    uia::TOGGLE_STATE,
    uia::CLASS_NAME,
    uia::IS_DIALOG,
    uia::NATIVE_WINDOW,
];

impl OfCache for props::Role {
    const READS: Reads = Reads {
        ids: &[uia::CONTROL_TYPE],
        also: ROLE,
    };

    fn read<A: CallbackApis + Witnessed>(from: &mut Cached<'_, A>) -> Call<Option<Role>> {
        from.role().map(Some)
    }
}

impl OfObject for props::Role {
    const SAYS: ObjectSays = ObjectSays {
        calls_the_object: true,
        can_miss: true,
    };

    fn read<P: Apis>(from: &mut Msaa<'_, P>) -> Call<Option<Role>> {
        Ok(Some(if from.tree_view_item()? {
            // `TreeViewItem._get_role` (`sysTreeView32.py` 47 and 48).
            Role::TreeItem
        } else {
            from.role()?
        }))
    }
}

/// The window role, or the edit field's by its class.
impl OfPlain for props::Role {
    fn read<P: Apis>(from: &mut Plain<'_, P>) -> Call<Option<Role>> {
        Ok(Some(match from.field()? {
            PlainField::Edit | PlainField::Scintilla => Role::EditableText,
            PlainField::NoField => Role::Window,
        }))
    }
}

impl<A: CallbackApis + Witnessed> Cached<'_, A> {
    /// The role, judged once per read.
    pub(crate) fn role(&mut self) -> Call<Role> {
        if let Some(role) = self.role {
            return Ok(role);
        }
        let role = self.judge_role()?;
        self.role = Some(role);
        Ok(role)
    }

    /// `NVDAObjects/UIA/__init__.py` `_get_role` and `_get_isDialog`, from
    /// the cache. NVDA catches the failure of whether it is a dialog (1407 to
    /// 1412) and of its toggle state (1904 to 1908), and not of the class name,
    /// the control type and the element's own window, by which it is judged.
    fn judge_role(&mut self) -> Call<Role> {
        const DIALOGS: [&str; 6] = [
            "#32770",
            "NUIDialog",
            "Credential Dialog Xaml Host",
            "Shell_Dialog",
            "Shell_Flyout",
            "Shell_SystemDialog",
        ];
        let class = text_of(self.ask(uia::CLASS_NAME).or_fail()?);
        let class = class.as_str();
        let named = DIALOGS.contains(&class);
        if self.set_or_unset(uia::IS_DIALOG)? || (named && self.own_window()?.is_some()) {
            return Ok(Role::Dialog);
        }
        if matches!(class, "TermControl" | "WPFTermControl") {
            return Ok(Role::Terminal);
        }
        let role =
            number_of(&self.ask(uia::CONTROL_TYPE).or_fail()?).map_or(Role::Unknown, role_of_type);
        if role == Role::Button && number_of(&self.ask(uia::TOGGLE_STATE).or_unset()?).is_some() {
            return Ok(Role::ToggleButton);
        }
        Ok(role)
    }
}

impl<P: Apis> Msaa<'_, P> {
    /// The role, failed only by its own `accRole` read.
    pub(crate) fn role(&mut self) -> Call<Role> {
        let role = self.role_field()?.map_or(Role::Unknown, role_of_msaa);
        let states = beside(self.state_field())?.map_or(StateSet::new(), states_of_msaa);
        Ok(transform_role_states(role, states).0)
    }
}

#[cfg(test)]
mod tests;
