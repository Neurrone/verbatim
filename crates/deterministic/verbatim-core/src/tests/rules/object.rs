//! The rules on a focus that wait for its object.

use super::super::inputs::NodeRead;
use super::super::{APP, drain, inputs, msaa, rig, startup};
use super::*;
use verbatim_model::WindowHandle;
use verbatim_model::objects::HeldIds;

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
    let rigs = rig::rigs_module();
    let rigs = &rigs.outcome().expect("it loads").module().window_rules;
    module.window_rules.clone_from(rigs);
    module
}

/// What Core does by the rules `rules` with an event of a focus on [`OBJECT`], once
/// its one read told `role` and whether it is `focused`. Node 20 is committed.
fn tried(rules: &[(&str, &str)], role: Role, focused: bool) -> (Rig, Vec<String>) {
    let mut rig = Rig::listening_with(&[APP]);
    drain::msaa_focus_committed(&mut rig);
    let rules = begin_module(&mut rig, of_focus(rules));
    rig.decided();
    let tell = Box::new(win(EventKind::MsaaFocus, OBJECT));
    let did = rig.tells(FromListener::Event { rules, tell });
    assert_eq!(rig.pumped(did).all(), [drain::reads(&[9])]);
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
    type End = fn(&mut Rig) -> rig::Did;
    let ends: [(End, &[&str], &[&str]); 3] = [
        (
            |rig| rig.answer(APP, Outcome::NotThere),
            &TAKEN,
            &["rules unjudged NotThere"],
        ),
        (
            |rig| rig.pass(verbatim_model::HANDLING_DEADLINE),
            &[TAKEN[0], "cancel 40 Withdrawn"],
            &["rules unjudged NotResponding"],
        ),
        // The focus that joined has no one to be read by.
        (
            |rig| rig.step(Input::PipeEnded(rig.generation(APP))),
            &["close gone"],
            &[
                "ended 40.1",
                "rules unjudged ReaderEnded",
                "gave up focus after waiting: GaveUp(Unanswered(NotThere))",
                "exited 40.1 Deliberate(PipeClosed)",
            ],
        ),
    ];
    for (end, does, decides) in ends {
        let rules = [("refuse", "role = \"document\"\nfocus-inside = false")];
        let (mut rig, did) = tried(&rules, Role::Document, true);
        assert_eq!(did, ["ask 40 Read"]);
        assert_eq!(end(&mut rig).all(), does);
        assert_eq!(rig.decided(), decides);
        let _ = rig.ended();
        let queued = rig.reducer.core().queue.last_focus().always_allowed();
        assert_eq!(queued, Some(OBJECT.event_ids()), "it joined");
    }
}

/// What Core does by one refusal with [`OBJECT`], found focused for a new listener.
fn read_again(on: &str) -> (Rig, Vec<String>) {
    read_again_by(of_focus(&[("refuse", on)]), |found| found)
}

/// The same by `module`, with the object found as `change` leaves it.
fn read_again_by(module: Module, change: impl FnOnce(NodeRead) -> NodeRead) -> (Rig, Vec<String>) {
    use startup::{READS, answered, program};
    let mut rig = Rig::listening_with(&[APP]);
    drain::msaa_focus_committed(&mut rig);
    begin_module(&mut rig, module);
    rig.step(Input::PipeEnded(rig.generation(Peer::Listener)))
        .all();
    rig.pass(std::time::Duration::ZERO).all();
    rig.listening_asking([READS]);
    assert_eq!(answered(&mut rig, program("Edit")), ["ask 40 Read"]);
    let _ = (rig.decided(), rig.ended());
    let read = change(of_app(msaa::candidate(21, OBJECT, true)));
    let did = msaa::answers(&mut rig, vec![Done::Read(read)]).all();
    (rig, did)
}

/// `read` in a window of the application's.
fn of_app(read: NodeRead) -> NodeRead {
    let program = ProgramOf::Owner(named(ProcessKey::Run(APP.run())));
    inputs::windowed(read, |window| window.program = program)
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

/// An object that no ids name is judged by all else that a rule asks: it passes no
/// test of its ids, and fills no window.
#[test]
fn a_focus_that_no_ids_name_is_judged_by_the_rest() {
    let nameless = |mut read: NodeRead| {
        read.values
            .0
            .retain(|each| each.id != PropertyId::MsaaAddress);
        let held = PropertyValue::MsaaAddress(HeldIds {
            event: None,
            held_child: 0,
        });
        read.values
            .0
            .push(inputs::has(PropertyId::MsaaAddress, held));
        read
    };
    for (on, is_refused) in [
        ("states = \"focused\"", true),
        ("child-id.at-least = -1000", false),
        ("is-window-content = true", false),
        ("not.is-window-content = true", true),
    ] {
        let (mut rig, did) = read_again_by(of_focus(&[("refuse", on)]), nameless);
        assert_eq!(rig.decided() == REFUSED, is_refused, "{on} {did:?}");
        assert_eq!(did.contains(&TAKEN[0].to_owned()), !is_refused, "{on}");
    }
}

/// The rules of the listener's that refuse a focus in a window of the class `class`.
fn of_listener(class: &str) -> Module {
    let on = format!(
        "backend = \"msaa\"\n[event-rules.match]\nkind = \"focus\"\nraw-window-class = \"{class}\""
    );
    let mut module = refusal("\"any\"", &on, Origin::BuiltIn);
    assert_eq!((module.refusals.len(), module.event_rules.len()), (1, 0));
    module.window_rules = of_focus(&[]).window_rules;
    module
}

/// The focus read for a new listener is refused by the rules that the listener
/// judges too, by the object's own window, which may be another than the one with
/// the focus.
#[test]
fn the_focus_read_for_a_new_listener_is_refused_by_the_listeners_rules() {
    let elsewhere = |mut read: NodeRead| {
        read.values
            .0
            .retain(|each| each.id != PropertyId::RawWindow);
        let raw = PropertyValue::RawWindow(fixtures::raw_window("Grid"));
        read.values.0.push(inputs::has(PropertyId::RawWindow, raw));
        inputs::windowed(read, |window| window.handle = WindowHandle::of::<10>())
    };
    let same = |read| read;
    let cases: [(&dyn Fn(NodeRead) -> NodeRead, _, _); 4] = [
        (&same, "Edit", true),
        (&same, "Grid", false),
        (&elsewhere, "Grid", true),
        (&elsewhere, "Edit", false),
    ];
    for (place, (found, class, is_refused)) in cases.into_iter().enumerate() {
        let (mut rig, did) = read_again_by(of_listener(class), found);
        let (wanted, lines) = if is_refused {
            (&[][..], &REFUSED[..])
        } else {
            (&TAKEN[..], &[][..])
        };
        assert_eq!(did, wanted, "{place}");
        assert_eq!(rig.decided(), lines, "{place}");
    }
}

/// The focus read after a menu is judged by the rules that wait for an object alone,
/// as no event told it.
#[test]
fn the_focus_read_after_a_menu_is_refused_by_what_its_object_says() {
    for (on, is_refused) in [("states = \"focused\"", true), ("child-id = 5", false)] {
        let mut rig = startup::menu_ended();
        begin_module(&mut rig, of_focus(&[("refuse", on)]));
        assert_eq!(rig.pass(startup::FAKE), [startup::READS]);
        let program = startup::program("Edit");
        assert_eq!(startup::answered(&mut rig, program), ["ask 40 Read"]);
        let ids = drain::ids(9, objid::CLIENT, 5);
        let read = of_app(msaa::candidate(21, ids, true));
        let did = msaa::answers(&mut rig, vec![Done::Read(read)]).all();
        assert_eq!(rig.decided() == REFUSED, is_refused, "{on}");
        assert_eq!(did.contains(&TAKEN[0].to_owned()), !is_refused, "{on}");
    }
}
