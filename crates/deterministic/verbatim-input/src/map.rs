//! What the hook does with the keys: [`GestureMap`], the use of each gesture
//! that has one, [`HookRules`], one such map with the configuration keys are judged
//! by, [`HookTable`], the rules with their generation, and
//! [`ToHook`], what Core tells the hook in its turns, and the line of the table
//! it is installed with. Core makes every table from its settings and its commands,
//! each of which states its keys' use, and the hook decides each key whole with the table in
//! force as the key came. A gesture with no use is no command's, and its key
//! passes.

use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};
use verbatim_model::{GestureId, HookForeground};

use crate::state::DecisionConfig;

/// What the hook does with the key of a gesture that has a use. The Verbatim
/// modifier's own transitions are the decision machine's to swallow, and no
/// table's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum KeyUse {
    /// Swallowed, and given to Core as a gesture to run: a command that
    /// applies everywhere.
    #[serde(rename = "swallowed")]
    Swallowed,
    /// Passed to the application and told to Core; and while Core's view lets
    /// keys be held, held back for Core to read the caret and send it again.
    #[serde(rename = "held")]
    Held,
    /// Held as [`KeyUse::Held`] is, and otherwise typed text, told to Core as
    /// the text it types: Enter's.
    #[serde(rename = "held only")]
    HeldOnly,
    /// Passed to the application and told to Core, which speaks what the
    /// application did with it.
    #[serde(rename = "observed")]
    Observed,
}

impl fmt::Display for KeyUse {
    /// As a recorded table names it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Swallowed => "swallowed",
            Self::Held => "held",
            Self::HeldOnly => "held only",
            Self::Observed => "observed",
        })
    }
}

/// The gestures the hook acts on, each with its one use. Identifiers are
/// normalized by [`GestureId`], so lookup is order- and case-insensitive.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct GestureMap {
    uses: BTreeMap<GestureId, KeyUse>,
}

impl FromIterator<(GestureId, KeyUse)> for GestureMap {
    /// A gesture given twice keeps its first use, as Core runs the first of a
    /// layer's commands that applies; no two of Core's commands give one
    /// gesture two uses, which a test over them all checks.
    fn from_iter<T: IntoIterator<Item = (GestureId, KeyUse)>>(uses: T) -> Self {
        let mut map = BTreeMap::new();
        for (gesture, key_use) in uses {
            map.entry(gesture).or_insert(key_use);
        }
        Self { uses: map }
    }
}

impl GestureMap {
    /// What the hook does with the key of `gesture`; none where it is no
    /// command's.
    #[must_use]
    pub fn use_of(&self, gesture: &GestureId) -> Option<KeyUse> {
        self.uses.get(gesture).copied()
    }

    /// Each gesture with its use, in the gestures' order.
    pub fn iter(&self) -> impl Iterator<Item = (&GestureId, KeyUse)> {
        self.uses
            .iter()
            .map(|(gesture, key_use)| (gesture, *key_use))
    }

    /// The map of `uses`, for a test, each gesture as an identifier.
    ///
    /// # Panics
    ///
    /// Where one does not parse.
    #[cfg(any(test, feature = "fixtures"))]
    #[must_use]
    #[expect(clippy::expect_used, reason = "a test's own gestures parse")]
    pub fn of(uses: &[(&str, KeyUse)]) -> Self {
        uses.iter()
            .map(|(raw, key_use)| (GestureId::parse(raw).expect("a gesture"), *key_use))
            .collect()
    }
}

/// Which of a Core's tables one is, counted from 1. A key's record names the
/// one it was decided with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TableGeneration(NonZeroU32);

impl TableGeneration {
    /// The one the hook is installed with.
    pub const FIRST: Self = Self(NonZeroU32::MIN);

    /// The one that replaces it.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

impl fmt::Display for TableGeneration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// What the hook judges keys by. Core makes it whole from its settings, in one place
/// (`hook_rules` in `verbatim-core`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HookRules {
    /// What the settings say of how keys are judged.
    pub config: DecisionConfig,
    /// The gestures it acts on.
    pub gestures: GestureMap,
}

#[cfg(any(test, feature = "fixtures"))]
impl HookRules {
    /// `gestures` with a test's configuration ([`DecisionConfig::of_test`]).
    #[must_use]
    pub fn of_test(gestures: GestureMap) -> Self {
        Self {
            config: DecisionConfig::of_test(),
            gestures,
        }
    }
}

/// A table the hook decides keys with: the rules with their number. Its line in a
/// recording is this, whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HookTable {
    /// Which of Core's tables it is.
    pub generation: TableGeneration,
    /// What it decides them by.
    #[serde(flatten)]
    pub rules: HookRules,
}

impl HookTable {
    /// The one the hook is installed with, deciding by `rules`.
    #[must_use]
    pub const fn first(rules: HookRules) -> Self {
        Self {
            generation: TableGeneration::FIRST,
            rules,
        }
    }
}

/// What Core tells the keyboard hook. Its line in a recording is this, whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum ToHook {
    /// This view is the hook's from now on, another than it had.
    HookView(Option<HookForeground>),
    /// It is to decide keys with this table from its next one on: the one it is
    /// installed with, or one in place of it.
    HookTable(HookTable),
    /// It is to stop, so that a key pressed as Core quits reaches the
    /// application, and none is told to Core after it.
    StopKeys,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: &str) -> GestureId {
        GestureId::parse(raw).expect("valid identifier")
    }

    /// A gesture is found whatever the order and case it is written in, one
    /// the map lacks has no use, and one given twice keeps its first.
    #[test]
    fn a_gesture_has_its_one_use() {
        let map = GestureMap::of(&[
            ("kb:Verbatim+V", KeyUse::Swallowed),
            ("kb:leftarrow", KeyUse::Held),
            ("kb:leftarrow", KeyUse::Swallowed),
        ]);
        assert_eq!(map.use_of(&id("kb:v+verbatim")), Some(KeyUse::Swallowed));
        assert_eq!(map.use_of(&id("kb:v")), None);
        assert_eq!(map.use_of(&id("kb:leftarrow")), Some(KeyUse::Held));
    }

    /// A recording's line of a table, as the replay reads it: its generation, its time
    /// limit in microseconds, and every gesture's use in words.
    #[test]
    fn a_table_is_written_whole_in_words() {
        let table = HookTable::first(HookRules::of_test(GestureMap::of(&[
            ("kb:a", KeyUse::Swallowed),
            ("kb:b", KeyUse::Held),
            ("kb:c", KeyUse::HeldOnly),
            ("kb:d", KeyUse::Observed),
        ])));
        let line = serde_json::to_value(&table).unwrap();
        assert_eq!(line["generation"], 1);
        assert_eq!(line["config"]["multi_press_timeout_us"], 500_000);
        assert_eq!(
            line["gestures"],
            serde_json::json!({
                "kb:a": "swallowed",
                "kb:b": "held",
                "kb:c": "held only",
                "kb:d": "observed",
            })
        );
        for (gesture, key_use) in table.rules.gestures.iter() {
            let written = serde_json::to_value(key_use).unwrap();
            assert_eq!(written, key_use.to_string(), "{gesture:?}");
        }
    }
}
