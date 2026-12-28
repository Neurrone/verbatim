//! What Core holds and sends of the committed rules: that each is the same
//! after the pipe, and which of them the listener judges.

use std::fmt::Debug;

use serde::Serialize;
use serde::de::DeserializeOwned;
use verbatim_extension_rules::{Judged as _, Moment, Origin, early_refusal};
use verbatim_rule_types::{
    EarlyRefusal, ForPrograms, ListenerRules, ModuleName, Named, Rule, RulesGeneration, WindowRules,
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
    for (_, module) in ported().0 {
        is_the_same_read_back(&module.applications);
        module.window_rules.iter().for_each(is_the_same_read_back);
        module.event_rules.iter().for_each(is_the_same_read_back);
        module.control_rules.iter().for_each(is_the_same_read_back);
        windows.extend(module.window_rules.iter().map(|rule| ForPrograms {
            programs: module.applications.clone(),
            rule: named(rule),
        }));
        for rule in &module.event_rules {
            let early = early_refusal(&rule.rule, Origin::BuiltIn);
            refusals.extend(early.map(|early| ForPrograms {
                programs: module.applications.clone(),
                rule: Named {
                    module: ModuleName::new("a module").unwrap(),
                    id: rule.id.clone(),
                    rule: early,
                },
            }));
        }
    }
    let generation = RulesGeneration::FIRST;
    is_the_same_read_back(&WindowRules {
        generation,
        rules: windows.iter().map(|each| each.rule.clone()).collect(),
    });
    is_the_same_read_back(&ListenerRules {
        generation,
        windows,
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
            let is_heard = |moment: &Moment| matches!(moment, Moment::Heard(_));
            let moments = rule.rule.moments(Origin::BuiltIn);
            assert_eq!(
                moments.iter().any(is_heard),
                early.is_some(),
                "{place} {id}"
            );
            assert_eq!(
                moments.iter().all(is_heard),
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
    assert_eq!(counts, [7, 3, 5]);
}
