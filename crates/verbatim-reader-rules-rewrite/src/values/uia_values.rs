//! Each property's value read from a UI Automation element.

use verbatim_log::{self as log, Category};
use verbatim_model::objects::RuntimeId;
use verbatim_model::property::{Number, PropertyValue};
use verbatim_model::{CellPosition, Pid, Role, State, StateSet, TableCounts, WindowHandle};
use verbatim_protocol::peer::{AppFailure, CachedId, UiaProperty};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::api::{Gated, Witnessed};

use super::roles::role_of_type;
use super::{Nearest, cached, facts, own_window_read, parent_class, rect, uia};
use crate::api_reads::{self, CachedRead, UiaConversion, UiaRead, uia_read};
use crate::platform::{
    Access, Apis, Call, CallError, CallErrorExt as _, CallbackApis, Platform, Tally, Value,
    WindowFacts, WindowReads,
};

/// `value` as a text that no element is without, empty for one that gives
/// none: NVDA's getters answer a name, a description, an automation id, a
/// class name, a framework and a provider description so
/// (`NVDAObjects/UIA/__init__.py` 1851 to 1891).
pub(crate) fn text_of(value: Value) -> String {
    match value {
        Value::Text(text) => text,
        Value::Absent
        | Value::Bool(_)
        | Value::I4(_)
        | Value::R8(_)
        | Value::I4s(_)
        | Value::R8s(_)
        | Value::Mixed => String::new(),
    }
}

/// `number`, whose property's read fails when it is not finite, as a value
/// of a type no reader reads does.
fn finite(number: f64) -> Call<Number> {
    Number::finite(number).ok_or(CallError::Failed(AppFailure::Unreadable))
}

/// The values of an element's properties read from its cache and Windows'
/// own facts alone: what an event's handler reads of its sender, and what a
/// worker reads of the rest ([`Uia`]).
pub(super) struct Cached<'a, A: CallbackApis> {
    pub(super) api: &'a mut A,
    pub(super) element: &'a A::Element,
    /// Its nearest window, as the reader knows it.
    pub(super) nearest: Nearest,
    /// Its role, once judged in this read, of what the element itself says. A
    /// role rule that needs another element is Core's, by the parent it has read
    /// (`objects::uia` in Core).
    pub(super) role: Option<Role>,
}

impl<A: CallbackApis + Witnessed> Cached<'_, A> {
    /// What Windows says of the element's nearest window.
    ///
    /// # Errors
    ///
    /// [`CallError::Gone`] when it does not exist, and
    /// [`Self::nearest_window`]'s.
    fn nearest_facts(&mut self) -> Call<WindowFacts> {
        let window = self.nearest_window()?;
        facts(&mut WindowReads::new(&mut *self.api), window)
    }

    /// The element's nearest window.
    ///
    /// # Errors
    ///
    /// [`CallError::Defect`] when the reader asked for a nearest window's
    /// property on a path that did not read the window.
    fn nearest_window(&self) -> Call<WindowHandle> {
        match self.nearest {
            Nearest::Known(window) => Ok(window),
            Nearest::Unread => {
                log::defect!(
                    Category::Uia,
                    "a nearest window's property was asked where the window was not read"
                );
                Err(CallError::Defect)
            }
        }
    }

    /// A property from the element's cache ([`cached`]).
    fn cached(&mut self, property: UiaPropertyId) -> Call<Value> {
        cached(self.api, self.element, property)
    }

    /// A text, never missing: empty for an element that gives none, as
    /// UI Automation answers it ([`text_of`]).
    fn text(&mut self, property: UiaPropertyId) -> Call<String> {
        self.cached(property).map(text_of)
    }

    /// The `Value` pattern's value, `None` for an element without the
    /// pattern.
    fn value_text(&mut self, property: UiaPropertyId) -> Call<Option<String>> {
        Ok(match self.cached(property)? {
            Value::Text(text) => Some(text),
            Value::Absent
            | Value::Bool(_)
            | Value::I4(_)
            | Value::R8(_)
            | Value::I4s(_)
            | Value::R8s(_)
            | Value::Mixed => None,
        })
    }

    fn number(&mut self, property: UiaPropertyId) -> Call<Option<i32>> {
        self.cached(property).map(|value| number_of(&value))
    }

    /// A property whose failed read NVDA takes as one with no value, logged
    /// here as taken, so that the rest of the role and the states is read: all
    /// the states read (`_get_states` and `_getReadOnlyState`, 1998 to 2119),
    /// and of the role whether it is a dialog (1407 to 1412) and its toggle
    /// state (1904 to 1908). NVDA catches no failure of the class name, the
    /// control type and the element's own window, by which the role is judged,
    /// so those are read by [`Self::cached`] and fail what needs them.
    fn or_none(&mut self, property: UiaPropertyId) -> Call<Value> {
        match self.cached(property) {
            Err(error @ CallError::Failed(_)) => {
                error.log_taken("a property of a role or a state, taken as having no value");
                Ok(Value::Absent)
            }
            read => read,
        }
    }

    /// A state's flag, by [`Self::or_none`].
    fn state_flag(&mut self, property: UiaPropertyId) -> Call<Option<bool>> {
        self.or_none(property).map(|value| flag_of(&value))
    }

    /// Whether a state's flag is set, by [`Self::or_none`].
    fn state_set(&mut self, property: UiaPropertyId) -> Call<bool> {
        Ok(self.state_flag(property)? == Some(true))
    }

    fn flag(&mut self, property: UiaPropertyId) -> Call<Option<bool>> {
        self.cached(property).map(|value| flag_of(&value))
    }

    /// Whether a flag is set: false when it is clear or has no value.
    fn set(&mut self, property: UiaPropertyId) -> Call<bool> {
        Ok(self.flag(property)? == Some(true))
    }

    /// Whether a flag that UI Automation takes as set where the provider gives
    /// none is set: false only when it is clear. NVDA's property getters answer
    /// that default (`NVDAObjects/UIA/__init__.py` 2121 to 2128); here a value
    /// not given reads as absent.
    fn unless_clear(&mut self, property: UiaPropertyId) -> Call<bool> {
        Ok(self.flag(property)? != Some(false))
    }

    fn count(&mut self, property: UiaPropertyId) -> Call<Option<u32>> {
        let number = self.number(property)?;
        Ok(number.and_then(|count| u32::try_from(count).ok()))
    }

    /// `first`'s count, and `second`'s when there is one.
    fn counts(
        &mut self,
        first: UiaPropertyId,
        second: Option<UiaPropertyId>,
    ) -> Call<(Option<u32>, Option<u32>)> {
        let first = self.count(first)?;
        let second = match second {
            Some(second) => self.count(second)?,
            None => None,
        };
        Ok((first, second))
    }

    pub(super) fn read(&mut self, id: CachedId) -> Call<Option<PropertyValue>> {
        let CachedRead { ids, conversion } = api_reads::cached(id);
        let [first, rest @ ..] = ids else {
            return Ok(None);
        };
        let first = *first;
        let second = rest.first().copied();
        Ok(match conversion {
            UiaConversion::Text => Some(PropertyValue::Text(self.text(first)?)),
            UiaConversion::FirstText => {
                let text = self.text(first)?;
                Some(PropertyValue::Text(match second {
                    Some(second) if text.is_empty() => self.text(second)?,
                    Some(_) | None => text,
                }))
            }
            UiaConversion::Shortcut => Some(self.shortcut(first, second)?),
            // An entered list's shortcut alone is said (`speech/speech.py`
            // 969 to 976), so no other role's is read.
            UiaConversion::ListShortcut => {
                if self.role()? == Role::List {
                    Some(self.shortcut(first, second)?)
                } else {
                    None
                }
            }
            UiaConversion::ControlTypeToRole => Some(PropertyValue::Role(self.role()?)),
            UiaConversion::States => Some(PropertyValue::States(self.states()?)),
            UiaConversion::Count => {
                let count = self.count(first)?.filter(|count| *count != 0);
                count.map(PropertyValue::Count)
            }
            UiaConversion::Flag => self.flag(first)?.map(PropertyValue::Flag),
            UiaConversion::Rect => match self.cached(first)? {
                Value::R8s(sides) => rect(&sides).map(PropertyValue::Rect),
                Value::Absent
                | Value::Bool(_)
                | Value::I4(_)
                | Value::R8(_)
                | Value::Text(_)
                | Value::I4s(_)
                | Value::Mixed => None,
            },
            UiaConversion::Window => self.own_window()?.map(PropertyValue::Window),
            UiaConversion::Process => self
                .count(first)?
                .and_then(Pid::known)
                .map(PropertyValue::Process),
            UiaConversion::Number => match self.cached(first)? {
                Value::R8(number) => Some(PropertyValue::Number(finite(number)?)),
                Value::Absent
                | Value::Bool(_)
                | Value::I4(_)
                | Value::Text(_)
                | Value::I4s(_)
                | Value::R8s(_)
                | Value::Mixed => None,
            },
            UiaConversion::Cell => match self.counts(first, second)? {
                (Some(row), Some(column)) => Some(PropertyValue::Cell(CellPosition {
                    row: row.saturating_add(1),
                    column: column.saturating_add(1),
                })),
                (None, _) | (_, None) => None,
            },
            UiaConversion::TableCounts => {
                let (rows, columns) = self.counts(first, second)?;
                (rows.is_some() || columns.is_some()).then(|| {
                    // A count not reported is 0 by the property's contract.
                    PropertyValue::TableCounts(TableCounts {
                        rows: rows.unwrap_or(0),
                        columns: columns.unwrap_or(0),
                    })
                })
            }
            UiaConversion::ValueFromSelection => Some(PropertyValue::Flag({
                let class = self.text(uia::CLASS_NAME)?;
                let looping = class.contains("LoopingSelector");
                let role = self.role()?;
                !self.set(uia::IS_VALUE_PATTERN_AVAILABLE)?
                    && (role == Role::ComboBox || (role == Role::List && looping))
            })),
            UiaConversion::NearestWindowClass => {
                Some(PropertyValue::Text(self.nearest_facts()?.class))
            }
            UiaConversion::NearestWindowShown => {
                Some(PropertyValue::Flag(self.nearest_facts()?.visible))
            }
            UiaConversion::ControlAndContent => Some(PropertyValue::Flag(
                self.unless_clear(first)?
                    && match second {
                        Some(second) => self.unless_clear(second)?,
                        None => false,
                    },
            )),
            UiaConversion::ControlType => Some(PropertyValue::Integer(
                self.number(first)?.unwrap_or(uia::CUSTOM_TYPE),
            )),
            UiaConversion::NearestWindowControlId => {
                Some(PropertyValue::Integer(self.nearest_facts()?.control_id))
            }
            UiaConversion::NearestWindowParentClass => {
                let window = self.nearest_window()?;
                parent_class(&mut WindowReads::new(&mut *self.api), window)?
                    .map(PropertyValue::Text)
            }
            // TODO(port): the drop-down list of a Windows Forms combo box.
            UiaConversion::WinFormsComboBoxList => None,
        })
    }

    /// The window the element is, from its cache.
    fn own_window(&mut self) -> Call<Option<WindowHandle>> {
        own_window_read(self.api, self.element)
    }

    /// The access key and the accelerator key as one text, without one that
    /// is empty.
    fn shortcut(
        &mut self,
        first: UiaPropertyId,
        second: Option<UiaPropertyId>,
    ) -> Call<PropertyValue> {
        let mut keys = Vec::new();
        for key in [Some(first), second].into_iter().flatten() {
            keys.push(self.text(key)?);
        }
        keys.retain(|key| !key.is_empty());
        Ok(PropertyValue::Text(keys.join("  ")))
    }

    /// The role, judged once per read.
    fn role(&mut self) -> Call<Role> {
        if let Some(role) = self.role {
            return Ok(role);
        }
        let role = self.judge_role()?;
        self.role = Some(role);
        Ok(role)
    }

    /// `NVDAObjects/UIA/__init__.py` `_get_role` and `_get_isDialog`, from
    /// the cache.
    fn judge_role(&mut self) -> Call<Role> {
        const DIALOGS: [&str; 6] = [
            "#32770",
            "NUIDialog",
            "Credential Dialog Xaml Host",
            "Shell_Dialog",
            "Shell_Flyout",
            "Shell_SystemDialog",
        ];
        let class = self.text(uia::CLASS_NAME)?;
        let class = class.as_str();
        let named = DIALOGS.contains(&class);
        if self.state_set(uia::IS_DIALOG)? || (named && self.own_window()?.is_some()) {
            return Ok(Role::Dialog);
        }
        if matches!(class, "TermControl" | "WPFTermControl") {
            return Ok(Role::Terminal);
        }
        let role = self
            .number(uia::CONTROL_TYPE)?
            .map_or(Role::Unknown, role_of_type);
        Ok(
            if role == Role::Button && number_of(&self.or_none(uia::TOGGLE_STATE)?).is_some() {
                Role::ToggleButton
            } else {
                role
            },
        )
    }

    /// `NVDAObjects/UIA/__init__.py` `_get_states`, which asks the role only
    /// for a toggle state and an item that can be selected, so a role that
    /// failed fails the states of no other control.
    fn states(&mut self) -> Call<StateSet> {
        let mut states = StateSet::new();
        let mut set = |state, holds| {
            if holds {
                states.insert(state);
            }
        };
        set(State::Focused, self.state_set(uia::HAS_KEYBOARD_FOCUS)?);
        set(
            State::Focusable,
            self.state_set(uia::IS_KEYBOARD_FOCUSABLE)?,
        );
        set(
            State::Disabled,
            self.state_flag(uia::IS_ENABLED)? == Some(false),
        );
        set(State::Offscreen, self.state_set(uia::IS_OFFSCREEN)?);
        if let Some(toggle) = self
            .or_none(uia::TOGGLE_STATE)
            .map(|value| number_of(&value))?
        {
            let role = self.role()?;
            let button = role == Role::ToggleButton;
            set(State::Checkable, !button && role != Role::CheckBox);
            set(
                if button {
                    State::Pressed
                } else {
                    State::Checked
                },
                toggle == 1,
            );
            // NVDA's half pressed for a toggle button, half checked
            // otherwise (`NVDAObjects/UIA/__init__.py` 2073 to 2077).
            set(
                if button {
                    State::HalfPressed
                } else {
                    State::Mixed
                },
                toggle == 2,
            );
        }
        let expand = self
            .or_none(uia::EXPAND_STATE)
            .map(|value| number_of(&value))?;
        set(State::Collapsed, expand == Some(0));
        set(State::Expanded, expand == Some(1));
        // An item that can be selected, whether it is or not
        // (`NVDAObjects/UIA/__init__.py` 2003 to 2022).
        if self.state_set(uia::IS_SELECTION_ITEM_PATTERN_AVAILABLE)? {
            let selected = self.state_set(uia::IS_SELECTED)?;
            let radio = self.role()? == Role::RadioButton;
            set(
                if radio {
                    State::Checkable
                } else {
                    State::Selectable
                },
                true,
            );
            set(
                if radio {
                    State::Checked
                } else {
                    State::Selected
                },
                selected,
            );
        }
        set(State::Protected, self.state_set(uia::IS_PASSWORD)?);
        set(State::Required, self.state_set(uia::IS_REQUIRED)?);
        set(
            State::InvalidEntry,
            self.state_flag(uia::IS_DATA_VALID)? == Some(false),
        );
        set(State::ReadOnly, self.state_set(uia::VALUE_IS_READ_ONLY)?);
        set(
            State::MultiSelectable,
            self.state_set(uia::CAN_SELECT_MULTIPLE)?,
        );
        // 2084 to 2099.
        let comment = match self.or_none(uia::ANNOTATION_TYPES)? {
            Value::I4s(types) => types.contains(&uia::COMMENT_ANNOTATION),
            Value::Absent
            | Value::Bool(_)
            | Value::I4(_)
            | Value::R8(_)
            | Value::Text(_)
            | Value::R8s(_)
            | Value::Mixed => false,
        };
        set(State::HasComment, comment);
        set(State::Dragging, self.state_set(uia::IS_GRABBED)?);
        // TODO(port): a menu item's checked state in its legacy MSAA state.
        Ok(states)
    }

    /// A cached property that is a real number, none otherwise.
    fn real(&mut self, property: UiaPropertyId) -> Call<Option<f64>> {
        Ok(match self.cached(property)? {
            Value::R8(number) => Some(number),
            Value::Absent
            | Value::Bool(_)
            | Value::I4(_)
            | Value::Text(_)
            | Value::I4s(_)
            | Value::R8s(_)
            | Value::Mixed => None,
        })
    }
}

/// A UI Automation element's properties as a worker reads them: from its
/// cache by [`Cached`], and the ones whose read calls into the
/// application.
pub(super) struct Uia<'a, P: Apis> {
    pub(super) platform: &'a mut Platform<P>,
    pub(super) element: &'a P::Element,
    /// Its nearest window.
    pub(super) window: WindowHandle,
}

impl<P: Apis> Uia<'_, P> {
    pub(super) fn read(&mut self, property: UiaProperty) -> Call<Option<PropertyValue>> {
        Ok(match uia_read(property).ok_or(CallError::Defect)? {
            UiaRead::Cached(id) => match self.cached().read(id)? {
                Some(PropertyValue::States(mut states)) => {
                    if self.document_is_read_only()? {
                        states.insert(State::ReadOnly);
                    }
                    Some(PropertyValue::States(states))
                }
                read => read,
            },
            UiaRead::Value => self.value(uia::VALUE)?.map(PropertyValue::Text),
            UiaRead::RuntimeId => self.runtime_id()?.map(PropertyValue::RuntimeId),
            UiaRead::Suggestions => {
                let mut cached = self.cached();
                let id = cached.text(uia::AUTOMATION_ID)?;
                let field = cached.set(uia::HAS_TEXT)?
                    || matches!(id.as_str(), "SearchTextBox" | "TextBox");
                if field {
                    let open = self.platform.elements(self.element, uia::CONTROLLER_FOR)?;
                    Some(PropertyValue::Flag(!open.is_empty()))
                } else {
                    None
                }
            }
        })
    }

    /// The reader of its cache.
    const fn cached(&mut self) -> Cached<'_, Gated<P, Tally>> {
        Cached {
            api: self.platform.api(),
            element: self.element,
            nearest: Nearest::Known(self.window),
            role: None,
        }
    }

    /// Whether the document of an element's text is read-only, asked only when
    /// its `Value` pattern does not say whether it is: NVDA's
    /// `_getReadOnlyState` (`NVDAObjects/UIA/__init__.py` 2105 to 2119), by
    /// which a document read-only in part, whose attribute is mixed, is
    /// read-only. A call that failed is no, logged here as taken, as is one on
    /// an element gone since its cache was filled, whose name and role NVDA
    /// says all the same; a refusal ends the read.
    fn document_is_read_only(&mut self) -> Call<bool> {
        let mut cached = self.cached();
        if cached.state_flag(uia::VALUE_IS_READ_ONLY)?.is_some()
            || !cached.state_set(uia::HAS_TEXT)?
        {
            return Ok(false);
        }
        let attribute = match self.platform.document(self.element) {
            Ok(Some(document)) => self.platform.attribute(&document, uia::IS_READ_ONLY),
            Ok(None) => return Ok(false),
            Err(error) => Err(error),
        };
        match attribute {
            Ok(Value::Bool(read_only)) => Ok(read_only),
            Ok(Value::Mixed) => Ok(true),
            Ok(
                Value::Absent
                | Value::I4(_)
                | Value::R8(_)
                | Value::Text(_)
                | Value::I4s(_)
                | Value::R8s(_),
            ) => Ok(false),
            Err(error @ (CallError::Refused | CallError::Missed(_))) => Err(error),
            Err(error @ (CallError::Gone(_) | CallError::Failed(_) | CallError::Defect)) => {
                error.log_taken("a document's read-only attribute, taken as not read-only");
                Ok(false)
            }
        }
    }

    /// The element's runtime id, read by `GetRuntimeId`: one that failed,
    /// or whose element has gone, is no identity, logged here as taken, and
    /// a refusal stops the run.
    fn runtime_id(&mut self) -> Call<Option<RuntimeId>> {
        match self.platform.runtime_id(self.element) {
            Ok(id) => Ok(Some(id.into())),
            Err(error @ (CallError::Refused | CallError::Missed(_))) => Err(error),
            Err(error @ (CallError::Gone(_) | CallError::Failed(_) | CallError::Defect)) => {
                error.log_taken("a runtime id read, taken as no identity");
                Ok(None)
            }
        }
    }

    /// The `Value` pattern's value, else the `RangeValue` pattern's as a
    /// whole number (`NVDAObjects/UIA/__init__.py` 2370 to 2375), an empty
    /// value being one; none for File Explorer's items, whose value is their
    /// name again (NVDA's `UIItem`). A combo box, or a looping selector's list, with no
    /// `Value` pattern has its first selected element's name
    /// (`ComboBoxWithoutValuePattern`, 1377 to 1386 and 2746 to 2766); a
    /// progress bar its range value as a percentage of its range
    /// (`ProgressBar`, 2933 to 2952).
    fn value(&mut self, value: UiaPropertyId) -> Call<Option<String>> {
        let mut cached = self.cached();
        let class = cached.text(uia::CLASS_NAME)?;
        if class == "UIItem" {
            return Ok(None);
        }
        let control_type = cached.number(uia::CONTROL_TYPE)?;
        let looping = class.contains("LoopingSelector");
        let selector = control_type == Some(uia::COMBO_BOX_TYPE)
            || (control_type == Some(uia::LIST_TYPE) && looping);
        if selector && !cached.set(uia::IS_VALUE_PATTERN_AVAILABLE)? {
            let selected = self.platform.elements(self.element, uia::SELECTED_ITEMS)?;
            let Some(first) = selected.into_iter().next() else {
                return Ok(None);
            };
            return Ok(
                match self.platform.current(&first, uia::NAME, Access::Plain)? {
                    Value::Text(name) => Some(name),
                    Value::Absent
                    | Value::Bool(_)
                    | Value::I4(_)
                    | Value::R8(_)
                    | Value::I4s(_)
                    | Value::R8s(_)
                    | Value::Mixed => None,
                },
            );
        }
        let range = cached.real(uia::RANGE_VALUE)?;
        if control_type == Some(uia::PROGRESS_BAR_TYPE) {
            let Some(range) = range else {
                return cached.value_text(value);
            };
            // A bound not given is UI Automation's default, 0.
            let low = cached.real(uia::RANGE_MINIMUM)?.unwrap_or(0.0);
            let high = cached.real(uia::RANGE_MAXIMUM)?.unwrap_or(0.0);
            let percent = if low.partial_cmp(&high) == Some(std::cmp::Ordering::Equal) {
                // No range: the raw value, as NVDA says it.
                range
            } else {
                (range - low) / (high - low) * 100.0
            };
            return Ok(Some(format!("{}%", finite(percent)?.rounded())));
        }
        if let Some(text) = cached.value_text(value)? {
            return Ok(Some(text));
        }
        range.map(|range| Ok(finite(range)?.rounded())).transpose()
    }
}

/// `value`, when it is a flag.
const fn flag_of(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(flag) => Some(*flag),
        Value::Absent
        | Value::I4(_)
        | Value::R8(_)
        | Value::Text(_)
        | Value::I4s(_)
        | Value::R8s(_)
        | Value::Mixed => None,
    }
}

/// `value`, when it is a whole number.
const fn number_of(value: &Value) -> Option<i32> {
    match value {
        Value::I4(number) => Some(*number),
        Value::Absent
        | Value::Bool(_)
        | Value::R8(_)
        | Value::Text(_)
        | Value::I4s(_)
        | Value::R8s(_)
        | Value::Mixed => None,
    }
}
