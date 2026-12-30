//! The rules on a focus that wait for its object.

use super::super::inputs::NodeRead;
use super::super::{APP, drain, inputs, msaa, rig, startup};
use super::*;
use verbatim_model::WindowHandle;
use verbatim_model::objects::{HeldIds, MsaaIds};
use verbatim_model::property::{Attribute, Attributes};
use verbatim_protocol::peer::batch::StepOutcome;
use verbatim_protocol::peer::walk_answers::{
    PauseWhy, PausedTree, ReaderCrossingWalkEnd, ReaderPathAnswer, ReaderTreeAnswer, ReaderTreeEnd,
    StopWhy, SubtreeAnswer, TreeNode,
};

/// The object of the client's child 3, on which [`tried`] and [`read_again`] have a
/// focus.
const OBJECT: MsaaIds = msaa::client(3);
/// What Core does once it takes that focus, and the lines of one that a rule refused.
const TAKEN: [&str; 1] = [msaa::MSAA_READ];
const REFUSED: [&str; 1] = ["by test refused: refused by its object"];

/// The rules of the application on an MSAA focus, each what it does to one that its
/// match says, with the rig's own on windows.
pub(super) fn of_focus(rules: &[(&str, &str)]) -> Module {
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
pub(super) fn tried(rules: &[(&str, &str)], role: Role, focused: bool) -> (Rig, Vec<String>) {
    let mut rig = Rig::listening_with(&[APP]);
    drain::msaa_focus_committed(&mut rig);
    let rules = begin_module(&mut rig, of_focus(rules));
    rig.decided();
    let did = tried_on(&mut rig, rules, (21, OBJECT), (role, focused));
    (rig, did)
}

/// The same of the next event, on the object `ids`, read as the node `number`, as
/// judged by the generation `rules`.
fn tried_on(
    rig: &mut Rig,
    rules: RulesGeneration,
    (number, ids): (u64, MsaaIds),
    (role, focused): (Role, bool),
) -> Vec<String> {
    let tell = Box::new(win(EventKind::MsaaFocus, ids));
    let did = rig.tells(FromListener::Event { rules, tell });
    assert_eq!(rig.pumped(did).all(), [drain::reads(&[9])]);
    let window = fixtures::window_of_class(9, "Edit");
    assert_eq!(rig.accepts([window]).all(), ["ask 40 Read"]);
    let mut read = msaa::candidate(number, ids, focused);
    read.values.0.retain(|each| each.id != PropertyId::Role);
    let role = inputs::has(PropertyId::Role, PropertyValue::Role(role));
    read.values.0.insert(0, role);
    msaa::answers(rig, vec![Done::Read(read)]).all()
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
    let near = [
        (
            "refuse",
            "role = \"document\"\nnot.ancestor.states = \"focused\"",
        ),
        ("trust-focus", "role = \"document\"\nchild-count = 2"),
    ];
    for focused in [true, false] {
        let (_, without) = tried(&[], Role::Button, focused);
        assert_eq!(tried(&rules, Role::Button, focused).1, without);
        assert_eq!(tried(&near, Role::Button, focused).1, without);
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
pub(super) fn read_again_by(
    module: Module,
    change: impl FnOnce(NodeRead) -> NodeRead,
) -> (Rig, Vec<String>) {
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

/// `read` of an object that no ids name.
fn nameless(mut read: NodeRead) -> NodeRead {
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
}

/// An object that no ids name is judged by all else that a rule asks: it passes no
/// test of its ids, and fills no window.
#[test]
fn a_focus_that_no_ids_name_is_judged_by_the_rest() {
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

/// The item's read as the focus, the node `number`, at the ids `ids`.
fn item_at(number: u64, ids: MsaaIds) -> NodeRead {
    let mut read = msaa::items::item(number);
    read.values
        .0
        .retain(|each| each.id != PropertyId::MsaaAddress);
    inputs::addressed(read, ids)
}

/// What Core did as a focus was read, and what it then said.
type DidAndSaid = (Vec<String>, Vec<String>);

/// The button of `ids`, focused three times in a row by the rules `rules`: what Core
/// did as each was read, which the first always joins by, and what each then said.
fn thrice(ids: MsaaIds, rules: &[(&str, &str)]) -> (Rig, [DidAndSaid; 3]) {
    let mut rig = Rig::listening_with(&[APP]);
    let rules = begin_module(&mut rig, of_focus(rules));
    let all = [21, 22, 23].map(|number| {
        let did = tried_on(&mut rig, rules, (number, ids), (Role::Button, true));
        if did != TAKEN {
            return (did, Vec::new());
        }
        let said = msaa::items::answers_focus(&mut rig, item_at(number, ids)).said();
        (did, said)
    });
    (rig, all)
}

/// A focus at the ids of the last one is said again if a rule lets it repeat, and
/// so is the next, whether its ids alone make it a repeat or, as for an item, what
/// it reads as at its turn. Without such a rule neither is, and nothing more is
/// asked of it than with no rule at all.
#[test]
fn a_focus_that_a_rule_lets_repeat_is_said_again() {
    let said = || msaa::items::SAID.map(str::to_owned).to_vec();
    let taken = || (TAKEN.map(str::to_owned).to_vec(), said());
    let other = ("allow-repeat", "role = \"document\"\nfocus-inside = true");
    for ids in [msaa::client(0), OBJECT] {
        let (_, all) = thrice(ids, &[("allow-repeat", "role = \"button\"")]);
        assert_eq!(all, [taken(), taken(), taken()], "{ids:?}");
        let (mut rig, without) = thrice(ids, &[]);
        assert_eq!(rig.decided(), ["repeat", "repeat"], "{ids:?}");
        assert_eq!(without[0], taken(), "{ids:?}");
        assert!(without[1..].iter().all(|(_, said)| said.is_empty()));
        let (mut rig, not_its) = thrice(ids, &[other]);
        assert_eq!(rig.decided(), ["repeat", "repeat"], "{ids:?}");
        assert_eq!(not_its, without, "{ids:?}");
    }
}

/// What such a rule needs beyond the object's one read is asked of a repeat alone,
/// and one it does not match, or that another refuses, is dropped.
#[test]
fn a_rule_that_lets_a_focus_repeat_is_asked_of_a_repeat_alone() {
    let let_in = ("allow-repeat", "role = \"button\"\nfocus-inside = true");
    for ids in [msaa::client(0), OBJECT] {
        for (inside, lines) in [(true, &[][..]), (false, &["repeat"])] {
            let mut rig = Rig::listening_with(&[APP]);
            let rules = begin_module(&mut rig, of_focus(&[let_in]));
            let button = (Role::Button, true);
            assert_eq!(tried_on(&mut rig, rules, (21, ids), button), TAKEN);
            let said = msaa::items::answers_focus(&mut rig, item_at(21, ids)).said();
            assert_eq!(said, msaa::items::SAID);
            let did = tried_on(&mut rig, rules, (22, ids), button);
            assert_eq!(did, ["ask 40 Read"], "{ids:?}");
            let told = one_told(22, PropertyId::FocusInside, Flag(inside));
            if msaa::answers(&mut rig, vec![told]).all() == TAKEN {
                let said = msaa::items::answers_focus(&mut rig, item_at(22, ids)).said();
                assert_eq!(!said.is_empty(), inside, "{ids:?}");
            }
            assert_eq!(rig.decided(), lines, "{ids:?}");
        }
    }
    let refuse = ("refuse", "is-current-focus = true");
    let (mut rig, all) = thrice(OBJECT, &[("allow-repeat", "role = \"button\""), refuse]);
    assert_eq!(all[1], (Vec::new(), Vec::new()));
    assert_eq!(rig.decided(), [REFUSED, REFUSED].concat());
}

/// The same after a menu, for the focus that was there before it.
#[test]
fn the_focus_read_after_a_menu_may_repeat_by_a_rule() {
    let mut rig = startup::menu_ended();
    let rules = [("allow-repeat", "states = \"focused\"")];
    begin_module(&mut rig, of_focus(&rules));
    assert_eq!(rig.pass(startup::FAKE), [startup::READS]);
    let program = startup::program("Edit");
    assert_eq!(startup::answered(&mut rig, program), ["ask 40 Read"]);
    let read = of_app(msaa::candidate(21, msaa::client(0), true));
    assert_eq!(msaa::answers(&mut rig, vec![Done::Read(read)]), TAKEN);
}

/// A UI Automation focus on the element that has it is a repeat, unless a rule lets
/// it in by what the event brings.
#[test]
fn a_ui_automation_focus_may_repeat_by_a_rule() {
    for (class, lines) in [("RAIL_WINDOW", &[][..]), ("Grid", &["refused Repeat"])] {
        let mut rig = Rig::listening_with(&[APP]);
        inputs::first(&mut rig);
        let on = format!(
            "backend = \"uia\"\n[event-rules.match]\nkind = \"focus\"\nwindow-class = \"{class}\""
        );
        let rules = [("allow-repeat", on.as_str())];
        let mut module = ruled("\"any\"", &rules, Origin::Installed);
        module.window_rules = of_focus(&[]).window_rules;
        let rules = begin_module(&mut rig, module);
        let mut checked = inputs::checked(None);
        checked.kept = [(fixtures::sent(1, 1), Ok(true))].into_iter().collect();
        let tell = Box::new(inputs::focus_tell(1, 1, Some(checked)));
        let did = rig.tells(FromListener::Event { rules, tell }).all();
        assert_eq!(did.is_empty(), !lines.is_empty(), "{class} {did:?}");
        assert_eq!(rig.decided(), lines, "{class}");
    }
}

/// An attribute made of parts, as the formula of a cell is, is there, though it has no
/// text to test.
#[test]
fn an_attribute_made_of_parts_is_there() {
    let on = "role = \"document\"\nattributes.formula.missing = false";
    let parts = Attribute::Parts([("a".to_owned(), "b".to_owned())].into());
    for (attributes, taken, lines) in [
        (vec![("formula".to_owned(), parts)], &[][..], &REFUSED[..]),
        (Vec::new(), &TAKEN, &[]),
    ] {
        let (mut rig, did) = tried(&[("refuse", on)], Role::Document, true);
        assert_eq!(did, ["ask 40 Read"]);
        let attributes = Attributes(attributes.into_iter().collect());
        let told = inputs::has(
            PropertyId::Ia2Attributes,
            PropertyValue::Attributes(attributes),
        );
        let read = fixtures::node_read(21, 9, PropertyReads(vec![told]));
        let read = msaa::ia2(read, Some(OBJECT), 7);
        assert_eq!(msaa::answers(&mut rig, vec![Done::Read(read)]).all(), taken);
        assert_eq!(rig.decided(), lines);
    }
}

/// The control at the client's child `child` of the node number `number`, as a rule's
/// walk reads its `states`, beside that it is focusable.
pub(super) fn near(number: u64, child: i32, states: &[State]) -> NodeRead {
    let set = states
        .iter()
        .copied()
        .fold(StateSet::new().with(State::Focusable), StateSet::with);
    let states = inputs::has(PropertyId::States, PropertyValue::States(set));
    let read = fixtures::node_read(number, 9, PropertyReads(vec![states]));
    inputs::addressed(read, msaa::client(child))
}

/// The same where nothing but which control it is was asked.
pub(super) fn bare(mut read: NodeRead) -> NodeRead {
    read.values.0.retain(|each| each.id != PropertyId::States);
    read
}

/// The answer of a walk over children that read `nodes`.
pub(super) fn children(nodes: Vec<NodeRead>, end: ReaderTreeEnd<PausedTree>) -> StepOutcome {
    StepOutcome::Done(Done::Subtree(tree(nodes, end)))
}

/// The answer of such a walk that went on.
fn further(nodes: Vec<NodeRead>, end: ReaderTreeEnd<PausedTree>) -> StepOutcome {
    StepOutcome::Done(Done::Resume(tree(nodes, end)))
}

fn tree(nodes: Vec<NodeRead>, end: ReaderTreeEnd<PausedTree>) -> SubtreeAnswer {
    let nodes = nodes.into_iter();
    let nodes = nodes.map(|node| TreeNode { node, parent: None });
    SubtreeAnswer::Tree(ReaderTreeAnswer {
        nodes: nodes.collect(),
        probes: Vec::new(),
        end,
    })
}

pub(super) fn paused(why: PauseWhy) -> ReaderTreeEnd<PausedTree> {
    ReaderTreeEnd::Paused {
        why,
        walk: fixtures::sent(90, 9),
    }
}

/// The answer of a path to `node`, or to none.
pub(super) fn path(node: Option<NodeRead>) -> StepOutcome {
    StepOutcome::Done(Done::PathFrom(match node {
        Some(node) => ReaderPathAnswer::Node(node),
        None => ReaderPathAnswer::Missed { at: 0 },
    }))
}

/// Whether the refusal `on` refuses a button that says it is focused, where each of
/// its requests asks what stands beside the steps that answer it.
fn refuses(on: &str, asked: Vec<(&str, Vec<StepOutcome>)>) -> bool {
    let on = &format!("role = \"button\"\n{on}");
    let (mut rig, mut did) = tried(&[("refuse", on)], Role::Button, true);
    for (asks, steps) in asked {
        assert_eq!(did, [format!("ask 40 {asks}")], "{on}");
        did = rig.answer(APP, inputs::answered(steps)).all();
    }
    let is_refused = did.is_empty();
    assert_eq!(did, if is_refused { &[][..] } else { &TAKEN }, "{on}");
    let lines = if is_refused { &REFUSED[..] } else { &[] };
    assert_eq!(rig.decided(), lines, "{on}");
    is_refused
}

/// An ancestor that is there and is not so, one that is missing, and those of the
/// object's own program that could not be read all leave a `not` around an ancestor to
/// hold. The windows past the edge of that program are asked for only once its own are
/// known to the top and none is so. A walk cut at its bound, or past the edge one that
/// could not be read to its end, leaves it undecided, so that the rule does nothing.
#[test]
fn a_denied_ancestor_holds_unless_one_is_so_or_the_walk_was_cut() {
    use verbatim_protocol::peer::batch::Missing;
    let walked =
        |states: &[State], end| StepOutcome::Done(inputs::walk(vec![near(30, 30, states)], end));
    let failed = ReaderCrossingWalkEnd::ParentFailed {
        why: NoAnswer::Gone,
        from: None,
    };
    let past =
        |states: &[State], end| StepOutcome::Done(inputs::walk(vec![near(31, 31, states)], end));
    let top = ReaderCrossingWalkEnd::Exhausted;
    let edge = ReaderCrossingWalkEnd::ProcessBoundary;
    let most = ReaderCrossingWalkEnd::Most;
    let hung = ReaderCrossingWalkEnd::PlainFrom(WindowHandle::of::<10>());
    let gone = || StepOutcome::NotThere(Missing::Object);
    for (own, past, is_refused) in [
        (walked(&[], top), Some(past(&[], top)), true),
        (walked(&[], top), Some(past(&[State::Busy], top)), false),
        (walked(&[], edge), Some(past(&[], top)), true),
        (walked(&[], edge), Some(past(&[State::Busy], failed)), false),
        (walked(&[], edge), Some(past(&[], failed)), false),
        (walked(&[], edge), Some(past(&[], hung)), false),
        (walked(&[], edge), Some(gone()), false),
        (walked(&[State::Busy], edge), None, false),
        (walked(&[], failed), None, true),
        (walked(&[], most), None, false),
        (walked(&[State::Busy], most), None, false),
        (walked(&[State::Busy], failed), None, false),
        (gone(), None, true),
    ] {
        let case = format!("{own:?} {past:?}");
        let on = "not.ancestor.states = \"busy\"";
        let mut asked = vec![("Ancestors", vec![own])];
        asked.extend(past.map(|past| ("Ancestors", vec![past])));
        let refused = refuses(on, asked);
        assert_eq!(refused, is_refused, "{case}");
    }
}

/// The focused-state test takes the answer of a rule's walk up, whichever it is, and
/// walks itself where the rule's had none.
#[test]
fn the_focused_state_test_uses_the_walk_of_a_rule() {
    let rules = [("refuse", "ancestor.states = \"busy\"")];
    let end = ReaderCrossingWalkEnd::ProcessBoundary;
    for (states, does, decides) in [
        (State::Focused, &TAKEN[..], &[][..]),
        (State::Selected, &[], &["refused NotFocused"]),
    ] {
        let (mut rig, did) = tried(&rules, Role::Button, false);
        assert_eq!(did, ["ask 40 Ancestors"]);
        let walk = inputs::walk(vec![near(30, 30, &[]), near(31, 31, &[states])], end);
        assert_eq!(msaa::answers(&mut rig, vec![walk]), ["ask 40 Ancestors"]);
        // One past the edge is not what that test looks for, as in its own walk.
        let past = vec![near(32, 32, &[State::Focused])];
        let past = inputs::walk(past, ReaderCrossingWalkEnd::Exhausted);
        assert_eq!(msaa::answers(&mut rig, vec![past]).all(), does);
        assert_eq!(rig.decided(), decides);
    }
    let (mut rig, _) = tried(&rules, Role::Button, false);
    assert_eq!(rig.answer(APP, Outcome::NotThere), ["ask 40 Ancestors"]);
    assert_eq!(rig.decided(), ["rules unjudged NotThere"]);
}

/// Start's results page is judged by the window of another program that it is shown in:
/// refused while that is not focused, though the page says it is and a window further up
/// is, and taken once it is, whatever the page says. Neither is judged where what is
/// above could not be read, nor of a page shown in no other window.
#[test]
fn a_page_is_judged_by_another_programs_window_above_it() {
    const INPUT: &str = "window-class = \"Windows.UI.Core.CoreComponentInputSource\"";
    let both = format!("ancestor.all-of = [{{ {INPUT} }}, {{ states = \"focused\" }}]");
    let trust = format!("role = \"document\"\n{both}");
    let refuse = format!("role = \"document\"\nancestor.{INPUT}\nnot.{both}");
    let rules = [("trust-focus", &*trust), ("refuse", &refuse)];
    let window = |number: i32, class, states: &[State]| {
        let mut read = near(number.unsigned_abs().into(), number, states);
        let raw = PropertyValue::RawWindow(fixtures::raw_window(class));
        read.values.0.push(inputs::has(PropertyId::RawWindow, raw));
        read
    };
    let input = |states| window(31, "Windows.UI.Core.CoreComponentInputSource", states);
    let front = |states| window(32, "Windows.UI.Core.CoreWindow", states);
    let in_box = || vec![input(&[]), front(&[State::Focused])];
    let in_results = || vec![input(&[State::Focused]), front(&[])];
    let why = NoAnswer::Gone;
    let failed = ReaderCrossingWalkEnd::ParentFailed { why, from: None };
    let top = ReaderCrossingWalkEnd::Exhausted;
    let unfocused: &[&str] = &["refused NotFocused"];
    for (says_focused, above, end, lines) in [
        (true, in_box(), top, &REFUSED[..]),
        (false, in_results(), top, &[]),
        (true, vec![input(&[])], failed, &[]),
        (false, vec![input(&[])], failed, unfocused),
        (true, Vec::new(), top, &[]),
        (false, Vec::new(), top, unfocused),
    ] {
        let case = format!("{says_focused} {above:?} {end:?}");
        let (mut rig, did) = tried(&rules, Role::Document, says_focused);
        assert_eq!(did, ["ask 40 Ancestors"], "{case}");
        asks_of(&rig.steps_asked[0], &["number: 21 ", "up: Parent,"]);
        let own = inputs::walk(vec![window(30, "Chrome_WidgetWin_1", &[])], top);
        assert_eq!(msaa::answers(&mut rig, vec![own]), ["ask 40 Ancestors"]);
        let past = ["number: 30 ", "up: ParentPastEdge,", "Some(Steps(99))"];
        asks_of(&rig.steps_asked[0], &past);
        let did = msaa::answers(&mut rig, vec![inputs::walk(above, end)]).all();
        let taken = if lines.is_empty() { &TAKEN[..] } else { &[] };
        assert_eq!(did, taken, "{case}");
        assert_eq!(rig.decided(), lines, "{case}");
    }
    // A control that no such rule is about costs no call.
    let without = tried(&[], Role::Button, true).1;
    assert_eq!(tried(&rules, Role::Button, true).1, without);
    // The walk reads the states for a later rule, though this one asks for the class.
    let by_class = format!("ancestor.{INPUT}");
    let mut rig = tried(&[("refuse", &by_class)], Role::Button, true).0;
    drop(msaa::answers(&mut rig, vec![inputs::walk(Vec::new(), top)]).all());
    asks_of(&rig.steps_asked[0], &["up: ParentPastEdge,", "States"]);
}

/// That the step `step` asks each of `parts`.
#[track_caller]
fn asks_of(step: &str, parts: &[&str]) {
    for part in parts {
        assert!(step.contains(part), "{part} in {step}");
    }
}

/// A child is looked for in the whole list, and a count needs one child more than it
/// at most. A list that is cut says nothing of the rest; one that could not be read to
/// its end has no number.
#[test]
fn children_are_looked_at_and_counted_to_the_end_of_their_list() {
    let budget = || paused(PauseWhy::Budget);
    let loops = || ReaderTreeEnd::Stopped(StopWhy::Repeated);
    let two = || vec![near(30, 30, &[]), near(31, 31, &[State::Busy])];
    let one = || vec![near(30, 30, &[])];
    let counted = || two().into_iter().map(bare).collect();
    for (on, answer, is_refused) in [
        (
            "child.states = \"busy\"",
            children(two(), ReaderTreeEnd::Done),
            true,
        ),
        ("child.states = \"busy\"", children(two(), budget()), true),
        (
            "not.child.states = \"busy\"",
            children(two(), loops()),
            false,
        ),
        (
            "not.child.states = \"busy\"",
            children(one(), ReaderTreeEnd::Done),
            true,
        ),
        (
            "not.child.states = \"busy\"",
            children(one(), loops()),
            true,
        ),
        (
            "not.child.states = \"busy\"",
            children(one(), budget()),
            false,
        ),
        (
            "child-count = 2",
            children(counted(), ReaderTreeEnd::Done),
            true,
        ),
        ("child-count = 2", children(counted(), loops()), false),
        ("child-count = 1", children(counted(), budget()), false),
        ("not.child-count = 1", children(counted(), budget()), true),
    ] {
        let case = format!("{on} {answer:?}");
        assert_eq!(
            refuses(on, vec![("Subtree", vec![answer])]),
            is_refused,
            "{case}"
        );
    }
}

/// A child that the reader leaves out takes of a walk's budget, so a count whose
/// walk paused with too few children walks on, over no more than a rule may see.
#[test]
fn a_count_walks_on_past_children_left_out() {
    let none = || Vec::new();
    let one = || vec![bare(near(30, 30, &[]))];
    let other = || vec![bare(near(31, 31, &[]))];
    let budget = || paused(PauseWhy::Budget);
    let whole = || ReaderTreeEnd::Done;
    for (on, rest, is_refused) in [
        ("child-count = 1", vec![further(none(), whole())], true),
        ("child-count = 1", vec![further(other(), whole())], false),
        (
            "not.child-count = 1",
            vec![further(other(), budget())],
            true,
        ),
        (
            "child-count = 1",
            vec![further(none(), budget()), further(none(), whole())],
            true,
        ),
        ("child-count = 1", vec![failed()], false),
    ] {
        let case = format!("{on} {rest:?}");
        let mut asked = vec![("Subtree", vec![children(one(), budget())])];
        asked.extend(rest.into_iter().map(|part| ("Resume", vec![part])));
        assert_eq!(refuses(on, asked), is_refused, "{case}");
    }
    let on = "role = \"button\"\nnot.child-count = 0";
    let (mut rig, mut did) = tried(&[("refuse", on)], Role::Button, true);
    let mut part = children(none(), budget());
    let mut budgets = Vec::new();
    while did != TAKEN && budgets.len() < 20 {
        let [step] = &*rig.steps_asked else {
            panic!("{:?}", rig.steps_asked);
        };
        let (_, most) = step.split_once("budget: Budget(").expect("a budget");
        let (most, _) = most.split_once(')').expect("a number");
        budgets.push(most.parse::<u16>().expect("a number"));
        let part = std::mem::replace(&mut part, further(none(), budget()));
        did = rig.answer(APP, inputs::answered(vec![part])).all();
    }
    assert_eq!(budgets, [1, 1, 2, 4, 8, 16, 32, 64, 128, 256, 488]);
    assert_eq!(rig.decided(), [""; 0]);
}

/// The answer of a step whose call failed, of a control that is still there.
pub(super) fn failed() -> StepOutcome {
    StepOutcome::Failed(inputs::TIMED_OUT)
}

/// Children that could not be read, of a control that answers, are none that a rule
/// finds, and have no number; those of a control that is gone say nothing.
#[test]
fn children_that_fail_to_be_read_are_none_that_a_rule_finds() {
    use verbatim_protocol::peer::batch::Missing;
    const NAMES: &str = "PathFrom PathFrom PathFrom PathFrom";
    let names = || (NAMES, (0..4).map(|_| path(None)).collect());
    let gone = || StepOutcome::NotThere(Missing::Object);
    for (on, answer, is_refused) in [
        ("active-child.missing = true", failed(), true),
        ("active-child.missing = false", failed(), false),
        ("active-child.missing = true", gone(), false),
    ] {
        let case = format!("{on} {answer:?}");
        let asked = vec![names(), ("Subtree", vec![answer])];
        assert_eq!(refuses(on, asked), is_refused, "{case}");
    }
    let count = vec![("Subtree", vec![failed()])];
    assert!(!refuses("child-count = 0", count));
}

/// A walk goes no further than its rule needs, and the child that a control names is
/// asked for with its own parent.
#[test]
fn what_is_asked_of_children_is_what_a_rule_needs() {
    let asked = |on: &str| {
        let on = &format!("role = \"button\"\n{on}");
        tried(&[("refuse", on)], Role::Button, true).0
    };
    let rig = asked("child-count = 2");
    asks_of(&rig.steps_asked[0], &["pause: None", "budget: Budget(3)"]);
    let rig = asked("child.states = \"busy\"");
    asks_of(
        &rig.steps_asked[0],
        &["pause: None", "budget: Budget(1000)"],
    );
    let mut rig = asked("active-child.missing = false");
    let path_of = |steps: &str| format!("path: RawPath([{steps}])");
    for (step, steps) in rig.steps_asked.iter().zip([
        "Names(Focused)",
        "Names(Focused), Move(Parent)",
        "Names(Selected)",
        "Names(Selected), Move(Parent)",
    ]) {
        asks_of(step, &[&path_of(steps)]);
    }
    let names: Vec<_> = (0..4).map(|_| path(None)).collect();
    let did = rig.answer(APP, inputs::answered(names));
    assert_eq!(did, ["ask 40 Subtree"]);
    let pause = "at: Any(NonEmpty { first: HasState(Focused), rest: [HasState(Selected)] })";
    asks_of(&rig.steps_asked[0], &[pause, "budget: Budget(1000)"]);
}

/// The active child is the one the control names as focused, else as selected, if that
/// child says it is so and that the control is its parent, and else the first of the
/// children that says it is.
#[test]
fn the_active_child_is_checked_and_the_focused_one_comes_first() {
    const NAMES: &str = "PathFrom PathFrom PathFrom PathFrom";
    let own = || near(21, 3, &[]);
    let other = || near(50, 50, &[]);
    let none = || [path(None), path(None)];
    let named = |child, parent| [path(Some(child)), path(Some(bare(parent)))];
    let focused = || near(30, 30, &[State::Focused, State::Busy]);
    let selected = || near(31, 31, &[State::Selected]);
    let is_busy = "active-child.states = \"busy\"";
    for (on, first, second, list, is_refused) in [
        (
            is_busy,
            named(focused(), own()),
            named(selected(), own()),
            None,
            true,
        ),
        (is_busy, none(), named(selected(), own()), None, false),
        (
            "active-child.missing = false",
            none(),
            named(selected(), own()),
            None,
            true,
        ),
        // Another's child, and one that is neither.
        (
            is_busy,
            named(focused(), other()),
            named(selected(), own()),
            None,
            false,
        ),
        (
            is_busy,
            named(near(32, 32, &[State::Busy]), own()),
            none(),
            Some(vec![]),
            false,
        ),
        (
            is_busy,
            none(),
            none(),
            Some(vec![near(32, 32, &[State::Busy]), focused()]),
            true,
        ),
        (
            "active-child.missing = true",
            none(),
            none(),
            Some(vec![other()]),
            true,
        ),
    ] {
        let mut asked = vec![(NAMES, [first, second].into_iter().flatten().collect())];
        asked.extend(list.map(|list: Vec<NodeRead>| {
            let is_found = list.len() > 1;
            let end = if is_found {
                paused(PauseWhy::Matched)
            } else {
                ReaderTreeEnd::Done
            };
            ("Subtree", vec![children(list, end)])
        }));
        let case = format!("{on} {asked:?}");
        assert_eq!(refuses(on, asked), is_refused, "{case}");
    }
}

/// A control that two ways lead to is one, by its event's ids or by its unique id
/// alone, so that what it said first stands.
#[test]
fn a_control_met_again_is_the_same_one() {
    let up = || inputs::walk(vec![near(30, 30, &[])], ReaderCrossingWalkEnd::Exhausted);
    let none_past = || {
        let none = inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
        ("Ancestors", vec![StepOutcome::Done(none)])
    };
    let on = "ancestor.states = \"focusable\"\nancestor.child.states = \"busy\"";
    for (child, is_refused) in [(3, false), (4, true)] {
        let down = children(vec![near(40, child, &[State::Busy])], ReaderTreeEnd::Done);
        let mut asked = vec![
            ("Ancestors", vec![StepOutcome::Done(up())]),
            ("Subtree", vec![down]),
        ];
        asked.extend((!is_refused).then(none_past));
        assert_eq!(refuses(on, asked), is_refused, "{child}");
    }
    let numbered = |number, event, id, states| {
        let mut read = near(number, 3, states);
        read.values
            .0
            .retain(|each| each.id != PropertyId::MsaaAddress);
        msaa::ia2(read, event, id)
    };
    let on = "ancestor.states = \"focusable\"\nancestor.child.states = \"focusable\"\n\
              ancestor.child.child.states = \"busy\"";
    for (id, is_refused) in [(7, false), (8, true)] {
        let child = numbered(40, Some(msaa::client(40)), 7, &[]);
        let again = numbered(41, None, id, &[State::Busy]);
        let walk = |node| vec![children(vec![node], ReaderTreeEnd::Done)];
        let mut asked = vec![
            ("Ancestors", vec![StepOutcome::Done(up())]),
            ("Subtree", walk(child)),
            ("Subtree", walk(again)),
        ];
        asked.extend((!is_refused).then(none_past));
        assert_eq!(refuses(on, asked), is_refused, "{id}");
    }
}

/// What is asked of more controls than one request has steps for is asked in several.
#[test]
fn many_controls_are_asked_in_several_requests() {
    let row = |child: i32| near(child.unsigned_abs().into(), child, &[]);
    let rows = (100..117).map(row).collect();
    let empty = || children(Vec::new(), ReaderTreeEnd::Done);
    let first = ["Subtree"; 16].join(" ");
    let asked = vec![
        ("Subtree", vec![children(rows, ReaderTreeEnd::Done)]),
        (&*first, (0..16).map(|_| empty()).collect()),
        (
            "Subtree",
            vec![children(
                vec![near(30, 30, &[State::Busy])],
                ReaderTreeEnd::Done,
            )],
        ),
    ];
    assert!(refuses(
        "child.states = \"focusable\"\nchild.child.states = \"busy\"",
        asked
    ));
}

/// The listener's rules judge such an object by the class of its window, and it passes
/// no test of its ids.
#[test]
fn the_listeners_rules_judge_the_class_of_a_focus_that_no_ids_name() {
    for (on, is_refused) in [
        ("raw-window-class = \"Edit\"\nnot.child-id = 3", true),
        (
            "raw-window-class = \"Edit\"\nchild-id.at-least = -1000",
            false,
        ),
    ] {
        let on = format!("backend = \"msaa\"\n[event-rules.match]\nkind = \"focus\"\n{on}");
        let mut module = refusal("\"any\"", &on, Origin::BuiltIn);
        assert_eq!((module.refusals.len(), module.event_rules.len()), (1, 0));
        module.window_rules = of_focus(&[]).window_rules;
        let (mut rig, did) = read_again_by(module, nameless);
        assert_eq!(rig.decided() == REFUSED, is_refused, "{on} {did:?}");
    }
}
