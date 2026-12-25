//! UI Automation's overlays and its part of their choice, as
//! `NVDAObjects/UIA/__init__.py` holds them: which behaviours an element
//! takes (`findOverlayClasses`, 1221 to 1497), and its override of how an
//! ancestor is presented.

use verbatim_model::{Role, State};
use verbatim_protocol::peer::NodeApi;

use super::behaviours::{Behaviours, ClassRead, Is};
use crate::features::announcement::Presented;
use crate::features::announcement::presentation::Presentation;

/// UI Automation's `findOverlayClasses` (1222 to 1480).
// TODO(port): every predicate before editable text: placeholder menu
// items, WPF rows, Excel, Word, toasts, tool tips, Edge, Chromium, PDFs,
// DevExpress, progress bars, Control Panel links, column headers, menu
// items, combo boxes, list items, search fields, suggestions lists,
// Visual Studio, consoles, terminals and list views.
pub(super) fn choose(read: &ClassRead, chosen: &mut Behaviours) {
    // 1481 to 1491: a text pattern, and text that is navigable or can be
    // selected. Only UI Automation answers whether a control has a text
    // pattern.
    // TODO(port): `XamlEditableText` and `WpfTextView` (1486 to 1490), and a
    // pattern whose `SupportedTextSelection` is not none (1484).
    if read.text_pattern() == Some(true) && navigable(read.role()) {
        chosen.add(Is::EditableText);
        // TODO(port): the classes that take text change events
        // (`UIAHandler/__init__.py` 778 to 799), which Core does not follow.
        if !read.takes_text_changes() {
            chosen.add(Is::SelectionDetected);
        }
    }
    // The dialog role is chosen with MSAA's, by role (1407 to 1417,
    // `objects::behaviours`).
    if is_suggestion(read) {
        chosen.add(Is::SuggestionItem);
    }
}

/// Whether NVDA chooses `SuggestionListItem` (1425 to 1442): by the automation id
/// of the parent in the raw view, in any case. A dialog is one still, since
/// NVDA's `Dialog`, chosen before it, gives its own role (2808). A parent not
/// read makes no suggestion, as NVDA passes over its failed read: a focus whose
/// walk ended before its parent is said with its own role.
fn is_suggestion(read: &ClassRead) -> bool {
    let id = read.parent_automation_id().map(str::to_lowercase);
    matches!(id.as_deref(), Some("suggestionslist" | "contextmenu"))
        && read.role() != Some(Role::Dialog)
}

/// The value of a control read through `api`, whose class name is `class`: none
/// for an item of File Explorer's items view, whose value is its name again
/// (NVDA's `UIItem`, 2670 to 2695), until the rule `items-view-value-uia` does
/// it.
pub(crate) fn value_of<E>(
    api: NodeApi,
    class: Option<&str>,
    value: Result<Option<String>, E>,
) -> Result<Option<String>, E> {
    if api == NodeApi::Uia && class == Some("UIItem") {
        return value.map(|_| None);
    }
    value
}

/// `SuggestionListItem`'s role (2891), and the states NVDA's `_get_states`
/// makes by it (2000 to 2080), from those the reader made by the control's own:
/// a toggle button's pressed is checked, and a radio button's checked is
/// selected. A check box that has no `Toggle` pattern, which UI Automation
/// requires of one, would be taken as not checked.
pub(super) fn suggestion_item(presented: &mut Presented) {
    let mut states = presented.states();
    let own: &[(State, State)] = match presented.role() {
        Some(Role::ToggleButton) => &[
            (State::Pressed, State::Checked),
            (State::HalfPressed, State::Mixed),
        ],
        Some(Role::RadioButton) => &[
            (State::Checkable, State::Selectable),
            (State::Checked, State::Selected),
        ],
        _ => &[],
    };
    for (from, to) in own {
        if states.contains(*from) {
            states.remove(*from);
            states.insert(*to);
        }
    }
    if matches!(presented.role(), Some(Role::ToggleButton | Role::CheckBox)) {
        states.insert(State::Checkable);
    }
    presented.set_role(Some(Role::ListItem));
    presented.set_states(states);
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
