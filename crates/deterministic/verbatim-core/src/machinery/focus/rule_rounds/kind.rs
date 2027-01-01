//! The behaviours of a control, and one change that a rule makes of it.

use verbatim_control_protocol as protocol;
use verbatim_rule_types::{Change, ModuleName, RuleId};

use crate::control_behaviours::behaviours::{self, Behaviours, Composed, NamedBehaviour};

/// The behaviours that a control has, and which rules changed them. Of the focus and what
/// it entered they stand while its commit's entry is held, though it is read again, as an
/// NVDA object keeps its classes, whatever a change that it tells makes the rules match.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(from = "Basis", into = "Basis")]
pub(in crate::machinery) struct Kind {
    basis: Basis,
    /// What `basis` comes to, which [`Kind::new`] alone works out.
    composed: Composed,
}

/// What a control's behaviours come of, and all that is saved of them.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Basis {
    /// Those chosen of it as it was read.
    chosen: Behaviours,
    /// What the rules made of those, in the order applied.
    given: Vec<Correction<Given>>,
}

impl From<Basis> for Kind {
    fn from(basis: Basis) -> Self {
        Self::new(basis)
    }
}

impl From<Kind> for Basis {
    fn from(kind: Kind) -> Self {
        kind.basis
    }
}

impl Kind {
    fn new(basis: Basis) -> Self {
        let changes = basis.given.iter().map(|each| each.makes.0);
        let changes = changes.map(|(behaviour, change)| (behaviour.is(), change));
        let has = behaviours::changed(basis.chosen, changes);
        Self {
            composed: Composed::new(has),
            basis,
        }
    }

    /// That of a control of which these were `chosen`, and which no rule changes yet.
    pub(super) fn chosen(chosen: Behaviours) -> Self {
        let given = Vec::new();
        Self::new(Basis { chosen, given })
    }

    /// It with `given`, and nothing else, made by the rules of what was chosen.
    pub(super) fn give(&mut self, given: Vec<Correction<Given>>) {
        let chosen = self.basis.chosen;
        *self = Self::new(Basis { chosen, given });
    }

    /// The behaviours, with the facts of each that keeps any.
    pub(super) const fn composed(&self) -> &Composed {
        &self.composed
    }

    /// What the rules changed of them, in the order applied, as a report tells it.
    pub(super) fn changed_by(&self) -> impl Iterator<Item = protocol::ChangedBy> {
        self.basis.given.iter().map(|each| {
            let Given((behaviour, change)) = each.makes;
            each.told(protocol::PropertyChange::Behaviour(
                behaviour.word(),
                change,
            ))
        })
    }
}

/// A behaviour added or taken away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Given(pub(super) (NamedBehaviour, Change));

/// One change, with the rule that makes it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Correction<M> {
    module: ModuleName,
    rule: RuleId,
    pub(super) makes: M,
}

impl<M> Correction<M> {
    pub(super) fn by_rule(module: &ModuleName, rule: &RuleId, makes: M) -> Self {
        Self {
            module: module.clone(),
            rule: rule.clone(),
            makes,
        }
    }

    /// It as a report tells it, its change told as `change`.
    pub(super) fn told(&self, change: protocol::PropertyChange) -> protocol::ChangedBy {
        protocol::ChangedBy {
            module: self.module.clone(),
            rule: self.rule.clone(),
            change,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control_behaviours::behaviours::Is;
    use verbatim_rule_types::Behaviour;

    /// What is saved is what was chosen and what the rules made of it, by which the
    /// behaviours are worked out again; a word that Core has no behaviour for is refused.
    #[test]
    fn a_kind_is_saved_as_what_it_comes_of() {
        let module = ModuleName::new("test").expect("a module's name");
        let rule: RuleId = serde_json::from_str("\"rule\"").expect("a rule's id");
        let named = Is::named(Behaviour::Dialog).expect("one that Core has");
        let given = Given((named, Change::Add));
        let mut kind = Kind::chosen([Is::ProgressBar].into_iter().collect());
        kind.give(vec![Correction::by_rule(&module, &rule, given)]);
        let saved = serde_json::to_string(&kind).expect("it saves");
        let read: Kind = serde_json::from_str(&saved).expect("it reads");
        let has = read.composed().behaviours();
        assert_eq!(has, [Is::ProgressBar, Is::Dialog].into_iter().collect());
        assert_eq!(serde_json::to_string(&read).expect("it saves again"), saved);
        let word = |word| serde_json::to_string(&word).expect("a word");
        let (known, unknown) = (word(Behaviour::Dialog), word(Behaviour::RowNavigation));
        let changed = saved.replace(&known, &unknown);
        assert_ne!(changed, saved);
        assert!(serde_json::from_str::<Kind>(&changed).is_err());
    }
}
