//! The navigator object's record and commands (`docs/design/objects.md`):
//! each command's questions, the navigator after it, and its fixed messages.
//! Object speech is empty until the announcement port, so no test here
//! asserts it.

use verbatim_model::peer::batch::{
    Done, NodeRead, Results, Sealed, StepOutcome, StepRefusal, Subject,
};
use verbatim_model::peer::step::{self, Found};
use verbatim_model::peer::{Outcome, PropertySet, fixtures};
use verbatim_model::property::{PropertyAnswer, PropertyId, PropertyValue, PropertyValues};
use verbatim_model::request::FollowGroup;
use verbatim_model::{ActionName, KeySeq, Role};

use super::{APP, Did, Rig, caret_read, ids};
use crate::commands::{Pressed, Resolved, SayAllAtPress};
use crate::features::navigator::{self, Classified, Placed, Script};
use crate::features::{CommandName, ControlRead};
use crate::machinery::settings::{FollowFocus, SimpleReviewMode};
use crate::probe::{self, Nothing};

use crate::{
    ClickAt, Clicked, Core, Cx, Decision, Input, KeySpeech, NotKept, Press, Review, ShellWork,
    WorkDone,
};

/// A rig with the application's focus committed on its node 9, which the
/// navigator follows.
fn rig() -> Rig {
    let mut rig = Rig::new();
    rig.listening();
    rig.up(APP);
    rig.goes_to(&[1]);
    rig.focus_app();
    rig
}

/// Presses the navigator's command `script`.
#[track_caller]
fn press(rig: &mut Rig, script: Script) -> Did {
    let name = CommandName::Navigator(script);
    let stamp = |command| Pressed::stamped(command, SayAllAtPress::NotRunning);
    let command = navigator::COMMANDS
        .iter()
        .find(|command| stamp(command).command() == name)
        .expect("a command of the script");
    let job = navigator::Job::of(script, stamp(command));
    let key = Press::new(KeySeq::new(1), None, rig.now, KeySpeech::Untouched, false);
    rig.step(Input::Pressed(key, Resolved::Runs(job.into())))
}

/// The navigator's variant, and which of the application's nodes it holds.
fn navigator(rig: &mut Rig) -> (&'static str, Option<u64>) {
    let nodes: Vec<_> = (1..=20).map(|number| (number, ids(&[number])[0])).collect();
    rig.read(move |core| {
        let (state, node) = core.navigation.test_state();
        let number = node.map(|node| {
            let found = nodes.iter().find(|(_, id)| *id == node.id());
            found.expect("one of the rig's nodes").0
        });
        (state, number)
    })
}

/// Sets `S`.
fn set<S: crate::machinery::settings::Setting<Value = bool>>(rig: &mut Rig, on: bool) {
    rig.does(move |cx| cx.set_setting::<S>(on, &Pressed::fixture()))
        .nothing();
}

/// The values of the set `S`, `role` and `name` read, the rest absent.
fn values<S: PropertySet>(role: Option<Role>, name: Option<&str>) -> PropertyValues {
    let answer = |id| {
        let value = if id == PropertyId::Role {
            role.map(PropertyValue::Role)
        } else if id == PropertyId::Name {
            name.map(|name| PropertyValue::Text(name.to_owned()))
        } else {
            None
        };
        PropertyAnswer { id, value }
    };
    PropertyValues(S::PROPERTIES.iter().copied().map(answer).collect())
}

/// Node `number` read with the set `S`.
fn node<S: PropertySet>(number: u64, role: Option<Role>, name: Option<&str>) -> NodeRead {
    fixtures::node_read(number, 1, values::<S>(role, name))
}

/// A batch's answer.
fn answers(steps: Vec<StepOutcome>) -> Outcome<Results> {
    Outcome::Result(Results { steps })
}

/// A relation's answer: the node, or none.
fn related(found: Option<NodeRead>) -> StepOutcome {
    StepOutcome::Done(Done::Related(found.into_iter().collect()))
}

/// A full-tree move's answer of a button, node `number`.
fn button(number: u64) -> StepOutcome {
    related(Some(node::<ControlRead>(
        number,
        Some(Role::Button),
        Some("OK"),
    )))
}

/// A simple walk's answer of node `number`.
fn classified(number: u64, role: Role, name: Option<&str>) -> Outcome<Results> {
    answers(vec![related(Some(node::<Classified>(
        number,
        Some(role),
        name,
    )))])
}

/// Moves the navigator from the focus to the next object, node 10.
#[track_caller]
fn to_next(rig: &mut Rig) {
    assert_eq!(press(rig, Script::Next), ["ask 40 Related"]);
    rig.answer(APP, answers(vec![button(10)])).nothing();
    assert_eq!(navigator(rig), ("object", Some(10)));
}

/// Commits the focus on node 9 again, through the fixture writer, which
/// withdraws the old commit's watch.
fn refocus(rig: &mut Rig) {
    let asked = rig.probe(|mut cx| async move {
        let read = step::Read::<Nothing>::of(Subject::Focus(Sealed::fixture()));
        let found = cx.ask(&fixtures::window(1), read.with_node()).await?;
        let Found { node, window, .. } = found;
        cx.watch(&node, FollowGroup::Base, probe::watched)
            .keep(move |core, watch| core.commit_focus_fixture(Some((node, watch)), window));
        Ok(())
    });
    assert_eq!(asked, ["ask 40 Read"]);
    let follows = ["ask 40 Follow", "cancel 40 Withdrawn"];
    assert_eq!(rig.answer(APP, super::node_found(9)), follows);
}

#[test]
fn a_full_tree_move_from_the_focus_reaches_another_object() {
    let mut rig = rig();
    assert_eq!(navigator(&mut rig), ("focus", None));
    // Nothing one step from the focus is the focus: no comparison
    // (`docs/design/objects.md`, "The full tree").
    assert_eq!(press(&mut rig, Script::Next), ["ask 40 Related"]);
    rig.answer(APP, answers(vec![button(10)])).nothing();
    assert_eq!(navigator(&mut rig), ("object", Some(10)));
}

#[test]
fn a_move_onto_the_focus_leaves_the_navigator_on_the_focus() {
    let mut rig = rig();
    to_next(&mut rig);
    // From another object of the focus's reader, the object reached is
    // compared with the focus (`eventHandler.py` 196 to 211).
    assert_eq!(
        press(&mut rig, Script::Previous),
        ["ask 40 Related IsOneOf"]
    );
    let same = StepOutcome::Done(Done::IsOneOf(Some(0)));
    rig.answer(APP, answers(vec![button(9), same])).nothing();
    assert_eq!(navigator(&mut rig), ("focus", None));
    to_next(&mut rig);
    assert_eq!(press(&mut rig, Script::Next), ["ask 40 Related IsOneOf"]);
    let other = StepOutcome::Done(Done::IsOneOf(None));
    rig.answer(APP, answers(vec![button(11), other])).nothing();
    assert_eq!(navigator(&mut rig), ("object", Some(11)));
}

#[test]
fn each_move_says_its_edge_when_there_is_none() {
    let edges = [
        (Script::Parent, "NoContainingObject"),
        (Script::Next, "NoNextObject"),
        (Script::Previous, "NoPreviousObject"),
        (Script::FirstChild, "NoObjectsInside"),
    ];
    for (script, edge) in edges {
        let mut rig = rig();
        assert_eq!(press(&mut rig, script), ["ask 40 Related"], "{script:?}");
        let said = format!("say {edge}");
        assert_eq!(
            rig.answer(APP, answers(vec![related(None)])),
            [said.as_str()]
        );
        assert_eq!(navigator(&mut rig), ("focus", None), "{script:?}");
    }
    // A relation call that failed is an edge too (`UIA/__init__.py` 2162 to
    // 2164).
    let mut rig = rig();
    assert_eq!(press(&mut rig, Script::Next), ["ask 40 Related"]);
    let failed = rig.answer(APP, answers(vec![StepOutcome::Failed]));
    assert_eq!(failed, ["say NoNextObject"]);
}

#[test]
fn a_simple_move_walks_into_a_layout_sibling() {
    let mut rig = rig();
    set::<SimpleReviewMode>(&mut rig, true);
    assert_eq!(press(&mut rig, Script::Next), ["ask 40 Related"]);
    // 10 is a pane, layout: its first child is asked (1009 to 1012).
    let pane = classified(10, Role::Pane, None);
    assert_eq!(rig.answer(APP, pane), ["ask 40 Related"]);
    let ok = classified(11, Role::Button, Some("OK"));
    assert_eq!(rig.answer(APP, ok), ["ask 40 Read"]);
    let read = StepOutcome::Done(Done::Read(node::<ControlRead>(11, None, None)));
    rig.answer(APP, answers(vec![read])).nothing();
    assert_eq!(navigator(&mut rig), ("object", Some(11)));
}

#[test]
fn the_simple_tree_has_no_parent_above_layout_ones() {
    let mut rig = rig();
    set::<SimpleReviewMode>(&mut rig, true);
    assert_eq!(press(&mut rig, Script::Parent), ["ask 40 Related"]);
    let pane = classified(10, Role::Pane, None);
    assert_eq!(rig.answer(APP, pane), ["ask 40 Related"]);
    let top = answers(vec![related(None)]);
    assert_eq!(rig.answer(APP, top), ["say NoContainingObject"]);
    assert_eq!(navigator(&mut rig), ("focus", None));
}

#[test]
fn next_in_flow_walks_the_simple_tree_with_simple_review_off() {
    let mut rig = rig();
    // The simple first child: none.
    assert_eq!(press(&mut rig, Script::NextInFlow), ["ask 40 Related"]);
    let none = || answers(vec![related(None)]);
    // The simple next: none, then the parent, content: none.
    assert_eq!(rig.answer(APP, none()), ["ask 40 Related"]);
    assert_eq!(rig.answer(APP, none()), ["ask 40 Related"]);
    let window = || classified(2, Role::Window, Some("App"));
    // The simple parent, then its simple next (4622 to 4627).
    assert_eq!(rig.answer(APP, window()), ["ask 40 Related"]);
    assert_eq!(rig.answer(APP, window()), ["ask 40 Related"]);
    assert_eq!(rig.answer(APP, none()), ["ask 40 Related"]);
    assert_eq!(rig.answer(APP, none()), ["ask 40 Related"]);
    assert_eq!(rig.answer(APP, none()), ["say NoNextObject"]);
}

#[test]
fn with_follow_focus_off_from_the_start_there_is_no_navigator_until_to_focus() {
    let mut rig = Rig::new();
    rig.listening();
    rig.up(APP);
    rig.goes_to(&[1]);
    set::<FollowFocus>(&mut rig, false);
    rig.focus_app();
    assert_eq!(navigator(&mut rig), ("unheld", None));
    assert_eq!(press(&mut rig, Script::Next), ["say NoNavigatorObject"]);
    assert_eq!(press(&mut rig, Script::Current), ["say NoNavigatorObject"]);
    assert_eq!(press(&mut rig, Script::MoveFocus), ["say NoFocus"]);
    // To focus reads the caret, where the review position goes (1669 to
    // 1683).
    assert_eq!(press(&mut rig, Script::ToFocus), ["ask 40 Caret Read"]);
    let Outcome::Result(Results { mut steps }) = caret_read() else {
        unreachable!("a result")
    };
    steps.push(StepOutcome::Done(Done::Read(node::<ControlRead>(
        9, None, None,
    ))));
    let said = rig.answer(APP, answers(steps));
    assert_eq!(said, ["say MoveToFocus"]);
    assert_eq!(navigator(&mut rig), ("focus text", None));
}

#[test]
fn with_follow_focus_off_a_commit_leaves_the_navigator_on_the_old_focus() {
    let mut rig = rig();
    set::<FollowFocus>(&mut rig, false);
    // A second commit, of node 9 again through the fixture: the navigator
    // stays on the old focus's object, which stays held (`api.py` 189).
    refocus(&mut rig);
    assert_eq!(navigator(&mut rig), ("object", Some(9)));
    assert!(rig.kept(APP).contains(&ids(&[9])[0]));
    set::<FollowFocus>(&mut rig, true);
    refocus(&mut rig);
    assert_eq!(navigator(&mut rig), ("focus", None));
}

#[test]
fn a_caret_move_writes_the_review_position_only_while_the_navigator_is_the_focus() {
    let mut rig = rig();
    to_next(&mut rig);
    let focus = rig.read(|core| core.focus().node()).expect("a focus");
    let asked = rig.probe(move |mut cx: Cx| async move {
        let mut question = focus.plan();
        let caret = question.about(|subject| verbatim_model::peer::step::Caret {
            subject,
            adopt: None,
            char_offset: false,
        });
        let mut got = cx.ask_focus(question).await?;
        let at = crate::TextPos::new(got.get(caret)?.caret, 0);
        let range = Box::new(crate::HeldRange::collapsed(at));
        cx.review_to(&focus, Review::Text { range });
        Ok(())
    });
    assert_eq!(asked, ["ask 40 Caret"]);
    rig.answer(APP, caret_read()).nothing();
    assert_eq!(navigator(&mut rig), ("object", Some(10)));
    let dropped = rig.decisions.iter();
    let dropped: Vec<_> = dropped
        .filter(|it| matches!(it, Decision::NotFocused(NotKept::Review)))
        .collect();
    assert_eq!(dropped.len(), 1);
}

#[test]
fn the_end_of_the_navigators_reader_leaves_no_navigator() {
    let mut rig = rig();
    to_next(&mut rig);
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(APP))),
        ["close gone"]
    );
    let serves = ["open 40", "launch Outpost"];
    assert_eq!(rig.pass(std::time::Duration::ZERO), serves);
    assert_eq!(navigator(&mut rig), ("unheld", None));
    assert_eq!(press(&mut rig, Script::Next), ["say NoNavigatorObject"]);
    assert_eq!(press(&mut rig, Script::MoveFocus), ["say NoFocus"]);
}

#[test]
fn the_toggles_say_their_new_state() {
    let mut rig = rig();
    let simple = Script::ToggleSimpleReview;
    assert_eq!(press(&mut rig, simple), ["say SimpleReviewModeOn"]);
    assert!(rig.read(|core: &mut Core| core.setting::<SimpleReviewMode>()));
    assert_eq!(press(&mut rig, simple), ["say SimpleReviewModeOff"]);
    let follow = Script::ToggleFollowFocus;
    assert_eq!(press(&mut rig, follow), ["say FocusMovesNavigatorOff"]);
    assert_eq!(press(&mut rig, follow), ["say FocusMovesNavigatorOn"]);
}

#[test]
fn current_object_pressed_again_spells_then_copies_the_name_and_value() {
    let mut rig = rig();
    let read = |name| {
        let found = node::<ControlRead>(9, Some(Role::Button), Some(name));
        answers(vec![StepOutcome::Done(Done::Read(found))])
    };
    assert_eq!(press(&mut rig, Script::Current), ["ask 40 Read"]);
    rig.answer(APP, read("OK")).nothing();
    assert_eq!(press(&mut rig, Script::Current), ["ask 40 Read"]);
    assert_eq!(rig.answer(APP, read("OK")), ["say OK"]);
    assert_eq!(press(&mut rig, Script::Current), ["ask 40 Read"]);
    let written = ShellWork::WriteClipboard("OK".to_owned());
    assert_eq!(rig.answer(APP, read("OK")), [format!("work {written:?}")]);
    let number = rig.work.expect("work began");
    let back = rig.step(Input::Worked(number, Some(WorkDone::Written(()))));
    assert_eq!(back, [format!("work {:?}", ShellWork::ReadClipboard)]);
    let number = rig.work.expect("work began");
    let read_back = Some(WorkDone::Read(Some("OK".to_owned())));
    let copied = rig.step(Input::Worked(number, read_back));
    assert_eq!(copied, ["say CopiedToClipboard(\"OK\")"]);
}

#[test]
fn move_focus_takes_the_focus_then_moves_the_caret_to_the_review_position() {
    let mut rig = rig();
    to_next(&mut rig);
    let first = press(&mut rig, Script::MoveFocus);
    assert_eq!(first, ["say MoveFocus", "ask 40 TakeFocus"]);
    rig.answer(APP, answers(vec![StepOutcome::Done(Done::TakeFocus(()))]))
        .nothing();
    assert_eq!(
        press(&mut rig, Script::MoveFocus),
        ["ask 40 Caret Select Caret ReadText"]
    );
    let refused = || StepOutcome::Refused(StepRefusal::NoText);
    let steps = vec![refused(), refused(), refused(), refused()];
    assert_eq!(rig.answer(APP, answers(steps)), ["say NoCaret"]);
}

/// Presses activate on the focus, a button with no text, read as
/// `placed`, and answers its click `clicked`: what that did.
#[track_caller]
fn activates(rig: &mut Rig, placed: NodeRead, clicked: Clicked) -> Did {
    assert_eq!(
        press(rig, Script::Activate),
        ["ask 40 Read Read Caret Locate"]
    );
    let refused = || StepOutcome::Refused(StepRefusal::NoText);
    let reads = |found| StepOutcome::Done(Done::Read(found));
    let point = placed_point(&placed);
    let read = node::<ControlRead>(9, Some(Role::Button), None);
    let steps = vec![reads(read), reads(placed), refused(), refused()];
    let click = ShellWork::Click(ClickAt::new(fixtures::window(1).handle, point));
    assert_eq!(rig.answer(APP, answers(steps)), [format!("work {click:?}")]);
    let number = rig.work.expect("work began");
    rig.step(Input::Worked(number, Some(WorkDone::Click(clicked))))
}

/// The top left of `placed`'s rectangle, if it has one.
fn placed_point(placed: &NodeRead) -> Option<crate::ScreenPoint> {
    let rect = placed
        .values
        .0
        .iter()
        .find_map(|answer| match &answer.value {
            Some(PropertyValue::Rect(rect)) => Some(*rect),
            _ => None,
        });
    rect.map(|rect| crate::ScreenPoint::new(rect.left, rect.top))
}

/// An object whose rectangle is unread.
fn unplaced() -> NodeRead {
    node::<Placed>(9, None, None)
}

#[test]
fn activate_outside_the_foreground_does_the_default_action_or_its_parents() {
    let mut rig = rig();
    let outside = activates(&mut rig, unplaced(), Clicked::NotInForeground);
    assert_eq!(outside, ["ask 40 Activate"]);
    // No action: its parent's (1880 to 1901).
    let unsupported = || StepOutcome::Refused(StepRefusal::Unsupported);
    assert_eq!(
        rig.answer(APP, answers(vec![unsupported()])),
        ["ask 40 Related"]
    );
    let parent = related(Some(node::<()>(2, None, None)));
    assert_eq!(rig.answer(APP, answers(vec![parent])), ["ask 40 Activate"]);
    let named = Done::Activate(Some(ActionName::Named("Press".to_owned())));
    let said = rig.answer(APP, answers(vec![StepOutcome::Done(named)]));
    assert_eq!(said, ["say Press"]);
    // The name not read: "Activate" (1889 to 1892).
    let outside = activates(&mut rig, unplaced(), Clicked::NotInForeground);
    assert_eq!(outside, ["ask 40 Activate"]);
    let unnamed = rig.answer(APP, answers(vec![StepOutcome::Done(Done::Activate(None))]));
    assert_eq!(unnamed, ["say Activate"]);
    // None at the top: "No action" (1903).
    let outside = activates(&mut rig, unplaced(), Clicked::NotInForeground);
    assert_eq!(outside, ["ask 40 Activate"]);
    assert_eq!(
        rig.answer(APP, answers(vec![unsupported()])),
        ["ask 40 Related"]
    );
    let top = rig.answer(APP, answers(vec![related(None)]));
    assert_eq!(top, ["say NoAction"]);
}

#[test]
fn activate_in_the_foreground_clicks_the_objects_top_left() {
    let mut rig = rig();
    let rect = verbatim_model::Rect {
        left: 30,
        top: 40,
        width: 10,
        height: 10,
    };
    let mut placed = unplaced();
    placed.values.0[0].value = Some(PropertyValue::Rect(rect));
    assert_eq!(
        activates(&mut rig, placed, Clicked::Clicked),
        ["say Activate"]
    );
    // In the foreground with no point: nothing (1878 to 1879).
    activates(&mut rig, unplaced(), Clicked::NoPoint).nothing();
}
