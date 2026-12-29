//! What Core reads of a focus, its ancestors and what is inside a dialog.

use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::{PropertyRead, PropertyReads};

use super::*;
use crate::machinery::rules::Generation;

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
        let (kept, _, _) = read.split(None, api, Generation::none().on(None));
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
