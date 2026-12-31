//! Tests of the fact's reads.

use crate::platform::{CallError, Value};
use crate::values::roles::role_of_type;
use crate::values::tests::{BUTTON, CHECK_BOX, one, role, states};
use crate::values::uia;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State};
use verbatim_protocol::peer::AppFailure;
use verbatim_rule_types::ControlType;
use verbatim_windows_calls::api::msaa::numbers::role;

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

/// Each control type's role has the type's name, but for the types that Verbatim names
/// otherwise and those that say nothing of what a control is. A number no type has gives
/// no role, and an element with no type has none.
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
    for id in uia::control_type::BUTTON - 1..50_100 {
        let role = role_of_type(id);
        let Some(name) = uia::control_type::name(id) else {
            assert_eq!(role, Role::Unknown, "{id}");
            continue;
        };
        match otherwise.remove(name) {
            Some(expected) => assert_eq!(role, expected, "{name}"),
            None => assert_eq!(format!("{role:?}"), name),
        }
    }
    assert!(otherwise.is_empty(), "no such control types: {otherwise:?}");
    let no_type = one(&[], PropertyId::Role);
    assert_eq!(no_type, Some(PropertyValue::Role(Role::Unknown)));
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
