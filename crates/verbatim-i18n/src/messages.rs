//! The user-visible strings made with some logic, each through the
//! compile-time-checked `fl!` macro.

use i18n_embed::fluent::FluentLanguageLoader;
use i18n_embed_fl::fl;

use crate::loader;

/// Spoken confirmation that `text` was copied to the clipboard, as NVDA
/// words it: the text itself, or its length when it is 1024 characters
/// or more, which a synthesizer may take too long to speak.
#[must_use]
pub fn clipboard_copied(loader: &FluentLanguageLoader, text: &str) -> String {
    let count = text.chars().count();
    let spoken = if count < 1024 {
        text.to_owned()
    } else {
        fl!(loader, "clipboard-characters", count = count)
    };
    fl!(loader, "clipboard-copied", text = spoken)
}

/// A lock key's new state ("caps lock on").
#[must_use]
pub fn toggle_key_state(
    loader: &FluentLanguageLoader,
    key: verbatim_model::LockKey,
    on: bool,
) -> String {
    let key = match key {
        verbatim_model::LockKey::CapsLock => fl!(loader, "toggle-caps-lock"),
        verbatim_model::LockKey::NumLock => fl!(loader, "toggle-num-lock"),
        verbatim_model::LockKey::ScrollLock => fl!(loader, "toggle-scroll-lock"),
    };
    if on {
        fl!(loader, "toggle-state-on", key = key)
    } else {
        fl!(loader, "toggle-state-off", key = key)
    }
}

/// The fixed labels of the Theme page, in the order of
/// [`ThemeLabels`]' fields.
#[must_use]
pub fn theme_labels() -> ThemeLabels {
    let loader = loader();
    ThemeLabels {
        theme: fl!(loader, "theme-label"),
        description: fl!(loader, "theme-description-label"),
        sound_volume: fl!(loader, "theme-sound-volume"),
        sounds_during_say_all: fl!(loader, "theme-sounds-during-say-all"),
        speak_sounded: fl!(loader, "theme-speak-sounded"),
        find: fl!(loader, "theme-find"),
        indications: fl!(loader, "theme-indications"),
        report_as: fl!(loader, "theme-report-as"),
        sound: fl!(loader, "theme-sound"),
        words: fl!(loader, "theme-words"),
        voice: fl!(loader, "theme-voice"),
        preview: fl!(loader, "theme-preview"),
        reset: fl!(loader, "theme-reset"),
        new_theme: fl!(loader, "theme-new"),
        rename: fl!(loader, "theme-rename"),
        import: fl!(loader, "theme-import"),
        export: fl!(loader, "theme-export"),
        remove: fl!(loader, "theme-remove"),
        sound_none: fl!(loader, "theme-sound-none"),
        sound_browse: fl!(loader, "theme-sound-browse"),
        voice_default: fl!(loader, "theme-voice-default"),
        problems: fl!(loader, "theme-problems"),
        no_problems: fl!(loader, "theme-no-problems"),
        new_title: fl!(loader, "theme-new-title"),
        rename_title: fl!(loader, "theme-rename-title"),
        import_title: fl!(loader, "theme-import-title"),
        package_filter: fl!(loader, "theme-package-filter"),
        sound_file_title: fl!(loader, "theme-sound-file-title"),
        sound_file_filter: fl!(loader, "theme-sound-file-filter"),
        remove_title: fl!(loader, "theme-remove-title"),
        error_title: fl!(loader, "theme-error-title"),
        save_failed: fl!(loader, "theme-save-failed"),
    }
}

/// The Theme page's fixed labels, titles, and choices, resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeLabels {
    /// The theme list's label.
    pub theme: String,
    /// The description field's label.
    pub description: String,
    /// The sound volume slider's label.
    pub sound_volume: String,
    /// The "play sounds during say all" check box.
    pub sounds_during_say_all: String,
    /// The "also speak indications that play a sound" check box.
    pub speak_sounded: String,
    /// The find field's label.
    pub find: String,
    /// The indications tree's label.
    pub indications: String,
    /// The "report as" choice's label.
    pub report_as: String,
    /// The sound choice's label.
    pub sound: String,
    /// The words field's label.
    pub words: String,
    /// The voice choice's label.
    pub voice: String,
    /// The Preview button.
    pub preview: String,
    /// The Reset button.
    pub reset: String,
    /// The New Theme button.
    pub new_theme: String,
    /// The Rename button.
    pub rename: String,
    /// The Import button.
    pub import: String,
    /// The Export button.
    pub export: String,
    /// The Remove button.
    pub remove: String,
    /// The sound choice's "none".
    pub sound_none: String,
    /// The sound choice's "Browse...".
    pub sound_browse: String,
    /// The voice choice's "default".
    pub voice_default: String,
    /// The heading of the problems in the description.
    pub problems: String,
    /// The description's line when a theme has no problems.
    pub no_problems: String,
    /// The New Theme name prompt's title.
    pub new_title: String,
    /// The Rename prompt's title.
    pub rename_title: String,
    /// The Import file dialog's title.
    pub import_title: String,
    /// The file dialogs' filter for theme packages.
    pub package_filter: String,
    /// The sound file dialog's title.
    pub sound_file_title: String,
    /// The sound file dialog's filter.
    pub sound_file_filter: String,
    /// The Remove confirmation's title.
    pub remove_title: String,
    /// The title of a message reporting a failed theme operation.
    pub error_title: String,
    /// The first line of the message reporting that OK or Apply could
    /// not save a theme.
    pub save_failed: String,
}

/// The labels of the Terminal page's controls.
#[must_use]
pub fn terminal_labels() -> TerminalLabels {
    let loader = loader();
    TerminalLabels {
        report_output: fl!(loader, "terminal-report-output"),
        full_lines: fl!(loader, "terminal-full-lines"),
        last_lines: fl!(loader, "terminal-last-lines"),
        speak_passwords: fl!(loader, "terminal-speak-passwords"),
    }
}

/// The Terminal page's labels, resolved, each with its mnemonic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalLabels {
    /// The "Report new output" check box.
    pub report_output: String,
    /// The "Lines spoken in full" slider's label.
    pub full_lines: String,
    /// The "Last lines to speak" slider's label.
    pub last_lines: String,
    /// The check box for speaking passwords typed in terminals.
    pub speak_passwords: String,
}

/// An indication in the tree: "link: speech and sound", and ", changed"
/// after it when it differs from the default theme.
#[must_use]
pub fn theme_indication_summary(indication: &str, setting: &str, changed: bool) -> String {
    let loader = loader();
    let summary = fl!(
        loader,
        "theme-indication-summary",
        indication = indication,
        setting = setting
    );
    if changed {
        fl!(loader, "theme-indication-changed", summary = summary)
    } else {
        summary
    }
}

/// The words of a preview: the sample name, a sample description, a
/// font, a size, and a color, in that order.
#[must_use]
pub fn theme_preview_samples() -> [String; 5] {
    let loader = loader();
    [
        fl!(loader, "theme-preview-sample"),
        fl!(loader, "theme-preview-description"),
        fl!(loader, "theme-preview-font"),
        fl!(loader, "theme-preview-font-size"),
        fl!(loader, "theme-preview-color"),
    ]
}
