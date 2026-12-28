//! The values read from an object that has `IAccessible2`.

use std::collections::BTreeMap;

use verbatim_model::objects::MsaaIds;
use verbatim_model::property::{Attribute, Attributes, PropertyId, PropertyValue};
use verbatim_model::{Role, State};
use verbatim_protocol::peer::{AppFailure, NodeRef, ReadSet};
use verbatim_windows_calls::api::msaa::Ia2Call;

use super::msaa_values::msaa;
use super::{WINDOW, facts, states};
use crate::platform::{Call, CallError, Field, Value};
use crate::scripted::{Scripted, el, scripted};
use crate::values::{Object, Source, read};

/// The ids of the object `o`.
const O: MsaaIds = MsaaIds {
    window: WINDOW,
    object: -4,
    child: 0,
};

/// The object `o`, whose `IAccessible2` is `i`.
fn document() -> Scripted {
    let mut script = scripted();
    script
        .world()
        .object(O, Ok(el("o")))
        .ia2(el("o"), Ok(Some(el("i"))));
    script
}

/// `set` of `o` in `script`, each property's reading in order, with how many
/// calls into the application they took.
fn values(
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
fn role(number: Call<i32>, msaa: bool) -> (Role, u64) {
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

/// The role is `IAccessible2`'s, an MSAA number or its own, and `accRole` only
/// when that is 0 or fails; beside it `accState` alone is read.
#[test]
fn the_role_is_ia2s_and_msaas_when_it_gives_none() {
    for (number, given) in [
        (42, Role::EditableText),
        (0x401, Role::Canvas),
        (0x414, Role::Heading),
        (0x41e, Role::Paragraph),
        (0x424, Role::Section),
        (0x42c, Role::Unknown),
        (0x42d, Role::Landmark),
        (0x434, Role::Comment),
        (0x435, Role::Unknown),
    ] {
        assert_eq!(role(Ok(number), false), (given, 2), "{number:#x}");
    }
    assert_eq!(role(Ok(0), true), (Role::Pane, 3));
    assert_eq!(
        role(Err(CallError::Failed(AppFailure::TimedOut)), true),
        (Role::Pane, 3)
    );
}

/// The states `bits` add to `accState`'s `state`, of an object of role `role`.
fn added(role: i32, state: i32, bits: Call<i32>) -> PropertyValue {
    let mut script = document();
    if role == 33 {
        // A list's window says by its style whether it takes several items.
        let window = facts("Chrome_RenderWidgetHostHWND", true);
        script.world().window(WINDOW, Some(window));
    }
    script
        .world()
        .field(el("o"), Field::State, Ok(Value::I4(state)))
        .ia2_answers(Ia2Call::Role { object: el("i") }, Ok(role))
        .ia2_answers(Ia2Call::States { object: el("i") }, bits);
    let (values, calls) = values(&mut script, &[PropertyId::States]);
    assert_eq!(calls, 3, "the role, MSAA's states and its own");
    values
        .into_iter()
        .next()
        .and_then(Result::ok)
        .flatten()
        .expect("states")
}

/// `IAccessible2`'s states join MSAA's by NVDA's table and three rules
/// (`NVDAObjects/IAccessible/__init__.py` 1103 to 1140); states that cannot be
/// asked are a defunct object's.
#[test]
fn ia2s_states_join_msaas() {
    const TEXT: i32 = 42;
    const LIST: i32 = 33;
    const EDITABLE: i32 = 0x8;
    assert_eq!(
        added(TEXT, 0x4, Ok(0x200 | 0x800 | 0x40 | 0x4_0000 | EDITABLE)),
        states(&[
            State::Focused,
            State::Multiline,
            State::Required,
            State::InvalidEntry,
            State::Checkable,
            State::Editable,
        ])
    );
    assert_eq!(
        added(TEXT, 0, Ok(0x100 | 0x20 | 0x8_0000 | 0x4)),
        states(&[
            State::Modal,
            State::Iconified,
            State::Pinned,
            State::Defunct
        ])
    );
    // What is read-only is not editable, but for a list.
    assert_eq!(added(TEXT, 0x40, Ok(EDITABLE)), states(&[State::ReadOnly]));
    let both = states(&[State::ReadOnly, State::Editable]);
    assert_eq!(added(LIST, 0x40, Ok(EDITABLE)), both);
    // What completes itself opens no menu, and half checked is not checked.
    assert_eq!(
        added(TEXT, 0x4000_0000 | 0x10 | 0x20, Ok(0x8000)),
        states(&[State::Autocomplete, State::Mixed])
    );
    let failed = Err(CallError::Failed(AppFailure::TimedOut));
    let defunct = states(&[State::Focused, State::Defunct]);
    assert_eq!(added(TEXT, 0x4, failed), defunct);
}

const PLACE: [PropertyId; 3] = [
    PropertyId::PositionInSet,
    PropertyId::SetSize,
    PropertyId::Level,
];

/// The index, total and level of an object of role `role` whose group position
/// is `group`, and its attributes, asked only when they are given, with the calls they took.
fn place(
    role: i32,
    group: Call<Option<(i32, i32, i32)>>,
    attributes: Option<&str>,
) -> (Vec<Result<Option<u32>, AppFailure>>, u64) {
    let mut script = document();
    script
        .world()
        .window(WINDOW, Some(facts("Chrome_RenderWidgetHostHWND", true)))
        .ia2_answers(Ia2Call::Role { object: el("i") }, Ok(role))
        .ia2_answers(Ia2Call::GroupPosition { object: el("i") }, group);
    if let Some(attributes) = attributes {
        let of = Ia2Call::Attributes { object: el("i") };
        script.world().ia2_answers(of, Ok(attributes.to_owned()));
    }
    let (values, calls) = values(&mut script, &PLACE);
    let count = |value: Option<PropertyValue>| {
        value.map(|value| {
            let PropertyValue::Count(count) = value else {
                panic!("{value:?}");
            };
            count
        })
    };
    let values = values.into_iter().map(|value| value.map(count));
    (values.collect(), calls)
}

/// The place is `groupPosition`'s, once for its three parts, a 0 none; the
/// level is the attribute when it gives none, and a cell has no index and no
/// total (1782 to 1802).
#[test]
fn the_place_is_the_group_position() {
    const ITEM: i32 = 34;
    const CELL: i32 = 29;
    let given = |index, total, level| vec![Ok(index), Ok(total), Ok(level)];
    let all = place(ITEM, Ok(Some((2, 5, 3))), None);
    assert_eq!(all, (given(Some(3), Some(5), Some(2)), 2));
    let level = place(ITEM, Ok(Some((0, 5, 3))), Some("level:4;"));
    assert_eq!(level, (given(Some(3), Some(5), Some(4)), 3));
    assert_eq!(place(ITEM, Ok(None), Some("")).0, given(None, None, None));
    let cell = place(CELL, Ok(Some((2, 5, 3))), None);
    assert_eq!(cell.0, given(None, None, Some(2)));
    let failure = AppFailure::TimedOut;
    let failed = place(ITEM, Err(CallError::Failed(failure)), None);
    assert_eq!(failed.0, [Err(failure); 3]);
}

/// The attributes, one call, and the unique id, none, since the object holds
/// it from when it was made; an attribute call that failed is told from an
/// object with none.
#[test]
fn the_attributes_and_the_unique_id_are_read() {
    const OWN: [PropertyId; 2] = [PropertyId::Ia2Attributes, PropertyId::Ia2UniqueId];
    let read = |attributes: Call<String>| {
        let mut script = document();
        script
            .world()
            .ia2_answers(Ia2Call::Attributes { object: el("i") }, attributes)
            .ia2_answers(Ia2Call::UniqueId { object: el("i") }, Ok(-77));
        values(&mut script, &OWN)
    };
    let id = || Ok(Some(PropertyValue::Integer(-77)));
    let of = |given: &[(&str, &str)]| {
        let given = given.iter().map(|(name, text)| {
            let text = Attribute::Text((*text).to_owned());
            ((*name).to_owned(), text)
        });
        let attributes = Attributes(given.collect::<BTreeMap<_, _>>());
        Ok(Some(PropertyValue::Attributes(attributes)))
    };
    let tagged = read(Ok("tag:h2;level:2;".to_owned()));
    assert_eq!(
        tagged,
        (vec![of(&[("tag", "h2"), ("level", "2")]), id()], 1)
    );
    assert_eq!(read(Ok(String::new())), (vec![of(&[]), id()], 1));
    let failure = AppFailure::TimedOut;
    let failed = read(Err(CallError::Failed(failure)));
    assert_eq!(failed, (vec![Err(failure), id()], 1));
}

/// An object without `IAccessible2` is asked nothing for its own properties,
/// and answers none of them.
#[test]
fn a_plain_object_is_not_read_for_ia2s_own() {
    let mut script = scripted();
    let own = [PropertyId::Ia2Attributes, PropertyId::Ia2UniqueId];
    assert_eq!(msaa(&mut script, &own), []);
    assert_eq!(script.take_counts().msaa, 0);
}
