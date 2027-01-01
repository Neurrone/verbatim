//! A reload of the rules: its files read, its generation begun and written to
//! each reader, its one answer once the listener judges by it or has ended,
//! the focus read again, and what is said.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use verbatim_control_protocol::{ModuleReload, ReloadOutcome, ReplyPayload, RuleMessage};
use verbatim_extension_rules::{Refusal, RuleName, Warning};
use verbatim_model::objects::objid;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Role, WindowHandle};
use verbatim_protocol::peer::FromListener;
use verbatim_protocol::peer::batch::Done;
use verbatim_rule_types::{
    Applications, FurtherFact, Matcher, Module, ModuleName, OrMissing, Rule, RuleId,
    RulesGeneration, RulesInUse, WindowFact, WindowRule,
};

use super::super::control::{answered as given, await_idle};
use super::super::msaa::items;
use super::super::rig::{Did, Rig, rigs_module};
use super::super::saved::{restoring, saved};
use super::super::{APP, drain, inputs, msaa};
use super::replaced::{after_a_focus_moved_unheard, first_unregistered, found, ready, relaunched};
use super::{READS, answered, program, told};
use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::machinery::jobs::work::FocusWindowRead;
use crate::{
    Answered, BuiltInModules, Busy, ControlInput, ForClient, GoodModule, Input, Leaving,
    NotReloaded, Peer, Posted, ReadModule, Reducer, ReloadAnswer, ReloadOf, Reply,
};

type Answers = Receiver<Answered<ReloadAnswer>>;

const READ: &str = "read modules";

const EXCEL: &str = "say ModuleReloaded(\"Excel\")";

/// The module `folder` with one rule, named `rule`.
fn good(folder: &str, rule: &str) -> ReadModule {
    good_with(folder, rule, Vec::new())
}

/// The same, with what its author should change.
fn good_with(folder: &str, rule: &str, warnings: Vec<Warning>) -> ReadModule {
    let rule = Rule {
        id: RuleId::new(rule.to_owned()).expect("a rule's name"),
        rule: WindowRule::ReadWith {
            backend: verbatim_model::Backend::Msaa,
            when: Matcher::Fact(WindowFact::Further(FurtherFact::ApplicationVersion(
                OrMissing::Missing,
            ))),
        },
    };
    let module = Module {
        applications: Applications::Any,
        window_rules: vec![rule],
        refusals: Vec::new(),
        event_rules: Vec::new(),
        control_rules: Vec::new(),
    };
    let name = ModuleName::new(folder).expect("a module's name");
    let good = GoodModule::new(name, module, warnings);
    ReadModule::new(folder.to_owned(), Ok(good))
}

/// The module `folder`, whose file has a mistake.
fn bad(folder: &str) -> ReadModule {
    let refusal = Refusal {
        rule: Some(RuleName::Id("a".to_owned())),
        key: "match".to_owned(),
        reason: "is wrong\nin two lines".to_owned(),
    };
    ReadModule::new(folder.to_owned(), Err(vec![refusal]))
}

/// A reload of `of` is asked for: where its answer arrives, and what Core did.
fn asks_of(rig: &mut Rig, of: ReloadOf) -> (Answers, Did) {
    let (answers, answered) = std::sync::mpsc::channel();
    let reply = Reply::new(move |answer| {
        let _ = answers.send(answer);
    });
    let did = rig.step(Input::Control(ControlInput::ReloadRules { of, reply }));
    (answered, did)
}

/// A reload of every module, whose files are being read.
#[track_caller]
fn asks(rig: &mut Rig) -> Answers {
    let (answers, did) = asks_of(rig, ReloadOf::All);
    assert_eq!(did, [READ]);
    answers
}

/// A reload of the module `name` alone, whose files are being read.
#[track_caller]
fn asks_named(rig: &mut Rig, name: &str) -> Answers {
    let of = ReloadOf::Module(ModuleName::new(name).expect("a module's name"));
    let (answers, did) = asks_of(rig, of);
    assert_eq!(did, [READ]);
    answers
}

/// The files were read as `modules`: what Core did.
#[track_caller]
fn reads(rig: &mut Rig, modules: BuiltInModules) -> Did {
    let ticket = rig.modules_read.take().expect("a read was asked");
    rig.step(Input::ModulesRead(ticket, modules))
}

/// The folder that holds `modules` alone.
fn only(modules: impl IntoIterator<Item = ReadModule>) -> BuiltInModules {
    BuiltInModules::Listed(modules.into_iter().collect())
}

/// The folder that holds `modules`, and the rig's own as it was at the start,
/// by whose rules the windows of these tests are read.
fn listed(modules: impl IntoIterator<Item = ReadModule>) -> BuiltInModules {
    only(modules.into_iter().chain([rigs_module()]))
}

fn number(number: u64) -> RulesGeneration {
    serde_json::from_str(&number.to_string()).expect("a generation")
}

/// The listener says that it uses the rules `newest`, and `oldest` in a check.
fn uses(rig: &mut Rig, newest: u64, oldest: u64) -> Did {
    let used = RulesInUse::new(number(newest), number(oldest)).expect("in order");
    rig.tells(FromListener::RulesInUse(used))
}

/// The generation given and each module's outcome, of the one answer.
#[track_caller]
fn done(answers: &Answers) -> (u64, Vec<ModuleReload>) {
    match given(answers) {
        Some(Answered::Given(answer)) => match answer.payload() {
            Ok(ReplyPayload::RulesReloaded {
                generation,
                modules,
            }) => (generation, modules),
            other => panic!("a reload was carried out: {other:?}"),
        },
        other => panic!("a reload was answered: {other:?}"),
    }
}

/// What Core did but for giving the reload's answer, which `done` reads, and
/// whether it gave one, ahead of all else.
fn past_answer(did: Did) -> (bool, Vec<String>) {
    let mut did: Vec<String> = did.all();
    let gave = did.first().is_some_and(|it| it.starts_with("answer Ok("));
    if gave {
        did.remove(0);
    }
    (gave, did)
}

/// The listener uses the rules `newest` alone, which ends a reload: its answer
/// is given, and then the focus read, once the startup's was.
#[track_caller]
fn ends(rig: &mut Rig, newest: u64, reads: &[&str]) {
    let (gave, did) = past_answer(uses(rig, newest, newest));
    assert!(gave);
    assert_eq!(did, reads);
}

fn holds_first(rig: &Rig) -> bool {
    let core = rig.reducer.core();
    core.rules.held(RulesGeneration::FIRST).is_some()
}

/// The generation in force in Core.
fn newest(rig: &Rig) -> RulesGeneration {
    rig.reducer.core().rules.newest().number()
}

/// What was done and what follows once a message, which waits for the pump, has
/// its turn.
#[track_caller]
fn then_said(rig: &mut Rig, did: Did) -> Did {
    did.and(rig.pass(PUMP_MAX_DELAY))
}

/// The window with the focus is hung, so there is no focus to find, and what is
/// said of the reload is said.
#[track_caller]
fn finds_hung(rig: &mut Rig) {
    let did = answered(rig, FocusWindowRead::Hung(WindowHandle::of::<9>()));
    assert_eq!(then_said(rig, did), [EXCEL]);
    assert_eq!(rig.decided(), ["no object Hung"]);
}

/// The ready Core, whose readers were written generation 2 by a reload.
fn changing(rig: &mut Rig) -> Answers {
    let answers = asks(rig);
    let did = reads(rig, listed([good("Excel", "a")]));
    assert_eq!(
        did,
        ["rules 2 7 by a", "rules 2 40 by a", "rules 2 Listener by a"]
    );
    answers
}

/// A reload writes its generation to each reader, and is answered at the
/// listener's word, with no outpost's. The focus read then is the one
/// committed, so only the reload is said. A check under the older rules keeps
/// them until the listener says it ended, which has the focus read once more. That
/// answers no reload begun since, whose rules the listener has yet to use.
#[test]
fn a_reload_is_answered_once_the_listener_uses_it() {
    let mut rig = ready();
    let answers = changing(&mut rig);
    assert_eq!(given(&answers), None);
    assert_eq!(newest(&rig), number(2), "in force in Core at once");
    assert_eq!(
        past_answer(uses(&mut rig, 2, 1)),
        (true, vec![READS.to_owned()])
    );
    let (generation, modules) = done(&answers);
    let modules: Vec<&str> = modules.iter().map(|it| it.module.as_str()).collect();
    assert_eq!((generation, &modules[..]), (2, &["Excel", "rig"][..]));
    assert!(holds_first(&rig));
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    let same = drain::ids(9, objid::CLIENT, 5);
    let did = found(&mut rig, 20, same);
    assert_eq!(then_said(&mut rig, did), [EXCEL]);
    let answers = asks(&mut rig);
    let did = reads(&mut rig, listed([good("Excel", "b")]));
    assert_eq!(
        did,
        ["rules 3 7 by b", "rules 3 40 by b", "rules 3 Listener by b"]
    );
    assert_eq!(uses(&mut rig, 2, 2), [READS]);
    assert_eq!(given(&answers), None);
    assert!(!holds_first(&rig));
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    found(&mut rig, 20, same).nothing();
    ends(&mut rig, 3, &[READS]);
    assert_eq!(done(&answers).0, 3);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    let did = found(&mut rig, 20, same);
    assert_eq!(then_said(&mut rig, did), [EXCEL]);
    assert_eq!(rig.decided(), ["repeat", "repeat", "repeat"]);
}

/// A focus that both sides refused, one by each generation, is found by the
/// read, and said ahead of the reload, which it would cut off.
#[test]
fn a_focus_found_after_a_reload_is_said_before_it() {
    let mut rig = ready();
    let _answers = changing(&mut rig);
    assert_eq!(
        past_answer(uses(&mut rig, 2, 2)),
        (true, vec![READS.to_owned()])
    );
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    let moved = drain::ids(9, objid::CLIENT, 6);
    assert_eq!(found(&mut rig, 21, moved), ["ask 40 Read Ancestors"]);
    let said = [
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c21",
        EXCEL,
    ];
    let did = drain::answers_object(&mut rig, 21, moved);
    assert_eq!(then_said(&mut rig, did), said);
}

/// The same with the window hung by a check under the older rules as the focus
/// is read: the reload is said, and the focus once the check has ended.
#[test]
fn a_focus_in_a_hung_window_is_found_once_the_check_that_hung_ends() {
    let mut rig = ready();
    let _answers = changing(&mut rig);
    assert_eq!(
        past_answer(uses(&mut rig, 2, 1)),
        (true, vec![READS.to_owned()])
    );
    finds_hung(&mut rig);
    assert_eq!(uses(&mut rig, 2, 2), [READS]);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    let moved = drain::ids(9, objid::CLIENT, 6);
    assert_eq!(found(&mut rig, 21, moved), ["ask 40 Read Ancestors"]);
    let said = ["work FocusWindow(Foreground)", "stop all speech", "say c21"];
    assert_eq!(drain::answers_object(&mut rig, 21, moved), said);
}

/// The focus is said, and a second event on it waits in a check under the older
/// rules of an application that hangs. The read after the reload finds the
/// window hung and leaves the last queued focus as it is, so the event, told
/// once the application recovers and judged by its own rules, is a repeat.
#[test]
fn an_event_a_hung_application_held_back_is_still_a_repeat_after_a_reload() {
    let mut rig = told::read_at_startup();
    let _answers = changing(&mut rig);
    assert_eq!(
        past_answer(uses(&mut rig, 2, 1)),
        (true, vec![READS.to_owned()])
    );
    finds_hung(&mut rig);
    drop(rig.decided());
    rig.heard(told::focused(7, 1, "c7")).nothing();
    assert_eq!(rig.decided(), ["refused Repeat"]);
}

/// The read after a reload finds that the user was elsewhere, or no focus, and says
/// nothing of it: the return to the last item is then said, though no key was
/// pressed since that was.
#[test]
fn a_return_to_an_item_after_a_reload_found_none_is_said() {
    let refuse = "applications = \"any\"\n[[event-rules]]\nid = \"a\"\nbackend = \"msaa\"\n\
                  [event-rules.match]\nkind = \"focus\"\nwindow-class = \"Edit\"\nrole = \"button\"\n\
                  [event-rules.action]\nevent = \"refuse\"";
    for is_refused in [true, false] {
        let mut rig = Rig::listening_with(&[APP]);
        let _answers = asks(&mut rig);
        let modules = super::super::rig::module_of("Excel", refuse);
        let (name, module) = modules.into_iter().next().expect("the module");
        let module = std::sync::Arc::unwrap_or_clone(module);
        let good = GoodModule::new(name, module, Vec::new());
        let excel = ReadModule::new("Excel".to_owned(), Ok(good));
        let did = reads(&mut rig, listed([excel]));
        assert_eq!(did, ["rules 2 40", "rules 2 Listener"]);
        assert_eq!(
            items::focused_as(&mut rig, 20, items::item(20)),
            items::SAID
        );
        // The older rules are held, by which the return to the item is told.
        let (gave, did) = past_answer(uses(&mut rig, 2, 1));
        assert_eq!((gave, did), (true, vec![READS.to_owned()]));
        let did = if is_refused {
            assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
            let mut other = msaa::candidate(21, drain::ids(9, objid::CLIENT, 6), true);
            other.values.0.retain(|each| each.id != PropertyId::Role);
            let role = inputs::has(PropertyId::Role, PropertyValue::Role(Role::Button));
            other.values.0.insert(0, role);
            msaa::answers(&mut rig, vec![Done::Read(other)])
        } else {
            answered(&mut rig, FocusWindowRead::Gone)
        };
        assert_eq!(then_said(&mut rig, did), [EXCEL]);
        let why: &[&str] = if is_refused {
            &["by Excel a: refused by its object"]
        } else {
            &["no object Gone"]
        };
        assert_eq!(rig.decided(), why);
        let said = items::focused_as(&mut rig, 22, items::item(22));
        assert_eq!(said, items::SAID, "{is_refused}");
    }
}

/// A listener that ends before the rules' turn, is launched and not yet up, or
/// ends once it was written them leaves one answer.
#[test]
fn a_reload_is_answered_once_whatever_becomes_of_its_listener() {
    let modules = || listed([good("Excel", "a")]);
    // Ended before: nothing is waited for.
    let mut rig = ready();
    let answers = asks(&mut rig);
    relaunched(&mut rig);
    let did = reads(&mut rig, modules());
    let did = then_said(&mut rig, did).all();
    assert_eq!(did[..2], ["rules 2 7 by a", "rules 2 40 by a"]);
    assert!(did[2].starts_with("answer Ok("), "{did:?}");
    assert_eq!(did[3..], [EXCEL]);
    assert_eq!(done(&answers).0, 2);
    rig.listening_asking([READS]);
    let listener = rig.generation(Peer::Listener);
    assert_eq!(rig.rules.get(&listener), Some(&number(2)));
    let ended = [
        "ended Listener.1",
        "exited Listener.1 Deliberate(PipeClosed)",
    ];
    assert_eq!(rig.decided(), ended);

    // Launched, not yet up.
    let mut rig = ready();
    relaunched(&mut rig);
    let listener = rig.generation(Peer::Listener);
    rig.silent.insert(listener);
    assert_eq!(rig.ready(Peer::Listener), ["ask Listener Ping"]);
    let answers = changing(&mut rig);
    assert_eq!(
        past_answer(uses(&mut rig, 2, 2)),
        (true, vec![READS.to_owned()])
    );
    assert_eq!(done(&answers).0, 2);
    assert_eq!(rig.decided(), ended);

    // Ended after.
    let mut rig = ready();
    let answers = changing(&mut rig);
    let listener = rig.generation(Peer::Listener);
    let did = rig.step(Input::PipeEnded(listener));
    let did = then_said(&mut rig, did).all();
    assert_eq!(did[0], "close gone");
    assert!(did[1].starts_with("answer Ok("), "{did:?}");
    // The focus is read once the next has registered.
    assert_eq!(did[2..], [EXCEL, "launch Listener"]);
    let decided = rig.decided();
    assert!(
        decided.contains(&"ended Listener.1".to_owned()),
        "{decided:?}"
    );
    assert_eq!(done(&answers).0, 2);
}

/// A listener that says it uses rules it was never given is ended, and the reload
/// that waited for it with it: answered and said once, with no focus read.
#[test]
fn a_reload_ends_with_a_listener_whose_word_is_malformed() {
    let mut rig = ready();
    let answers = changing(&mut rig);
    let did = uses(&mut rig, 9, 9);
    let did = then_said(&mut rig, did).all();
    assert_eq!(did[0], "close gone");
    assert!(did[1].starts_with("answer Ok("), "{did:?}");
    assert_eq!(did[2..], [EXCEL, "launch Listener"]);
    assert_eq!(done(&answers).0, 2);
    assert_eq!(rig.decided()[0], "malformed Listener.1 Some(Generation)");
}

/// No outpost is waited for: one starting is given the newest rules with its
/// program, one ending is written nothing, and one given its program and not yet
/// up is written them.
#[test]
fn a_reload_waits_for_no_outpost() {
    let mut rig = Rig::listening_with(&[]);
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    let answers = asks(&mut rig);
    let did = reads(&mut rig, listed([good("Excel", "a")]));
    assert_eq!(did, ["rules 2 Listener by a"]);
    assert_eq!(rig.ready(APP), ["assign 40 by a"]);
    ends(&mut rig, 2, &[READS]);
    answered(&mut rig, FocusWindowRead::Gone).nothing();
    assert_eq!(rig.decided(), ["no object Gone"]);
    assert_eq!(done(&answers).0, 2);

    let mut rig = Rig::listening_with(&[APP]);
    let outpost = rig.generation(APP);
    rig.lingering.insert(outpost);
    assert_eq!(rig.step(Input::PipeEnded(outpost)), ["close gone"]);
    let answers = asks(&mut rig);
    let did = reads(&mut rig, listed([good("Excel", "a")]));
    assert_eq!(did, ["rules 2 Listener by a"]);
    ends(&mut rig, 2, &[READS]);
    answered(&mut rig, FocusWindowRead::Gone).nothing();
    assert_eq!(done(&answers).0, 2);
    assert_eq!(rig.decided(), ["ended 40.1", "no object Gone"]);

    let mut rig = Rig::listening_with(&[]);
    assert_eq!(rig.serve(APP), ["open 40", "launch Outpost"]);
    rig.silent.insert(rig.generation(APP));
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Ping"]);
    let answers = asks(&mut rig);
    let did = reads(&mut rig, listed([good("Excel", "a")]));
    assert_eq!(did, ["rules 2 40 by a", "rules 2 Listener by a"]);
    ends(&mut rig, 2, &[READS]);
    answered(&mut rig, FocusWindowRead::Gone).nothing();
    assert_eq!(done(&answers).0, 2);
    assert_eq!(rig.decided(), ["no object Gone"]);
}

/// A second reload is refused while one is read or waits for the listener, and
/// the first goes on; one after it is carried out.
#[test]
fn a_reload_is_refused_while_another_is_under_way() {
    let mut rig = ready();
    let refused = |rig: &mut Rig| {
        let (answers, did) = asks_of(rig, ReloadOf::All);
        assert_eq!(did, ["answer Err(UnderWay)"]);
        let answer = Some(Answered::Given(Err(NotReloaded::UnderWay)));
        assert_eq!(given(&answers), answer);
    };
    let answers = asks(&mut rig);
    refused(&mut rig);
    let did = reads(&mut rig, listed([good("Excel", "a")]));
    assert_eq!(
        did,
        ["rules 2 7 by a", "rules 2 40 by a", "rules 2 Listener by a"]
    );
    refused(&mut rig);
    ends(&mut rig, 2, &[READS]);
    assert_eq!(done(&answers).0, 2);
    finds_hung(&mut rig);
    let answers = asks(&mut rig);
    let did = reads(&mut rig, listed([good("Excel", "b")]));
    assert_eq!(
        did,
        ["rules 3 7 by b", "rules 3 40 by b", "rules 3 Listener by b"]
    );
    ends(&mut rig, 3, &[READS]);
    assert_eq!(done(&answers).0, 3);
}

/// Core's end abandons a reload in either state, once.
#[test]
fn a_quit_abandons_a_reload() {
    let mut rig = ready();
    let answers = asks(&mut rig);
    let _ended = rig.step(Input::Quit(Leaving::Quit)).all();
    assert_eq!(given(&answers), Some(Answered::Abandoned));
    let _of_the_quit = (rig.decided(), rig.ended());
    let mut rig = ready();
    let answers = changing(&mut rig);
    let _ended = rig.step(Input::Quit(Leaving::Quit)).all();
    assert_eq!(given(&answers), Some(Answered::Abandoned));
    let _of_the_quit = (rig.decided(), rig.ended());
}

/// A reload that changes no rule writes no reader and reads no focus: every
/// file as it was, every file refused, and a folder that could not be read.
#[test]
fn a_reload_that_changes_nothing_begins_no_generation() {
    let refusal =
        "say ModuleReloadFailed { module: \"Excel\", reason: \"rule \\\"a\\\": match: is wrong\" }";
    let unread = BuiltInModules::Unlisted("gone\nfor good".to_owned());
    let cases = [
        (
            listed([good("Excel", "a")]),
            "answer Ok(",
            "say RulesReloaded",
        ),
        (listed([bad("Excel")]), "answer Ok(", refusal),
        (unread, "answer Err(Unread(", "say ReloadFailed(\"gone\")"),
    ];
    let mut rig = ready();
    let _answers = changing(&mut rig);
    ends(&mut rig, 2, &[READS]);
    finds_hung(&mut rig);
    for (modules, answer, said) in cases {
        let _answers = asks(&mut rig);
        let did = reads(&mut rig, modules);
        let did = then_said(&mut rig, did).all();
        assert!(did[0].starts_with(answer), "{did:?}");
        assert_eq!(did[1..], [said]);
        assert_eq!(newest(&rig), number(2));
    }
}

/// Of the modules running, one changed, one gone, one with a mistake, which
/// goes on, and one the same; and one added. Then one asked for by its name in
/// another case, with the others changed, and one there is not.
#[test]
fn each_modules_outcome_is_told_and_those_that_changed_are_said() {
    let mut rig = Rig::new();
    let _answers = asks(&mut rig);
    let first = ["Bad", "Changed", "Gone", "Same"].map(|name| good(name, "a"));
    let _asserted_by_its_answer = reads(&mut rig, only(first)).all();

    let shown = |answers: &Answers| -> Vec<(String, String)> {
        let (_, modules) = done(answers);
        let shown = |of: Vec<RuleMessage>| -> String {
            let each = of
                .into_iter()
                .map(|RuleMessage { rule, key, reason }| format!(", {rule:?} {key:?} {reason:?}"));
            each.collect::<Vec<_>>().concat()
        };
        let each = modules.into_iter().map(|ModuleReload { module, outcome }| {
            let outcome = match outcome {
                ReloadOutcome::Refused {
                    refusals,
                    old_still_runs,
                } => format!("refused, runs {old_still_runs}{}", shown(refusals)),
                ReloadOutcome::Removed => "removed".to_owned(),
                ReloadOutcome::Loaded {
                    rule_count,
                    warnings,
                } => format!("loaded {rule_count}{}", shown(warnings)),
            };
            (module, outcome)
        });
        each.collect()
    };
    let pairs = |of: &[(&str, &str)]| -> Vec<(String, String)> {
        let each = of.iter();
        each.map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect()
    };
    let owed = |rig: &mut Rig| rig.read(|core| format!("{:?}", core.reducer.take_owed()));
    drop(owed(&mut rig));

    let answers = asks(&mut rig);
    let warning = Warning {
        rule: Some(RuleName::Id("b".to_owned())),
        key: "action".to_owned(),
        reason: "is old".to_owned(),
    };
    let warned = good_with("Changed", "b", vec![warning]);
    let second = [good("Added", "a"), bad("Bad"), warned, good("Same", "a")];
    let _asserted_by_its_answer = reads(&mut rig, only(second)).all();
    assert_eq!(
        shown(&answers),
        pairs(&[
            ("Added", "loaded 1"),
            (
                "Bad",
                r#"refused, runs true, Some("rule \"a\"") "match" "is wrong\nin two lines""#
            ),
            (
                "Changed",
                r#"loaded 1, Some("rule \"b\"") "action" "is old""#
            ),
            ("Same", "loaded 1"),
            ("Gone", "removed"),
        ])
    );
    // No focus is committed yet, so it is owed to the first.
    let said = owed(&mut rig);
    let place = |part: &str| {
        said.find(part)
            .unwrap_or_else(|| panic!("{part} in {said}"))
    };
    let places = ["(\"Added\")", "(\"Changed\")", "(\"Gone\")", "\"Bad\""].map(place);
    assert!(places.is_sorted(), "{said}");
    assert!(!said.contains("Same"), "{said}");
    assert_eq!(rig.read(|core| core.rules.newest().count()), 4);

    let answers = asks_named(&mut rig, "same");
    let third = [good("Changed", "c"), good("Same", "a")];
    let _asserted_by_its_answer = reads(&mut rig, only(third)).all();
    assert_eq!(shown(&answers), pairs(&[("Same", "loaded 1")]));
    assert!(owed(&mut rig).contains("ModuleReloaded(\"Same\")"));
    assert_eq!(newest(&rig), number(3));

    let answers = asks_named(&mut rig, "None");
    let _asserted_by_its_answer = reads(&mut rig, only([])).all();
    let none = r#"refused, runs false, None "" "there is no module of this name""#;
    assert_eq!(shown(&answers), pairs(&[("None", none)]));
    let answers = asks_named(&mut rig, "Added");
    let _asserted_by_its_answer = reads(&mut rig, only([])).all();
    assert_eq!(shown(&answers), pairs(&[("Added", "removed")]));
    assert_eq!(rig.read(|core| core.rules.newest().count()), 3);
}

/// Files that arrive while a job waits for a reader change its rules only once
/// it has ended.
#[test]
fn a_job_under_way_ends_under_the_rules_it_began_with() {
    let mut rig = Rig::listening_with(&[APP]);
    let answers = asks(&mut rig);
    let asked = rig.probe(|cx| inputs::ask(cx, APP, 1));
    assert_eq!(asked, ["ask 40 Activate"]);
    reads(&mut rig, listed([good("Excel", "a")])).nothing();
    assert_eq!(newest(&rig), number(1));
    let did = rig.answer(APP, inputs::activated());
    assert_eq!(
        did,
        ["say Ok(None)", "rules 2 40 by a", "rules 2 Listener by a"]
    );
    assert_eq!(given(&answers), None);
}

/// Before the first focus, the listener's word has the focus read. Where that
/// finds none, the start still reads it, and the reload is owed to the first
/// focus.
#[test]
fn a_reload_before_the_first_focus_is_owed_to_it() {
    let mut rig = Rig::pooled();
    rig.listening();
    let answers = asks(&mut rig);
    let _asserted_by_its_answer = reads(&mut rig, listed([good("Excel", "a")])).all();
    let (gave, did) = past_answer(uses(&mut rig, 2, 2));
    assert!(gave);
    assert_eq!(did, [READS]);
    assert_eq!(done(&answers).0, 2);
    answered(&mut rig, FocusWindowRead::Gone).nothing();
    assert_eq!(rig.decided(), ["no object Gone"]);
    assert!(!rig.read(|core| core.reducer.owes_nothing()));
    assert_eq!(rig.step(Input::Posted(Posted::Hooked)), [READS]);
}

/// Before the first listener has answered its registration no event was taken, so its
/// word reads nothing, and the start's own read is the one made.
#[test]
fn a_reload_before_the_first_registration_reads_no_focus() {
    let (mut rig, registration) = first_unregistered();
    let _answers = asks(&mut rig);
    let _asserted_by_its_answer = reads(&mut rig, listed([good("Excel", "a")])).all();
    let (gave, did) = past_answer(uses(&mut rig, 2, 2));
    assert!(gave && did.is_empty(), "{did:?}");
    assert!(!rig.read(|core| core.reducer.owes_nothing()));
    rig.step(Input::Posted(Posted::Hooked)).nothing();
    let did = rig.answers(Peer::Listener, registration, inputs::registered());
    assert_eq!(did, [READS]);
}

/// The focus moves, refused by both sides of a reload, while a window's
/// foreground is read during the start, as the listener says it uses the rules.
#[test]
fn a_foreground_read_during_the_start_does_not_stand_for_the_focus_after_a_reload() {
    let mut rig = Rig::pooled();
    rig.listening();
    let _answers = asks(&mut rig);
    let _asserted_by_its_answer = reads(&mut rig, listed([good("Excel", "a")])).all();
    let did = after_a_focus_moved_unheard(&mut rig, |rig| {
        let (gave, did) = past_answer(uses(rig, 2, 2));
        assert!(gave && did.is_empty(), "{did:?}");
    });
    let said = [
        "work FocusWindow(Foreground)",
        "stop all speech",
        "say c21",
        EXCEL,
    ];
    assert_eq!(then_said(&mut rig, did), said);
    assert!(rig.idle());
}

/// A reload that ends during the start has the focus read after a focus was
/// said too: one that both sides refused is found.
/// The start that ends meanwhile adds no read, so it is said once.
#[test]
fn a_reload_after_a_focus_told_during_the_start_reads_the_focus() {
    let mut rig = told::said_during_the_start();
    let _answers = asks(&mut rig);
    let _asserted_by_its_answer = reads(&mut rig, listed([good("Excel", "a")])).all();
    let (gave, did) = past_answer(uses(&mut rig, 2, 2));
    assert!(gave);
    assert_eq!(did, [READS]);
    assert_eq!(rig.step(Input::Posted(Posted::Hooked)), ["ready"]);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    let moved = drain::ids(9, objid::CLIENT, 6);
    assert_eq!(found(&mut rig, 21, moved), ["ask 40 Read Ancestors"]);
    let said = [
        "work FocusWindow(Foreground)",
        "cancel 40 Withdrawn",
        "stop all speech",
        "say c21",
        EXCEL,
    ];
    let did = drain::answers_object(&mut rig, 21, moved);
    assert_eq!(then_said(&mut rig, did), said);
    assert!(rig.idle());
}

/// A reload under way keeps Core from being saved and from being idle; Core is
/// saved and restored once it has ended, and takes another.
#[test]
fn a_reload_under_way_is_neither_quiet_nor_idle() {
    let make = || Rig::listening_with(&[APP]);
    let reloading = |rig: &Rig| {
        let refused = rig.reducer.quiet().expect_err("not quiet");
        assert_eq!(refused.busy(), [Busy::Reloading]);
    };
    let mut rig = make();
    let answers = asks(&mut rig);
    reloading(&rig);
    let (input, idle) = await_idle(None, Duration::from_secs(1));
    rig.step(input).nothing();
    let did = reads(&mut rig, listed([good("Excel", "a")]));
    assert_eq!(did, ["rules 2 40 by a", "rules 2 Listener by a"]);
    reloading(&rig);
    assert_eq!(given(&idle), None);
    let (gave, did) = past_answer(uses(&mut rig, 2, 2));
    assert!(gave);
    assert_eq!(did, [READS]);
    let did = answered(&mut rig, FocusWindowRead::Gone);
    assert_eq!(did, ["ask Listener Barrier", "ask 40 Barrier"]);
    assert_eq!(rig.decided(), ["no object Gone"]);
    assert_eq!(done(&answers).0, 2);
    rig.answer(Peer::Listener, super::super::effects::Reply::Idle)
        .nothing();
    let idled = rig.answer(APP, super::super::effects::Reply::Idle);
    assert_eq!(idled, ["answer Idle"]);

    let saving = saved(&rig);
    let restored = Reducer::restore(&saving, restoring()).expect("restored");
    rig.reducer = restored.into_parts().0;
    assert_eq!(saved(&rig), saving);
    let answers = asks(&mut rig);
    let did = reads(&mut rig, listed([good("Excel", "b")]));
    assert_eq!(did, ["rules 3 40 by b", "rules 3 Listener by b"]);
    // The listener's last word was saved: it goes back on none.
    assert!(past_answer(uses(&mut rig, 3, 2)).0);
    assert_eq!(done(&answers).0, 3);
    assert_eq!(uses(&mut rig, 2, 2), ["close gone"]);
    assert_eq!(rig.decided()[0], "malformed Listener.1 Some(Generation)");
}
