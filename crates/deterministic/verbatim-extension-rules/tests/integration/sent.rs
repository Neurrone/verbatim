//! What Core holds and sends of the committed rules: that each is the same
//! after the pipe, and which of them the listener judges.

use std::fmt::Debug;

use serde::Serialize;
use serde::de::DeserializeOwned;
use verbatim_extension_rules::load;
use verbatim_rule_types::{
    ClassFact, EarlyRefusal, EarlyText, Event, EventRule, ForPrograms, ListenerRules, Matcher,
    ModuleName, MsaaEarlyFact, MsaaKind, Named, NumberTest, OneOrMore, Origin, Rule, RuleId,
    RulesGeneration, TextTest, UiaEarlyFact, UiaElementKind, UiaKind, WindowClass, WindowRules,
};

use crate::cases::file;
use crate::files::ported;
use crate::supported::all;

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
    for (_, written) in ported() {
        let ids = |rules: &[Rule<EventRule>]| -> Vec<RuleId> {
            rules.iter().map(|rule| rule.id.clone()).collect()
        };
        let mut all: Vec<_> = (written.event_rules.iter())
            .map(|rule| rule.id.clone())
            .collect();
        let (module, _) = written.held();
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

/// A refusal of Verbatim's own goes to the listener with the facts it has: a
/// window's classes, an MSAA event's ids, a UI Automation element's texts. One that
/// asks more, or that anyone else wrote, is Core's.
#[test]
fn the_listener_judges_the_refusals_it_has_every_fact_for() {
    let is = |text: &str| OneOrMore::one(TextTest::Is(OneOrMore::one(text.to_owned())));
    let uia = OneOrMore::one(UiaElementKind::new(UiaKind::Notification).unwrap());
    let cases = [
        (
            ("both", "kind = \"focus\"\nwindow-class = \"x\""),
            Some(EarlyRefusal::ByWindow {
                events: OneOrMore::new([Event::Uia(UiaKind::Focus), Event::Msaa(MsaaKind::Focus)])
                    .unwrap(),
                when: Some(Matcher::Fact(ClassFact::Is(WindowClass::Own, is("x")))),
            }),
        ),
        (
            ("msaa", "kind = \"show\"\nobject-id = 3"),
            Some(EarlyRefusal::ByMsaa {
                kinds: OneOrMore::one(MsaaKind::Show),
                when: Matcher::Fact(MsaaEarlyFact::ObjectId(OneOrMore::one(NumberTest::Is(
                    OneOrMore::one(3),
                )))),
            }),
        ),
        (
            ("uia", "kind = \"notification\"\nautomation-id = \"x\""),
            Some(EarlyRefusal::ByUia {
                kinds: uia,
                when: Matcher::Fact(UiaEarlyFact::Text(EarlyText::AutomationId, is("x"))),
            }),
        ),
        (("uia", "kind = \"focus\"\nname = \"x\""), None),
    ];
    for ((backend, matched), wanted) in cases {
        let text = file(
            "applications = [\"a\"]",
            backend,
            matched,
            "event = \"refuse\"",
        );
        for (origin, wanted) in [
            (Origin::BuiltIn, wanted.as_ref()),
            (Origin::Installed, None),
        ] {
            let module = load(&text, origin, &all()).unwrap();
            let rule = &module.event_rules.first().unwrap().rule;
            assert_eq!(rule.early(), wanted, "{matched}");
        }
    }
}
