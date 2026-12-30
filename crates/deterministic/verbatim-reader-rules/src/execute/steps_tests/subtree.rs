//! What a walk down answers: its nodes in order, each end it has, and its
//! pauses, the same in one part as in several.

use crate::values::uia;
use verbatim_model::WindowHandle;
use verbatim_model::objects::{HeldIds, MsaaIds, objid};
use verbatim_model::property::{PropertyId, PropertyValue, props};
use verbatim_protocol::peer::batch::{
    BatchStep, Done, Op, ReadSet, Redirect, StepOutcome, Subject,
};
use verbatim_protocol::peer::fixtures::element_key;
use verbatim_protocol::peer::walk::{
    Budget, Depth, DepthAndPause, NodeReads, Pause, Resume, Subtree, UiaWalker, WalkOrder,
};
use verbatim_protocol::peer::walk_answers::{ReaderNodeAnswer, ReaderTreeEnd, SubtreeAnswer};
use verbatim_protocol::peer::{
    AppFailure, CoreRef, Matcher, MsaaNodeRef, NodeRef, PropertyReads, UiaNode,
};
use verbatim_windows_calls::api::uia::{TreeStep, UiaPropertyId};
use verbatim_windows_calls::object::ObjectId;

use super::super::calls_tests::{NOTEPAD, Reader, facts, notepad, place};
use super::{FORM, WHOLE, always, holds_of_none, msaa_ids, place_in};
use crate::platform::{Ancestor, CallError, Condition, Field, GoneBy, Value};
use crate::scripted::{Script, el};
use crate::values::cache_for;
use crate::values::uia::NATIVE_WINDOW;
use crate::worker::Outcome;

/// The pane every element of these walks is below.
const PANE: WindowHandle = WindowHandle::of::<34>();
/// `UIA_NamePropertyId`.
const NAME: UiaPropertyId = uia::NAME;
/// `UIA_AutomationIdPropertyId`.
const AUTOMATION_ID: UiaPropertyId = uia::AUTOMATION_ID;

/// The two trees of elements a walk goes down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tree {
    /// NVDA's children, the control view's.
    Children,
    /// The raw walker's.
    Walker,
}

impl Tree {
    const BOTH: [Self; 2] = [Self::Children, Self::Walker];

    const fn view(self) -> Condition {
        match self {
            Self::Children => Condition::Control,
            Self::Walker => Condition::Raw,
        }
    }
}

/// A walk down the pane's tree that reads each node's name.
#[derive(Clone, Debug)]
struct Down {
    tree: Tree,
    enter: Option<Matcher>,
    levels: DepthAndPause,
    budget: Budget,
}

impl Down {
    /// Every node of `tree`, in one part.
    fn whole(tree: Tree) -> Self {
        Self {
            tree,
            enter: None,
            levels: DepthAndPause::default(),
            budget: Budget::MAX,
        }
    }

    fn step(&self) -> Op {
        Op::Subtree(BatchStep::boxed(match self.tree {
            Tree::Children => Subtree::Raw {
                start: Subject::<CoreRef<UiaNode>>::window(PANE).into(),
                enter: self.enter.clone(),
                levels: self.levels.clone(),
                order: WalkOrder::Depth,
                reads: always(&[PropertyId::Name]),
                budget: self.budget,
            },
            Tree::Walker => Subtree::Uia {
                start: Subject::<CoreRef<UiaNode>>::window(PANE),
                walker: UiaWalker::Raw,
                enter: self.enter.clone(),
                levels: self.levels.clone(),
                order: WalkOrder::Depth,
                reads: NodeReads::always(ReadSet::of_an_element(&[PropertyId::Name])),
                budget: self.budget,
            },
        }))
    }

    /// The cache its hops ask for, with what its matchers read.
    fn cache(&self) -> Vec<UiaPropertyId> {
        let pause = self.levels.pause().map(|pause| &pause.at);
        let mut read = ReadSet::of(&[PropertyId::Name]);
        for matcher in self.enter.iter().chain(pause) {
            read = read.with(&matcher.reads());
        }
        cache_for(&read.of_uia())
    }
}

/// Scripts the pane: its element, its place and its runtime id.
fn pane(script: &mut Script) {
    script.window(PANE, facts("Fruit", NOTEPAD));
    script.window_element(PANE, &[NATIVE_WINDOW], Ok::<_, CallError>(el("pane")));
    place(script, (PANE, "Fruit", NOTEPAD), true);
    identify(script, "pane", 34);
}

/// Scripts `name`'s runtime id, whose last part is `id`.
fn identify(script: &mut Script, name: &'static str, id: i32) {
    let key = Ok::<_, CallError>(element_key(&[42, id]));
    script.runtime_id(el(name), key);
}

/// The last part of the runtime id [`children`] gives `name`.
fn own_id(name: &'static str) -> i32 {
    1000 + i32::try_from(el(name).n.get()).expect("a small id")
}

/// Scripts `parent`'s children, `children`, each an element of the pane's window that
/// caches its own name once the walk reaches it.
fn children(script: &mut Script, walk: &Down, parent: &'static str, children: &[&'static str]) {
    lists(script, walk, parent, Ok(children));
    for child in children {
        fills(script, walk, child, own_id(child));
    }
}

/// Scripts the one call that lists `parent`'s children.
fn lists(
    script: &mut Script,
    walk: &Down,
    parent: &'static str,
    children: Result<&[&'static str], CallError>,
) {
    let children = children.map(|all| all.iter().copied().map(el).collect());
    script.children(el(parent), &walk.tree.view(), children);
}

/// Scripts the fill of the listed `child`, whose runtime id ends in `id`.
fn fills(script: &mut Script, walk: &Down, child: &'static str, id: i32) {
    script.refresh(el(child), &walk.cache(), Ok(el(child)));
    holds(script, child, id);
}

/// Scripts what the cache of `child` holds, and its runtime id, which ends in `id`.
fn holds(script: &mut Script, child: &'static str, id: i32) {
    script.caches(child, NATIVE_WINDOW, &Value::I4(34));
    script.caches(child, NAME, &Value::Text(child.to_owned()));
    identify(script, child, id);
}

/// Scripts the raw walker's step past `last` of `parent`'s children, or to its first,
/// for children that no one call listed.
fn to(
    script: &mut Script,
    walk: &Down,
    parent: &'static str,
    last: Option<&'static str>,
    answer: Result<Option<ObjectId>, CallError>,
) {
    let (from, step) = match last {
        Some(last) => (last, TreeStep::Next),
        None => (parent, TreeStep::FirstChild),
    };
    script.walk(el(from), step, &Condition::Raw, &walk.cache(), answer);
}

/// One part of a walk down, as a test compares it.
#[derive(Debug, PartialEq, Eq)]
struct Part {
    /// Each node's name, with its parent's place.
    nodes: Vec<(String, Option<u32>)>,
    /// How it ended: `Done`, the reason of its pause, or of its stop.
    end: String,
    /// The walk on from it, when it paused.
    resume: Option<serde_json::Value>,
}

/// The name a walk read of a node.
fn name(values: &PropertyReads) -> String {
    match values.0.as_slice() {
        [read] if read.id == PropertyId::Name => match &read.value {
            Ok(Some(PropertyValue::Text(name))) => name.clone(),
            other => format!("{other:?}"),
        },
        other => panic!("more than its name: {other:?}"),
    }
}

/// How a part ended, and the resume of its walk, named `kind`.
fn ended<K>(end: &ReaderTreeEnd<K>, kind: &str) -> (String, Option<serde_json::Value>) {
    match end {
        ReaderTreeEnd::Done => ("Done".to_owned(), None),
        ReaderTreeEnd::Stopped(why) => (format!("{why:?}"), None),
        ReaderTreeEnd::Paused { why, walk } => {
            let paused = serde_json::to_value(walk).expect("JSON");
            let resume = serde_json::json!({ kind: { "paused": paused, "budget": 4096 } });
            (format!("{why:?}"), Some(resume))
        }
    }
}

/// The one part a batch answered.
#[track_caller]
fn part(outcomes: &[StepOutcome]) -> Part {
    let [StepOutcome::Done(Done::Subtree(answer) | Done::Resume(answer))] = outcomes else {
        panic!("{outcomes:?}");
    };
    let (nodes, (end, resume)) = match answer {
        SubtreeAnswer::Tree(answer) => {
            let each = answer.nodes.iter();
            let nodes = each.map(|at| (name(&at.node.values), at.parent)).collect();
            (nodes, ended(&answer.end, "Tree"))
        }
        SubtreeAnswer::Uia(answer) => {
            let each = answer.nodes.iter();
            let nodes = each.map(|at| (name(&at.node.values), at.parent)).collect();
            (nodes, ended(&answer.end, "UiaTree"))
        }
    };
    Part { nodes, end, resume }
}

/// The step that goes on by `resume`, `budget` nodes at most.
fn goes_on(resume: &serde_json::Value, budget: Budget) -> Op {
    let mut resume = resume.clone();
    for kind in ["Tree", "UiaTree"] {
        if let Some(walk) = resume.get_mut(kind) {
            walk["budget"] = serde_json::to_value(budget).expect("JSON");
        }
    }
    let resume: Resume = serde_json::from_value(resume).expect("a resume");
    Op::Resume(BatchStep::boxed(resume))
}

/// `nodes` as a part answers them.
fn rows(nodes: &[(&str, Option<u32>)]) -> Vec<(String, Option<u32>)> {
    let rows = nodes.iter();
    rows.map(|(name, parent)| ((*name).to_owned(), *parent))
        .collect()
}

/// The nodes and the end of a part.
fn read_and_end(part: Part) -> (Vec<(String, Option<u32>)>, String) {
    (part.nodes, part.end)
}

/// Scripts a group of a label and a box, then a button, below the pane.
fn scripts_a_group(script: &mut Script, walk: &Down) {
    pane(script);
    children(script, walk, "pane", &["button", "group"]);
    children(script, walk, "group", &["label", "box"]);
    for leaf in ["label", "box", "button"] {
        children(script, walk, leaf, &[]);
    }
}

/// The nodes [`scripts_a_group`] scripts.
const GROUP: [(&str, Option<u32>); 4] = [
    ("button", None),
    ("group", None),
    ("label", Some(1)),
    ("box", Some(1)),
];

/// A matcher of the node named `name`.
fn named(name: &str) -> Matcher {
    Matcher::is::<props::Name>(name.to_owned())
}

/// A walk down answers every node below its start, each before its children
/// and they before its next sibling, with its parent's place, the start
/// itself not among them: the order of NVDA's recursion over `children`
/// (`getDialogText`, `nvda/source/NVDAObjects/behaviors.py` 89 to 194).
#[test]
fn a_walk_down_answers_every_node_in_order_with_its_parent() {
    for tree in Tree::BOTH {
        let walk = Down::whole(tree);
        let mut reader = Reader::new();
        scripts_a_group(reader.script(), &walk);
        let answered = part(&reader.ask(vec![walk.step()]));
        let whole = Part {
            nodes: rows(&GROUP),
            end: "Done".to_owned(),
            resume: None,
        };
        assert_eq!(answered, whole, "{tree:?}");
    }
}

/// A walk whose budget runs out pauses, kept by its reader, and goes on
/// from there when it is resumed: its parts together are the one walk's
/// answer, whatever the budget, each parent's place counted over them all.
/// A paused walk is resumed once: a second resume of it finds nothing.
#[test]
fn a_walk_down_in_parts_answers_what_one_part_does() {
    for tree in Tree::BOTH {
        for budget in [1, 2, 3, 4, 5] {
            let budget = Budget::new(budget).expect("a budget");
            let walk = Down {
                budget,
                ..Down::whole(tree)
            };
            let mut reader = Reader::new();
            scripts_a_group(reader.script(), &walk);
            let mut answered = part(&reader.ask_partly(vec![walk.step()]));
            let mut nodes = std::mem::take(&mut answered.nodes);
            assert!(nodes.len() <= budget.get(), "{tree:?} {budget:?}");
            while let Some(resume) = answered.resume.take() {
                assert_eq!(answered.end, "Budget", "{tree:?} {budget:?}");
                answered = part(&reader.ask_partly(vec![goes_on(&resume, budget)]));
                assert!(answered.nodes.len() <= budget.get(), "{tree:?} {budget:?}");
                nodes.append(&mut answered.nodes);
                let again = reader.ask_partly(vec![goes_on(&resume, budget)]);
                assert_eq!(format!("{again:?}"), "[NotThere(Id)]");
            }
            assert_eq!(nodes, rows(&GROUP), "{tree:?} {budget:?}");
            assert_eq!(answered.end, "Done", "{tree:?} {budget:?}");
            assert_eq!(reader.worker.kept(), GROUP.len(), "no walk is kept");
        }
    }
}

/// A walk pauses after a node its pause holds of, at the pause's level or
/// below it, that node answered and its children next; a node above that
/// level does not pause it. A match at the budget's last node is told as
/// the match.
#[test]
fn a_walk_down_pauses_after_a_node_its_pause_holds_of() {
    let from_second = |name| {
        DepthAndPause::pausing(Pause {
            at: named(name),
            from_depth: Depth::of::<2>(),
        })
    };
    for tree in Tree::BOTH {
        let walk = Down {
            levels: from_second("label"),
            budget: Budget::of::<3>(),
            ..Down::whole(tree)
        };
        let mut reader = Reader::new();
        scripts_a_group(reader.script(), &walk);
        let first = part(&reader.ask_partly(vec![walk.step()]));
        assert_eq!(first.nodes, rows(&GROUP[..3]), "{tree:?}");
        assert_eq!(first.end, "Matched", "{tree:?}");
        let resume = first.resume.expect("a pause");
        let rest = read_and_end(part(&reader.ask(vec![goes_on(&resume, Budget::MAX)])));
        assert_eq!(rest, (rows(&GROUP[3..]), "Done".to_owned()), "{tree:?}");

        let walk = Down {
            levels: from_second("group"),
            ..Down::whole(tree)
        };
        let mut reader = Reader::new();
        scripts_a_group(reader.script(), &walk);
        let whole = read_and_end(part(&reader.ask(vec![walk.step()])));
        assert_eq!(whole, (rows(&GROUP), "Done".to_owned()), "{tree:?}");
    }
}

/// A walk goes below only the nodes its `enter` holds of, as the dialog
/// text's walk goes only into containers (`getDialogText`, 126 to 146), and
/// below none at its deepest level; it ends as whole either way.
#[test]
fn a_walk_down_enters_the_nodes_its_matcher_holds_of_above_its_deepest_level() {
    for tree in Tree::BOTH {
        let entering = Down {
            enter: Some(named("group")),
            ..Down::whole(tree)
        };
        let mut reader = Reader::new();
        let script = reader.script();
        pane(script);
        children(script, &entering, "pane", &["button", "group"]);
        children(script, &entering, "group", &["label", "box"]);
        let answered = read_and_end(part(&reader.ask(vec![entering.step()])));
        assert_eq!(answered, (rows(&GROUP), "Done".to_owned()), "{tree:?}");

        let shallow = Down {
            levels: DepthAndPause::down_to(Depth::of::<1>()),
            ..Down::whole(tree)
        };
        let none_entered = Down {
            enter: Some(holds_of_none()),
            ..Down::whole(tree)
        };
        for walk in [shallow, none_entered] {
            let mut reader = Reader::new();
            let script = reader.script();
            pane(script);
            children(script, &walk, "pane", &["button", "group"]);
            let answered = read_and_end(part(&reader.ask(vec![walk.step()])));
            let two = rows(&[("button", None), ("group", None)]);
            assert_eq!(answered, (two, "Done".to_owned()), "{walk:?}");
        }
    }
}

/// A walk ends whole at an element it has reached already, its start
/// included, what it read kept: the
/// group's child is the pane again, or the label's sibling the label again.
#[test]
fn a_walk_down_ends_at_an_element_it_has_reached() {
    for tree in Tree::BOTH {
        let walk = Down::whole(tree);
        let mut reader = Reader::new();
        let script = reader.script();
        pane(script);
        children(script, &walk, "pane", &["group"]);
        lists(script, &walk, "group", Ok(&["pane again"]));
        fills(script, &walk, "pane again", 34);
        let answered = read_and_end(part(&reader.ask(vec![walk.step()])));
        let group = (rows(&[("group", None)]), "Repeated".to_owned());
        assert_eq!(answered, group, "{tree:?}");

        let mut reader = Reader::new();
        let script = reader.script();
        pane(script);
        lists(script, &walk, "pane", Ok(&["label", "label again"]));
        fills(script, &walk, "label", own_id("label"));
        children(script, &walk, "label", &[]);
        fills(script, &walk, "label again", own_id("label"));
        let answered = read_and_end(part(&reader.ask(vec![walk.step()])));
        let label = (rows(&[("label", None)]), "Repeated".to_owned());
        assert_eq!(answered, label, "{tree:?}");
    }
}

/// The names of a chain of `count` elements, each the one before's child.
fn chain(count: usize) -> Vec<&'static str> {
    let names = (1..=count).map(|n| format!("level {n}"));
    names
        .map(|name| &*Box::leak(name.into_boxed_str()))
        .collect()
}

/// A tree exactly 100 levels deep is walked whole, and a deeper one ends the
/// whole walk at its 101st level, what it read kept: a limit of Verbatim's
/// own, which NVDA's recursion does not have.
#[test]
fn a_walk_down_reads_a_hundred_levels_and_ends_whole_past_them() {
    for tree in Tree::BOTH {
        let walk = Down::whole(tree);
        for (levels, end) in [(100, "Done"), (101, "TooDeep")] {
            let mut reader = Reader::new();
            let script = reader.script();
            pane(script);
            let mut parent = "pane";
            for name in chain(levels) {
                children(script, &walk, parent, &[name]);
                parent = name;
            }
            if levels == 100 {
                children(script, &walk, parent, &[]);
            }
            let answered = part(&reader.ask(vec![walk.step()]));
            assert_eq!(answered.end, end, "{tree:?}");
            assert_eq!(answered.nodes.len(), 100, "{tree:?}");
        }
    }
}

/// A child that cannot be read as the walk reaches it is left out alone, and the walk
/// goes on with those after it. The start's own children not read fail the walk, as
/// does a call that times out, which releases what it had kept; a refused call stops
/// the run and releases it too.
#[test]
fn a_walk_down_leaves_out_what_it_cannot_read() {
    let gone = CallError::Gone(GoneBy::Check);
    let timed_out = CallError::Failed(AppFailure::TimedOut);
    for tree in Tree::BOTH {
        let walk = Down::whole(tree);
        for error in [gone, CallError::Failed(AppFailure::Unreadable)] {
            let mut reader = Reader::new();
            let script = reader.script();
            pane(script);
            lists(script, &walk, "pane", Ok(&["group", "lost", "button"]));
            script.refresh(el("lost"), &walk.cache(), Err(error));
            for child in ["group", "button"] {
                fills(script, &walk, child, own_id(child));
                children(script, &walk, child, &[]);
            }
            let answered = read_and_end(part(&reader.ask(vec![walk.step()])));
            let read = rows(&[("group", None), ("button", None)]);
            assert_eq!(answered, (read, "Done".to_owned()), "{tree:?} {error:?}");
        }
        for times_out in ["pane's list", "group's list", "label's fill"] {
            let mut reader = Reader::new();
            let script = reader.script();
            pane(script);
            if times_out == "pane's list" {
                lists(script, &walk, "pane", Err(timed_out));
            } else {
                children(script, &walk, "pane", &["group"]);
            }
            if times_out == "group's list" {
                lists(script, &walk, "group", Err(timed_out));
            } else if times_out == "label's fill" {
                lists(script, &walk, "group", Ok(&["label"]));
                script.refresh(el("label"), &walk.cache(), Err(timed_out));
            }
            let outcomes = reader.ask(vec![walk.step()]);
            let failed = "[Failed(Call(TimedOut))]";
            assert_eq!(format!("{outcomes:?}"), failed, "{tree:?} {times_out}");
            assert_eq!(reader.worker.kept(), 0, "{tree:?} {times_out}");
        }
        let mut reader = Reader::new();
        let script = reader.script();
        pane(script);
        children(script, &walk, "pane", &["group"]);
        // Let through: the window's element, its children, and the group's fill.
        script.refuse_from(3);
        let outcome = reader.outcome(vec![walk.step()], None);
        assert!(matches!(outcome, Outcome::Abandoned(_)), "{outcome:?}");
        assert_eq!(reader.worker.kept(), 0, "{tree:?}");
    }
}

/// Children that one call does not list are stepped through by the raw walker, whose
/// step that fails ends them with those before it kept, as in NVDA
/// (`NVDAObjects/UIA/__init__.py` 2220 to 2233). The start's own, no first of which
/// is read either, fail the walk.
#[test]
fn a_walk_down_steps_through_children_that_one_call_does_not_list() {
    let gone = CallError::Gone(GoneBy::Check);
    for tree in Tree::BOTH {
        let walk = Down::whole(tree);
        for error in [gone, CallError::Failed(AppFailure::Unreadable)] {
            let mut reader = Reader::new();
            let script = reader.script();
            pane(script);
            children(script, &walk, "pane", &["group", "button"]);
            lists(script, &walk, "group", Err(error));
            let mut last = None;
            for child in ["label", "box"] {
                to(script, &walk, "group", last, Ok(Some(el(child))));
                holds(script, child, own_id(child));
                children(script, &walk, child, &[]);
                last = Some(child);
            }
            to(script, &walk, "group", last, Err(error));
            children(script, &walk, "button", &[]);
            let answered = read_and_end(part(&reader.ask(vec![walk.step()])));
            let read = [
                ("group", None),
                ("label", Some(0)),
                ("box", Some(0)),
                ("button", None),
            ];
            assert_eq!(
                answered,
                (rows(&read), "Done".to_owned()),
                "{tree:?} {error:?}"
            );
        }
        let mut reader = Reader::new();
        let script = reader.script();
        pane(script);
        lists(script, &walk, "pane", Err(gone));
        to(script, &walk, "pane", None, Err(gone));
        let outcomes = reader.ask(vec![walk.step()]);
        assert_eq!(format!("{outcomes:?}"), "[NotThere(Object)]", "{tree:?}");
        assert_eq!(reader.worker.kept(), 0, "{tree:?}");
    }
}

/// A paused walk resumed as the other kind is a defect of Core's, and is
/// let go of.
#[test]
fn a_paused_walk_resumed_as_the_other_kind_is_a_defect() {
    let walk = Down {
        budget: Budget::of::<1>(),
        ..Down::whole(Tree::Children)
    };
    let mut reader = Reader::new();
    let script = reader.script();
    pane(script);
    children(script, &walk, "pane", &["group"]);
    let paused = part(&reader.ask(vec![walk.step()]));
    let paused = paused.resume.expect("a pause");
    let wrong = serde_json::json!({ "UiaTree": paused["Tree"] });
    let outcomes = reader.ask(vec![goes_on(&wrong, Budget::MAX)]);
    assert_eq!(format!("{outcomes:?}"), "[Failed(Defect)]");
    let outcomes = reader.ask(vec![goes_on(&paused, Budget::MAX)]);
    assert_eq!(format!("{outcomes:?}"), "[NotThere(Id)]");
}

/// A node answers its `always` set and the sets of the matchers it holds,
/// no property twice, and none that only a matcher read.
#[test]
fn a_node_answers_its_always_set_and_the_sets_its_matchers_choose() {
    use PropertyId::{AutomationId, Name, NativeWindow};
    let of = ReadSet::of;
    let reads = NodeReads {
        always: of(&[NativeWindow]),
        when: vec![
            (named("group"), of(&[AutomationId, NativeWindow])),
            (named("group"), of(&[AutomationId])),
        ],
    };
    let cache = cache_for(&of(&[NativeWindow, Name, AutomationId]).of_uia());
    let mut reader = Reader::new();
    let script = reader.script();
    pane(script);
    let listed = ["group", "button"];
    script.children(el("pane"), &Condition::Control, Ok(listed.map(el).to_vec()));
    for child in listed {
        script.refresh(el(child), &cache, Ok(el(child)));
        script.caches(child, NATIVE_WINDOW, &Value::I4(34));
        script.caches(child, NAME, &Value::Text(child.to_owned()));
        script.caches(child, AUTOMATION_ID, &Value::Text("id".to_owned()));
        identify(script, child, own_id(child));
    }
    let outcomes = reader.ask(vec![Op::Subtree(BatchStep::boxed(Subtree::Raw {
        start: Subject::<CoreRef<UiaNode>>::window(PANE).into(),
        enter: Some(holds_of_none()),
        levels: DepthAndPause::default(),
        order: WalkOrder::Depth,
        reads,
        budget: Budget::MAX,
    }))]);
    let [StepOutcome::Done(Done::Subtree(SubtreeAnswer::Tree(answer)))] = outcomes.as_slice()
    else {
        panic!("{outcomes:?}");
    };
    let ids = |node: &ReaderNodeAnswer<NodeRef>| {
        let reads = node.values.0.iter();
        reads.map(|read| read.id).collect::<Vec<_>>()
    };
    let answered: Vec<_> = answer.nodes.iter().map(|at| ids(&at.node)).collect();
    assert_eq!(
        answered,
        [vec![NativeWindow, AutomationId], vec![NativeWindow]]
    );
}

/// A walk asks Windows for its nodes' windows' facts once for all in one window:
/// each more of them costs a walk that reads the facts what it costs any other.
#[test]
fn a_walk_reads_a_windows_facts_once_for_its_nodes() {
    let calls = |set: &[PropertyId], names: &[&'static str]| {
        let cache = cache_for(&ReadSet::<NodeRef>::of(set).of_uia());
        let mut reader = Reader::new();
        let script = reader.script();
        pane(script);
        let listed = names.iter().copied().map(el).collect();
        script.children(el("pane"), &Condition::Control, Ok(listed));
        for child in names {
            script.refresh(el(child), &cache, Ok(el(child)));
            script.caches(child, NATIVE_WINDOW, &Value::I4(34));
            identify(script, child, own_id(child));
        }
        script.ancestor(PANE, Ancestor::Root, Some(PANE));
        if !set.is_empty() {
            script.ancestor(PANE, Ancestor::Parent, None);
        }
        let outcomes = reader.ask(vec![Op::Subtree(BatchStep::boxed(Subtree::Raw {
            start: Subject::<CoreRef<UiaNode>>::window(PANE).into(),
            enter: Some(holds_of_none()),
            levels: DepthAndPause::default(),
            order: WalkOrder::Depth,
            reads: NodeReads::always(ReadSet::of(set)),
            budget: Budget::MAX,
        }))]);
        let said = format!("{outcomes:?}");
        assert_eq!(
            said.matches("id: RawWindow").count(),
            if set.is_empty() { 0 } else { names.len() },
            "{said}"
        );
        reader.script().answered()
    };
    let facts = [
        PropertyId::RawWindow,
        PropertyId::ParentWindowClass,
        PropertyId::TopLevelWindowClass,
    ];
    let more = |set: &[PropertyId]| {
        calls(set, &["group", "button", "check"]) - calls(set, &["group", "button"])
    };
    assert_eq!(more(&facts), more(&[]));
}

/// The form's client object, an MSAA one.
const FORM_CLIENT: MsaaIds = MsaaIds {
    window: FORM.0,
    object: objid::CLIENT,
    child: 0,
};

/// A walk down the form's client object.
fn down_form() -> Op {
    Op::Subtree(BatchStep::boxed(Subtree::Raw {
        start: Subject::<MsaaNodeRef>::event(FORM_CLIENT, Redirect::No).into(),
        enter: None,
        levels: DepthAndPause::default(),
        order: WalkOrder::Depth,
        reads: always(&[]),
        budget: Budget::MAX,
    }))
}

/// How a walk down the form that kept `kept` nodes ended.
#[track_caller]
fn ended_after(outcomes: &[StepOutcome], kept: usize) -> String {
    let [StepOutcome::Done(Done::Subtree(SubtreeAnswer::Tree(answer)))] = outcomes else {
        panic!("{outcomes:?}");
    };
    assert_eq!(answer.nodes.len(), kept);
    ended(&answer.end, "Tree").0
}

/// Scripts the form's client object, the start of [`down_form`].
fn form(script: &mut Script) {
    script.object(FORM_CLIENT, Ok::<_, CallError>(el("form")));
    script.object_window(el("form"), Ok::<_, CallError>(FORM.0));
    place_in(script, FORM, 50);
    script.program(NOTEPAD, notepad());
    script.object_ids(el("form"), WHOLE);
}

/// Scripts `object`, of the form's own window, held by `held`.
fn in_form(script: &mut Script, object: &'static str, held: HeldIds) {
    script.object_address(el(object), msaa_ids(50, objid::CLIENT, 7));
    script.object_window(el(object), Ok::<_, CallError>(FORM.0));
    script.object_ids(el(object), held);
}

/// A simple child, its parent's object at another child id, is answered and
/// asked for no children, its object's being its parent's
/// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 1372 to 1374).
#[test]
fn an_msaa_walk_down_asks_a_simple_child_for_no_children() {
    let simple = HeldIds {
        event: None,
        held_child: 3,
    };
    let mut reader = Reader::new();
    let script = reader.script();
    form(script);
    in_form(script, "simple", simple);
    script.object_children(el("form"), Ok(vec![el("simple")]));
    let outcomes = reader.ask(vec![down_form()]);
    assert_eq!(ended_after(&outcomes, 1), "Done");
    assert!(reader.worker.platform.world().done());
}

/// An MSAA tree whose every object answers a new object as its child ends
/// the walk at its 101st level, the objects read before it kept: no
/// identity tells such a loop.
#[test]
fn an_msaa_walk_down_of_new_objects_ends_past_a_hundred_levels() {
    let mut reader = Reader::new();
    let script = reader.script();
    form(script);
    let mut parent = "form";
    for name in chain(101) {
        script.object_children(el(parent), Ok(vec![el(name)]));
        in_form(script, name, WHOLE);
        parent = name;
    }
    let outcomes = reader.ask(vec![down_form()]);
    assert_eq!(ended_after(&outcomes, 100), "TooDeep");
}

/// Of each child before the active one, `accState` alone is asked, and of one that is
/// an object of its own whether it is a window's own object too, which tells nothing
/// of the states NVDA reads. None after the active one is asked anything, and it alone
/// is answered, by the states that it was found by: no call more than a walk that reads
/// every child makes for it.
#[test]
fn a_walk_to_the_active_child_asks_those_before_it_for_their_states_alone() {
    let simple = HeldIds {
        event: None,
        held_child: 3,
    };
    let walk = |levels| {
        Op::Subtree(BatchStep::boxed(Subtree::Raw {
            start: Subject::<MsaaNodeRef>::event(FORM_CLIENT, Redirect::No).into(),
            enter: None,
            levels,
            order: WalkOrder::Depth,
            reads: always(&[PropertyId::States]),
            budget: Budget::MAX,
        }))
    };
    let to =
        |levels, ended, inactive: &[(&'static str, HeldIds, Result<Value, CallError>)], after| {
            let mut reader = Reader::new();
            let script = reader.script();
            form(script);
            for (child, held, state) in inactive {
                if *held == WHOLE {
                    script.object_address(el(child), None::<MsaaIds>);
                }
                script.object_ids(el(child), *held);
                script.field(el(child), Field::State, state.clone());
            }
            in_form(script, "active", WHOLE);
            // `ROLE_SYSTEM_LISTITEM` and `STATE_SYSTEM_SELECTED`.
            script.field(el("active"), Field::Role, Ok(Value::I4(34)));
            script.field(el("active"), Field::State, Ok(Value::I4(2)));
            let children = inactive.iter().map(|(child, ..)| el(child));
            let children = children.chain([el("active")]).chain(after);
            script.object_children(el("form"), Ok(children.collect()));
            let outcomes = reader.ask(vec![walk(levels)]);
            assert_eq!(ended_after(&outcomes, 1), ended);
            reader.script().answered()
        };
    let calls =
        |inactive: &[_], after| to(DepthAndPause::active_child(), "Matched", inactive, after);
    let alone = calls(&[], None);
    let every = DepthAndPause::down_to(Depth::of::<1>());
    assert_eq!(to(every, "Done", &[], None), alone);
    assert_eq!(calls(&[], Some(el("after"))), alone);
    let state = Ok(Value::I4(0));
    let failed = Err(CallError::Failed(AppFailure::Unreadable));
    // The object at the child id, which is no call into the application, then its state.
    assert_eq!(calls(&[("child", simple, state.clone())], None), alone + 2);
    // Its state, then its identity: the query, the string and the ids that names.
    assert_eq!(calls(&[("own", WHOLE, state)], None), alone + 4);
    assert_eq!(calls(&[("failed", WHOLE, failed)], None), alone + 4);
}

/// An MSAA object is asked for no more of its children than a walk may still reach, or
/// than a walk to the active one looks at together. What is left makes the walk one that
/// paused, and it goes on from there. A later part that fails fails the walk, whose list
/// has no known end.
#[test]
fn a_long_list_is_asked_for_in_parts() {
    let all: Vec<&'static str> = (0..32)
        .map(|child| &*format!("child {child}").leak())
        .collect();
    let (first, second) = all.split_at(16);
    let down = |levels, budget| {
        Op::Subtree(BatchStep::boxed(Subtree::Raw {
            start: Subject::<MsaaNodeRef>::event(FORM_CLIENT, Redirect::No).into(),
            enter: None,
            levels,
            order: WalkOrder::Depth,
            reads: always(&[PropertyId::States]),
            budget,
        }))
    };
    let has = |script: &mut Script, start, parts: &[Result<&[&'static str], usize>]| {
        for child in parts.iter().flatten().copied().flatten() {
            script.object_ids(el(child), WHOLE);
        }
        let parts = parts.iter().map(|part| match part {
            Ok(part) => Ok(part.iter().copied().map(el).collect()),
            Err(count) => Err(*count),
        });
        script.object_children_in_parts(el("form"), start, parts.collect());
    };
    let inactive = |script: &mut Script, children: &[&'static str]| {
        for child in children {
            script.object_address(el(child), None::<MsaaIds>);
            script.field(el(child), Field::State, Ok(Value::I4(0)));
        }
    };
    let answered = |script: &mut Script, children: &[&'static str]| {
        for child in children {
            in_form(script, child, WHOLE);
            // `ROLE_SYSTEM_LISTITEM` and `STATE_SYSTEM_SELECTED`.
            script.field(el(child), Field::Role, Ok(Value::I4(34)));
            script.field(el(child), Field::State, Ok(Value::I4(2)));
        }
    };
    let long = |count| {
        let mut reader = Reader::new();
        form(reader.script());
        reader.script().object_child_count(el("form"), Ok(count));
        reader
    };

    let mut reader = long(40);
    has(reader.script(), 0, &[Ok(first), Ok(second)]);
    inactive(reader.script(), &all[..31]);
    answered(reader.script(), &all[31..]);
    let outcomes = reader.ask(vec![down(DepthAndPause::active_child(), Budget::MAX)]);
    assert_eq!(ended_after(&outcomes, 1), "Matched");

    let one_level = DepthAndPause::down_to(Depth::of::<1>());
    let mut reader = long(5);
    has(reader.script(), 0, &[Ok(&all[..3])]);
    answered(reader.script(), &all[..3]);
    let outcomes = reader.ask(vec![down(one_level, Budget::of::<3>())]);
    assert_eq!(ended_after(&outcomes, 3), "Budget");
    let [StepOutcome::Done(Done::Subtree(SubtreeAnswer::Tree(answer)))] = &outcomes[..] else {
        panic!("{outcomes:?}");
    };
    let (_, rest) = ended(&answer.end, "Tree");
    let rest = goes_on(&rest.expect("it paused"), Budget::of::<3>());
    has(reader.script(), 3, &[Ok(&all[3..5])]);
    answered(reader.script(), &all[3..5]);
    let outcomes = reader.ask(vec![rest]);
    let [StepOutcome::Done(Done::Resume(SubtreeAnswer::Tree(answer)))] = &outcomes[..] else {
        panic!("{outcomes:?}");
    };
    assert_eq!(answer.nodes.len(), 2);
    assert_eq!(ended(&answer.end, "Tree").0, "Done");

    let mut reader = long(40);
    has(reader.script(), 0, &[Ok(first), Err(16)]);
    inactive(reader.script(), first);
    let outcomes = reader.ask(vec![down(DepthAndPause::active_child(), Budget::MAX)]);
    assert!(
        matches!(outcomes[..], [StepOutcome::Failed(_)]),
        "{outcomes:?}"
    );
}
