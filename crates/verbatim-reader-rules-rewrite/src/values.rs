//! An object's properties, from what its interface gives: each API's reads
//! of the property table ([`crate::api_reads`]), with NVDA's rules for
//! roles and states.

mod asked;
mod controls;
mod ia2_attributes;
mod msaa_values;
mod roles;
mod table_facts;
mod uia_values;

use verbatim_log::{self as log, Category};
use verbatim_model::objects::{ElementKey, HeldIds};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::window::ServingProcess;
use verbatim_model::{Rect, Role, State, StateSet, WindowHandle};
use verbatim_protocol::peer::{
    AppFailure, CachedId, CommonProperty, Ia2Property, MsaaProperty, NodeRef, PropertyRead,
    PropertyReads, ReadSet, UiaProperty,
};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::api::{UiaCacheApi, Witnessed};

use crate::answers::windows::thread_focus;
use crate::api_reads::{self, MsaaRead, UiaConversion, UiaRead, WindowRead, msaa_read, uia_read};
use crate::platform::{
    Access, Ancestor, Call, CallError, CallErrorExt as _, GoneBy, PlainFacts, Platform, Read,
    Value, WindowFacts, Windows,
};
use crate::platform::{Apis, CallbackApis, MsaaObject};
use verbatim_windows_calls::api::Missed;

pub use asked::Asked;
pub(crate) use asked::alone;
pub(crate) use controls::{ControlReads, WindowsMet};
use msaa_values::Msaa;
pub(crate) use msaa_values::is_client_object;
pub(crate) use roles::states_of_msaa;
pub(crate) use uia_values::text_of;
use uia_values::{Cached, Uia, UnreadRole};

/// UI Automation's numbers for the properties the rules name.
pub mod uia {
    #![expect(missing_docs, reason = "each is UI Automation's own name")]
    pub use verbatim_windows_calls::api::uia::{UiaAttributeId, UiaPropertyId};
    pub const RUNTIME_ID: UiaPropertyId = UiaPropertyId(30000);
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
    pub const ITEM_STATUS: UiaPropertyId = UiaPropertyId(30026);
    pub const IS_REQUIRED: UiaPropertyId = UiaPropertyId(30025);
    pub const IS_SELECTION_ITEM_PATTERN_AVAILABLE: UiaPropertyId = UiaPropertyId(30036);
    pub const IS_SELECTION_PATTERN_AVAILABLE: UiaPropertyId = UiaPropertyId(30037);
    pub const HELP_TEXT: UiaPropertyId = UiaPropertyId(30013);
    pub const HAS_TEXT: UiaPropertyId = UiaPropertyId(30040);
    pub const VALUE: UiaPropertyId = UiaPropertyId(30045);
    pub const VALUE_IS_READ_ONLY: UiaPropertyId = UiaPropertyId(30046);
    pub const IS_VALUE_PATTERN_AVAILABLE: UiaPropertyId = UiaPropertyId(30043);
    pub const RANGE_VALUE: UiaPropertyId = UiaPropertyId(30047);
    pub const RANGE_MINIMUM: UiaPropertyId = UiaPropertyId(30049);
    pub const RANGE_MAXIMUM: UiaPropertyId = UiaPropertyId(30050);
    pub const DRAG_DROP_EFFECT: UiaPropertyId = UiaPropertyId(30139);
    pub const DROP_TARGET_EFFECT: UiaPropertyId = UiaPropertyId(30142);
    pub const COMBO_BOX_TYPE: i32 = 50003;
    pub const LIST_TYPE: i32 = 50008;
    pub const PROGRESS_BAR_TYPE: i32 = 50012;
    pub const CUSTOM_TYPE: i32 = 50025;
    pub const SELECTED_ITEMS: UiaPropertyId = UiaPropertyId(30059);
    pub const CAN_SELECT_MULTIPLE: UiaPropertyId = UiaPropertyId(30060);
    pub const GRID_ROW_COUNT: UiaPropertyId = UiaPropertyId(30062);
    pub const GRID_COLUMN_COUNT: UiaPropertyId = UiaPropertyId(30063);
    pub const GRID_ITEM_ROW: UiaPropertyId = UiaPropertyId(30064);
    pub const GRID_ITEM_COLUMN: UiaPropertyId = UiaPropertyId(30065);
    pub const GRID_ITEM_ROW_SPAN: UiaPropertyId = UiaPropertyId(30066);
    pub const GRID_ITEM_COLUMN_SPAN: UiaPropertyId = UiaPropertyId(30067);
    pub const EXPAND_STATE: UiaPropertyId = UiaPropertyId(30070);
    pub const IS_SELECTED: UiaPropertyId = UiaPropertyId(30079);
    pub const TOGGLE_STATE: UiaPropertyId = UiaPropertyId(30086);
    pub const IS_DATA_VALID: UiaPropertyId = UiaPropertyId(30103);
    pub const CONTROLLER_FOR: UiaPropertyId = UiaPropertyId(30104);
    pub const PROVIDER_DESCRIPTION: UiaPropertyId = UiaPropertyId(30107);
    pub const ANNOTATION_TYPES: UiaPropertyId = UiaPropertyId(30155);
    /// `AnnotationType_Comment`.
    pub const COMMENT_ANNOTATION: i32 = 60003;
    pub const IS_GRABBED: UiaPropertyId = UiaPropertyId(30138);
    pub const POSITION_IN_SET: UiaPropertyId = UiaPropertyId(30152);
    pub const SIZE_OF_SET: UiaPropertyId = UiaPropertyId(30153);
    pub const LEVEL: UiaPropertyId = UiaPropertyId(30154);
    pub const FULL_DESCRIPTION: UiaPropertyId = UiaPropertyId(30159);
    pub const IS_DIALOG: UiaPropertyId = UiaPropertyId(30174);
    pub const LOCALIZED_CONTROL_TYPE: UiaPropertyId = UiaPropertyId(30004);
    pub const IS_TABLE_PATTERN_AVAILABLE: UiaPropertyId = UiaPropertyId(30038);
    pub const CONTAINING_GRID: UiaPropertyId = UiaPropertyId(30068);
    pub const LEGACY_DESCRIPTION: UiaPropertyId = UiaPropertyId(30094);
    pub const LEGACY_STATE: UiaPropertyId = UiaPropertyId(30096);
    pub const LIVE_SETTING: UiaPropertyId = UiaPropertyId(30135);
    pub const ROW_HEADER_ITEMS: UiaPropertyId = UiaPropertyId(30084);
    pub const COLUMN_HEADER_ITEMS: UiaPropertyId = UiaPropertyId(30085);
    pub const ARIA_ROLE: UiaPropertyId = UiaPropertyId(30101);
    pub const ARIA_PROPERTIES: UiaPropertyId = UiaPropertyId(30102);
    pub const LANDMARK_TYPE: UiaPropertyId = UiaPropertyId(30157);
    /// The text attribute of a range's language.
    pub const CULTURE: UiaAttributeId = UiaAttributeId(40004);
    /// The text attribute of whether a range can be changed.
    pub const IS_READ_ONLY: UiaAttributeId = UiaAttributeId(40015);
}

/// An object, in the interface it is read through.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "P: crate::saved::SavesObjects",
    deserialize = "P: crate::saved::RestoresObjects"
))]
pub enum Object<P: Apis> {
    /// A UI Automation element.
    Uia(P::Element),
    /// An MSAA object.
    Msaa(#[serde(with = "crate::platform::saved_object")] MsaaObject<P>),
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
/// the role rule's, which it asks, whether it is off screen, and whether it
/// has the text a worker asks for its read-only state.
const STATES: &[UiaPropertyId] = &[
    uia::CONTROL_TYPE,
    uia::TOGGLE_STATE,
    uia::CLASS_NAME,
    uia::IS_DIALOG,
    uia::NATIVE_WINDOW,
    uia::IS_OFFSCREEN,
    uia::HAS_TEXT,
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

/// What the rule of `read` reads beyond its entry's own ids: the one list
/// the cache is made from and the rule reads, so that no property's cache
/// can miss what its rule asks.
const fn rule_reads(read: UiaRead) -> &'static [UiaPropertyId] {
    let conversion = match read {
        UiaRead::Cached(id) => api_reads::cached(id).conversion,
        UiaRead::Value => return VALUE,
        UiaRead::RuntimeId
        | UiaRead::Suggestions
        | UiaRead::ContainingGrid
        | UiaRead::ControllerFor
        | UiaRead::RowHeaderText
        | UiaRead::ColumnHeaderText => return &[],
    };
    match conversion {
        UiaConversion::ControlTypeToRole
        | UiaConversion::ValueFromSelection
        | UiaConversion::ListShortcut => ROLE,
        UiaConversion::States => STATES,
        UiaConversion::Text
        | UiaConversion::FirstText
        | UiaConversion::Shortcut
        | UiaConversion::Count
        | UiaConversion::Flag
        | UiaConversion::Rect
        | UiaConversion::Window
        | UiaConversion::Process
        | UiaConversion::Number
        | UiaConversion::Cell
        | UiaConversion::TableCounts
        | UiaConversion::NearestWindowClass
        | UiaConversion::WinFormsComboBoxList
        | UiaConversion::NearestWindowShown
        | UiaConversion::ControlAndContent
        | UiaConversion::ControlType
        | UiaConversion::LandmarkType
        | UiaConversion::NearestWindowControlId
        | UiaConversion::NearestWindowParentClass
        | UiaConversion::NearestWindowTopLevelClass
        | UiaConversion::Integer
        | UiaConversion::LiveSetting => &[],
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
            cache.extend_from_slice(read.ids());
            cache.extend_from_slice(rule_reads(read));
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
    read_among(platform, window, source, &mut WindowsMet::default())
}

/// The same, of a node among others whose windows' facts are `met`.
///
/// # Errors
///
/// [`read`]'s.
pub(crate) fn read_among<P: Apis>(
    platform: &mut Platform<P>,
    window: WindowHandle,
    source: Source<'_, P>,
    met: &mut WindowsMet,
) -> Call<PropertyReads> {
    let read = match source {
        Source::Object(Object::Uia(element), set) => {
            // One reader for the whole set, so that its role is judged once.
            let mut uia = Uia {
                platform,
                element,
                window,
            };
            let set = set.of_uia();
            answers(set.into_iter().map(|p| (p.id(), p)), |p| {
                met.once(window, p.id(), || uia.read(p))
            })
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
                tree_item: None,
                attributes: None,
            };
            let of_msaa = set.of_msaa().into_iter().map(MsaaPart::Msaa);
            let ia2 = if object.is_ia2() { set.of_ia2() } else { &[] };
            let of_ia2 = ia2.iter().copied().map(MsaaPart::Ia2);
            let parts = of_msaa.chain(of_ia2).map(|part| (part.id(), part));
            answers(parts, |part| match part {
                MsaaPart::Msaa(property) => met.once(window, property.id(), || msaa.read(property)),
                MsaaPart::Ia2(property) => msaa.read_ia2(property),
            })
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
/// role, or the edit field's by its class ([`plain_field`]); invisible and
/// unavailable from its style; its window's facts as a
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
    // The role and the states are both judged from it, read once.
    let mut field = None;
    let mut plain_field = |platform: &mut Platform<P>| match field {
        Some(field) => Ok(field),
        None => plain_field(platform, window).map(|read| *field.insert(read)),
    };
    let read = answers(set.into_iter().map(|p| (p.id(), p.id())), |id| {
        Ok(match id {
            PropertyId::Name => {
                (!facts.text.is_empty()).then(|| PropertyValue::Text(facts.text.clone()))
            }
            PropertyId::Role => {
                let field = plain_field(platform)?;
                Some(PropertyValue::Role(
                    field.map_or(Role::Window, |_| Role::EditableText),
                ))
            }
            PropertyId::States => {
                let mut states = StateSet::new();
                if !facts.visible {
                    states.insert(State::Invisible);
                }
                if facts.disabled {
                    states.insert(State::Disabled);
                }
                let multiline = match plain_field(platform)? {
                    Some(PlainField::Edit) => facts.multiline,
                    Some(PlainField::Scintilla) => true,
                    None => false,
                };
                if multiline {
                    states.insert(State::Multiline);
                }
                Some(PropertyValue::States(states))
            }
            PropertyId::NativeWindow => read_window(platform, window, WindowRead::Handle)?,
            PropertyId::Process => read_window(platform, window, WindowRead::Process)?,
            PropertyId::WindowClass => read_window(platform, window, WindowRead::Class)?,
            PropertyId::WindowShown => read_window(platform, window, WindowRead::Shown)?,
            PropertyId::WindowControlId => read_window(platform, window, WindowRead::ControlId)?,
            PropertyId::ParentWindowClass => {
                read_window(platform, window, WindowRead::ParentClass)?
            }
            PropertyId::TopLevelWindowClass => {
                read_window(platform, window, WindowRead::TopLevelClass)?
            }
            PropertyId::Value
            | PropertyId::Description
            | PropertyId::KeyboardShortcut
            | PropertyId::PositionInSet
            | PropertyId::SetSize
            | PropertyId::Level
            | PropertyId::Rect
            | PropertyId::ClassName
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
            | PropertyId::ValueIsReadOnly
            | PropertyId::ComboBoxList
            | PropertyId::ChildCount
            | PropertyId::MsaaAddress
            | PropertyId::IsContent
            | PropertyId::SystemMenu
            | PropertyId::UiaProvider
            | PropertyId::ClientChildCount
            | PropertyId::FocusInside
            | PropertyId::WindowFocused
            | PropertyId::FrameworkId
            | PropertyId::Ia2Attributes
            | PropertyId::Ia2UniqueId
            | PropertyId::ProviderDescription
            | PropertyId::Offscreen
            | PropertyId::ItemStatus
            | PropertyId::ControlType
            | PropertyId::RowSpan
            | PropertyId::ColumnSpan
            | PropertyId::LocalizedControlType
            | PropertyId::AriaRole
            | PropertyId::AriaProperties
            | PropertyId::LandmarkType
            | PropertyId::HasTablePattern
            | PropertyId::ContainingGrid
            | PropertyId::RowHeaderText
            | PropertyId::ColumnHeaderText
            | PropertyId::ControllerFor
            | PropertyId::LiveSetting
            | PropertyId::LegacyState
            | PropertyId::LegacyDescription => {
                log::defect!(
                    Category::Uia,
                    ?id,
                    "a common property's id is one only one API reads"
                );
                return Err(CallError::Defect);
            }
        })
    });
    read.map_err(CallError::from)
}

/// An edit field NVDA makes of a plain window by its class alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlainField {
    /// An `EditBase`, multiline by its style (`NVDAObjects/window/edit.py` 1021
    /// to 1034; `akelEdit.py` 146).
    Edit,
    /// A `Scintilla`, always multiline (`NVDAObjects/window/scintilla.py` 331
    /// to 339).
    Scintilla,
}

/// The edit field `window` is to NVDA, which adds its window classes to a plain
/// `Window` too (`Window.findOverlayClasses`,
/// `NVDAObjects/window/__init__.py` 123 to 143): none for a window gone, which
/// has no class.
// TODO(port): a window of another class that holds its thread's caret, NVDA's
// `DisplayModelEditableText` (149 to 157; `docs/parity/focus-events.md`,
// "Reads of the focus NVDA makes itself").
fn plain_field<P: Apis>(
    platform: &mut Platform<P>,
    window: WindowHandle,
) -> Call<Option<PlainField>> {
    let Some(facts) = platform.window(window)? else {
        return Ok(None);
    };
    Ok(match verbatim_window_classes::normalize(&facts.class) {
        "Edit" | "RichEdit" | "RichEdit20" | "REComboBox20W" | "RICHEDIT50W" | "AkelEditW"
        | "AkelEditA" => Some(PlainField::Edit),
        "Scintilla" | "TScintilla" => Some(PlainField::Scintilla),
        _ => None,
    })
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
pub fn read_element<A: CallbackApis + Witnessed>(
    api: &mut A,
    element: &A::Element,
    nearest: Nearest,
    set: &[CachedId],
) -> Result<PropertyReads, Unread> {
    let mut cached = Cached {
        api,
        element,
        nearest,
        role: None,
    };
    answers(set.iter().map(|&id| (id.id(), id)), |id| cached.read(id))
}

/// The states of an event's sender, as it tells of their change. Where its role
/// could not be read, which the event's own [`CachedId::Role`] then says, they
/// are as of a control of no known role: NVDA tells a change of the focus with
/// the role it took as it made the focus's object (`UIAHandler/__init__.py`
/// 1012, `NVDAObjects/UIA/__init__.py` 1898 to 1902), and only Core knows
/// whether the sender is the focus and what role it has.
///
/// # Errors
///
/// [`Unread`], as [`read_element`]'s.
pub fn read_changed_states<A: CallbackApis + Witnessed>(
    api: &mut A,
    element: &A::Element,
    nearest: Nearest,
) -> Result<PropertyReads, Unread> {
    let mut cached = Cached {
        api,
        element,
        nearest,
        role: None,
    };
    answers([(PropertyId::States, ())], |()| {
        let states = cached.states(UnreadRole::Unknown)?;
        Ok(Some(PropertyValue::States(states)))
    })
}

/// The runtime id of an event's sender, as its key, from the event's cache,
/// whose request always holds it ([`crate::event::uia_cache`]): what
/// `GetRuntimeId` answers, with no call, since UI Automation's own copy of an
/// element's runtime id lapses. `None` for a sender that has none, as a
/// simple MSAA child whose parent cannot be read has none.
///
/// # Errors
///
/// The read's own ([`Asked::or_fail`]).
pub fn cached_runtime_id<A: UiaCacheApi + Witnessed>(
    api: &mut A,
    element: &A::Element,
) -> Call<Option<ElementKey>> {
    Ok(match cached(api, element, uia::RUNTIME_ID).or_fail()? {
        Value::I4s(id) => crate::platform::element_key(id).ok(),
        Value::Absent
        | Value::Bool(_)
        | Value::I4(_)
        | Value::R8(_)
        | Value::Text(_)
        | Value::R8s(_)
        | Value::Mixed => None,
    })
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
    Gone(GoneBy),
    /// A call was not made ([`CallError::Refused`]).
    Refused,
    /// The reader broke its own rule ([`CallError::Defect`]), logged where
    /// it was found.
    Defect,
    /// The replay's recording does not answer a call
    /// ([`CallError::Missed`]); never live.
    Missed(Missed),
}

impl From<Unread> for CallError {
    fn from(unread: Unread) -> Self {
        match unread {
            Unread::Gone(by) => Self::Gone(by),
            Unread::Refused => Self::Refused,
            Unread::Defect => Self::Defect,
            Unread::Missed(miss) => Self::Missed(miss),
        }
    }
}

/// Each property's value by `value`: a read that fails carries its
/// failure, logged here with the property's id, its taker; one gone, not
/// made, or a defect fails the whole.
fn answers<T>(
    items: impl IntoIterator<Item = (PropertyId, T)>,
    mut value: impl FnMut(T) -> Call<Option<PropertyValue>>,
) -> Result<PropertyReads, Unread> {
    let mut values = Vec::new();
    for (id, item) in items {
        let value = match value(item) {
            Ok(value) => Ok(value),
            Err(CallError::Failed(why)) => {
                log::handled!(
                    Category::Uia,
                    ?id,
                    ?why,
                    "a property's read failed; it is sent as failed"
                );
                Err(why)
            }
            // A call not made says nothing of the value: the read fails.
            Err(CallError::Gone(by)) => return Err(Unread::Gone(by)),
            Err(CallError::Refused) => return Err(Unread::Refused),
            Err(CallError::Defect) => return Err(Unread::Defect),
            Err(CallError::Missed(miss)) => return Err(Unread::Missed(miss)),
        };
        values.push(PropertyRead { id, value });
    }
    Ok(PropertyReads(values))
}

/// A property an MSAA object is read for: MSAA's, or one of `IAccessible2`'s
/// own, which an object without it is not asked.
#[derive(Clone, Copy)]
enum MsaaPart {
    Msaa(MsaaProperty),
    Ia2(Ia2Property),
}

impl MsaaPart {
    const fn id(self) -> PropertyId {
        match self {
            Self::Msaa(property) => property.id(),
            Self::Ia2(property) => property.id(),
        }
    }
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
        event: Some(crate::node::client_ids(window).event_ids()),
        held_child: 0,
    })
}

impl WindowSet {
    /// What of `set` an MSAA object is read for, `None` when a property in it
    /// needs the object, as each of `IAccessible2`'s own does.
    #[must_use]
    pub fn of<R>(set: &ReadSet<R>) -> Option<Self> {
        if !set.of_ia2().is_empty() {
            return None;
        }
        let facts = set
            .of_msaa()
            .into_iter()
            .map(|property| match msaa_read(property)? {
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
                | MsaaRead::FocusInside
                | MsaaRead::Location
                | MsaaRead::TreeViewChildCount
                | MsaaRead::Place(_) => None,
            });
        facts.collect::<Option<_>>().map(Self)
    }
}

/// A window handle as UI Automation's native window property gives it,
/// `None` for its 0.
fn window_of(handle: i32) -> Option<WindowHandle> {
    WindowHandle::try_from(u64::from(handle.cast_unsigned())).ok()
}

/// The window an element is, from its cache, as an event's callback reads
/// its sender: `None` when it is none, or its read failed, which is logged.
///
/// # Errors
///
/// [`Missed`], a replay's alone.
pub fn own_window<A: UiaCacheApi + Witnessed>(
    api: &mut A,
    element: &A::Element,
) -> Read<Option<WindowHandle>> {
    match own_window_read(api, element) {
        Ok(window) => Ok(window),
        // Logged as a defect where it was read.
        Err(CallError::Defect) => Ok(None),
        Err(CallError::Missed(miss)) => Err(miss),
        Err(error @ (CallError::Gone(_) | CallError::Failed(_) | CallError::Refused)) => {
            error.log_taken("an element's own window read is none");
            Ok(None)
        }
    }
}

/// The one read of the window an element is, from its cache.
fn own_window_read<A: UiaCacheApi + Witnessed>(
    api: &mut A,
    element: &A::Element,
) -> Call<Option<WindowHandle>> {
    Ok(match cached(api, element, uia::NATIVE_WINDOW).or_fail()? {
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
/// read, with no call into the application, opened by saying what its failure
/// costs ([`Asked`]). A property the request did not hold is a defect, logged
/// where it is read.
fn cached<A: UiaCacheApi + Witnessed>(
    api: &mut A,
    element: &A::Element,
    property: UiaPropertyId,
) -> Asked {
    crate::platform::cached(api, element, property, Access::IgnoreDefault)
}

/// What Windows says of `window`.
///
/// # Errors
///
/// [`CallError::Gone`] when it does not exist.
fn facts<P: Windows>(platform: &mut P, window: WindowHandle) -> Call<WindowFacts> {
    platform
        .window(window)
        .map_err(|miss| CallError::Missed(miss.into()))?
        .ok_or(CallError::Gone(GoneBy::Check))
}

/// The class name of `window`'s `ancestor`, its parent or its top-level
/// window, `None` when it has none, or that has gone. The desktop is its own
/// top-level window, as [`top`] says for an event's window.
///
/// # Errors
///
/// [`CallError::Gone`] when `window` does not exist.
fn class_above<P: Windows>(
    platform: &mut P,
    window: WindowHandle,
    ancestor: Ancestor,
) -> Call<Option<String>> {
    let miss = |miss: P::Miss| CallError::Missed(miss.into());
    let above = match ancestor {
        Ancestor::Parent => platform.ancestor(window, ancestor),
        Ancestor::Root | Ancestor::RootOwner => crate::node::top(platform, window, ancestor),
    };
    let Some(above) = above.map_err(miss)? else {
        // Windows answers a window gone so too, which fails the read.
        return facts(platform, window).map(|_| None);
    };
    let above = platform.window(above).map_err(miss)?;
    Ok(above.map(|above| above.class))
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
        WindowRead::ControlId => Some(PropertyValue::Integer(facts(platform, window)?.control_id)),
        WindowRead::ParentClass => {
            class_above(platform, window, Ancestor::Parent)?.map(PropertyValue::Text)
        }
        WindowRead::TopLevelClass => {
            class_above(platform, window, Ancestor::Root)?.map(PropertyValue::Text)
        }
        // Asked of the window's own thread, where NVDA asks the one in front:
        // Core refuses a focus that is not in front anyway.
        WindowRead::Focused => {
            let thread = facts(platform, window)?.thread;
            let focus = thread_focus(platform.api(), Some(thread))
                .map_err(|miss| CallError::Missed(miss.into()))?;
            Some(PropertyValue::Flag(focus == Some(window)))
        }
        // A window gone has no probe, and fails the read.
        WindowRead::Provider => Some(PropertyValue::Probe(crate::node::probe(platform, window)?)),
    })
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

#[cfg(test)]
mod tests;
