//! Tests of the fact's reads.

use crate::platform::{Call, CallError, Field, TextField, Value};
use crate::scripted::{el, scripted};
use crate::values::tests::msaa_values::msaa;
use crate::values::tests::{WINDOW, document, facts, text, values};
use verbatim_model::WindowHandle;
use verbatim_model::objects::{HeldIds, MsaaIds, objid};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::AppFailure;
use verbatim_windows_calls::api::msaa::numbers::role;
use verbatim_windows_calls::api::msaa::{Ia2Call, IntegerMessage};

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

const PLACE: [PropertyId; 3] = [
    PropertyId::PositionInSet,
    PropertyId::SetSize,
    PropertyId::Level,
];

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

/// An MSAA item's place, by the class NVDA's `_staticMap` gives it
/// (`NVDAObjects/IAccessible/__init__.py` 2862 to 2886): a list view's item
/// is its child id of the list's `LVM_GETITEMCOUNT`
/// (`NVDAObjects/IAccessible/sysListView32.py` 463 to 466); a tree view's
/// item has its `accValue` as its level and its siblings counted by
/// `TVM_GETNEXTITEM` (`NVDAObjects/IAccessible/sysTreeView32.py` 189 to
/// 214), its item mapped from the child id or, before comctl 6, the child
/// id itself; anything else, a list view's scroll bar included, has none.
#[test]
fn a_list_views_and_a_tree_views_item_have_their_place_and_nothing_else_does() {
    const PLACE: [PropertyId; 3] = [
        PropertyId::PositionInSet,
        PropertyId::SetSize,
        PropertyId::Level,
    ];
    let at = |child| HeldIds {
        event: Some(
            MsaaIds {
                window: WINDOW,
                object: objid::CLIENT,
                child,
            }
            .event_ids(),
        ),
        held_child: child,
    };
    let count = |n: u32| Ok(Some(PropertyValue::Count(n)));
    // The desktop's third icon of five.
    let mut script = scripted();
    script
        .world()
        .field(
            el("o"),
            Field::Role,
            Ok::<_, CallError>(Value::I4(role::LISTITEM)),
        )
        .window(
            WindowHandle::of::<256>(),
            Some(facts("SysListView32", true)),
        )
        .object_ids(el("o"), at(3))
        .message(
            WindowHandle::of::<256>(),
            IntegerMessage::ListViewItemCount,
            0,
            0,
            Ok::<_, CallError>(5_i64),
        );
    assert_eq!(msaa(&mut script, &PLACE), [count(3), count(5), Ok(None)]);
    assert!(script.world().done(), "{script:?}");
    // The second of three items at level 2, its item mapped.
    let tree = |mapped: i64| {
        let item = if mapped == 0 { 7 } else { mapped };
        let mut script = scripted();
        script
            .world()
            .field(
                el("o"),
                Field::Role,
                Ok::<_, CallError>(Value::I4(role::OUTLINEITEM)),
            )
            .window(
                WindowHandle::of::<256>(),
                Some(facts("SysTreeView32", true)),
            )
            .window(
                WindowHandle::of::<256>(),
                Some(facts("SysTreeView32", true)),
            )
            .object_ids(el("o"), at(7))
            .field(
                el("o"),
                Field::Text(TextField::Value),
                Ok::<_, CallError>(text("2")),
            )
            .object_ids(el("o"), at(7))
            .message(
                WindowHandle::of::<256>(),
                IntegerMessage::TreeViewItemOfChild,
                7,
                0,
                Ok::<_, CallError>(mapped),
            )
            .message(
                WindowHandle::of::<256>(),
                IntegerMessage::TreeViewNextItem,
                2,
                item,
                Ok::<_, CallError>(90_i64),
            )
            .message(
                WindowHandle::of::<256>(),
                IntegerMessage::TreeViewNextItem,
                2,
                90,
                Ok::<_, CallError>(0_i64),
            )
            .message(
                WindowHandle::of::<256>(),
                IntegerMessage::TreeViewNextItem,
                1,
                item,
                Ok::<_, CallError>(110_i64),
            )
            .message(
                WindowHandle::of::<256>(),
                IntegerMessage::TreeViewNextItem,
                1,
                110,
                Ok::<_, CallError>(0_i64),
            );
        let place = msaa(&mut script, &PLACE);
        assert!(script.world().done(), "{script:?}");
        place
    };
    assert_eq!(tree(100), [count(2), count(3), count(2)]);
    // A tree view before comctl 6 maps nothing: the child id is its item.
    assert_eq!(tree(0), [count(2), count(3), count(2)]);
    // A list view's scroll bar, and a plain list box's item, have none.
    for (class, role) in [("SysListView32", 3), ("ListBox", role::LISTITEM)] {
        let mut script = scripted();
        script
            .world()
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(role)))
            .window(WindowHandle::of::<256>(), Some(facts(class, true)));
        assert_eq!(msaa(&mut script, &PLACE), [Ok(None), Ok(None), Ok(None)]);
        assert!(script.world().done(), "{script:?}");
    }
}
