//! The user-visible strings made with some logic, each through the
//! compile-time-checked `fl!` macro.

use i18n_embed::fluent::FluentLanguageLoader;
use i18n_embed_fl::fl;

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
