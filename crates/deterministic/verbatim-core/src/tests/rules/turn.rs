//! The refusals of a change that wait for its turn.

use super::super::inputs::{self, answers, first, identified};
use super::super::{APP, classic, drain, msaa, rig};
use super::*;
use crate::features::{DescriptionRead, NameRead, StatesRead, ValueRead};
use crate::sim::Key;
use crate::{Goes, Input};
use verbatim_model::{CellPosition, GestureId};
use verbatim_protocol::peer::batch::StepOutcome;
use verbatim_protocol::peer::walk::{RawPath, Relation, StepMove};
use verbatim_protocol::peer::walk_answers::ReaderPathAnswer;
use verbatim_protocol::peer::{
    AppFailure, Cached, Changed, Failure, Outcome, ReaderOutpostTell, RequestNumber, StateBy,
};

/// What a change's own read asks, and what one step to another control does.
const READ: &str = "ask 40 Read";
const STEP: &str = "ask 40 PathFrom";
const REFUSED: [&str; 1] = ["by test refused: refused by its object"];

/// A focus on control 1 with its watch, once the refusal `on` is in force.
fn focused(on: &str) -> (Rig, RequestNumber) {
    focused_by(on, Origin::Installed)
}

/// The same by a rule of `origin`: the listener has a built-in one of what an event
/// carries, and Core judges it on the changes that the listener does not hear.
fn focused_by(on: &str, origin: Origin) -> (Rig, RequestNumber) {
    let mut rig = Rig::listening_with(&[APP]);
    first(&mut rig);
    let watch = rig.last(APP);
    if !on.is_empty() {
        begins(&mut rig, on, origin);
    }
    rig.decided();
    (rig, watch)
}

/// A rule of `origin` that refuses what an element tells, by the tests `on`, comes into
/// force.
fn begins(rig: &mut Rig, on: &str, origin: Origin) {
    let matched = format!("backend = \"uia\"\n[event-rules.match]\n{on}");
    begin_module(rig, refusal("\"any\"", &matched, origin));
}

/// A first focus on control 1, an element of the class `class`, found.
fn found_of_class(rig: &mut Rig, class: &str) {
    inputs::focuses(rig, 1, 1).all();
    let mut read = inputs::control(1, 1);
    for answer in &mut read.values.0 {
        if answer.id == PropertyId::ClassName {
            answer.value = Ok(Some(PropertyValue::Text(class.to_owned())));
        }
    }
    let steps = vec![
        StepOutcome::Done(Done::Read(read)),
        StepOutcome::Done(inputs::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted)),
    ];
    rig.answer(Peer::Listener, inputs::answered(steps)).all();
    inputs::finds(rig, 1, 1).all();
}

/// `event` was told of an element of the class "Key", and its own read is asked for.
fn told_of_key(rig: &mut Rig, watch: RequestNumber, event: UiaEvent) {
    let mut tell = fixtures::uia(event, 7);
    let text = |id, text: &str| inputs::has(id, PropertyValue::Text(text.to_owned()));
    let brought = [(PropertyId::ClassName, "Key"), (PropertyId::Name, "Pear")];
    let brought = brought.map(|(id, is)| text(id, is));
    tell.cached = Cached::new(PropertyReads(brought.into())).expect("two texts");
    let tell = ReaderOutpostTell::Uia(tell);
    rig.followed(APP, watch, tell).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [READ]);
}

/// What Core does once a change of `property` was told and read as `read`.
fn changed(
    rig: &mut Rig,
    watch: RequestNumber,
    property: PropertyId,
    read: PropertyReads,
) -> Vec<String> {
    told_of_key(rig, watch, fixtures::changed(property));
    let read = StepOutcome::Done(Done::Read(identified(1, 1, read)));
    rig.answer(APP, inputs::answered([read])).all()
}

/// What Core does once a change of the name was read as "new".
fn renamed(on: &str) -> (Rig, Vec<String>) {
    let (mut rig, watch) = focused(on);
    let did = renamed_on(&mut rig, watch);
    (rig, did)
}

fn renamed_on(rig: &mut Rig, watch: RequestNumber) -> Vec<String> {
    let name = PropertyValue::Text("new".to_owned());
    let read = answers::<NameRead>([inputs::has(PropertyId::Name, name)]);
    changed(rig, watch, PropertyId::Name, read)
}

/// The answer of a step to the control 9, with its automation id `id` where the rule
/// `test` asks for one.
fn there(id: &str, test: &str) -> StepOutcome {
    let id = inputs::has(PropertyId::AutomationId, PropertyValue::Text(id.to_owned()));
    let ids = [id].into_iter().filter(|_| test.contains("automation-id"));
    let node = identified(9, 9, PropertyReads(ids.collect()));
    StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Node(node)))
}

/// Of no rule, of one of another kind and of one that the event itself rules out,
/// a change makes the one call it always made; one refused by what the event carries
/// makes no more, though no gate judged it as it arrived, and nothing of it is said.
#[test]
fn a_change_asks_nothing_for_a_rule_that_cannot_match() {
    let parent = "parent.automation-id = \"list\"";
    for on in [
        String::new(),
        format!("kind = \"description-change\"\nuia-class-name = \"Key\"\n{parent}"),
        format!("kind = \"name-change\"\nuia-class-name = \"Other\"\n{parent}"),
        "kind = \"name-change\"\nuia-class-name = \"Other\"".to_owned(),
    ] {
        let (mut rig, did) = renamed(&on);
        assert_eq!(did, ["say new"], "{on}");
        assert_eq!(rig.decided(), [""; 0]);
    }
    for origin in [Origin::BuiltIn, Origin::Installed] {
        let (mut rig, watch) =
            focused_by("kind = \"name-change\"\nuia-class-name = \"Key\"", origin);
        assert_eq!(renamed_on(&mut rig, watch), [""; 0], "{origin:?}");
        assert_eq!(rig.decided(), REFUSED);
    }
}

/// The control beside it that is so, is not so, is missing or was not read, with the
/// test and with its denial: only what was not read passes neither, and so its denial.
#[test]
fn a_change_is_refused_by_the_control_beside_it() {
    let unread = || StepOutcome::Failed(Failure::Call(AppFailure::TimedOut));
    let missing = || StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Missed { at: 0 }));
    for (test, so, other, none, failed) in [
        ("parent.automation-id = \"list\"", true, false, false, false),
        (
            "not.parent.automation-id = \"list\"",
            false,
            true,
            true,
            true,
        ),
        ("parent.missing = true", false, false, true, false),
        ("not.parent.missing = true", true, true, false, true),
    ] {
        let given = [
            (there("list", test), so),
            (there("b", test), other),
            (missing(), none),
            (unread(), failed),
        ];
        for (step, refused) in given {
            let (mut rig, did) = renamed(&format!(
                "kind = \"name-change\"\nuia-class-name = \"Key\"\n{test}"
            ));
            assert_eq!(did, [STEP], "{test}");
            let parent = RawPath::of([Relation::Move(StepMove::Parent)]);
            assert_eq!(rig.read, Some(format!("{parent:?}")));
            let of = format!("{test} {step:?}");
            let did = rig.answer(APP, inputs::answered([step])).all();
            assert_eq!(did.is_empty(), refused, "{of}");
            assert_eq!(rig.decided(), if refused { &REFUSED[..] } else { &[] });
        }
    }
}

/// The states that the change's own read gave are asked for no second time.
#[test]
fn a_change_of_states_is_judged_by_its_own_read() {
    for (state, refused) in [(State::Focused, false), (State::Expanded, true)] {
        let (mut rig, watch) =
            focused("kind = \"state-change\"\nuia-class-name = \"Key\"\nnot.states = \"focused\"");
        let states = PropertyValue::States(StateSet::new().with(state));
        let role = PropertyValue::Role(Role::Button);
        let read = answers::<StatesRead>([
            inputs::has(PropertyId::Role, role),
            inputs::has(PropertyId::States, states),
        ]);
        changed(&mut rig, watch, PropertyId::States, read);
        assert_eq!(
            rig.decided(),
            if refused { &REFUSED[..] } else { &[] },
            "{state:?}"
        );
        assert!(rig.idle());
    }
}

/// What a change of this kind reads, a new text or a checked check box.
fn new_after(kind: &str) -> PropertyReads {
    let text = |id| inputs::has(id, PropertyValue::Text("new".to_owned()));
    match kind {
        "name-change" => answers::<NameRead>([text(PropertyId::Name)]),
        "value-change" => answers::<ValueRead>([text(PropertyId::Value)]),
        "description-change" => answers::<DescriptionRead>([text(PropertyId::Description)]),
        _ => answers::<StatesRead>([
            inputs::has(PropertyId::Role, PropertyValue::Role(Role::CheckBox)),
            inputs::has(
                PropertyId::States,
                PropertyValue::States(StateSet::new().with(State::Checked)),
            ),
        ]),
    }
}

/// Core makes the changes of a focus found late itself. A rule refuses one as it does the
/// change that the outpost tells, by what Core holds of the control, with no call but the
/// change's own. Which property of UI Automation changed is known but for the states'.
#[test]
fn a_change_that_core_makes_of_an_element_is_refused() {
    for (kind, test, refused) in [
        ("name-change", "", true),
        ("name-change", "property = \"name\"", true),
        ("value-change", "property = \"value\"", true),
        ("description-change", "property = \"help-text\"", true),
        ("state-change", "", true),
        ("state-change", "property = \"toggle-state\"", false),
        ("state-change", "not.property = \"toggle-state\"", true),
    ] {
        let on = format!("kind = \"{kind}\"\nuia-class-name = \"Key\"\n{test}");
        let mut rig = Rig::listening_with(&[APP]);
        found_of_class(&mut rig, "Key");
        begins(&mut rig, &on, Origin::Installed);
        rig.decided();
        let asked = rig.does(move |cx| {
            let focus = cx.focus().expect("a focus");
            match kind {
                "name-change" => cx.raise::<crate::NameChange>(focus),
                "value-change" => cx.raise::<crate::ValueChange>(focus),
                "description-change" => cx.raise::<crate::DescriptionChange>(focus),
                _ => cx.raise::<crate::StateChange>(focus),
            }
        });
        asked.nothing();
        assert_eq!(rig.pass(PUMP_MAX_DELAY), [READ], "{on}");
        let read = new_after(kind);
        let read = StepOutcome::Done(Done::Read(identified(1, 1, read)));
        let did = rig.answer(APP, inputs::answered([read])).all();
        assert_eq!(did.is_empty(), refused, "{on} {did:?}");
        assert_eq!(
            rig.decided(),
            if refused { &REFUSED[..] } else { &[] },
            "{on}"
        );
    }
}

/// A question that has no answer, as its window hangs, leaves the change to be said.
#[test]
fn a_change_whose_question_has_no_answer_is_said() {
    let (mut rig, did) = renamed(
        "kind = \"name-change\"\nuia-class-name = \"Key\"\nnot.parent.automation-id = \"list\"",
    );
    assert_eq!(did, [STEP]);
    let did = rig.answer(APP, Outcome::NotThere).all();
    assert_eq!(did, ["say new"]);
    assert_eq!(rig.decided(), ["rules unjudged NotThere"]);
}

/// If the user leaves the program while that question is out, the change is not said.
#[test]
fn a_change_left_while_a_rule_asks_is_not_said() {
    let (mut rig, did) = renamed(
        "kind = \"name-change\"\nuia-class-name = \"Key\"\nnot.parent.automation-id = \"list\"",
    );
    assert_eq!(did, [STEP]);
    rig.goes_to(&[3]);
    let did = rig.pass(crate::machinery::reducer::CHECK * 2).all();
    assert_eq!(did, ["cancel 40 Withdrawn"]);
    assert_eq!(rig.decided()[1..], ["rules unjudged Left"]);
}

/// A change of the value of the focus, control 1's, is refused as a change of its
/// name is, by what the event carries or by another control.
#[test]
fn a_change_of_an_elements_value_is_refused() {
    for (test, asks, refused) in [
        ("", false, true),
        ("parent.automation-id = \"list\"", true, true),
        ("parent.automation-id = \"other\"", true, false),
    ] {
        let (mut rig, watch) = focused(&format!(
            "kind = \"value-change\"\nuia-class-name = \"Key\"\n{test}"
        ));
        let value = PropertyValue::Text("5".to_owned());
        let read = answers::<ValueRead>([inputs::has(PropertyId::Value, value)]);
        let mut did = changed(&mut rig, watch, PropertyId::Value, read);
        if asks {
            assert_eq!(did, [STEP], "{test}");
            did = rig
                .answer(APP, inputs::answered([there("list", test)]))
                .all();
        }
        let said: &[&str] = if refused { &[] } else { &["say 5"] };
        assert_eq!(did, said, "{test}");
        assert_eq!(rig.decided(), if refused { &REFUSED[..] } else { &[] });
    }
}

/// A change that an element tells is refused by a rule that names its property, and by
/// none that names another.
#[test]
fn a_rule_names_the_property_that_an_element_told() {
    let changed = [
        (Changed::Name, "name-change", "name"),
        (Changed::Value, "value-change", "value"),
        (Changed::Description, "description-change", "help-text"),
        (
            Changed::States(StateBy::IsEnabled),
            "state-change",
            "is-enabled",
        ),
        (
            Changed::States(StateBy::ExpandState),
            "state-change",
            "expand-state",
        ),
        (
            Changed::States(StateBy::ToggleState),
            "state-change",
            "toggle-state",
        ),
    ];
    for (event, kind, told) in changed {
        // A rule on a property that its kind does not have does not load.
        for (_, _, named) in changed.into_iter().filter(|(_, of, _)| *of == kind) {
            let (mut rig, watch) = focused(&format!(
                "kind = \"{kind}\"\nuia-class-name = \"Key\"\nproperty = \"{named}\""
            ));
            told_of_key(&mut rig, watch, UiaEvent::PropertyChanged(event));
            let read = StepOutcome::Done(Done::Read(identified(1, 1, new_after(kind))));
            rig.answer(APP, inputs::answered([read])).all();
            let logged: &[&str] = if named == told { &REFUSED } else { &[] };
            assert_eq!(rig.decided(), logged, "{told} by {named}");
        }
    }
}

/// What Core does once an MSAA change of `kind` of the client object of window 9, of
/// the class `Edit`, was told by a listener that has `rules`, and its window read.
fn msaa_changed(rig: &mut Rig, rules: RulesGeneration, kind: EventKind) -> Vec<String> {
    msaa_changed_on(rig, rules, kind, msaa::client(0))
}

/// The same of the object `ids` of that window.
fn msaa_changed_on(
    rig: &mut Rig,
    rules: RulesGeneration,
    kind: EventKind,
    ids: MsaaIds,
) -> Vec<String> {
    let tell = Box::new(win(kind, ids));
    rig.tells(FromListener::Event { rules, tell }).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [drain::reads(&[9])]);
    // The rules began anew, so the window's own reader is chosen anew.
    assert_eq!(drain::accepts(rig, &[9]), [READ]);
    let now = rig.now.0;
    msaa::provider(rig, false, now).all()
}

/// An MSAA change of value, told by the listener, waits for its turn where a rule
/// names what the event does not carry, all of which one request asks: here the role
/// and the states, denied beside whether it is the window's content, which its ids
/// tell. A rule that the event rules out asks nothing.
#[test]
fn an_msaa_change_of_value_is_refused_by_a_read_of_its_control() {
    let field = [State::Focusable];
    let link = [State::Focusable, State::ReadOnly, State::Linked];
    for (class, content, read, refused) in [
        ("Edit", false, Some((Role::Button, &field[..])), true),
        ("Edit", false, Some((Role::Button, &link[..])), false),
        ("Edit", false, Some((Role::Link, &field[..])), false),
        ("Edit", false, None, false),
        ("Edit", true, None, false),
        ("Other", false, None, false),
    ] {
        let of = format!("{class} {content} {read:?}");
        let mut rig = classic::item("Button", Role::Button);
        // The focus is its window's content, so the rule denies that it is not.
        let matched = format!(
            "backend = \"msaa\"\n[event-rules.match]\nkind = \"value-change\"\n\
             window-class = \"{class}\"\nrole = \"button\"\nstates = \"focusable\"\n\
             not.any-of = [\n  {{ states.all-of = [\"read-only\", \"linked\"] }},\n  \
             {{ is-window-content = {content} }},\n]"
        );
        let rules = begin_with(&mut rig, &matched);
        rig.decided();
        assert_eq!(
            msaa_changed(&mut rig, rules, EventKind::ValueChange),
            [READ]
        );
        let value = |value| {
            let value = PropertyValue::Text(value);
            let read = answers::<ValueRead>([inputs::has(PropertyId::Value, value)]);
            let read = fixtures::node_read(20, msaa::WINDOW, read);
            Done::Read(inputs::addressed(read, msaa::client(0)))
        };
        let mut did = msaa::answers(&mut rig, vec![value("5".to_owned())]).all();
        if class == "Edit" && !content {
            assert_eq!(did, [READ], "{of} {:?}", rig.read);
            let set = rig.read.clone().expect("a read");
            assert!(set.contains("Role") && set.contains("States"), "{set}");
            did = if let Some((role, states)) = read {
                let read = PropertyReads(vec![
                    inputs::has(PropertyId::Role, PropertyValue::Role(role)),
                    inputs::has(
                        PropertyId::States,
                        PropertyValue::States(states.iter().copied().collect()),
                    ),
                ]);
                let read = fixtures::node_read(20, msaa::WINDOW, read);
                let read = inputs::addressed(read, msaa::client(0));
                msaa::answers(&mut rig, vec![Done::Read(read)])
            } else {
                rig.answer(APP, Outcome::NotThere)
            }
            .all();
        }
        let said: &[&str] = if refused { &[] } else { &["say 5"] };
        assert_eq!(did, said, "{of}");
        let is_lost = class == "Edit" && !content && read.is_none();
        let decided: &[&str] = match (refused, is_lost) {
            (true, _) => &REFUSED,
            (false, true) => &["rules unjudged NotThere"],
            (false, false) => &[],
        };
        assert_eq!(rig.decided(), decided, "{of}");
    }
}

/// An MSAA change of name or description is judged as one of value is, by a rule of its
/// own kind alone.
#[test]
fn an_msaa_change_of_name_or_description_is_refused_by_its_kind() {
    let of = |read| {
        let read = fixtures::node_read(20, msaa::WINDOW, read);
        vec![Done::Read(inputs::addressed(read, msaa::client(0)))]
    };
    for (event, kind, by) in [
        (EventKind::NameChange, "name-change", "name-change"),
        (EventKind::NameChange, "name-change", "description-change"),
        (
            EventKind::DescriptionChange,
            "description-change",
            "description-change",
        ),
        (
            EventKind::DescriptionChange,
            "description-change",
            "name-change",
        ),
    ] {
        let mut rig = classic::item("Button", Role::Button);
        let matched = format!(
            "backend = \"msaa\"\n[event-rules.match]\nkind = \"{by}\"\n\
             window-class = \"Edit\"\nrole = \"button\""
        );
        let rules = begin_with(&mut rig, &matched);
        rig.decided();
        assert_eq!(msaa_changed(&mut rig, rules, event), [READ]);
        let mut did = msaa::answers(&mut rig, of(new_after(kind))).all();
        if by == kind {
            assert_eq!(did, [READ], "{kind}");
            let role = inputs::has(PropertyId::Role, PropertyValue::Role(Role::Button));
            did = msaa::answers(&mut rig, of(PropertyReads(vec![role]))).all();
            assert_eq!(rig.decided(), REFUSED);
        }
        let said: &[&str] = if by == kind { &[] } else { &["say new"] };
        assert_eq!(did, said, "{kind} by {by}");
    }
}

/// An MSAA change of states waits for its turn, where its own read tells them: judged
/// as it arrives, with none read, a rule that denies one would refuse every change. So
/// is one that Core makes, of a change of the selection.
#[test]
fn an_msaa_change_of_states_is_judged_by_its_own_read() {
    let ways = [EventKind::StateChange, EventKind::SelectionRemove];
    for (way, focus) in ways.into_iter().flat_map(|way| [(way, true), (way, false)]) {
        let mut rig = classic::item("Button", Role::Button);
        let matched = "backend = \"msaa\"\n[event-rules.match]\nkind = \"state-change\"\n\
                       window-class = [\"Edit\", \"Button\"]\nnot.states = \"focused\"";
        let rules = begin_with(&mut rig, matched);
        rig.decided();
        let did = msaa_changed(&mut rig, rules, way);
        assert_eq!(did, [READ], "{way:?}");
        let states = [State::Pressed, State::Focused];
        let did = classic::now_with(&mut rig, if focus { &states } else { &states[..1] }).all();
        let refused = !focus;
        assert_eq!(did.is_empty(), refused, "{way:?} {did:?}");
        assert_eq!(rig.decided(), if refused { &REFUSED[..] } else { &[] });
    }
}

/// Core says and sounds nothing for a change outside the focus and its ancestors, so a
/// rule on one asks nothing: not for a progress bar, whose rules are to be judged before
/// it is sounded, nor for the items that Select All selects in a long list.
#[test]
fn a_change_elsewhere_costs_a_rule_nothing() {
    for kind in [
        EventKind::ValueChange,
        EventKind::StateChange,
        EventKind::SelectionAdd,
    ] {
        let mut rig = classic::item("Button", Role::Button);
        let matched = "backend = \"msaa\"\n[event-rules.match]\n\
                       kind = [\"value-change\", \"state-change\"]\n\
                       window-class = [\"Edit\", \"Button\"]\nnot.states = \"focused\"";
        let rules = begin_with(&mut rig, matched);
        rig.decided();
        let did = msaa_changed_on(&mut rig, rules, kind, msaa::client(3));
        assert_eq!(did, [""; 0], "{kind:?}");
        assert_eq!(rig.decided(), [""; 0], "{kind:?}");
        assert!(rig.idle());
    }
}

/// A focus told while the question is out waits for its answer: the change of the one
/// it leaves is refused, or said, before the new focus is read.
#[test]
fn a_focus_told_as_a_change_is_judged_waits_for_it() {
    for (id, refused) in [("list", true), ("other", false)] {
        let test = "parent.automation-id = \"list\"";
        let (mut rig, did) = renamed(&format!(
            "kind = \"name-change\"\nuia-class-name = \"Key\"\n{test}"
        ));
        assert_eq!(did, [STEP]);
        let did = inputs::focuses(&mut rig, 5, 1).all();
        assert_eq!(did, [""; 0], "{id}");
        let did = rig.answer(APP, inputs::answered([there(id, test)])).all();
        let read = "ask Listener Read Ancestors";
        let did_then: &[&str] = if refused { &[read] } else { &["say new", read] };
        assert_eq!(did, did_then);
        assert_eq!(rig.decided(), if refused { &REFUSED[..] } else { &[] });
    }
}

/// `read` in a window of the application's.
pub(in crate::tests) fn of_app(read: NodeRead) -> NodeRead {
    let program = ProgramOf::Owner(named(ProcessKey::Run(APP.run())));
    inputs::windowed(read, |window| window.program = program)
}

/// The rules on an MSAA event of the kind `kind` alone, each what it does to one that
/// its match says, with the rig's own on windows.
pub(super) fn on_focus(kind: EventKind, rules: &[(&str, &str)]) -> Module {
    let kind = match kind {
        EventKind::Foreground => "foreground",
        EventKind::MenuStart | EventKind::PopupStart => "menu-start",
        _ => "focus",
    };
    let of = format!("backend = \"msaa\"\n[event-rules.match]\nkind = \"{kind}\"");
    let rules = rules
        .iter()
        .map(|(does, on)| (*does, format!("{of}\n{on}")));
    let rules: Vec<_> = rules.collect();
    let rules: Vec<_> = rules.iter().map(|(does, on)| (*does, &**on)).collect();
    let mut module = ruled("[\"app40\"]", &rules, Origin::BuiltIn);
    let rigs = rig::rigs_module();
    let rigs = &rigs.outcome().expect("it loads").module().window_rules;
    module.window_rules.clone_from(rigs);
    module
}

/// All that Core does once an event of `kind` on the client object of window 9, of
/// `role`, has its object committed below a group named "Format", by the rules `rules`.
pub(super) fn moves(kind: EventKind, role: Role, rules: &[(&str, &str)]) -> (Rig, Vec<String>) {
    moves_by(kind, role, on_focus(kind, rules))
}

/// The same by the rules of `module`.
pub(super) fn moves_by(kind: EventKind, role: Role, module: Module) -> (Rig, Vec<String>) {
    let mut rig = Rig::listening_with(&[APP]);
    let rules = begin_module(&mut rig, module);
    rig.decided();
    let ids = msaa::client(0);
    let tell = Box::new(win(kind, ids));
    let did = rig.tells(FromListener::Event { rules, tell });
    if kind == EventKind::Foreground {
        did.nothing();
        rig.pass(PUMP_MAX_DELAY).all();
        assert_eq!(drain::front_is(&mut rig, 9), [drain::reads(&[9])]);
    } else {
        assert_eq!(rig.pumped(did).all(), [drain::reads(&[9])]);
    }
    let window = fixtures::window_of_class(9, "Edit");
    assert_eq!(rig.accepts([window]), [READ]);
    let of_role = |read| telling(of_app(read), PropertyId::Role, PropertyValue::Role(role));
    let read = of_role(msaa::candidate(21, ids, true));
    assert_eq!(
        msaa::answers(&mut rig, vec![Done::Read(read)]),
        [msaa::MSAA_READ]
    );
    let group = PropertyValue::Role(Role::Group);
    let group = telling(msaa::ancestor(30, 9, false), PropertyId::Role, group);
    let above = inputs::walk(
        vec![called(group, "Format")],
        ReaderCrossingWalkEnd::Exhausted,
    );
    let read = called(of_role(msaa::object(21, ids, true)), "Bold");
    let did = msaa::answers(&mut rig, vec![inputs::committed_read(read), above]);
    (rig, did.all())
}

/// The kinds that move the focus, each with a role that its object may have.
const MOVES: [(EventKind, Role); 4] = [
    (EventKind::MsaaFocus, Role::Button),
    (EventKind::Foreground, Role::Button),
    (EventKind::MenuStart, Role::Menu),
    (EventKind::PopupStart, Role::Menu),
];

/// The job that commits the object of each kind of event names that kind as it starts.
#[test]
fn a_focus_names_the_event_that_moved_it() {
    for (kind, role) in MOVES {
        let (mut rig, _) = moves(kind, role, &[]);
        let starts = rig.starts();
        rig.decided();
        let focuses = starts.iter().filter(|line| line.starts_with("focus,"));
        let name = kind.entry().name;
        let named = format!("focus, {name}, window 9 of 40");
        assert_eq!(focuses.collect::<Vec<_>>(), [&named]);
    }
}

/// A silent focus, foreground or menu start is committed and its hooks run, and what is
/// entered above it is said, but nothing of itself. The log names the rule, and the one
/// that leaves out the more where both match, whichever comes first.
#[test]
fn a_silent_focus_says_only_what_is_above_it() {
    let (all, speech) = (("silent", ""), ("silent-in-speech", ""));
    let everywhere = "by test silentd: left out of announcement";
    let in_speech = "by test silent-in-speechd: left out of speech";
    for (kind, role) in MOVES {
        let (mut rig, loud) = moves(kind, role, &[]);
        let before = rig.decided();
        let (last, above) = loud.split_last().expect("it is said");
        assert!(last.starts_with("say Bold"), "{kind:?}: {loud:?}");
        let group = above.iter().any(|line| line.starts_with("say Format"));
        assert!(group, "{kind:?}: {loud:?}");
        let gained = inputs::reacted(&mut rig);
        for (rules, log) in [
            (&[all][..], everywhere),
            (&[speech][..], in_speech),
            (&[speech, all][..], everywhere),
        ] {
            let (mut rig, did) = moves(kind, role, rules);
            assert_eq!(did, above, "{kind:?} {log}");
            let logged = rig.decided();
            assert_eq!(
                logged.split_last(),
                Some((&log.to_owned(), &before[..])),
                "{kind:?}"
            );
            assert_eq!(inputs::reacted(&mut rig), gained, "{kind:?} {log}");
        }
    }
}

/// The control of the last decision of a rule, as the log names it.
fn named_in_log(rig: &mut Rig) -> String {
    let by = rig.decisions.iter().rev().find_map(|decision| {
        let line = format!("{decision:?}");
        let (_, of) = line.split_once("HeldFacts { ")?;
        of.split_once(" }").map(|(of, _)| of.to_owned())
    });
    rig.decided();
    by.expect("a rule decided")
}

/// The log names the control as far as the judge of the rule held it, whatever the rule
/// asked of it, and what no one read is left out: what the event brought of one refused
/// as it arrived, what the event and the change's own read gave of one refused at its
/// turn, and all of one kept silent.
#[test]
fn the_log_names_the_control_of_a_rule() {
    let mut rig = Rig::listening_with(&[APP]);
    let on =
        "backend = \"uia\"\n[event-rules.match]\nkind = \"focus\"\nwindow-class = \"RAIL_WINDOW\"";
    let rules = begin_module(&mut rig, refusal("\"any\"", on, Origin::Installed));
    rig.decided();
    let mut tell = fixtures::focus(7);
    for (id, value) in [
        (PropertyId::Role, PropertyValue::Role(Role::Button)),
        (PropertyId::Name, PropertyValue::Text("Pear".to_owned())),
    ] {
        tell.cached = fixtures::recached(&tell.cached, id, Ok(Some(value)));
    }
    let tell = Box::new(ListenerTell::UiaFocus(tell));
    rig.tells(FromListener::Event { rules, tell }).nothing();
    let brought = named_in_log(&mut rig);
    assert_eq!(brought, "role: Is(Button), name: Is(Some(\"Pear\"))");

    let (mut rig, watch) = focused("kind = \"state-change\"\nuia-class-name = \"Key\"");
    let states = PropertyValue::States(StateSet::new().with(State::Expanded));
    let read = answers::<StatesRead>([
        inputs::has(PropertyId::Role, PropertyValue::Role(Role::Button)),
        inputs::has(PropertyId::States, states),
    ]);
    changed(&mut rig, watch, PropertyId::States, read);
    let read = named_in_log(&mut rig);
    assert_eq!(
        read,
        "role: Is(Button), states: Is([Expanded]), name: Is(Some(\"Pear\"))"
    );

    let (mut rig, _) = moves(EventKind::MsaaFocus, Role::Button, &[("silent", "")]);
    let whole = named_in_log(&mut rig);
    assert!(
        whole.starts_with("role: Is(Button), states: Is(["),
        "{whole}"
    );
    assert!(whole.ends_with("name: Is(Some(\"Bold\"))"), "{whole}");
}

/// A dialog's own text is not asked for where the dialog, as the focus, is silent.
#[test]
fn a_silent_dialogs_text_is_not_read() {
    let asks = |rules| {
        let (mut rig, did) = moves(EventKind::MsaaFocus, Role::Dialog, rules);
        assert_eq!(rig.decided().len(), rules.len());
        did.iter().filter(|line| line.starts_with("ask ")).count()
    };
    let (loud, silent) = (asks(&[]), asks(&[("silent", "")]));
    assert_eq!(loud, silent + 1);
}

/// The application's control 1, silent where it matches `on`, read as the focus by the
/// listener: its node is asked for next.
fn heard(on: &str) -> Rig {
    heard_as(on, inputs::control(1, 1), Vec::new())
}

/// The same, control 1 read as `read` below the controls `above`.
fn heard_as(on: &str, read: NodeRead, above: Vec<NodeRead>) -> Rig {
    heard_by(&[("silent", on)], read, above)
}

/// The same by these rules on a focus.
pub(super) fn heard_by(rules: &[(&str, &str)], read: NodeRead, above: Vec<NodeRead>) -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    let on = |on: &str| format!("backend = \"uia\"\n[event-rules.match]\nkind = \"focus\"\n{on}");
    let rules: Vec<_> = rules.iter().map(|(does, of)| (*does, on(of))).collect();
    let rules: Vec<_> = rules.iter().map(|(does, on)| (*does, &**on)).collect();
    begin_module(&mut rig, ruled("[\"app40\"]", &rules, Origin::BuiltIn));
    inputs::focuses(&mut rig, 1, 1).all();
    let focus = inputs::committed_read(of_app(read));
    let steps = [focus, inputs::walk(above, ReaderCrossingWalkEnd::Exhausted)];
    let heard = inputs::answered(steps.map(StepOutcome::Done));
    assert_eq!(rig.answer(Peer::Listener, heard), [READ]);
    rig
}

/// An element is asked for its selected child alone, since UI Automation names no focused
/// one, with that one's parent, and then for its children up to the first that is either.
#[test]
fn an_element_is_asked_for_its_selected_child_alone() {
    let mut rig = heard("role = \"unknown\"\nactive-child.role = \"button\"");
    let did = inputs::finds(&mut rig, 1, 1).all();
    assert_eq!(did, ["ask 40 PathFrom PathFrom"]);
    let [child, parent] = &rig.steps_asked[..] else {
        panic!("{:?}", rig.steps_asked);
    };
    assert!(child.contains("[Names(Selected)]"), "{child}");
    let of_child = parent.contains("StepPlace(0)") && parent.contains("[Move(Parent)]");
    assert!(of_child, "{parent}");
    let none = || StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Missed { at: 0 }));
    let did = rig.answer(APP, inputs::answered([none(), none()])).all();
    assert_eq!(did, ["ask 40 Subtree"]);
}

/// The headers of a silent cell are not asked for, of which nothing is said, but those
/// of the cell entered above it are.
#[test]
fn a_silent_cells_headers_are_not_read() {
    let place = PropertyValue::Cell(CellPosition { row: 2, column: 3 });
    let cell = |number| {
        let cell = [inputs::has(PropertyId::Cell, place.clone())];
        identified(number, 1, inputs::control_of(number, cell))
    };
    for (on, above, asks) in [
        ("role = \"unknown\"", vec![], None),
        ("role = \"button\"", vec![], Some("ask 40 Read")),
        (
            "role = \"unknown\"",
            vec![cell(2)],
            Some("ask 40 Ancestors"),
        ),
        (
            "role = \"button\"",
            vec![cell(2)],
            Some("ask 40 Read Ancestors"),
        ),
    ] {
        let mut rig = heard_as(on, cell(1), above);
        let did = inputs::finds(&mut rig, 1, 1).all();
        let asked = did.iter().skip_while(|line| *line != "stop all speech");
        let asked: Vec<_> = asked.filter(|line| line.starts_with("ask ")).collect();
        assert_eq!(asked, Vec::from_iter(asks), "{on}");
        rig.decided();
    }
}

/// Nothing was said of a silent focus, so the first change of its name says the name,
/// though it is the one it had: a focus that was said says nothing of that.
#[test]
fn a_change_after_a_silent_focus_is_new() {
    for (on, said) in [
        ("role = \"unknown\"", &["say c1"][..]),
        ("role = \"button\"", &[]),
    ] {
        let mut rig = heard(on);
        inputs::finds(&mut rig, 1, 1).all();
        let watch = rig.last(APP);
        let name = PropertyValue::Text("c1".to_owned());
        let read = answers::<NameRead>([inputs::has(PropertyId::Name, name)]);
        assert_eq!(changed(&mut rig, watch, PropertyId::Name, read), said);
        assert_eq!(rig.decided().len(), said.len());
    }
}

/// A silent focus whose program stopped answering is not said once a key finds it: with
/// nothing said of it, nothing is read to compare.
#[test]
fn a_silent_focus_found_late_stays_silent() {
    for (on, reads) in [
        ("role = \"unknown\"", &[][..]),
        ("role = \"button\"", &[READ]),
    ] {
        let mut rig = heard(on);
        rig.answer(APP, Outcome::NotResponding).all();
        rig.decided();
        let gesture = GestureId::parse("kb:space").expect("a gesture");
        let resolved = crate::commands::resolve(&rig.reducer.core(), &gesture);
        let press = Key::at(rig.now).number(1).goes(Goes::NOW).press();
        assert_eq!(rig.step(Input::Pressed(press, resolved)), [READ]);
        assert_eq!(inputs::finds(&mut rig, 1, 1), ["ask 40 Follow"]);
        assert_eq!(rig.pass(PUMP_MAX_DELAY), reads, "{on}");
    }
}
