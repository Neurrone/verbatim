//! Tests of the fact's reads.

use crate::platform::{CallError, Field, TextField, Value};
use crate::scripted::{el, scripted};
use crate::values::tests::msaa_values::msaa;
use crate::values::tests::{ACCELERATOR_KEY, ACCESS_KEY, BUTTON, LIST, one, shown, text};
use crate::values::uia;
use verbatim_model::property::PropertyId;
use verbatim_windows_calls::api::msaa::numbers::role;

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
    let list = msaa_shortcut(
        role::LIST,
        &[(Field::Text(TextField::Shortcut), text("Alt+L"))],
    );
    assert_eq!(list, [Ok(Some(shown("Alt+L")))]);
    assert_eq!(msaa_shortcut(role::PUSHBUTTON, &[]), [Ok(None)]);
}
