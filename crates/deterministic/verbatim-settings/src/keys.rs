//! The settings file's `[verbatim_keys]`: which keys act as the Verbatim key,
//! and what the file's three keys for them come to.

use serde::{Deserialize, Serialize};
use verbatim_model::{KeyboardLayout, ModifierKeys};

use crate::OutOfRange;
use crate::declare::{Held, section};
use crate::nvda::{Against, modifier};

/// The `[verbatim_keys]` section. It is read only with the whole file
/// ([`FileRead`](crate::FileRead)), since what a missing key comes to is the
/// file's keyboard layout's to say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(into = "WrittenKeys")]
pub struct VerbatimKeys {
    /// The keys that act as the Verbatim key.
    pub keys: KeysChoice,
    /// Passes the Verbatim key's own transitions down the hook chain instead
    /// of swallowing them, so another screen reader running behind Verbatim
    /// (for example NVDA sharing the same modifier) sees the modifier held
    /// and can run its own commands for chords Verbatim leaves unbound.
    /// Only enable while such a screen reader is running: with nothing
    /// behind Verbatim to swallow the key, caps lock reaches the OS and
    /// toggles on every use.
    pub share_modifier: bool,
}

/// Whose choice the keys that act as the Verbatim key are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeysChoice {
    /// The keyboard layout's: the default ones of whichever is in use.
    #[default]
    OfLayout,
    /// The user's, in every layout.
    Chosen(ModifierKeys),
}

impl KeysChoice {
    /// The keys that act as the Verbatim key while `layout` is in use.
    #[must_use]
    pub const fn in_layout(self, layout: KeyboardLayout) -> ModifierKeys {
        match self {
            Self::OfLayout => ModifierKeys::of_layout(layout),
            Self::Chosen(keys) => keys,
        }
    }
}

impl Held for VerbatimKeys {
    fn beyond(&self, key: &str, told: &mut Vec<OutOfRange>) {
        WrittenKeys::from(*self).beyond(key, told);
    }
}

section! {
    /// The section as the file writes it: the three keys are left out while the user
    /// has chosen none.
    #[derive(Clone, Copy, Debug, Serialize, Deserialize)]
    #[serde(default)]
    pub(crate) struct WrittenKeys {
        /// Caps Lock acts as the Verbatim key.
        caps_lock: Option<bool> = None, modifier(1);
        /// The Insert key apart from the numpad does.
        insert: Option<bool> = None, modifier(4);
        /// The numpad's Insert key does.
        numpad_insert: Option<bool> = None, modifier(2);
        /// [`VerbatimKeys::share_modifier`].
        share_modifier: bool = false, Against::Own;
    }
}

impl WrittenKeys {
    /// What it comes to in a file whose keyboard layout is `layout`, and whether
    /// it leaves no Verbatim key, for which the layout's default stands. A key
    /// missing beside a written one is as that default has it.
    pub(crate) fn read(self, layout: KeyboardLayout) -> (VerbatimKeys, bool) {
        let read = |keys| VerbatimKeys {
            keys,
            share_modifier: self.share_modifier,
        };
        if (self.caps_lock, self.insert, self.numpad_insert) == (None, None, None) {
            return (read(KeysChoice::OfLayout), false);
        }
        let default = ModifierKeys::of_layout(layout);
        let chosen = ModifierKeys::new(
            self.caps_lock.unwrap_or(default.caps_lock()),
            self.insert.unwrap_or(default.insert()),
            self.numpad_insert.unwrap_or(default.numpad_insert()),
        );
        let keys = chosen.map_or(KeysChoice::OfLayout, KeysChoice::Chosen);
        (read(keys), chosen.is_none())
    }
}

impl From<VerbatimKeys> for WrittenKeys {
    fn from(section: VerbatimKeys) -> Self {
        let chosen = match section.keys {
            KeysChoice::OfLayout => None,
            KeysChoice::Chosen(keys) => Some(keys),
        };
        Self {
            caps_lock: chosen.map(ModifierKeys::caps_lock),
            insert: chosen.map(ModifierKeys::insert),
            numpad_insert: chosen.map(ModifierKeys::numpad_insert),
            share_modifier: section.share_modifier,
        }
    }
}
