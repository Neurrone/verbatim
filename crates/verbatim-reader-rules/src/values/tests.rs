//! The property table's conversions and NVDA's role and state rules, read
//! from an element's cache or an MSAA object's fields over a scripted
//! platform: each conversion as the table describes it
//! (`crate::api_reads::UiaConversion`), each answer asserted whole.

mod focus_alone;
mod ia2_values;
mod msaa_values;
mod uia_failures;
mod uia_headers;
mod uia_programs;
mod uia_table;
mod uia_values;

use verbatim_model::ThreadId;
use verbatim_model::objects::{HeldIds, MsaaIds};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::window::ServingProcess;
use verbatim_model::{Pid, State, StateSet, WindowHandle};
use verbatim_protocol::peer::{AppFailure, CachedId, NodeRef, PropertyReads, ReadSet, UiaProperty};
use verbatim_windows_calls::api::uia::UiaPropertyId;

use super::{
    Nearest, Object, Source, WindowSet, WindowsMet, cache_for, read, read_among, read_element, uia,
};
use crate::api_reads::{UiaRead, uia as uia_of};
use crate::platform::Field;
use crate::platform::ReadsBy;
use crate::platform::{Ancestor, CallError, GoneBy, Value, WindowFacts};
use crate::scripted::{Apis, Scripted, el, scripted, scripted_reading};

use msaa_values::msaa;

/// `ids` as UI Automation reads them, each one it has a read of.
fn of_uia(ids: &[PropertyId]) -> Vec<UiaProperty> {
    let each = ids
        .iter()
        .map(|&id| UiaProperty::of(id).expect("a UI Automation property"));
    each.collect()
}

/// The window the elements and objects are read in.
const WINDOW: WindowHandle = WindowHandle::of::<0x100>();

/// UI Automation's numbers for the properties `uia` does not name.
const BOUNDING_RECTANGLE: UiaPropertyId = UiaPropertyId(30001);
const PROCESS_ID: UiaPropertyId = UiaPropertyId(30002);
const ACCELERATOR_KEY: UiaPropertyId = UiaPropertyId(30006);
const ACCESS_KEY: UiaPropertyId = UiaPropertyId(30007);
const HELP_TEXT: UiaPropertyId = UiaPropertyId(30013);
const IS_CONTROL_ELEMENT: UiaPropertyId = UiaPropertyId(30016);
const IS_CONTENT_ELEMENT: UiaPropertyId = UiaPropertyId(30017);
const IS_VALUE_PATTERN_AVAILABLE: UiaPropertyId = UiaPropertyId(30043);
const VALUE_VALUE: UiaPropertyId = UiaPropertyId(30045);
const GRID_ROW_COUNT: UiaPropertyId = UiaPropertyId(30062);
const GRID_COLUMN_COUNT: UiaPropertyId = UiaPropertyId(30063);
const GRID_ITEM_ROW: UiaPropertyId = UiaPropertyId(30064);
const GRID_ITEM_COLUMN: UiaPropertyId = UiaPropertyId(30065);
const POSITION_IN_SET: UiaPropertyId = UiaPropertyId(30152);
const FULL_DESCRIPTION: UiaPropertyId = UiaPropertyId(30159);

/// UI Automation's control types the tests name.
const BUTTON: i32 = 50000;
const CHECK_BOX: i32 = 50002;
const COMBO_BOX: i32 = 50003;
const LIST_ITEM: i32 = 50007;
const LIST: i32 = 50008;
const RADIO_BUTTON: i32 = 50013;
const SEPARATOR: i32 = 50038;

/// A platform whose element `e` caches `values`, and every other property
/// a role or state read looks at as absent.
fn element(values: &[(UiaPropertyId, Value)]) -> Scripted {
    element_reading(ReadsBy::Calls, values)
}

/// The same in an outpost that reads as `reads` says.
fn element_reading(reads: ReadsBy, values: &[(UiaPropertyId, Value)]) -> Scripted {
    let mut script = scripted_reading(reads);
    for property in [
        uia::CONTROL_TYPE,
        uia::CLASS_NAME,
        uia::IS_DIALOG,
        uia::NATIVE_WINDOW,
        uia::TOGGLE_STATE,
        uia::HAS_KEYBOARD_FOCUS,
        uia::IS_KEYBOARD_FOCUSABLE,
        uia::IS_ENABLED,
        uia::IS_OFFSCREEN,
        uia::EXPAND_STATE,
        uia::IS_SELECTION_ITEM_PATTERN_AVAILABLE,
        uia::IS_SELECTED,
        uia::CAN_SELECT_MULTIPLE,
        uia::ANNOTATION_TYPES,
        uia::IS_GRABBED,
        uia::IS_PASSWORD,
        uia::IS_REQUIRED,
        uia::IS_DATA_VALID,
        uia::VALUE_IS_READ_ONLY,
        uia::HAS_TEXT,
    ] {
        script.world().caches("e", property, &Value::Absent);
    }
    for (property, value) in values {
        script.world().caches("e", *property, &value.clone());
    }
    script
}

/// `ids` as the cache answers them, none when the read of one calls into
/// the application.
fn of_cache(ids: &[PropertyId]) -> Option<Vec<CachedId>> {
    let each = ids.iter().map(|&id| match uia_of(id)? {
        UiaRead::Cached(id, _) => Some(id),
        UiaRead::Value
        | UiaRead::RuntimeId
        | UiaRead::Suggestions
        | UiaRead::ContainingGrid
        | UiaRead::SelectedInContainer
        | UiaRead::TextCanBeSelected
        | UiaRead::WindowLineCount
        | UiaRead::ControllerFor
        | UiaRead::RowHeaderText
        | UiaRead::ColumnHeaderText => None,
    });
    each.collect()
}

/// `set` of element `e` in `script`, each property's reading in order: as a
/// handler reads its sender when the cache answers every one, else as a
/// worker reads an object.
fn readings(
    script: &mut Scripted,
    set: &[PropertyId],
) -> Vec<Result<Option<PropertyValue>, AppFailure>> {
    let reads = match of_cache(set) {
        Some(set) => read_element(script.api(), &el("e"), Nearest::Known(WINDOW), &set)
            .map_err(CallError::from),
        None => by_worker(script, set),
    };
    reads
        .expect("a read")
        .0
        .into_iter()
        .map(|read| read.value)
        .collect()
}

/// `set` of element `e` in `script`, as a worker reads it.
fn by_worker(script: &mut Scripted, set: &[PropertyId]) -> Result<PropertyReads, CallError> {
    let object = Object::Uia(el("e"));
    read(script, WINDOW, Source::Object(&object, &ReadSet::of(set)))
}

/// The one property `id` of an element caching `values`.
fn one(values: &[(UiaPropertyId, Value)], id: PropertyId) -> Option<PropertyValue> {
    let mut script = element(values);
    let [reading] = readings(&mut script, &[id])
        .try_into()
        .expect("one reading");
    reading.expect("a reading that did not fail")
}

fn text(text: &str) -> Value {
    Value::Text(text.to_owned())
}

fn shown(text: &str) -> PropertyValue {
    PropertyValue::Text(text.to_owned())
}

fn states(states: &[State]) -> PropertyValue {
    let mut set = StateSet::new();
    for &state in states {
        set.insert(state);
    }
    PropertyValue::States(set)
}

fn facts(class: &str, visible: bool) -> WindowFacts {
    WindowFacts {
        class: class.to_owned(),
        process: ServingProcess::Process(Pid::of::<9000>()),
        program: Pid::of::<9000>(),
        thread: ThreadId::new(9004).expect("a thread"),
        visible,
        topmost: false,
        style: crate::platform::Style(0),
        control_id: 0,
    }
}

#[test]
fn a_cache_holds_the_native_window_and_what_each_property_reads() {
    assert_eq!(cache_for(&[]), [uia::NATIVE_WINDOW]);
    assert_eq!(
        cache_for(&of_uia(&[PropertyId::Name, PropertyId::Value])),
        [
            uia::CONTROL_TYPE,
            uia::NAME,
            uia::CLASS_NAME,
            uia::NATIVE_WINDOW,
            uia::IS_VALUE_PATTERN_AVAILABLE,
            VALUE_VALUE,
            uia::RANGE_VALUE,
            uia::RANGE_MINIMUM,
            uia::RANGE_MAXIMUM
        ]
    );
    let mut states = cache_for(&of_uia(&[PropertyId::States]));
    states.retain(|property| [uia::IS_OFFSCREEN, uia::IS_DIALOG].contains(property));
    assert_eq!(states, [uia::IS_OFFSCREEN, uia::IS_DIALOG]);
}

/// A window gone fails a read of its facts, never reading as one with no
/// class or process.
#[test]
fn a_window_gone_fails_a_read_of_its_facts() {
    for id in [
        PropertyId::WindowClass,
        PropertyId::WindowShown,
        PropertyId::Process,
        PropertyId::WindowControlId,
        PropertyId::TopLevelWindowClass,
    ] {
        let set = WindowSet::of(&ReadSet::<NodeRef>::of(&[id])).expect("the window's facts");
        let mut script = scripted();
        let world = script.world();
        world.window(WindowHandle::of::<256>(), None::<WindowFacts>);
        if id == PropertyId::TopLevelWindowClass {
            // With no window above it, it is asked whether it is the desktop.
            world.ancestor(WINDOW, Ancestor::Root, None).desktop(None);
        }
        assert_eq!(
            read::<Apis>(&mut script, WINDOW, Source::Window(&set)),
            Err(CallError::Gone(GoneBy::Check)),
            "{id:?}"
        );
    }
}

/// Two nodes in one window ask Windows once for its facts, and each its own
/// properties; a node in another window asks for that one's.
#[test]
fn nodes_in_one_window_read_its_facts_once() {
    let mut script = scripted();
    let world = script.world();
    let other = WindowHandle::of::<512>();
    for (window, class) in [(WINDOW, "Edit"), (WINDOW, "asked again"), (other, "Static")] {
        world.window(window, Some(facts(class, true)));
    }
    for name in ["e", "f"] {
        world.caches(name, uia::NAME, &Value::Text(name.to_owned()));
    }
    let set = ReadSet::<NodeRef>::of(&[PropertyId::Name, PropertyId::WindowClass]);
    let mut met = WindowsMet::default();
    let mut of = |name, window| {
        let object = Object::Uia(el(name));
        let read = read_among(&mut script, window, Source::Object(&object, &set), &mut met);
        let read = read.expect("a read").0.into_iter();
        read.map(|read| read.value).collect::<Vec<_>>()
    };
    let both = |name: &str, class: &str| {
        [name, class].map(|text| Ok(Some(PropertyValue::Text(text.to_owned()))))
    };
    assert_eq!(of("e", WINDOW), both("e", "Edit"));
    assert_eq!(of("f", WINDOW), both("f", "Edit"));
    assert_eq!(of("f", other), both("f", "Static"));
}

#[test]
fn a_window_set_is_only_of_the_windows_own_facts() {
    for objects_own in [PropertyId::Name, PropertyId::Ia2UniqueId] {
        assert!(WindowSet::of(&ReadSet::<NodeRef>::of(&[objects_own])).is_none());
    }
    let set = WindowSet::of(&ReadSet::<NodeRef>::of(&[
        PropertyId::NativeWindow,
        PropertyId::WindowShown,
        PropertyId::MsaaAddress,
    ]))
    .expect("the window's facts");
    let mut script = scripted();
    script
        .world()
        .window(WindowHandle::of::<256>(), Some(facts("Button", false)));
    let reads = read::<Apis>(&mut script, WINDOW, Source::Window(&set)).expect("a read");
    assert_eq!(
        reads
            .0
            .into_iter()
            .map(|read| read.value)
            .collect::<Vec<_>>(),
        [
            Ok(Some(PropertyValue::Window(WINDOW))),
            Ok(Some(PropertyValue::Flag(false))),
            Ok(Some(PropertyValue::MsaaAddress(HeldIds {
                event: Some(
                    MsaaIds {
                        window: WINDOW,
                        object: -4,
                        child: 0
                    }
                    .event_ids()
                ),
                held_child: 0
            }))),
        ]
    );
}

/// A property's cache holds what its rule reads: a value from a selection,
/// which asks the role rule, caches the role rule's reads, and the states
/// rule, which asks it too, holds them all.
#[test]
fn a_propertys_cache_holds_what_its_rule_reads() {
    let cache = super::cache_for(&of_uia(&[PropertyId::ValueFromSelection]));
    for read in super::ROLE {
        assert!(cache.contains(read), "{read} in {cache:?}");
        assert!(super::STATES.contains(read), "{read} in the states rule's");
    }
}

/// The ids of an object held at child 0.
const WHOLE: HeldIds = HeldIds {
    event: None,
    held_child: 0,
};

/// NVDA's UI Automation `ProgressBar` (`NVDAObjects/UIA/__init__.py` 2933 to
/// 2952): its range value as a percentage of its range, rounded half to
/// even as Python's `round`, then "%"; with no range the raw value; with no
/// range value the `Value` pattern's text.
#[test]
fn a_progress_bars_value_is_its_range_as_a_percentage() {
    let bar = |range: Value, low: Value, high: Value| {
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(uia::PROGRESS_BAR_TYPE)),
                (VALUE_VALUE, text("busy")),
                (uia::RANGE_VALUE, range),
                (uia::RANGE_MINIMUM, low),
                (uia::RANGE_MAXIMUM, high),
            ],
            PropertyId::Value,
        )
    };
    let r = Value::R8;
    assert_eq!(bar(r(45.0), r(0.0), r(100.0)), Some(shown("45%")));
    assert_eq!(bar(r(1.0), r(0.0), r(8.0)), Some(shown("12%")));
    assert_eq!(bar(r(2.5), r(0.0), r(100.0)), Some(shown("2%")));
    assert_eq!(bar(r(3.5), r(0.0), r(100.0)), Some(shown("4%")));
    assert_eq!(bar(r(7.0), r(5.0), r(5.0)), Some(shown("7%")));
    assert_eq!(bar(Value::Absent, r(0.0), r(100.0)), Some(shown("busy")));
    // A bound not given is UI Automation's default, 0, which NVDA reads
    // (2941 and 2942).
    assert_eq!(bar(r(100.0), Value::Absent, r(200.0)), Some(shown("50%")));
    assert_eq!(bar(r(4.0), r(8.0), Value::Absent), Some(shown("50%")));
    assert_eq!(bar(r(7.0), Value::Absent, Value::Absent), Some(shown("7%")));
    // Only the number to be rounded need be finite.
    assert_eq!(bar(r(1.0), r(0.0), r(f64::INFINITY)), Some(shown("0%")));
}

/// A list's shortcut is read only of a list, its role read first in the same
/// read, as an entered ancestor's speech says no other's: UI
/// Automation's from its cache, MSAA's by one `accKeyboardShortcut` call made
/// only for a list.
#[test]
fn a_lists_shortcut_is_read_only_of_a_list() {
    let shortcut = |control: i32| {
        let values = [
            (uia::CONTROL_TYPE, Value::I4(control)),
            (ACCESS_KEY, text("Alt+L")),
            (ACCELERATOR_KEY, Value::Absent),
        ];
        one(&values, PropertyId::ListShortcut)
    };
    assert_eq!(shortcut(LIST), Some(shown("Alt+L")));
    assert_eq!(shortcut(BUTTON), None);
    let msaa_shortcut = |role: i32, calls: &[(Field, Value)]| {
        let mut script = scripted();
        script
            .world()
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(role)));
        script
            .world()
            .field(el("o"), Field::State, Ok::<_, CallError>(Value::Absent));
        for (field, value) in calls {
            script
                .world()
                .field(el("o"), *field, Ok::<_, CallError>(value.clone()));
        }
        let read = msaa(&mut script, &[PropertyId::ListShortcut]);
        assert!(
            script.world().done(),
            "every scripted call made: {script:?}"
        );
        read
    };
    // ROLE_SYSTEM_LIST and ROLE_SYSTEM_PUSHBUTTON.
    let list = msaa_shortcut(0x21, &[(Field::Shortcut, text("Alt+L"))]);
    assert_eq!(list, [Ok(Some(shown("Alt+L")))]);
    assert_eq!(msaa_shortcut(0x2B, &[]), [Ok(None)]);
}
