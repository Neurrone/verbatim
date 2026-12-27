//! The control plane's tree dump: the committed focus's top-level window,
//! walked as Core's navigation walks, each node by the API it was read
//! through.

use std::sync::mpsc::{Receiver, channel};

use verbatim_control_protocol::{CommittedFocus, DumpEnd, DumpedNode, Location, TreeNotDumped};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{
    CellPosition, HANDLING_DEADLINE, Rect, Role, State, StateSet, TableCounts, WindowHandle,
};
use verbatim_protocol::peer::batch::{Done, Missing, Results, StepOutcome, StepRefusal};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::walk_answers::{
    PauseWhy, PausedTree, ReaderTreeAnswer, ReaderTreeEnd, StopWhy, SubtreeAnswer, TreeNode,
};
use verbatim_protocol::peer::{
    AppFailure, NodeApi, NodeWindow, NotRead, Outcome, PropertyRead, PropertyReads,
    ReaderMsaaNodeRef, ReaderNodeRef, ServedBy, StepFailed, Unanswered, fixtures,
};

use super::APP;
use super::inputs::{NodeRead, answers, has, identified};
use super::rig::{Did, Rig};
use crate::machinery::dump::{DumpRead, DumpReadAt};
use crate::{Answered, ControlInput, DumpAnswer, Input, Reply};

/// A tree dump, and where its answer arrives.
fn dump_tree(locations: bool) -> (Input, Receiver<Answered<DumpAnswer>>) {
    let (answers, answered) = channel();
    let reply = Reply::new(move |answer| {
        let _ = answers.send(answer);
    });
    let input = Input::Control(ControlInput::DumpTree { locations, reply });
    (input, answered)
}

/// Commits a focus in `window`, read through UI Automation, with no node
/// held.
fn focus_in(rig: &mut Rig, window: NodeWindow) {
    let commit = move |core: &mut crate::Core| core.commit_focus_fixture(None, window);
    rig.change(commit).nothing();
}

/// The application's window 3, under its top-level window 2.
fn child_window() -> NodeWindow {
    let mut window = fixtures::window(3);
    window.top_level = WindowHandle::of::<2>();
    window
}

/// A rig whose focus is in the application's window 3, under its top-level
/// window 2.
fn focused() -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    focus_in(&mut rig, child_window());
    rig
}

/// A rig whose committed focus is `focus` and its ancestors `ancestors`,
/// nearest first, each read through its API in its window.
fn focused_under(focus: (NodeApi, NodeWindow), ancestors: Vec<(NodeApi, NodeWindow)>) -> Rig {
    let mut rig = Rig::listening_with(&[APP]);
    let commit = move |core: &mut crate::Core| core.commit_ancestry_fixture(focus, ancestors);
    rig.change(commit).nothing();
    rig
}

/// The desktop's window 1, a plain window.
fn desktop() -> NodeWindow {
    let mut window = fixtures::window(1);
    window.process = ServedBy::Plain;
    window
}

/// Where a tree dump's walk starts: the API and the window.
fn walk_start(rig: &mut Rig) -> String {
    let (input, _replies) = dump_tree(false);
    assert_eq!(rig.step(input), ["ask 40 Read Subtree"]);
    let descended = rig.descended.as_deref().expect("a walk");
    let start = descended.strip_prefix("Raw { start: ").expect("a start");
    start.split(", ").next().expect("a start").to_owned()
}

/// The application's dump node `number`, named after it, a button.
fn named(number: u64) -> PropertyReads {
    answers::<DumpRead>([
        has(PropertyId::Name, PropertyValue::Text(format!("n{number}"))),
        has(PropertyId::Role, PropertyValue::Role(Role::Button)),
    ])
}

/// UI Automation element `number` of window 1, read as `values`.
fn element(number: u64, values: PropertyReads) -> NodeRead {
    identified(number, 1, values)
}

/// MSAA object `number` of window 1, plain or an `IAccessible2` one, read
/// as `values`: those of them MSAA reads.
fn object(number: u64, ia2: bool, values: PropertyReads) -> NodeRead {
    let mut read = fixtures::msaa_read(number, 1, values);
    if ia2 {
        read.node = ReaderNodeRef::Msaa(ReaderMsaaNodeRef::Ia2(fixtures::sent(number, 1)));
    }
    fixtures::as_answered(read)
}

/// A dump's answer: the window's node, read as `root`, and the walk of
/// `nodes`, each under the node at its parent's place, which ended at
/// `end`.
fn descended(
    root: NodeRead,
    nodes: Vec<(NodeRead, Option<u32>)>,
    end: ReaderTreeEnd<PausedTree>,
) -> Outcome<Results> {
    let nodes = nodes
        .into_iter()
        .map(|(node, parent)| TreeNode { node, parent })
        .collect();
    super::inputs::answered([
        StepOutcome::Done(Done::Read(root)),
        StepOutcome::Done(Done::Subtree(SubtreeAnswer::Tree(ReaderTreeAnswer {
            nodes,
            probes: Vec::new(),
            end,
        }))),
    ])
}

/// The one answer given so far to a dump.
#[track_caller]
fn given(replies: &Receiver<Answered<DumpAnswer>>) -> DumpAnswer {
    let Ok(Answered::Given(given)) = replies.try_recv() else {
        panic!("answered");
    };
    assert!(replies.try_recv().is_err(), "answered once");
    given
}

/// The one answer given so far to a dump, which the step `did` gives alone.
#[track_caller]
fn answered(replies: &Receiver<Answered<DumpAnswer>>, did: &Did) -> DumpAnswer {
    let given = given(replies);
    assert_eq!(*did, [format!("answer {given:?}")]);
    given
}

/// A dumped tree in words: each node's API and name, its location when
/// asked, a UI Automation element's cell and table counts when read, and its
/// children in brackets; then how the walk ended.
fn outline(answer: DumpAnswer) -> Result<(String, DumpEnd), TreeNotDumped> {
    answer.map(|dumped| (node_outline(&dumped.root), dumped.end))
}

/// One node of [`outline`], with its children.
fn node_outline(node: &DumpedNode) -> String {
    let (api, properties, children) = match node {
        DumpedNode::Uia {
            properties,
            children,
            ..
        } => ("Uia", properties, children),
        DumpedNode::Msaa {
            properties,
            children,
        } => ("Msaa", properties, children),
        DumpedNode::Ia2 {
            properties,
            children,
        } => ("Ia2", properties, children),
    };
    let table = match node {
        DumpedNode::Uia {
            cell, table_counts, ..
        } if (cell, table_counts) != (&Ok(None), &Ok(None)) => {
            format!(" cell {cell:?} counts {table_counts:?}")
        }
        DumpedNode::Uia { .. } | DumpedNode::Msaa { .. } | DumpedNode::Ia2 { .. } => String::new(),
    };
    let name = match &properties.name {
        Ok(Some(name)) => name.clone(),
        other => format!("{other:?}"),
    };
    let location = match properties.location {
        Location::NotAsked => String::new(),
        Location::Read(read) => format!(" at {read:?}"),
    };
    let children: Vec<_> = children.iter().map(node_outline).collect();
    let children = if children.is_empty() {
        String::new()
    } else {
        format!(" [{}]", children.join(", "))
    };
    format!("{api} {name}{location}{table}{children}")
}

/// A tree dump asks the outpost of the focus's program for the focus's
/// top-level window, through the API Core read the focus with when no entry
/// of its ancestry is in that window, here UI Automation, and one part of a walk down from it by NVDA's children to the
/// dump's depth; its tree is answered at once, children under their
/// parents, each location not asked, the walk whole, and its ids are in no
/// later held view.
#[test]
fn a_tree_dump_walks_the_focus_top_level_window_through_its_programs_outpost() {
    let mut rig = focused();
    let (input, replies) = dump_tree(false);
    assert_eq!(rig.step(input), ["ask 40 Read Subtree"]);
    assert_eq!(
        rig.descended.as_deref(),
        Some(
            "Raw { start: UiaWindow(WindowHandle(2)), enter: None, levels: DepthAndPause { depth: Some(Depth(64)), pause: None }, order: Depth, reads: NodeReads { always: ReadSet { common: [Name, Role, Value, States, Description, KeyboardShortcut, PositionInSet, SetSize, Level, ClassName], uia: [Cell, TableCounts, RuntimeId], msaa: [MsaaAddress], ia2: [Ia2UniqueId] }, when: [] }, budget: Budget(4096) }"
        )
    );
    let tree = descended(
        element(1, named(1)),
        vec![
            (element(2, named(2)), None),
            (element(3, named(3)), Some(0)),
            (element(4, named(4)), Some(0)),
            (element(5, named(5)), None),
        ],
        ReaderTreeEnd::Done,
    );
    let did = rig.answer(APP, tree);
    assert_eq!(
        outline(answered(&replies, &did)),
        Ok((
            "Uia n1 [Uia n2 [Uia n3, Uia n4], Uia n5]".to_owned(),
            DumpEnd::Whole
        ))
    );
    assert_eq!(rig.kept(APP), []);
}

/// A dump with locations reads each node's location with its other
/// values: here a root with one child, the walk paused at its budget and
/// let go.
#[test]
fn a_tree_dump_with_locations_gives_each_nodes_location() {
    let mut rig = focused();
    let (input, replies) = dump_tree(true);
    assert_eq!(rig.step(input), ["ask 40 Read Subtree"]);
    let rect = |left| Rect {
        left,
        top: 20,
        width: 30,
        height: 40,
    };
    let node = |number: u64, left| {
        answers::<DumpReadAt>([
            has(PropertyId::Name, PropertyValue::Text(format!("n{number}"))),
            has(PropertyId::Role, PropertyValue::Role(Role::Button)),
            has(PropertyId::Rect, PropertyValue::Rect(rect(left))),
        ])
    };
    let cut = ReaderTreeEnd::Paused {
        why: PauseWhy::Budget,
        walk: fixtures::sent(900, 1),
    };
    let tree = descended(
        element(1, node(1, 10)),
        vec![(element(2, node(2, 11)), None)],
        cut,
    );
    let did = rig.answer(APP, tree);
    let at = |left| format!("at Ok(Some({:?}))", rect(left));
    assert_eq!(
        outline(answered(&replies, &did)),
        Ok((
            format!("Uia n1 {} [Uia n2 {}]", at(10), at(11)),
            DumpEnd::Paused(PauseWhy::Budget)
        ))
    );
}

/// A dumped node keeps each failed read apart from an empty one, its
/// details' as its name's: its name's read and its position's timed out,
/// its level's failed, where speech would empty them all.
#[test]
fn a_dumped_node_keeps_a_failed_read_apart_from_an_empty_one() {
    let mut rig = focused();
    let (input, replies) = dump_tree(false);
    assert_eq!(rig.step(input), ["ask 40 Read Subtree"]);
    let failed = |id, why| PropertyRead {
        id,
        value: Err(why),
    };
    let values = answers::<DumpRead>([
        failed(PropertyId::Name, AppFailure::TimedOut),
        failed(PropertyId::PositionInSet, AppFailure::TimedOut),
        failed(PropertyId::Level, AppFailure::Unreadable),
        failed(PropertyId::TableCounts, AppFailure::TimedOut),
        has(PropertyId::Role, PropertyValue::Role(Role::Button)),
    ]);
    let did = rig.answer(
        APP,
        descended(element(1, values), Vec::new(), ReaderTreeEnd::Done),
    );
    let answer = answered(&replies, &did).expect("a tree");
    assert_eq!(answer.end, DumpEnd::Whole);
    let DumpedNode::Uia {
        properties,
        cell,
        table_counts,
        children,
    } = &answer.root
    else {
        panic!("an element");
    };
    let failed: Result<Option<u32>, _> = Err(AppFailure::TimedOut);
    assert_eq!(properties.name, Err(AppFailure::TimedOut));
    assert_eq!(properties.position_in_set, failed);
    assert_eq!(properties.level, Err(AppFailure::Unreadable));
    assert_eq!(table_counts, &Err(AppFailure::TimedOut));
    assert_eq!(properties.role, Ok(Some(Role::Button)));
    let empty: Result<Option<String>, AppFailure> = Ok(None);
    assert_eq!(
        (
            &properties.value,
            &properties.description,
            &properties.class_name
        ),
        (&empty, &empty, &empty)
    );
    assert_eq!(properties.set_size, Ok(None));
    assert_eq!((cell, properties.location), (&Ok(None), Location::NotAsked));
    assert_eq!(children, &[]);
}

/// Each read of a dumped node is its own property's: here each has a value no
/// other has.
#[test]
fn a_dumped_node_gives_each_property_its_own_read() {
    let mut rig = focused();
    let (input, replies) = dump_tree(true);
    assert_eq!(rig.step(input), ["ask 40 Read Subtree"]);
    let text = |id, text: &str| has(id, PropertyValue::Text(text.to_owned()));
    let states = StateSet::new().with(State::Focused);
    let rect = Rect {
        left: 4,
        top: 5,
        width: 6,
        height: 7,
    };
    let at = CellPosition { row: 8, column: 9 };
    let counts = TableCounts {
        rows: 10,
        columns: 11,
    };
    let values = answers::<DumpReadAt>([
        has(PropertyId::Role, PropertyValue::Role(Role::Button)),
        text(PropertyId::Name, "name"),
        text(PropertyId::Value, "value"),
        has(PropertyId::States, PropertyValue::States(states)),
        text(PropertyId::Description, "description"),
        text(PropertyId::KeyboardShortcut, "shortcut"),
        has(PropertyId::PositionInSet, PropertyValue::Count(1)),
        has(PropertyId::SetSize, PropertyValue::Count(2)),
        has(PropertyId::Level, PropertyValue::Count(3)),
        text(PropertyId::ClassName, "class"),
        has(PropertyId::Cell, PropertyValue::Cell(at)),
        has(PropertyId::TableCounts, PropertyValue::TableCounts(counts)),
        has(PropertyId::Rect, PropertyValue::Rect(rect)),
    ]);
    let did = rig.answer(
        APP,
        descended(element(1, values), Vec::new(), ReaderTreeEnd::Done),
    );
    let answer = answered(&replies, &did).expect("a tree");
    let DumpedNode::Uia {
        properties,
        cell,
        table_counts,
        ..
    } = &answer.root
    else {
        panic!("an element");
    };
    let text = |text: &str| Ok(Some(text.to_owned()));
    assert_eq!(properties.role, Ok(Some(Role::Button)));
    assert_eq!(properties.name, text("name"));
    assert_eq!(properties.value, text("value"));
    assert_eq!(properties.states, Ok(Some(states)));
    assert_eq!(properties.description, text("description"));
    assert_eq!(properties.keyboard_shortcut, text("shortcut"));
    assert_eq!(properties.position_in_set, Ok(Some(1)));
    assert_eq!(properties.set_size, Ok(Some(2)));
    assert_eq!(properties.level, Ok(Some(3)));
    assert_eq!(properties.class_name, text("class"));
    assert_eq!(properties.location, Location::Read(Ok(Some(rect))));
    assert_eq!((cell, table_counts), (&Ok(Some(at)), &Ok(Some(counts))));
}

/// A node of a window Core reads through MSAA is dumped as an MSAA object,
/// plain or `IAccessible2`, with only MSAA's reads, under a UI Automation
/// element: the dump shows which API read each part.
#[test]
fn a_tree_dump_gives_each_node_by_its_api() {
    let mut rig = focused();
    let (input, replies) = dump_tree(false);
    assert_eq!(rig.step(input), ["ask 40 Read Subtree"]);
    let tree = descended(
        element(1, named(1)),
        vec![
            (object(2, false, named(2)), None),
            (object(3, true, named(3)), Some(0)),
        ],
        ReaderTreeEnd::Done,
    );
    let did = rig.answer(APP, tree);
    assert_eq!(
        outline(answered(&replies, &did)),
        Ok(("Uia n1 [Msaa n2 [Ia2 n3]]".to_owned(), DumpEnd::Whole))
    );
}

/// A focus Core read through MSAA is reported so, and its top-level window
/// is walked from its MSAA object.
#[test]
fn a_tree_dump_walks_an_msaa_focus_window_through_msaa() {
    let mut rig = Rig::listening_with(&[APP]);
    super::drain::msaa_focus_committed(&mut rig);
    let CommittedFocus::Live { ancestry, .. } = rig.reducer.focus_report() else {
        panic!("a live focus");
    };
    assert_eq!(ancestry.focus.entry.api, NodeApi::Msaa);
    let (input, replies) = dump_tree(false);
    assert_eq!(rig.step(input), ["ask 40 Read Subtree"]);
    let descended_from = rig.descended.as_deref().expect("a walk");
    assert!(
        descended_from.starts_with("Raw { start: MsaaWindow(WindowHandle(9)), "),
        "{descended_from}"
    );
    let did = rig.answer(
        APP,
        descended(object(1, false, named(1)), Vec::new(), ReaderTreeEnd::Done),
    );
    assert_eq!(
        outline(answered(&replies, &did)),
        Ok(("Msaa n1".to_owned(), DumpEnd::Whole))
    );
}

/// The dump walks the top-level window through the API of the outermost
/// ancestor in it, not the focus's: here a UI Automation focus in a child
/// window, under a UI Automation ancestor and then an MSAA one in the
/// top-level window, under the desktop's plain window.
#[test]
fn a_tree_dump_walks_through_the_outermost_ancestor_in_the_top_level_window() {
    let top = fixtures::window(2);
    let ancestors = vec![
        (NodeApi::Uia, top.clone()),
        (NodeApi::Msaa, top),
        (NodeApi::Window, desktop()),
    ];
    let mut rig = focused_under((NodeApi::Uia, child_window()), ancestors);
    assert_eq!(walk_start(&mut rig), "MsaaWindow(WindowHandle(2))");
}

/// A focus in the top-level window with no ancestor there is walked
/// through its own API, not that of an ancestor outside the window: here
/// an MSAA focus under the desktop's UI Automation root.
#[test]
fn a_tree_dump_walks_a_focus_in_the_top_level_window_through_its_own_api() {
    let root = (NodeApi::Uia, fixtures::window(1));
    let mut rig = focused_under((NodeApi::Msaa, fixtures::window(2)), vec![root]);
    assert_eq!(walk_start(&mut rig), "MsaaWindow(WindowHandle(2))");
}

/// An ancestry of plain windows alone has no tree a walk reads: the dump
/// answers at once that it has no program to ask.
#[test]
fn a_tree_dump_of_plain_windows_alone_has_no_program() {
    let ancestors = vec![(NodeApi::Window, fixtures::window(2))];
    let mut rig = focused_under((NodeApi::Window, child_window()), ancestors);
    let (input, replies) = dump_tree(false);
    let did = rig.step(input);
    assert_eq!(answered(&replies, &did), Err(TreeNotDumped::NoProgram));
}

/// A walk that stopped whole before the tree's end says why: at a node it
/// had reached, or one too deep.
#[test]
fn a_walk_stopped_before_the_trees_end_says_why() {
    let mut rig = focused();
    for why in [StopWhy::Repeated, StopWhy::TooDeep] {
        let (input, replies) = dump_tree(false);
        assert_eq!(rig.step(input), ["ask 40 Read Subtree"]);
        let tree = descended(
            element(1, named(1)),
            Vec::new(),
            ReaderTreeEnd::Stopped(why),
        );
        let did = rig.answer(APP, tree);
        assert_eq!(
            outline(answered(&replies, &did)),
            Ok(("Uia n1".to_owned(), DumpEnd::Stopped(why)))
        );
    }
}

/// Each failed ending of a tree dump gives its exact answer: no focus; a
/// focus whose program Core could not read; a step refused; the whole
/// request refused, a broken protocol; gone; not responding; a tree whose
/// parent is not in it; a plain window in a walk; no answer by its due; and
/// its outpost's end.
#[test]
fn each_failed_ending_of_a_tree_dump_gives_its_answer() {
    let mut rig = Rig::listening_with(&[APP]);
    let (input, replies) = dump_tree(false);
    let did = rig.step(input);
    assert_eq!(answered(&replies, &did), Err(TreeNotDumped::NoFocus));
    let mut unread = fixtures::window(1);
    unread.process = ServedBy::Unreadable;
    focus_in(&mut rig, unread);
    let (input, replies) = dump_tree(false);
    let did = rig.step(input);
    assert_eq!(answered(&replies, &did), Err(TreeNotDumped::NoProgram));
    // A plain focus, the desktop's or a ghost's, has no program to ask.
    let mut plain = fixtures::window(1);
    plain.process = ServedBy::Plain;
    focus_in(&mut rig, plain);
    let (input, replies) = dump_tree(false);
    let did = rig.step(input);
    assert_eq!(answered(&replies, &did), Err(TreeNotDumped::NoProgram));
    focus_in(&mut rig, fixtures::window(1));
    let refused = StepOutcome::Refused(StepRefusal::Unsupported);
    let not_read = |why| Err(TreeNotDumped::NotRead(why));
    let malformed = not_read(NotRead::Unanswered(Unanswered::Malformed));
    let mut plain_window = element(2, named(2));
    plain_window.node = ReaderNodeRef::Window(fixtures::sent(2, 1));
    let endings = [
        (
            super::inputs::answered([refused, StepOutcome::NotThere(Missing::Object)]),
            not_read(NotRead::Step(StepFailed::Refused(StepRefusal::Unsupported))),
        ),
        // A whole request refused broke the protocol, a defect.
        (Outcome::Refused, malformed.clone()),
        (
            Outcome::NotThere,
            not_read(NotRead::Unanswered(Unanswered::NotThere)),
        ),
        (
            Outcome::NotResponding,
            not_read(NotRead::Unanswered(Unanswered::NotResponding)),
        ),
        (
            descended(
                element(1, named(1)),
                vec![(element(2, named(2)), Some(5))],
                ReaderTreeEnd::Done,
            ),
            malformed.clone(),
        ),
        (
            super::inputs::answered([
                StepOutcome::Done(Done::Read(element(1, named(1)))),
                StepOutcome::NotThere(Missing::Object),
            ]),
            not_read(NotRead::Step(StepFailed::NotThere)),
        ),
        // No walk answers a plain window: one is malformed.
        (
            descended(
                element(1, named(1)),
                vec![(fixtures::as_answered(plain_window), None)],
                ReaderTreeEnd::Done,
            ),
            malformed,
        ),
    ];
    for (outcome, answer) in endings {
        let (input, replies) = dump_tree(false);
        assert_eq!(rig.step(input), ["ask 40 Read Subtree"]);
        let did = rig.answer(APP, outcome);
        assert_eq!(answered(&replies, &did), answer);
    }
    // Unanswered by its due, it is withdrawn.
    let (input, replies) = dump_tree(false);
    assert_eq!(rig.step(input), ["ask 40 Read Subtree"]);
    let did = rig.pass(HANDLING_DEADLINE);
    let withdrawn = given(&replies);
    assert_eq!(
        did,
        [
            format!("answer {withdrawn:?}"),
            "cancel 40 Withdrawn".to_owned()
        ]
    );
    assert_eq!(
        withdrawn,
        not_read(NotRead::Unanswered(Unanswered::NotResponding))
    );
    let outpost = rig.generation(APP);
    rig.lingering.insert(outpost);
    let (input, replies) = dump_tree(false);
    assert_eq!(rig.step(input), ["ask 40 Read Subtree"]);
    let did = rig.step(Input::PipeEnded(outpost));
    let ended = given(&replies);
    assert_eq!(did, ["close gone".to_owned(), format!("answer {ended:?}")]);
    assert_eq!(
        ended,
        not_read(NotRead::Unanswered(Unanswered::ReaderEnded))
    );
    let closed = ChildEnd::Deliberate(ReaderEnd::PipeClosed);
    rig.step(Input::Exited(outpost, closed)).nothing();
    // The whole request refused, the tree with no parent and the plain
    // window broke the protocol.
    assert_eq!(
        rig.decided(),
        [
            "malformed 6 Some(Kind)",
            "malformed 6 Some(Walk)",
            "malformed 6 Some(Kind)",
            "ended 40 6",
            "exited 6 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}
