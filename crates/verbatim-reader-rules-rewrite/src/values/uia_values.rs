//! Each property's value read from a UI Automation element.

use verbatim_log::{self as log, Category};
use verbatim_model::objects::RuntimeId;
use verbatim_model::property::{Number, PropertyValue};
use verbatim_model::{
    CellPosition, LiveSetting, Pid, Role, State, StateSet, TableCounts, WindowHandle,
};
use verbatim_protocol::peer::{AppFailure, CachedId, UiaProperty};
use verbatim_windows_calls::api::program::{ReadOnly, Shape, StepRead};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::api::{Gated, Witnessed};
use verbatim_windows_calls::raw::Raw;

use super::asked::alone;
use super::roles::role_of_type;
use super::table_facts::Headers;
use super::{Asked, Nearest, cached, class_above, facts, own_window_read, rect, uia};
use crate::answers::{self, Attribute};
use crate::api_reads::{self, CachedRead, UiaConversion, UiaRead, uia_read};
use crate::platform::{
    Access, Ancestor, Apis, Call, CallError, CallErrorExt as _, CallbackApis, Platform, Tally,
    Value, WindowFacts, WindowReads,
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

/// UI Automation's `LiveSetting` of `number`: one it does not define fails the
/// property's read, as a value of a type no reader reads does.
const fn live_setting(number: i32) -> Call<LiveSetting> {
    match number {
        0 => Ok(LiveSetting::Off),
        1 => Ok(LiveSetting::Polite),
        2 => Ok(LiveSetting::Assertive),
        _ => Err(CallError::Failed(AppFailure::Unreadable)),
    }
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

/// What the states of a control whose role could not be read are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum UnreadRole {
    /// Unread: NVDA makes no object of it.
    Fails,
    /// Those of a control of no known role, which Core makes those of the role
    /// it holds ([`StateSet::of_role`]).
    Unknown,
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

    /// Asks the element's cache for a property ([`cached`]).
    pub(super) fn ask(&mut self, property: UiaPropertyId) -> Asked {
        cached(self.api, self.element, property)
    }

    /// The value of an element of the control type `control_type` as its cache
    /// has it: a progress bar's range value as a percentage of its range
    /// (`ProgressBar`, 2933 to 2952), or any other's `Value` pattern's, else its
    /// `RangeValue` pattern's as a whole number (2358 to 2375).
    pub(super) fn value(
        &mut self,
        control_type: Option<i32>,
        value: UiaPropertyId,
    ) -> Call<Option<String>> {
        if control_type == Some(uia::PROGRESS_BAR_TYPE) {
            let Some(range) = real_of(&self.ask(uia::RANGE_VALUE).or_fail()?) else {
                return Ok(given_text(self.ask(value).or_fail()?));
            };
            // A bound not given is UI Automation's default, 0.
            let low = real_of(&self.ask(uia::RANGE_MINIMUM).or_fail()?).unwrap_or(0.0);
            let high = real_of(&self.ask(uia::RANGE_MAXIMUM).or_fail()?).unwrap_or(0.0);
            let percent = if low.partial_cmp(&high) == Some(std::cmp::Ordering::Equal) {
                // No range: the raw value, as NVDA says it.
                range
            } else {
                (range - low) / (high - low) * 100.0
            };
            return Ok(Some(format!("{}%", finite(percent)?.rounded())));
        }
        if let Some(text) = given_text(self.ask(value).or_fail()?) {
            return Ok(Some(text));
        }
        let range = real_of(&self.ask(uia::RANGE_VALUE).or_fail()?);
        range.map(|range| Ok(finite(range)?.rounded())).transpose()
    }

    /// A flag, none for one whose read failed ([`Asked::or_unset`]), as NVDA
    /// reads all the states (`_get_states` and `_getReadOnlyState`, 1984 to
    /// 2119).
    fn flag_or_unset(&mut self, property: UiaPropertyId) -> Call<Option<bool>> {
        self.ask(property).or_unset().map(|value| flag_of(&value))
    }

    /// Whether a flag is set, by [`Self::flag_or_unset`].
    fn set_or_unset(&mut self, property: UiaPropertyId) -> Call<bool> {
        Ok(self.flag_or_unset(property)? == Some(true))
    }

    /// Whether a flag that UI Automation takes as set where the provider gives
    /// none is set: false only when it is clear. NVDA's property getters answer
    /// that default (`NVDAObjects/UIA/__init__.py` 2121 to 2128), and catch no
    /// failure of it; here a value not given reads as absent.
    fn unless_clear_or_fail(&mut self, property: UiaPropertyId) -> Call<bool> {
        Ok(self.ask(property).or_fail().map(|value| flag_of(&value))? != Some(false))
    }

    /// `first`'s count, and `second`'s when there is one, NVDA catching the
    /// failure of neither (2245 to 2320).
    fn counts_or_fail(
        &mut self,
        first: UiaPropertyId,
        second: Option<UiaPropertyId>,
    ) -> Call<(Option<u32>, Option<u32>)> {
        let first = self.ask(first).or_fail().map(|value| count_of(&value))?;
        let second = match second {
            Some(second) => self.ask(second).or_fail().map(|value| count_of(&value))?,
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
            UiaConversion::Text => Some(PropertyValue::Text(text_of(self.ask(first).or_fail()?))),
            // One that failed is empty (`_get_UIAFullDescription`, 1919 to
            // 1932), so the next is read.
            UiaConversion::FirstText => {
                Some(PropertyValue::Text(match (self.ask(first), second) {
                    (first, None) => text_of(first.or_fail()?),
                    (first, Some(second)) => match text_of(first.or_unset()?) {
                        text if text.is_empty() => text_of(self.ask(second).or_fail()?),
                        text => text,
                    },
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
            UiaConversion::States => Some(PropertyValue::States(self.states(UnreadRole::Fails)?)),
            UiaConversion::Count => {
                let count = self.ask(first).or_fail().map(|value| count_of(&value))?;
                let count = count.filter(|count| *count != 0);
                count.map(PropertyValue::Count)
            }
            UiaConversion::Flag => flag_of(&self.ask(first).or_fail()?).map(PropertyValue::Flag),
            UiaConversion::Rect => match self.ask(first).or_fail()? {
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
            UiaConversion::Process => count_of(&self.ask(first).or_fail()?)
                .and_then(Pid::known)
                .map(PropertyValue::Process),
            UiaConversion::Number => real_of(&self.ask(first).or_fail()?)
                .map(finite)
                .transpose()?
                .map(PropertyValue::Number),
            UiaConversion::Cell => match self.counts_or_fail(first, second)? {
                (Some(row), Some(column)) => Some(PropertyValue::Cell(CellPosition {
                    row: row.saturating_add(1),
                    column: column.saturating_add(1),
                })),
                (None, _) | (_, None) => None,
            },
            UiaConversion::TableCounts => {
                let (rows, columns) = self.counts_or_fail(first, second)?;
                (rows.is_some() || columns.is_some()).then(|| {
                    // A count not reported is 0 by the property's contract.
                    PropertyValue::TableCounts(TableCounts {
                        rows: rows.unwrap_or(0),
                        columns: columns.unwrap_or(0),
                    })
                })
            }
            UiaConversion::ValueFromSelection => Some(PropertyValue::Flag({
                let class = text_of(self.ask(uia::CLASS_NAME).or_fail()?);
                let looping = class.contains("LoopingSelector");
                let role = self.role()?;
                (role == Role::ComboBox || (role == Role::List && looping))
                    && self.lacks_value_pattern()?
            })),
            UiaConversion::NearestWindowClass => {
                Some(PropertyValue::Text(self.nearest_facts()?.class))
            }
            UiaConversion::NearestWindowShown => {
                Some(PropertyValue::Flag(self.nearest_facts()?.visible))
            }
            UiaConversion::ControlAndContent => Some(PropertyValue::Flag(
                self.unless_clear_or_fail(first)?
                    && match second {
                        Some(second) => self.unless_clear_or_fail(second)?,
                        None => false,
                    },
            )),
            UiaConversion::ControlType => Some(PropertyValue::Integer(
                number_of(&self.ask(first).or_fail()?).unwrap_or(uia::CUSTOM_TYPE),
            )),
            // NVDA catches no failure of it, and a landmark that is none is 0
            // (`NVDAObjects/UIA/web.py` 421 to 423).
            UiaConversion::LandmarkType => number_of(&self.ask(first).or_fail()?)
                .filter(|landmark| *landmark != 0)
                .map(PropertyValue::Integer),
            UiaConversion::NearestWindowControlId => {
                Some(PropertyValue::Integer(self.nearest_facts()?.control_id))
            }
            UiaConversion::NearestWindowParentClass => {
                let window = self.nearest_window()?;
                class_above(
                    &mut WindowReads::new(&mut *self.api),
                    window,
                    Ancestor::Parent,
                )?
                .map(PropertyValue::Text)
            }
            UiaConversion::NearestWindowTopLevelClass => {
                let window = self.nearest_window()?;
                class_above(
                    &mut WindowReads::new(&mut *self.api),
                    window,
                    Ancestor::Root,
                )?
                .map(PropertyValue::Text)
            }
            UiaConversion::Integer => {
                number_of(&self.ask(first).or_fail()?).map(PropertyValue::Integer)
            }
            UiaConversion::LiveSetting => number_of(&self.ask(first).or_fail()?)
                .map(live_setting)
                .transpose()?
                .map(PropertyValue::LiveSetting),
            // TODO(port): the drop-down list of a Windows Forms combo box.
            UiaConversion::WinFormsComboBoxList => None,
        })
    }

    /// The window the element is, from its cache.
    fn own_window(&mut self) -> Call<Option<WindowHandle>> {
        own_window_read(self.api, self.element)
    }

    /// Whether a combo box or a looping selector says that it has no `Value`
    /// pattern. One whose read of it failed is an ordinary control, whose
    /// ordinary value is read (`findOverlayClasses`, 1377 to 1402).
    fn lacks_value_pattern(&mut self) -> Call<bool> {
        let pattern = self.ask(uia::IS_VALUE_PATTERN_AVAILABLE);
        Ok(flag_of(&pattern.or_taken_as(Value::Bool(true))?) != Some(true))
    }

    /// The access key and the accelerator key as one text, without one that
    /// is empty. NVDA catches the failure of neither (1934 to 1949).
    fn shortcut(
        &mut self,
        first: UiaPropertyId,
        second: Option<UiaPropertyId>,
    ) -> Call<PropertyValue> {
        let mut keys = Vec::new();
        for key in [Some(first), second].into_iter().flatten() {
            keys.push(text_of(self.ask(key).or_fail()?));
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

    /// The role, or what `unread` takes in place of one whose read failed.
    fn role_or(&mut self, unread: UnreadRole) -> Call<Role> {
        match (self.role(), unread) {
            (Err(error @ CallError::Failed(_)), UnreadRole::Unknown) => {
                error.log_taken("a changed control's role, told as unread beside its states");
                Ok(Role::Unknown)
            }
            (role, UnreadRole::Fails | UnreadRole::Unknown) => role,
        }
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

    /// `NVDAObjects/UIA/__init__.py` `_get_states`, which asks the role only
    /// for a toggle state and an item that can be selected, so a role that
    /// failed fails the states of no other control.
    pub(super) fn states(&mut self, unread: UnreadRole) -> Call<StateSet> {
        // As of no known role, turned into the role's at the end.
        let mut role = Role::Unknown;
        let mut states = StateSet::new();
        let mut set = |state, holds| {
            if holds {
                states.insert(state);
            }
        };
        set(State::Focused, self.set_or_unset(uia::HAS_KEYBOARD_FOCUS)?);
        set(
            State::Focusable,
            self.set_or_unset(uia::IS_KEYBOARD_FOCUSABLE)?,
        );
        set(
            State::Disabled,
            self.flag_or_unset(uia::IS_ENABLED)? == Some(false),
        );
        set(State::Offscreen, self.set_or_unset(uia::IS_OFFSCREEN)?);
        if let Some(toggle) = number_of(&self.ask(uia::TOGGLE_STATE).or_unset()?) {
            role = self.role_or(unread)?;
            set(State::Checkable, true);
            set(State::Checked, toggle == 1);
            set(State::Mixed, toggle == 2);
        }
        let expand = number_of(&self.ask(uia::EXPAND_STATE).or_unset()?);
        set(State::Collapsed, expand == Some(0));
        set(State::Expanded, expand == Some(1));
        // An item that can be selected, whether it is or not
        // (`NVDAObjects/UIA/__init__.py` 2003 to 2022).
        if self.set_or_unset(uia::IS_SELECTION_ITEM_PATTERN_AVAILABLE)? {
            let selected = self.set_or_unset(uia::IS_SELECTED)?;
            role = self.role_or(unread)?;
            set(State::Selectable, true);
            set(State::Selected, selected);
        }
        set(State::Protected, self.set_or_unset(uia::IS_PASSWORD)?);
        set(State::Required, self.set_or_unset(uia::IS_REQUIRED)?);
        set(
            State::InvalidEntry,
            self.flag_or_unset(uia::IS_DATA_VALID)? == Some(false),
        );
        set(State::ReadOnly, self.set_or_unset(uia::VALUE_IS_READ_ONLY)?);
        set(
            State::MultiSelectable,
            self.set_or_unset(uia::CAN_SELECT_MULTIPLE)?,
        );
        // 2084 to 2099.
        let comment = match self.ask(uia::ANNOTATION_TYPES).or_unset()? {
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
        set(State::Dragging, self.set_or_unset(uia::IS_GRABBED)?);
        // TODO(port): a menu item's checked state in its legacy MSAA state, which
        // `PropertyId::LegacyState` answers and nothing uses yet.
        Ok(states.of_role(role))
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
    /// What the program that found it told. Where it told nothing, another asks,
    /// or calls.
    pub(super) told: Told,
    /// The headers that programs read, of it where it is a cell.
    pub(super) headers: &'a Headers<P::Element>,
    /// Whether its text can be selected, once asked.
    pub(super) selectable: Option<Call<Option<bool>>>,
}

/// What a program that found an element told of it beside its cache.
#[derive(Debug)]
pub(crate) struct Told {
    /// Of its text's document.
    pub(crate) read_only: ReadOnly,
    /// Of the item selected in it, as `FieldsAnswer::selected` has it.
    pub(crate) selected: Option<Raw>,
}

impl Told {
    /// Nothing.
    pub(crate) const fn none() -> Self {
        Self {
            read_only: None,
            selected: None,
        }
    }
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
            UiaRead::ContainingGrid => self.containing_grid()?.map(PropertyValue::RuntimeId),
            UiaRead::SelectedInContainer => self.selected_in_container()?.map(PropertyValue::Count),
            UiaRead::TextCanBeSelected => self.text_can_be_selected()?.map(PropertyValue::Flag),
            UiaRead::WindowLineCount => self.window_line_count()?.map(PropertyValue::Count),
            UiaRead::ControllerFor => self.controller_for()?.map(PropertyValue::RuntimeIds),
            UiaRead::RowHeaderText => self
                .header_text(uia::ROW_HEADER_ITEMS)?
                .map(PropertyValue::Text),
            UiaRead::ColumnHeaderText => self
                .header_text(uia::COLUMN_HEADER_ITEMS)?
                .map(PropertyValue::Text),
            UiaRead::Suggestions => {
                // One that failed is empty (1866 to 1871), and leaves whether
                // it has a text to say, and that leaves the id.
                let mut cached = self.cached();
                let id = text_of(cached.ask(uia::AUTOMATION_ID).or_unset()?);
                let field = cached.set_or_unset(uia::HAS_TEXT)?
                    || matches!(id.as_str(), "SearchTextBox" | "TextBox");
                if field {
                    // Its cache holds them, and none is read.
                    let open = (self.platform).cached_elements(self.element, uia::CONTROLLER_FOR);
                    let open = alone(open)?.is_some_and(|open| !open.is_empty());
                    Some(PropertyValue::Flag(open))
                } else {
                    None
                }
            }
        })
    }

    /// Whether its text can be selected (`NVDAObjects/UIA/__init__.py` 1481 to
    /// 1484), none for one with no text pattern or whose role makes its text
    /// navigable, which NVDA does not ask. NVDA catches no failure of it.
    fn text_can_be_selected(&mut self) -> Call<Option<bool>> {
        let mut cached = self.cached();
        if !cached.set_or_unset(uia::HAS_TEXT)? || cached.role()?.has_navigable_text() {
            return Ok(None);
        }
        if let Some(read) = self.selectable {
            return read;
        }
        let read = self.platform.text_can_be_selected(self.element);
        self.selectable = Some(read);
        read
    }

    /// The lines at the caret of the window the element is (`Window`'s classes,
    /// which NVDA gives such an element alone, 1493 to 1506), none for one that
    /// its own text makes one that edits text (1481 to 1491).
    fn window_line_count(&mut self) -> Call<Option<u32>> {
        let mut cached = self.cached();
        let Some(window) = cached.own_window()? else {
            return Ok(None);
        };
        let navigable = cached.set_or_unset(uia::HAS_TEXT)? && cached.role()?.has_navigable_text();
        if navigable || self.text_can_be_selected()? == Some(true) {
            return Ok(None);
        }
        super::window_line_count(self.platform, window)
    }

    /// The reader of its cache.
    pub(super) const fn cached(&mut self) -> Cached<'_, Gated<P, Tally>> {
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
            Ok(Some(document)) => self.platform.attribute(&document, uia::IS_READ_ONLY),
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

    /// The element's runtime id, read by `GetRuntimeId`: one that failed,
    /// or whose element has gone, is no identity, logged here as taken, and
    /// a refusal stops the run.
    fn runtime_id(&mut self) -> Call<Option<RuntimeId>> {
        let id = self.platform.runtime_id(self.element);
        Ok(answered(id, "a runtime id read, taken as no identity")?.map(Into::into))
    }

    /// The `Value` pattern's value, else the `RangeValue` pattern's as a
    /// whole number, asked only without the first
    /// (`NVDAObjects/UIA/__init__.py` 2358 to 2375), an empty value being one;
    /// a value of File Explorer's items, their name again, included, which Core
    /// leaves out (`objects::uia` there). A combo box, or a looping selector's list, with no `Value`
    /// pattern has its first selected element's name
    /// (`ComboBoxWithoutValuePattern`, 1377 to 1386 and 2746 to 2766); a
    /// progress bar its own ([`Cached::value`]). NVDA catches the failure of no property
    /// the value is made of, the class name and the control type included, by
    /// which it makes the object.
    fn value(&mut self, value: UiaPropertyId) -> Call<Option<String>> {
        let mut cached = self.cached();
        let class = text_of(cached.ask(uia::CLASS_NAME).or_fail()?);
        let control_type = number_of(&cached.ask(uia::CONTROL_TYPE).or_fail()?);
        let looping = class.contains("LoopingSelector");
        let selector = control_type == Some(uia::COMBO_BOX_TYPE)
            || (control_type == Some(uia::LIST_TYPE) && looping);
        if selector && cached.lacks_value_pattern()? {
            return self.selected_name();
        }
        cached.value(control_type, value)
    }

    /// The first selected element's name. NVDA answers none when any of its
    /// calls fails, a selected element that has gone among them (2762 to 2766).
    fn selected_name(&mut self) -> Call<Option<String>> {
        const TAKEN: &str = "a selected element's name, taken as none";
        if let Some(name) = self.told.selected.take() {
            return Ok(name_of(&name));
        }
        let read = self
            .platform
            .ask_alone(self.element, self.window, Shape::Selected)?;
        if let Some(StepRead::Selected(Ok(told))) = read {
            let told = told.map_err(Platform::<P>::failed);
            return Ok(answered(told, TAKEN)?.and_then(|name| name_of(&name)));
        }
        let selected = self.platform.elements(self.element, uia::SELECTED_ITEMS);
        let Some(first) = answered(selected, TAKEN)?.and_then(|all| all.into_iter().next()) else {
            return Ok(None);
        };
        let name = self
            .platform
            .current(&first, uia::NAME, Access::DefaultIfLacking);
        Ok(answered(name, TAKEN)?.and_then(given_text))
    }
}

/// The name a program read of a selected element, none where there is none.
fn name_of(read: &Raw) -> Option<String> {
    match answers::attribute(read) {
        Attribute::Value(name) => given_text(name),
        Attribute::Object | Attribute::Unreadable => None,
    }
}

/// A call's answer, or none where NVDA catches its failure and takes it as
/// none, an element gone included, logged here as `taken`; a refusal or a
/// replay's miss ends the read.
fn answered<T>(call: Call<T>, taken: &'static str) -> Call<Option<T>> {
    match call {
        Ok(answer) => Ok(Some(answer)),
        Err(error @ (CallError::Refused | CallError::Missed(_))) => Err(error),
        Err(error @ (CallError::Gone(_) | CallError::Failed(_) | CallError::Defect)) => {
            error.log_taken(taken);
            Ok(None)
        }
    }
}

/// `value`, when it is a flag.
pub(super) const fn flag_of(value: &Value) -> Option<bool> {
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

/// `value`, when it is a real number.
const fn real_of(value: &Value) -> Option<f64> {
    match value {
        Value::R8(number) => Some(*number),
        Value::Absent
        | Value::Bool(_)
        | Value::I4(_)
        | Value::Text(_)
        | Value::I4s(_)
        | Value::R8s(_)
        | Value::Mixed => None,
    }
}

/// `value`, when it is a text, an empty one included.
fn given_text(value: Value) -> Option<String> {
    match value {
        Value::Text(text) => Some(text),
        Value::Absent
        | Value::Bool(_)
        | Value::I4(_)
        | Value::R8(_)
        | Value::I4s(_)
        | Value::R8s(_)
        | Value::Mixed => None,
    }
}

/// `value`, when it is a count.
fn count_of(value: &Value) -> Option<u32> {
    number_of(value).and_then(|count| u32::try_from(count).ok())
}

/// `value`, when it is a whole number.
pub(super) const fn number_of(value: &Value) -> Option<i32> {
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
