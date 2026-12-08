//! An object's properties, from what its interface gives: the property
//! table's conversions (`verbatim_model::property`), with NVDA's rules for
//! roles and states.

use verbatim_model::property::{
    MsaaRead, Number, PropertyAnswer, PropertyId, PropertyValue, PropertyValues, RuntimeId,
    UiaConversion, WindowRead,
};
use verbatim_model::request::HeldIds;
use verbatim_model::{CellPosition, Pid, Rect, Role, State, StateSet, TableCounts, WindowHandle};

use crate::platform::{Access, Call, CallError, Field, Platform, Value};
use crate::text;

/// UI Automation's numbers for the properties the rules name.
pub mod uia {
    #![expect(missing_docs, reason = "each is UI Automation's own name")]
    pub const CONTROL_TYPE: i32 = 30003;
    pub const NAME: i32 = 30005;
    pub const HAS_KEYBOARD_FOCUS: i32 = 30008;
    pub const IS_KEYBOARD_FOCUSABLE: i32 = 30009;
    pub const IS_ENABLED: i32 = 30010;
    pub const AUTOMATION_ID: i32 = 30011;
    pub const CLASS_NAME: i32 = 30012;
    pub const IS_PASSWORD: i32 = 30019;
    pub const NATIVE_WINDOW: i32 = 30020;
    pub const IS_OFFSCREEN: i32 = 30022;
    pub const IS_REQUIRED: i32 = 30025;
    pub const HAS_TEXT: i32 = 30040;
    pub const VALUE_IS_READ_ONLY: i32 = 30046;
    pub const RANGE_VALUE: i32 = 30047;
    pub const SELECTED_ITEMS: i32 = 30059;
    pub const EXPAND_STATE: i32 = 30070;
    pub const IS_SELECTED: i32 = 30079;
    pub const TOGGLE_STATE: i32 = 30086;
    pub const IS_DATA_VALID: i32 = 30103;
    pub const CONTROLLER_FOR: i32 = 30104;
    pub const IS_DIALOG: i32 = 30174;
    /// The text attribute of a range's language.
    pub const CULTURE: i32 = 40004;
}

/// An object, in the interface it is read through.
#[derive(Debug)]
pub enum Object<P: Platform> {
    /// A UI Automation element.
    Uia(P::Element),
    /// An MSAA object.
    Msaa(P::Object),
}

impl<P: Platform> Clone for Object<P> {
    fn clone(&self) -> Self {
        match self {
            Self::Uia(element) => Self::Uia(element.clone()),
            Self::Msaa(object) => Self::Msaa(object.clone()),
        }
    }
}

/// What NVDA's rules read of a role beyond its control type.
const ROLE: &[i32] = &[
    uia::CONTROL_TYPE,
    uia::TOGGLE_STATE,
    uia::CLASS_NAME,
    uia::IS_DIALOG,
    uia::NATIVE_WINDOW,
];

/// The UI Automation properties cached to answer `set`.
#[must_use]
pub fn cache_for(set: &[PropertyId]) -> Vec<i32> {
    let mut cache = vec![uia::NATIVE_WINDOW];
    for id in set {
        cache.extend(id.entry().uia.map_or(&[][..], |read| read.cached));
        cache.extend_from_slice(match id {
            PropertyId::Role => ROLE,
            PropertyId::States => &[
                uia::CONTROL_TYPE,
                uia::TOGGLE_STATE,
                uia::CLASS_NAME,
                uia::IS_DIALOG,
                uia::IS_OFFSCREEN,
            ],
            PropertyId::Value => &[uia::RANGE_VALUE, uia::CLASS_NAME],
            PropertyId::Name
            | PropertyId::Description
            | PropertyId::KeyboardShortcut
            | PropertyId::PositionInSet
            | PropertyId::SetSize
            | PropertyId::Level
            | PropertyId::Rect
            | PropertyId::ClassName
            | PropertyId::AutomationId
            | PropertyId::NativeWindow
            | PropertyId::Process
            | PropertyId::RuntimeId
            | PropertyId::HasKeyboardFocus
            | PropertyId::HasTextPattern
            | PropertyId::RangeValue
            | PropertyId::Cell
            | PropertyId::TableCounts
            | PropertyId::TextSummary
            | PropertyId::ValueFromSelection
            | PropertyId::Suggestions
            | PropertyId::HasValuePattern
            | PropertyId::WindowClass
            | PropertyId::ComboBoxList
            | PropertyId::ParentAutomationId
            | PropertyId::ChildCount
            | PropertyId::FocusedWithin
            | PropertyId::MsaaAddress
            | PropertyId::WindowShown
            | PropertyId::IsContent
            | PropertyId::UiaProvider => &[],
        });
    }
    cache.sort_unstable();
    cache.dedup();
    cache
}

/// What a read reads from: an object, or a window alone.
pub enum Source<'a, P: Platform> {
    /// `set` of an object, a UI Automation one's from its cache
    /// ([`cache_for`]).
    Object(&'a Object<P>, &'a [PropertyId]),
    /// A set of a window's own facts, which needs no object.
    Window(&'a WindowSet),
}

impl<P: Platform> Clone for Source<'_, P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Platform> Copy for Source<'_, P> {}

/// The properties of `source` in `window`. A property whose read fails has
/// no value.
///
/// # Errors
///
/// [`CallError::Gone`] when the object or window is no longer there.
pub fn read<P: Platform>(
    platform: &mut P,
    window: WindowHandle,
    source: Source<'_, P>,
) -> Call<PropertyValues> {
    let read = match source {
        Source::Object(object, set) => answers(set.iter().map(|&id| (id, id)), |id| match object {
            Object::Uia(element) => Uia {
                platform,
                element,
                nearest: Some(window),
            }
            .read(id),
            Object::Msaa(object) => Msaa {
                platform,
                object,
                window,
            }
            .read(id),
        }),
        Source::Window(set) => answers(set.0.iter().copied(), |fact| {
            fact.map_or(Ok(None), |fact| match fact {
                WindowAnswer::Fact(fact) => read_window(platform, window, fact),
                WindowAnswer::Address => Ok(Some(client_address(window))),
            })
        }),
    };
    read.map_err(CallError::from)
}

/// The properties `set` of a UI Automation element from its cache, as an
/// event's callback reads its sender, with its nearest window `nearest`,
/// `None` when the callback does not know it: a property of the nearest
/// window then has no value.
///
/// # Errors
///
/// [`Unread`] when the element or a window read is no longer there, or a
/// call was refused.
pub fn read_element<P: Platform>(
    platform: &mut P,
    element: &P::Element,
    nearest: Option<WindowHandle>,
    set: &[PropertyId],
) -> Result<PropertyValues, Unread> {
    answers(set.iter().map(|&id| (id, id)), |id| {
        Uia {
            platform: &mut *platform,
            element,
            nearest,
        }
        .read(id)
    })
}

/// Why a set of properties was not read: a property whose read merely
/// failed has no value instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unread {
    /// What was read is no longer there ([`CallError::Gone`]).
    Gone,
    /// A call was not made ([`CallError::Refused`]).
    Refused,
}

impl From<Unread> for CallError {
    fn from(unread: Unread) -> Self {
        match unread {
            Unread::Gone => Self::Gone,
            Unread::Refused => Self::Refused,
        }
    }
}

/// Each property's value by `value`: a read that fails has none, and one
/// not made fails the whole.
fn answers<T>(
    items: impl IntoIterator<Item = (PropertyId, T)>,
    mut value: impl FnMut(T) -> Call<Option<PropertyValue>>,
) -> Result<PropertyValues, Unread> {
    let mut values = Vec::new();
    for (id, item) in items {
        let value = match value(item) {
            Ok(value) => value,
            Err(CallError::Failed) => None,
            // A call not made says nothing of the value: the read fails.
            Err(CallError::Gone) => return Err(Unread::Gone),
            Err(CallError::Refused) => return Err(Unread::Refused),
        };
        values.push(PropertyAnswer { id, value });
    }
    Ok(PropertyValues(values))
}

/// A set read through MSAA of a window's own object whose every property
/// is a fact of the window, the object's address, or has no MSAA read, so
/// that it needs no object. An empty set needs none.
#[derive(Debug)]
pub struct WindowSet(Vec<(PropertyId, Option<WindowAnswer>)>);

/// How a window's own object answers a property with no object.
#[derive(Clone, Copy, Debug)]
enum WindowAnswer {
    /// A fact of the window.
    Fact(WindowRead),
    /// The address the object is named at ([`client_address`]).
    Address,
}

/// The address of `window`'s client object, which needs no object. MSAA
/// names an object by the ids it was asked with, as NVDA keeps them
/// (`NVDAObjects/IAccessible/__init__.py` 79 to 93, `event_windowHandle`,
/// `event_objectID` and `event_childID`): here (window, `OBJID_CLIENT`,
/// `CHILDID_SELF`), `CHILDID_SELF` being 0. Asked with `CHILDID_SELF`,
/// `AccessibleObjectFromEvent` gives the object that generated the event
/// itself, not its parent (Microsoft's documentation of the function,
/// `ppacc`), so it is held as itself, child 0.
fn client_address(window: WindowHandle) -> PropertyValue {
    PropertyValue::MsaaAddress(HeldIds {
        event: Some(crate::node::client_ids(window)),
        held_child: 0,
    })
}

impl WindowSet {
    /// `set`'s facts, `None` when a property in it needs the object.
    #[must_use]
    pub fn of(set: &[PropertyId]) -> Option<Self> {
        let facts = set.iter().map(|&id| match id.entry().msaa {
            None => Some((id, None)),
            Some(MsaaRead::OfWindow(fact)) => Some((id, Some(WindowAnswer::Fact(fact)))),
            Some(MsaaRead::Address) => Some((id, Some(WindowAnswer::Address))),
            Some(_) => None,
        });
        facts.collect::<Option<_>>().map(Self)
    }
}

struct Uia<'a, P: Platform> {
    platform: &'a mut P,
    element: &'a P::Element,
    /// Its nearest window, `None` when the reader does not know it.
    nearest: Option<WindowHandle>,
}

impl<P: Platform> Uia<'_, P> {
    fn cached(&mut self, property: i32) -> Value {
        // What is not in a cache has no value; no call is made.
        self.platform
            .cached(self.element, property, Access::IgnoreDefault)
            .unwrap_or(Value::Absent)
    }

    fn text(&mut self, property: i32) -> Option<String> {
        match self.cached(property) {
            Value::Text(text) if !text.is_empty() => Some(text),
            Value::Absent
            | Value::Bool(_)
            | Value::I4(_)
            | Value::R8(_)
            | Value::Text(_)
            | Value::I4s(_)
            | Value::R8s(_)
            | Value::Mixed => None,
        }
    }

    fn number(&mut self, property: i32) -> Option<i32> {
        match self.cached(property) {
            Value::I4(number) => Some(number),
            Value::Absent
            | Value::Bool(_)
            | Value::R8(_)
            | Value::Text(_)
            | Value::I4s(_)
            | Value::R8s(_)
            | Value::Mixed => None,
        }
    }

    fn flag(&mut self, property: i32) -> Option<bool> {
        match self.cached(property) {
            Value::Bool(flag) => Some(flag),
            Value::Absent
            | Value::I4(_)
            | Value::R8(_)
            | Value::Text(_)
            | Value::I4s(_)
            | Value::R8s(_)
            | Value::Mixed => None,
        }
    }

    fn count(&mut self, property: i32) -> Option<u32> {
        self.number(property)
            .and_then(|count| u32::try_from(count).ok())
    }

    #[expect(clippy::too_many_lines, reason = "an arm for each conversion")]
    fn read(&mut self, id: PropertyId) -> Call<Option<PropertyValue>> {
        let Some(entry) = id.entry().uia else {
            return Ok(None);
        };
        let [first, rest @ ..] = entry.cached else {
            return Ok(None);
        };
        let first = *first;
        let second = rest.first().copied();
        Ok(match entry.conversion {
            UiaConversion::Text if id == PropertyId::Value => {
                self.value(first).map(PropertyValue::Text)
            }
            UiaConversion::Text => self.text(first).map(PropertyValue::Text),
            UiaConversion::FirstText => self
                .text(first)
                .or_else(|| second.and_then(|second| self.text(second)))
                .map(PropertyValue::Text),
            UiaConversion::Shortcut => {
                let keys = [Some(first), second];
                let keys = keys.into_iter().flatten().filter_map(|key| self.text(key));
                let keys: Vec<_> = keys.collect();
                (!keys.is_empty()).then(|| PropertyValue::Text(keys.join("  ")))
            }
            UiaConversion::ControlTypeToRole => Some(PropertyValue::Role(self.role())),
            UiaConversion::States => Some(PropertyValue::States(self.states())),
            UiaConversion::Count => {
                let count = self.count(first).filter(|count| *count != 0);
                count.map(PropertyValue::Count)
            }
            UiaConversion::Flag => self.flag(first).map(PropertyValue::Flag),
            UiaConversion::Rect => match self.cached(first) {
                Value::R8s(sides) => rect(&sides).map(PropertyValue::Rect),
                Value::Absent
                | Value::Bool(_)
                | Value::I4(_)
                | Value::R8(_)
                | Value::Text(_)
                | Value::I4s(_)
                | Value::Mixed => None,
            },
            UiaConversion::Window => self.own_window().map(PropertyValue::Window),
            UiaConversion::Process => self
                .count(first)
                .map(|pid| PropertyValue::Process(Pid(pid))),
            UiaConversion::RuntimeId => match self.cached(first) {
                Value::I4s(id) => Some(PropertyValue::RuntimeId(RuntimeId(id))),
                Value::Absent
                | Value::Bool(_)
                | Value::I4(_)
                | Value::R8(_)
                | Value::Text(_)
                | Value::R8s(_)
                | Value::Mixed => None,
            },
            UiaConversion::Number => match self.cached(first) {
                Value::R8(number) => Some(PropertyValue::Number(Number(number))),
                Value::Absent
                | Value::Bool(_)
                | Value::I4(_)
                | Value::Text(_)
                | Value::I4s(_)
                | Value::R8s(_)
                | Value::Mixed => None,
            },
            UiaConversion::Cell => {
                match (self.count(first), second.and_then(|at| self.count(at))) {
                    (Some(row), Some(column)) => Some(PropertyValue::Cell(CellPosition {
                        row: row.saturating_add(1),
                        column: column.saturating_add(1),
                        // TODO(port): the table it is in (the tables phase).
                        table: None,
                    })),
                    _ => None,
                }
            }
            UiaConversion::TableCounts => {
                let (rows, columns) = (self.count(first), second.and_then(|at| self.count(at)));
                (rows.is_some() || columns.is_some()).then(|| {
                    // A count not reported is 0 by the property's contract.
                    PropertyValue::TableCounts(TableCounts {
                        rows: rows.unwrap_or(0),
                        columns: columns.unwrap_or(0),
                    })
                })
            }
            UiaConversion::TextSummary => {
                if self.flag(first) == Some(true) {
                    let text = text::summary(self.platform, self.element)?;
                    text.map(PropertyValue::TextSummary)
                } else {
                    None
                }
            }
            UiaConversion::ValueFromSelection => Some(PropertyValue::Flag({
                let class = self.text(uia::CLASS_NAME);
                let looping = class.is_some_and(|class| class.contains("LoopingSelector"));
                let role = self.role();
                self.flag(30043) != Some(true)
                    && (role == Role::ComboBox || (role == Role::List && looping))
            })),
            UiaConversion::Suggestions => {
                let id = self.text(uia::AUTOMATION_ID);
                let field = self.flag(uia::HAS_TEXT) == Some(true)
                    || matches!(id.as_deref(), Some("SearchTextBox" | "TextBox"));
                if field {
                    let open = self.platform.elements(self.element, uia::CONTROLLER_FOR)?;
                    Some(PropertyValue::Flag(!open.is_empty()))
                } else {
                    None
                }
            }
            UiaConversion::NearestWindowClass => {
                let facts = self.nearest.and_then(|window| self.platform.window(window));
                facts.map(|facts| PropertyValue::Text(facts.class))
            }
            UiaConversion::NearestWindowShown => {
                let facts = self.nearest.and_then(|window| self.platform.window(window));
                facts.map(|facts| PropertyValue::Flag(facts.visible))
            }
            UiaConversion::ParentAutomationId => {
                parent_automation_id(self.platform, self.element)?.map(PropertyValue::Text)
            }
            UiaConversion::ControlAndContent => Some(PropertyValue::Flag(
                self.flag(first) == Some(true)
                    && second.is_some_and(|second| self.flag(second) == Some(true)),
            )),
            // TODO(port): the drop-down list of a Windows Forms combo box.
            UiaConversion::WinFormsComboBoxList => None,
        })
    }

    fn own_window(&mut self) -> Option<WindowHandle> {
        own_window(self.platform, self.element)
    }

    /// `NVDAObjects/UIA/__init__.py` `_get_role` and `_get_isDialog`.
    fn role(&mut self) -> Role {
        const DIALOGS: [&str; 6] = [
            "#32770",
            "NUIDialog",
            "Credential Dialog Xaml Host",
            "Shell_Dialog",
            "Shell_Flyout",
            "Shell_SystemDialog",
        ];
        let class = self.text(uia::CLASS_NAME);
        let class = class.as_deref();
        let named = class.is_some_and(|class| DIALOGS.contains(&class));
        if self.flag(uia::IS_DIALOG) == Some(true) || (named && self.own_window().is_some()) {
            return Role::Dialog;
        }
        if matches!(class, Some("TermControl" | "WPFTermControl")) {
            return Role::Terminal;
        }
        let role = self
            .number(uia::CONTROL_TYPE)
            .map_or(Role::Unknown, role_of_type);
        if role == Role::Button && self.number(uia::TOGGLE_STATE).is_some() {
            Role::ToggleButton
        } else {
            role
        }
    }

    /// `NVDAObjects/UIA/__init__.py` `_get_states`.
    fn states(&mut self) -> StateSet {
        let role = self.role();
        let mut states = StateSet::new();
        let mut set = |state, holds| {
            if holds {
                states.insert(state);
            }
        };
        set(
            State::Focused,
            self.flag(uia::HAS_KEYBOARD_FOCUS) == Some(true),
        );
        set(
            State::Focusable,
            self.flag(uia::IS_KEYBOARD_FOCUSABLE) == Some(true),
        );
        set(State::Disabled, self.flag(uia::IS_ENABLED) == Some(false));
        set(State::Offscreen, self.flag(uia::IS_OFFSCREEN) == Some(true));
        if let Some(toggle) = self.number(uia::TOGGLE_STATE) {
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
            set(State::Mixed, toggle == 2);
        }
        let expand = self.number(uia::EXPAND_STATE);
        set(State::Collapsed, expand == Some(0));
        set(State::Expanded, expand == Some(1));
        if let Some(selected) = self.flag(uia::IS_SELECTED) {
            let radio = role == Role::RadioButton;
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
        set(State::Protected, self.flag(uia::IS_PASSWORD) == Some(true));
        set(State::Required, self.flag(uia::IS_REQUIRED) == Some(true));
        set(
            State::InvalidEntry,
            self.flag(uia::IS_DATA_VALID) == Some(false),
        );
        set(
            State::ReadOnly,
            self.flag(uia::VALUE_IS_READ_ONLY) == Some(true),
        );
        // TODO(port): a menu item's checked state in its legacy MSAA state.
        states
    }

    /// The `Value` pattern's value, else the `RangeValue` pattern's as a
    /// whole number; none for File Explorer's items, whose value is their
    /// name again (NVDA's `UIItem`).
    fn value(&mut self, value: i32) -> Option<String> {
        if self.text(uia::CLASS_NAME).as_deref() == Some("UIItem") {
            return None;
        }
        self.text(value)
            .or_else(|| match self.cached(uia::RANGE_VALUE) {
                Value::R8(number) => Some(format!("{}", number.round())),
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

/// The window an element is, from its cache.
pub fn own_window<P: Platform>(platform: &mut P, element: &P::Element) -> Option<WindowHandle> {
    match platform.cached(element, uia::NATIVE_WINDOW, Access::IgnoreDefault) {
        Ok(Value::I4(handle)) if handle != 0 => {
            Some(WindowHandle(u64::from(handle.cast_unsigned())))
        }
        _ => None,
    }
}

/// The automation id of an element's raw-view parent.
///
/// # Errors
///
/// When a call fails.
pub fn parent_automation_id<P: Platform>(
    platform: &mut P,
    element: &P::Element,
) -> Call<Option<String>> {
    use crate::platform::{Condition, Walk};
    let cache = [uia::AUTOMATION_ID];
    let Some(parent) = platform.walk(element, Walk::Parent, &Condition::Raw, &cache)? else {
        return Ok(None);
    };
    Ok(
        match platform.cached(&parent, uia::AUTOMATION_ID, Access::IgnoreDefault)? {
            Value::Text(id) if !id.is_empty() => Some(id),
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

struct Msaa<'a, P: Platform> {
    platform: &'a mut P,
    object: &'a P::Object,
    window: WindowHandle,
}

/// `fact` of `window`, read from the window alone.
fn read_window<P: Platform>(
    platform: &mut P,
    window: WindowHandle,
    fact: WindowRead,
) -> Call<Option<PropertyValue>> {
    Ok(match fact {
        WindowRead::Handle => Some(PropertyValue::Window(window)),
        WindowRead::Process => {
            let facts = platform.window(window);
            facts
                .and_then(|facts| facts.process)
                .map(PropertyValue::Process)
        }
        WindowRead::Class => {
            let facts = platform.window(window);
            facts.map(|facts| PropertyValue::Text(facts.class))
        }
        WindowRead::Shown => {
            let facts = platform.window(window);
            facts.map(|facts| PropertyValue::Flag(facts.visible))
        }
        // A window gone has no probe, and fails the read.
        WindowRead::Provider => Some(PropertyValue::Probe(crate::node::probe(platform, window)?)),
    })
}

impl<P: Platform> Msaa<'_, P> {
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

    fn role_and_states(&mut self) -> Call<(Role, StateSet)> {
        let role = self
            .number(Field::Role)?
            .map_or(Role::Unknown, role_of_msaa);
        let mut states = self
            .number(Field::State)?
            .map_or(StateSet::new(), states_of_msaa);
        // `transformRoleStates`: a half-checked progress bar shows activity.
        if role == Role::ProgressBar && states.contains(State::Mixed) {
            states.remove(State::Mixed);
            return Ok((Role::BusyIndicator, states));
        }
        Ok((role, states))
    }

    fn read(&mut self, id: PropertyId) -> Call<Option<PropertyValue>> {
        let Some(read) = id.entry().msaa else {
            return Ok(None);
        };
        Ok(match read {
            MsaaRead::OfWindow(fact) => read_window(self.platform, self.window, fact)?,
            MsaaRead::Name => self.text(Field::Name)?,
            MsaaRead::Value => self.text(Field::Value)?,
            MsaaRead::Description => self.text(Field::Description)?,
            MsaaRead::KeyboardShortcut => self.text(Field::Shortcut)?,
            MsaaRead::Role => Some(PropertyValue::Role(self.role_and_states()?.0)),
            MsaaRead::State => Some(PropertyValue::States(self.role_and_states()?.1)),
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
            MsaaRead::FocusedWithin => Some(PropertyValue::Flag(self.focused_within()?)),
            MsaaRead::Address => {
                let ids = self.platform.object_ids(self.object);
                Some(PropertyValue::MsaaAddress(ids))
            }
            // TODO(port): an edit control's text (the editable text phase).
            MsaaRead::TextSummary => None,
        })
    }

    /// `NVDAObjects/IAccessible/sysTreeView32.py` `_get_childCount`.
    fn tree_children(&mut self) -> Call<Option<u32>> {
        const GET_NEXT_ITEM: u32 = 0x110a;
        const FROM_CHILD_ID: u32 = 0x112a;
        const NEXT: u64 = 1;
        const CHILD: u64 = 4;
        let Some(facts) = self.platform.window(self.window) else {
            return Err(CallError::Gone);
        };
        // NVDA asks by the child id of the event.
        let ids = self.platform.object_ids(self.object);
        let child = ids.event.map_or(ids.held_child, |event| event.child);
        if !facts.class.contains("SysTreeView32") || child <= 0 {
            return Ok(None);
        }
        let child = u64::from(child.cast_unsigned());
        let item = self
            .platform
            .message(self.window, FROM_CHILD_ID, child, 0)?;
        let mut next = self
            .platform
            .message(self.window, GET_NEXT_ITEM, CHILD, item)?;
        let mut count: u32 = 0;
        while next != 0 {
            count = count.saturating_add(1);
            next = self
                .platform
                .message(self.window, GET_NEXT_ITEM, NEXT, next)?;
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
            at = self.platform.object_parent(&object)?;
        }
        Ok(false)
    }
}

/// A screen coordinate in whole pixels: `side` rounded, saturating at
/// `i32`'s bounds, and 0 for a value that is not a number.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "the crate's one float-to-integer conversion, saturating as Rust's `as` from a float does"
)]
fn pixels(side: f64) -> i32 {
    side.round() as i32
}

fn rect(sides: &[f64]) -> Option<Rect> {
    let [left, top, width, height] = sides else {
        return None;
    };
    Some(Rect {
        left: pixels(*left),
        top: pixels(*top),
        width: pixels(*width),
        height: pixels(*height),
    })
}

/// NVDA's `UIAControlTypesToNVDARoles`, from control type 50000 up.
fn role_of_type(control_type: i32) -> Role {
    const ROLES: [Role; 39] = [
        Role::Button,
        Role::Calendar,
        Role::CheckBox,
        Role::ComboBox,
        Role::EditableText,
        Role::Link,
        Role::Graphic,
        Role::ListItem,
        Role::List,
        Role::Menu,
        Role::MenuBar,
        Role::MenuItem,
        Role::ProgressBar,
        Role::RadioButton,
        Role::ScrollBar,
        Role::Slider,
        Role::SpinButton,
        Role::StatusBar,
        Role::TabControl,
        Role::Tab,
        Role::StaticText,
        Role::ToolBar,
        Role::ToolTip,
        Role::Tree,
        Role::TreeItem,
        Role::Unknown,
        Role::Group,
        Role::Thumb,
        Role::DataGrid,
        Role::DataItem,
        Role::Document,
        Role::SplitButton,
        Role::Window,
        Role::Pane,
        Role::Header,
        Role::HeaderItem,
        Role::Table,
        Role::TitleBar,
        Role::Separator,
    ];
    let place = control_type
        .checked_sub(50000)
        .and_then(|place| usize::try_from(place).ok());
    // A control type with no role in NVDA's table is an unknown one there.
    place
        .and_then(|place| ROLES.get(place))
        .copied()
        .unwrap_or(Role::Unknown)
}

/// NVDA's `IAccessibleRolesToNVDARoles`, from role 1 up.
fn role_of_msaa(role: i32) -> Role {
    const ROLES: [Role; 64] = [
        Role::TitleBar,
        Role::MenuBar,
        Role::ScrollBar,
        Role::Grip,
        Role::Sound,
        Role::Cursor,
        Role::Caret,
        Role::Alert,
        Role::Window,
        Role::Pane,
        Role::Menu,
        Role::MenuItem,
        Role::ToolTip,
        Role::Application,
        Role::Document,
        Role::Pane,
        Role::Chart,
        Role::Dialog,
        Role::Border,
        Role::Group,
        Role::Separator,
        Role::ToolBar,
        Role::StatusBar,
        Role::Table,
        Role::ColumnHeader,
        Role::RowHeader,
        Role::Column,
        Role::Row,
        Role::Cell,
        Role::Link,
        Role::HelpBalloon,
        Role::Character,
        Role::List,
        Role::ListItem,
        Role::Tree,
        Role::TreeItem,
        Role::Tab,
        Role::PropertyPage,
        Role::Indicator,
        Role::Graphic,
        Role::StaticText,
        Role::EditableText,
        Role::Button,
        Role::CheckBox,
        Role::RadioButton,
        Role::ComboBox,
        Role::DropList,
        Role::ProgressBar,
        Role::Dial,
        Role::HotkeyField,
        Role::Slider,
        Role::SpinButton,
        Role::Diagram,
        Role::Animation,
        Role::Math,
        Role::DropDownButton,
        Role::MenuButton,
        Role::DropDownButtonGrid,
        Role::Whitespace,
        Role::TabControl,
        Role::Clock,
        Role::SplitButton,
        Role::IpAddress,
        Role::TreeViewButton,
    ];
    let place = role
        .checked_sub(1)
        .and_then(|place| usize::try_from(place).ok());
    place
        .and_then(|place| ROLES.get(place))
        .copied()
        .unwrap_or(Role::Unknown)
}

/// NVDA's `IAccessibleStatesToNVDAStates`.
fn states_of_msaa(bits: i32) -> StateSet {
    const STATES: [(i32, State); 18] = [
        (0x1, State::Disabled),
        (0x2, State::Selected),
        (0x4, State::Focused),
        (0x8, State::Pressed),
        (0x10, State::Checked),
        (0x20, State::Mixed),
        (0x40, State::ReadOnly),
        (0x200, State::Expanded),
        (0x400, State::Collapsed),
        (0x800, State::Busy),
        (0x8000, State::Invisible),
        (0x1_0000, State::Offscreen),
        (0x10_0000, State::Focusable),
        (0x20_0000, State::Selectable),
        (0x40_0000, State::Linked),
        (0x80_0000, State::Visited),
        (0x2000_0000, State::Protected),
        (0x4000_0000, State::HasPopup),
    ];
    let mut states = StateSet::new();
    for (bit, state) in STATES {
        if bits & bit != 0 {
            states.insert(state);
        }
    }
    states
}
