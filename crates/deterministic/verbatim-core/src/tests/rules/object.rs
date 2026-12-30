//! The rules on a focus that wait for its object.

use super::super::{APP, drain, inputs, msaa, rig, startup};
use super::*;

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
    let ends: [fn(&mut Rig) -> rig::Did; 3] = [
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
    use startup::{READS, answered, program};
    let mut rig = Rig::listening_with(&[APP]);
    drain::msaa_focus_committed(&mut rig);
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
