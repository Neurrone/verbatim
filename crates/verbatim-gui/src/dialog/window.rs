//! What the C++ layer builds the settings dialog from: its pages with their words
//! looked up, each control's state, and the words of what went wrong.

use verbatim_log::{self as log, Category};
use verbatim_settings::dialog::{PageId, SaveFailure, Shown, Words};
use verbatim_settings::pages::{Control, Kind, Page, Part, Question};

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
    let explains = match part {
        Part::CheckList(list) => list.explains.as_ref(),
        Part::Controls(_) | Part::Group { .. } | Part::OfSynthesizer => None,
    };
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
        explains: text_or_none(explains),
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
        Kind::Check | Kind::SkipEffects => made(ffi::ControlKind::Toggle),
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
        has_position: view.position().is_some(),
        position: view.position().unwrap_or(0),
        available: matches!(view, View::Available(_)),
        shown: !matches!(view, View::Hidden(_)),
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
    use verbatim_model::synth::SynthId;
    use verbatim_settings::dialog::{Choice, SettingAt};
    use verbatim_settings::pages::{CheckList, pages, select_synthesizer};
    use verbatim_test_log::logged;

    use super::*;

    fn espeak_pages() -> Vec<Page> {
        pages(&SynthId::new("espeak"))
    }

    /// Where the page `id` is among `pages`.
    fn place(pages: &[Page], id: &PageId) -> usize {
        let place = pages.iter().position(|page| page.id == *id);
        place.expect("one of them")
    }

    /// The keyboard page's list of keys.
    fn list_of_keys(pages: &[Page]) -> &CheckList {
        let mut parts = pages[place(pages, &PageId::keyboard())].parts.iter();
        let list = parts.find_map(|part| match part {
            Part::CheckList(list) => Some(list),
            _ => None,
        });
        list.expect("the keyboard page has the list of keys")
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
        assert_eq!(dialog.options, ["eSpeak NG", "gone"]);
        let (_, lines) = logged(|| select(&page, &nothing()));
        let defect = [verbatim_log::LineKind::Defect];
        assert_eq!(verbatim_test_log::kinds(&lines), defect);
    }

    /// A box whose text is put together: a refusal names each control without its
    /// mnemonic or its colon, a broken rule its page and its list, and a synthesizer's
    /// box its name. A settings file's and a synthesizer's are warnings, as NVDA's are.
    #[test]
    fn a_failures_box_names_what_failed() {
        let pages = espeak_pages();
        let page = &pages[place(&pages, &PageId::keyboard())];
        let list = list_of_keys(&pages);
        let no_key = Failure::AgainstRule {
            rule: list.rule.clone(),
            page: page.title.clone(),
            list: list.label.clone(),
        };
        let labels = ["general-start-and-exit-sounds", "general-log-level"];
        let labels = labels.map(|label| Words::Message(label.into()));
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
                Failure::CouldNotStart(Words::Message("synth-name-onecore".into())),
                "Synthesizer Error",
                "Could not load the Windows OneCore voices synthesizer.",
                true,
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
            let told = (shown.title.as_str(), shown.text.as_str(), shown.warning);
            assert_eq!(told, (title, text, warning), "{failure:?}");
        }
    }

    /// A failed save is told in an error's box, and only one that failed for another
    /// reason than a denied write sends the user to the log
    /// (`nvda/source/gui/__init__.py` 246 to 262). A device's box is an error's too.
    #[test]
    fn a_save_that_was_denied_is_told_apart_from_another_failure() {
        let text = |failure| {
            let shown = failure_box(&failure);
            let told = (shown.title.as_str(), shown.warning);
            assert_eq!(told, ("Error", false), "{failure:?}");
            shown.text
        };
        let denied = text(Failure::ConfigurationNotSaved(SaveFailure::Denied));
        assert_eq!(denied, text(Failure::NotSaved));
        let other = text(Failure::ConfigurationNotSaved(SaveFailure::Other));
        assert_ne!(denied, other);
        let devices = [Failure::DeviceNotOpened, Failure::DeviceStillChanging];
        assert!(devices.iter().all(|failure| !failure_box(failure).warning));
    }

    /// Each word of each page, and of the question a control of it asks, is a message
    /// that exists, or looking it up would log a defect. The dialog opens at the page
    /// asked for, and the audio page alone lists devices.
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
        let pages = espeak_pages();
        let (dialog, lines) = logged(|| {
            for control in pages.iter().flat_map(Page::controls) {
                if let Some(question) = &control.asks {
                    question_box(question);
                }
            }
            dialog(&pages, &PageId::audio(), &shown)
        });
        assert_eq!(lines.len(), 0, "{lines:?}");
        let audio = place(&pages, &PageId::audio());
        assert_eq!((dialog.first, dialog.focus_page), (audio, true));
        for (at, page) in dialog.pages.iter().enumerate() {
            assert_eq!(page.lists_devices, at == audio, "{}", page.name);
            assert!(page.title.ends_with(&page.name), "{}", page.title);
        }
        let parts = |id| dialog.pages[place(&pages, &id)].parts.iter();
        let synthesizer = parts(PageId::speech()).flat_map(|part| &part.controls);
        assert!(
            synthesizer
                .map(|one| &one.options)
                .any(|options| *options == ["eSpeak NG"])
        );
        let keys = parts(PageId::keyboard()).find(|part| part.kind == ffi::PartKind::CheckList);
        let listed = list_of_keys(&pages).checks.len();
        assert_eq!(keys.map(|keys| keys.controls.len()), Some(listed));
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
}
