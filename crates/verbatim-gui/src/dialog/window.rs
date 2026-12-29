//! What the C++ layer builds the settings dialog from: its pages with their words
//! looked up, each control's state, and the words of what went wrong.

use verbatim_config::dialog::{PageId, SaveFailure, Shown, Words};
use verbatim_config::pages::{Control, Kind, Page, Part, Question};
use verbatim_log::{self as log, Category};

use super::{DevicesShown, Failure, Lists, SelectView, View, options};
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
/// ([`PageId::settings`]). A list of Core's is as `shown`.
pub(crate) fn dialog(pages: &[Page], asked: &PageId, shown: &Shown) -> ffi::PagesDialog {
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
        pages: pages.iter().map(|one| page(one, shown)).collect(),
        first: found.unwrap_or(0),
        focus_page: found.is_some(),
    }
}

fn page(page: &Page, shown: &Shown) -> ffi::DialogPage {
    let name = text(&page.title);
    let parts = page.parts.iter();
    ffi::DialogPage {
        title: title(&name),
        name,
        about: text_or_none(page.about.as_ref()),
        lists_devices: page
            .controls()
            .any(|one| matches!(one.kind, Kind::AudioDevices { .. })),
        parts: parts.map(|one| part(one, &shown.choices)).collect(),
    }
}

fn part(part: &Part, lists: &Lists) -> ffi::DialogPart {
    let (kind, title) = match part {
        Part::Controls(_) => (ffi::PartKind::Controls, String::new()),
        Part::Group { title, .. } => (ffi::PartKind::Group, text(title)),
        Part::CheckList(list) => (ffi::PartKind::CheckList, text(&list.label)),
        Part::OfSynthesizer => (ffi::PartKind::OfSynthesizer, String::new()),
    };
    let controls = part.controls();
    ffi::DialogPart {
        kind,
        title,
        controls: controls.iter().map(|one| control(one, lists)).collect(),
    }
}

/// Select Synthesizer as `page` describes it, with the list `shown`.
pub(crate) fn select(page: &Page, shown: &Shown) -> ffi::SelectDialog {
    let list = page.controls().next();
    ffi::SelectDialog {
        title: text(&page.title),
        label: text_or_none(list.map(|list| &list.label)),
        options: list.map_or_else(Vec::new, |list| labels(list, &shown.choices)),
        switching: verbatim_i18n::t!("select-synth-switching"),
        ok: verbatim_i18n::t!("button-ok"),
        cancel: verbatim_i18n::t!("button-cancel"),
    }
}

/// `view` as the C++ layer takes it.
pub(crate) fn select_view(view: SelectView) -> ffi::SelectView {
    ffi::SelectView {
        has_position: view.position.is_some(),
        position: view.position.unwrap_or(0),
        switching: view.switching,
    }
}

/// What `control` has to choose from, as it is shown.
fn labels(control: &Control, lists: &Lists) -> Vec<String> {
    let options = options(control, lists).iter();
    options.map(|option| text(&option.label)).collect()
}

/// `one` with its words, its list among `lists` where Core has it.
pub(crate) fn control(one: &Control, lists: &Lists) -> ffi::DialogControl {
    let label = text(&one.label);
    let made = |kind| ffi::DialogControl {
        kind,
        name: accessible_name(&label),
        label: label.clone(),
        explains: text_or_none(one.explains.as_ref()),
        options: labels(one, lists),
        button: String::new(),
        least: 0,
        most: 0,
        step: 0,
        large_step: 0,
    };
    match &one.kind {
        Kind::Check => made(ffi::ControlKind::Toggle),
        Kind::Choice(_) | Kind::ListOfCore => made(ffi::ControlKind::Choice),
        Kind::AudioDevices { .. } => made(ffi::ControlKind::AudioDevices),
        Kind::Named { change, enter: _ } => ffi::DialogControl {
            button: text(change),
            ..made(ffi::ControlKind::Named)
        },
        Kind::Number {
            least,
            most,
            step,
            large_step,
        } => ffi::DialogControl {
            least: *least,
            most: *most,
            step: *step,
            large_step: *large_step,
            ..made(ffi::ControlKind::Slider)
        },
        Kind::Typed { least, most } => ffi::DialogControl {
            least: *least,
            most: *most,
            ..made(ffi::ControlKind::Typed)
        },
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

/// `shown` as the C++ layer takes it; nothing where the window has ended meanwhile.
pub(crate) fn devices(shown: Option<DevicesShown>) -> ffi::DevicesShown {
    let (names, not_listed) = match shown {
        Some(DevicesShown::Listed(names)) => (names.iter().map(text).collect(), String::new()),
        Some(DevicesShown::NotListed(why)) => (Vec::new(), text(&why)),
        None => (Vec::new(), String::new()),
    };
    ffi::DevicesShown { names, not_listed }
}

/// The box that asks `question`: its title and its text.
pub(crate) fn question_box(question: &Question) -> (String, String) {
    (text(&question.title), text(&question.text))
}

/// The box that tells of `failure`.
pub(crate) fn failure_box(failure: &Failure) -> ffi::FailureBox {
    let not_saved = || verbatim_i18n::t!("settings-not-saved-title");
    let device_error = || verbatim_i18n::t!("audio-device-error-title");
    let (title, text, warning) = match failure {
        Failure::NotTaken(labels) => {
            // Without the colon a label ends in, as NVDA names a control in such
            // a box (`nvda/source/gui/settingsDialogs.py`, `AudioPanel.isValid`).
            let names = labels.iter().map(|label| {
                let name = accessible_name(&text(label));
                name.strip_suffix(':').map_or(name.clone(), str::to_owned)
            });
            let names = names.collect::<Vec<_>>().join(", ");
            let text = verbatim_i18n::t!("settings-not-taken", settings = names);
            (not_saved(), text, false)
        }
        // NVDA's box (`nvda/source/gui/settingsDialogs.py`,
        // `SettingsPanel._validationErrorMessageBox`).
        Failure::AgainstRule { rule, page, list } => {
            let (page, list) = (text(page), accessible_name(&text(list)));
            let category = verbatim_i18n::t!("settings-invalid-category", category = page);
            let option = verbatim_i18n::t!("settings-invalid-option", option = list);
            let text = format!("{}\n\n{category}\n{option}", text(rule));
            let title = verbatim_i18n::t!("settings-invalid-title");
            (title, text, false)
        }
        // NVDA's `_synthWarningDialog` (`nvda/source/gui/settingsDialogs.py`), whose
        // box is a warning.
        Failure::CouldNotStart(name) => {
            let text = verbatim_i18n::t!("synth-error", name = text(name));
            (verbatim_i18n::t!("synth-error-title"), text, true)
        }
        Failure::DeviceNotOpened => {
            let text = verbatim_i18n::t!("audio-device-not-opened");
            (device_error(), text, false)
        }
        Failure::DeviceStillChanging => {
            let text = verbatim_i18n::t!("audio-device-still-changing");
            (device_error(), text, false)
        }
        Failure::NotSaved => {
            let text = verbatim_i18n::t!("settings-not-saved");
            (not_saved(), text, false)
        }
        // NVDA's two texts by the cause (`nvda/source/gui/__init__.py` 246 to 262).
        Failure::ConfigurationNotSaved(why) => {
            let text = match why {
                SaveFailure::Denied => verbatim_i18n::t!("settings-not-saved"),
                SaveFailure::Other => verbatim_i18n::t!("settings-not-saved-see-log"),
            };
            (not_saved(), text, false)
        }
        // NVDA's box, a warning (`nvda/source/core.py` 156 to 169).
        Failure::SettingsFileFailed => {
            let title = verbatim_i18n::t!("settings-file-failed-title");
            let text = [
                verbatim_i18n::t!("settings-file-failed"),
                verbatim_i18n::t!("settings-file-failed-log"),
            ];
            let text = text.join("\n");
            (title, text, true)
        }
    };
    ffi::FailureBox {
        title,
        text,
        warning,
    }
}

#[cfg(test)]
mod tests {
    use verbatim_config::dialog::{Choice, SettingAt};
    use verbatim_config::pages::{pages, select_synthesizer};
    use verbatim_model::synth::SynthId;
    use verbatim_test_log::logged;

    use super::*;

    fn espeak_pages() -> Vec<Page> {
        pages(&SynthId::new("espeak"))
    }

    /// What Core shows of a window whose controls have no list of Core's.
    const fn nothing() -> Shown {
        Shown {
            values: Vec::new(),
            choices: Vec::new(),
            synthesizer: None,
        }
    }

    /// Each word of Select Synthesizer is a message that exists, and its list is
    /// Core's, called as Core calls each.
    #[test]
    fn select_synthesizer_has_cores_list() {
        let page = select_synthesizer();
        let choice = |value: &str, label| Choice {
            value: value.to_owned(),
            label,
        };
        let list = vec![
            choice("espeak", Words::Message("synth-name-espeak".into())),
            choice("gone", Words::Text("gone".to_owned())),
        ];
        let shown = Shown {
            choices: vec![(SettingAt::synthesizer(), list)],
            ..nothing()
        };
        let (dialog, lines) = logged(|| select(&page, &shown));
        assert_eq!(lines.len(), 0, "{lines:?}");
        assert_eq!(dialog.title, "Select Synthesizer");
        assert_eq!(dialog.label, "&Synthesizer:");
        assert_eq!(dialog.options, ["eSpeak NG", "gone"]);
        let (_, lines) = logged(|| select(&page, &nothing()));
        let defect = [verbatim_log::LineKind::Defect];
        assert_eq!(verbatim_test_log::kinds(&lines), defect);
    }

    /// The title, text and icon of the box for each failure, a warning or an error, in
    /// NVDA's words where it has the box: `nvda/source/core.py` 156 to 169,
    /// `nvda/source/gui/__init__.py` 246 to 262, and `_synthWarningDialog` and
    /// `KeyboardSettingsPanel.isValid` of `nvda/source/gui/settingsDialogs.py`. A device's
    /// say that the original choice remains (Dickson, 2026-12-28). A refusal names each
    /// control without its mnemonic.
    #[test]
    fn each_failure_has_its_box() {
        let pages = espeak_pages();
        let Part::CheckList(list) = &pages[3].parts[1] else {
            panic!("not the list");
        };
        let no_key = Failure::AgainstRule {
            rule: list.rule.clone(),
            page: pages[3].title.clone(),
            list: list.label.clone(),
        };
        let labels = ["general-start-and-exit-sounds", "general-log-level"];
        let labels = labels.map(|label| Words::Message(label.into()));
        let read_only = "Could not save configuration - probably read only file system";
        for (failure, title, text, warning) in [
            (
                Failure::SettingsFileFailed,
                "Configuration File Error",
                "Your configuration file contains errors. Your configuration has been reset \
                 to factory defaults.\nMore details about the errors can be found in the log \
                 file.",
                true,
            ),
            (
                Failure::ConfigurationNotSaved(SaveFailure::Denied),
                "Error",
                read_only,
                false,
            ),
            (Failure::NotSaved, "Error", read_only, false),
            (
                Failure::ConfigurationNotSaved(SaveFailure::Other),
                "Error",
                "Could not save configuration; see the log for more details.",
                false,
            ),
            (
                Failure::CouldNotStart(Words::Message("synth-name-onecore".into())),
                "Synthesizer Error",
                "Could not load the Windows OneCore voices synthesizer.",
                true,
            ),
            (
                Failure::DeviceNotOpened,
                "Audio Device Error",
                "Switching to another output device failed, because the audio device could \
                 not be opened. The original choice remains.",
                false,
            ),
            (
                Failure::DeviceStillChanging,
                "Audio Device Error",
                "The output device could not be changed, because an earlier change of it has \
                 not ended.",
                false,
            ),
            (
                no_key,
                "Invalid configuration",
                "At least one key must be used as the Verbatim key.\n\nCategory: \
                 \"Keyboard\"\nOption: \"Select Verbatim Modifier Keys\"",
                false,
            ),
            (
                Failure::NotTaken(labels.into()),
                "Error",
                "Nothing was saved, since these settings could not be changed: Play sounds \
                 when starting or exiting Verbatim, Logging level",
                false,
            ),
        ] {
            let shown = failure_box(&failure);
            // Fluent marks what it puts in, for text of either direction.
            let said = shown.text.replace(['\u{2068}', '\u{2069}'], "");
            let told = (shown.title.as_str(), said.as_str(), shown.warning);
            assert_eq!(told, (title, text, warning), "{failure:?}");
        }
    }

    /// Each word of each page is a message that exists, or building the dialog
    /// would log a defect.
    #[test]
    fn every_message_of_the_pages_is_there() {
        let espeak = Choice {
            value: "espeak".to_owned(),
            label: Words::Message("synth-name-espeak".into()),
        };
        let shown = Shown {
            choices: vec![(SettingAt::synthesizer(), vec![espeak])],
            ..nothing()
        };
        let (dialog, lines) = logged(|| dialog(&espeak_pages(), &PageId::audio(), &shown));
        assert_eq!(lines.len(), 0, "{lines:?}");
        assert_eq!((dialog.first, dialog.focus_page), (2, true));
        assert_eq!(dialog.pages[2].title, "Verbatim Settings: Audio");
        let lists = dialog.pages.iter().map(|page| page.lists_devices);
        assert!(lists.eq([false, false, true, false]));
        assert_eq!(dialog.pages[0].parts[0].controls[1].name, "Logging level:");
        let synthesizer = &dialog.pages[1].parts[0];
        assert_eq!(synthesizer.title, "Synthesizer");
        assert_eq!(synthesizer.controls[0].options, ["eSpeak NG"]);
        assert_eq!(synthesizer.controls[0].button, "C&hange...");
        let keys = &dialog.pages[3].parts[1];
        assert_eq!(keys.kind, ffi::PartKind::CheckList);
        assert_eq!(keys.title, "&Select Verbatim Modifier Keys");
        let names = keys.controls.iter().map(|check| check.name.as_str());
        assert!(names.eq(["caps lock", "numpad insert", "insert"]));
    }

    #[test]
    fn a_message_that_is_not_there_is_a_defect() {
        let mut pages = vec![espeak_pages().remove(0)];
        pages[0].title = Words::Message("no-such-message".into());
        let (_, lines) = logged(|| dialog(&pages, &PageId::general(), &nothing()));
        assert_eq!(
            verbatim_test_log::kinds(&lines),
            [verbatim_log::LineKind::Defect]
        );
    }

    #[test]
    fn the_menu_opens_the_first_page_with_the_focus_on_the_list() {
        let (dialog, lines) =
            logged(|| dialog(&espeak_pages()[..1], &PageId::settings(), &nothing()));
        assert_eq!((dialog.first, dialog.focus_page), (0, false));
        assert_eq!(lines.len(), 0);
    }

    /// NVDA's words (`nvda/source/gui/settingsDialogs.py`, `_confirmLogLevelChange`).
    #[test]
    fn the_question_before_a_log_level_is_nvdas() {
        let general = espeak_pages().remove(0);
        let mut asked = general.controls().filter_map(|one| one.asks.clone());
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
}
