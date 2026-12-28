//! The generations' own rules, and what the listener is sent of one.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use verbatim_extension_rules::{Origin, Supported, load};
use verbatim_rule_types::{Event, Module, ModuleName, MsaaKind, RuleId, RulesGeneration, UiaKind};

use super::{Generation, Generations};
use crate::machinery::saved::round_trip;

/// Two window rules and two event rules, of which only the first tests what
/// the listener has before it tells of an event.
const MODULE: &str = r#"
applications = ["winword"]

[[window-rules]]
id = "forms"
[window-rules.match]
raw-window-class.prefix = "WindowsForms"
[window-rules.action]
read-class-as = { after = ".", before = ".app." }

[[event-rules]]
id = "early"
[event-rules.match]
kind = "focus"
window-class = "Early"
[event-rules.action]
event = "refuse"

[[event-rules]]
id = "late"
backend = "uia"
[event-rules.match]
kind = "focus"
name = "Late"
[event-rules.action]
event = "refuse"
"#;

fn modules(name: &str) -> BTreeMap<ModuleName, Arc<Module>> {
    let supported = Supported {
        behaviours: BTreeSet::new(),
        events: [Event::Msaa(MsaaKind::Focus), Event::Uia(UiaKind::Focus)].into(),
    };
    let read = load(MODULE, Origin::BuiltIn, &supported).expect("a good module");
    let module = Module {
        applications: read.applications,
        window_rules: read.window_rules,
        event_rules: read.event_rules,
        control_rules: read.control_rules,
    };
    let name = ModuleName::new(name).expect("a module's name");
    BTreeMap::from([(name, Arc::new(module))])
}

/// Each generation is numbered one after the last, and an older one stays
/// until no listener can name it.
#[test]
fn an_older_generation_is_held_until_a_new_listener_starts() {
    let mut rules = Generations::first(BTreeMap::new());
    let first = Arc::clone(rules.newest());
    assert_eq!(first.number(), RulesGeneration::FIRST);
    let second = Arc::clone(rules.begin(modules("word")).expect("a second"));
    assert_eq!(second.number().get(), 2);
    assert!(Arc::ptr_eq(rules.newest(), &second));
    for held in [&first, &second] {
        let found = rules.held(held.number()).expect("held");
        assert!(Arc::ptr_eq(found, held));
    }
    assert_eq!(rules.held(second.number().next().expect("a third")), None);
    assert!(Arc::ptr_eq(rules.for_new_listener(), &second));
    assert_eq!(rules.held(first.number()), None);
}

/// The listener is sent every window rule and the refusals it can judge, each
/// with its module and its module's programs.
#[test]
fn the_listener_is_sent_the_rules_it_judges() {
    let mut rules = Generations::first(BTreeMap::new());
    let sent = rules.newest().listener_rules();
    assert_eq!((sent.windows.len(), sent.refusals.len()), (0, 0));
    let modules = modules("word");
    let programs = modules.values().map(|module| module.applications.clone());
    let programs: Vec<_> = programs.collect();
    let sent = rules.begin(modules).expect("a second").listener_rules();
    assert_eq!(sent.generation.get(), 2);
    let id = |id: &str| RuleId::new(id.to_owned()).expect("a rule's name");
    let windows = sent.windows.iter().map(|rule| rule.rule.id.clone());
    assert_eq!(windows.collect::<Vec<_>>(), [id("forms")]);
    let [early] = sent.refusals.as_slice() else {
        panic!("one refusal: {:?}", sent.refusals);
    };
    assert_eq!(early.rule.id, id("early"));
    assert_eq!(Some(&early.rule.module), ModuleName::new("word").as_ref());
    assert_eq!(Some(&early.programs), programs.first());
}

/// Core's record beside an event that waits, as both are saved.
#[derive(serde::Serialize, serde::Deserialize)]
struct Waiting {
    rules: Generations,
    #[serde(with = "crate::machinery::saved::held")]
    event: Arc<Generation>,
}

/// An event that waits holds its rules itself: they outlast Core's record of
/// them, a save too, and a generation the two share is one after a restore.
#[test]
fn a_waiting_event_keeps_its_rules() {
    let mut rules = Generations::first(modules("word"));
    let event = Arc::clone(rules.newest());
    rules.begin(BTreeMap::new()).expect("a second");
    let mut waiting = Waiting { rules, event };
    let shared = round_trip(&waiting);
    let held = shared.rules.held(RulesGeneration::FIRST).expect("held");
    assert!(Arc::ptr_eq(held, &shared.event));
    assert_eq!(shared.event, waiting.event);
    waiting.rules.for_new_listener();
    let alone = round_trip(&waiting);
    assert_eq!(alone.rules.held(RulesGeneration::FIRST), None);
    assert_eq!(alone.event, waiting.event);
}
