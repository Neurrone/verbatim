//! An object's properties, from what its interface gives: each API's reads
//! of the property table ([`crate::api_reads`]), with NVDA's rules for
//! roles and states.

use verbatim_model::DEFECT_TARGET;
use verbatim_model::objects::HeldIds;
use verbatim_model::objects::RuntimeId;
use verbatim_model::objects::objid;
use verbatim_model::property::{Number, PropertyId, PropertyValue};
use verbatim_model::window::ServingProcess;
use verbatim_model::{CellPosition, Pid, Rect, Role, State, StateSet, TableCounts, WindowHandle};
use verbatim_protocol::peer::{
    AppFailure, CommonProperty, MsaaProperty, NodeRef, PropertyRead, PropertyReads, ReadSet,
    UiaProperty,
};
use verbatim_windows_calls::api::msaa::IntegerMessage;
use verbatim_windows_calls::api::uia::UiaPropertyId;

use crate::api_reads::{MsaaRead, PlacePart, UiaConversion, WindowRead, msaa_read, uia_read};
use crate::platform::{
    Access, Call, CallError, Field, PlainFacts, Platform, Value, WindowFacts, Windows,
};
use crate::platform::{Apis, MsaaObject};
use crate::text;

/// UI Automation's numbers for the properties the rules name.
pub mod uia {
    #![expect(missing_docs, reason = "each is UI Automation's own name")]
    pub use verbatim_windows_calls::api::uia::{UiaAttributeId, UiaPropertyId};
    pub const BOUNDING_RECTANGLE: UiaPropertyId = UiaPropertyId(30001);
    pub const PROCESS_ID: UiaPropertyId = UiaPropertyId(30002);
    pub const CONTROL_TYPE: UiaPropertyId = UiaPropertyId(30003);
    pub const NAME: UiaPropertyId = UiaPropertyId(30005);
    pub const ACCELERATOR_KEY: UiaPropertyId = UiaPropertyId(30006);
    pub const ACCESS_KEY: UiaPropertyId = UiaPropertyId(30007);
    pub const HAS_KEYBOARD_FOCUS: UiaPropertyId = UiaPropertyId(30008);
    pub const IS_KEYBOARD_FOCUSABLE: UiaPropertyId = UiaPropertyId(30009);
    pub const IS_ENABLED: UiaPropertyId = UiaPropertyId(30010);
    pub const AUTOMATION_ID: UiaPropertyId = UiaPropertyId(30011);
    pub const CLASS_NAME: UiaPropertyId = UiaPropertyId(30012);
    pub const IS_CONTROL_ELEMENT: UiaPropertyId = UiaPropertyId(30016);
    pub const IS_CONTENT_ELEMENT: UiaPropertyId = UiaPropertyId(30017);
    pub const IS_PASSWORD: UiaPropertyId = UiaPropertyId(30019);
    pub const NATIVE_WINDOW: UiaPropertyId = UiaPropertyId(30020);
    pub const IS_OFFSCREEN: UiaPropertyId = UiaPropertyId(30022);
    pub const FRAMEWORK_ID: UiaPropertyId = UiaPropertyId(30024);
    pub const IS_REQUIRED: UiaPropertyId = UiaPropertyId(30025);
    pub const IS_SELECTION_PATTERN_AVAILABLE: UiaPropertyId = UiaPropertyId(30037);
    pub const HELP_TEXT: UiaPropertyId = UiaPropertyId(30013);
    pub const HAS_TEXT: UiaPropertyId = UiaPropertyId(30040);
    pub const VALUE: UiaPropertyId = UiaPropertyId(30045);
    pub const VALUE_IS_READ_ONLY: UiaPropertyId = UiaPropertyId(30046);
    pub const IS_VALUE_PATTERN_AVAILABLE: UiaPropertyId = UiaPropertyId(30043);
    pub const RANGE_VALUE: UiaPropertyId = UiaPropertyId(30047);
    pub const RANGE_MINIMUM: UiaPropertyId = UiaPropertyId(30049);
    pub const RANGE_MAXIMUM: UiaPropertyId = UiaPropertyId(30050);
    pub const COMBO_BOX_TYPE: i32 = 50003;
    pub const LIST_TYPE: i32 = 50008;
    pub const PROGRESS_BAR_TYPE: i32 = 50012;
    pub const SELECTED_ITEMS: UiaPropertyId = UiaPropertyId(30059);
    pub const GRID_ROW_COUNT: UiaPropertyId = UiaPropertyId(30062);
    pub const GRID_COLUMN_COUNT: UiaPropertyId = UiaPropertyId(30063);
    pub const GRID_ITEM_ROW: UiaPropertyId = UiaPropertyId(30064);
    pub const GRID_ITEM_COLUMN: UiaPropertyId = UiaPropertyId(30065);
    pub const EXPAND_STATE: UiaPropertyId = UiaPropertyId(30070);
    pub const IS_SELECTED: UiaPropertyId = UiaPropertyId(30079);
    pub const TOGGLE_STATE: UiaPropertyId = UiaPropertyId(30086);
    pub const IS_DATA_VALID: UiaPropertyId = UiaPropertyId(30103);
    pub const CONTROLLER_FOR: UiaPropertyId = UiaPropertyId(30104);
    pub const PROVIDER_DESCRIPTION: UiaPropertyId = UiaPropertyId(30107);
    pub const POSITION_IN_SET: UiaPropertyId = UiaPropertyId(30152);
    pub const SIZE_OF_SET: UiaPropertyId = UiaPropertyId(30153);
    pub const LEVEL: UiaPropertyId = UiaPropertyId(30154);
    pub const FULL_DESCRIPTION: UiaPropertyId = UiaPropertyId(30159);
    pub const IS_DIALOG: UiaPropertyId = UiaPropertyId(30174);
    /// The text attribute of a range's language.
    pub const CULTURE: UiaAttributeId = UiaAttributeId(40004);
}

/// An object, in the interface it is read through.
#[derive(Debug)]
pub enum Object<P: Apis> {
    /// A UI Automation element.
    Uia(P::Element),
    /// An MSAA object.
    Msaa(MsaaObject<P>),
}

impl<P: Apis> Clone for Object<P> {
    fn clone(&self) -> Self {
        match self {
            Self::Uia(element) => Self::Uia(element.clone()),
            Self::Msaa(object) => Self::Msaa(object.clone()),
        }
    }
}

/// What the role rule (`Uia::role`) reads.
const ROLE: &[UiaPropertyId] = &[
    uia::CONTROL_TYPE,
    uia::TOGGLE_STATE,
    uia::CLASS_NAME,
    uia::IS_DIALOG,
    uia::NATIVE_WINDOW,
];

/// What the states rule (`Uia::states`) reads beyond its entry's ids:
/// the role rule's, which it asks, and whether it is off screen.
const STATES: &[UiaPropertyId] = &[
    uia::CONTROL_TYPE,
    uia::TOGGLE_STATE,
    uia::CLASS_NAME,
    uia::IS_DIALOG,
    uia::NATIVE_WINDOW,
    uia::IS_OFFSCREEN,
];

/// What the value rule (`Uia::value`) reads beyond its entry's id.
const VALUE: &[UiaPropertyId] = &[
    uia::RANGE_VALUE,
    uia::RANGE_MINIMUM,
    uia::RANGE_MAXIMUM,
    uia::CLASS_NAME,
    uia::CONTROL_TYPE,
    uia::IS_VALUE_PATTERN_AVAILABLE,
];

/// What the code of property `id`'s conversion reads beyond its entry's
/// own cached ids: the one list the cache is made from and the rule reads,
/// so that no property's cache can miss what its rule asks.
const fn rule_reads(id: PropertyId, conversion: UiaConversion) -> &'static [UiaPropertyId] {
    match conversion {
        UiaConversion::ControlTypeToRole
        | UiaConversion::ValueFromSelection
        | UiaConversion::ListShortcut => ROLE,
        UiaConversion::States => STATES,
        UiaConversion::Text if matches!(id, PropertyId::Value) => VALUE,
        UiaConversion::Text
        | UiaConversion::FirstText
        | UiaConversion::Shortcut
        | UiaConversion::Count
        | UiaConversion::Flag
        | UiaConversion::Rect
        | UiaConversion::Window
        | UiaConversion::Process
        | UiaConversion::RuntimeId
        | UiaConversion::Number
        | UiaConversion::Cell
        | UiaConversion::TableCounts
        | UiaConversion::TextSummary
        | UiaConversion::Suggestions
        | UiaConversion::NearestWindowClass
        | UiaConversion::WinFormsComboBoxList
        | UiaConversion::ParentAutomationId
        | UiaConversion::NearestWindowShown
        | UiaConversion::ControlAndContent => &[],
    }
}

/// The UI Automation properties cached to answer `set`: each property's
/// entry names the several ids its conversion reads, so the cache is made
/// from the entries, never one id per property.
#[must_use]
pub fn cache_for(set: &[UiaProperty]) -> Vec<UiaPropertyId> {
    let mut cache = vec![uia::NATIVE_WINDOW];
    // A property with no read (`uia_read`'s defect arm) adds nothing, and
    // its read then fails as the defect it is.
    for property in set {
        if let Some(read) = uia_read(*property) {
            cache.extend_from_slice(read.cached);
            cache.extend_from_slice(rule_reads(property.id(), read.conversion));
        }
    }
    cache.sort_unstable();
    cache.dedup();
    cache
}

/// What a read reads from: an object, or a window alone.
pub enum Source<'a, P: Apis> {
    /// `set` of an object, what it asks of the object's API, a UI
    /// Automation one's from its cache ([`cache_for`]).
    Object(&'a Object<P>, &'a ReadSet<NodeRef>),
    /// A set of a window's own facts, which needs no object.
    Window(&'a WindowSet),
}

impl<P: Apis> Clone for Source<'_, P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Apis> Copy for Source<'_, P> {}

/// The properties of `source` in `window`. A property whose read fails
/// carries its failure.
///
/// # Errors
///
/// [`CallError::Gone`] when the object or window is no longer there.
pub fn read<P: Apis>(
    platform: &mut Platform<P>,
    window: WindowHandle,
    source: Source<'_, P>,
) -> Call<PropertyReads> {
    let read = match source {
        Source::Object(Object::Uia(element), set) => {
            // One reader for the whole set, so that its role is judged once.
            let mut uia = Uia {
                platform,
                element,
                nearest: Nearest::Known(window),
                calls: Calls::Made,
                role: None,
            };
            let set = set.of_uia();
            answers(set.into_iter().map(|p| (p.id(), p)), |p| uia.read(p))
        }
        // One reader for the whole set, so that a field two of its
        // properties judge is read once.
        Source::Object(Object::Msaa(object), set) => {
            let mut msaa = Msaa {
                platform,
                object,
                window,
                role_field: None,
                state_field: None,
                place: None,
            };
            let set = set.of_msaa();
            answers(set.into_iter().map(|p| (p.id(), p)), |p| msaa.read(p))
        }
        Source::Window(set) => answers(set.0.iter().copied(), |fact| match fact {
            WindowAnswer::Fact(fact) => read_window(platform, window, fact),
            WindowAnswer::Address => Ok(Some(client_address(window))),
        }),
    };
    read.map_err(CallError::from)
}

/// The properties `set` of a window as NVDA's plain `Window` reads them
/// from `facts`, with calls to Windows alone (`NVDAObjects/window/__init__.py`
/// 190 to 194, 299 to 306): its name its text, none when empty; the window
/// role; invisible and unavailable from its style; its window's facts as a
/// window's own object reads them, but no provider probe, so no
/// `WM_GETOBJECT` is sent; and no other property. It is asked the common
/// properties alone, those both APIs read.
///
/// # Errors
///
/// [`CallError`] when a read of its window's facts was refused.
pub fn read_plain<P: Apis>(
    platform: &mut Platform<P>,
    window: WindowHandle,
    facts: &PlainFacts,
    set: impl IntoIterator<Item = CommonProperty>,
) -> Call<PropertyReads> {
    let read = answers(set.into_iter().map(|p| (p.id(), p.id())), |id| {
        Ok(match id {
            PropertyId::Name => {
                (!facts.text.is_empty()).then(|| PropertyValue::Text(facts.text.clone()))
            }
            PropertyId::Role => Some(PropertyValue::Role(Role::Window)),
            PropertyId::States => {
                let mut states = StateSet::new();
                if !facts.visible {
                    states.insert(State::Invisible);
                }
                if facts.disabled {
                    states.insert(State::Disabled);
                }
                Some(PropertyValue::States(states))
            }
            PropertyId::NativeWindow => read_window(platform, window, WindowRead::Handle)?,
            PropertyId::Process => read_window(platform, window, WindowRead::Process)?,
            PropertyId::WindowClass => read_window(platform, window, WindowRead::Class)?,
            PropertyId::WindowShown => read_window(platform, window, WindowRead::Shown)?,
            PropertyId::Value
            | PropertyId::Description
            | PropertyId::KeyboardShortcut
            | PropertyId::PositionInSet
            | PropertyId::SetSize
            | PropertyId::Level
            | PropertyId::Rect
            | PropertyId::ClassName
            | PropertyId::TextSummary
            | PropertyId::ListShortcut => None,
            PropertyId::AutomationId
            | PropertyId::RuntimeId
            | PropertyId::HasKeyboardFocus
            | PropertyId::HasTextPattern
            | PropertyId::RangeValue
            | PropertyId::Cell
            | PropertyId::TableCounts
            | PropertyId::ValueFromSelection
            | PropertyId::Suggestions
            | PropertyId::HasValuePattern
            | PropertyId::ComboBoxList
            | PropertyId::ParentAutomationId
            | PropertyId::ChildCount
            | PropertyId::FocusedWithin
            | PropertyId::MsaaAddress
            | PropertyId::IsContent
            | PropertyId::SystemMenu
            | PropertyId::UiaProvider
            | PropertyId::ClientChildCount => {
                tracing::error!(target: DEFECT_TARGET, ?id,
                    "a common property's id is one only one API reads");
                return Err(CallError::Defect);
            }
        })
    });
    read.map_err(CallError::from)
}

/// The properties `set` of a UI Automation element from its cache, as an
/// event's callback reads its sender, with its nearest window `nearest`:
/// a property of a nearest window the callback did not read is a defect of
/// the reader's sets.
///
/// # Errors
///
/// [`Unread`] when the element or a window read is no longer there, or a
/// call was refused.
pub fn read_element<P: Apis>(
    platform: &mut Platform<P>,
    element: &P::Element,
    nearest: Nearest,
    set: &[UiaProperty],
) -> Result<PropertyReads, Unread> {
    let mut uia = Uia {
        platform,
        element,
        nearest,
        calls: Calls::CacheOnly,
        role: None,
    };
    answers(set.iter().map(|&p| (p.id(), p)), |p| uia.read(p))
}

/// An element's nearest window, as the reader that reads it knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nearest {
    /// This window.
    Known(WindowHandle),
    /// Not read: the element names no window of its own, and the caller
    /// was told none.
    Unread,
}

impl Nearest {
    /// The window the caller was told, else the element's own.
    #[must_use]
    pub fn of(told: Option<WindowHandle>, own: Option<WindowHandle>) -> Self {
        match told.or(own) {
            Some(window) => Self::Known(window),
            None => Self::Unread,
        }
    }
}

/// Why a set of properties was not read: a property whose read merely
/// failed carries its failure instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unread {
    /// What was read is no longer there ([`CallError::Gone`]).
    Gone,
    /// A call was not made ([`CallError::Refused`]).
    Refused,
    /// The reader broke its own rule ([`CallError::Defect`]), logged where
    /// it was found.
    Defect,
}

impl From<Unread> for CallError {
    fn from(unread: Unread) -> Self {
        match unread {
            Unread::Gone => Self::Gone,
            Unread::Refused => Self::Refused,
            Unread::Defect => Self::Defect,
        }
    }
}

/// Each property's value by `value`: a read that fails carries its
/// failure, logged here with the property's id, its taker; one gone, not
/// made, or a defect fails the whole (`books/dev/src/reference/crates/verbatim-reader-rules-rewrite.md`, "The platform").
fn answers<T>(
    items: impl IntoIterator<Item = (PropertyId, T)>,
    mut value: impl FnMut(T) -> Call<Option<PropertyValue>>,
) -> Result<PropertyReads, Unread> {
    let mut values = Vec::new();
    for (id, item) in items {
        let value = match value(item) {
            Ok(value) => Ok(value),
            Err(CallError::Failed(why)) => {
                tracing::debug!(?id, ?why, "a property's read failed; it is sent as failed");
                Err(why)
            }
            // A call not made says nothing of the value: the read fails.
            Err(CallError::Gone) => return Err(Unread::Gone),
            Err(CallError::Refused) => return Err(Unread::Refused),
            Err(CallError::Defect) => return Err(Unread::Defect),
        };
        values.push(PropertyRead { id, value });
    }
    Ok(PropertyReads(values))
}

/// A set read through MSAA of a window's own object whose every property
/// is a fact of the window or the object's address, so that it needs no
/// object. An empty set needs none.
#[derive(Debug)]
pub struct WindowSet(Vec<(PropertyId, WindowAnswer)>);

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
    pub fn of(set: &[MsaaProperty]) -> Option<Self> {
        let facts = set.iter().map(|&property| match msaa_read(property)? {
            MsaaRead::OfWindow(fact) => Some((property.id(), WindowAnswer::Fact(fact))),
            MsaaRead::Address => Some((property.id(), WindowAnswer::Address)),
            MsaaRead::Name
            | MsaaRead::Role
            | MsaaRead::Value
            | MsaaRead::State
            | MsaaRead::Description
            | MsaaRead::KeyboardShortcut
            | MsaaRead::ListShortcut
            | MsaaRead::ClientChildCount
            | MsaaRead::Location
            | MsaaRead::TextSummary
            | MsaaRead::TreeViewChildCount
            | MsaaRead::FocusedWithin
            | MsaaRead::Place(_) => None,
        });
        facts.collect::<Option<_>>().map(Self)
    }
}

struct Uia<'a, P: Apis> {
    platform: &'a mut Platform<P>,
    element: &'a P::Element,
    /// Its nearest window, as the reader knows it.
    nearest: Nearest,
    /// Whether its role may be judged by a call beyond the element's
    /// cache.
    calls: Calls,
    /// Its role, once judged in this read.
    role: Option<Role>,
}

/// Whether a UI Automation read's role may be judged by a call beyond the
/// element's cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Calls {
    /// It may: a reader's read of an object.
    Made,
    /// Its role is judged from the cache alone: an event's callback
    /// reading its sender, whose role comes with the event's cache, so a
    /// role rule that needs another element is judged at the object's next
    /// read, which every focus and its line make at their job's turn
    /// (Claude, 2026-12-11).
    CacheOnly,
}

impl<P: Apis> Uia<'_, P> {
    /// What Windows says of the element's nearest window.
    ///
    /// # Errors
    ///
    /// [`CallError::Gone`] when it does not exist, and
    /// [`CallError::Defect`] when the reader asked for a nearest window's
    /// property on a path that did not read the window.
    fn nearest_facts(&mut self) -> Call<WindowFacts> {
        match self.nearest {
            Nearest::Known(window) => facts(self.platform, window),
            Nearest::Unread => {
                tracing::error!(target: DEFECT_TARGET,
                    "a nearest window's property was asked where the window was not read");
                Err(CallError::Defect)
            }
        }
    }

    /// A property from the element's cache ([`cached`]).
    fn cached(&mut self, property: UiaPropertyId) -> Call<Value> {
        cached(self.platform, self.element, property)
    }

    /// The element's runtime id, read by a call of its own, which UI
    /// Automation answers live rather than from the cache: one that failed,
    /// or whose element has gone, is no identity, logged here as taken, and
    /// a refusal stops the run.
    fn runtime_id(&mut self) -> Call<Option<RuntimeId>> {
        match self.platform.runtime_id(self.element) {
            Ok(id) => Ok(Some(id.into())),
            Err(CallError::Refused) => Err(CallError::Refused),
            Err(error @ (CallError::Gone | CallError::Failed(_) | CallError::Defect)) => {
                error.log_taken("a runtime id read, taken as no identity");
                Ok(None)
            }
        }
    }

    fn text(&mut self, property: UiaPropertyId) -> Call<Option<String>> {
        Ok(match self.cached(property)? {
            Value::Text(text) if !text.is_empty() => Some(text),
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

    fn number(&mut self, property: UiaPropertyId) -> Call<Option<i32>> {
        Ok(match self.cached(property)? {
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

    fn flag(&mut self, property: UiaPropertyId) -> Call<Option<bool>> {
        Ok(match self.cached(property)? {
            Value::Bool(flag) => Some(flag),
            Value::Absent
            | Value::I4(_)
            | Value::R8(_)
            | Value::Text(_)
            | Value::I4s(_)
            | Value::R8s(_)
            | Value::Mixed => None,
        })
    }

    /// Whether a flag is set: false when it is clear or has no value.
    fn set(&mut self, property: UiaPropertyId) -> Call<bool> {
        Ok(self.flag(property)? == Some(true))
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

    fn read(&mut self, property: UiaProperty) -> Call<Option<PropertyValue>> {
        let id = property.id();
        let entry = uia_read(property).ok_or(CallError::Defect)?;
        // The one conversion that reads nothing from the cache.
        if entry.conversion == UiaConversion::RuntimeId {
            return Ok(self.runtime_id()?.map(PropertyValue::RuntimeId));
        }
        let [first, rest @ ..] = entry.cached else {
            return Ok(None);
        };
        let first = *first;
        let second = rest.first().copied();
        Ok(match entry.conversion {
            UiaConversion::Text if id == PropertyId::Value => {
                self.value(first)?.map(PropertyValue::Text)
            }
            UiaConversion::Text => self.text(first)?.map(PropertyValue::Text),
            UiaConversion::FirstText => {
                let text = match (self.text(first)?, second) {
                    (Some(text), _) => Some(text),
                    (None, Some(second)) => self.text(second)?,
                    (None, None) => None,
                };
                text.map(PropertyValue::Text)
            }
            UiaConversion::Shortcut => self.shortcut(first, second)?,
            // An entered list's shortcut alone is said (`speech/speech.py`
            // 969 to 976), so no other role's is read.
            UiaConversion::ListShortcut => {
                if self.role()? == Role::List {
                    self.shortcut(first, second)?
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
            // Read above, before the cached ids.
            UiaConversion::RuntimeId => self.runtime_id()?.map(PropertyValue::RuntimeId),
            UiaConversion::Number => match self.cached(first)? {
                Value::R8(number) => Some(PropertyValue::Number(Number(number))),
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
                    // TODO(port): the table it is in (the tables phase).
                    table: None,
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
            UiaConversion::TextSummary => {
                if self.set(first)? {
                    let text = text::summary(self.platform, self.element)?;
                    text.map(PropertyValue::TextSummary)
                } else {
                    None
                }
            }
            UiaConversion::ValueFromSelection => Some(PropertyValue::Flag({
                let class = self.text(uia::CLASS_NAME)?;
                let looping = class.is_some_and(|class| class.contains("LoopingSelector"));
                let role = self.role()?;
                !self.set(uia::IS_VALUE_PATTERN_AVAILABLE)?
                    && (role == Role::ComboBox || (role == Role::List && looping))
            })),
            UiaConversion::Suggestions => {
                let id = self.text(uia::AUTOMATION_ID)?;
                let field = self.set(uia::HAS_TEXT)?
                    || matches!(id.as_deref(), Some("SearchTextBox" | "TextBox"));
                if field {
                    let open = self.platform.elements(self.element, uia::CONTROLLER_FOR)?;
                    Some(PropertyValue::Flag(!open.is_empty()))
                } else {
                    None
                }
            }
            UiaConversion::NearestWindowClass => {
                Some(PropertyValue::Text(self.nearest_facts()?.class))
            }
            UiaConversion::NearestWindowShown => {
                Some(PropertyValue::Flag(self.nearest_facts()?.visible))
            }
            UiaConversion::ParentAutomationId => {
                parent_automation_id(self.platform, self.element)?.map(PropertyValue::Text)
            }
            UiaConversion::ControlAndContent => Some(PropertyValue::Flag(
                self.set(first)?
                    && match second {
                        Some(second) => self.set(second)?,
                        None => false,
                    },
            )),
            // TODO(port): the drop-down list of a Windows Forms combo box.
            UiaConversion::WinFormsComboBoxList => None,
        })
    }

    /// The window the element is, from its cache.
    fn own_window(&mut self) -> Call<Option<WindowHandle>> {
        own_window_read(self.platform, self.element)
    }

    /// The access key, else the accelerator key, as one text.
    fn shortcut(
        &mut self,
        first: UiaPropertyId,
        second: Option<UiaPropertyId>,
    ) -> Call<Option<PropertyValue>> {
        let mut keys = Vec::new();
        for key in [Some(first), second].into_iter().flatten() {
            keys.extend(self.text(key)?);
        }
        Ok((!keys.is_empty()).then(|| PropertyValue::Text(keys.join("  "))))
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

    /// `NVDAObjects/UIA/__init__.py` `_get_role` and `_get_isDialog`.
    fn judge_role(&mut self) -> Call<Role> {
        const DIALOGS: [&str; 6] = [
            "#32770",
            "NUIDialog",
            "Credential Dialog Xaml Host",
            "Shell_Dialog",
            "Shell_Flyout",
            "Shell_SystemDialog",
        ];
        // NVDA's `SuggestionListItem`, chosen for an element whose raw-view
        // parent's automation id, lowercased, names a suggestions list or a
        // context menu (`NVDAObjects/UIA/__init__.py` 1425 to 1442), sets the
        // list item role over every other (2885 to 2891).
        let parent = match self.calls {
            Calls::Made => parent_automation_id(self.platform, self.element)?,
            Calls::CacheOnly => None,
        };
        if parent.is_some_and(|id| {
            let id = id.to_lowercase();
            id == "suggestionslist" || id == "contextmenu"
        }) {
            return Ok(Role::ListItem);
        }
        let class = self.text(uia::CLASS_NAME)?;
        let class = class.as_deref();
        let named = class.is_some_and(|class| DIALOGS.contains(&class));
        if self.set(uia::IS_DIALOG)? || (named && self.own_window()?.is_some()) {
            return Ok(Role::Dialog);
        }
        if matches!(class, Some("TermControl" | "WPFTermControl")) {
            return Ok(Role::Terminal);
        }
        let role = self
            .number(uia::CONTROL_TYPE)?
            .map_or(Role::Unknown, role_of_type);
        Ok(
            if role == Role::Button && self.number(uia::TOGGLE_STATE)?.is_some() {
                Role::ToggleButton
            } else {
                role
            },
        )
    }

    /// `NVDAObjects/UIA/__init__.py` `_get_states`.
    fn states(&mut self) -> Call<StateSet> {
        let role = self.role()?;
        let mut states = StateSet::new();
        let mut set = |state, holds| {
            if holds {
                states.insert(state);
            }
        };
        set(State::Focused, self.set(uia::HAS_KEYBOARD_FOCUS)?);
        set(State::Focusable, self.set(uia::IS_KEYBOARD_FOCUSABLE)?);
        set(State::Disabled, self.flag(uia::IS_ENABLED)? == Some(false));
        set(State::Offscreen, self.set(uia::IS_OFFSCREEN)?);
        if let Some(toggle) = self.number(uia::TOGGLE_STATE)? {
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
        let expand = self.number(uia::EXPAND_STATE)?;
        set(State::Collapsed, expand == Some(0));
        set(State::Expanded, expand == Some(1));
        if let Some(selected) = self.flag(uia::IS_SELECTED)? {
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
        set(State::Protected, self.set(uia::IS_PASSWORD)?);
        set(State::Required, self.set(uia::IS_REQUIRED)?);
        set(
            State::InvalidEntry,
            self.flag(uia::IS_DATA_VALID)? == Some(false),
        );
        set(State::ReadOnly, self.set(uia::VALUE_IS_READ_ONLY)?);
        // TODO(port): a menu item's checked state in its legacy MSAA state.
        Ok(states)
    }

    /// The `Value` pattern's value, else the `RangeValue` pattern's as a
    /// whole number (`NVDAObjects/UIA/__init__.py` 2370 to 2375); none for
    /// File Explorer's items, whose value is their name again (NVDA's
    /// `UIItem`). A combo box, or a looping selector's list, with no
    /// `Value` pattern has its first selected element's name
    /// (`ComboBoxWithoutValuePattern`, 1377 to 1386 and 2746 to 2766); a
    /// progress bar its range value as a percentage of its range
    /// (`ProgressBar`, 2933 to 2952).
    fn value(&mut self, value: UiaPropertyId) -> Call<Option<String>> {
        let class = self.text(uia::CLASS_NAME)?;
        if class.as_deref() == Some("UIItem") {
            return Ok(None);
        }
        let control_type = self.number(uia::CONTROL_TYPE)?;
        let looping = class.is_some_and(|class| class.contains("LoopingSelector"));
        let selector = control_type == Some(uia::COMBO_BOX_TYPE)
            || (control_type == Some(uia::LIST_TYPE) && looping);
        if selector && !self.set(uia::IS_VALUE_PATTERN_AVAILABLE)? {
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
        let range = self.real(uia::RANGE_VALUE)?;
        if control_type == Some(uia::PROGRESS_BAR_TYPE) {
            let Some(range) = range else {
                return self.text(value);
            };
            let low = self.real(uia::RANGE_MINIMUM)?;
            let high = self.real(uia::RANGE_MAXIMUM)?;
            let percent = match (low, high) {
                (Some(low), Some(high))
                    if low.partial_cmp(&high) != Some(std::cmp::Ordering::Equal) =>
                {
                    (range - low) / (high - low) * 100.0
                }
                // No range: the raw value, as NVDA says it.
                (Some(_) | None, Some(_) | None) => range,
            };
            return Ok(Some(format!("{}%", percent.round_ties_even())));
        }
        if let Some(text) = self.text(value)? {
            return Ok(Some(text));
        }
        Ok(range.map(|number| format!("{}", number.round_ties_even())))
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

/// A window handle as UI Automation's native window property gives it,
/// `None` for its 0.
fn window_of(handle: i32) -> Option<WindowHandle> {
    (handle != 0).then(|| WindowHandle(u64::from(handle.cast_unsigned())))
}

/// The window an element is, from its cache, as an event's callback reads
/// its sender: `None` when it is none, or its read failed, which is logged.
pub fn own_window<P: Apis>(
    platform: &mut Platform<P>,
    element: &P::Element,
) -> Option<WindowHandle> {
    match own_window_read(platform, element) {
        Ok(window) => window,
        // Logged on the defect target where it was read.
        Err(CallError::Defect) => None,
        Err(error @ (CallError::Gone | CallError::Failed(_) | CallError::Refused)) => {
            error.log_taken("an element's own window read is none");
            None
        }
    }
}

/// The one read of the window an element is, from its cache.
fn own_window_read<P: Apis>(
    platform: &mut Platform<P>,
    element: &P::Element,
) -> Call<Option<WindowHandle>> {
    Ok(match cached(platform, element, uia::NATIVE_WINDOW)? {
        Value::I4(handle) => window_of(handle),
        Value::Absent
        | Value::Bool(_)
        | Value::R8(_)
        | Value::Text(_)
        | Value::I4s(_)
        | Value::R8s(_)
        | Value::Mixed => None,
    })
}

/// A property from an element's cache, which its request filled: a local
/// read, with no call into the application, that fails only for a
/// property the request did not hold, which is the reader asking what it
/// did not request, a defect logged here.
fn cached<P: Apis>(
    platform: &mut Platform<P>,
    element: &P::Element,
    property: UiaPropertyId,
) -> Call<Value> {
    platform
        .cached(element, property, Access::IgnoreDefault)
        .map_err(|error| cache_failed(property, error))
}

/// A failed read of a property an element's cache request held, which only
/// a defect can cause: logged on the defect target.
pub(crate) fn cache_failed(property: UiaPropertyId, error: CallError) -> CallError {
    tracing::error!(target: DEFECT_TARGET, property = property.0, ?error,
        "a read of an element's cache failed");
    CallError::Defect
}

/// The automation id of an element's raw-view parent.
///
/// # Errors
///
/// When a call fails.
pub fn parent_automation_id<P: Apis>(
    platform: &mut Platform<P>,
    element: &P::Element,
) -> Call<Option<String>> {
    use crate::platform::Condition;
    use verbatim_windows_calls::api::uia::TreeStep;
    let cache = [uia::AUTOMATION_ID];
    let Some(parent) = platform.walk(element, TreeStep::Parent, &Condition::Raw, &cache)? else {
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

struct Msaa<'a, P: Apis> {
    platform: &'a mut Platform<P>,
    object: &'a MsaaObject<P>,
    window: WindowHandle,
    /// `accRole` as this read of the object made it, once: the role and
    /// the states are each judged beside the other.
    role_field: Option<Call<Option<i32>>>,
    /// `accState` as this read made it, once, likewise.
    state_field: Option<Call<Option<i32>>>,
    /// The item's place as this read made it, once, since its index and
    /// total are counted together.
    place: Option<Call<Place>>,
}

/// An MSAA item's place among its siblings and its level, each none where
/// its class gives none: NVDA's `positionInfo`.
#[derive(Clone, Copy, Debug, Default)]
struct Place {
    index: Option<u32>,
    total: Option<u32>,
    level: Option<u32>,
}

/// What Windows says of `window`.
///
/// # Errors
///
/// [`CallError::Gone`] when it does not exist.
fn facts<P: Windows>(platform: &mut P, window: WindowHandle) -> Call<WindowFacts> {
    platform.window(window).ok_or(CallError::Gone)
}

/// `fact` of `window`, read from the window alone.
fn read_window<P: Apis>(
    platform: &mut Platform<P>,
    window: WindowHandle,
    fact: WindowRead,
) -> Call<Option<PropertyValue>> {
    Ok(match fact {
        WindowRead::Handle => Some(PropertyValue::Window(window)),
        // A window gone fails the read, as its probe's does: it is never
        // read as one with no class or process.
        WindowRead::Process => match facts(platform, window)?.process {
            ServingProcess::Process(pid) => Some(PropertyValue::Process(pid)),
            ServingProcess::UnreadConsole => {
                return Err(CallError::Failed(AppFailure::Unreadable));
            }
        },
        WindowRead::Class => Some(PropertyValue::Text(facts(platform, window)?.class)),
        WindowRead::Shown => Some(PropertyValue::Flag(facts(platform, window)?.visible)),
        WindowRead::SystemMenu => Some(PropertyValue::Flag(
            facts(platform, window)?.style.system_menu(),
        )),
        // A window gone has no probe, and fails the read.
        WindowRead::Provider => Some(PropertyValue::Probe(crate::node::probe(platform, window)?)),
    })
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

    /// Whether this is its window's client object at child 0, as NVDA's
    /// `event_objectID` and `event_childID` say. No call.
    fn is_client(&mut self) -> bool {
        let ids = self.platform.object_ids(self.object);
        ids.held_child == 0
            && ids
                .event
                .is_some_and(|event| event.object == objid::CLIENT && event.child == 0)
    }

    /// The child count of a generic client, which NVDA classes as content
    /// of unknown role when it has none (`ContentGenericClient`,
    /// `NVDAObjects/IAccessible/__init__.py` 760 to 777): read only of a
    /// client object whose MSAA role is client, its role read first, and
    /// none of any other, so no other object pays the call
    /// (`docs/design/live-focus.md`, section 13.7).
    // TODO(port): "not `IAccessible2`" (764), and the editable state that
    // only `IAccessible2` gives an MSAA object (`IAccessibleHandler`
    // `__init__.py` 246), once Verbatim reads any object through it.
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

    fn read(&mut self, property: MsaaProperty) -> Call<Option<PropertyValue>> {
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
            // TODO(port): an edit control's text (the editable text phase).
            MsaaRead::TextSummary => None,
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
            return Err(CallError::Gone);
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
        Err(error @ (CallError::Gone | CallError::Failed(_))) => {
            error.log_taken("read as 0 beside another MSAA field");
            Ok(None)
        }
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

/// `transformRoleStates`: a half-checked progress bar shows activity.
fn transform_role_states(role: Role, mut states: StateSet) -> (Role, StateSet) {
    if role == Role::ProgressBar && states.contains(State::Mixed) {
        states.remove(State::Mixed);
        return (Role::BusyIndicator, states);
    }
    (role, states)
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

#[cfg(test)]
#[path = "values_tests.rs"]
mod tests;
