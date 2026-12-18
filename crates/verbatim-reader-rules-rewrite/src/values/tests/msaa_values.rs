//! The values read from an MSAA object.

use verbatim_model::objects::{EventIds, HeldIds, MsaaIds};
use verbatim_model::property::{PropertyId, PropertyValue, TextSummary};
use verbatim_model::{Pid, Rect, Role, State, WindowHandle};
use verbatim_protocol::peer::{AppFailure, NodeRef, ReadSet};
use verbatim_windows_calls::api::msaa::IntegerMessage;
use verbatim_windows_calls::object::ObjectId;

use super::{WHOLE, WINDOW, facts, shown, states, text};
use crate::platform::{Ancestor, CallError, Field, GoneBy, Value, WindowFacts};
use crate::scripted::{Scripted, el, scripted};
use crate::values::{Object, Source, read};

/// `set` of MSAA object `o` in `script`, each property's reading in order.
pub(super) fn msaa(
    script: &mut Scripted,
    set: &[PropertyId],
) -> Vec<Result<Option<PropertyValue>, AppFailure>> {
    let object = Object::Msaa(script.world().object_of(el("o")));
    let set = ReadSet::<NodeRef>::of(set);
    let reads = read(script, WINDOW, Source::Object(&object, &set)).expect("a read");
    reads.0.into_iter().map(|read| read.value).collect()
}

/// The role and the states are each judged beside the other, from one
/// `accRole` and one `accState` call.
#[test]
fn an_msaa_role_and_states_are_read_by_nvdas_tables() {
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(44)))
        .field(
            el("o"),
            Field::State,
            Ok::<_, CallError>(Value::I4(0x4 | 0x10 | 0x10_0000)),
        )
        .object_ids(el("o"), WHOLE);
    assert_eq!(
        msaa(&mut script, &[PropertyId::Role, PropertyId::States]),
        [
            Ok(Some(PropertyValue::Role(Role::CheckBox))),
            Ok(Some(states(&[
                State::Focused,
                State::Checked,
                State::Focusable
            ])))
        ]
    );
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(0)))
        .field(el("o"), Field::State, Ok::<_, CallError>(Value::Absent));
    assert_eq!(
        msaa(&mut script, &[PropertyId::Role]),
        [Ok(Some(PropertyValue::Role(Role::Unknown)))]
    );
}

#[test]
fn a_half_checked_msaa_progress_bar_is_a_busy_indicator() {
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(48)))
        .field(
            el("o"),
            Field::State,
            Ok::<_, CallError>(Value::I4(0x20 | 0x800)),
        )
        .object_ids(el("o"), WHOLE);
    assert_eq!(
        msaa(&mut script, &[PropertyId::Role, PropertyId::States]),
        [
            Ok(Some(PropertyValue::Role(Role::BusyIndicator))),
            Ok(Some(states(&[State::Busy])))
        ]
    );
}

/// NVDA reads a failed `accRole` or `accState` as 0 beside the other
/// (`IAccessibleHandler.calculateNvdaRole`, `calculateNvdaStates`), so each
/// property fails only by its own read.
#[test]
fn a_failed_msaa_state_read_fails_only_the_states() {
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(44)))
        .field(
            el("o"),
            Field::State,
            Err::<Value, _>(CallError::Failed(AppFailure::TimedOut)),
        );
    assert_eq!(
        msaa(&mut script, &[PropertyId::Role, PropertyId::States]),
        [
            Ok(Some(PropertyValue::Role(Role::CheckBox))),
            Err(AppFailure::TimedOut)
        ]
    );
    let mut script = scripted();
    script
        .world()
        .field(
            el("o"),
            Field::Role,
            Err::<Value, _>(CallError::Failed(AppFailure::TimedOut)),
        )
        .field(el("o"), Field::State, Ok::<_, CallError>(Value::I4(0x10)))
        .object_ids(el("o"), WHOLE);
    assert_eq!(
        msaa(&mut script, &[PropertyId::Role, PropertyId::States]),
        [
            Err(AppFailure::TimedOut),
            Ok(Some(states(&[State::Checked])))
        ]
    );
}

#[test]
fn an_msaa_objects_texts_and_location_are_its_fields() {
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(43)))
        .field(el("o"), Field::Name, Ok::<_, CallError>(text("OK")))
        .field(el("o"), Field::Value, Ok::<_, CallError>(text("")))
        .field(
            el("o"),
            Field::Description,
            Ok::<_, CallError>(Value::Absent),
        )
        .field(el("o"), Field::Shortcut, Ok::<_, CallError>(text("Alt+O")))
        .field(
            el("o"),
            Field::Location,
            Ok::<_, CallError>(Value::I4s(vec![1, 2, 30, 40])),
        );
    assert_eq!(
        msaa(
            &mut script,
            &[
                PropertyId::Name,
                PropertyId::Value,
                PropertyId::Description,
                PropertyId::KeyboardShortcut,
                PropertyId::Rect,
            ]
        ),
        [
            Ok(Some(shown("OK"))),
            Ok(None),
            Ok(None),
            Ok(Some(shown("Alt+O"))),
            Ok(Some(PropertyValue::Rect(Rect {
                left: 1,
                top: 2,
                width: 30,
                height: 40
            })))
        ]
    );
}

/// A text summary of an object that is not a client object is none, read
/// with no call. A property MSAA reads nothing for at all is never asked
/// of it: the set holds only MSAA's ([`crate::values::Source::Object`]).
#[test]
fn an_msaa_text_summary_of_no_edit_has_no_value() {
    let mut script = scripted();
    assert_eq!(msaa(&mut script, &[PropertyId::TextSummary]), [Ok(None)]);
}

/// An edit control's client object's text summary is its caret's line,
/// read by its messages, its states read once for the states and the
/// text both; another class's client has none.
#[test]
fn an_edit_controls_text_summary_is_its_caret_line() {
    let client = HeldIds {
        event: Some(
            MsaaIds {
                window: WINDOW,
                object: -4,
                child: 0,
            }
            .event_ids(),
        ),
        held_child: 0,
    };
    for (class, summary) in [
        (
            "Edit",
            Some(PropertyValue::TextSummary(TextSummary::Line("two".into()))),
        ),
        ("RICHEDIT50W", None),
    ] {
        let mut script = scripted();
        script
            .world()
            .field(el("o"), Field::State, Ok::<_, CallError>(Value::I4(0)))
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(42)))
            .object_ids(el("o"), client)
            .window(WindowHandle::of::<256>(), Some(facts(class, false)));
        if summary.is_some() {
            let edit = crate::scripted::Edit {
                text: "one\r\ntwo",
                lines: &[0, 5],
                selection: (6, 6),
                object: el("o"),
                protected: false,
            };
            script.world().edit(WINDOW, &edit);
        }
        let set = [PropertyId::States, PropertyId::TextSummary];
        assert_eq!(
            msaa(&mut script, &set),
            [Ok(Some(states(&[]))), Ok(summary)],
            "{class}"
        );
    }
}

#[test]
fn a_tree_view_items_child_count_walks_its_children_by_message() {
    let ids = HeldIds {
        event: Some(
            MsaaIds {
                window: WINDOW,
                object: -4,
                child: 7,
            }
            .event_ids(),
        ),
        held_child: 0,
    };
    let mut script = scripted();
    script
        .world()
        .window(
            WindowHandle::of::<256>(),
            Some(facts("SysTreeView32", true)),
        )
        .object_ids(el("o"), ids)
        .message(
            WindowHandle::of::<256>(),
            IntegerMessage::TreeViewItemOfChild,
            7,
            0,
            Ok::<_, CallError>(100_i64),
        )
        .message(
            WindowHandle::of::<256>(),
            IntegerMessage::TreeViewNextItem,
            4,
            100,
            Ok::<_, CallError>(101_i64),
        )
        .message(
            WindowHandle::of::<256>(),
            IntegerMessage::TreeViewNextItem,
            1,
            101,
            Ok::<_, CallError>(102_i64),
        )
        .message(
            WindowHandle::of::<256>(),
            IntegerMessage::TreeViewNextItem,
            1,
            102,
            Ok::<_, CallError>(0_i64),
        );
    assert_eq!(
        msaa(&mut script, &[PropertyId::ChildCount]),
        [Ok(Some(PropertyValue::Count(2)))]
    );
    let mut script = scripted();
    script
        .world()
        .window(
            WindowHandle::of::<256>(),
            Some(facts("SysListView32", true)),
        )
        .object_ids(el("o"), ids);
    assert_eq!(msaa(&mut script, &[PropertyId::ChildCount]), [Ok(None)]);
    // A class that only holds the tree view's name is not one, as NVDA
    // judges the class normalized.
    let mut script = scripted();
    script
        .world()
        .window(
            WindowHandle::of::<256>(),
            Some(facts("SysTreeView32Ex", true)),
        )
        .object_ids(el("o"), ids);
    assert_eq!(msaa(&mut script, &[PropertyId::ChildCount]), [Ok(None)]);
    let mut script = scripted();
    script
        .world()
        .window(WindowHandle::of::<256>(), None::<WindowFacts>);
    let object = Object::Msaa(script.world().object_of(el("o")));
    assert_eq!(
        read(
            &mut script,
            WINDOW,
            Source::Object(&object, &ReadSet::of(&[PropertyId::ChildCount]))
        ),
        Err(CallError::Gone(GoneBy::Check))
    );
}

#[test]
fn focus_within_is_a_focused_state_on_the_object_or_an_ancestor() {
    let whole = HeldIds {
        event: None,
        held_child: 0,
    };
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::State, Ok::<_, CallError>(Value::I4(0)))
        .object_ids(el("o"), whole)
        .object_parent(el("o"), Ok::<_, CallError>(Some(el("p"))))
        .field(el("p"), Field::State, Ok::<_, CallError>(Value::I4(0x4)));
    assert_eq!(
        msaa(&mut script, &[PropertyId::FocusedWithin]),
        [Ok(Some(PropertyValue::Flag(true)))]
    );
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::State, Ok::<_, CallError>(Value::Absent))
        .object_ids(el("o"), whole)
        .object_parent(el("o"), Ok::<Option<ObjectId>, CallError>(None));
    assert_eq!(
        msaa(&mut script, &[PropertyId::FocusedWithin]),
        [Ok(Some(PropertyValue::Flag(false)))]
    );
    // A simple child goes up to its object at child 0, with no call.
    let simple = HeldIds {
        event: None,
        held_child: 3,
    };
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::State, Ok::<_, CallError>(Value::I4(0)))
        .object_ids(el("o"), simple)
        .object_child(el("o"), 0, el("p"))
        .field(el("p"), Field::State, Ok::<_, CallError>(Value::I4(0x4)));
    assert_eq!(
        msaa(&mut script, &[PropertyId::FocusedWithin]),
        [Ok(Some(PropertyValue::Flag(true)))]
    );
}

#[test]
fn an_msaa_objects_address_and_window_facts_need_no_field() {
    let ids = HeldIds {
        event: None,
        held_child: 3,
    };
    let mut script = scripted();
    script
        .world()
        .object_ids(el("o"), ids)
        .window(WindowHandle::of::<256>(), Some(facts("Button", false)))
        .window(WindowHandle::of::<256>(), Some(facts("Button", false)));
    assert_eq!(
        msaa(
            &mut script,
            &[
                PropertyId::MsaaAddress,
                PropertyId::NativeWindow,
                PropertyId::Process,
                PropertyId::ClassName,
            ]
        ),
        // The common properties first, then MSAA's own.
        [
            Ok(Some(PropertyValue::Window(WINDOW))),
            Ok(Some(PropertyValue::Process(Pid::of::<9000>()))),
            Ok(Some(shown("Button"))),
            Ok(Some(PropertyValue::MsaaAddress(ids))),
        ]
    );
}

/// NVDA's edit field in a combo box (`NVDAObjects/IAccessible/__init__.py`
/// 962 to 970): an edit whose parent, or whose parent window's parent, is
/// a combo box with a name has none of its own; under an unnamed combo box,
/// or one named only white space, it keeps its own.
#[test]
fn the_edit_of_a_named_combo_box_has_no_name() {
    let edit = |script: &mut Scripted| {
        script
            .world()
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(42)))
            .object_ids(el("o"), WHOLE)
            .object_address(el("o"), None::<MsaaIds>);
    };
    let combo = |script: &mut Scripted, name: &str| {
        script
            .world()
            .field(el("c"), Field::Role, Ok::<_, CallError>(Value::I4(46)))
            .field(el("c"), Field::Name, Ok::<_, CallError>(text(name)));
    };
    // Directly under the combo box.
    let mut script = scripted();
    edit(&mut script);
    script
        .world()
        .object_parent(el("o"), Ok::<_, CallError>(Some(el("c"))))
        .object_window(el("c"), Ok::<_, CallError>(WINDOW));
    combo(&mut script, "File name:");
    assert_eq!(msaa(&mut script, &[PropertyId::Name]), [Ok(None)]);
    // Through its window's object.
    let mut script = scripted();
    edit(&mut script);
    let window_object = MsaaIds {
        window: WINDOW,
        object: 0,
        child: 0,
    };
    script
        .world()
        .object_parent(el("o"), Ok::<_, CallError>(Some(el("w"))))
        .object_window(el("w"), Ok::<_, CallError>(WINDOW))
        .field(el("w"), Field::Role, Ok::<_, CallError>(Value::I4(9)))
        .object_ids(el("w"), WHOLE)
        .object_address(el("w"), Some(window_object))
        .field(el("w"), Field::Role, Ok::<_, CallError>(Value::I4(9)))
        .ancestor(
            WindowHandle::of::<256>(),
            Ancestor::Parent,
            Some(WindowHandle::of::<300>()),
        )
        .desktop(Some(WindowHandle::of::<1>()))
        .object(
            MsaaIds {
                window: WindowHandle::of::<300>(),
                object: -4,
                child: 0,
            },
            Ok::<_, CallError>(el("c")),
        );
    combo(&mut script, "File name:");
    assert_eq!(msaa(&mut script, &[PropertyId::Name]), [Ok(None)]);
    // Under a combo box named only white space, its own name.
    let mut script = scripted();
    edit(&mut script);
    script
        .world()
        .object_parent(el("o"), Ok::<_, CallError>(Some(el("c"))))
        .object_window(el("c"), Ok::<_, CallError>(WINDOW));
    combo(&mut script, " ");
    script
        .world()
        .field(el("o"), Field::Name, Ok::<_, CallError>(text("Search")));
    assert_eq!(
        msaa(&mut script, &[PropertyId::Name]),
        [Ok(Some(shown("Search")))]
    );
    // A name of white space alone is none.
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(43)))
        .field(el("o"), Field::Name, Ok::<_, CallError>(text(" \t")));
    assert_eq!(msaa(&mut script, &[PropertyId::Name]), [Ok(None)]);
}

/// NVDA's "multi line" on a standard edit (`NVDAObjects/window/edit.py`
/// 1030 to 1034): the client object at child 0 of each edit class, by
/// `ES_MULTILINE`; another object of the window, another class, or a
/// single-line style gets none.
#[test]
fn a_multi_line_edit_window_gives_its_client_the_multi_line_state() {
    let client = HeldIds {
        event: Some(
            MsaaIds {
                window: WINDOW,
                object: -4,
                child: 0,
            }
            .event_ids(),
        ),
        held_child: 0,
    };
    let styled = |class: &str, style: u32| {
        let mut facts = facts(class, false);
        facts.style = crate::platform::Style(style);
        Some(facts)
    };
    for (class, style, ids, multiline) in [
        ("Edit", 0x4, client, true),
        ("RichEdit", 0x4, client, true),
        ("RichEdit20W", 0x4, client, true),
        ("REComboBox20W", 0x4, client, true),
        ("RICHEDIT50W", 0x4, client, true),
        ("WindowsForms10.EDIT.app.0.1", 0x4, client, true),
        ("Edit", 0, client, false),
        ("Button", 0x4, client, false),
        ("Edit", 0x4, WHOLE, false),
    ] {
        let mut script = scripted();
        script
            .world()
            .field(el("o"), Field::State, Ok::<_, CallError>(Value::I4(0)))
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(42)))
            .object_ids(el("o"), ids);
        if ids == client {
            script
                .world()
                .window(WindowHandle::of::<256>(), styled(class, style));
        }
        let expected = if multiline {
            states(&[State::Multiline])
        } else {
            states(&[])
        };
        assert_eq!(
            msaa(&mut script, &[PropertyId::States]),
            [Ok(Some(expected))],
            "{class} {style}"
        );
    }
}

/// NVDA's `TreeViewItem` (`NVDAObjects/IAccessible/sysTreeView32.py` 47,
/// 48, 84 and 85), chosen for an outline item or menu item in a
/// `SysTreeView32` window: a tree item with no value. An outline item
/// elsewhere, NVDA's `OutlineItem` (`NVDAObjects/IAccessible/__init__.py`
/// 2437 to 2443), drops a value that is a whole number and keeps another.
#[test]
fn a_tree_views_item_has_no_value_and_an_outline_items_number_is_dropped() {
    let read = |class: &str, role: i32, value: &str| {
        let mut script = scripted();
        script
            .world()
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(role)))
            .window(WindowHandle::of::<256>(), Some(facts(class, false)));
        let tree = class == "SysTreeView32" && matches!(role, 36 | 12);
        if tree {
            script
                .world()
                .window(WindowHandle::of::<256>(), Some(facts(class, false)));
        } else {
            script
                .world()
                .field(el("o"), Field::State, Ok::<_, CallError>(Value::I4(0)))
                .window(WindowHandle::of::<256>(), Some(facts(class, false)))
                .field(el("o"), Field::Value, Ok::<_, CallError>(text(value)));
        }
        msaa(&mut script, &[PropertyId::Role, PropertyId::Value])
    };
    let role = |role| Ok(Some(PropertyValue::Role(role)));
    assert_eq!(
        read("SysTreeView32", 36, "2"),
        [role(Role::TreeItem), Ok(None)]
    );
    assert_eq!(
        read("SysTreeView32", 12, "Fruit"),
        [role(Role::TreeItem), Ok(None)]
    );
    assert_eq!(read("Other", 36, " 2 "), [role(Role::TreeItem), Ok(None)]);
    assert_eq!(
        read("Other", 36, "two"),
        [role(Role::TreeItem), Ok(Some(shown("two")))]
    );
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
                object: -4,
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
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(34)))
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
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(36)))
            .window(
                WindowHandle::of::<256>(),
                Some(facts("SysTreeView32", true)),
            )
            .window(
                WindowHandle::of::<256>(),
                Some(facts("SysTreeView32", true)),
            )
            .object_ids(el("o"), at(7))
            .field(el("o"), Field::Value, Ok::<_, CallError>(text("2")))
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
    for (class, role) in [("SysListView32", 3), ("ListBox", 34)] {
        let mut script = scripted();
        script
            .world()
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(role)))
            .window(WindowHandle::of::<256>(), Some(facts(class, true)));
        assert_eq!(msaa(&mut script, &PLACE), [Ok(None), Ok(None), Ok(None)]);
        assert!(script.world().done(), "{script:?}");
    }
}

/// A generic client's child count is read only of a client object whose
/// MSAA role is client, its address and role read first, as NVDA reads
/// `childCount` to class it (`ContentGenericClient`,
/// `NVDAObjects/IAccessible/__init__.py` 760 to 777); a negative count is
/// none, as NVDA's `max(accChildCount, 0)` (1191).
#[test]
fn a_generic_clients_child_count_is_read_only_of_a_client() {
    let at = |object: i32| HeldIds {
        event: Some(
            MsaaIds {
                window: WINDOW,
                object,
                child: 0,
            }
            .event_ids(),
        ),
        held_child: 0,
    };
    let count = |ids: Option<HeldIds>, role: i32, count: Option<i32>| {
        let mut script = scripted();
        script
            .world()
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(role)));
        if let Some(ids) = ids {
            script.world().object_ids(el("o"), ids);
        }
        if let Some(count) = count {
            script
                .world()
                .object_child_count(el("o"), Ok::<_, CallError>(count));
        }
        let read = msaa(&mut script, &[PropertyId::ClientChildCount]);
        assert!(
            script.world().done(),
            "every scripted call made: {script:?}"
        );
        read
    };
    // ROLE_SYSTEM_CLIENT, and ROLE_SYSTEM_DIALOG, whose ids are not read.
    let client = Some(at(-4));
    assert_eq!(
        count(client, 10, Some(0)),
        [Ok(Some(PropertyValue::Count(0)))]
    );
    assert_eq!(
        count(client, 10, Some(3)),
        [Ok(Some(PropertyValue::Count(3)))]
    );
    assert_eq!(
        count(client, 10, Some(-1)),
        [Ok(Some(PropertyValue::Count(0)))]
    );
    assert_eq!(count(None, 18, None), [Ok(None)]);
    // The window's own object is no client.
    assert_eq!(count(Some(at(0)), 10, None), [Ok(None)]);
}

/// An object whose identity names window 0 keeps its object and child ids,
/// as NVDA's does (`NVDAObjects/IAccessible/__init__.py` 802 to 807), so it
/// is read as any other at those ids: a client has its children counted,
/// and a list view's item its place by the child id its identity names.
#[test]
fn an_object_at_window_0_is_read_by_its_object_and_child_ids() {
    let at = |child| HeldIds {
        event: Some(EventIds {
            window: None,
            object: -4,
            child,
        }),
        held_child: 0,
    };
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(10)))
        .object_ids(el("o"), at(0))
        .object_child_count(el("o"), Ok::<_, CallError>(3));
    assert_eq!(
        msaa(&mut script, &[PropertyId::ClientChildCount]),
        [Ok(Some(PropertyValue::Count(3)))]
    );
    assert!(script.world().done(), "{script:?}");
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(34)))
        .window(WINDOW, Some(facts("SysListView32", true)))
        .object_ids(el("o"), at(3))
        .message(
            WINDOW,
            IntegerMessage::ListViewItemCount,
            0,
            0,
            Ok::<_, CallError>(5_i64),
        );
    assert_eq!(
        msaa(&mut script, &[PropertyId::PositionInSet]),
        [Ok(Some(PropertyValue::Count(3)))]
    );
    assert!(script.world().done(), "{script:?}");
}

/// A window's own object is told by its object and child ids and its role
/// (`NVDAObjects/IAccessible/__init__.py` 752 to 754), whatever window its
/// identity names: the object above it is its parent window's client, and
/// its `accParent` is not asked.
#[test]
fn a_window_object_at_window_0_is_left_by_its_parent_window() {
    let at_window = EventIds {
        window: None,
        object: 0,
        child: 0,
    };
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(42)))
        .object_ids(el("o"), WHOLE)
        .object_address(el("o"), None::<MsaaIds>)
        .object_parent(el("o"), Ok::<_, CallError>(Some(el("w"))))
        .object_window(el("w"), Ok::<_, CallError>(WINDOW))
        .field(el("w"), Field::Role, Ok::<_, CallError>(Value::I4(9)))
        .object_ids(el("w"), WHOLE)
        .object_address(el("w"), Some(at_window))
        .field(el("w"), Field::Role, Ok::<_, CallError>(Value::I4(9)))
        .ancestor(WINDOW, Ancestor::Parent, Some(WindowHandle::of::<300>()))
        .desktop(Some(WindowHandle::of::<1>()))
        .object(
            MsaaIds {
                window: WindowHandle::of::<300>(),
                object: -4,
                child: 0,
            },
            Ok::<_, CallError>(el("c")),
        )
        .field(el("c"), Field::Role, Ok::<_, CallError>(Value::I4(46)))
        .field(el("c"), Field::Name, Ok::<_, CallError>(text("File name:")));
    assert_eq!(msaa(&mut script, &[PropertyId::Name]), [Ok(None)]);
    assert!(script.world().done(), "{script:?}");
}
