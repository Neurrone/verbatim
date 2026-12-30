//! The refusals of a change that wait for its turn.

use super::super::APP;
use super::super::inputs::{self, answers, first, identified};
use super::*;
use crate::features::{NameRead, StatesRead};
use verbatim_protocol::peer::batch::StepOutcome;
use verbatim_protocol::peer::walk::{RawPath, Relation, StepMove};
use verbatim_protocol::peer::walk_answers::ReaderPathAnswer;
use verbatim_protocol::peer::{AppFailure, Cached, Failure, ReaderOutpostTell, RequestNumber};

/// What a change's own read asks, and what one step to another control does.
const READ: &str = "ask 40 Read";
const STEP: &str = "ask 40 PathFrom";
const REFUSED: [&str; 2] = ["by test refused Word(Refuse)", "refused RuleByObject"];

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
        let matched = format!("backend = \"uia\"\n[event-rules.match]\n{on}");
        begin_module(&mut rig, refusal("\"any\"", &matched, origin));
    }
    rig.decided();
    (rig, watch)
}

/// What Core does once a change of `property` was told and read as `read`.
fn changed(
    rig: &mut Rig,
    watch: RequestNumber,
    property: PropertyId,
    read: PropertyReads,
) -> Vec<String> {
    let mut tell = fixtures::uia(fixtures::changed(property), 7);
    let class = PropertyValue::Text("Key".to_owned());
    let brought = PropertyReads(vec![inputs::has(PropertyId::ClassName, class)]);
    tell.cached = Cached::new(brought).expect("a class name");
    let tell = ReaderOutpostTell::Uia(tell);
    rig.followed(APP, watch, tell).nothing();
    assert_eq!(rig.pass(PUMP_MAX_DELAY), [READ]);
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
