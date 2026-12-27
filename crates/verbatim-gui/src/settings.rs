//! The old app's settings dialog: the categories whose pages wait for the steps
//! that rebuild them from their descriptions.

use crate::bridge::ffi;
use crate::dialog::window;

/// The dialog's contents: its categories, in list order, and its words.
pub(crate) fn dialog() -> ffi::SettingsDialog {
    let category = |name: String, kind| ffi::Category {
        title: window::title(&name),
        name,
        kind,
    };
    ffi::SettingsDialog {
        categories: vec![
            category(
                verbatim_i18n::t!("settings-category-theme"),
                ffi::CategoryKind::Theme,
            ),
            category(
                verbatim_i18n::t!("settings-category-terminal"),
                ffi::CategoryKind::Terminal,
            ),
        ],
        frame: window::frame(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dialog_opens_on_theme_then_lists_terminal() {
        let dialog = dialog();
        let categories = dialog.categories.iter();
        let listed: Vec<_> = categories
            .map(|one| (one.kind, one.name.as_str(), one.title.as_str()))
            .collect();
        assert_eq!(
            listed,
            [
                (
                    ffi::CategoryKind::Theme,
                    "Theme",
                    "Verbatim Settings: Theme"
                ),
                (
                    ffi::CategoryKind::Terminal,
                    "Terminal",
                    "Verbatim Settings: Terminal"
                ),
            ]
        );
    }
}
