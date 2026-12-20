//! The gesture map: the gestures the hook consults, bound, observed and
//! held, each held one with its caret key. It is built from the one
//! gesture table ([`crate::Tables::gesture_map`]); resolving a bound
//! gesture to its action is the table's. The decision machine owns its
//! map, given when it is made: nothing changes the bindings while
//! Verbatim runs.

use std::collections::BTreeMap;

use verbatim_model::{CaretKey, GestureId};

/// The gestures the hook consults, each with the one use it has: bound,
/// observed, held or held only.
///
/// The hook swallows and emits a bound gesture, and otherwise leaves the
/// keys alone, apart from the Verbatim modifier's own transitions, which
/// the decision machine swallows.
/// An observed gesture (a caret key, [`crate::caret_bindings`]) is passed to
/// the application as usual and reported as well, so the reducer can speak
/// what the application did with it. Some observed gestures are held
/// ([`GestureMap::holds`]): while Core's view lets keys be held, their key
/// is held back for its caret to be read and sent again.
/// Identifiers are already normalized by
/// [`GestureId`], so lookup is order- and case-insensitive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GestureMap {
    uses: BTreeMap<GestureId, Use>,
}

/// What the hook does with a gesture, one use for each gesture, so a
/// gesture held only is never also observed nor held without its key
/// (Claude, 2026-12-20).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    /// Observed on its way to the application.
    Observed,
    /// Observed, and held with its caret key while Core's view lets keys
    /// be held.
    Held(CaretKey),
    /// Held with its caret key while Core's view lets keys be held, and
    /// not observed otherwise: Enter, which passed is typed text, reported
    /// as the text it types.
    HeldOnly(CaretKey),
    /// Bound: swallowed and emitted.
    Bound,
}

impl Use {
    /// The use of a gesture given `self` and then `later`: the one deciding
    /// more, bound over any other, held only over held, held over observed,
    /// with the later caret key.
    fn join(self, later: Self) -> Self {
        match (self, later) {
            (Self::Bound, _) | (_, Self::Bound) => Self::Bound,
            (Self::HeldOnly(_), Self::Held(key) | Self::HeldOnly(key))
            | (Self::Observed | Self::Held(_), Self::HeldOnly(key)) => Self::HeldOnly(key),
            (Self::Observed | Self::Held(_), Self::Held(key)) => Self::Held(key),
            (kept, Self::Observed) => kept,
        }
    }
}

impl GestureMap {
    /// Builds a map from an iterator of bound gesture identifiers.
    #[must_use]
    pub fn new(gestures: impl IntoIterator<Item = GestureId>) -> Self {
        Self {
            uses: gestures
                .into_iter()
                .map(|gesture| (gesture, Use::Bound))
                .collect(),
        }
    }

    /// This map with `gestures` given `added`, joined with any use they
    /// had ([`Use::join`]).
    fn with(mut self, gestures: impl IntoIterator<Item = (GestureId, Use)>) -> Self {
        for (gesture, added) in gestures {
            self.uses
                .entry(gesture)
                .and_modify(|had| *had = had.join(added))
                .or_insert(added);
        }
        self
    }

    /// This map, also observing `gestures`: passing them to the application
    /// and reporting them. A gesture both bound and observed is bound.
    #[must_use]
    pub fn with_observed(self, gestures: impl IntoIterator<Item = GestureId>) -> Self {
        self.with(gestures.into_iter().map(|gesture| (gesture, Use::Observed)))
    }

    /// This map, also observing and holding `gestures`, each with its
    /// caret key: the caret keys, held back while Core's view lets keys be
    /// held.
    #[must_use]
    pub fn with_held(self, gestures: impl IntoIterator<Item = (GestureId, CaretKey)>) -> Self {
        self.with(
            gestures
                .into_iter()
                .map(|(gesture, key)| (gesture, Use::Held(key))),
        )
    }

    /// This map, also holding `gestures` while Core's view lets them be
    /// held, and neither observing nor reporting them as gestures when it
    /// does not: Enter, which then passes as typed text.
    #[must_use]
    pub fn with_held_only(self, gestures: impl IntoIterator<Item = (GestureId, CaretKey)>) -> Self {
        self.with(
            gestures
                .into_iter()
                .map(|(gesture, key)| (gesture, Use::HeldOnly(key))),
        )
    }

    /// The caret key of the given gesture when it is held: observed, or
    /// held only, and its key held back while Core's view lets keys be
    /// held.
    #[must_use]
    pub fn holds(&self, gesture: &GestureId) -> Option<CaretKey> {
        match self.uses.get(gesture) {
            Some(Use::Held(key) | Use::HeldOnly(key)) => Some(*key),
            Some(Use::Observed | Use::Bound) | None => None,
        }
    }

    /// Whether the given gesture is observed only when held
    /// ([`GestureMap::with_held_only`]).
    #[must_use]
    pub fn holds_only(&self, gesture: &GestureId) -> bool {
        matches!(self.uses.get(gesture), Some(Use::HeldOnly(_)))
    }

    /// Whether the given gesture is bound.
    #[must_use]
    pub fn contains(&self, gesture: &GestureId) -> bool {
        matches!(self.uses.get(gesture), Some(Use::Bound))
    }

    /// Whether the given gesture is observed, held among them, and neither
    /// bound nor held only.
    #[must_use]
    pub fn observes(&self, gesture: &GestureId) -> bool {
        matches!(self.uses.get(gesture), Some(Use::Observed | Use::Held(_)))
    }

    /// The number of bound gestures.
    #[must_use]
    pub fn len(&self) -> usize {
        self.uses
            .values()
            .filter(|&&use_| use_ == Use::Bound)
            .count()
    }

    /// Whether no gestures are bound.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: &str) -> GestureId {
        GestureId::parse(raw).expect("valid identifier")
    }

    #[test]
    fn membership_is_normalized() {
        let map = GestureMap::new([id("kb:Verbatim+V")]);
        // A differently ordered, differently cased identifier still matches.
        assert!(map.contains(&id("kb:v+verbatim")));
        assert!(!map.contains(&id("kb:v")));
        assert_eq!(map.len(), 1);
        assert!(!map.is_empty());
    }

    #[test]
    fn empty_map_binds_nothing() {
        let map = GestureMap::default();
        assert!(map.is_empty());
        assert!(!map.contains(&id("kb:v+verbatim")));
    }

    /// A gesture given two uses keeps the one deciding more: bound over
    /// any other, held only over held, held over observed; a later caret
    /// key replaces an earlier one.
    #[test]
    fn a_gesture_given_two_uses_keeps_the_stronger() {
        use verbatim_model::CaretMotion;
        let caret = |motion| CaretKey {
            motion,
            select: false,
        };
        let (end, new_line) = (caret(CaretMotion::EndOfLine), caret(CaretMotion::NewLine));
        let map = GestureMap::new([id("kb:f6")])
            .with_observed([id("kb:f6"), id("kb:end"), id("kb:enter")])
            .with_held([(id("kb:end"), end), (id("kb:f6"), end)])
            .with_held_only([(id("kb:enter"), end), (id("kb:tab"), end)])
            .with_held([(id("kb:tab"), new_line)]);
        assert!(map.contains(&id("kb:f6")));
        assert!(map.observes(&id("kb:end")));
        assert_eq!(map.holds(&id("kb:end")), Some(end));
        assert!(!map.holds_only(&id("kb:end")));
        assert!(!map.contains(&id("kb:enter")));
        assert_eq!(map.holds(&id("kb:enter")), Some(end));
        assert!(map.holds_only(&id("kb:enter")));
        assert_eq!(map.holds(&id("kb:tab")), Some(new_line));
        assert!(map.holds_only(&id("kb:tab")));
        assert_eq!(map.len(), 1);
    }

    #[test]
    fn observed_gestures_are_not_bound() {
        let map = GestureMap::new([id("kb:f6")]).with_observed([id("kb:leftarrow")]);
        assert!(map.observes(&id("kb:leftarrow")));
        assert!(!map.contains(&id("kb:leftarrow")));
        assert!(!map.observes(&id("kb:f6")));
        assert_eq!(map.len(), 1);
    }
}
