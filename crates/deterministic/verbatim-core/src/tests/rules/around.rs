//! The rules on a focus that ask of the controls around its object: those above it and
//! its children.

use super::super::inputs::NodeRead;
use super::super::{APP, inputs, msaa};
use super::object::{REFUSED, TAKEN, TRUSTED, tried};
use super::*;
use verbatim_model::WindowHandle;
use verbatim_protocol::peer::batch::{MAX_STEPS, StepOutcome};
use verbatim_protocol::peer::walk_answers::{
    PauseWhy, ReaderCrossingWalkEnd, ReaderPathAnswer, ReaderTreeAnswer, ReaderTreeEnd, StopWhy,
    SubtreeAnswer, TreeNode,
};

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
pub(super) fn children(nodes: Vec<NodeRead>, end: ReaderTreeEnd) -> StepOutcome {
    StepOutcome::Done(Done::Subtree(tree(nodes, end)))
}

/// The answer of such a walk that went on.
fn further(nodes: Vec<NodeRead>, end: ReaderTreeEnd) -> StepOutcome {
    StepOutcome::Done(Done::Resume(tree(nodes, end)))
}

fn tree(nodes: Vec<NodeRead>, end: ReaderTreeEnd) -> SubtreeAnswer {
    let nodes = nodes.into_iter();
    let nodes = nodes.map(|node| TreeNode { node, parent: None });
    SubtreeAnswer::Tree(ReaderTreeAnswer {
        nodes: nodes.collect(),
        probes: Vec::new(),
        end,
    })
}

pub(super) fn paused(why: PauseWhy) -> ReaderTreeEnd {
    ReaderTreeEnd::Paused {
        why,
        walk: fixtures::sent(90, 9),
    }
}

/// The answer of a path to `node`, or to none.
pub(in crate::tests) fn path(node: Option<NodeRead>) -> StepOutcome {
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
        (false, in_results(), top, &TRUSTED),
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
        let is_taken = lines.is_empty() || lines == TRUSTED;
        let taken = if is_taken { &TAKEN[..] } else { &[] };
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
    // The parent is asked of the child that the step before it found, so the control
    // names each child once.
    for (step, (start, steps)) in rig.steps_asked.iter().zip([
        ("", "Names(Focused)"),
        ("StepPlace(0)", "Move(Parent)"),
        ("", "Names(Selected)"),
        ("StepPlace(2)", "Move(Parent)"),
    ]) {
        asks_of(step, &[start, &path_of(steps)]);
    }
    let names: Vec<_> = (0..4).map(|_| path(None)).collect();
    let did = rig.answer(APP, inputs::answered(names));
    assert_eq!(did, ["ask 40 Subtree"]);
    asks_of(
        &rig.steps_asked[0],
        &["ActiveChild", "budget: Budget(1000)"],
    );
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

/// An object's active child is asked for by four steps, its focused and its selected
/// child each with its parent, so a request holds those of four controls.
#[test]
fn a_named_childs_two_steps_are_kept_in_one_request() {
    let row = |child: i32| near(child.unsigned_abs().into(), child, &[]);
    let none = |steps| (0..steps).map(|_| path(None)).collect();
    let (whole, rest) = (["PathFrom"; MAX_STEPS].join(" "), ["PathFrom"; 4].join(" "));
    for (rows, rest) in [(4, None), (5, Some((&*rest, none(4))))] {
        let of_each = ["Subtree"; 5][..rows].join(" ");
        let empty = (0..rows).map(|_| children(Vec::new(), ReaderTreeEnd::Done));
        let first = (100..).take(rows).map(row).collect();
        let mut asked = vec![
            ("Subtree", vec![children(first, ReaderTreeEnd::Done)]),
            (&*whole, none(MAX_STEPS)),
        ];
        asked.extend(rest);
        // With neither, its children are looked through for the first that is either.
        asked.push((&*of_each, empty.collect()));
        let on = "child.states = \"focusable\"\nchild.active-child.states = \"busy\"";
        assert!(!refuses(on, asked));
    }
}

/// What is asked of more controls than one request has steps for is asked in several.
#[test]
fn many_controls_are_asked_in_several_requests() {
    let row = |child: i32| near(child.unsigned_abs().into(), child, &[]);
    let more = i32::try_from(MAX_STEPS).expect("a small number") + 1;
    let rows = (100..100 + more).map(row).collect();
    let empty = || children(Vec::new(), ReaderTreeEnd::Done);
    let first = ["Subtree"; MAX_STEPS].join(" ");
    let asked = vec![
        ("Subtree", vec![children(rows, ReaderTreeEnd::Done)]),
        (&*first, (0..MAX_STEPS).map(|_| empty()).collect()),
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
