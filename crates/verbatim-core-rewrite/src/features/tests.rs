//! What Core reads of a focus, its ancestors and what is inside a dialog.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::{PropertyRead, PropertyReads};

use super::*;

/// A cell that gives no span spans one row and one column
/// (`NVDAObjects/UIA/__init__.py` 2252 to 2256 and 2289 to 2293).
#[test]
fn a_cells_missing_span_is_one() {
    fn span<R: AncestryRead>(rows: Option<u32>, columns: Option<u32>) -> CellSpan {
        let reads = R::PROPERTIES.iter().map(|id| PropertyRead {
            id: *id,
            value: Ok(if *id == PropertyId::RowSpan {
                rows.map(PropertyValue::Count)
            } else if *id == PropertyId::ColumnSpan {
                columns.map(PropertyValue::Count)
            } else {
                None
            }),
        });
        R::parse(PropertyReads(reads.collect()))
            .expect("every property is answered")
            .cell_span()
    }
    for (rows, columns, span_rows, span_columns) in [
        (None, None, 1, 1),
        (Some(2), None, 2, 1),
        (None, Some(3), 1, 3),
    ] {
        let expected = CellSpan {
            rows: span_rows,
            columns: span_columns,
        };
        assert_eq!(span::<ControlRead>(rows, columns), expected);
        assert_eq!(span::<EnteredRead>(rows, columns), expected);
    }
}

/// The focus, its ancestors and what is inside a dialog are each asked the
/// facts the rules of extensions tell a control apart by, and Core is told
/// what each answered; the focus alone is asked what it controls.
#[test]
fn a_control_is_asked_what_rules_name_and_core_is_told_it() {
    use announcement::dialog::ChildRead;
    use verbatim_model::WindowHandle;
    use verbatim_model::property::RuntimeId;
    use verbatim_protocol::peer::PropertySet;
    fn told<S: PropertySet>(given: &[(PropertyId, PropertyValue)]) -> S {
        for (id, _) in given {
            assert!(S::PROPERTIES.contains(id), "{id:?} is not asked");
        }
        let reads = S::PROPERTIES.iter().map(|id| PropertyRead {
            id: *id,
            value: Ok(given
                .iter()
                .find(|(of, _)| of == id)
                .map(|(_, it)| it.clone())),
        });
        S::parse(PropertyReads(reads.collect())).expect("every property is answered")
    }
    let text = |text: &str| PropertyValue::Text(text.to_owned());
    let window = WindowHandle::of::<34>();
    let ids = vec![RuntimeId(vec![42, 7])];
    let of_all = [
        (PropertyId::HasValuePattern, PropertyValue::Flag(true)),
        (PropertyId::NativeWindow, PropertyValue::Window(window)),
    ];
    let of_ancestry = [
        (PropertyId::TopLevelWindowClass, text("Notepad")),
        (PropertyId::ItemStatus, text("sorted ascending")),
        (PropertyId::LegacyState, PropertyValue::Integer(0x10)),
        (PropertyId::LegacyDescription, text("Copies the text")),
    ];
    let both = [&of_all[..], &of_ancestry].concat();
    macro_rules! ancestry_told {
        ($read:expr) => {
            let read = $read;
            assert_eq!(read.value_pattern(), Ok(Some(&true)));
            assert_eq!(read.native_window(), Ok(Some(&window)));
            let class = read.top_level_window_class().expect("read");
            assert_eq!(class.map(String::as_str), Some("Notepad"));
            let status = read.item_status().expect("read");
            assert_eq!(status.map(String::as_str), Some("sorted ascending"));
            assert_eq!(read.legacy_state(), Ok(Some(&0x10)));
            let described = read.legacy_description().expect("read");
            assert_eq!(described.map(String::as_str), Some("Copies the text"));
        };
    }
    ancestry_told!(told::<EnteredRead>(&both));
    let controls = (
        PropertyId::ControllerFor,
        PropertyValue::RuntimeIds(ids.clone()),
    );
    let focus = told::<ControlRead>(&[&both[..], &[controls]].concat());
    assert_eq!(focus.controller_for(), Ok(Some(&ids)));
    ancestry_told!(focus);
    assert!(!EnteredRead::PROPERTIES.contains(&PropertyId::ControllerFor));

    let of_windows = [
        (PropertyId::ClassName, text("Button")),
        (PropertyId::WindowClass, text("Edit")),
        (PropertyId::ParentWindowClass, text("#32770")),
        (PropertyId::WindowControlId, PropertyValue::Integer(1148)),
        (PropertyId::FrameworkId, text("Win32")),
        (PropertyId::ProviderDescription, text("described")),
        (PropertyId::ControlType, PropertyValue::Integer(50000)),
        (PropertyId::HasTextPattern, PropertyValue::Flag(true)),
    ];
    let child = told::<ChildRead>(&[&of_all[..], &of_windows].concat());
    assert_eq!(child.control_id(), Ok(Some(&1148)));
    assert_eq!(child.control_type(), Ok(Some(&50000)));
    assert_eq!(child.native_window(), Ok(Some(&window)));
    assert_eq!(child.value_pattern(), Ok(Some(&true)));
    assert_eq!(child.text_pattern(), Ok(Some(&true)));
    let texts = [
        (child.class_name(), "Button"),
        (child.window_class(), "Edit"),
        (child.parent_window_class(), "#32770"),
        (child.framework_id(), "Win32"),
        (child.provider_description(), "described"),
    ];
    for (read, given) in texts {
        assert_eq!(read.expect("read").map(String::as_str), Some(given));
    }
}

/// An item of File Explorer is kept with no value, which the reader answers
/// (`items-view-value-uia`); a window of that class read through MSAA, and
/// any other element, with its own.
#[test]
fn an_items_view_item_is_kept_with_no_value() {
    fn kept<R: AncestryRead>(class: &str, api: NodeApi) -> Option<String> {
        let reads = R::PROPERTIES.iter().map(|id| PropertyRead {
            id: *id,
            value: Ok(if *id == PropertyId::ClassName {
                Some(PropertyValue::Text(class.to_owned()))
            } else {
                (*id == PropertyId::Value).then(|| PropertyValue::Text("readme.txt".to_owned()))
            }),
        });
        let read = R::parse(PropertyReads(reads.collect())).expect("every property");
        let (kept, _, _) = read.split(None, api);
        kept.value().expect("read").cloned()
    }
    let value = Some("readme.txt".to_owned());
    for (class, api, expected) in [
        ("UIItem", NodeApi::Uia, None),
        ("UIItem", NodeApi::Msaa, value.clone()),
        ("Button", NodeApi::Uia, value),
    ] {
        assert_eq!(kept::<ControlRead>(class, api), expected, "{class} {api:?}");
        assert_eq!(kept::<EnteredRead>(class, api), expected, "{class} {api:?}");
    }
}

/// What a web page's element says of itself is asked of the focus and of
/// each entered ancestor, so that a recording holds it before anything is
/// said by it.
#[test]
fn a_focus_and_its_ancestors_are_asked_what_a_web_page_says() {
    use verbatim_protocol::peer::PropertySet as _;
    for set in [ControlRead::PROPERTIES, EnteredRead::PROPERTIES] {
        for id in [
            PropertyId::AriaRole,
            PropertyId::AriaProperties,
            PropertyId::LandmarkType,
            PropertyId::HasInvokePattern,
        ] {
            assert!(set.contains(&id), "{id:?}");
        }
    }
}

/// A text's controls are asked this list and no other, each one that UI
/// Automation has, its window's three facts that rules match on among them:
/// one more or less changes the recorded request of every caret key.
#[test]
fn a_texts_controls_are_asked_the_designs_list() {
    use verbatim_protocol::peer::PropertySet as _;
    let listed = [
        PropertyId::Name,
        PropertyId::Role,
        PropertyId::Value,
        PropertyId::States,
        PropertyId::Description,
        PropertyId::KeyboardShortcut,
        PropertyId::PositionInSet,
        PropertyId::SetSize,
        PropertyId::Level,
        PropertyId::IsContent,
        PropertyId::ControlType,
        PropertyId::LocalizedControlType,
        PropertyId::AriaRole,
        PropertyId::AriaProperties,
        PropertyId::LandmarkType,
        PropertyId::Cell,
        PropertyId::RowSpan,
        PropertyId::ColumnSpan,
        PropertyId::ContainingGrid,
        PropertyId::RowHeaderText,
        PropertyId::ColumnHeaderText,
        PropertyId::TableCounts,
        PropertyId::HasTablePattern,
        PropertyId::HasTextPattern,
        PropertyId::HasValuePattern,
        PropertyId::AutomationId,
        PropertyId::ClassName,
        PropertyId::FrameworkId,
        PropertyId::ProviderDescription,
        PropertyId::Process,
        PropertyId::NativeWindow,
        PropertyId::WindowClass,
        PropertyId::WindowControlId,
        PropertyId::ParentWindowClass,
        PropertyId::TopLevelWindowClass,
    ];
    assert_eq!(TextControl::PROPERTIES, listed);
    for id in listed {
        assert!(
            id.entry().apis.uia.is_some(),
            "{id:?} is not UI Automation's"
        );
    }
}
