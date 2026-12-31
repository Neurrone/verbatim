//! The rules' generations through Core: what a listener is told as it
//! starts, the generation an event is judged by, and what the rule does that puts
//! the content of a window inside in the place of a focus.

use std::collections::BTreeMap;
use std::sync::Arc;

use verbatim_model::objects::{MsaaIds, WindowRelation, objid};
use verbatim_model::property::{PropertyId, PropertyValue, PropertyValue::Flag};
use verbatim_model::window::RawWindow;
use verbatim_model::{
    NotificationKind, NotificationProcessing, Role, State, StateSet, WindowHandle,
};
use verbatim_protocol::peer::batch::{Done, Missing, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{
    AppName, EventKind, FromListener, ListenerTell, NoAnswer, NodeApi, NodeWindow, Outcome,
    ProcessKey, Program, ProgramOf, PropertyRead, PropertyReads, PropertySet as _,
    ReaderUiaFocusTell, UiaEvent, fixtures,
};
use verbatim_rule_types::{
    Applications, FurtherFact, Matcher, Module, ModuleName, OneOrMore, OrMissing, Origin,
    ProgramName, Rule, RuleId, RulesGeneration, RulesInUse, WindowFact, WindowRule,
};

mod around;
mod arrival;
pub(super) mod controls;
mod handed_back;
mod object;
mod redirect;
pub(super) mod turn;

use super::inputs::NodeRead;
use super::rig::{Rig, module_of, named};
use super::saved::{restore_into, restoring};
use super::{APP, drain::win, inputs, msaa};
use crate::machinery::links::Peer;
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::machinery::work::FocusWindowRead;
use crate::{Input, Posted, WindowRead, WorkDone};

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
            "ended Listener.1",
            "exited Listener.1 Deliberate(PipeClosed)",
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
    assert_eq!(decided, ["malformed Listener.1 Some(Generation)"]);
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
            "malformed Listener.1 Some(Generation)",
            "ended Listener.1",
            "exited Listener.1 Deliberate(PipeClosed)"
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
    assert_eq!(rig.decided()[1], "malformed Listener.1 Some(Generation)");
}

/// An event waiting unsorted is saved with the rules it was judged by, which it shares
/// with Core's record of them, and which it alone holds once the listener uses them no
/// more.
#[test]
fn a_waiting_event_is_saved_with_the_rules_it_was_judged_by() {
    let make = || {
        let mut rig = Rig::listening_with(&[APP]);
        begin(&mut rig);
        let client = super::drain::ids(9, objid::CLIENT, 0);
        rig.heard(win(EventKind::Foreground, client)).nothing();
        rig
    };
    let first_held = |rig: &Rig| {
        let rules = &rig.reducer.core().rules;
        rules.held(RulesGeneration::FIRST).map(Arc::strong_count)
    };
    let (kept, mut twin) = (make(), make());
    let event = r#""rules":1,"cause""#;
    restore_into(&kept, &mut twin, &[event], restoring());
    assert_eq!(first_held(&twin), Some(2), "Core's own and the event's");
    // The listener's word, with the event still unsorted.
    twin.reducer.change_ahead(|core| {
        let second = RulesInUse::only(core.rules.newest().number());
        assert!(core.rules.in_use(second));
    });
    let mut again = make();
    let first = r#""rules":[{"number":1,"windows_build":null,"modules":{"rig":"#;
    restore_into(&twin, &mut again, &[first, event], restoring());
    assert_eq!(first_held(&again), None);
}

/// Begins a generation of a module for every program and one for each of the
/// programs `app40` and `app50`, each with one rule on windows, named for it.
fn begin_for_programs(rig: &mut Rig) {
    let module = |name: &str, applications| {
        let rule = WindowRule::ReadWith {
            backend: verbatim_model::Backend::Msaa,
            when: Matcher::Fact(WindowFact::Further(FurtherFact::ApplicationVersion(
                OrMissing::Missing,
            ))),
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

/// Every outpost is given the rules on windows of every program, since it meets
/// windows of others than its own: those in force as its process runs, not
/// those of when it was asked for, launched for its program or taken from those
/// kept ready.
#[test]
fn an_outpost_is_given_the_newest_rules_of_every_program() {
    let assigned = "assign 40 by in-any, in-app40, in-app50";
    let mut rig = Rig::new();
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    begin_for_programs(&mut rig);
    assert_eq!(rig.ready(APP), [assigned]);
    let mut rig = Rig::pooled();
    begin_for_programs(&mut rig);
    assert_eq!(rig.serve(APP), ["open 40", assigned, "launch Outpost"]);
}

/// A module of `applications` that reads the class `RAIL_WINDOW` through
/// `backend`.
fn reads_with(applications: &str, backend: &str) -> BTreeMap<ModuleName, std::sync::Arc<Module>> {
    let text = format!(
        "applications = {applications}\n[[window-rules]]\nid = \"a\"\n[window-rules.match]\n\
         window-class = \"RAIL_WINDOW\"\n[window-rules.action]\nread-with = \"{backend}\""
    );
    module_of("reads", &text)
}

/// What Core does with an MSAA focus in a window of class `RAIL_WINDOW` that is
/// of the program `owner`, told as judged by the generation `rules`: what it
/// asks, or why it refuses it.
fn msaa_focus(rig: &mut Rig, rules: RulesGeneration, owner: ProgramOf) -> Vec<String> {
    let focus = win(EventKind::MsaaFocus, super::msaa::client(0));
    let tell = Box::new(focus);
    assert_eq!(
        rig.tells(FromListener::Event { rules, tell }),
        [super::drain::reads(&[9])]
    );
    let mut facts = super::drain::under_top(9);
    facts.window.raw.class = verbatim_model::class::Class::of("RAIL_WINDOW");
    let read = WindowRead::Found {
        facts,
        program: named(ProcessKey::Run(APP.run())),
        owner,
    };
    let window = verbatim_model::WindowHandle::of::<9>();
    let work = rig.work.expect("a work was begun");
    let done = WorkDone::Acceptance(vec![(window, read)]);
    let did = rig.step(Input::worked(work, Ok(done)));
    if did == [""; 0] {
        return rig.decided();
    }
    assert_eq!(did, ["ask 40 Read"]);
    // Asked of the window whether it has a provider, or of the object itself.
    vec!["asked".to_owned()]
}

/// Whether Core takes a UI Automation focus in a window of class `RAIL_WINDOW`
/// that is of the program `owner`, told as judged by the generation `rules`.
fn takes_uia_focus(rig: &mut Rig, rules: RulesGeneration, owner: ProgramOf) -> bool {
    let window = NodeWindow {
        program: owner,
        ..fixtures::window(1)
    };
    let tell = ListenerTell::UiaFocus(ReaderUiaFocusTell {
        element: fixtures::told_in(7, window),
        ..fixtures::focus(7)
    });
    let tell = Box::new(tell);
    let did = rig.tells(FromListener::Event { rules, tell });
    if did == [""; 0] {
        assert_eq!(rig.decided(), ["refused NotNative"]);
        return false;
    }
    assert_eq!(did, ["ask Listener Read Ancestors"]);
    true
}

/// Two generations that read one window through different APIs, and an event of
/// each: each is judged by its own, whichever is in force.
#[test]
fn an_event_is_judged_on_its_window_by_its_own_rules() {
    let owner = || ProgramOf::Owner(named(ProcessKey::Run(APP.run())));
    let begun = || {
        let mut rig = Rig::listening_with(&[APP]);
        let second = rig.read(|core| {
            let begun = core.rules.begin(reads_with("\"any\"", "msaa"));
            begun.expect("a generation").number()
        });
        (rig, second)
    };
    let (mut rig, second) = begun();
    let first = RulesGeneration::FIRST;
    assert!(!takes_uia_focus(&mut rig, second, owner()));
    assert!(takes_uia_focus(&mut rig, first, owner()));
    let (mut rig, second) = begun();
    assert_eq!(msaa_focus(&mut rig, first, owner()), ["refused UiaWindow"]);
    assert_eq!(msaa_focus(&mut rig, second, owner()), ["asked"]);
}

/// A window is judged by the rules for the program that owns it, not for the
/// one that serves it, as a console's host does; and by those for every program
/// alone where its owner was not read.
#[test]
fn a_window_is_judged_by_the_rules_for_its_owner() {
    let client = || {
        ProgramOf::Owner(Program {
            name: AppName::of("client"),
            ..named(ProcessKey::Unopenable(verbatim_model::Pid::of::<41>()))
        })
    };
    let host = || ProgramOf::Owner(named(ProcessKey::Run(APP.run())));
    for (owner, is_uia) in [
        (client(), true),
        (host(), false),
        (ProgramOf::Unreadable, false),
    ] {
        let of_client = || {
            let modules = reads_with("[\"client\"]", "uia");
            let mut rig = Rig::listening_with(&[APP]);
            let rules = rig.read(|core| {
                let begun = core.rules.begin(modules);
                begun.expect("a generation").number()
            });
            (rig, rules)
        };
        let (mut rig, rules) = of_client();
        let taken = takes_uia_focus(&mut rig, rules, owner.clone());
        assert_eq!(taken, is_uia, "{owner:?}");
        let (mut rig, rules) = of_client();
        let did = msaa_focus(&mut rig, rules, owner.clone());
        let wanted = if is_uia { "refused UiaWindow" } else { "asked" };
        assert_eq!(did, [wanted], "{owner:?}");
    }
}

/// A rule that names the version of a window's program is left to the window's
/// probe, which Core asks for though another rule would decide without it. One
/// that gives the window another class by it is refused as its file is loaded.
#[test]
fn a_rule_by_version_is_left_to_the_probe() {
    let text = |action: &str| {
        format!(
            "applications = \"any\"\n\
             [[window-rules]]\nid = \"a\"\n\
             [window-rules.match]\nraw-window-class = \"RAIL_WINDOW\"\n\
             application-version.at-least = \"16\"\n[window-rules.action]\n{action}\n\
             [[window-rules]]\nid = \"b\"\n\
             [window-rules.match]\nraw-window-class = \"RAIL_WINDOW\"\n\
             [window-rules.action]\nread-with = \"msaa\""
        )
    };
    let supported = crate::Core::supported();
    let load = |text: &str| verbatim_extension_rules::load(text, Origin::BuiltIn, &supported);
    let reads = text("read-with = \"uia\"");
    load(&reads).expect("the rule loads");
    let mut rig = Rig::listening_with(&[APP]);
    let rules = rig.read(move |core| {
        let begun = core.rules.begin(module_of("by-version", &reads));
        begun.expect("a generation").number()
    });
    let owner = ProgramOf::Owner(named(ProcessKey::Run(APP.run())));
    assert_eq!(msaa_focus(&mut rig, rules, owner), ["asked"]);
    let asked = rig.read.take().expect("a read");
    assert!(asked.contains("UiaProvider"), "{asked}");

    let refusals = load(&text("read-class-as = \"Edit\"")).expect_err("a refusal");
    let said: Vec<String> = refusals.iter().map(ToString::to_string).collect();
    let [said] = said.as_slice() else {
        panic!("{said:?}");
    };
    assert!(said.contains("application-version"), "{said}");
}

/// The rule that a window of the class `RAIL_WINDOW` and the control id 7 is
/// Word's.
fn word_by_its_control_id() -> BTreeMap<ModuleName, std::sync::Arc<Module>> {
    let text = "applications = \"any\"\n[[window-rules]]\nid = \"a\"\n[window-rules.match]\n\
                raw-window-class = \"RAIL_WINDOW\"\nwindow-control-id = 7\n\
                [window-rules.action]\nread-class-as = \"_WwG\"\n\
                [[window-rules]]\nid = \"b\"\n[window-rules.match]\n\
                raw-window-class = \"RAIL_WINDOW\"\n[window-rules.action]\nread-with = \"uia\"";
    module_of("word", text)
}

/// That a control is in a window of the class `RAIL_WINDOW` and the control id
/// `id`.
fn in_rail_window(id: i32) -> PropertyRead {
    let window = RawWindow {
        control_id: id,
        ..fixtures::raw_window("RAIL_WINDOW")
    };
    super::inputs::has(PropertyId::RawWindow, PropertyValue::RawWindow(window))
}

/// The class of a control's window is judged by the control id read with it.
#[test]
fn a_controls_window_is_judged_by_the_control_id_read_with_it() {
    use super::inputs::answers;
    use crate::features::{AncestryRead as _, ControlRead};
    let mut rig = Rig::new();
    let rules = rig.read(|core| {
        let begun = core.rules.begin(word_by_its_control_id());
        std::sync::Arc::clone(begun.expect("a generation"))
    });
    for (id, seen) in [(7, "_WwG"), (8, "RAIL_WINDOW")] {
        let given = [in_rail_window(id)];
        let read = ControlRead::parse(answers::<ControlRead>(given)).expect("the set asked for");
        let (_, _, read) = read.split(NodeApi::Msaa, rules.on(None));
        assert_eq!(read.window_class(), Some(seen), "{id}");
    }
}

/// The object with the focus is judged by the control id read with it, of its
/// own window: that of the window with the focus is another's where the object is
/// in another window.
#[test]
fn the_focus_is_judged_by_the_control_id_of_its_own_window() {
    use super::inputs::{answers, has, identified};
    use super::startup::{FOCUS_READ, READS, answered, program};
    use crate::features::CandidateRead;
    use crate::machinery::queue::last_focus::CaretEvents;
    for (window, focused, own, judged) in [
        (9, 7, 7, Some(CaretEvents::IgnoresWordDocument)),
        (9, 8, 8, None),
        (8, 8, 7, Some(CaretEvents::IgnoresWordDocument)),
        (8, 7, 8, None),
    ] {
        let mut rig = Rig::pooled();
        rig.read(|core| {
            core.rules
                .begin(word_by_its_control_id())
                .expect("a generation");
        });
        rig.listening();
        assert_eq!(rig.step(Input::Posted(Posted::Hooked)), [READS]);
        let mut found = program("RAIL_WINDOW");
        if let FocusWindowRead::Program { facts, .. } = &mut found {
            facts.window.raw.control_id = focused;
        }
        let assigned = "assign 40 by a, b";
        let asked = FOCUS_READ.map(|did| if did == "assign 40" { assigned } else { did });
        assert_eq!(answered(&mut rig, found), asked);
        let given = [
            has(PropertyId::Role, PropertyValue::Role(Role::Document)),
            has(PropertyId::HasTextPattern, PropertyValue::Flag(true)),
            in_rail_window(own),
        ];
        let read = identified(20, window, answers::<CandidateRead>(given));
        let did = super::msaa::answers(&mut rig, vec![Done::Read(read)]);
        assert_eq!(did, ["ask 40 Read Ancestors"]);
        // The job goes on to read the ancestors.
        let target = rig.reducer.core().queue.last_focus().caret_target();
        let caret = target.and_then(|(caret, _)| caret.judged());
        assert_eq!(caret, judged, "window {window} of id {own}");
    }
}

/// The rules of `origin` whose one, `refused`, refuses what `matched` says, written
/// after its id, of the programs `applications`.
pub(super) fn refusal(applications: &str, matched: &str, origin: Origin) -> Module {
    ruled(applications, &[("refuse", matched)], origin)
}

/// The rules of `origin`, each of `rules` what it does to the event that its match
/// says, named so with a `d` after it, of the programs `applications`. One that gives the
/// focus away has the path after a space.
fn ruled(applications: &str, rules: &[(&str, impl AsRef<str>)], origin: Origin) -> Module {
    let rules = rules.iter().map(|(does, matched)| {
        let matched = matched.as_ref();
        let (key, does) = does.split_once(' ').unwrap_or(("event", does));
        format!(
            "[[event-rules]]\nid = \"{does}d\"\n{matched}\n\
             [event-rules.action]\n{key} = \"{does}\"\n"
        )
    });
    let rules: String = rules.collect();
    let text = format!("applications = {applications}\n{rules}");
    let loaded = verbatim_extension_rules::load(&text, origin, &crate::Core::supported());
    let loaded = loaded.unwrap_or_else(|refusals| panic!("{refusals:#?}\n{text}"));
    loaded.held().0
}

/// The rules of `origin` of the application, each what it does to an event of `kind`,
/// read through `backend`, that its match says, with the rig's own on windows.
fn on_events((backend, kind): (&str, &str), rules: &[(&str, &str)], origin: Origin) -> Module {
    let rules = rules.iter().map(|(does, on)| {
        let of = format!("backend = \"{backend}\"\n[event-rules.match]\nkind = \"{kind}\"");
        (*does, format!("{of}\n{on}"))
    });
    let rules: Vec<_> = rules.collect();
    with_rigs_windows(ruled("[\"app40\"]", &rules, origin))
}

/// `module` with the rig's own rules on windows for its own.
pub(super) fn with_rigs_windows(mut module: Module) -> Module {
    let rigs = super::rig::rigs_module();
    let rigs = &rigs.outcome().expect("it loads").module().window_rules;
    module.window_rules.clone_from(rigs);
    module
}

/// Begins the generation of that rule for every program, an installed module's, so
/// that Core judges it whatever it names.
pub(super) fn begin_with(rig: &mut Rig, matched: &str) -> RulesGeneration {
    begin_module(rig, refusal("\"any\"", matched, Origin::Installed))
}

pub(super) fn begin_module(rig: &mut Rig, module: Module) -> RulesGeneration {
    let name = ModuleName::new("test").expect("a module's name");
    let modules = BTreeMap::from([(name, std::sync::Arc::new(module))]);
    rig.read(|core| core.rules.begin(modules).expect("a generation").number())
}

/// The control of a dialog that says it has the focus, in the window 9, and the content
/// of the window 10 inside it.
const ITEM: MsaaIds = msaa::client(3);
const FIELD: MsaaIds = MsaaIds {
    window: WindowHandle::of::<10>(),
    child: 0,
    ..ITEM
};
/// What Core asks once the item says it is focused, and once a window inside is found.
const ASKS_INSIDE: [&str; 1] = ["work FocusInside(WindowHandle(9))"];
const ASKS_CONTENT: [&str; 1] = ["ask 40 Read Read"];
/// The line of a rule that puts a window's content in the item's place.
const SWAPS: &str = "by test use-inner-windowd: inner window";

/// Core with the rule that puts what is in a window inside one of the class `Edit` in
/// the place of its focus, and `rules` after it.
fn swapping(rules: &[(&str, &str)]) -> (Rig, RulesGeneration) {
    let rules = [&[("use-inner-window", "window-class = \"Edit\"")], rules].concat();
    let module = on_events(("msaa", "focus"), &rules, Origin::BuiltIn);
    let mut rig = Rig::listening_with(&[APP]);
    let rules = begin_module(&mut rig, module);
    (rig, rules)
}

/// `read` with `value` as what `id` answered.
pub(super) fn telling(mut read: NodeRead, id: PropertyId, value: PropertyValue) -> NodeRead {
    let told = read.values.0.iter_mut().find(|each| each.id == id);
    *told.expect("a property the read asks") = inputs::has(id, value);
    read
}

fn called(read: NodeRead, name: &str) -> NodeRead {
    telling(read, PropertyId::Name, PropertyValue::Text(name.to_owned()))
}

/// The object `ids` as a candidate's read finds it, the node `number`.
fn found_as(number: u64, ids: MsaaIds, role: Role, focused: bool) -> Done {
    let program = ProgramOf::Owner(named(ProcessKey::Run(fixtures::RUN)));
    let read = msaa::candidate(number, ids, focused);
    let read = inputs::windowed(read, |window| window.program = program);
    Done::Read(telling(read, PropertyId::Role, PropertyValue::Role(role)))
}

/// What Core does with a focus told of the item, a button that says whether it is
/// `focused`, the node 21.
fn item_told(rig: &mut Rig, rules: RulesGeneration, focused: bool) -> Vec<String> {
    let tell = Box::new(win(EventKind::MsaaFocus, ITEM));
    let did = rig.tells(FromListener::Event { rules, tell });
    assert_eq!(rig.pumped(did).all(), [super::drain::reads(&[9])]);
    let did = rig.accepts([fixtures::window_of_class(9, "Edit")]);
    assert_eq!(did.all(), ["ask 40 Read"]);
    msaa::answers(rig, vec![found_as(21, ITEM, Role::Button, focused)]).all()
}

/// What Core does as its shell finds the window 10, of the class `class`, inside the
/// item's, or none that a program answers for.
fn found_inside(rig: &mut Rig, class: Option<&str>) -> Vec<String> {
    let facts = class.map(|class| fixtures::window_of_class(10, class));
    let number = rig.work.take().expect("the work was begun");
    let did = rig.step(Input::worked(number, Ok(WorkDone::FocusInside(facts))));
    did.all()
}

/// What Core does as the content of that window answers with `content`, beside the
/// item's name and shortcut.
fn content_told(rig: &mut Rig, class: &str, content: Done) -> Vec<String> {
    assert_eq!(found_inside(rig, Some(class)), ASKS_CONTENT);
    let taken = [
        (PropertyId::Name, "Font:"),
        (PropertyId::KeyboardShortcut, "Alt+f"),
    ];
    let taken = taken.map(|(id, text)| inputs::has(id, PropertyValue::Text(text.to_owned())));
    let taken = fixtures::msaa_read(21, 9, PropertyReads(taken.to_vec()));
    msaa::answers(rig, vec![content, Done::Read(taken)]).all()
}

/// The field, an edit field that does not say it is focused, as the node 22.
fn field_told(rig: &mut Rig, rules: RulesGeneration) -> Vec<String> {
    assert_eq!(item_told(rig, rules, true), ASKS_INSIDE);
    content_told(rig, "Field", found_as(22, FIELD, Role::EditableText, false))
}

/// What Core says as the focus reads as `read`, below the dialog.
fn said_as(rig: &mut Rig, read: NodeRead) -> Vec<String> {
    let role = PropertyValue::Role(Role::Group);
    let dialog = telling(msaa::ancestor(30, 9, false), PropertyId::Role, role);
    let above = inputs::walk(
        vec![called(dialog, "Format")],
        ReaderCrossingWalkEnd::Exhausted,
    );
    let did = msaa::answers(rig, vec![inputs::committed_read(read), above]);
    let did = inputs::with_text_read(rig, did, "text");
    let said = did.into_iter().filter(|line| line.starts_with("say "));
    said.collect()
}

/// The field's read as the focus, with a name of its own.
fn field() -> NodeRead {
    let read = called(msaa::object(22, FIELD, false), "own");
    telling(
        read,
        PropertyId::Role,
        PropertyValue::Role(Role::EditableText),
    )
}

/// The content of the window with the keyboard comes in the item's place: with the
/// item's name and shortcut, below the content of the item's window, and with no test of
/// its own focused state. A refusal by what the event carries is not judged on it.
#[test]
fn the_field_inside_takes_the_place_of_its_item() {
    let refuse = ("refuse", "child-id = 0");
    let (mut rig, rules) = swapping(&[refuse]);
    assert_eq!(field_told(&mut rig, rules), [msaa::MSAA_READ]);
    let walk = &rig.steps_asked[1];
    let from = "start: MsaaWindow(WindowHandle(9))";
    assert!(
        walk.contains(from) && walk.contains("include_start: true"),
        "{walk}"
    );
    let said = ["say Format Group", "say Font: EditableText Alt+ f"];
    assert_eq!(said_as(&mut rig, field()), said);
    assert_eq!(rig.decided(), [SWAPS]);
}

/// The rules after it, and the repeat, are judged on the field: another focus on the
/// item is the field's again.
#[test]
fn what_comes_after_is_judged_on_the_field() {
    let refuse = |role| [("refuse", role)];
    let (mut rig, rules) = swapping(&refuse("role = \"button\""));
    assert_eq!(field_told(&mut rig, rules), [msaa::MSAA_READ]);
    assert_eq!(rig.decided(), [SWAPS]);
    let (mut rig, rules) = swapping(&refuse("role = \"editable-text\""));
    assert_eq!(field_told(&mut rig, rules), [""; 0]);
    let refused = "by test refused: refused by its object";
    assert_eq!(rig.decided(), [SWAPS, refused]);

    for (role, again) in [("button", false), ("editable-text", true)] {
        let on = format!("role = \"{role}\"");
        let (mut rig, rules) = swapping(&[("allow-repeat", &on)]);
        assert_eq!(field_told(&mut rig, rules), [msaa::MSAA_READ]);
        let said = said_as(&mut rig, field());
        let _ = rig.decided();
        let did = field_told(&mut rig, rules);
        if again {
            assert_eq!(did, [msaa::MSAA_READ]);
            assert_eq!(said_as(&mut rig, field()), said);
            let repeated = "by test allow-repeatd: allowed to repeat";
            assert_eq!(rig.decided(), [SWAPS, repeated]);
        } else {
            assert_eq!(did, [""; 0]);
            assert_eq!(rig.decided(), [SWAPS, "repeat"]);
        }
    }
}

/// The item keeps its place where the keyboard is in no window inside its own, in one
/// that the rule matches too, or in one that hangs or goes before its content is read.
/// One that does not say it is focused is not asked at all.
#[test]
fn an_item_with_no_field_to_read_keeps_its_place() {
    for found in [None, Some("Edit")] {
        let (mut rig, rules) = swapping(&[]);
        assert_eq!(item_told(&mut rig, rules, true), ASKS_INSIDE);
        let case = format!("{found:?}");
        let did = found_inside(&mut rig, found);
        assert_eq!(did, [msaa::MSAA_READ], "{case}");
        assert!(
            rig.steps_asked[1].contains("include_start: false"),
            "{case}"
        );
        let item = called(msaa::object(21, ITEM, true), "own");
        let said = ["say Format Group", "say own"];
        assert_eq!(said_as(&mut rig, item), said, "{case}");
        assert_eq!(rig.decided(), [""; 0], "{case}");
    }
    let failed = [(); 2].map(|()| StepOutcome::NotThere(Missing::Object));
    for (answer, why) in [
        (Outcome::NotThere, "rules unjudged NotThere"),
        (inputs::answered(failed), "no object Unread(Step(NotThere))"),
    ] {
        let (mut rig, rules) = swapping(&[]);
        assert_eq!(item_told(&mut rig, rules, true), ASKS_INSIDE);
        assert_eq!(found_inside(&mut rig, Some("Field")), ASKS_CONTENT);
        assert_eq!(rig.answer(APP, answer), [msaa::MSAA_READ], "{why}");
        assert!(rig.steps_asked[1].contains("include_start: false"), "{why}");
        assert_eq!(rig.decided(), [why]);
    }

    let (mut rig, rules) = swapping(&[]);
    assert_eq!(item_told(&mut rig, rules, false), ["ask 40 Ancestors"]);
}

/// A list view inside, one of whose items has the focus, refuses the focus: NVDA makes
/// the item an object of the dialog's own window, which is not the one with the
/// keyboard. The list takes the place where it names no such item. Another list is asked
/// for none, since the event was of a child.
#[test]
fn a_list_view_inside_with_an_item_focused_is_refused() {
    let item = MsaaIds { child: 4, ..FIELD };
    let (mut rig, rules) = swapping(&[]);
    assert_eq!(item_told(&mut rig, rules, true), ASKS_INSIDE);
    let content = found_as(22, item, Role::ListItem, true);
    let did = content_told(&mut rig, "SysListView32", content);
    assert_eq!(did, [""; 0]);
    assert_eq!(rig.decided(), [SWAPS, "refused InnerItem"]);

    let (mut rig, rules) = swapping(&[]);
    assert_eq!(item_told(&mut rig, rules, true), ASKS_INSIDE);
    let list = found_as(22, FIELD, Role::List, false);
    let did = content_told(&mut rig, "SysListView32", list);
    assert_eq!(did, [msaa::MSAA_READ]);
    assert_eq!(rig.decided(), [SWAPS]);

    for (class, asks) in [("SysListView32", "ListChild"), ("ListBox", "No")] {
        let (mut rig, rules) = swapping(&[]);
        assert_eq!(item_told(&mut rig, rules, true), ASKS_INSIDE);
        assert_eq!(found_inside(&mut rig, Some(class)), ASKS_CONTENT);
        let content = &rig.steps_asked[0];
        assert!(content.contains(&format!("redirect: {asks}")), "{content}");
    }
}
