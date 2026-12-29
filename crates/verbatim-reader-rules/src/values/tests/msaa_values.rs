//! The values read from an MSAA object.

use super::{WINDOW, facts, shown, text};
use crate::platform::{Ancestor, CallError, Field, TextField, Value, WindowNow};
use crate::scripted::{Scripted, el, scripted};
use crate::values::{Object, Source, read};
use verbatim_model::objects::{EventIds, HeldIds, objid};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::window::RawWindow;
use verbatim_model::{Pid, Rect, WindowHandle};
use verbatim_protocol::peer::fixtures::raw_window;
use verbatim_protocol::peer::{AppFailure, NodeRef, ReadSet};
use verbatim_windows_calls::api::msaa::IntegerMessage;
use verbatim_windows_calls::api::msaa::numbers::role;

/// `set` of MSAA object `o` in `script`, each property's reading in order.
pub(crate) fn msaa(
    script: &mut Scripted,
    set: &[PropertyId],
) -> Vec<Result<Option<PropertyValue>, AppFailure>> {
    let object = Object::Msaa(script.world().object_of(el("o")));
    let set = ReadSet::<NodeRef>::of(set);
    let reads = read(script, WINDOW, Source::Object(&object, &set)).expect("a read");
    reads.0.into_iter().map(|read| read.value).collect()
}

#[test]
fn an_msaa_objects_texts_and_location_are_its_fields() {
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
            Ok::<_, CallError>(text("OK")),
        )
        .field(
            el("o"),
            Field::Text(TextField::Value),
            Ok::<_, CallError>(text("")),
        )
        .field(
            el("o"),
            Field::Text(TextField::Description),
            Ok::<_, CallError>(Value::Absent),
        )
        .field(
            el("o"),
            Field::Text(TextField::Shortcut),
            Ok::<_, CallError>(text("Alt+O")),
        )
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
        (Field::Text(TextField::Name), PropertyId::Name),
        (Field::Text(TextField::Value), PropertyId::Value),
        (Field::Text(TextField::Description), PropertyId::Description),
        (
            Field::Text(TextField::Shortcut),
            PropertyId::KeyboardShortcut,
        ),
    ] {
        for (given, read) in answers.clone() {
            let mut script = scripted();
            script.world().field(el("o"), field, given);
            if matches!(field, Field::Text(TextField::Name | TextField::Value)) {
                // The role chooses an edit's name and a tree item's value.
                let role = Ok::<_, CallError>(Value::I4(role::PUSHBUTTON));
                script.world().field(el("o"), Field::Role, role);
            }
            assert_eq!(msaa(&mut script, &[id]), [read], "{id:?}");
        }
    }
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
            Some(WindowNow {
                raw: RawWindow {
                    control_id: 1001,
                    ..raw_window("Button")
                },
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
                PropertyId::RawWindow,
                PropertyId::ParentWindowClass,
                PropertyId::TopLevelWindowClass,
            ]
        ),
        // The common properties first, then MSAA's own.
        [
            Ok(Some(PropertyValue::Window(WINDOW))),
            Ok(Some(PropertyValue::Process(Pid::of::<8120>()))),
            Ok(Some(shown("Button"))),
            Ok(Some(PropertyValue::RawWindow(RawWindow {
                control_id: 1001,
                ..raw_window("Button")
            }))),
            Ok(Some(shown("#32770"))),
            Ok(Some(shown("Notepad"))),
            Ok(Some(PropertyValue::MsaaAddress(ids))),
        ]
    );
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

/// An object whose identity names window 0 keeps its object and child ids,
/// as NVDA's does (`NVDAObjects/IAccessible/__init__.py` 802 to 807), so it
/// is read as any other at those ids: a client has its children counted,
/// and a list view's item its place by the child id its identity names.
#[test]
fn an_object_at_window_0_is_read_by_its_object_and_child_ids() {
    let at = |child| HeldIds {
        event: Some(EventIds {
            window: None,
            object: objid::CLIENT,
            child,
        }),
        held_child: 0,
    };
    let mut script = scripted();
    script
        .world()
        .field(
            el("o"),
            Field::Role,
            Ok::<_, CallError>(Value::I4(role::CLIENT)),
        )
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
        .field(
            el("o"),
            Field::Role,
            Ok::<_, CallError>(Value::I4(role::LISTITEM)),
        )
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
