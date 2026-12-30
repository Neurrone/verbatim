//! Tests of the fact's reads.

use crate::platform::{CallError, Field, Value};
use crate::scripted::{el, scripted};
use crate::values::roles::role_of_type;
use crate::values::tests::msaa_values::msaa;
use crate::values::tests::{BUTTON, CHECK_BOX, LIST, SEPARATOR, WHOLE, one, role, states, text};
use crate::values::uia;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State};
use verbatim_protocol::peer::AppFailure;
use verbatim_rule_types::ControlType;
use verbatim_windows_calls::api::msaa::numbers::{role, state};

/// The role is `IAccessible2`'s, an MSAA number or its own, and `accRole` only
/// when that is 0 or fails; beside it `accState` alone is read.
#[test]
fn the_role_is_ia2s_and_msaas_when_it_gives_none() {
    for (number, given) in [
        (role::TEXT, Role::EditableText),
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

/// The role and the states are each judged beside the other, from one
/// `accRole` and one `accState` call.
#[test]
fn an_msaa_role_and_states_are_read_by_nvdas_tables() {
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
            Ok::<_, CallError>(Value::I4(
                state::FOCUSED | state::CHECKED | state::FOCUSABLE,
            )),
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
fn a_control_type_is_read_by_nvdas_table() {
    let role = |control_type| {
        one(
            &[(uia::CONTROL_TYPE, Value::I4(control_type))],
            PropertyId::Role,
        )
    };
    assert_eq!(role(BUTTON), Some(PropertyValue::Role(Role::Button)));
    assert_eq!(role(LIST), Some(PropertyValue::Role(Role::List)));
    assert_eq!(role(SEPARATOR), Some(PropertyValue::Role(Role::Separator)));
    assert_eq!(
        role(SEPARATOR + 1),
        Some(PropertyValue::Role(Role::Unknown))
    );
    assert_eq!(role(49_999), Some(PropertyValue::Role(Role::Unknown)));
    assert_eq!(
        one(&[], PropertyId::Role),
        Some(PropertyValue::Role(Role::Unknown))
    );
}

#[test]
fn a_button_with_a_toggle_state_is_a_toggle_button() {
    assert_eq!(
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(BUTTON)),
                (uia::TOGGLE_STATE, Value::I4(uia::toggle_state::OFF))
            ],
            PropertyId::Role
        ),
        Some(PropertyValue::Role(Role::ToggleButton))
    );
    // Its indeterminate state is half pressed, a check box's half checked
    // (`NVDAObjects/UIA/__init__.py` 2073 to 2077).
    let indeterminate = |control_type| {
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(control_type)),
                (
                    uia::TOGGLE_STATE,
                    Value::I4(uia::toggle_state::INDETERMINATE),
                ),
            ],
            PropertyId::States,
        )
    };
    assert_eq!(indeterminate(BUTTON), Some(states(&[State::HalfPressed])));
    assert_eq!(indeterminate(CHECK_BOX), Some(states(&[State::Mixed])));
}

#[test]
fn a_dialog_is_one_by_its_flag_or_by_a_dialog_class_on_a_window_of_its_own() {
    let dialog = Some(PropertyValue::Role(Role::Dialog));
    assert_eq!(
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(LIST)),
                (uia::IS_DIALOG, Value::Bool(true))
            ],
            PropertyId::Role
        ),
        dialog
    );
    let classed = |window| {
        one(
            &[
                (uia::CONTROL_TYPE, Value::I4(LIST)),
                (uia::CLASS_NAME, text("#32770")),
                (uia::NATIVE_WINDOW, Value::I4(window)),
            ],
            PropertyId::Role,
        )
    };
    assert_eq!(classed(0x200), dialog);
    // No window of its own: its control type's role.
    assert_eq!(classed(0), Some(PropertyValue::Role(Role::List)));
}

#[test]
fn a_terminal_control_is_a_terminal() {
    for class in ["TermControl", "WPFTermControl"] {
        assert_eq!(
            one(
                &[
                    (uia::CONTROL_TYPE, Value::I4(uia::control_type::PANE)),
                    (uia::CLASS_NAME, text(class))
                ],
                PropertyId::Role
            ),
            Some(PropertyValue::Role(Role::Terminal)),
            "{class}"
        );
    }
}

/// Each control type's role has the type's name, but for the types that Verbatim names
/// otherwise and those that say nothing of what a control is.
#[test]
fn a_control_types_role_has_its_name() {
    let otherwise = [
        ("Edit", Role::EditableText),
        ("Hyperlink", Role::Link),
        ("Image", Role::Graphic),
        ("Spinner", Role::SpinButton),
        ("Tab", Role::TabControl),
        ("TabItem", Role::Tab),
        ("Text", Role::StaticText),
        ("Custom", Role::Unknown),
        ("SemanticZoom", Role::Unknown),
        ("AppBar", Role::Unknown),
    ];
    let mut otherwise = std::collections::BTreeMap::from(otherwise);
    let named = |id| Some((id, uia::control_type::name(id)?));
    for (id, name) in (uia::control_type::BUTTON..50_100).filter_map(named) {
        let role = role_of_type(id);
        match otherwise.remove(name) {
            Some(expected) => assert_eq!(role, expected, "{name}"),
            None => assert_eq!(format!("{role:?}"), name),
        }
    }
    assert!(otherwise.is_empty(), "no such control types: {otherwise:?}");
}

/// A rule's names of the control types, which it numbers by their order, are Windows'
/// own for the same numbers.
#[test]
fn a_rule_names_each_control_type_as_windows_does() {
    for id in uia::control_type::BUTTON - 1..50_100 {
        let named = ControlType::numbered(id).map(ControlType::name);
        assert_eq!(named, uia::control_type::name(id), "{id}");
    }
}
