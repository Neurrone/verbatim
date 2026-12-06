//! When each line is dated, and whether it is written: once for every kind
//! of line.
//!
//! A read that an event caused begins when the event arrived, so a reader
//! that reacts to the event reads what was read for it. A world answers with
//! the read that ended last of those begun, and reads here end in the order
//! they are written, so what was last written of a thing is its answer from
//! when that read began. A read that says the same is therefore left out
//! only when it began no earlier.

use std::collections::BTreeMap;

use verbatim_world::format::WorldTime;

/// What was last written of each thing, with when that read began.
#[derive(Debug)]
pub struct Said<K, F>(BTreeMap<K, (WorldTime, F)>);

impl<K, F> Default for Said<K, F> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<K: Ord, F> Said<K, F> {
    /// What was last written of a thing.
    #[must_use]
    pub fn last(&self, key: &K) -> Option<&F> {
        self.0.get(key).map(|said| &said.1)
    }

    /// The same, when the world answers it at `t`.
    #[must_use]
    pub fn at(&self, key: &K, t: WorldTime) -> Option<&F> {
        let said = self.0.get(key).filter(|said| said.0 <= t);
        said.map(|said| &said.1)
    }

    /// Notes what is written of a thing by a read that began at `t`.
    pub fn say(&mut self, key: K, t: WorldTime, fact: F) {
        self.0.insert(key, (t, fact));
    }

    /// Notes what a read that began at `t` found. Answers whether the world
    /// does not say it yet, so that it is to be written.
    pub fn news(&mut self, key: K, t: WorldTime, fact: F) -> bool
    where
        F: PartialEq,
    {
        let news = self.at(&key, t) != Some(&fact);
        if news {
            self.say(key, t, fact);
        }
        news
    }

    /// Takes out everything that `ended` says so of.
    pub fn end(&mut self, mut ended: impl FnMut(&K) -> bool) -> Vec<F> {
        let ended = self.0.extract_if(.., |key, _| ended(key));
        ended.map(|(_, (_, fact))| fact).collect()
    }
}

/// Keeps the earliest time of each thing named.
pub fn earliest<K: Ord>(named: &mut BTreeMap<K, WorldTime>, key: K, t: WorldTime) {
    let first = named.entry(key).or_insert(t);
    *first = t.min(*first);
}

/// What was named, by when, the earliest first, so that what two of them
/// lead to is dated by the first.
#[must_use]
pub fn in_order<K: Ord>(named: BTreeMap<K, WorldTime>) -> Vec<(WorldTime, K)> {
    let mut named: Vec<_> = named.into_iter().map(|(key, t)| (t, key)).collect();
    named.sort();
    named
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fact_is_written_again_only_for_an_earlier_event() {
        let mut said = Said::default();
        assert!(said.news("caret", WorldTime(105), 4));
        assert!(!said.news("caret", WorldTime(110), 4));
        // The event arrived before that read, which no event caused.
        assert!(said.news("caret", WorldTime(100), 4));
        assert!(!said.news("caret", WorldTime(103), 4));
        assert!(said.news("caret", WorldTime(103), 5));
    }
}
