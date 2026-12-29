//! The conversions of the properties' rows and NVDA's role and state rules, read
//! from an element's cache or an MSAA object's fields over a scripted
//! platform: each conversion as the table describes it
//! (`verbatim_model::property::UiaConversion`), each answer asserted whole.

use super::{Nearest, WindowSet, WindowsMet, cache_for, read_among, read_element};
use crate::api_reads::{UiaRead, uia as uia_of};
use crate::facts::CacheRule;
use crate::facts::role::ROLE;
use crate::platform::{Ancestor, Call, CallError, Field, GoneBy, ReadsBy, Value, WindowNow};
use crate::scripted::{
    Apis, Script, Scripted, el, scripted, scripted_reading, uia_gone, window_now,
};
use crate::values::{Object, Source, read, uia};
use verbatim_model::class::Class;
use verbatim_model::objects::{ElementKey, HeldIds, MsaaIds};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State, StateSet, WindowHandle};
use verbatim_protocol::peer::{AppFailure, CachedId, NodeRef, PropertyReads, ReadSet, UiaProperty};
use verbatim_windows_calls::api::msaa::Ia2Call;
use verbatim_windows_calls::api::program::{
    ProgramAnswer, ProgramFailure, Shape, Shapes, StepAnswer, StepRead,
};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::object::ObjectId;

pub(crate) mod msaa_values;
pub(crate) mod uia_failures;
pub(crate) mod uia_table;
pub(crate) mod uia_values;

/// `ids` as UI Automation reads them, each one it has a read of.
pub(crate) fn of_uia(ids: &[PropertyId]) -> Vec<UiaProperty> {
    let each = ids
        .iter()
        .map(|&id| UiaProperty::of(id).expect("a UI Automation property"));
    each.collect()
}

/// The window the elements and objects are read in.
pub(crate) const WINDOW: WindowHandle = WindowHandle::of::<0x100>();

/// UI Automation's numbers for the properties `uia` does not name.
pub(crate) const BOUNDING_RECTANGLE: UiaPropertyId = UiaPropertyId(30001);
pub(crate) const PROCESS_ID: UiaPropertyId = UiaPropertyId(30002);
pub(crate) const ACCELERATOR_KEY: UiaPropertyId = UiaPropertyId(30006);
pub(crate) const ACCESS_KEY: UiaPropertyId = UiaPropertyId(30007);
pub(crate) const HELP_TEXT: UiaPropertyId = UiaPropertyId(30013);
pub(crate) const IS_CONTROL_ELEMENT: UiaPropertyId = UiaPropertyId(30016);
pub(crate) const IS_CONTENT_ELEMENT: UiaPropertyId = UiaPropertyId(30017);
pub(crate) const IS_VALUE_PATTERN_AVAILABLE: UiaPropertyId = UiaPropertyId(30043);
pub(crate) const VALUE_VALUE: UiaPropertyId = UiaPropertyId(30045);
pub(crate) const GRID_ROW_COUNT: UiaPropertyId = UiaPropertyId(30062);
pub(crate) const GRID_COLUMN_COUNT: UiaPropertyId = UiaPropertyId(30063);
pub(crate) const GRID_ITEM_ROW: UiaPropertyId = UiaPropertyId(30064);
pub(crate) const GRID_ITEM_COLUMN: UiaPropertyId = UiaPropertyId(30065);
pub(crate) const POSITION_IN_SET: UiaPropertyId = UiaPropertyId(30152);
pub(crate) const FULL_DESCRIPTION: UiaPropertyId = UiaPropertyId(30159);

/// UI Automation's control types the tests name.
pub(crate) const BUTTON: i32 = 50000;
pub(crate) const CHECK_BOX: i32 = 50002;
pub(crate) const COMBO_BOX: i32 = 50003;
pub(crate) const LIST_ITEM: i32 = 50007;
pub(crate) const LIST: i32 = 50008;
pub(crate) const RADIO_BUTTON: i32 = 50013;
pub(crate) const SEPARATOR: i32 = 50038;

/// A platform whose element `e` caches `values`, and every other property
/// a role or state read looks at as absent.
pub(crate) fn element(values: &[(UiaPropertyId, Value)]) -> Scripted {
    element_reading(ReadsBy::Calls, values)
}

/// The same in an outpost that reads as `reads` says.
pub(crate) fn element_reading(reads: ReadsBy, values: &[(UiaPropertyId, Value)]) -> Scripted {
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
pub(crate) fn of_cache(ids: &[PropertyId]) -> Option<Vec<CachedId>> {
    let each = ids.iter().map(|&id| match uia_of(id)? {
        UiaRead::Cached(id, _) => Some(id),
        UiaRead::Rule(_) => None,
    });
    each.collect()
}

/// `set` of element `e` in `script`, each property's reading in order: as a
/// handler reads its sender when the cache answers every one, else as a
/// worker reads an object.
pub(crate) fn readings(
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
pub(crate) fn by_worker(
    script: &mut Scripted,
    set: &[PropertyId],
) -> Result<PropertyReads, CallError> {
    let object = Object::Uia(el("e"));
    read(script, WINDOW, Source::Object(&object, &ReadSet::of(set)))
}

/// The one property `id` of an element caching `values`.
pub(crate) fn one(values: &[(UiaPropertyId, Value)], id: PropertyId) -> Option<PropertyValue> {
    let mut script = element(values);
    let [reading] = readings(&mut script, &[id])
        .try_into()
        .expect("one reading");
    reading.expect("a reading that did not fail")
}

pub(crate) fn text(text: &str) -> Value {
    Value::Text(text.to_owned())
}

pub(crate) fn shown(text: &str) -> PropertyValue {
    PropertyValue::Text(text.to_owned())
}

pub(crate) fn states(states: &[State]) -> PropertyValue {
    let mut set = StateSet::new();
    for &state in states {
        set.insert(state);
    }
    PropertyValue::States(set)
}

pub(crate) fn facts(class: &str, visible: bool) -> WindowNow {
    WindowNow {
        class: Class::of(class),
        visible,
        ..window_now()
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
        world.window(WindowHandle::of::<256>(), None::<WindowNow>);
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
    for read in ROLE {
        assert!(cache.contains(read), "{read} in {cache:?}");
        assert!(
            CacheRule::States.about().also.contains(read),
            "{read} in the states rule's"
        );
    }
}

/// The ids of an object held at child 0.
pub(crate) const WHOLE: HeldIds = HeldIds {
    event: None,
    held_child: 0,
};

/// The ids of the object `o`.
pub(crate) const O: MsaaIds = MsaaIds {
    window: WINDOW,
    object: -4,
    child: 0,
};

/// The object `o`, whose `IAccessible2` is `i`.
pub(crate) fn document() -> Scripted {
    let mut script = scripted();
    script
        .world()
        .object(O, Ok(el("o")))
        .ia2(el("o"), Ok(Some(el("i"))));
    script
}

/// `set` of `o` in `script`, each property's reading in order, with how many
/// calls into the application they took.
pub(crate) fn values(
    script: &mut Scripted,
    set: &[PropertyId],
) -> (Vec<Result<Option<PropertyValue>, AppFailure>>, u64) {
    let object = Object::Msaa(script.object(O).expect("the object"));
    script.take_counts();
    let set = ReadSet::<NodeRef>::of(set);
    let reads = read(script, WINDOW, Source::Object(&object, &set)).expect("a read");
    let calls = script.take_counts().msaa;
    let reads = reads.0.into_iter().map(|read| read.value).collect();
    (reads, u64::from(calls))
}

/// The role of an object whose `IAccessible2` answers `number`, and whose
/// `accRole`, asked only when `msaa`, is a pane.
pub(crate) fn role(number: Call<i32>, msaa: bool) -> (Role, u64) {
    let mut script = document();
    let of = Ia2Call::Role { object: el("i") };
    script
        .world()
        .ia2_answers(of, number)
        .field(el("o"), Field::State, Ok(Value::I4(0)));
    if msaa {
        script
            .world()
            .field(el("o"), Field::Role, Ok(Value::I4(16)));
    }
    let (values, calls) = values(&mut script, &[PropertyId::Role]);
    let [Ok(Some(PropertyValue::Role(role)))] = values.as_slice() else {
        panic!("{values:?}");
    };
    (*role, calls)
}

/// How a call on what has gone fails its property.
pub(crate) fn gone() -> AppFailure {
    let CallError::Gone(GoneBy::Answer(code)) = uia_gone() else {
        panic!("an element gone is told by its code");
    };
    AppFailure::Code(code)
}

/// The runtime id of the element named `name`.
pub(crate) fn key(name: &str) -> ElementKey {
    let id: Vec<i32> = name.bytes().map(i32::from).collect();
    verbatim_protocol::peer::fixtures::element_key(&id)
}

/// The runtime ids of the headers that the two cells name.
pub(crate) fn ids(world: &mut Script) {
    for name in ["f", "size", "text"] {
        world.runtime_id(el(name), Ok(key(name)));
    }
}

/// `property` of an element that caches `values`, in an outpost whose program of
/// `shape` answers `told`, with `calls` scripted, and how many calls into the
/// application were made.
pub(crate) fn by_program(
    values: &[(UiaPropertyId, Value)],
    (shape, told): (Shape, Result<StepRead<ObjectId>, ProgramFailure>),
    calls: impl FnOnce(&mut Script),
    property: PropertyId,
) -> (Option<PropertyValue>, u32) {
    let mut script = element_reading(ReadsBy::Programs, values);
    let mut shapes = Shapes::new();
    shapes.push(shape).expect("a step of no point");
    let answer = told.map(|read| ProgramAnswer {
        text: Ok(false),
        steps: vec![StepAnswer { ran: None, read }],
    });
    script.world().ran((el("e"), Vec::new()), &shapes, &answer);
    calls(script.world());
    let read = by_worker(&mut script, &[property]).expect("a read");
    assert!(script.world().done(), "{script:?}");
    let value = read.0.into_iter().next().expect("one value").value;
    (value.expect("a value"), script.take_counts().uia)
}
