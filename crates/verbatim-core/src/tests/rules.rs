//! The rules' generations through Core: what a listener is told as it
//! starts, and the generation an event is judged by.

use std::collections::BTreeMap;

use verbatim_protocol::peer::{AppName, EventKind, FromListener, ProcessKey, Program, fixtures};
use verbatim_rule_types::{
    Applications, Matcher, Module, ModuleName, OneOrMore, ProgramName, Rule, RuleId,
    RulesGeneration, RulesInUse, WindowFact, WindowRule,
};

use super::inputs::{activated, ask};
use super::rig::{Rig, named};
use super::saved::{restore_into, restoring};
use super::{APP, drain::win};
use crate::machinery::links::Peer;
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::{Input, WindowRead, WorkDone};

/// Begins a generation in Core, with no reload.
fn begin(rig: &mut Rig) -> RulesGeneration {
    rig.read(|core| {
        let begun = core.rules.begin(BTreeMap::new());
        begun.expect("a generation").number()
    })
}

/// An event told as judged by the generation `rules`.
fn told(rules: RulesGeneration) -> FromListener {
    FromListener::Event {
        rules,
        tell: Box::new(fixtures::tell(EventKind::UiaElementSelected, 7)),
    }
}

/// How many events Core's test feature was told of.
fn events(rig: &mut Rig) -> usize {
    rig.read(|core| core.features.probe.told().len())
}

/// A listener launched in another's place is written the newest rules, which
/// the rig checks come ahead of its first `Ping`, and the older ones go with
/// the one before it.
#[test]
fn a_new_listener_is_told_the_newest_rules_first() {
    let mut rig = Rig::listening_with(&[]);
    let newest = begin(&mut rig);
    assert_eq!(newest.get(), 2);
    let first = rig.read(|core| core.rules.held(RulesGeneration::FIRST).is_some());
    assert!(first, "held while its listener runs");
    let old = rig.generation(Peer::Listener);
    assert_eq!(rig.step(Input::PipeEnded(old)), ["close gone"]);
    assert_eq!(rig.pass(std::time::Duration::ZERO), ["launch Listener"]);
    let new = rig.generation(Peer::Listener);
    let did = rig.ready(Peer::Listener);
    super::startup::read_again_finds_none(&mut rig, &did);
    assert_eq!(rig.rules.get(&new), Some(&newest));
    assert_eq!(rig.rules.get(&old), Some(&RulesGeneration::FIRST));
    let first = rig.read(|core| core.rules.held(RulesGeneration::FIRST).is_some());
    assert!(!first, "no listener is left that can name it");
    let ended = rig.decided();
    assert_eq!(
        ended,
        [
            "ended Listener 2",
            "exited 2 Deliberate(PipeClosed)",
            "no object Gone"
        ]
    );
}

/// An event names the rules it was judged by: one of an older generation Core
/// holds is taken, one of a generation there is not is malformed and dropped.
#[test]
fn an_event_of_rules_core_does_not_hold_is_dropped() {
    let mut rig = Rig::listening_with(&[]);
    let unknown: RulesGeneration = serde_json::from_str("2").expect("a generation");
    rig.tells(told(unknown)).nothing();
    let decided = rig.decided();
    assert_eq!(decided, ["malformed 2 Some(Generation)"]);
    rig.pass(PUMP_MAX_DELAY).nothing();
    assert_eq!(events(&mut rig), 0);
    assert_eq!(begin(&mut rig), unknown);
    for (taken, rules) in [RulesGeneration::FIRST, unknown].into_iter().enumerate() {
        drop(rig.tells(told(rules)));
        drop(rig.pass(PUMP_MAX_DELAY));
        assert_eq!(events(&mut rig), taken + 1);
    }
}

/// The listener's word on the rules it uses drops the generations before its
/// oldest, while one that names a generation Core does not hold is malformed,
/// and its listener is replaced.
#[test]
fn the_generations_a_listener_uses_no_more_are_dropped() {
    let mut rig = Rig::listening_with(&[]);
    let second = begin(&mut rig);
    let held = |rig: &mut Rig| rig.read(|core| core.rules.held(RulesGeneration::FIRST).is_some());
    let says = |newest, oldest| {
        FromListener::RulesInUse(RulesInUse::new(newest, oldest).expect("in order"))
    };
    for (oldest, still_held) in [(RulesGeneration::FIRST, true), (second, false)] {
        let did = rig.tells(says(second, oldest));
        super::startup::read_again_finds_none(&mut rig, &did);
        assert_eq!(held(&mut rig), still_held);
    }
    let told = rig.tells(says(second, RulesGeneration::FIRST));
    assert_eq!(told, ["close gone"]);
    assert_eq!(
        rig.decided(),
        [
            "no object Gone",
            "no object Gone",
            "malformed 2 Some(Generation)",
            "ended Listener 2",
            "exited 2 Deliberate(PipeClosed)"
        ]
    );
}

/// A listener takes the rules in the order they were written, so its word that
/// it uses older ones than it said is malformed, though Core holds them yet,
/// and it is replaced.
#[test]
fn a_listener_that_goes_back_to_older_rules_is_replaced() {
    let mut rig = Rig::listening_with(&[]);
    let (second, third) = (begin(&mut rig), begin(&mut rig));
    let says = |newest| {
        let used = RulesInUse::new(newest, RulesGeneration::FIRST);
        FromListener::RulesInUse(used.expect("in order"))
    };
    let did = rig.tells(says(third));
    super::startup::read_again_finds_none(&mut rig, &did);
    assert_eq!(rig.tells(says(second)), ["close gone"]);
    assert_eq!(rig.decided()[1], "malformed 2 Some(Generation)");
}

/// An event waiting unsorted is saved with the rules it was judged by, which
/// it shares with Core's record of them, each once.
#[test]
fn a_waiting_event_is_saved_with_the_rules_it_was_judged_by() {
    let make = || {
        let mut rig = Rig::listening_with(&[APP]);
        begin(&mut rig);
        let client = super::drain::ids(9, -4, 0);
        rig.heard(win(EventKind::Foreground, client)).nothing();
        rig
    };
    let (kept, mut twin) = (make(), make());
    let holds = [
        r#""rules":[{"number":1,"modules":{}},{"number":2,"modules":{}}]"#,
        r#""rules":{"_not_send":null,"newest":2,"older":[1],"used":[1,1]}"#,
        r#""rules":1,"cause""#,
    ];
    restore_into(&kept, &mut twin, &holds, restoring());
}

/// Begins a generation of a module for every program and one for each of the
/// programs `app40` and `app50`, each with one rule on windows, named for it.
fn begin_for_programs(rig: &mut Rig) {
    let module = |name: &str, applications| {
        let rule = WindowRule::ReadWith {
            backend: verbatim_model::Backend::Msaa,
            when: Matcher::Fact(WindowFact::MissingApplicationVersion),
        };
        let module = Module {
            applications,
            window_rules: vec![Rule {
                id: RuleId::new(format!("in-{name}")).expect("a rule's name"),
                rule,
            }],
            refusals: Vec::new(),
            event_rules: Vec::new(),
            control_rules: Vec::new(),
        };
        let name = ModuleName::new(name).expect("a module's name");
        (name, std::sync::Arc::new(module))
    };
    let of = |name| Applications::Programs {
        names: OneOrMore::new([ProgramName::new(name).expect("a program's name")])
            .expect("one name"),
        sleep_mode: false,
    };
    let modules = BTreeMap::from([
        module("any", Applications::Any),
        module("app40", of("app40")),
        module("app50", of("app50")),
    ]);
    rig.read(|core| {
        core.rules.begin(modules).expect("a generation");
    });
}

/// A program heard of by a `WinEvent` alone is named by the read of its window,
/// so its outpost starts with its rules, launched for it or taken from those
/// kept ready; one Core knows by its key alone, as an outpost's answer names it,
/// is named as it is opened, before the job that records it has its turn.
#[test]
fn an_outpost_is_given_its_programs_rules_with_its_program() {
    let assigned = "assign 40 by in-any, in-app40";
    let cases: [(bool, bool, &[&str]); 4] = [
        (
            false,
            true,
            &[
                "watch 40 created 1",
                "open 40",
                "launch Outpost",
                assigned,
                "ask 40 Read",
            ],
        ),
        (
            true,
            true,
            &[
                "watch 40 created 1",
                "open 40",
                assigned,
                "ask 40 Read",
                "launch Outpost",
            ],
        ),
        (
            false,
            false,
            &["open 40", "launch Outpost", assigned, "ask 40 Activate"],
        ),
        (
            true,
            false,
            &["open 40", assigned, "ask 40 Activate", "launch Outpost"],
        ),
    ];
    for (pooled, heard, expected) in cases {
        let mut rig = if pooled { Rig::pooled() } else { Rig::new() };
        rig.listening();
        begin_for_programs(&mut rig);
        let mut did = if heard {
            let focus = win(EventKind::MsaaFocus, super::msaa::client(0));
            assert_eq!(rig.heard(focus), [super::drain::reads(&[9])]);
            let read = WindowRead::Found {
                facts: super::drain::under_top(9),
                program: named(ProcessKey::Run(APP.run())),
            };
            let window = verbatim_model::WindowHandle::of::<9>();
            let work = rig.work.expect("a work was begun");
            let done = WorkDone::Acceptance(vec![(window, read)]);
            rig.step(Input::worked(work, Some(done)))
        } else {
            rig.probe(|cx| ask(cx, APP, 1))
        };
        if !pooled {
            did = did.and(rig.ready(APP));
        }
        assert_eq!(did, expected, "pooled {pooled}, heard {heard}");
        let names = rig.reducer.core().names.names();
        assert!(
            names.contains(&"40 created 1 app40".to_owned()),
            "{names:?}"
        );
    }
}

/// An outpost launched for its program is given the rules in force as its
/// process runs, not those of when it was asked for.
#[test]
fn an_outpost_is_given_the_newest_rules_as_it_is_told_its_program() {
    let mut rig = Rig::new();
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    begin_for_programs(&mut rig);
    assert_eq!(rig.ready(APP), ["assign 40 by in-any, in-app40"]);
}

/// A program whose name no read gave is told of once in the log, and its
/// outpost is given only the rules for every program; a later read that gives
/// its name names it.
#[test]
fn a_program_with_no_name_has_only_the_rules_for_every_program() {
    let unnamed = || {
        FromListener::Process(Program {
            key: ProcessKey::Run(APP.run()),
            name: AppName::NotRead,
        })
    };
    for (nameless, assigned) in [
        (true, "assign 40 by in-any"),
        (false, "assign 40 by in-any, in-app40"),
    ] {
        let mut rig = Rig::listening_with(&[]);
        begin_for_programs(&mut rig);
        assert_eq!(rig.tells(unnamed()), ["watch 40 created 1"]);
        rig.tells(unnamed()).nothing();
        if nameless {
            rig.nameless.insert(40);
        }
        let asked = rig.probe(|cx| ask(cx, APP, 1));
        assert_eq!(asked, ["open 40", "launch Outpost"]);
        assert_eq!(rig.ready(APP), [assigned, "ask 40 Activate"]);
        assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
        assert_eq!(rig.decided(), ["unnamed 40"]);
    }
}
