//! The task switcher's items: the shown one's, read through UI Automation.

use std::io;
use std::sync::mpsc;
use std::time::Duration;

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTreeWalker,
    TreeScope_Children, UIA_SizeOfSetPropertyId,
};

use super::{FocusHandler, focus_wake, through_uia, until_found};
use crate::protocol::SwitcherItem;

/// Every item of the Alt+Tab switcher's list, read through UI Automation
/// while the switcher is open, in the list's order: its name, its grid row
/// and column, each from one, its position in the list, from one, and the
/// list's size. The switcher's window is in front before its list exists,
/// so the read first waits up to `timeout`, on UI Automation's focus
/// events ([`until_found`]), for the keyboard focus to be an item of the
/// list, an element whose raw-view parent has the automation id
/// `SwitchItemListControl`: the focus Verbatim says the item from. The
/// items, that parent's children, are then read one property at a time:
/// the agent is the harness's own reader, apart from Verbatim's shapes
/// (`books/dev/src/explanation/design/uia-shapes.md`).
///
/// # Errors
///
/// Returns an error if UI Automation cannot be reached, no item of the
/// switcher's list has the focus within `timeout`, or an item reports no
/// row, column or position.
pub fn switcher_items(timeout: Duration) -> io::Result<Vec<SwitcherItem>> {
    through_uia("SwitcherItems", || switcher_items_through_uia(timeout))
}

/// `result`, a UI Automation read that answers a null element when there
/// is none, as `None` then, and any other error reported with its HRESULT
/// and message as `what` failing.
pub(super) fn present<T>(result: windows::core::Result<T>, what: &str) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.code().0 == 0 => Ok(None),
        Err(error) => Err(io::Error::other(format!(
            "{what} failed with {:#010x}: {}",
            error.code().0,
            error.message()
        ))),
    }
}

/// The switcher's list, when the item with the keyboard focus has it as
/// its raw-view parent, found by its automation id
/// `SwitchItemListControl`; otherwise `None`, with `seen` set to what has
/// the focus, for the error if the wait runs out.
fn focused_switcher_list(
    automation: &IUIAutomation,
    walker: &IUIAutomationTreeWalker,
    seen: &mut String,
) -> io::Result<Option<IUIAutomationElement>> {
    // SAFETY: plain COM calls on live interfaces.
    let Some(focus) = present(
        unsafe { automation.GetFocusedElement() },
        "GetFocusedElement",
    )?
    else {
        "nothing".clone_into(seen);
        return Ok(None);
    };
    // SAFETY: as above.
    let name = unsafe { focus.CurrentName() }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let parent = unsafe { walker.GetParentElement(&focus) };
    let Some(parent) = present(parent, "GetParentElement of the focus")? else {
        *seen = format!("{name:?}, with no parent");
        return Ok(None);
    };
    // SAFETY: as above.
    let parent_id = unsafe { parent.CurrentAutomationId() }.map_err(io::Error::other)?;
    if parent_id == "SwitchItemListControl" {
        return Ok(Some(parent));
    }
    *seen = format!("{name:?}, whose parent's automation id is {parent_id:?}");
    Ok(None)
}

/// The most elements [`switcher_raw_view`] describes.
const RAW_VIEW_ELEMENTS: usize = 200;

/// The switcher's window, class `XamlExplorerHostIslandWindow`, and every
/// element under it in the raw view, up to [`RAW_VIEW_ELEMENTS`], one per
/// line, indented by depth, with its control type, name, automation id,
/// class and whether it has the keyboard focus; or why it could not be
/// read. For [`switcher_items`]'s failure, so the failure shows where the
/// list is when no item of it has the focus.
fn switcher_raw_view(automation: &IUIAutomation, walker: &IUIAutomationTreeWalker) -> String {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    use windows::core::w;

    /// Appends `element`'s line and its descendants' to `lines`.
    fn describe(
        walker: &IUIAutomationTreeWalker,
        element: &IUIAutomationElement,
        depth: usize,
        lines: &mut Vec<String>,
    ) {
        /// A property's value, or the error that kept it from being read.
        fn shown<T: std::fmt::Debug>(read: windows::core::Result<T>) -> String {
            read.map_or_else(
                |error| format!("unread ({error})"),
                |value| format!("{value:?}"),
            )
        }
        if lines.len() >= RAW_VIEW_ELEMENTS {
            return;
        }
        // SAFETY: plain COM calls on a live interface, each below.
        let kind = shown(unsafe { element.CurrentControlType() }.map(|kind| kind.0));
        // SAFETY: as above.
        let name = shown(unsafe { element.CurrentName() });
        // SAFETY: as above.
        let id = shown(unsafe { element.CurrentAutomationId() });
        // SAFETY: as above.
        let class = shown(unsafe { element.CurrentClassName() });
        // SAFETY: as above.
        let focused =
            shown(unsafe { element.CurrentHasKeyboardFocus() }.map(windows::core::BOOL::as_bool));
        lines.push(format!(
            "{}type {kind} name {name} id {id} class {class} focused {focused}",
            "  ".repeat(depth)
        ));
        // SAFETY: as above.
        let mut child = unsafe { walker.GetFirstChildElement(element) }.ok();
        while let Some(current) = child {
            if lines.len() >= RAW_VIEW_ELEMENTS {
                return;
            }
            describe(walker, &current, depth + 1, lines);
            // SAFETY: as above.
            child = unsafe { walker.GetNextSiblingElement(&current) }.ok();
        }
    }

    // SAFETY: a class name, no title; answers an error when no top-level
    // window has the class.
    let Ok(window) = (unsafe { FindWindowW(w!("XamlExplorerHostIslandWindow"), None) }) else {
        return "no window of class XamlExplorerHostIslandWindow".to_owned();
    };
    // SAFETY: plain COM call on a live interface.
    let root = match unsafe { automation.ElementFromHandle(window) } {
        Ok(root) => root,
        Err(error) => return format!("its element not read: {error}"),
    };
    let mut lines = Vec::new();
    describe(walker, &root, 0, &mut lines);
    format!("\n{}", lines.join("\n"))
}

/// [`switcher_items`]'s UI Automation calls.
fn switcher_items_through_uia(timeout: Duration) -> io::Result<Vec<SwitcherItem>> {
    use windows::Win32::UI::Accessibility::{
        UIA_GridItemColumnPropertyId, UIA_GridItemRowPropertyId,
        UIA_IsGridItemPatternAvailablePropertyId, UIA_PositionInSetPropertyId,
    };

    // SAFETY: as in `focused_element`.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // SAFETY: as in `focused_element`.
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(io::Error::other)?;
    // SAFETY: plain COM calls on live interfaces.
    let walker = unsafe { automation.RawViewWalker() }.map_err(io::Error::other)?;
    let (sender, wakes) = mpsc::channel();
    let handler = focus_wake::new(sender);
    // SAFETY: as above.
    unsafe { automation.AddFocusChangedEventHandler(None, &handler) }.map_err(io::Error::other)?;
    let registered = FocusHandler {
        automation: &automation,
        handler,
    };
    let mut seen = String::new();
    let list = until_found(
        || focused_switcher_list(&automation, &walker, &mut seen),
        &wakes,
        timeout,
    );
    drop(registered);
    let Some(list) = list? else {
        return Err(io::Error::other(format!(
            "no item of the switcher's list of running applications had the focus within \
             {timeout:?}; the focus was {seen}; the switcher's raw view: {}",
            switcher_raw_view(&automation, &walker)
        )));
    };
    // SAFETY: as above.
    let every = unsafe { automation.CreateTrueCondition() }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let found = unsafe { list.FindAll(TreeScope_Children, &every) }.map_err(io::Error::other)?;
    // SAFETY: as above.
    let length = unsafe { found.Length() }.map_err(io::Error::other)?;
    let mut items = Vec::new();
    for index in 0..length {
        // SAFETY: as above, with an index below the array's length.
        let item = unsafe { found.GetElement(index) }.map_err(io::Error::other)?;
        let number = |property| -> io::Result<i32> {
            // SAFETY: as above.
            let value =
                unsafe { item.GetCurrentPropertyValue(property) }.map_err(io::Error::other)?;
            i32::try_from(&value).map_err(io::Error::other)
        };
        // SAFETY: as above.
        let name = unsafe { item.CurrentName() }.map_err(io::Error::other)?;
        let name = name.to_string();
        // SAFETY: as above.
        let grid =
            unsafe { item.GetCurrentPropertyValue(UIA_IsGridItemPatternAvailablePropertyId) }
                .map_err(io::Error::other)?;
        if !bool::try_from(&grid).unwrap_or(false) {
            return Err(io::Error::other(format!(
                "the switcher's item {name:?} has no grid position"
            )));
        }
        let from_one = |value: i32| {
            u32::try_from(value + 1).map_err(|_| {
                io::Error::other(format!("the switcher's item {name:?} has no grid position"))
            })
        };
        let counted = |value: i32| {
            u32::try_from(value)
                .ok()
                .filter(|&value| value > 0)
                .ok_or_else(|| {
                    io::Error::other(format!(
                        "the switcher's item {name:?} reports no position in its list"
                    ))
                })
        };
        items.push(SwitcherItem {
            row: from_one(number(UIA_GridItemRowPropertyId)?)?,
            column: from_one(number(UIA_GridItemColumnPropertyId)?)?,
            position: counted(number(UIA_PositionInSetPropertyId)?)?,
            set_size: counted(number(UIA_SizeOfSetPropertyId)?)?,
            name,
        });
    }
    Ok(items)
}
