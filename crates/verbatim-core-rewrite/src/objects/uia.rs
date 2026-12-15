//! UI Automation's overlays and its part of their choice, as
//! `NVDAObjects/UIA/__init__.py` holds them: which behaviours an element
//! takes (`findOverlayClasses`, 1221 to 1497), and its override of how an
//! ancestor is presented.

use verbatim_model::Role;

use super::behaviours::{Behaviours, ClassRead, Is};
use crate::features::announcement::presentation::Presentation;

/// UI Automation's `findOverlayClasses` (1222 to 1480).
// TODO(port): every predicate before editable text: placeholder menu
// items, WPF rows, Excel, Word, toasts, tool tips, Edge, Chromium, PDFs,
// DevExpress, progress bars, Control Panel links, column headers, menu
// items, combo boxes, list items, search fields, suggestions,
// Visual Studio, consoles, terminals and list views.
pub(super) fn choose(read: &ClassRead, chosen: &mut Behaviours) {
    // 1481 to 1491: a text pattern, and text that is navigable or can be
    // selected. Only UI Automation answers whether a control has a text
    // pattern.
    // TODO(port): `XamlEditableText` and `WpfTextView` (1486 to 1490), and a
    // pattern whose `SupportedTextSelection` is not none (1484).
    if read.text_pattern() == Some(true) && navigable(read.role()) {
        chosen.add(Is::EditableText);
    }
    // The dialog role is chosen with MSAA's, by role (1407 to 1417,
    // `objects::behaviours`).
}

/// Whether text with this role is navigable, NVDA's `_hasNavigableText` for
/// a control with a text pattern (`NVDAObjects/__init__.py` 1590 to 1603).
// TODO(port): the editable state (1599), which Verbatim's states do not
// carry.
const fn navigable(role: Option<Role>) -> bool {
    matches!(
        role,
        Some(Role::EditableText | Role::Terminal | Role::Document)
    )
}

/// UI Automation's override of `presentationType` (2121 to 2128): content
/// that UI Automation does not count both a control and a content element
/// is layout.
pub(crate) fn presentation(found: Presentation, content: bool) -> Presentation {
    if found == Presentation::Content && !content {
        Presentation::Layout
    } else {
        found
    }
}
