//! UI Automation's overlays and its part of their choice, as
//! `NVDAObjects/UIA/__init__.py` holds them: which behaviours an element
//! takes (`findOverlayClasses`, 1221 to 1497), its override of how an
//! ancestor is presented, and its handler of a notification.

use verbatim_model::{NotificationProcessing, Role, State};

use super::behaviours::{Behaviours, ClassRead, Is};
use crate::features::announcement::Presented;
use crate::features::announcement::focus_text::text_or_blank;
use crate::features::announcement::presentation::Presentation;
use crate::machinery::commands_and_events::event_data::{Notification, On, SpokenIn};
use crate::machinery::commands_and_events::events::{Ended, Verdict};
use crate::machinery::cx::Cx;

/// `event_UIA_notification`, 2528 to 2557: the text of a notification of the program
/// that has the focus, or of one that a rule takes from any source. One marked "most
/// recent" stops earlier speech, which during say-all ends the reading.
// TODO(port): during say-all NVDA says that one at once and reads on
// (`docs/roadmap/review.md`, "An interrupting priority that resumes").
#[expect(clippy::missing_errors_doc, reason = "it never fails")]
pub async fn notification(cx: &mut Cx, _on: &On, told: &Notification) -> Result<Verdict, Ended> {
    if told.text().is_empty() || !cx.read_for(SpokenIn::has_focus, told.spoken_in()) {
        return Ok(Verdict::Pass);
    }
    match told.processing() {
        NotificationProcessing::ImportantMostRecent | NotificationProcessing::MostRecent => {
            cx.stop_all_speech();
        }
        NotificationProcessing::ImportantAll
        | NotificationProcessing::All
        | NotificationProcessing::CurrentThenMostRecent => {}
    }
    cx.say([text_or_blank(told.text())]);
    Ok(Verdict::Pass)
}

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
    // TODO(port): `XamlEditableText` and `WpfTextView` (1486 to 1490).
    let navigable = read.role().is_some_and(Role::has_navigable_text);
    if read.text_pattern() == Some(true) && (navigable || read.text_can_be_selected()) {
        chosen.add(Is::EditableText);
        // TODO(port): the classes that take text change events
        // (`UIAHandler/__init__.py` 778 to 799), which Core does not follow.
        if !read.takes_text_changes() {
            chosen.add(Is::SelectionDetected);
        }
    }
    // The dialog role is chosen with MSAA's, by role (1407 to 1417,
    // `control_behaviours::behaviours`).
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

/// `SuggestionListItem`'s role (2891), and the states NVDA's `_get_states`
/// makes by it (2000 to 2080), from those the reader made by the control's own:
/// a toggle button's pressed is checked, and a radio button's checked is
/// selected. A check box that has no `Toggle` pattern, which UI Automation
/// requires of one, would be taken as not checked.
pub(super) fn suggestion_item(presented: &mut Presented) {
    let mut states = presented.states();
    let own: &[(State, State)] = if presented.role() == Role::ToggleButton {
        &[
            (State::Pressed, State::Checked),
            (State::HalfPressed, State::Mixed),
        ]
    } else if presented.role() == Role::RadioButton {
        &[
            (State::Checkable, State::Selectable),
            (State::Checked, State::Selected),
        ]
    } else {
        &[]
    };
    for (from, to) in own {
        if states.contains(*from) {
            states.remove(*from);
            states.insert(*to);
        }
    }
    if matches!(presented.role(), Role::ToggleButton | Role::CheckBox) {
        states.insert(State::Checkable);
    }
    presented.set_role(Role::ListItem);
    presented.set_states(states);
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
