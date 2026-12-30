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
