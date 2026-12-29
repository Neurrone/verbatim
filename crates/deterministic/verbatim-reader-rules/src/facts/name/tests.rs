//! Tests of the fact's reads.

use crate::platform::{Ancestor, CallError, Field, TextField, Value};
use crate::scripted::{Scripted, el, scripted};
use crate::values::tests::msaa_values::msaa;
use crate::values::tests::{WHOLE, WINDOW, shown, text};
use verbatim_model::WindowHandle;
use verbatim_model::objects::{EventIds, MsaaIds, objid};
use verbatim_model::property::PropertyId;
use verbatim_windows_calls::api::msaa::numbers::role;

/// NVDA's edit field in a combo box (`NVDAObjects/IAccessible/__init__.py`
/// 962 to 970): an edit whose parent, or whose parent window's parent, is
/// a combo box with a name has none of its own; under an unnamed combo box,
/// or one named only white space, it keeps its own.
#[test]
fn the_edit_of_a_named_combo_box_has_no_name() {
    let edit = |script: &mut Scripted| {
        script
            .world()
            .field(
                el("o"),
                Field::Role,
                Ok::<_, CallError>(Value::I4(role::TEXT)),
            )
            .object_ids(el("o"), WHOLE)
            .object_address(el("o"), None::<MsaaIds>);
    };
    let combo = |script: &mut Scripted, name: &str| {
        script
            .world()
            .field(
                el("c"),
                Field::Role,
                Ok::<_, CallError>(Value::I4(role::COMBOBOX)),
            )
            .field(
                el("c"),
                Field::Text(TextField::Name),
                Ok::<_, CallError>(text(name)),
            );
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
        object: objid::WINDOW,
        child: 0,
    };
    script
        .world()
        .object_parent(el("o"), Ok::<_, CallError>(Some(el("w"))))
        .object_window(el("w"), Ok::<_, CallError>(WINDOW))
        .field(
            el("w"),
            Field::Role,
            Ok::<_, CallError>(Value::I4(role::WINDOW)),
        )
        .object_ids(el("w"), WHOLE)
        .object_address(el("w"), Some(window_object))
        .field(
            el("w"),
            Field::Role,
            Ok::<_, CallError>(Value::I4(role::WINDOW)),
        )
        .ancestor(
            WindowHandle::of::<256>(),
            Ancestor::Parent,
            Some(WindowHandle::of::<300>()),
        )
        .desktop(Some(WindowHandle::of::<1>()))
        .object(
            MsaaIds {
                window: WindowHandle::of::<300>(),
                object: objid::CLIENT,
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
    script.world().field(
        el("o"),
        Field::Text(TextField::Name),
        Ok::<_, CallError>(text("Search")),
    );
    assert_eq!(
        msaa(&mut script, &[PropertyId::Name]),
        [Ok(Some(shown("Search")))]
    );
    // A name of white space alone is none.
    let mut script = scripted();
    script
        .world()
        .field(
            el("o"),
            Field::Role,
            Ok::<_, CallError>(Value::I4(role::PUSHBUTTON)),
        )
        .field(
            el("o"),
            Field::Text(TextField::Name),
            Ok::<_, CallError>(text(" \t")),
        );
    assert_eq!(msaa(&mut script, &[PropertyId::Name]), [Ok(None)]);
}

/// A window's own object is told by its object and child ids and its role
/// (`NVDAObjects/IAccessible/__init__.py` 752 to 754), whatever window its
/// identity names: the object above it is its parent window's client, and
/// its `accParent` is not asked.
#[test]
fn a_window_object_at_window_0_is_left_by_its_parent_window() {
    let at_window = EventIds {
        window: None,
        object: objid::WINDOW,
        child: 0,
    };
    let mut script = scripted();
    script
        .world()
        .field(
            el("o"),
            Field::Role,
            Ok::<_, CallError>(Value::I4(role::TEXT)),
        )
        .object_ids(el("o"), WHOLE)
        .object_address(el("o"), None::<MsaaIds>)
        .object_parent(el("o"), Ok::<_, CallError>(Some(el("w"))))
        .object_window(el("w"), Ok::<_, CallError>(WINDOW))
        .field(
            el("w"),
            Field::Role,
            Ok::<_, CallError>(Value::I4(role::WINDOW)),
        )
        .object_ids(el("w"), WHOLE)
        .object_address(el("w"), Some(at_window))
        .field(
            el("w"),
            Field::Role,
            Ok::<_, CallError>(Value::I4(role::WINDOW)),
        )
        .ancestor(WINDOW, Ancestor::Parent, Some(WindowHandle::of::<300>()))
        .desktop(Some(WindowHandle::of::<1>()))
        .object(
            MsaaIds {
                window: WindowHandle::of::<300>(),
                object: objid::CLIENT,
                child: 0,
            },
            Ok::<_, CallError>(el("c")),
        )
        .field(
            el("c"),
            Field::Role,
            Ok::<_, CallError>(Value::I4(role::COMBOBOX)),
        )
        .field(
            el("c"),
            Field::Text(TextField::Name),
            Ok::<_, CallError>(text("File name:")),
        );
    assert_eq!(
        msaa(&mut script, &[PropertyId::Name]),
        [Ok(Some(shown("")))]
    );
    assert!(script.world().done(), "{script:?}");
}
