//! The generations' own rules, and what the listener is sent of one.

use std::collections::BTreeMap;
use std::sync::Arc;

use verbatim_model::Backend;
use verbatim_model::class::Class;
use verbatim_protocol::peer::{WinEvent, fixtures};
use verbatim_rule_matcher::{Answer, KnownWindow, SeenClass, WindowJudge, WindowOutcome};
use verbatim_rule_types::{
    Applications, EarlyRefusal, Event, EventAction, EventRule, Module, ModuleName, MsaaKind,
    OneOrMore, Origin, ProgramName, Rule, RuleId, RulesInUse,
};

use super::{Generation, Generations};
use crate::machinery::commands_and_events::event_judging::{HookWindow, RuleEvent};
use crate::machinery::jobs::work::WindowRead;

/// The rules of one module, `name`: a refusal the listener judges, `early`,
/// beside one that Core does, `late`.
fn modules(name: &str) -> BTreeMap<ModuleName, Arc<Module>> {
    let events = OneOrMore::new([Event::Msaa(MsaaKind::Focus)]).expect("one event");
    let module = Module {
        applications: Applications::Any,
        window_rules: Vec::new(),
        refusals: vec![Rule {
            id: id("early"),
            rule: EarlyRefusal::ByWindow {
                events: events.clone(),
                when: None,
            },
        }],
        event_rules: vec![Rule {
            id: id("late"),
            rule: EventRule {
                action: EventAction::AllowAnySource(events),
                when: None,
            },
        }],
        control_rules: Vec::new(),
    };
    let name = ModuleName::new(name).expect("a module's name");
    BTreeMap::from([(name, Arc::new(module))])
}

fn id(id: &str) -> RuleId {
    RuleId::new(id.to_owned()).expect("a rule's name")
}

/// A rule on `destroy` is refused as its file is loaded, since no reader or Core
/// would act on it; one of another kind, or of any, loads.
#[test]
fn a_refusal_that_nothing_judges_is_refused_at_load() {
    let is_good = |kind: &str| {
        let text = format!(
            r#"
applications = "any"
[[event-rules]]
id = "a"
backend = "msaa"
[event-rules.match]
kind = "{kind}"
raw-window-class = "Grid"
[event-rules.action]
event = "refuse"
"#
        );
        let supported = crate::Core::supported();
        verbatim_extension_rules::load(&text, Origin::BuiltIn, &supported).is_ok()
    };
    assert_eq!(["destroy", "hide", "any"].map(is_good), [false, true, true]);
}

/// A rule that leaves out a menu start's announcement, or gives its focus away, loads for
/// MSAA's, which alone becomes the focus, and is refused as its file is loaded for UI
/// Automation's, so for both too.
#[test]
fn what_a_rule_does_with_the_focus_of_a_menu_start_is_msaas_alone() {
    let loads = |action: &str, backend: &str| {
        let text = format!(
            r#"
applications = "any"
[[event-rules]]
id = "a"
{backend}
[event-rules.match]
kind = "menu-start"
window-class = "Grid"
role = "menu"
[event-rules.action]
{action}
"#
        );
        let supported = crate::Core::supported();
        verbatim_extension_rules::load(&text, Origin::BuiltIn, &supported).is_ok()
    };
    for action in ["event = \"silent\"", "redirect-focus = \"first-child\""] {
        let all = ["", "backend = \"msaa\"", "backend = \"uia\""];
        let all = all.map(|backend| loads(action, backend));
        assert_eq!(all, [false, true, false], "{action}");
    }
}

/// An older generation goes once the listener uses it no more, and a word on one
/// that is not held drops nothing.
#[test]
fn a_generation_the_listener_uses_no_more_goes() {
    let mut rules = Generations::first(BTreeMap::new());
    let first = rules.newest().number();
    let second = rules.begin(BTreeMap::new()).expect("a second").number();
    let third = rules.begin(BTreeMap::new()).expect("a third").number();
    let used = |newest, oldest| RulesInUse::new(newest, oldest).expect("in order");
    let unknown = third.next().expect("a fourth");
    assert!(!rules.in_use(used(unknown, unknown)));
    assert!(rules.in_use(used(third, first)));
    assert!(rules.held(first).is_some());
    assert!(rules.in_use(used(third, second)));
    assert_eq!(rules.held(first), None);
    assert!(rules.held(second).is_some());
    assert!(!rules.in_use(used(third, first)));
    assert!(rules.in_use(RulesInUse::only(third)));
    assert_eq!(rules.held(second), None);
    assert!(rules.held(third).is_some());
}

/// The listener is sent the refusals it judges, and none that Core does, each
/// with its module and its module's programs.
#[test]
fn the_listener_is_sent_the_rules_it_judges() {
    let mut rules = Generations::first(BTreeMap::new());
    let sent = rules.newest().listener_rules();
    assert_eq!((sent.windows.rules.len(), sent.refusals.len()), (0, 0));
    let sent = rules.begin(modules("word")).expect("a second");
    let sent = sent.listener_rules();
    assert_eq!(sent.windows.generation.get(), 2);
    let [early] = sent.refusals.as_slice() else {
        panic!("one refusal: {:?}", sent.refusals);
    };
    assert_eq!(early.rule.id, id("early"));
    assert_eq!(Some(&early.rule.module), ModuleName::new("word").as_ref());
    assert_eq!(early.programs, Applications::Any);
}

/// A test of Windows' build holds by the one that Core started with, for a rule on
/// a window and one on an event, in each generation, and by none where it was not
/// read. The readers are sent it with the rules, and judge the same cases alike
/// (the readers' `platform/seen.rs`).
#[test]
fn a_test_of_windows_build_holds_by_the_one_core_started_with() {
    const RULES: &str = r#"
applications = "any"
[[window-rules]]
id = "a"
[window-rules.match]
window-class = "Fruit"
windows-build.at-least = 22000
[window-rules.action]
read-with = "uia"
[[window-rules]]
id = "c"
[window-rules.match]
window-class = "Plum"
not.windows-build.at-least = 22000
[window-rules.action]
read-with = "msaa"
[[event-rules]]
id = "b"
backend = "msaa"
[event-rules.match]
kind = "focus"
window-class = "Fruit"
windows-build.at-least = 22000
[event-rules.action]
event = "allow-any-source"
"#;
    let loaded = verbatim_extension_rules::load(RULES, Origin::BuiltIn, &crate::Core::supported());
    let (module, _) = loaded.expect("a good file").held();
    let name = ModuleName::new("fruit").expect("a module's name");
    let modules = BTreeMap::from([(name, Arc::new(module))]);
    let facts = fixtures::window_of_class(7, "Fruit");
    let plum = fixtures::window_of_class(7, "Plum");
    let tell = fixtures::win(WinEvent::Focus, fixtures::client(7));
    let read = WindowRead::Hung {
        facts: facts.clone(),
        program: fixtures::program(fixtures::RUN),
    };
    let window = HookWindow::read(&tell, Some(&read)).expect("a window read");
    for (build, holds) in [
        (Some(21_999), false),
        (Some(22_000), true),
        (Some(22_001), true),
        // One not read passes no test, so that what denies one holds.
        (None, false),
    ] {
        let is_denied = build.is_none_or(|build| build < 22_000);
        let denied = is_denied.then_some(Backend::Msaa);
        let mut rules = Generations::of(modules.clone(), build);
        let first = Arc::clone(rules.newest());
        for of in [&first, rules.begin(modules.clone()).expect("a second")] {
            assert_eq!(of.on(None).backend(&plum), denied, "{build:?}");
            let backend = of.on(None).backend(&facts);
            assert_eq!(backend, holds.then_some(Backend::Uia), "{build:?}");
            let event = RuleEvent::msaa(tell.event, tell.ids, window, of).expect("a rule's kind");
            let mut did = Vec::new();
            assert_eq!(
                of.on_arrival(&event, &mut did).allows_any_source.is_some(),
                holds,
                "{build:?}"
            );
            assert_eq!(did, []);
            assert_eq!(of.window_rules().windows_build, build);
        }
    }
}

/// Of two modules' names for one window's class, that of the module for the program is the
/// one, whatever the modules are called, for Core and for the readers, which take the rules
/// in the order that they are sent; in another program, that of the module for every one.
#[test]
fn a_windows_class_is_the_one_the_module_for_its_program_gives() {
    let of = |name: &str, applications: &str, class: &str| {
        let text = format!(
            "applications = {applications}\n[[window-rules]]\nid = \"a\"\n\
             [window-rules.match]\nraw-window-class = \"Fruit\"\n\
             [window-rules.action]\nread-class-as = \"{class}\"\n"
        );
        let supported = crate::Core::supported();
        let loaded = verbatim_extension_rules::load(&text, Origin::BuiltIn, &supported);
        let (module, _) = loaded.expect("a good file").held();
        (ModuleName::new(name).expect("a name"), Arc::new(module))
    };
    let program = |name| ProgramName::new(name).expect("a program's name");
    let (word, other) = (program("word"), program("other"));
    let class = Class::of("Fruit");
    for [every, one] in [["a", "b"], ["b", "a"]] {
        let modules = [of(every, "\"any\"", "Edit"), of(one, "[\"word\"]", "List")];
        let generation = Generation::none();
        let generation = Generation {
            modules: BTreeMap::from(modules),
            ..generation
        };
        let sent = generation.window_rules();
        for (name, is) in [(&word, "List"), (&other, "Edit")] {
            let window = KnownWindow::OfClass(&class);
            let seen = generation.on(Some(name)).seen(window);
            assert_eq!(seen.as_ref().and_then(SeenClass::name), Some(is), "{one}");
            let of_program = sent.rules.iter();
            let of_program = of_program.filter(|each| each.programs.include(Some(name)));
            let judge = WindowJudge {
                rules: of_program.map(|each| &each.rule.rule),
                windows_build: Answer::Unreadable,
                version: None,
            };
            assert_eq!(
                judge.seen(window),
                WindowOutcome::Judged(seen.expect("a class")),
                "{one}"
            );
        }
    }
}
