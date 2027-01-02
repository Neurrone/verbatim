//! The values read from a UI Automation element.

use super::{
    ACCELERATOR_KEY, ACCESS_KEY, BOUNDING_RECTANGLE, FULL_DESCRIPTION, GRID_COLUMN_COUNT,
    GRID_ITEM_COLUMN, GRID_ITEM_ROW, GRID_ROW_COUNT, HELP_TEXT, IS_CONTENT_ELEMENT,
    IS_CONTROL_ELEMENT, LIST, POSITION_IN_SET, WINDOW, element, facts, one, readings, shown, text,
};
use crate::platform::{Ancestor, GoneBy, Value};
use crate::scripted::el;
use crate::values::{Nearest, Unread, own_window, read_element, uia};
use verbatim_model::property::{PROPERTIES, PropertyId, PropertyValue, props};
use verbatim_model::window::RawWindow;
use verbatim_model::{CellPosition, LiveSetting, Rect, TableCounts, WindowHandle};
use verbatim_protocol::peer::fixtures::raw_window;
use verbatim_protocol::peer::{AppFailure, CachedId};
use verbatim_test_log::{kinds, logged};
use verbatim_window_facts::WindowNow;
use verbatim_windows_calls::property_rows::{UiaConversion, UiaRow, rows};

/// A value of another kind than its property's is taken as lacking, and logged once
/// with the property's id; one that the element does not give is not logged.
#[test]
fn a_value_of_another_kind_is_lacking_and_logged_with_its_property() {
    let number = || Value::I4(1);
    let cases = [
        (uia::NAME, PropertyId::Name, number()),
        (uia::VALUE, PropertyId::Value, number()),
        (GRID_ROW_COUNT, PropertyId::TableCounts, text("1")),
        (BOUNDING_RECTANGLE, PropertyId::Rect, number()),
        (uia::HAS_KEYBOARD_FOCUS, PropertyId::States, number()),
        (uia::RANGE_VALUE, PropertyId::RangeValue, number()),
    ];
    for (property, id, other) in cases {
        let read = |value| {
            let mut script = element(&[(property, value)]);
            logged(|| readings(&mut script, &[id]))
        };
        let (lacking, lines) = read(Value::Absent);
        assert_eq!(kinds(&lines), [], "{id:?}");
        let (taken, lines) = read(other);
        assert_eq!(taken, lacking, "{id:?}");
        let [line] = lines.as_slice() else {
            panic!("{id:?}: {lines:?}");
        };
        assert_eq!(line.kind, verbatim_log::LineKind::DebugWarning);
        let named = ("property", property.0.to_string());
        assert!(line.fields.contains(&named), "{line:?}");
    }
}

/// No text but the value is ever missing: an element that gives none has an
/// empty one. Each is asked by the id that has the property's own name.
#[test]
fn a_text_an_element_does_not_give_is_empty() {
    macro_rules! ids {
        (property { $($name:ident = $windows:ident($id:literal),)+ } $($others:tt)*) => {
            [$((stringify!($name), uia::$name)),+]
        };
    }
    let ids = verbatim_windows_calls::uia_numbers!(ids);
    let mut read_so = Vec::new();
    for entry in PROPERTIES {
        let Some(UiaRow {
            ids: &[asked],
            conversion: UiaConversion::Text,
        }) = rows(entry.id).uia
        else {
            continue;
        };
        let own_name = entry.name.to_uppercase().replace(' ', "_");
        let named = ids.iter().find(|(name, _)| *name == own_name);
        assert_eq!(named, Some(&(own_name.as_str(), asked)));
        for (given, read) in [(text("a"), "a"), (text(""), ""), (Value::Absent, "")] {
            let answer = one(&[(asked, given)], entry.id);
            assert_eq!(answer, Some(shown(read)), "{:?}", entry.id);
        }
        read_so.push(entry.id);
    }
    assert!(read_so.contains(&PropertyId::Name), "{read_so:?}");
}

#[test]
fn a_description_is_the_first_text_that_is_not_empty() {
    let description = |full: &str, help: &str| {
        one(
            &[(FULL_DESCRIPTION, text(full)), (HELP_TEXT, text(help))],
            PropertyId::Description,
        )
    };
    assert_eq!(description("full", "help"), Some(shown("full")));
    assert_eq!(description("", "help"), Some(shown("help")));
    assert_eq!(description("", ""), Some(shown("")));
}

#[test]
fn a_shortcut_is_the_access_key_and_the_accelerator_key_together() {
    let shortcut = |access: Value, accelerator: Value| {
        one(
            &[(ACCESS_KEY, access), (ACCELERATOR_KEY, accelerator)],
            PropertyId::KeyboardShortcut,
        )
    };
    assert_eq!(
        shortcut(text("Alt+F"), text("Ctrl+O")),
        Some(shown("Alt+F  Ctrl+O"))
    );
    assert_eq!(
        shortcut(Value::Absent, text("Ctrl+O")),
        Some(shown("Ctrl+O"))
    );
    assert_eq!(shortcut(text(""), text("Ctrl+O")), Some(shown("Ctrl+O")));
    assert_eq!(shortcut(text("Alt+F"), text("")), Some(shown("Alt+F")));
    assert_eq!(shortcut(text(""), Value::Absent), Some(shown("")));
}

#[test]
fn a_count_of_zero_or_below_is_none() {
    let position = |value| one(&[(POSITION_IN_SET, value)], PropertyId::PositionInSet);
    assert_eq!(position(Value::I4(3)), Some(PropertyValue::Count(3)));
    assert_eq!(position(Value::I4(0)), None);
    assert_eq!(position(Value::I4(-1)), None);
    assert_eq!(position(text("3")), None);
}

#[test]
fn a_rectangle_is_four_sides_rounded_to_pixels() {
    let rect = |value| one(&[(BOUNDING_RECTANGLE, value)], PropertyId::Rect);
    assert_eq!(
        rect(Value::R8s(vec![1.4, 2.6, 10.0, -20.5])),
        Some(PropertyValue::Rect(Rect {
            left: 1,
            top: 3,
            width: 10,
            height: -21
        }))
    );
    assert_eq!(rect(Value::R8s(vec![1.0, 2.0, 3.0])), None);
    assert_eq!(rect(Value::Absent), None);
}

#[test]
fn a_cell_is_its_row_and_column_made_one_based() {
    let cell = |row, column| {
        one(
            &[(GRID_ITEM_ROW, row), (GRID_ITEM_COLUMN, column)],
            PropertyId::Cell,
        )
    };
    assert_eq!(
        cell(Value::I4(0), Value::I4(2)),
        Some(PropertyValue::Cell(CellPosition { row: 1, column: 3 }))
    );
    assert_eq!(cell(Value::I4(0), Value::Absent), None);
}

/// A landmark is its own number, none when it is 0 or not given, and whether
/// there is a table, or it can be invoked, is what the element says.
#[test]
fn a_landmark_a_table_and_what_can_be_invoked_are_what_the_element_says() {
    let landmark = |value| one(&[(uia::LANDMARK_TYPE, value)], PropertyId::LandmarkType);
    let main = Some(PropertyValue::Integer(80_002));
    assert_eq!(landmark(Value::I4(80_002)), main);
    for none in [Value::I4(0), Value::Absent] {
        assert_eq!(landmark(none), None);
    }
    for (asked, id) in [
        (uia::IS_TABLE_PATTERN_AVAILABLE, PropertyId::HasTablePattern),
        (
            uia::IS_INVOKE_PATTERN_AVAILABLE,
            PropertyId::HasInvokePattern,
        ),
    ] {
        let read = |value| one(&[(asked, value)], id);
        for is in [true, false] {
            assert_eq!(read(Value::Bool(is)), Some(PropertyValue::Flag(is)));
        }
        assert_eq!(read(Value::Absent), None);
    }
}

/// The control type is UI Automation's number, whatever role it is read as,
/// one no role maps from included.
#[test]
fn a_control_type_is_its_own_number() {
    let read = |value| one(&[(uia::CONTROL_TYPE, value)], PropertyId::ControlType);
    for number in [LIST, 50_999] {
        let given = Some(PropertyValue::Integer(number));
        assert_eq!(read(Value::I4(number)), given);
    }
    // UI Automation's default, a custom control's, which NVDA's
    // `cachedControlType` answers and `NVDAObjects/UIA/wordDocument.py` 561
    // tests for.
    let custom = Some(PropertyValue::Integer(50_025));
    assert_eq!(read(Value::Absent), custom);
}

/// How urgent a live region is, and a legacy MSAA pattern's state and
/// description: none of an element that does not say, an empty description
/// likewise, and a live setting UI Automation does not define fails alone.
#[test]
fn a_live_setting_and_a_legacy_patterns_answers_are_the_elements() {
    let live = |value| {
        let mut script = element(&[(uia::LIVE_SETTING, value)]);
        readings(&mut script, &[PropertyId::LiveSetting]).remove(0)
    };
    for (number, setting) in [
        (0, LiveSetting::Off),
        (1, LiveSetting::Polite),
        (2, LiveSetting::Assertive),
    ] {
        let setting = PropertyValue::LiveSetting(setting);
        assert_eq!(live(Value::I4(number)), Ok(Some(setting)));
    }
    assert_eq!(live(Value::Absent), Ok(None));
    assert_eq!(live(Value::I4(3)), Err(AppFailure::Unreadable));
    let set = [PropertyId::LegacyState, PropertyId::LegacyDescription];
    let legacy = |state, description| {
        let answers = [
            (uia::LEGACY_STATE, state),
            (uia::LEGACY_DESCRIPTION, description),
        ];
        readings(&mut element(&answers), &set)
    };
    assert_eq!(
        legacy(Value::I4(0x10), text("Copies the text")),
        [
            Ok(Some(PropertyValue::Integer(0x10))),
            Ok(Some(shown("Copies the text")))
        ]
    );
    assert_eq!(
        legacy(Value::Absent, Value::Absent),
        [Ok(None), Ok(Some(shown("")))]
    );
}

/// The class of the nearest window's top-level window, which is that window
/// itself for a top-level one.
#[test]
fn the_nearest_windows_top_level_window_gives_its_class() {
    let window = WindowHandle::of::<256>();
    for (root, class) in [(WindowHandle::of::<512>(), "#32770"), (window, "Notepad")] {
        let mut script = element(&[]);
        script
            .world()
            .ancestor(window, Ancestor::Root, Some(root))
            .window(root, Some(facts(class, true)));
        assert_eq!(
            readings(&mut script, &[PropertyId::TopLevelWindowClass]),
            [Ok(Some(shown(class)))]
        );
    }
}

/// The desktop has no window above it and is its own top-level window, as an
/// event on it says.
#[test]
fn the_desktops_top_level_window_is_itself() {
    let desktop = WindowHandle::of::<256>();
    let mut script = element(&[]);
    script
        .world()
        .ancestor(desktop, Ancestor::Root, None)
        .desktop(Some(desktop))
        .window(desktop, Some(facts("#32769", true)));
    assert_eq!(
        readings(&mut script, &[PropertyId::TopLevelWindowClass]),
        [Ok(Some(shown("#32769")))]
    );
}

/// What a rule can name of a window and its parent's class, read of the element's
/// nearest window: a window with no parent has no parent's class, and one gone
/// fails the read.
#[test]
fn the_nearest_window_and_its_parents_class_are_windows_own() {
    let window = WindowHandle::of::<256>();
    let parent = WindowHandle::of::<512>();
    let child = WindowNow {
        raw: RawWindow {
            control_id: -7,
            ..raw_window("Edit")
        },
        ..facts("Edit", true)
    };
    let set = [PropertyId::RawWindow, PropertyId::ParentWindowClass];
    let own = Ok(Some(PropertyValue::RawWindow(child.raw.clone())));
    let mut script = element(&[]);
    script
        .world()
        .window(window, Some(child.clone()))
        .ancestor(window, Ancestor::Parent, Some(parent))
        .window(parent, Some(facts("ReBarWindow32", true)));
    assert_eq!(
        readings(&mut script, &set),
        [own.clone(), Ok(Some(shown("ReBarWindow32")))]
    );
    // A window with no parent.
    let mut script = element(&[]);
    script
        .world()
        .window(window, Some(child.clone()))
        .ancestor(window, Ancestor::Parent, None)
        .window(window, Some(child));
    assert_eq!(readings(&mut script, &set), [own, Ok(None)]);
    // One gone, which Windows answers as one with no parent.
    let mut script = element(&[]);
    script
        .world()
        .ancestor(window, Ancestor::Parent, None)
        .window(window, None::<WindowNow>);
    assert_eq!(
        read_element(
            script.api(),
            &el("e"),
            Nearest::Known(WINDOW),
            &[CachedId::of_type::<props::ParentWindowClass>()]
        ),
        Err(Unread::Gone(GoneBy::Check))
    );
}

#[test]
fn a_tables_count_not_reported_is_zero_and_none_reported_is_no_value() {
    let counts = |rows, columns| {
        one(
            &[(GRID_ROW_COUNT, rows), (GRID_COLUMN_COUNT, columns)],
            PropertyId::TableCounts,
        )
    };
    assert_eq!(
        counts(Value::I4(3), Value::Absent),
        Some(PropertyValue::TableCounts(TableCounts {
            rows: 3,
            columns: 0
        }))
    );
    assert_eq!(counts(Value::Absent, Value::Absent), None);
}

#[test]
fn the_nearest_window_and_its_visibility_are_its_facts_and_fail_without_it() {
    let mut script = element(&[]);
    script
        .world()
        .window(WindowHandle::of::<256>(), Some(facts("Edit", true)))
        .window(WindowHandle::of::<256>(), Some(facts("Edit", true)));
    assert_eq!(
        readings(
            &mut script,
            &[PropertyId::RawWindow, PropertyId::WindowShown]
        ),
        [
            Ok(Some(PropertyValue::RawWindow(raw_window("Edit")))),
            Ok(Some(PropertyValue::Flag(true)))
        ]
    );
    // A nearest window gone is gone, never one with no class.
    let mut script = element(&[]);
    script
        .world()
        .window(WindowHandle::of::<256>(), None::<WindowNow>);
    assert_eq!(
        read_element(
            script.api(),
            &el("e"),
            Nearest::Known(WINDOW),
            &[CachedId::of_type::<props::RawWindow>()]
        ),
        Err(Unread::Gone(GoneBy::Check))
    );
    // One the reader did not read is its own defect, never no class.
    let mut script = element(&[]);
    assert_eq!(
        read_element(
            script.api(),
            &el("e"),
            Nearest::Unread,
            &[
                CachedId::of_type::<props::RawWindow>(),
                CachedId::of_type::<props::WindowShown>()
            ],
        ),
        Err(Unread::Defect)
    );
}

#[test]
fn content_is_a_control_element_that_is_a_content_element() {
    let content = |control, content| {
        one(
            &[
                (IS_CONTROL_ELEMENT, Value::Bool(control)),
                (IS_CONTENT_ELEMENT, Value::Bool(content)),
            ],
            PropertyId::IsContent,
        )
    };
    assert_eq!(content(true, true), Some(PropertyValue::Flag(true)));
    assert_eq!(content(true, false), Some(PropertyValue::Flag(false)));
    assert_eq!(content(false, true), Some(PropertyValue::Flag(false)));
}

/// A provider that says of neither whether its element is one leaves UI
/// Automation's default, both, which NVDA's getters answer.
#[test]
fn an_element_whose_provider_says_neither_is_content() {
    let content = |values: &[_]| one(values, PropertyId::IsContent);
    let absent = [
        (IS_CONTROL_ELEMENT, Value::Absent),
        (IS_CONTENT_ELEMENT, Value::Absent),
    ];
    assert_eq!(content(&absent), Some(PropertyValue::Flag(true)));
    let not_content = [
        (IS_CONTROL_ELEMENT, Value::Absent),
        (IS_CONTENT_ELEMENT, Value::Bool(false)),
    ];
    assert_eq!(content(&not_content), Some(PropertyValue::Flag(false)));
}

#[test]
fn an_elements_own_window_is_its_native_window_and_none_otherwise() {
    let mut script = element(&[(uia::NATIVE_WINDOW, Value::I4(0x300))]);
    assert_eq!(
        own_window(script.api(), &el("e")),
        Ok(Some(WindowHandle::of::<0x300>()))
    );
    // A handle is 32 bits, which UI Automation gives as a signed number.
    let mut script = element(&[(uia::NATIVE_WINDOW, Value::I4(-0x7FFF_FD00))]);
    assert_eq!(
        own_window(script.api(), &el("e")),
        Ok(Some(WindowHandle::of::<0x8000_0300>()))
    );
    let mut script = element(&[(uia::NATIVE_WINDOW, text("0x300"))]);
    assert_eq!(own_window(script.api(), &el("e")), Ok(None));
    // Its property is none too for the 0 of an element with no window.
    let none = [(uia::NATIVE_WINDOW, Value::I4(0))];
    assert_eq!(one(&none, PropertyId::NativeWindow), None);
}
