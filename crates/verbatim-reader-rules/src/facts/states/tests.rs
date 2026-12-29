//! Tests of the fact's reads.

use crate::platform::{Call, CallError, Field, TextField, Value};
use crate::scripted::{Script, el, scripted};
use crate::values::roles::{states_of_ia2, states_of_msaa};
use crate::values::tests::msaa_values::msaa;
use crate::values::tests::{
    BUTTON, CHECK_BOX, LIST_ITEM, RADIO_BUTTON, WHOLE, WINDOW, by_program, by_worker, document,
    element, facts, one, readings, shown, states, text, values,
};
use crate::values::{ControlReads, Told, uia};
use verbatim_model::objects::{HeldIds, MsaaIds, objid};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State, WindowHandle};
use verbatim_protocol::peer::{AppFailure, NodeRef, ReadSet};
use verbatim_windows_calls::api::msaa::numbers::{role, state};
use verbatim_windows_calls::api::msaa::{Ia2Call, IntegerMessage};
use verbatim_windows_calls::api::program::{ProgramFailure, Shape, StepRead};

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
    const EDITABLE: i32 = 0x8;
    assert_eq!(
        added(
            role::TEXT,
            state::FOCUSED,
            Ok(0x200 | 0x800 | 0x40 | 0x4_0000 | EDITABLE)
        ),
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
        added(role::TEXT, 0, Ok(0x100 | 0x20 | 0x8_0000 | 0x4)),
        states(&[
            State::Modal,
            State::Iconified,
            State::Pinned,
            State::Defunct
        ])
    );
    // What is read-only is not editable, but for a list.
    assert_eq!(
        added(role::TEXT, state::READONLY, Ok(EDITABLE)),
        states(&[State::ReadOnly])
    );
    let both = states(&[State::ReadOnly, State::Editable]);
    assert_eq!(added(role::LIST, state::READONLY, Ok(EDITABLE)), both);
    // What completes itself opens no menu, and half checked is not checked.
    assert_eq!(
        added(
            role::TEXT,
            state::HASPOPUP | state::CHECKED | state::MIXED,
            Ok(0x8000)
        ),
        states(&[State::Autocomplete, State::Mixed])
    );
    let failed = Err(CallError::Failed(AppFailure::TimedOut));
    let defunct = states(&[State::Focused, State::Defunct]);
    assert_eq!(added(role::TEXT, state::FOCUSED, failed), defunct);
}

/// Every state is read by an API or worked out by Core: MSAA's and
/// `IAccessible2`'s of every bit, and UI Automation's of an element with what the
/// others have no bit for. One that nothing reads would never be said.
#[test]
fn every_state_is_read_or_worked_out() {
    // Core's, of a switch's checked state.
    const WORKED_OUT: [State; 1] = [State::On];
    let element = [
        (uia::CONTROL_TYPE, Value::I4(BUTTON)),
        (
            uia::TOGGLE_STATE,
            Value::I4(uia::toggle_state::INDETERMINATE),
        ),
        (
            uia::ANNOTATION_TYPES,
            Value::I4s(vec![uia::annotation::COMMENT]),
        ),
        (uia::IS_GRABBED, Value::Bool(true)),
    ];
    let Some(PropertyValue::States(of_uia)) = one(&element, PropertyId::States) else {
        panic!("an element has states");
    };
    let read = [states_of_msaa(-1), states_of_ia2(-1), of_uia];
    for state in State::ALL {
        let is_read = read.iter().any(|states| states.contains(state));
        assert_ne!(is_read, WORKED_OUT.contains(&state), "{state:?}");
    }
}

#[test]
fn a_half_checked_msaa_progress_bar_is_a_busy_indicator() {
    let mut script = scripted();
    script
        .world()
        .field(
            el("o"),
            Field::Role,
            Ok::<_, CallError>(Value::I4(role::PROGRESSBAR)),
        )
        .field(
            el("o"),
            Field::State,
            Ok::<_, CallError>(Value::I4(state::MIXED | state::BUSY)),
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
        .field(
            el("o"),
            Field::Role,
            Ok::<_, CallError>(Value::I4(role::CHECKBUTTON)),
        )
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
        .field(
            el("o"),
            Field::State,
            Ok::<_, CallError>(Value::I4(state::CHECKED)),
        )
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
            .field(
                el("o"),
                Field::Text(TextField::Name),
                Ok::<_, CallError>(text("OK")),
            )
            .field(
                el("o"),
                Field::Role,
                Ok::<_, CallError>(Value::I4(role::PUSHBUTTON)),
            )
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
                object: objid::CLIENT,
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
            .field(
                el("o"),
                Field::Role,
                Ok::<_, CallError>(Value::I4(role::TEXT)),
            )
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
        ("SysListView32", role::LIST, 0, true),
        ("SysListView32", role::GROUPING, 0, true),
        ("SysListView32", role::LIST, 0x4, false),
        ("SysListView32", role::LIST, 0x804, false),
        ("ListBox", role::LIST, 0x800, true),
        ("ListBox", role::LIST, 0x4, false),
        ("ListBox", role::GROUPING, 0x800, false),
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

/// A tree view item's check box is its state image, asked of the control by
/// the item its child id maps to, or by the child id before comctl 6: 1 not
/// checked, 2 checked, 3 partly checked (`TreeViewItem._get_states`,
/// `NVDAObjects/IAccessible/sysTreeView32.py` 66 to 82). A message that fails
/// is no state, never "not checked", and the other states stay.
#[test]
fn a_tree_view_items_check_box_is_its_state_image_and_a_failed_message_is_no_state() {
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
                Ok::<_, CallError>(Value::I4(state::FOCUSED)),
            )
            .field(
                el("o"),
                Field::Role,
                Ok::<_, CallError>(Value::I4(role::OUTLINEITEM)),
            )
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

/// Read by a step that joins no program, a text's document is asked by a program
/// of its own, in one request, and by calls when that fails.
#[test]
fn a_texts_document_is_asked_by_one_program() {
    let read = |told, calls: fn(&mut Script)| {
        let values = [(uia::HAS_TEXT, Value::Bool(true))];
        by_program(&values, (Shape::ReadOnly, told), calls, PropertyId::States)
    };
    let told = |told| Ok(StepRead::ReadOnly(Ok(told)));
    let only = || Some(states(&[State::ReadOnly]));
    assert_eq!(read(told(Some(Ok(true))), |_| ()), (only(), 1));
    assert_eq!(read(told(Some(Ok(false))), |_| ()), (Some(states(&[])), 1));
    let failed = Err(ProgramFailure::Execute(-7));
    let calls = |script: &mut Script| {
        let document = Ok::<_, CallError>(Some(el("document")));
        let only = Ok::<_, CallError>(Value::Bool(true));
        script.document(el("e"), document).attribute(
            el("document"),
            uia::attribute::IS_READ_ONLY,
            only,
        );
    };
    assert_eq!(read(failed, calls), (only(), 4));
}

#[test]
fn a_check_boxs_toggle_state_is_checked_or_mixed_and_not_checkable_again() {
    let check_box = |toggle| {
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(CHECK_BOX)),
                (uia::TOGGLE_STATE, Value::I4(toggle)),
            ],
            PropertyId::States,
        )
    };
    assert_eq!(check_box(0), Some(states(&[])));
    assert_eq!(check_box(1), Some(states(&[State::Checked])));
    assert_eq!(check_box(2), Some(states(&[State::Mixed])));
}

#[test]
fn a_toggle_buttons_state_is_pressed_and_another_controls_checkable() {
    assert_eq!(
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(BUTTON)),
                (uia::TOGGLE_STATE, Value::I4(uia::toggle_state::ON))
            ],
            PropertyId::States
        ),
        Some(states(&[State::Pressed]))
    );
    assert_eq!(
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(LIST_ITEM)),
                (uia::TOGGLE_STATE, Value::I4(uia::toggle_state::ON))
            ],
            PropertyId::States
        ),
        Some(states(&[State::Checkable, State::Checked]))
    );
}

#[test]
fn a_selection_item_is_selectable_and_a_radio_button_checkable() {
    let item = |control_type, selected| {
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(control_type)),
                (uia::IS_SELECTION_ITEM_PATTERN_AVAILABLE, Value::Bool(true)),
                (uia::IS_SELECTED, Value::Bool(selected)),
            ],
            PropertyId::States,
        )
    };
    assert_eq!(
        item(LIST_ITEM, true),
        Some(states(&[State::Selectable, State::Selected]))
    );
    assert_eq!(item(LIST_ITEM, false), Some(states(&[State::Selectable])));
    assert_eq!(
        item(RADIO_BUTTON, true),
        Some(states(&[State::Checkable, State::Checked]))
    );
    assert_eq!(item(RADIO_BUTTON, false), Some(states(&[State::Checkable])));
}

/// Each state read ahead of its feature is given by its own property, and not
/// by one absent, empty or of another annotation.
#[test]
fn more_than_one_selectable_item_a_comment_and_a_drag_are_states() {
    let read = |property, value| one(&[(property, value)], PropertyId::States);
    for (property, value, state) in [
        (
            uia::CAN_SELECT_MULTIPLE,
            Value::Bool(true),
            State::MultiSelectable,
        ),
        (
            uia::ANNOTATION_TYPES,
            Value::I4s(vec![
                uia::annotation::SPELLING_ERROR,
                uia::annotation::COMMENT,
            ]),
            State::HasComment,
        ),
        (uia::IS_GRABBED, Value::Bool(true), State::Dragging),
    ] {
        assert_eq!(read(property, value), Some(states(&[state])));
        assert_eq!(read(property, Value::Absent), Some(states(&[])));
    }
    for none in [
        Value::I4s(Vec::new()),
        Value::I4s(vec![uia::annotation::SPELLING_ERROR]),
    ] {
        assert_eq!(read(uia::ANNOTATION_TYPES, none), Some(states(&[])));
    }
    for property in [uia::CAN_SELECT_MULTIPLE, uia::IS_GRABBED] {
        assert_eq!(read(property, Value::Bool(false)), Some(states(&[])));
    }
}

#[test]
fn the_state_flags_each_give_their_state() {
    assert_eq!(
        one(
            &[
                (uia::HAS_KEYBOARD_FOCUS, Value::Bool(true)),
                (uia::IS_KEYBOARD_FOCUSABLE, Value::Bool(true)),
                (uia::IS_ENABLED, Value::Bool(false)),
                (uia::IS_OFFSCREEN, Value::Bool(true)),
                (uia::EXPAND_STATE, Value::I4(uia::expand_state::COLLAPSED)),
                (uia::IS_PASSWORD, Value::Bool(true)),
                (uia::IS_REQUIRED, Value::Bool(true)),
                (uia::IS_DATA_VALID, Value::Bool(false)),
                (uia::VALUE_IS_READ_ONLY, Value::Bool(true)),
            ],
            PropertyId::States
        ),
        Some(states(&[
            State::Focused,
            State::Focusable,
            State::Disabled,
            State::Offscreen,
            State::Collapsed,
            State::Protected,
            State::Required,
            State::InvalidEntry,
            State::ReadOnly,
        ]))
    );
    assert_eq!(
        one(
            &[
                (uia::IS_ENABLED, Value::Bool(true)),
                (uia::EXPAND_STATE, Value::I4(uia::expand_state::EXPANDED)),
                (uia::IS_DATA_VALID, Value::Bool(true)),
            ],
            PropertyId::States
        ),
        Some(states(&[State::Expanded]))
    );
}

/// NVDA's `_getReadOnlyState` (`NVDAObjects/UIA/__init__.py` 2105 to 2119): a
/// text whose Value pattern does not say whether it is read-only is as its
/// document's attribute says, one read-only in part included. The document is
/// asked of no other element, and a call that fails leaves it not read-only,
/// with its other states as read; so does one on an element that has gone since
/// its cache was filled (2114, any `COMError`), whose focus is said from what
/// was cached.
#[test]
fn a_text_is_read_only_as_its_value_says_else_as_its_document_does() {
    let read = |own: Value, has_text: bool, attribute: Option<Result<Value, CallError>>| {
        let mut script = element(&[
            (uia::VALUE_IS_READ_ONLY, own),
            (uia::HAS_TEXT, Value::Bool(has_text)),
            (uia::IS_KEYBOARD_FOCUSABLE, Value::Bool(true)),
        ]);
        if let Some(attribute) = attribute {
            script
                .world()
                .document(el("e"), Ok::<_, CallError>(Some(el("document"))))
                .attribute(el("document"), uia::attribute::IS_READ_ONLY, attribute);
        }
        let read = by_worker(&mut script, &[PropertyId::States]);
        assert!(script.world().done(), "{script:?}");
        read.map(|read| {
            read.0
                .into_iter()
                .map(|read| read.value)
                .collect::<Vec<_>>()
        })
    };
    let only = || Ok(vec![Ok(Some(states(&[State::Focusable, State::ReadOnly])))]);
    let not = || Ok(vec![Ok(Some(states(&[State::Focusable])))]);
    let unsaid = |attribute| read(Value::Absent, true, Some(attribute));
    // Its own answer is enough, and an element with no text has no document.
    assert_eq!(read(Value::Bool(true), true, None), only());
    assert_eq!(read(Value::Bool(false), true, None), not());
    assert_eq!(read(Value::Absent, false, None), not());
    assert_eq!(unsaid(Ok(Value::Bool(true))), only());
    assert_eq!(unsaid(Ok(Value::Mixed)), only());
    assert_eq!(unsaid(Ok(Value::Bool(false))), not());
    assert_eq!(unsaid(Ok(Value::Absent)), not());
    let timed_out = CallError::Failed(AppFailure::TimedOut);
    assert_eq!(unsaid(Err(timed_out)), not());
    let gone = crate::scripted::uia_gone();
    assert_eq!(unsaid(Err(gone)), not());
}

/// What a program told of the document is taken with no call, a read of it that
/// failed as not read-only, and only for a text whose value does not say.
#[test]
fn a_text_a_program_found_is_read_only_as_the_program_told() {
    let read = |own: Value, told| {
        let mut script = element(&[
            (uia::VALUE_IS_READ_ONLY, own),
            (uia::HAS_TEXT, Value::Bool(true)),
        ]);
        let mut reads = ControlReads::new(&ReadSet::<NodeRef>::of(&[PropertyId::States]));
        let told = Told {
            read_only: Some(told),
            ..Told::none()
        };
        let read = reads.read(&mut script, &el("e"), WINDOW, told);
        read.expect("a read").0.remove(0).value
    };
    let only = Ok(Some(states(&[State::ReadOnly])));
    let not = Ok(Some(states(&[])));
    assert_eq!(read(Value::Absent, Ok(true)), only);
    assert_eq!(read(Value::Absent, Ok(false)), not);
    assert_eq!(read(Value::Absent, Err(-2_147_467_259)), not);
    assert_eq!(read(Value::Bool(false), Ok(true)), not);
}

/// An event's handler, which may make no call, takes the states from the
/// cache alone, so a document's own answer is not in them.
#[test]
fn an_events_handler_asks_no_document_whether_it_is_read_only() {
    let mut script = element(&[(uia::HAS_TEXT, Value::Bool(true))]);
    assert_eq!(
        readings(&mut script, &[PropertyId::States]),
        [Ok(Some(states(&[])))]
    );
}
