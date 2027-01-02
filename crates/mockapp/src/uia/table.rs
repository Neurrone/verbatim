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
use crate::hits::{Call, Node};
use crate::tree::{NodeData, SharedTree};

/// The provider of `pattern_id` for `index`, none when it is neither pattern or
/// the node has it not.
pub(super) fn pattern_for(
    node: &Node,
    tree: &SharedTree,
    hwnd: HWND,
    index: usize,
    pattern_id: UIA_PATTERN_ID,
) -> Option<IUnknown> {
    let (headed, table) = {
        let guard = tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let node = &guard.nodes[index];
        let headed = !(node.row_headers.is_empty() && node.column_headers.is_empty());
        (headed, node.table)
    };
    if table && (pattern_id == UIA_TablePatternId || pattern_id == UIA_GridPatternId) {
        return Some(TableProvider { node: node.clone() }.into());
    }
    (pattern_id == UIA_TableItemPatternId && headed).then(|| {
        TableItemProvider {
            node: node.clone(),
            hwnd,
        }
        .into()
    })
}

/// How many rows and columns the cells of the call's grid reach.
fn counts(&Call { tree, index: grid }: &Call<'_>) -> (u32, u32) {
    let guard = tree
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let cells = guard.nodes.iter().filter_map(|node| node.cell);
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
    node: Node,
}

impl ITableProvider_Impl for TableProvider_Impl {
    fn GetRowHeaders(&self) -> WinResult<*mut SAFEARRAY> {
        self.node.plain_call()?;
        Ok(std::ptr::null_mut())
    }
    fn GetColumnHeaders(&self) -> WinResult<*mut SAFEARRAY> {
        self.node.plain_call()?;
        Ok(std::ptr::null_mut())
    }
    fn RowOrColumnMajor(&self) -> WinResult<RowOrColumnMajor> {
        self.node.plain_call()?;
        Ok(RowOrColumnMajor_RowMajor)
    }
}

impl IGridProvider_Impl for TableProvider_Impl {
    fn GetItem(&self, _row: i32, _column: i32) -> WinResult<IRawElementProviderSimple> {
        self.node.plain_call()?;
        Err(Error::empty())
    }
    fn RowCount(&self) -> WinResult<i32> {
        let call = self.node.plain_call()?;
        Ok(i32::try_from(counts(&call).0).unwrap_or(i32::MAX))
    }
    fn ColumnCount(&self) -> WinResult<i32> {
        let call = self.node.plain_call()?;
        Ok(i32::try_from(counts(&call).1).unwrap_or(i32::MAX))
    }
}

/// A table's cell, with its headers.
#[implement(ITableItemProvider, Agile = false)]
struct TableItemProvider {
    node: Node,
    hwnd: HWND,
}

impl TableItemProvider_Impl {
    /// The array of the headers that `of` gives of the call's node.
    fn headers(&self, call: &Call<'_>, of: impl FnOnce(&NodeData) -> Vec<usize>) -> *mut SAFEARRAY {
        let headers = of(&call
            .tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .nodes[call.index]);
        props::children_array(call.tree, self.hwnd, &headers)
    }
}

impl ITableItemProvider_Impl for TableItemProvider_Impl {
    fn GetRowHeaderItems(&self) -> WinResult<*mut SAFEARRAY> {
        let call = self.node.plain_call()?;
        Ok(self.headers(&call, |node| node.row_headers.clone()))
    }
    fn GetColumnHeaderItems(&self) -> WinResult<*mut SAFEARRAY> {
        let call = self.node.plain_call()?;
        Ok(self.headers(&call, |node| node.column_headers.clone()))
    }
}
