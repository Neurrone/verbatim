//! MSAA's overlays and its part of their choice, as
//! `NVDAObjects/IAccessible/__init__.py` holds them: which behaviours an
//! MSAA object takes (`findOverlayClasses`, 581 to 777), the generic
//! client's override, and MSAA's overrides of whether an ancestor is
//! presented. Its classes of their own files are its modules, as NVDA's are
//! files of `NVDAObjects/IAccessible/`.

pub mod sys_tree_view32;
pub(super) mod web;

use verbatim_model::Role;
use verbatim_model::objects::{CHILDID_SELF, EventIds, objid};
use verbatim_protocol::peer::NodeApi;

use super::behaviours::{Behaviours, ClassRead, Is};
use super::window;
use crate::features::announcement::presentation::Presentation;
use crate::features::announcement::{ObjectKind, Presented};

/// MSAA's `findOverlayClasses` (581 to 777), after UI Automation's and the
/// dialog's by role (`control_behaviours::behaviours`). `window_class` is the
/// class the control's window is seen as.
// TODO(port): Java, unfocusable containers and IAccessible2 text (582 to
// 595), the rest of the static map, the special cases after it (621 to
// 757) and the window roots (759 to 771).
pub(super) fn choose(read: &ClassRead, window_class: Option<&str>, chosen: &mut Behaviours) {
    // 599 to 619, by `_staticMap` (2840; its entry 2867): a Win32 tree view's items. One
    // that says it is a menu's (2868) is one by a built-in rule.
    // NVDA reads a `SysTreeView32` window only through MSAA
    // (`badUIAWindowClassNames`, `UIAHandler/__init__.py` 109 to 112), as a
    // built-in rule has Verbatim read it, so the class names the API.
    if window_class == Some("SysTreeView32") && read.role() == Some(Role::TreeItem) {
        chosen.add(Is::TreeViewItem);
    }
    web::choose(read, window_class, chosen);
    // 761 to 771: the window's classes, for the window's client object
    // that is not `IAccessible2` (765), since `IAccessible2` supersedes the
    // window's own APIs (#3872).
    if is_client(read.msaa()) && !read.is_ia2() {
        window::choose_client(window_class, chosen);
    }
    if is_text(read) && !chosen.has(Is::EditableText) {
        chosen.add(Is::UnportedText);
    }
    if *chosen == Behaviours::NONE && is_generic_client(read, window_class) {
        chosen.add(Is::GenericClient);
    }
}

/// Whether the control is a text read through MSAA: `IAccessible2`'s, by its role or its
/// editable state, as NVDA chooses `EditableTextWithAutoSelectDetection` as it makes the
/// object (595 to 597); and any other of the edit field's role.
fn is_text(read: &ClassRead) -> bool {
    let is_edit = read.role() == Some(Role::EditableText);
    match read.api() {
        NodeApi::Ia2 => is_edit || read.is_editable(),
        NodeApi::Msaa => is_edit,
        NodeApi::Uia | NodeApi::Window => false,
    }
}

/// Whether NVDA makes the control a `ContentGenericClient` (760 to 777): a
/// client object whose MSAA role is client, with no children, when no other
/// class was chosen. The reader reads the count only of a client object of
/// that role, so a count read is that test. One that a rule of an extension gives a
/// behaviour is none either, which is known once the rules are judged
/// ([`changed`](super::behaviours::changed)). A window class for which NVDA may
/// give such a client another class, by neither a rule nor Core yet, is not one: the static
/// map's client entries (2836 to 2920), the special cases and extra classes
/// by window class (621 to 735), and the window's classes
/// (`window/__init__.py` 123 to 151), so that a client no port judges is
/// never taken for a generic one.
// TODO(port): each of these classes, in its phase; and the caret's
// `UnidentifiedEdit` and `DisplayModelEditableText` (`window/__init__.py`
// 140 to 148), which a client with a blinking caret takes (`window::choose_client`).
fn is_generic_client(read: &ClassRead, window_class: Option<&str>) -> bool {
    /// The window classes the static map gives a client object a class, but those that a
    /// built-in rule gives the same behaviour.
    const MAPPED: [&str; 19] = [
        "ReBarWindow32",
        "TRxRichEdit",
        "TRichView",
        "TRichViewEdit",
        "TTntDrawGrid.UnicodeClass",
        "SysLink",
        "TGroupBox",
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
    msaa.is_some_and(|ids| ids.object == objid::CLIENT && ids.child == CHILDID_SELF)
}

/// NVDA's `ContentGenericClient.role` (2291).
pub(super) fn generic_client(presented: &mut Presented) {
    presented.set_role(Role::Unknown);
}

/// MSAA's overrides of `presentationType` for the object that the application gave `role`
/// at `at`, whose window has a system menu when `system_menu` says so, and which is
/// `found` without them: a title bar is layout, seen or not (2778 to 2781), a generic
/// client is content (2288 to 2290), and a window's own object, if it is seen, is content
/// by its system menu alone, whatever its name (752 to 754, 2315 to 2323).
// TODO(port): `ListviewPane` (2800 to 2805), with its role and its drawn text.
pub(crate) fn presentation(
    found: Presentation,
    (role, at): (Option<Role>, Option<EventIds>),
    system_menu: bool,
    kind: ObjectKind,
) -> Presentation {
    let whole = at.filter(|at| at.child == CHILDID_SELF);
    match whole.map(|at| at.object) {
        Some(objid::TITLEBAR) => Presentation::Layout,
        Some(objid::WINDOW) if role == Some(Role::Window) => match found {
            Presentation::Unavailable => Presentation::Unavailable,
            Presentation::Layout | Presentation::Content if system_menu => Presentation::Content,
            Presentation::Layout | Presentation::Content => Presentation::Layout,
        },
        _ if kind == ObjectKind::GenericClient => Presentation::Content,
        _ => found,
    }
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
    let client = role == Some(Role::Pane)
        && at.is_some_and(|at| at.object == objid::CLIENT)
        && child == CHILDID_SELF;
    if client && system_menu {
        return Some(true);
    }
    if role == Some(Role::Window) && child == CHILDID_SELF {
        return Some(false);
    }
    None
}
