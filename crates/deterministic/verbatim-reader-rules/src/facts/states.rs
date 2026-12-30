//! What state an object is in.

use super::{ObjectSays, OfCache, OfObject, OfPlain, Reads};
use crate::platform::{Apis, Call, CallbackApis, Platform, Value};
use crate::values::roles::{
    IA2_STATE_DEFUNCT, role_of_msaa, states_of_ia2, states_of_msaa, transform_role_states,
};
use crate::values::{Cached, Msaa, Plain, PlainField, Uia, answered, beside, number_of, seen, uia};
use verbatim_model::property::props;
use verbatim_model::{Role, State, StateSet};
use verbatim_windows_calls::api::Witnessed;
use verbatim_windows_calls::api::msaa::IntegerMessage;
use verbatim_windows_calls::api::msaa::numbers::role;
use verbatim_windows_calls::api::program::{ReadOnly, Shape, StepRead};

/// `NVDAObjects/UIA/__init__.py` `_get_states`, which asks the role only
/// for a toggle state and an item that can be selected, so a role that
/// failed fails the states of no other control.
///
/// It reads beyond its own ids the role rule's, which it asks, whether it is off
/// screen, and whether it has the text a worker asks for its read-only state. A
/// worker's read of the states is this and that call, which
/// [`Uia::read`] adds ([`Uia::document_is_read_only`]); an event's is this alone.
impl OfCache for props::States {
    const READS: Reads = Reads {
        ids: &[
            uia::HAS_KEYBOARD_FOCUS,
            uia::IS_KEYBOARD_FOCUSABLE,
            uia::IS_ENABLED,
            uia::TOGGLE_STATE,
            uia::EXPAND_STATE,
            uia::IS_SELECTION_ITEM_PATTERN_AVAILABLE,
            uia::IS_SELECTED,
            uia::CAN_SELECT_MULTIPLE,
            uia::IS_PASSWORD,
            uia::IS_REQUIRED,
            uia::IS_DATA_VALID,
            uia::VALUE_IS_READ_ONLY,
            uia::ANNOTATION_TYPES,
            uia::IS_GRABBED,
        ],
        also: &[
            uia::CONTROL_TYPE,
            uia::TOGGLE_STATE,
            uia::CLASS_NAME,
            uia::IS_DIALOG,
            uia::NATIVE_WINDOW,
            uia::IS_OFFSCREEN,
            uia::HAS_TEXT,
        ],
    };

    fn read<A: CallbackApis + Witnessed>(from: &mut Cached<'_, A>) -> Call<Option<StateSet>> {
        // As of no known role, turned into the role's at the end.
        let mut role = Role::Unknown;
        let mut states = StateSet::new();
        let mut set = |state, holds| {
            if holds {
                states.insert(state);
            }
        };
        set(State::Focused, from.set_or_unset(uia::HAS_KEYBOARD_FOCUS)?);
        set(
            State::Focusable,
            from.set_or_unset(uia::IS_KEYBOARD_FOCUSABLE)?,
        );
        set(
            State::Disabled,
            from.flag_or_unset(uia::IS_ENABLED)? == Some(false),
        );
        set(State::Offscreen, from.set_or_unset(uia::IS_OFFSCREEN)?);
        if let Some(toggle) = number_of(&from.ask(uia::TOGGLE_STATE).or_unset()?) {
            role = from.role()?;
            set(State::Checkable, true);
            set(State::Checked, toggle == uia::toggle_state::ON);
            set(State::Mixed, toggle == uia::toggle_state::INDETERMINATE);
        }
        let expand = number_of(&from.ask(uia::EXPAND_STATE).or_unset()?);
        set(
            State::Collapsed,
            expand == Some(uia::expand_state::COLLAPSED),
        );
        set(State::Expanded, expand == Some(uia::expand_state::EXPANDED));
        // An item that can be selected, whether it is or not
        // (`NVDAObjects/UIA/__init__.py` 2003 to 2022).
        if from.set_or_unset(uia::IS_SELECTION_ITEM_PATTERN_AVAILABLE)? {
            let selected = from.set_or_unset(uia::IS_SELECTED)?;
            role = from.role()?;
            set(State::Selectable, true);
            set(State::Selected, selected);
        }
        set(State::Protected, from.set_or_unset(uia::IS_PASSWORD)?);
        set(State::Required, from.set_or_unset(uia::IS_REQUIRED)?);
        set(
            State::InvalidEntry,
            from.flag_or_unset(uia::IS_DATA_VALID)? == Some(false),
        );
        set(State::ReadOnly, from.set_or_unset(uia::VALUE_IS_READ_ONLY)?);
        set(
            State::MultiSelectable,
            from.set_or_unset(uia::CAN_SELECT_MULTIPLE)?,
        );
        // 2084 to 2099.
        let comment = match from.ask(uia::ANNOTATION_TYPES).or_unset()? {
            Value::I4s(types) => types.contains(&uia::annotation::COMMENT),
            Value::Absent
            | Value::Bool(_)
            | Value::I4(_)
            | Value::R8(_)
            | Value::Text(_)
            | Value::R8s(_)
            | Value::Mixed => false,
        };
        set(State::HasComment, comment);
        set(State::Dragging, from.set_or_unset(uia::IS_GRABBED)?);
        // TODO(port): a menu item's checked state in its legacy MSAA state, which
        // `PropertyId::LegacyState` answers and nothing uses yet.
        Ok(Some(states.of_role(role)))
    }
}

/// The states. An `accState` that failed is 0 (1081 to 1086), so what the
/// window's style and `IAccessible2` add is read all the same.
impl OfObject for props::States {
    const SAYS: ObjectSays = ObjectSays::CALLS_AND_CAN_MISS;

    fn read<P: Apis>(from: &mut Msaa<'_, P>) -> Call<Option<StateSet>> {
        let states = beside(from.state_field())?.map_or(StateSet::new(), states_of_msaa);
        let role = beside(from.role_field())?.map_or(Role::Unknown, role_of_msaa);
        let mut states = transform_role_states(role, states).1;
        if from.multiline_edit()? {
            states.insert(State::Multiline);
        }
        if from.list_takes_several()? {
            states.insert(State::MultiSelectable);
        }
        let mut states = from.with_ia2_states(states)?;
        for state in beside(from.tree_view_check())?.unwrap_or_default().iter() {
            states.insert(state);
        }
        Ok(Some(states))
    }
}

/// Invisible and unavailable from the window's style, and focused in the one walk
/// that asks for it ([`Plain::says_it_is_focused`]).
impl OfPlain for props::States {
    fn read<P: Apis>(from: &mut Plain<'_, P>) -> Call<Option<StateSet>> {
        let mut states = StateSet::new();
        if !from.facts.visible {
            states.insert(State::Invisible);
        }
        if from.facts.disabled {
            states.insert(State::Disabled);
        }
        let multiline = match from.field()? {
            PlainField::Edit => from.facts.multiline,
            PlainField::Scintilla => true,
            PlainField::NoField => false,
        };
        if multiline {
            states.insert(State::Multiline);
        }
        if from.says_it_is_focused()? {
            states.insert(State::Focused);
        }
        Ok(Some(states))
    }
}

impl<P: Apis> Uia<'_, P> {
    /// Whether the document of an element's text is read-only, asked only when
    /// its `Value` pattern does not say whether it is: NVDA's
    /// `_getReadOnlyState` (`NVDAObjects/UIA/__init__.py` 2105 to 2119), by
    /// which a document read-only in part, whose attribute is mixed, is
    /// read-only. A call that failed is no, logged here as taken, as is one on
    /// an element gone since its cache was filled, whose name and role NVDA
    /// says all the same; a refusal ends the read.
    pub(crate) fn document_is_read_only(&mut self) -> Call<bool> {
        let mut cached = self.cached();
        if cached.flag_or_unset(uia::VALUE_IS_READ_ONLY)?.is_some()
            || !cached.set_or_unset(uia::HAS_TEXT)?
        {
            return Ok(false);
        }
        let taken = "a document's read-only attribute, taken as not read-only";
        let told = match self.told.read_only {
            Some(told) => Some(told),
            None => self.document_told()?,
        };
        if let Some(told) = told {
            let told = told.map_err(Platform::<P>::failed);
            return Ok(answered(told, taken)?.unwrap_or(false));
        }
        let attribute = match self.platform.document(self.element) {
            Ok(Some(document)) => self
                .platform
                .attribute(&document, uia::attribute::IS_READ_ONLY),
            Ok(None) => return Ok(false),
            Err(error) => Err(error),
        };
        Ok(match answered(attribute, taken)? {
            Some(Value::Bool(read_only)) => read_only,
            Some(Value::Mixed) => true,
            None
            | Some(
                Value::Absent
                | Value::I4(_)
                | Value::R8(_)
                | Value::Text(_)
                | Value::I4s(_)
                | Value::R8s(_),
            ) => false,
        })
    }

    /// What a program of its own told of the document's attribute, none where none
    /// ran, and the calls ask.
    fn document_told(&mut self) -> Call<ReadOnly> {
        let read = self
            .platform
            .ask_alone(self.element, self.window, Shape::ReadOnly)?;
        Ok(match read {
            Some(StepRead::ReadOnly(Ok(told))) => told,
            _ => None,
        })
    }
}

impl<P: Apis> Msaa<'_, P> {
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
        let window = seen(self.platform, self.window)?;
        let is_edit = window
            .class()
            .name()
            .is_some_and(|class| EDITS.contains(&class));
        Ok(is_edit && window.now.style.multiline())
    }

    /// Whether this is a list whose window's style lets several of its items be
    /// selected, which `accState` does not say of a classic one: NVDA's
    /// `sysListView32.List` (388 to 393) by the absence of `LVS_SINGLESEL`, and
    /// its `List` for any other window (`NVDAObjects/IAccessible/__init__.py`
    /// 2446 to 2454) by `LBS_EXTENDEDSEL`. NVDA asks a list view for that second
    /// bit too, where it is `LVS_ALIGNLEFT` and says nothing of selection, so it
    /// is not asked here. No call into the application.
    fn list_takes_several(&mut self) -> Call<bool> {
        let Some(role @ (role::LIST | role::GROUPING)) = beside(self.role_field())? else {
            return Ok(false);
        };
        let window = seen(self.platform, self.window)?;
        let style = window.now.style;
        Ok(if window.class().is("SysListView32") {
            style.list_view_takes_several()
        } else {
            role == role::LIST && style.list_box_takes_several()
        })
    }
}

#[cfg(test)]
mod tests;
