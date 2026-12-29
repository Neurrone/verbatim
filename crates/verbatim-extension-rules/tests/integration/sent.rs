//! What Core holds and sends of the committed rules: that each is the same
//! after the pipe, and which of them the listener judges.

use std::fmt::Debug;

use serde::Serialize;
use serde::de::DeserializeOwned;
use verbatim_extension_rules::{Judged as _, Moment, early_refusal};
use verbatim_rule_types::{
    EarlyRefusal, EventRule, ForPrograms, ListenerRules, ModuleName, Named, Origin, Rule, RuleId,
    RulesGeneration, WindowRules,
};

use crate::files::ported;

fn is_the_same_read_back<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: &T) {
    let written = serde_json::to_string(value).unwrap();
    let read: T = serde_json::from_str(&written).unwrap_or_else(|why| panic!("{why}\n{written}"));
    assert_eq!(&read, value, "{written}");
}

/// The rule under its module's name.
fn named<R: Clone>(rule: &Rule<R>) -> Named<R> {
    Named {
        module: ModuleName::new("a module").unwrap(),
        id: rule.id.clone(),
        rule: rule.rule.clone(),
    }
}

#[test]
fn every_ported_rule_is_the_same_written_and_read_back() {
    let mut windows = Vec::new();
    let mut refusals = Vec::new();
    for (_, written) in ported().0 {
        let ids = |rules: &[Rule<EventRule>]| -> Vec<RuleId> {
            rules.iter().map(|rule| rule.id.clone()).collect()
        };
        let mut all = ids(&written.event_rules);
        let (module, _) = written.held(Origin::BuiltIn);
        is_the_same_read_back(&module);
        // Each rule on an event is the listener's or Core's, and never both's.
        let mut parted = ids(&module.event_rules);
        parted.extend(module.refusals.iter().map(|rule| rule.id.clone()));
        parted.sort();
        all.sort();
        assert_eq!(parted, all);
        windows.extend(module.window_rules.iter().map(|rule| ForPrograms {
            programs: module.applications.clone(),
            rule: named(rule),
        }));
        refusals.extend(module.refusals.iter().map(|rule| ForPrograms {
            programs: module.applications.clone(),
            rule: named(rule),
        }));
    }
    is_the_same_read_back(&WindowRules {
        generation: RulesGeneration::FIRST,
        rules: windows.clone(),
    });
    is_the_same_read_back(&ListenerRules {
        windows: std::sync::Arc::new(WindowRules {
            generation: RulesGeneration::FIRST,
            rules: windows,
        }),
        refusals,
    });
}

#[test]
fn the_listener_judges_the_refusals_it_has_every_fact_for() {
    // By the window, by MSAA's events and by UI Automation's.
    let mut counts = [0; 3];
    for (place, module) in ported().0 {
        for rule in &module.event_rules {
            let id = rule.id.as_str();
            let early = early_refusal(&rule.rule, Origin::BuiltIn);
            let is_early = |moment: &Moment| matches!(moment, Moment::Early(_));
            let moments = rule.rule.moments(Origin::BuiltIn);
            assert_eq!(
                moments.iter().any(is_early),
                early.is_some(),
                "{place} {id}"
            );
            assert_eq!(
                moments.iter().all(is_early),
                early.is_some(),
                "{place} {id}"
            );
            assert_eq!(early_refusal(&rule.rule, Origin::Installed), None, "{id}");
            let Some(early) = early else { continue };
            let of = match early {
                EarlyRefusal::ByWindow { .. } => 0,
                EarlyRefusal::ByMsaa { .. } => 1,
                EarlyRefusal::ByUia { .. } => 2,
            };
            counts[of] += 1;
        }
    }
    // A count falls as its rules move into built-in modules.
    assert_eq!(counts, [4, 2, 3]);
}
