//! Tests of the fact's reads.

use crate::platform::{Ancestor, CallError, Field, GoneBy, TextField, Value};
use crate::scripted::{Scripted, el, scripted};
use crate::values::tests::msaa_values::msaa;
use crate::values::tests::{WHOLE, WINDOW, shown, text};
use verbatim_model::WindowHandle;
use verbatim_model::objects::{EventIds, MsaaIds, objid};
use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::AppFailure;
use verbatim_windows_calls::api::msaa::numbers::role;
use verbatim_windows_calls::gone::RPC_E_CALL_CANCELED;
use verbatim_windows_calls::object::ObjectId;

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

/// The window of the combo box, and the one that the edit field's is in.
const COMBO: WindowHandle = WindowHandle::of::<300>();
const BETWEEN: WindowHandle = WindowHandle::of::<301>();

/// Every way a call gives nothing but in time.
fn not_given() -> [CallError; 3] {
    [
        CallError::Failed(AppFailure::of_code(0x8000_4005_u32.cast_signed())),
        CallError::Failed(AppFailure::Unreadable),
        CallError::Gone(GoneBy::Check),
    ]
}

fn client(window: WindowHandle) -> MsaaIds {
    MsaaIds {
        window,
        object: objid::CLIENT,
        child: 0,
    }
}

/// Scripts an edit field and what its `accParent` gives.
fn edit_whose_parent(script: &mut Scripted, parent: Result<Option<ObjectId>, CallError>) {
    script
        .world()
        .field(
            el("o"),
            Field::Role,
            Ok::<_, CallError>(Value::I4(role::TEXT)),
        )
        .object_ids(el("o"), WHOLE)
        .object_address(el("o"), None::<MsaaIds>)
        .object_parent(el("o"), parent);
}

/// Scripts the step from `window` to `above`, whose own object is `object`.
fn goes_up(
    script: &mut Scripted,
    window: WindowHandle,
    above: WindowHandle,
    object: Result<ObjectId, CallError>,
) {
    script
        .world()
        .ancestor(window, Ancestor::Parent, Some(above))
        .desktop(Some(WindowHandle::of::<1>()))
        .object(client(above), object);
}

/// Scripts a combo box whose name gives `name`, and the edit field's own name, asked
/// where it is to have one.
fn combo_and_own(script: &mut Scripted, name: Result<Value, CallError>, own: Option<&str>) {
    script
        .world()
        .field(
            el("c"),
            Field::Role,
            Ok::<_, CallError>(Value::I4(role::COMBOBOX)),
        )
        .field(el("c"), Field::Text(TextField::Name), name);
    own_name(script, own);
}

fn own_name(script: &mut Scripted, own: Option<&str>) {
    if let Some(own) = own {
        script.world().field(
            el("o"),
            Field::Text(TextField::Name),
            Ok::<_, CallError>(text(own)),
        );
    }
}

/// The edit field's name is `name`, and nothing scripted is left unasked.
fn named(mut script: Scripted, name: &str, why: CallError) {
    let read = msaa(&mut script, &[PropertyId::Name]);
    assert_eq!(read, [Ok(Some(shown(name)))], "{why:?}");
    assert!(script.world().done(), "{why:?}: {script:?}");
}

/// A parent that cannot be read is none to NVDA's `accParent`, and one that names no
/// window makes no object, so each goes on by window
/// (`nvda/source/IAccessibleHandler/__init__.py` 472 to 490,
/// `NVDAObjects/IAccessible/__init__.py` 1242 to 1261). A combo box found so drops the
/// field's name by its own, and one whose name cannot be read has none (970 to 977).
#[test]
fn an_edit_whose_parent_cannot_be_read_is_judged_by_the_window_above() {
    for error in not_given() {
        for in_no_window in [false, true] {
            for (name, own, expected) in [
                (Ok(text("File name:")), None, ""),
                (Err(error), Some("Search"), "Search"),
            ] {
                let mut script = scripted();
                if in_no_window {
                    edit_whose_parent(&mut script, Ok(Some(el("stray"))));
                    let stray = Err::<WindowHandle, _>(error);
                    script.world().object_window(el("stray"), stray);
                } else {
                    edit_whose_parent(&mut script, Err(error));
                }
                goes_up(&mut script, WINDOW, COMBO, Ok(el("c")));
                combo_and_own(&mut script, name, own);
                named(script, expected, error);
            }
        }
    }
}

/// A missing parent is the window above, and one whose object cannot be fetched is
/// NVDA's plain `Window`, whose role is a window's (`NVDAObjects/window/__init__.py` 193
/// and 287 to 293): the one above that is judged, and where that is the desktop or plain
/// too, the field has its own name.
#[test]
fn an_edit_whose_parent_is_missing_has_its_own_name_or_is_judged_past_a_plain_window() {
    for error in not_given() {
        let missing = || {
            let mut script = scripted();
            edit_whose_parent(&mut script, Ok(None));
            goes_up(&mut script, WINDOW, BETWEEN, Err(error));
            script
        };
        let mut in_combo = missing();
        goes_up(&mut in_combo, BETWEEN, COMBO, Ok(el("c")));
        combo_and_own(&mut in_combo, Ok(text("File name:")), None);
        named(in_combo, "", error);

        let mut in_plain = missing();
        goes_up(&mut in_plain, BETWEEN, COMBO, Err(error));
        own_name(&mut in_plain, Some("Search"));
        named(in_plain, "Search", error);

        let mut at_the_top = missing();
        let desktop = Some(WindowHandle::of::<1>());
        at_the_top
            .world()
            .ancestor(BETWEEN, Ancestor::Parent, desktop)
            .desktop(desktop);
        own_name(&mut at_the_top, Some("Search"));
        named(at_the_top, "Search", error);
    }
}

/// An application that did not answer in time is asked nothing more, and its edit
/// field's name has not been read.
#[test]
fn an_edit_whose_parent_is_not_answered_in_time_has_no_name_read() {
    let error = CallError::Failed(AppFailure::of_code(RPC_E_CALL_CANCELED));
    let mut script = scripted();
    edit_whose_parent(&mut script, Err(error));
    let read = msaa(&mut script, &[PropertyId::Name]);
    assert_eq!(read, [Err(AppFailure::of_code(RPC_E_CALL_CANCELED))]);
    assert!(script.world().done(), "{script:?}");
}
