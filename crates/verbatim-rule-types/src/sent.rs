//! The rules as Core sends them to a reader, each generation whole.

use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};

use crate::applications::Applications;
use crate::early::EarlyRefusal;
use crate::ids::{ModuleName, RuleId};
use crate::rule::WindowRule;

/// The number of one loading of the rules, from 1 in each run of Core, so
/// that what was judged by one is told from what was judged by another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RulesGeneration(NonZeroU64);

impl std::fmt::Display for RulesGeneration {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

impl RulesGeneration {
    /// The one Core starts with.
    pub const FIRST: Self = Self(NonZeroU64::MIN);

    /// The one after this, or `None` after the largest number there is.
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(number) => Some(Self(number)),
            None => None,
        }
    }

    /// Its number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

/// A rule with where it is written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named<R> {
    /// Its module.
    pub module: ModuleName,
    /// Its name there.
    pub id: RuleId,
    /// The rule.
    pub rule: R,
}

/// A rule for a reader that judges for every program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForPrograms<R> {
    /// The programs of its module.
    pub programs: Applications,
    /// The rule.
    pub rule: Named<R>,
}

/// What an outpost judges by: the window rules for its program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowRules {
    /// Which loading they are of.
    pub generation: RulesGeneration,
    /// The rules.
    pub rules: Vec<Named<WindowRule>>,
}

/// What the listener judges by.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListenerRules {
    /// Which loading they are of.
    pub generation: RulesGeneration,
    /// Every window rule.
    pub windows: Vec<ForPrograms<WindowRule>>,
    /// The built-in refusals it judges as it hears an event.
    pub refusals: Vec<ForPrograms<EarlyRefusal>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generations_begin_at_1() {
        let first = RulesGeneration::FIRST;
        assert_eq!(first.get(), 1);
        assert_eq!(first.next().map(RulesGeneration::get), Some(2));
        assert!(serde_json::from_str::<RulesGeneration>("0").is_err());
        let last: RulesGeneration = serde_json::from_str(&u64::MAX.to_string()).unwrap();
        assert_eq!(last.next(), None);
    }
}
