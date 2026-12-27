//! Localization for Verbatim, built on Fluent via `i18n-embed`.
//!
//! English resources are compiled into the binary as the permanent fallback,
//! so Verbatim can always speak even with a missing or damaged installation.
//! Other locales are loaded at startup from a `locale` folder (expected next
//! to the executable), which keeps translation updates decoupled from
//! binary releases.
//!
//! The localization rule from the roadmap applies workspace-wide: no
//! hardcoded user-visible strings, ever. Every user-visible string resolves
//! through [`loader`], and message lookups go through the compile-time
//! checked `fl!` macro so a typo in a message ID fails the build.
//!
//! Tier: vocabulary. Fluent localization (decision D10): English resources compile into the binary as the permanent fallback, and other locales load at startup from a `locale` folder next to the executable, read through a `FilesApi`, so a replay whose recording lacks a read fails the load with `LocaleError::Missed`. Start reading at `loader()`, `Language` and `t!`.
//!
//! - `t!` expands to `fl!` over `loader()`, so a message-id typo or a wrong argument fails the build. `fl!` reads the `i18n.toml` of the crate it is compiled in, so each crate using `t!` has one naming this crate's `i18n` folder and the `verbatim` domain.
//! - The loader disables Fluent's bidi argument isolation globally, since the invisible isolate marks would leak into spoken text, dictionary and symbol processing and braille; languages loaded from a locale folder come with isolation on again, so `Language::load_into` turns it off after loading them.
//! - The words that speech renders (`role_name`, `message_text`, `phrase_text` and the like) take their loader as an argument: Core's shell renders on its own thread with a loader that it alone holds, and the replay of its recording with one made from the recorded reads, while the GUI and the rest speak through `loader()`.
//! - Character names and descriptions are data: the `character-name-` and `character-description-` messages of each locale's Fluent file, one per code point in lowercase hexadecimal, looked up in the composed form. English is the only table shipped, from NVDA's English symbol names; NVDA's translations are never imported (the provenance rule).
//! - The resource file keeps every message on a single line, because the pseudo-locale test parses the `.ftl` line by line; that test proves no string bypasses the loader.

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

mod format;
mod locale;
pub mod messages;
mod names;
mod phrases;

pub use i18n_embed::fluent::FluentLanguageLoader;

#[doc(hidden)]
pub use i18n_embed_fl::fl;

pub use format::{earcon_text, format_text, theme_problem_text};
pub use locale::{Language, LocaleError, loader, new_loader};
pub use names::{
    capital_letter, cell_column, cell_row, character_description, character_name,
    indication_category_name, indication_name, level, negated_state_name, position_in_set,
    presentation_name, role_name, state_name, theme_default_description, theme_default_name,
};
pub use phrases::{message_text, phrase_text, typing_echo_name};

/// The message `id` from the shared [`loader`], with Fluent arguments after
/// it (`t!("tray-list-gone", name = name)`). It expands to `fl!`, which
/// checks at compile time that the message exists with those arguments,
/// against the `i18n.toml` of the crate it is used in; each crate that uses
/// it has one naming this crate's `i18n` folder and the `verbatim` domain.
#[macro_export]
macro_rules! t {
    ($($message:tt)*) => {
        $crate::fl!($crate::loader(), $($message)*)
    };
}

/// Resolves a message by runtime id — the path for ids that arrive as data,
/// such as setting-descriptor label keys — or `None` when no message has
/// that id. Statically known ids use [`t!`], which is compile-time checked.
#[must_use]
pub fn message(id: &str) -> Option<String> {
    let loader = loader();
    loader.has(id).then(|| loader.get(id))
}

#[cfg(test)]
mod locale_tests;
#[cfg(test)]
mod wording_tests;

#[cfg(test)]
mod tests;
