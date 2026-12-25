//! The values read from an MSAA object.

use verbatim_model::objects::{EventIds, HeldIds, MsaaIds};
use verbatim_model::property::{PropertyId, PropertyValue};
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
/// (`IAccessibleHandler.calculateNvdaRole`, `calculateNvdaStates`), and failed
/// states as none, which leaves those the window and `IAccessible2` add
/// (`NVDAObjects/IAccessible/__init__.py` 1081 to 1110).
#[test]
fn a_failed_msaa_state_is_no_state_and_a_failed_role_fails_alone() {
    let mut script = scripted();
    script
        .world()
        .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(44)))
        .field(
            el("o"),
            Field::State,
            Err::<Value, _>(CallError::Failed(AppFailure::TimedOut)),
        )
        .object_ids(el("o"), WHOLE);
    assert_eq!(
        msaa(&mut script, &[PropertyId::Role, PropertyId::States]),
        [
            Ok(Some(PropertyValue::Role(Role::CheckBox))),
            Ok(Some(states(&[])))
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

/// An `accState` that finds the object gone is 0 too, the name read before it
/// kept, as every `COMError` is to NVDA (`NVDAObjects/IAccessible/__init__.py`
/// 1081 to 1086); a cancelled call is none (`comtypesMonkeyPatches.py` 37 to
/// 40), and fails the states.
#[test]
fn an_object_gone_at_its_states_keeps_its_name() {
    use verbatim_windows_calls::failure::{Api, failure};
    let read = |code: u32| {
        let error = failure(Api::Msaa, code.cast_signed());
        let mut script = scripted();
        script
            .world()
            .field(el("o"), Field::Name, Ok::<_, CallError>(text("OK")))
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(43)))
            .field(el("o"), Field::State, Err::<Value, _>(error))
            .object_ids(el("o"), WHOLE);
        msaa(&mut script, &[PropertyId::Name, PropertyId::States])
    };
    // `RPC_E_DISCONNECTED`, `CO_E_OBJNOTCONNECTED`, `RPC_E_SERVER_DIED` and
    // `RPC_E_SERVER_DIED_DNE`.
    for gone in [0x8001_0108, 0x8004_01FD, 0x8001_0007, 0x8001_0012] {
        let kept = [Ok(Some(shown("OK"))), Ok(Some(states(&[])))];
        assert_eq!(read(gone), kept, "{gone:#x}");
    }
    let cancelled = AppFailure::of_code(0x8001_0002_u32.cast_signed());
    assert_eq!(read(0x8001_0002), [Ok(Some(shown("OK"))), Err(cancelled)]);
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
            Ok(Some(shown(""))),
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

/// A text of an MSAA object is as it gives it, empty too; one of only spaces
/// is none, as no text is; and one whose call failed keeps its failure.
#[test]
fn an_msaa_text_is_missing_empty_or_unreadable() {
    let failure = AppFailure::TimedOut;
    let answers = [
        (Ok(text("a")), Ok(Some(shown("a")))),
        (Ok(text("")), Ok(Some(shown("")))),
        (Ok(text(" ")), Ok(None)),
        (Ok(Value::Absent), Ok(None)),
        (Err(CallError::Failed(failure)), Err(failure)),
    ];
    for (field, id) in [
        (Field::Name, PropertyId::Name),
        (Field::Value, PropertyId::Value),
        (Field::Description, PropertyId::Description),
        (Field::Shortcut, PropertyId::KeyboardShortcut),
    ] {
        for (given, read) in answers.clone() {
            let mut script = scripted();
            script.world().field(el("o"), field, given);
            if matches!(field, Field::Name | Field::Value) {
                // The role chooses an edit's name and a tree item's value.
                let role = Ok::<_, CallError>(Value::I4(43));
                script.world().field(el("o"), Field::Role, role);
            }
            assert_eq!(msaa(&mut script, &[id]), [read], "{id:?}");
        }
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
    // A tree view before comctl 6 maps nothing: the child id is its item.
    for (mapped, item) in [(100_i64, 100), (0, 7)] {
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
                Ok::<_, CallError>(mapped),
            )
            .message(
                WindowHandle::of::<256>(),
                IntegerMessage::TreeViewNextItem,
                4,
                item,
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
    }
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
        .window(WindowHandle::of::<256>(), Some(facts("Button", false)))
        .window(
            WindowHandle::of::<256>(),
            Some(WindowFacts {
                control_id: 1001,
                ..facts("Button", false)
            }),
        )
        .ancestor(
            WindowHandle::of::<256>(),
            Ancestor::Parent,
            Some(WindowHandle::of::<512>()),
        )
        .window(WindowHandle::of::<512>(), Some(facts("#32770", true)))
        .ancestor(
            WindowHandle::of::<256>(),
            Ancestor::Root,
            Some(WindowHandle::of::<768>()),
        )
        .window(WindowHandle::of::<768>(), Some(facts("Notepad", true)));
    assert_eq!(
        msaa(
            &mut script,
            &[
                PropertyId::MsaaAddress,
                PropertyId::NativeWindow,
                PropertyId::Process,
                PropertyId::ClassName,
                PropertyId::WindowControlId,
                PropertyId::ParentWindowClass,
                PropertyId::TopLevelWindowClass,
            ]
        ),
        // The common properties first, then MSAA's own.
        [
            Ok(Some(PropertyValue::Window(WINDOW))),
            Ok(Some(PropertyValue::Process(Pid::of::<9000>()))),
            Ok(Some(shown("Button"))),
            Ok(Some(PropertyValue::Integer(1001))),
            Ok(Some(shown("#32770"))),
            Ok(Some(shown("Notepad"))),
            Ok(Some(PropertyValue::MsaaAddress(ids))),
        ]
    );
}

/// Something inside an object has the focus when its `accFocus` names anything
/// but nothing and itself, as NVDA's `accFocus in (None, 0)`
/// (`NVDAObjects/IAccessible/adobeAcrobat.py` 266). A simple child holds
/// nothing, and is not asked.
#[test]
fn something_inside_an_object_has_the_focus_as_the_object_says() {
    let held = |held_child| HeldIds {
        event: None,
        held_child,
    };
    let inside = |answer: Result<Option<ObjectId>, CallError>| {
        let mut script = scripted();
        script
            .world()
            .object_ids(el("o"), held(0))
            .object_focus(el("o"), answer);
        msaa(&mut script, &[PropertyId::FocusInside])
    };
    let flag = |inside| [Ok(Some(PropertyValue::Flag(inside)))];
    assert_eq!(inside(Ok(Some(el("field")))), flag(true));
    assert_eq!(inside(Ok(Some(el("o")))), flag(false));
    assert_eq!(inside(Ok(None)), flag(false));
    let timed_out = AppFailure::TimedOut;
    assert_eq!(inside(Err(CallError::Failed(timed_out))), [Err(timed_out)]);
    let gone = CallError::Gone(GoneBy::Check);
    let mut script = scripted();
    script
        .world()
        .object_ids(el("o"), held(0))
        .object_focus(el("o"), Err::<Option<ObjectId>, _>(gone));
    let object = Object::Msaa(script.world().object_of(el("o")));
    let set = ReadSet::<NodeRef>::of(&[PropertyId::FocusInside]);
    let whole = read(&mut script, WINDOW, Source::Object(&object, &set));
    assert!(matches!(whole, Err(CallError::Gone(_))), "{whole:?}");
    let mut script = scripted();
    script.world().object_ids(el("o"), held(3));
    assert_eq!(msaa(&mut script, &[PropertyId::FocusInside]), flag(false));
}

/// An object's window has the keyboard focus when it is the focus window of the
/// thread that owns it, whichever thread is in front, with no call to the
/// object.
#[test]
fn a_window_is_focused_when_its_own_thread_says_it_is() {
    let thread = facts("Button", false).thread;
    for (focus, focused) in [
        (Some(WINDOW), true),
        (Some(WindowHandle::of::<512>()), false),
        (None, false),
    ] {
        let mut script = scripted();
        script
            .world()
            .window(WINDOW, Some(facts("Button", false)))
            .thread_focus(thread, focus);
        assert_eq!(
            msaa(&mut script, &[PropertyId::WindowFocused]),
            [Ok(Some(PropertyValue::Flag(focused)))]
        );
    }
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
    assert_eq!(
        msaa(&mut script, &[PropertyId::Name]),
        [Ok(Some(shown("")))]
    );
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
    assert_eq!(
        msaa(&mut script, &[PropertyId::Name]),
        [Ok(Some(shown("")))]
    );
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

/// A classic list says by its window's style that several of its items can be
/// selected: a list view unless it is `LVS_SINGLESEL`, any other list by
/// `LBS_EXTENDEDSEL`; a grouping is a list only in a list view.
#[test]
fn a_classic_lists_style_says_whether_several_items_can_be_selected() {
    for (class, role, style, several) in [
        ("SysListView32", 33, 0, true),
        ("SysListView32", 20, 0, true),
        ("SysListView32", 33, 0x4, false),
        ("SysListView32", 33, 0x804, false),
        ("ListBox", 33, 0x800, true),
        ("ListBox", 33, 0x4, false),
        ("ListBox", 20, 0x800, false),
    ] {
        let mut facts = facts(class, false);
        facts.style = crate::platform::Style(style);
        let mut script = scripted();
        script
            .world()
            .field(el("o"), Field::State, Ok::<_, CallError>(Value::I4(0)))
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(role)))
            .window(WindowHandle::of::<256>(), Some(facts));
        let expected: &[State] = if several {
            &[State::MultiSelectable]
        } else {
            &[]
        };
        let read = msaa(&mut script, &[PropertyId::States]);
        assert_eq!(read, [Ok(Some(states(expected)))], "{class} {role} {style}");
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

/// A tree view item's check box is its state image, asked of the control by
/// the item its child id maps to, or by the child id before comctl 6: 1 not
/// checked, 2 checked, 3 partly checked (`TreeViewItem._get_states`,
/// `NVDAObjects/IAccessible/sysTreeView32.py` 66 to 82). A message that fails
/// is no state, never "not checked", and the other states stay.
#[test]
fn a_tree_view_items_check_box_is_its_state_image_and_a_failed_message_is_no_state() {
    const FOCUSED: i32 = 4;
    let failed = || {
        let failure = AppFailure::of_code(0x8000_4005_u32.cast_signed());
        Err(CallError::Failed(failure))
    };
    let read = |mapped: Result<i64, CallError>, state: Option<Result<i64, CallError>>| {
        let ids = HeldIds {
            event: None,
            held_child: 7,
        };
        let window = WindowHandle::of::<256>();
        let mut script = scripted();
        let world = script.world();
        world
            .field(
                el("o"),
                Field::State,
                Ok::<_, CallError>(Value::I4(FOCUSED)),
            )
            .field(el("o"), Field::Role, Ok::<_, CallError>(Value::I4(36)))
            .window(window, Some(facts("SysTreeView32", true)))
            .object_ids(el("o"), ids)
            .message(window, IntegerMessage::TreeViewItemOfChild, 7, 0, mapped);
        if let Some(state) = state {
            let item = mapped.ok().filter(|&item| item != 0).unwrap_or(7);
            world.message(
                window,
                IntegerMessage::TreeViewItemState,
                item.cast_unsigned(),
                0xF000,
                state,
            );
        }
        let read = msaa(&mut script, &[PropertyId::States]);
        assert!(script.world().done(), "{script:?}");
        read
    };
    let said = |more: &[State]| {
        let all: Vec<State> = [&[State::Focused], more].concat();
        vec![Ok(Some(states(&all)))]
    };
    let checked = said(&[State::Checkable, State::Checked]);
    assert_eq!(
        [
            read(Ok(100), Some(Ok(0x1000))),
            read(Ok(100), Some(Ok(0x2000))),
            read(Ok(100), Some(Ok(0x3000))),
            read(Ok(100), Some(Ok(0))),
            read(Ok(0), Some(Ok(0x2000))),
            read(Ok(100), Some(failed())),
            read(failed(), None),
        ],
        [
            said(&[State::Checkable]),
            checked.clone(),
            said(&[State::Checkable, State::Mixed]),
            said(&[]),
            checked,
            said(&[]),
            said(&[]),
        ]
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
    assert_eq!(
        msaa(&mut script, &[PropertyId::Name]),
        [Ok(Some(shown("")))]
    );
    assert!(script.world().done(), "{script:?}");
}
