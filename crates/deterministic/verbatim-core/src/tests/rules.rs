//! The rules' generations through Core: what a listener is told as it
//! starts, and the generation an event is judged by.

use std::collections::BTreeMap;

use verbatim_model::objects::{WindowRelation, objid};
use verbatim_model::property::{PropertyId, PropertyValue, PropertyValue::Flag};
use verbatim_model::window::RawWindow;
use verbatim_model::{NotificationKind, NotificationProcessing, Role, State, StateSet};
use verbatim_protocol::peer::batch::Done;
use verbatim_protocol::peer::{
    AppName, EventKind, FromListener, ListenerTell, NoAnswer, NodeApi, NodeWindow, Outcome,
    ProcessKey, Program, ProgramOf, PropertyRead, PropertyReads, PropertySet as _,
    ReaderUiaFocusTell, UiaEvent, fixtures,
};
use verbatim_rule_types::{
    Applications, FurtherFact, Matcher, Module, ModuleName, OneOrMore, OrMissing, Origin,
    ProgramName, Rule, RuleId, RulesGeneration, RulesInUse, WindowFact, WindowRule,
};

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

/// An event waiting unsorted is saved with the rules it was judged by, which
/// it shares with Core's record of them, each once.
#[test]
fn a_waiting_event_is_saved_with_the_rules_it_was_judged_by() {
    let make = || {
        let mut rig = Rig::listening_with(&[APP]);
        begin(&mut rig);
        let client = super::drain::ids(9, objid::CLIENT, 0);
        rig.heard(win(EventKind::Foreground, client)).nothing();
        rig
    };
    let (kept, mut twin) = (make(), make());
    let holds = [
        r#""rules":[{"number":1,"windows_build":null,"modules":{"rig":"#,
        r#"{"number":2,"windows_build":null,"modules":{}}]"#,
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
        let (_, _, read) = read.split(None, NodeApi::Msaa, rules.on(None));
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
/// says, named so with a `d` after it, of the programs `applications`.
fn ruled(applications: &str, rules: &[(&str, &str)], origin: Origin) -> Module {
    let rules = rules.iter().map(|(does, matched)| {
        format!(
            "[[event-rules]]\nid = \"{does}d\"\n{matched}\n\
             [event-rules.action]\nevent = \"{does}\"\n"
        )
    });
    let rules: String = rules.collect();
    let text = format!("applications = {applications}\n{rules}");
    let loaded = verbatim_extension_rules::load(&text, origin, &crate::Core::supported());
    let loaded = loaded.unwrap_or_else(|refusals| panic!("{refusals:#?}\n{text}"));
    loaded.held().0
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

/// What the rig's last event came to, told by `tell` as judged by `module`'s rule:
/// whether that refused it, when both lines are on its trace and the last queued
/// focus is what it was.
fn is_refused(module: Module, tell: ListenerTell) -> bool {
    let mut rig = Rig::listening_with(&[APP]);
    super::drain::msaa_focus_committed(&mut rig);
    let rules = begin_module(&mut rig, module);
    rig.decided();
    rig.logged.clear();
    let queued = |rig: &mut Rig| rig.read(|core| format!("{:?}", core.queue.last_focus()));
    let before = queued(&mut rig);
    let tell = Box::new(tell);
    let did = rig.tells(FromListener::Event { rules, tell });
    let mut did = rig.pumped(did).all();
    if did == [super::drain::reads(&[9])] {
        let mut facts = super::drain::under_top(9);
        facts.window.raw = RawWindow {
            control_id: 7,
            ..fixtures::raw_window("Grid")
        };
        facts.parent = Some(fixtures::raw_window("Bar"));
        facts.root.raw = fixtures::raw_window("Top");
        did = rig.accepts([facts]).all();
    }
    let decided = rig.decided();
    if !decided.contains(&"refused RuleByEvent".to_owned()) {
        assert!(!decided.iter().any(|line| line.starts_with("by ")));
        return false;
    }
    assert_eq!(
        decided,
        ["by test refused Word(Refuse)", "refused RuleByEvent"]
    );
    assert_eq!(did, [""; 0]);
    let told = rig.told.last().copied();
    assert!(rig.logged.iter().all(|(trace, _)| *trace == told));
    assert_eq!(queued(&mut rig), before);
    true
}

/// Core judges a refusal by each fact that an MSAA event brings: of a focus, which
/// joins at once, and of a change, which waits. One that names another kind or
/// another program refuses nothing.
#[test]
fn an_msaa_event_is_refused_by_what_it_brought() {
    let judged = |of: (EventKind, &str), ids, applications: &str, matched: &str| {
        let matched = format!(
            "backend = \"msaa\"\n[event-rules.match]\nkind = \"{}\"\n{matched}",
            of.1
        );
        let module = refusal(applications, &matched, Origin::Installed);
        is_refused(module, win(of.0, ids))
    };
    let app = "[\"app40\"]";
    let numbered = verbatim_model::objects::MsaaIds {
        object: 3,
        child: 2,
        ..super::msaa::client(0)
    };
    let kinds = [
        (EventKind::MsaaFocus, "focus"),
        (EventKind::ValueChange, "value-change"),
    ];
    for of in kinds {
        for (matched, wanted) in [
            ("raw-window-class = \"Grid\"", true),
            ("raw-window-class = \"List\"", false),
            ("window-class = \"Grid\"", true),
            ("parent-window-class = \"Bar\"", true),
            ("parent-window-class.missing = true", false),
            ("top-level-window-class = \"Top\"", true),
            ("window-control-id = 7", true),
            ("window-control-id = 8", false),
            ("object-id = 3\nchild-id = 2", true),
            ("object-id = 3\nchild-id = 0", false),
        ] {
            assert_eq!(
                judged(of, numbered, app, matched),
                wanted,
                "{of:?} {matched}"
            );
        }
        let content = "is-window-content = true";
        assert!(judged(of, super::msaa::client(0), app, content), "{of:?}");
        for (applications, wanted) in [("\"any\"", true), ("[\"app50\"]", false)] {
            let matched = "raw-window-class = \"Grid\"";
            assert_eq!(
                judged(of, numbered, applications, matched),
                wanted,
                "{of:?}"
            );
        }
    }
    assert!(!judged((EventKind::MsaaFocus, "alert"), numbered, app, ""));
}

/// The same of a UI Automation event, which brings its element's facts too.
#[test]
fn a_ui_automation_event_is_refused_by_what_it_brought() {
    let text = |text: &str| PropertyValue::Text(text.to_owned());
    let brought = [
        (PropertyId::Name, text("Pear")),
        (PropertyId::AutomationId, text("Id")),
        (PropertyId::ClassName, text("Class")),
        (PropertyId::FrameworkId, text("XAML")),
        (PropertyId::ProviderDescription, text("Provider")),
        (PropertyId::Role, PropertyValue::Role(Role::EditableText)),
        (PropertyId::ControlType, PropertyValue::Integer(50_004)),
        (PropertyId::HasTextPattern, PropertyValue::Flag(true)),
        (
            PropertyId::NativeWindow,
            PropertyValue::Window(verbatim_model::WindowHandle::of::<9>()),
        ),
    ];
    let bringing = |cached: &verbatim_protocol::peer::Cached| {
        brought.iter().fold(cached.clone(), |cached, (id, value)| {
            fixtures::recached(&cached, *id, Ok(Some(value.clone())))
        })
    };
    let element = || {
        let window = NodeWindow {
            program: ProgramOf::Owner(named(ProcessKey::Run(APP.run()))),
            ..fixtures::window(1)
        };
        fixtures::told_in(7, window)
    };
    let focus = || {
        let tell = fixtures::focus(7);
        let cached = bringing(&tell.cached);
        ListenerTell::UiaFocus(ReaderUiaFocusTell {
            cached,
            element: element(),
            ..tell
        })
    };
    let notified = |window| {
        let event = UiaEvent::Notification {
            text: "Saved".to_owned(),
            kind: NotificationKind::ActionCompleted,
            processing: NotificationProcessing::ImportantAll,
            activity: "save".to_owned(),
        };
        let mut tell = fixtures::uia(event, 7);
        tell.cached = bringing(&tell.cached);
        tell.window = window;
        tell.element = element();
        let checked = fixtures::checked();
        ListenerTell::Uia { tell, checked }
    };
    let judged = |kind: &str, matched: &str, tell: ListenerTell| {
        let matched =
            format!("backend = \"uia\"\n[event-rules.match]\nkind = \"{kind}\"\n{matched}");
        is_refused(refusal("[\"app40\"]", &matched, Origin::Installed), tell)
    };
    let in_window = || notified(Ok(Some(fixtures::window_of_class(1, "RAIL_WINDOW"))));
    for (matched, wanted) in [
        ("name = \"Pear\"", true),
        ("name = \"Apple\"", false),
        ("automation-id = \"Id\"", true),
        ("uia-class-name = \"Class\"", true),
        ("framework = \"XAML\"", true),
        ("provider-description = \"Provider\"", true),
        ("role = \"editable-text\"", true),
        ("role = \"list\"", false),
        ("control-type = \"Edit\"", true),
        ("control-type = \"ComboBox\"", false),
        ("supports = \"text\"", true),
        ("is-window-content = true", true),
        ("window-class = \"RAIL_WINDOW\"", true),
        ("window-class = \"Grid\"", false),
    ] {
        assert_eq!(judged("focus", matched, focus()), wanted, "{matched}");
        let told = judged("notification", matched, in_window());
        assert_eq!(told, wanted, "{matched}");
    }
    let activity = |is| format!("activity = \"{is}\"");
    assert!(judged("notification", &activity("save"), in_window()));
    assert!(!judged("notification", &activity("open"), in_window()));
    // Of an event in no window that is known; of one whose window closed as the
    // listener looked for it, not even that it has no parent.
    let missing = "parent-window-class.missing = true";
    assert!(judged("notification", missing, notified(Ok(None))));
    let closed = || notified(Err(NoAnswer::Gone));
    assert!(!judged("notification", missing, closed()));
    // A rule on its window leaves it, so it is queued as any other.
    let mut rig = Rig::listening_with(&[]);
    let rules = begin_with(
        &mut rig,
        "backend = \"uia\"\n[event-rules.match]\nkind = \"notification\"\nwindow-class = \"Grid\"",
    );
    let tell = Box::new(closed());
    drop(rig.tells(FromListener::Event { rules, tell }));
    drop(rig.pass(PUMP_MAX_DELAY));
    assert_eq!(events(&mut rig), 1);
}

/// What the listener has of an event, by who judges a refusal of Verbatim's own
/// that names it: of an MSAA event neither the program nor more of its window than
/// the real class.
#[test]
fn the_listener_judges_a_refusal_by_what_it_has_of_the_event() {
    let is_cores = |applications: &str, backend: &str, matched: &str| {
        let matched = format!("{backend}\n[event-rules.match]\n{matched}");
        let module = refusal(applications, &matched, Origin::BuiltIn);
        assert_eq!(module.refusals.len() + module.event_rules.len(), 1);
        module.refusals.is_empty()
    };
    let (any, one) = ("\"any\"", "[\"app40\"]");
    let (msaa, uia) = ("backend = \"msaa\"", "backend = \"uia\"");
    let raw = "raw-window-class = \"Grid\"";
    let numbered = &format!("kind = \"any\"\n{raw}\nobject-id.at-least = 1");
    let in_front = &format!("kind = \"foreground\"\n{raw}");
    let every = "kind = \"any\"\nwindow-class = \"Grid\"";
    let notified = "kind = \"notification\"\nwindow-class = \"Grid\"\nautomation-id = \"Id\"";
    for (applications, backend, matched, wanted) in [
        (any, msaa, numbered.as_str(), false),
        (any, "", in_front, false),
        (any, uia, notified, false),
        (one, uia, notified, false),
        (one, msaa, numbered, true),
        (one, "", in_front, true),
        (any, uia, every, false),
        (any, msaa, "kind = \"focus\"\nwindow-class = \"Grid\"", true),
        (
            any,
            msaa,
            "kind = \"focus\"\nparent-window-class = \"Bar\"",
            true,
        ),
        (
            any,
            uia,
            "kind = \"notification\"\nautomation-id = \"Id\"\nname = \"Pear\"",
            true,
        ),
    ] {
        let is = is_cores(applications, backend, matched);
        assert_eq!(is, wanted, "{applications} {backend} {matched}");
    }
}

/// A rule takes an event of a window behind the one in front, of either interface,
/// and a show, which is taken from no window without one. It takes no event that it
/// does not match, and none that another rule refuses.
#[test]
fn a_rule_takes_an_event_from_any_source() {
    const ALLOW: &str = "allow-any-source";
    let behind = || {
        let mut facts = super::drain::under_top(9);
        let front = facts.foreground.as_mut().expect("a window in front");
        front.window_is = WindowRelation::Outside;
        front.root_owner_is = WindowRelation::Outside;
        front.same_root_owner = false;
        facts.window.raw = fixtures::raw_window("Grid");
        facts.parent = Some(fixtures::raw_window("Bar"));
        facts
    };
    let decided = |module: Module, tell: ListenerTell| {
        let mut rig = Rig::listening_with(&[APP]);
        super::drain::msaa_focus_committed(&mut rig);
        let rules = begin_module(&mut rig, module);
        rig.decided();
        let tell = Box::new(tell);
        let did = rig.tells(FromListener::Event { rules, tell });
        if rig.pumped(did).all() == [super::drain::reads(&[9])] {
            drop(rig.accepts([behind()]).all());
        }
        rig.decided()
    };
    let focus = || win(EventKind::MsaaFocus, super::msaa::client(1));
    let show = || win(EventKind::Show, super::msaa::client(0));
    let alert = || win(EventKind::Alert, super::msaa::client(0));
    let selected = || {
        let mut tell = fixtures::uia(UiaEvent::ElementSelected, 7);
        tell.window = Ok(Some(behind()));
        let checked = fixtures::checked();
        ListenerTell::Uia { tell, checked }
    };
    let (unrelated, never) = ("refused Acceptance(Unrelated)", "refused Acceptance(Never)");
    let raw = "raw-window-class = \"Grid\"";
    let cases: [(&dyn Fn() -> ListenerTell, _, _, _, _); 4] = [
        (&focus, "msaa", "focus", raw, unrelated),
        (&show, "msaa", "show", raw, never),
        (
            &alert,
            "msaa",
            "alert",
            "parent-window-class = \"Bar\"",
            unrelated,
        ),
        (
            &selected,
            "uia",
            "selection",
            "window-class = \"Grid\"",
            unrelated,
        ),
    ];
    for (tell, backend, kind, matched, without) in cases {
        let on = |kind: &str, matched: &str| {
            format!("backend = \"{backend}\"\n[event-rules.match]\nkind = \"{kind}\"\n{matched}")
        };
        let allowed = on(kind, matched);
        let ruled = |rules: &[(&str, &str)], applications: &str| {
            decided(ruled(applications, rules, Origin::Installed), tell())
        };
        assert_eq!(ruled(&[(ALLOW, &allowed)], "\"any\""), [""; 0], "{kind}");
        for other in [
            on(kind, "window-class = \"List\""),
            on("live-region-change", matched),
        ] {
            assert_eq!(ruled(&[(ALLOW, &other)], "\"any\""), [without], "{other}");
        }
        assert_eq!(
            ruled(&[(ALLOW, &allowed)], "[\"app50\"]"),
            [without],
            "{kind}"
        );
        let both = [(ALLOW, allowed.as_str()), ("refuse", allowed.as_str())];
        let refused = ["by test refused Word(Refuse)", "refused RuleByEvent"];
        assert_eq!(ruled(&both, "\"any\""), refused, "{kind}");
    }
}

/// The object of the client's child 3, on which [`tried`] and [`read_again`] have a
/// focus.
const OBJECT: verbatim_model::objects::MsaaIds = msaa::client(3);
/// What Core does once it takes that focus, and the lines of one that a rule refused.
const TAKEN: [&str; 1] = [msaa::MSAA_READ];
const REFUSED: [&str; 2] = ["by test refused Word(Refuse)", "refused RuleByObject"];

/// The rules of the application on an MSAA focus, each what it does to one that its
/// match says, with the rig's own on windows.
fn of_focus(rules: &[(&str, &str)]) -> Module {
    let of = "backend = \"msaa\"\n[event-rules.match]\nkind = \"focus\"";
    let rules = rules
        .iter()
        .map(|(does, on)| (*does, format!("{of}\n{on}")));
    let rules: Vec<_> = rules.collect();
    let rules: Vec<_> = rules.iter().map(|(does, on)| (*does, &**on)).collect();
    let mut module = ruled("[\"app40\"]", &rules, Origin::Installed);
    let rigs = super::rig::rigs_module();
    let rigs = &rigs.outcome().expect("it loads").module().window_rules;
    module.window_rules.clone_from(rigs);
    module
}

/// What Core does by the rules `rules` with an event of a focus on [`OBJECT`], once
/// its one read told `role` and whether it is `focused`. Node 20 is committed.
fn tried(rules: &[(&str, &str)], role: Role, focused: bool) -> (Rig, Vec<String>) {
    let mut rig = Rig::listening_with(&[APP]);
    super::drain::msaa_focus_committed(&mut rig);
    let rules = begin_module(&mut rig, of_focus(rules));
    rig.decided();
    let tell = Box::new(win(EventKind::MsaaFocus, OBJECT));
    let did = rig.tells(FromListener::Event { rules, tell });
    assert_eq!(rig.pumped(did).all(), [super::drain::reads(&[9])]);
    let window = fixtures::window_of_class(9, "Edit");
    assert_eq!(rig.accepts([window]).all(), ["ask 40 Read"]);
    let mut read = msaa::candidate(21, OBJECT, focused);
    read.values.0.retain(|each| each.id != PropertyId::Role);
    let role = inputs::has(PropertyId::Role, PropertyValue::Role(role));
    read.values.0.insert(0, role);
    let did = msaa::answers(&mut rig, vec![Done::Read(read)]).all();
    (rig, did)
}

/// The answer of the node `number` to a rules' request for the one property `id`.
fn one_told(number: u64, id: PropertyId, value: PropertyValue) -> Done {
    let values = vec![inputs::has(id, value)];
    Done::Read(fixtures::msaa_read(number, 9, PropertyReads(values)))
}

/// A refusal that denies a state is judged once the states are read, and not as the
/// event arrives without them, when it would refuse every focus.
#[test]
fn a_refusal_by_the_object_waits_for_its_read() {
    let rules = [("refuse", "not.states = \"focused\"")];
    for (focused, taken, lines) in [(true, &TAKEN[..], &[][..]), (false, &[], &REFUSED)] {
        let (mut rig, did) = tried(&rules, Role::Button, focused);
        assert_eq!(did, taken);
        assert_eq!(rig.decided(), lines);
    }
}

/// A rule that the object's role and states leave impossible asks nothing: the calls
/// of the focus are those it has with no rule. One still possible asks once, for
/// what is missing alone, and one that trusts only of an object not focused.
#[test]
fn a_rule_asks_of_the_object_only_while_it_is_possible() {
    let rules = [
        ("refuse", "role = \"document\"\nfocus-inside = true"),
        ("trust-focus", "role = \"document\"\nattributes.a = \"b\""),
    ];
    for focused in [true, false] {
        let (_, without) = tried(&[], Role::Button, focused);
        assert_eq!(tried(&rules, Role::Button, focused).1, without);
    }
    for (inside, taken, lines) in [(true, &[][..], &REFUSED[..]), (false, &TAKEN, &[])] {
        let (mut rig, did) = tried(&rules, Role::Document, true);
        assert_eq!(did, ["ask 40 Read"]);
        let told = one_told(21, PropertyId::FocusInside, Flag(inside));
        assert_eq!(msaa::answers(&mut rig, vec![told]).all(), taken);
        assert_eq!(rig.decided(), lines);
    }
}

/// A focus that a rule trusts is taken with no walk to a focused ancestor, unless
/// another refuses it.
#[test]
fn a_trusted_focus_needs_no_focused_state() {
    let trust = ("trust-focus", "role = \"document\"");
    assert_eq!(tried(&[trust], Role::Document, false).1, TAKEN);
    assert_eq!(tried(&[trust], Role::Button, false).1, ["ask 40 Ancestors"]);
    let refuse = ("refuse", "in-current-focus-window = true");
    let (mut rig, did) = tried(&[trust, refuse], Role::Document, false);
    assert_eq!(did, [""; 0]);
    assert_eq!(rig.decided(), REFUSED);
}

/// The committed focus of the same program is asked beside the object, in the one
/// request, for what is true of it now.
#[test]
fn a_rule_reads_the_committed_focus_with_the_object() {
    let on = "role = \"document\"\nfocus-inside = true\ncurrent-focus.states = \"busy\"";
    for (state, taken, lines) in [
        (State::Busy, &[][..], &REFUSED[..]),
        (State::Focused, &TAKEN, &[]),
    ] {
        let (mut rig, did) = tried(&[("refuse", on)], Role::Document, true);
        assert_eq!(did, ["ask 40 Read Read"]);
        let own = one_told(21, PropertyId::FocusInside, Flag(true));
        let states = PropertyValue::States(StateSet::new().with(state));
        let committed = one_told(20, PropertyId::States, states);
        assert_eq!(msaa::answers(&mut rig, vec![own, committed]).all(), taken);
        assert_eq!(rig.decided(), lines);
    }
}

/// A request that ends with no answer, for whatever reason, leaves the rules that
/// asked undone, one that denies it among them, and Core's own tests go on.
#[test]
fn a_rule_whose_request_has_no_answer_does_nothing() {
    let ends: [fn(&mut Rig) -> super::rig::Did; 3] = [
        |rig| rig.answer(APP, Outcome::NotThere),
        |rig| rig.pass(verbatim_model::HANDLING_DEADLINE),
        |rig| rig.step(Input::PipeEnded(rig.generation(APP))),
    ];
    for end in ends {
        let rules = [("refuse", "role = \"document\"\nfocus-inside = false")];
        let (mut rig, did) = tried(&rules, Role::Document, true);
        assert_eq!(did, ["ask 40 Read"]);
        let did = end(&mut rig).all();
        // An outpost that ended reads nothing more of the focus, which was taken.
        assert!(did.contains(&TAKEN[0].to_owned()) || !rig.ended().is_empty());
        assert!(!rig.decided().contains(&REFUSED[1].to_owned()));
    }
}

/// What Core does by one refusal with [`OBJECT`], found focused for a new listener.
fn read_again(on: &str) -> (Rig, Vec<String>) {
    use super::startup::{READS, answered, program};
    let mut rig = Rig::listening_with(&[APP]);
    super::drain::msaa_focus_committed(&mut rig);
    begin_module(&mut rig, of_focus(&[("refuse", on)]));
    rig.step(Input::PipeEnded(rig.generation(Peer::Listener)))
        .all();
    rig.pass(std::time::Duration::ZERO).all();
    rig.listening_asking([READS]);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    let _ = (rig.decided(), rig.ended());
    let of_app = ProgramOf::Owner(named(ProcessKey::Run(APP.run())));
    let found = msaa::candidate(21, OBJECT, true);
    let read = inputs::windowed(found, |window| window.program = of_app);
    let did = msaa::answers(&mut rig, vec![Done::Read(read)]).all();
    (rig, did)
}

/// The focus read for a new listener is refused as its event would have been, by a
/// rule of either moment. One told during the rules' request is newer.
#[test]
fn the_focus_read_for_a_new_listener_is_refused_by_the_rules() {
    for on in ["child-id = 3", "states = \"focused\""] {
        let (mut rig, did) = read_again(on);
        assert!(!did.contains(&TAKEN[0].to_owned()), "{on} {did:?}");
        assert_eq!(rig.decided(), REFUSED, "{on}");
    }
    assert_eq!(read_again("child-id = 4").1, TAKEN);
    let (mut rig, did) = read_again("states = \"focused\"\nfocus-inside = true");
    assert_eq!(did, ["ask 40 Read"]);
    let window = NodeWindow {
        program: ProgramOf::Owner(named(ProcessKey::Run(APP.run()))),
        ..fixtures::window(1)
    };
    let tell = Box::new(ListenerTell::UiaFocus(ReaderUiaFocusTell {
        element: fixtures::told_in(7, window),
        ..fixtures::focus(7)
    }));
    let rules = rig.rules[&rig.generation(Peer::Listener)];
    rig.tells(FromListener::Event { rules, tell }).nothing();
    let told = one_told(21, PropertyId::FocusInside, Flag(true));
    let did = msaa::answers(&mut rig, vec![told]).all();
    assert_eq!(did, ["ask Listener Read Ancestors"]);
    assert_eq!(rig.decided(), ["skipped"]);
}
