//! The window's overlays and its part of their choice, as
//! `NVDAObjects/window/__init__.py` holds them (`Window.findOverlayClasses`,
//! 123 to 151), which MSAA reaches only for its window's client object
//! (`IAccessible/__init__.py` 761 to 771): the window's own object, its
//! scroll bars and its caret share its class.

use super::behaviours::{Behaviours, Is};
use crate::features::announcement::{Name, Presented};

/// The window's choice for any control: the desktop window, whatever reads
/// it (138 to 139). `window_class` is the class it is seen as.
// TODO(port): a UI Automation window element's (`UIA/__init__.py` 1493
// to 1506), as of a `REComboBox20W` window with no text pattern.
pub(super) fn choose(window_class: Option<&str>, chosen: &mut Behaviours) {
    if window_class == Some(crate::machinery::thing::DESKTOP_CLASS) {
        chosen.add(Is::Desktop);
    }
}

/// The window's choice for a client object, which MSAA hands it
/// ([`iaccessible`](super::iaccessible)). `window_class` is the class it is seen as.
/// `Edit`, `RichEdit`, `RichEdit20` and `RICHEDIT50W` are read only through
/// MSAA, by the built-in rule `windows-read-by-msaa`.
// TODO(port): `Scintilla`, `AkelEdit` and `EXCEL7`; a windowless rich edit's
// `Edit` (`IAccessible/__init__.py` 736 to 750); and for a window whose caret
// blinks, `UnidentifiedEdit` or, with no lines, `DisplayModelEditableText` (138 to
// 148), which the focus's `FocusAloneRead::window_line_count` tells apart and nothing
// uses yet: the readers read by an edit control's messages only a window whose class
// is `Edit`, so its text comes with the text phase, and drawn text with the
// display model.
pub(super) fn choose_client(window_class: Option<&str>, chosen: &mut Behaviours) {
    if matches!(
        window_class,
        Some("Edit" | "RichEdit" | "RichEdit20" | "REComboBox20W" | "RICHEDIT50W")
    ) {
        // `Edit`, `RichEdit`, `RichEdit20` and `RichEdit50`, each an
        // `EditableTextWithAutoSelectDetection` (`window/edit.py` 1037 to
        // 1113).
        chosen.add(Is::EditableText);
        chosen.add(Is::SelectionDetected);
    }
}

/// NVDA's `Desktop._get_name` (409 to 413), its translated "Desktop".
pub(super) fn desktop(presented: &mut Presented) {
    let name = Name::message(verbatim_model::Message::Desktop);
    presented.set_name(Some(name));
}
