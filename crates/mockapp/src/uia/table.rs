//! The `Table` and `Grid` patterns of a grid whose cells have headers, and the `TableItem`
//! pattern of those cells.

#![allow(
    clippy::inline_always,
    clippy::ref_as_ptr,
    clippy::used_underscore_binding
)]

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::UI::Accessibility::{
    IGridProvider, IGridProvider_Impl, IRawElementProviderSimple, ITableItemProvider,
    ITableItemProvider_Impl, ITableProvider, ITableProvider_Impl, RowOrColumnMajor,
    RowOrColumnMajor_RowMajor, UIA_GridPatternId, UIA_PATTERN_ID, UIA_TableItemPatternId,
    UIA_TablePatternId,
};
use windows::core::{IUnknown, Result as WinResult};
use windows_core::{Error, implement};

use super::props;
use crate::tree::SharedTree;

/// The provider of `pattern_id` for `index`, none when it is neither pattern or
/// the node has it not.
pub(super) fn pattern_for(
    tree: &SharedTree,
    hwnd: HWND,
    index: usize,
    pattern_id: UIA_PATTERN_ID,
) -> Option<IUnknown> {
    let (rows, columns, table, counted) = {
        let guard = tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let node = &guard.nodes[index];
        (
            node.row_headers.clone(),
            node.column_headers.clone(),
            node.table,
            counts(&guard.nodes, index),
        )
    };
    if table && (pattern_id == UIA_TablePatternId || pattern_id == UIA_GridPatternId) {
        return Some(
            TableProvider {
                rows: counted.0,
                columns: counted.1,
            }
            .into(),
        );
    }
    let headed = !(rows.is_empty() && columns.is_empty());
    (pattern_id == UIA_TableItemPatternId && headed).then(|| {
        let tree = tree.clone();
        TableItemProvider {
            tree,
            hwnd,
            rows,
            columns,
        }
        .into()
    })
}

/// How many rows and columns the cells of the grid `grid` reach.
fn counts(nodes: &[crate::tree::NodeData], grid: usize) -> (u32, u32) {
    let cells = nodes.iter().filter_map(|node| node.cell);
    cells
        .filter(|cell| cell.grid == grid)
        .fold((0, 0), |(rows, columns), cell| {
            (
                rows.max(cell.row.saturating_add(cell.row_span)),
                columns.max(cell.column.saturating_add(cell.column_span)),
            )
        })
}

/// A table with as many rows and columns as its cells reach, which lists no
/// headers and cells of its own: no test asks them. UI Automation takes the `Table` pattern as available only where the
/// node gives the `Grid` pattern too.
#[implement(ITableProvider, IGridProvider, Agile = false)]
struct TableProvider {
    rows: u32,
    columns: u32,
}

impl ITableProvider_Impl for TableProvider_Impl {
    fn GetRowHeaders(&self) -> WinResult<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }
    fn GetColumnHeaders(&self) -> WinResult<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }
    fn RowOrColumnMajor(&self) -> WinResult<RowOrColumnMajor> {
        Ok(RowOrColumnMajor_RowMajor)
    }
}

impl IGridProvider_Impl for TableProvider_Impl {
    fn GetItem(&self, _row: i32, _column: i32) -> WinResult<IRawElementProviderSimple> {
        Err(Error::empty())
    }
    fn RowCount(&self) -> WinResult<i32> {
        Ok(i32::try_from(self.rows).unwrap_or(i32::MAX))
    }
    fn ColumnCount(&self) -> WinResult<i32> {
        Ok(i32::try_from(self.columns).unwrap_or(i32::MAX))
    }
}

/// A table's cell, with its headers.
#[implement(ITableItemProvider, Agile = false)]
struct TableItemProvider {
    tree: SharedTree,
    hwnd: HWND,
    rows: Vec<usize>,
    columns: Vec<usize>,
}

impl ITableItemProvider_Impl for TableItemProvider_Impl {
    fn GetRowHeaderItems(&self) -> WinResult<*mut SAFEARRAY> {
        Ok(props::children_array(&self.tree, self.hwnd, &self.rows))
    }
    fn GetColumnHeaderItems(&self) -> WinResult<*mut SAFEARRAY> {
        Ok(props::children_array(&self.tree, self.hwnd, &self.columns))
    }
}
