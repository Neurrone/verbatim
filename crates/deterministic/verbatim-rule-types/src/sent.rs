//! The rules as Core sends them to a reader, each generation whole.

use std::num::NonZeroU64;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::applications::{Applications, ProgramName};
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

/// Which generations the listener uses: the newest it was given, by which it judges all
/// but what the oldest still covers, and the oldest that a check under way, or waiting,
/// or the thread of its `WinEvent` hooks still judges by. No event it tells later names
/// an older one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "(RulesGeneration, RulesGeneration)")]
#[serde(into = "(RulesGeneration, RulesGeneration)")]
pub struct RulesInUse {
    newest: RulesGeneration,
    oldest: RulesGeneration,
}

impl RulesInUse {
    /// `newest` for new events, and `oldest` the oldest a check or the hooks' thread
    /// has: `None`
    /// where `oldest` is the newer of the two, which none can be.
    #[must_use]
    pub fn new(newest: RulesGeneration, oldest: RulesGeneration) -> Option<Self> {
        (oldest <= newest).then_some(Self { newest, oldest })
    }

    /// `newest` alone.
    #[must_use]
    pub const fn only(newest: RulesGeneration) -> Self {
        Self {
            newest,
            oldest: newest,
        }
    }

    /// The newest it was given, by which new UI Automation events are judged.
    #[must_use]
    pub const fn newest(self) -> RulesGeneration {
        self.newest
    }

    /// The oldest one that a check or the hooks' thread has.
    #[must_use]
    pub const fn oldest(self) -> RulesGeneration {
        self.oldest
    }
}

impl TryFrom<(RulesGeneration, RulesGeneration)> for RulesInUse {
    type Error = &'static str;

    fn try_from((newest, oldest): (RulesGeneration, RulesGeneration)) -> Result<Self, Self::Error> {
        Self::new(newest, oldest).ok_or("the oldest rules in use are newer than the newest")
    }
}

impl From<RulesInUse> for (RulesGeneration, RulesGeneration) {
    fn from(used: RulesInUse) -> Self {
        (used.newest, used.oldest)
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

/// A rule with the programs it is for, since a reader meets windows of any.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForPrograms<R> {
    /// The programs of its module.
    pub programs: Applications,
    /// The rule.
    pub rule: Named<R>,
}

/// The rules on windows, of which every reader is sent the same: each window
/// is judged by those of the program that owns it, whichever process reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowRules {
    /// Which loading they are of.
    pub generation: RulesGeneration,
    /// The build of the Windows that Core runs on, by which every process
    /// judges a rule that tests it: `None` when Core could not read it, for
    /// which no test of it holds.
    pub windows_build: Option<u32>,
    /// The rules, in the order they are tried.
    pub rules: Vec<ForPrograms<WindowRule>>,
}

impl WindowRules {
    /// The rules on a window of the program `name`, in their order: those for
    /// every program alone where it is `None`.
    pub fn of<'r>(
        &'r self,
        name: Option<&'r ProgramName>,
    ) -> impl Iterator<Item = &'r WindowRule> + Clone {
        let rules = self.rules.iter();
        let rules = rules.filter(move |rule| rule.programs.include(name));
        rules.map(|rule| &rule.rule.rule)
    }
}

/// What the listener judges by.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListenerRules {
    /// The rules on windows, which name the loading that all of these are of.
    pub windows: Arc<WindowRules>,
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

    #[test]
    fn the_oldest_rules_in_use_are_never_newer_than_the_newest() {
        let used: RulesInUse = serde_json::from_str("[2,1]").unwrap();
        assert_eq!((used.newest().get(), used.oldest().get()), (2, 1));
        assert!(serde_json::from_str::<RulesInUse>("[1,2]").is_err());
    }
}
