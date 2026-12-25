//! What a read of a UI Automation element that fails, whole or at one property,
//! costs.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, State};
use verbatim_protocol::peer::AppFailure;
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::object::ObjectId;

use super::{BUTTON, LIST_ITEM, by_worker, element, of_uia, readings, shown, states, text};
use crate::platform::{CallError, GoneBy, Value};
use crate::scripted::el;
use crate::values::uia;

#[test]
fn a_property_whose_call_fails_carries_its_failure_and_the_rest_are_read() {
    let mut script = element(&[
        (uia::HAS_TEXT, Value::Bool(true)),
        (uia::AUTOMATION_ID, text("")),
        (uia::NAME, text("Search")),
    ]);
    script.world().elements(
        el("e"),
        uia::CONTROLLER_FOR,
        Err::<Vec<ObjectId>, _>(CallError::Failed(AppFailure::TimedOut)),
    );
    assert_eq!(
        readings(&mut script, &[PropertyId::Name, PropertyId::Suggestions]),
        [Ok(Some(shown("Search"))), Err(AppFailure::TimedOut)]
    );
}

/// An element that goes while its cache is filled leaves the failure of the
/// property it went at there: that state is not set, that property is sent as
/// failed, and the others are read.
#[test]
fn a_property_at_which_the_element_went_as_its_cache_was_filled_fails_alone() {
    let mut script = element(&[
        (uia::HAS_KEYBOARD_FOCUS, Value::Bool(true)),
        (uia::NAME, text("Search")),
    ]);
    script
        .world()
        .cached_gone("e", uia::IS_KEYBOARD_FOCUSABLE)
        .cached_gone("e", uia::FULL_DESCRIPTION)
        .cached_gone("e", uia::HELP_TEXT);
    let crate::platform::CallError::Gone(GoneBy::Answer(gone)) = crate::scripted::uia_gone() else {
        panic!("an element gone is told by its code");
    };
    assert_eq!(
        readings(
            &mut script,
            &[
                PropertyId::Name,
                PropertyId::States,
                PropertyId::Description
            ]
        ),
        [
            Ok(Some(shown("Search"))),
            Ok(Some(states(&[State::Focused]))),
            Err(AppFailure::Code(gone)),
        ]
    );
}

/// The role and the states read, `None` for one whose read failed.
type Cost = (Option<Role>, Option<&'static [State]>);

/// A control: what its cache holds, what is read of it whole, and what of it
/// with each property failing that costs something.
type Control<'a> = (
    &'a [(UiaPropertyId, Value)],
    Cost,
    &'a [(UiaPropertyId, Cost)],
);

/// Each cached property the role and the states are read from, failing in
/// turn, on a worker's read as on a handler's. What NVDA catches costs what it
/// tells alone: the role goes on without a dialog's flag or a toggle state,
/// and the states without that one. The class name and the control type, which
/// it does not, fail the role, and the states of a control whose states ask it.
/// A window class's own window fails the role it alone decides.
#[test]
fn each_cached_property_failing_costs_only_what_it_tells() {
    use State::{Focusable, Focused, Pressed, Selectable, Selected};
    let toggle = [
        (uia::CONTROL_TYPE, Value::I4(BUTTON)),
        (uia::HAS_KEYBOARD_FOCUS, Value::Bool(true)),
        (uia::IS_KEYBOARD_FOCUSABLE, Value::Bool(true)),
        (uia::IS_ENABLED, Value::Bool(true)),
        (uia::TOGGLE_STATE, Value::I4(1)),
    ];
    let item = [
        (uia::CONTROL_TYPE, Value::I4(LIST_ITEM)),
        (uia::IS_SELECTION_ITEM_PATTERN_AVAILABLE, Value::Bool(true)),
        (uia::IS_SELECTED, Value::Bool(true)),
    ];
    let dialog = [
        (uia::CLASS_NAME, text("#32770")),
        (uia::NATIVE_WINDOW, Value::I4(7)),
        (uia::IS_KEYBOARD_FOCUSABLE, Value::Bool(true)),
    ];
    let plain = [
        (uia::CONTROL_TYPE, Value::I4(BUTTON)),
        (uia::IS_KEYBOARD_FOCUSABLE, Value::Bool(true)),
    ];
    let pressed: &[State] = &[Focused, Focusable, Pressed];
    let controls: [Control<'_>; 4] = [
        (
            &toggle,
            (Some(Role::ToggleButton), Some(pressed)),
            &[
                (uia::CLASS_NAME, (None, None)),
                (uia::CONTROL_TYPE, (None, None)),
                (
                    uia::TOGGLE_STATE,
                    (Some(Role::Button), Some(&[Focused, Focusable])),
                ),
                (
                    uia::HAS_KEYBOARD_FOCUS,
                    (Some(Role::ToggleButton), Some(&[Focusable, Pressed])),
                ),
                (
                    uia::IS_KEYBOARD_FOCUSABLE,
                    (Some(Role::ToggleButton), Some(&[Focused, Pressed])),
                ),
            ],
        ),
        (
            &item,
            (Some(Role::ListItem), Some(&[Selectable, Selected])),
            &[
                (uia::CLASS_NAME, (None, None)),
                (uia::CONTROL_TYPE, (None, None)),
                (
                    uia::IS_SELECTION_ITEM_PATTERN_AVAILABLE,
                    (Some(Role::ListItem), Some(&[])),
                ),
                (
                    uia::IS_SELECTED,
                    (Some(Role::ListItem), Some(&[Selectable])),
                ),
            ],
        ),
        (
            &dialog,
            (Some(Role::Dialog), Some(&[Focusable])),
            &[
                (uia::CLASS_NAME, (None, Some(&[Focusable]))),
                (uia::NATIVE_WINDOW, (None, Some(&[Focusable]))),
                (uia::IS_KEYBOARD_FOCUSABLE, (Some(Role::Dialog), Some(&[]))),
            ],
        ),
        (
            &plain,
            (Some(Role::Button), Some(&[Focusable])),
            &[
                (uia::CLASS_NAME, (None, Some(&[Focusable]))),
                (uia::CONTROL_TYPE, (None, Some(&[Focusable]))),
                (uia::IS_KEYBOARD_FOCUSABLE, (Some(Role::Button), Some(&[]))),
            ],
        ),
    ];
    let set = [PropertyId::Role, PropertyId::States];
    let cached = super::super::cache_for(&of_uia(&set));
    for (values, whole, costs) in controls {
        for failing in &cached {
            let cost = costs.iter().find(|(property, _)| property == failing);
            let (role, expected) = cost.map_or(whole, |(_, cost)| *cost);
            let fails = || {
                let mut script = element(values);
                script.world().cached_gone_if_read("e", *failing);
                script
            };
            let of_worker = by_worker(&mut fails(), &set).expect("a read").0;
            let of_worker: Vec<_> = of_worker.into_iter().map(|read| read.value.ok()).collect();
            let of_handler = readings(&mut fails(), &set).into_iter();
            let of_handler: Vec<_> = of_handler.map(Result::ok).collect();
            let expected = [
                role.map(|role| Some(PropertyValue::Role(role))),
                expected.map(|expected| Some(states(expected))),
            ];
            assert_eq!(of_worker, expected, "{failing:?} of {whole:?}");
            assert_eq!(of_handler, expected, "{failing:?} of {whole:?}");
        }
    }
}

#[test]
fn a_call_made_on_what_is_gone_or_refused_fails_the_whole_read() {
    for error in [
        crate::scripted::uia_gone(),
        CallError::Refused,
        CallError::Defect,
    ] {
        let mut script = element(&[
            (uia::HAS_TEXT, Value::Bool(true)),
            (uia::AUTOMATION_ID, text("")),
        ]);
        if error == CallError::Defect {
            // No call into an application answers a defect: a cached read
            // of a property its request did not hold is one.
            script.world().not_requested("e", uia::HAS_TEXT);
        } else if error == CallError::Refused {
            // The suggestions' read is the first counted call.
            script.world().refuse_from(0);
        } else {
            let failed = Err::<Vec<ObjectId>, _>(error);
            script
                .world()
                .elements(el("e"), uia::CONTROLLER_FOR, failed);
        }
        assert_eq!(
            by_worker(&mut script, &[PropertyId::Suggestions]),
            Err(error)
        );
    }
}
