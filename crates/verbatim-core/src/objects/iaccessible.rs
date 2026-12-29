//! MSAA's overlays and its part of their choice, as
//! `NVDAObjects/IAccessible/__init__.py` holds them: which behaviours an
//! MSAA object takes (`findOverlayClasses`, 581 to 777), the generic
//! client's override, and MSAA's overrides of whether an ancestor is
//! presented. Its classes of their own files are its modules, as NVDA's are
//! files of `NVDAObjects/IAccessible/`.

pub mod sys_list_view32;
pub mod sys_tree_view32;
pub(super) mod web;

use verbatim_model::Role;
use verbatim_model::objects::{EventIds, objid};
use verbatim_window_classes as class;

use super::behaviours::{Behaviours, ClassRead, Is};
use super::window;
use crate::features::announcement::Presented;

/// MSAA's `findOverlayClasses` (581 to 777), after UI Automation's and the
/// dialog's by role (`objects::behaviours`). `window_class` is the
/// control's window's class normalized.
// TODO(port): Java, unfocusable containers and IAccessible2 text (582 to
// 595), the rest of the static map, the special cases after it (621 to
// 757) and the window roots (759 to 771).
pub(super) fn choose(read: &ClassRead, window_class: Option<&str>, chosen: &mut Behaviours) {
    // 599 to 619, by `_staticMap` (2840; its entries 2867 and 2868): a Win32
    // tree view's items.
    // NVDA reads a `SysTreeView32` window only through MSAA
    // (`badUIAWindowClassNames`, `UIAHandler/__init__.py` 109 to 112), as
    // `verbatim_window_classes::BAD` has Verbatim read it, so the class names
    // the API.
    if read.window_class().map(class::normalize) == Some("SysTreeView32")
        && matches!(read.role(), Some(Role::TreeItem | Role::MenuItem))
    {
        chosen.add(Is::TreeViewItem);
    }
    // A Win32 list view's items (2862 to 2865 and 2870).
    if window_class == Some("SysListView32")
        && matches!(
            read.role(),
            Some(Role::ListItem | Role::MenuItem | Role::CheckBox)
        )
    {
        chosen.add(Is::ListViewItem);
    }
    // An `MsiDialogCloseClass` window's client object, a dialog (2884).
    // TODO(port): `NUIDialog`'s client (2914), Office's, which is a dialog
    // with the dialog role.
    if is_client(read.msaa()) && window_class == Some("MsiDialogCloseClass") {
        chosen.add(Is::Dialog);
    }
    web::choose(read, window_class, chosen);
    // 761 to 771: the window's classes, for the window's client object
    // that is not `IAccessible2` (765), since `IAccessible2` supersedes the
    // window's own APIs (#3872).
    if is_client(read.msaa()) && !read.is_ia2() {
        window::choose_client(window_class, chosen);
    }
    if *chosen == Behaviours::NONE && is_generic_client(read, window_class) {
        chosen.add(Is::GenericClient);
    }
}

/// Whether NVDA makes the control a `ContentGenericClient` (760 to 777): a
/// client object whose MSAA role is client, with no children, when no other
/// class was chosen. The reader reads the count only of a client object of
/// that role, so a count read is that test. A window class whose rules may
/// give such a client another class, not yet ported, is not one: the static
/// map's client entries (2836 to 2920), the special cases and extra classes
/// by window class (621 to 735), and the window's classes
/// (`window/__init__.py` 123 to 151), so that a client no port judges is
/// never taken for a generic one.
// TODO(port): each of these classes, in its phase; and the caret's
// `UnidentifiedEdit` and `DisplayModelEditableText` (`window/__init__.py`
// 140 to 148), which a client with a blinking caret takes (`window::choose_client`).
fn is_generic_client(read: &ClassRead, window_class: Option<&str>) -> bool {
    /// The window classes the static map gives a client object a class.
    const MAPPED: [&str; 25] = [
        "ReBarWindow32",
        "TRxRichEdit",
        "TRichView",
        "TRichViewEdit",
        "TTntDrawGrid.UnicodeClass",
        "TWizardForm",
        "SysLink",
        "TGroupBox",
        "TFormOptions",
        "TMessageForm",
        "TTabSheet",
        "MsiDialogCloseClass",
        "AcrobatSDIWindow",
        "SysMonthCal32",
        "Scintilla",
        "TScintilla",
        "AkelEditW",
        "AkelEditA",
        "MSOUNISTAT",
        "QWidget",
        "Shell_TrayWnd",
        "Shell DocObject View",
        "listview",
        "NUIDialog",
        "_WwB",
    ];
    /// The window classes NVDA's special cases and the window's classes
    /// may give a client object a class that `choose` does not port. A
    /// `wxWindowNR` client is not among them: its one extra class,
    /// `WxWebView` (`IAccessible/wx.py`), is a web view's, which has a child.
    const SPECIAL: [&str; 12] = [
        "Frame Notification Bar",
        "Microsoft.IME.CandidateWindow.View",
        "Microsoft.IME.UIManager.CandidateWindow.Host",
        "_WwG",
        "_WwN",
        "_WwO",
        "MsoCommandBar",
        "AVL_AVView",
        "FoxitDocWnd",
        "WebViewWindowClass",
        "ConsoleWindowClass",
        "EXCEL7",
    ];
    /// The window class prefixes NVDA's extra classes are chosen by.
    const PREFIXES: [&str; 4] = ["Mozilla", "Internet Explorer_", "Chrome_", "bosa_sdm"];
    let Some(class) = window_class else {
        return false;
    };
    // `mscandui` alone is matched in any case (650).
    let claimed = MAPPED.contains(&class)
        || SPECIAL.contains(&class)
        || PREFIXES.iter().any(|prefix| class.starts_with(prefix))
        || class.to_ascii_lowercase().starts_with("mscandui");
    is_client(read.msaa()) && !read.is_ia2() && read.client_children() == Some(0) && !claimed
}

/// Whether the MSAA object at `msaa` is its window's client object, as
/// NVDA's `event_objectID` is `OBJID_CLIENT` and its `event_childID` 0.
fn is_client(msaa: Option<EventIds>) -> bool {
    msaa.is_some_and(|ids| ids.object == objid::CLIENT && ids.child == 0)
}

/// NVDA's `ContentGenericClient.role` (2291).
pub(super) fn generic_client(presented: &mut Presented) {
    presented.set_role(Some(Role::Unknown));
}

/// MSAA's overrides of `isPresentableFocusAncestor` for the object at `at`
/// with `role`, whose window has a system menu when `system_menu` says so:
/// a top-level client is presented (2095 to 2106) and a window object is
/// not (753 to 754, 2300 to 2306); `None` where neither decides. Verbatim's
/// role map merges MSAA's client and pane into the pane role, so an MSAA
/// pane at the client's place is taken for the client
/// (`docs/parity/focus-announcement.md`, "Entered containers").
///
/// An ancestor with no address of its own (`at` is `None`) was reached by
/// `accParent`, whose object NVDA holds by child 0 and gives that child for an
/// event's (834 to 838), with no object id: never a top-level client, and a
/// window object if its role is.
pub(crate) fn presentable(
    role: Option<Role>,
    at: Option<EventIds>,
    system_menu: bool,
) -> Option<bool> {
    let child = at.map_or(0, |at| at.child);
    let client =
        role == Some(Role::Pane) && at.is_some_and(|at| at.object == objid::CLIENT) && child == 0;
    if client && system_menu {
        return Some(true);
    }
    if role == Some(Role::Window) && child == 0 {
        return Some(false);
    }
    None
}
