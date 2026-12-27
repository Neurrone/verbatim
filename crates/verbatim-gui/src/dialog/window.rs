//! What the C++ layer builds the settings dialog from: its pages with their words
//! looked up, each control's state, and the words of what went wrong.

use verbatim_config::dialog::{PageId, Words};
use verbatim_config::pages::{Control, Kind, Page, Question};
use verbatim_log::{self as log, Category};

use super::{Asker, Failure, View};
use crate::bridge::ffi;
use crate::plan::accessible_name;

/// `words` as they are shown.
fn text(words: &Words) -> String {
    match words {
        Words::Message(id) => verbatim_i18n::message(id).unwrap_or_else(|| {
            log::defect!(Category::Gui, %id, "the settings dialog names no such message");
            id.clone().into_owned()
        }),
        Words::Text(text) => text.clone(),
    }
}

/// `words`, or nothing where there are none.
fn text_or_none(words: Option<&Words>) -> String {
    words.map_or_else(String::new, text)
}

/// The settings dialog's words beside its pages.
pub(crate) fn frame() -> ffi::DialogFrame {
    ffi::DialogFrame {
        categories_label: verbatim_i18n::t!("settings-categories-label"),
        ok: verbatim_i18n::t!("button-ok"),
        cancel: verbatim_i18n::t!("button-cancel"),
        apply: verbatim_i18n::t!("button-apply"),
    }
}

/// The dialog's title while the category `name` is shown.
pub(crate) fn title(name: &str) -> String {
    verbatim_i18n::t!("settings-title-with-category", category = name)
}

/// The dialog of `pages`, opened at the page `asked` for, with the focus in it, or
/// at the first with the focus on the list where the asker names none
/// ([`PageId::settings`]).
pub(crate) fn dialog(pages: &[Page], asked: &PageId) -> ffi::PagesDialog {
    let found = pages.iter().position(|page| page.id == *asked);
    if found.is_none() && *asked != PageId::settings() {
        log::defect!(
            Category::Gui,
            ?asked,
            "the settings dialog has no such page"
        );
    }
    ffi::PagesDialog {
        frame: frame(),
        pages: pages.iter().map(page).collect(),
        first: found.unwrap_or(0),
        focus_page: found.is_some(),
    }
}

fn page(page: &Page) -> ffi::DialogPage {
    let name = text(&page.title);
    ffi::DialogPage {
        title: title(&name),
        name,
        about: text_or_none(page.about.as_ref()),
        controls: page.controls.iter().map(control).collect(),
    }
}

fn control(control: &Control) -> ffi::DialogControl {
    let label = text(&control.label);
    let (kind, options, (least, most)) = match &control.kind {
        Kind::Check => (ffi::ControlKind::Toggle, Vec::new(), (0, 1)),
        Kind::Choice(options) => {
            let labels: Vec<String> = options.iter().map(|option| text(&option.label)).collect();
            (ffi::ControlKind::Choice, labels, (0, 0))
        }
        Kind::Number { least, most } => (ffi::ControlKind::Slider, Vec::new(), (*least, *most)),
    };
    ffi::DialogControl {
        kind,
        name: accessible_name(&label),
        label,
        explains: text_or_none(control.explains.as_ref()),
        options,
        least,
        most,
    }
}

/// `view` as the C++ layer takes it.
pub(crate) fn view(view: View) -> ffi::ControlView {
    ffi::ControlView {
        has_position: view.position.is_some(),
        position: view.position.unwrap_or(0),
        available: view.available,
    }
}

/// The box that asks `question`: its title and its text.
pub(crate) fn question_box(question: &Question) -> (String, String) {
    (text(&question.title), text(&question.text))
}

/// The box that tells of `failure`: its title, its text and what it is over.
pub(crate) fn failure_box(failure: &Failure) -> (String, String, ffi::BoxOver) {
    let title = verbatim_i18n::t!("settings-not-saved-title");
    match failure {
        Failure::NotTaken(labels) => {
            // Without the colon a label ends in, as NVDA names a control in such
            // a box (`nvda/source/gui/settingsDialogs.py`, `AudioPanel.isValid`).
            let names = labels.iter().map(|label| {
                let name = accessible_name(&text(label));
                name.strip_suffix(':').map_or(name.clone(), str::to_owned)
            });
            let names = names.collect::<Vec<_>>().join(", ");
            let text = verbatim_i18n::t!("settings-not-taken", settings = names);
            (title, text, ffi::BoxOver::Settings)
        }
        Failure::NotSaved(asker) => {
            let over = match asker {
                Asker::Open => ffi::BoxOver::Settings,
                Asker::Closed => ffi::BoxOver::Frame,
            };
            (title, verbatim_i18n::t!("settings-not-saved"), over)
        }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_config::pages::pages;
    use verbatim_test_log::logged;

    use super::*;

    /// Each word of each page is a message that exists, or building the dialog
    /// would log a defect.
    #[test]
    fn every_message_of_the_pages_is_there() {
        let (dialog, lines) = logged(|| dialog(&pages(), &PageId::audio()));
        assert_eq!(lines.len(), 0, "{lines:?}");
        assert_eq!((dialog.first, dialog.focus_page), (1, true));
        assert_eq!(dialog.pages[1].title, "Verbatim Settings: Audio");
        assert_eq!(dialog.pages[0].controls[1].name, "Logging level:");
    }

    #[test]
    fn a_message_that_is_not_there_is_a_defect() {
        let mut pages = pages();
        pages[0].title = Words::Message("no-such-message".into());
        let (_, lines) = logged(|| dialog(&pages, &PageId::general()));
        assert_eq!(
            verbatim_test_log::kinds(&lines),
            [verbatim_log::LineKind::Defect]
        );
    }

    #[test]
    fn the_menu_opens_the_first_page_with_the_focus_on_the_list() {
        let (dialog, lines) = logged(|| dialog(&pages(), &PageId::settings()));
        assert_eq!((dialog.first, dialog.focus_page), (0, false));
        assert_eq!(lines.len(), 0);
    }

    /// NVDA's words (`nvda/source/gui/settingsDialogs.py`, `_confirmLogLevelChange`).
    #[test]
    fn the_question_before_a_log_level_is_nvdas() {
        let general = pages().remove(0);
        let mut asked = general.controls.into_iter().filter_map(|one| one.asks);
        let question = asked.next().expect("the log level asks");
        let ((title, text), lines) = logged(|| question_box(&question));
        assert_eq!(lines.len(), 0, "{lines:?}");
        assert_eq!(title, "Warning");
        assert_eq!(
            text,
            "Setting the logging level above info may record sensitive information such as \
             typed input, speech output, or other private data in the log. Only enable higher \
             logging levels temporarily while troubleshooting. Do you want to continue?"
        );
    }

    #[test]
    fn a_refusal_names_each_control_without_its_mnemonic() {
        let general = pages().remove(0);
        let labels = general.controls.into_iter().map(|one| one.label);
        let labels = labels.collect();
        let (title, text, _) = failure_box(&Failure::NotTaken(labels));
        assert_eq!(title, "Error");
        // Fluent marks what it puts in, for text of either direction.
        let text = text.replace(['\u{2068}', '\u{2069}'], "");
        assert_eq!(
            text,
            "Nothing was saved, since these settings could not be changed: \
             Play sounds when starting or exiting Verbatim, Logging level"
        );
    }
}
