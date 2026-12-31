//! The steps that walk from a node, and what they answered, for the walk
//! kinds' cells; and what those of a walk down hold through either API.

use verbatim_model::WindowHandle;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::PropertyReads;
use verbatim_protocol::peer::batch::{BatchStep, Done, Op, ReadSet, StepOutcome, Subject};
use verbatim_protocol::peer::reference::{NodeRef, ReaderNodeRef, ReaderRef, UiaNode};
use verbatim_protocol::peer::walk::{
    Ancestors, Budget, Depth, DepthAndPause, NodeReads, PathFrom, RawPath, Relation, Resume,
    ResumeTree, StepMove, Subtree, UiaControllerFor, UpBy, WalkOrder, WalkStop,
};
use verbatim_protocol::peer::walk_answers::{
    ReaderCrossingWalkEnd, ReaderPathAnswer, ReaderTreeEnd, SubtreeAnswer,
};

use super::{
    Api, Child, Job, MockApp, Outcome, Reached, Reader, after_gone, answer, batch, hung_after,
    reached, read, read_value, run_of,
};

/// The step to the node `moves` along from `start`, reading `set` of it.
pub fn path(start: impl Into<Subject<NodeRef>>, moves: &[StepMove], set: &[PropertyId]) -> Op {
    let relations: Vec<Relation> = moves.iter().copied().map(Relation::Move).collect();
    path_of(start, relations, set)
}

/// The step to the node `relations` along from `start`, reading `set` of it.
pub fn path_of(
    start: impl Into<Subject<NodeRef>>,
    relations: Vec<Relation>,
    set: &[PropertyId],
) -> Op {
    let step = PathFrom::Raw {
        start: start.into(),
        path: RawPath::try_from(relations).expect("a path"),
        reads: NodeReads::always(ReadSet::of(set)),
    };
    BatchStep { step, when: None }.into()
}

/// The element a path's step reached.
///
/// # Panics
///
/// When it reached none.
pub fn element(outcome: &StepOutcome) -> ReaderRef<UiaNode> {
    match outcome {
        StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Node(node))) => match &node.node {
            ReaderNodeRef::Uia(element) => element.clone(),
            other @ (ReaderNodeRef::Msaa(_) | ReaderNodeRef::Window(_)) => {
                panic!("reached as {other:?}, not an element")
            }
        },
        other @ (StepOutcome::Done(_)
        | StepOutcome::Refused(_)
        | StepOutcome::NotThere(_)
        | StepOutcome::Failed(_)
        | StepOutcome::Skipped) => panic!("not a path's node: {other:?}"),
    }
}

/// The window of the node a path's step reached, whether that is the window as
/// NVDA's plain `Window`, and what it read of it; or the place of the relation
/// that gave no node.
///
/// # Panics
///
/// When the step did not answer a path, or a read failed.
pub fn path_window(
    outcome: &StepOutcome,
) -> Result<(WindowHandle, bool, Vec<Option<PropertyValue>>), u8> {
    match outcome {
        StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Node(node))) => Ok((
            node.node.window().expect("a node's window").handle,
            matches!(node.node, ReaderNodeRef::Window(_)),
            node.values.0.iter().map(read_value).collect(),
        )),
        StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Missed { at })) => Err(*at),
        other @ (StepOutcome::Done(_)
        | StepOutcome::Refused(_)
        | StepOutcome::NotThere(_)
        | StepOutcome::Failed(_)
        | StepOutcome::Skipped) => panic!("not a path's answer: {other:?}"),
    }
}

/// The name a path's step read of the node it reached, which may have
/// none; or the place of the relation that gave no node.
///
/// # Panics
///
/// When the step did not answer a path, or its name's read failed.
pub fn path_name(outcome: &StepOutcome) -> Result<Option<PropertyValue>, u8> {
    match outcome {
        StepOutcome::Done(Done::PathFrom(ReaderPathAnswer::Node(node))) => {
            match node.values.0.as_slice() {
                [name] => Ok(read_value(name)),
                reads => panic!("not a name alone: {reads:?}"),
            }
        }
        StepOutcome::Done(Done::PathFrom(
            ReaderPathAnswer::Missed { at } | ReaderPathAnswer::Msaa { at, .. },
        )) => Err(*at),
        other @ (StepOutcome::Done(_)
        | StepOutcome::Refused(_)
        | StepOutcome::NotThere(_)
        | StepOutcome::Failed(_)
        | StepOutcome::Skipped) => panic!("not a path's answer: {other:?}"),
    }
}

/// The elements `start`'s controller-for relation names, reading each name.
pub fn controller_for(start: &Reached) -> Op {
    let step = UiaControllerFor {
        start: start.uia(),
        reads: NodeReads::always(ReadSet::of_an_element(&[PropertyId::Name])),
    };
    BatchStep { step, when: None }.into()
}

/// A walk up from `subject` to the top, reading each ancestor's name and
/// role.
pub fn ancestors(subject: impl Into<Subject<NodeRef>>) -> Op {
    above(subject, UpBy::Parent)
}

/// [`ancestors`], by `up`.
pub fn above(subject: impl Into<Subject<NodeRef>>, up: UpBy) -> Op {
    let step = Ancestors::Raw {
        start: subject.into(),
        up,
        include_start: false,
        stop: WalkStop::default(),
        reads: NodeReads::always(ReadSet::of(&[PropertyId::Name, PropertyId::Role])),
    };
    BatchStep { step, when: None }.into()
}

/// The values of each ancestor a walk answered, nearest first, and where
/// it ended.
///
/// # Panics
///
/// When the step did not answer a walk up.
pub fn ancestry(outcome: &StepOutcome) -> (Vec<Vec<Option<PropertyValue>>>, ReaderCrossingWalkEnd) {
    let StepOutcome::Done(Done::Ancestors(walked)) = outcome else {
        panic!("not a walk up's answer: {outcome:?}");
    };
    let nodes = walked.nodes.iter();
    let values = nodes.map(|node| node.values.0.iter().map(read_value).collect());
    (values.collect(), walked.end)
}

/// A walk of every node below `start`, with no depth given, reading each
/// name, pausing after `budget` nodes.
pub fn below(start: &Reached, budget: Budget) -> Op {
    let step = Subtree::Raw {
        start: start.clone().into(),
        enter: None,
        levels: DepthAndPause::default(),
        order: WalkOrder::Depth,
        reads: NodeReads::always(ReadSet::of(&[PropertyId::Name])),
        budget,
    };
    BatchStep { step, when: None }.into()
}

/// The nodes a part of a walk down answered, each its name with the place
/// of the node it is under.
pub type Nodes = Vec<(String, Option<u32>)>;

/// What a part of a walk down answered, and how it ended: `Done`, or why it
/// paused or stopped.
///
/// # Panics
///
/// When the step did not answer a walk down.
fn walked(outcome: &StepOutcome) -> (Nodes, String) {
    let SubtreeAnswer::Tree(tree) = answered(outcome);
    let nodes = tree.nodes.iter();
    let nodes = nodes.map(|at| (name(&at.node.values), at.parent));
    (nodes.collect(), ended(&tree.end))
}

/// The step that goes on with the walk down `outcome` paused, for `budget`
/// nodes; none when it did not pause.
fn paused(outcome: &StepOutcome, budget: Budget) -> Option<Op> {
    let SubtreeAnswer::Tree(tree) = answered(outcome);
    let step = match &tree.end {
        ReaderTreeEnd::Paused { walk, .. } => {
            Resume::Tree(ResumeTree::fixture(walk.clone(), budget))
        }
        ReaderTreeEnd::Done | ReaderTreeEnd::Stopped(_) => return None,
    };
    Some(BatchStep { step, when: None }.into())
}

fn answered(outcome: &StepOutcome) -> &SubtreeAnswer {
    match outcome {
        StepOutcome::Done(Done::Subtree(answer) | Done::Resume(answer)) => answer,
        other @ (StepOutcome::Done(_)
        | StepOutcome::Refused(_)
        | StepOutcome::NotThere(_)
        | StepOutcome::Failed(_)
        | StepOutcome::Skipped) => panic!("not a walk down's answer: {other:?}"),
    }
}

/// The name alone that a walk read of a node, empty for none.
fn name(values: &PropertyReads) -> String {
    match values.0.as_slice() {
        [read] => match read_value(read) {
            Some(PropertyValue::Text(name)) => name,
            None => String::new(),
            other => panic!("not a name: {other:?}"),
        },
        reads => panic!("not a name alone: {reads:?}"),
    }
}

fn ended(end: &ReaderTreeEnd) -> String {
    match end {
        ReaderTreeEnd::Done => "Done".to_owned(),
        ReaderTreeEnd::Paused { why, .. } => format!("{why:?}"),
        ReaderTreeEnd::Stopped(why) => format!("{why:?}"),
    }
}

/// `nodes` as a walk answers them.
pub fn rows(nodes: &[(&str, Option<u32>)]) -> Nodes {
    let nodes = nodes.iter();
    nodes
        .map(|(name, under)| ((*name).to_owned(), *under))
        .collect()
}

/// What a walk below the group "Fruit" answers.
pub fn below_fruit(app: &MockApp) -> (Nodes, String) {
    walked(&answer(app, Child::Notes, |start| {
        below(&start, Budget::MAX)
    }))
}

/// Holds through `api` that a tree as deep as a walk goes is read whole, and that
/// one a level deeper ends the walk with what it read kept.
///
/// # Panics
///
/// When a walk answers otherwise.
pub fn deepest(api: Api) {
    let groups = Depth::MAX.get() - 1;
    for (deeper, how, last) in [(false, "Done", "Pears"), (true, "TooDeep", "Nest 100")] {
        let (nodes, end) = below_fruit(&MockApp::start_deep(api, deeper));
        assert_eq!(end, how);
        let names: Vec<&str> = nodes.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names[..2], ["Apples", "Nest 1"], "what it read is kept");
        assert_eq!(names.len(), groups + 2, "{names:?}");
        assert_eq!(names.last(), Some(&last));
    }
}

/// Holds through `api` that a walk from a node gone where it stands finds none.
///
/// # Panics
///
/// When it answers otherwise.
pub fn below_a_gone_node(api: Api) {
    let mut app = MockApp::start_tree(api);
    let outcome = after_gone(&mut app, Child::Notes, |start| below(&start, Budget::MAX));
    assert_eq!(walked(&outcome), (Vec::new(), "Done".to_owned()));
}

/// Holds through `api` that a walk read a node at a time gives what it gives read at
/// once.
///
/// # Panics
///
/// When it gives something else.
pub fn in_parts(api: Api) {
    let app = MockApp::start_tree(api);
    let mut reader = Reader::new();
    let (start, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let mut whole = reader.keep(vec![below(&start, Budget::MAX)]);
    let mut part = reader.keep(vec![below(&start, Budget::of::<1>())]);
    let (mut nodes, mut end) = walked(&part[0]);
    let mut parts = 1;
    while let Some(resume) = paused(&part[0], Budget::of::<1>()) {
        assert_eq!(end, "Budget");
        let next = reader.keep(vec![resume]);
        kept.append(&mut part);
        part = next;
        let (more, then) = walked(&part[0]);
        nodes.extend(more);
        end = then;
        parts += 1;
    }
    let at_once = walked(&whole[0]);
    assert!(parts >= at_once.0.len(), "{parts} parts");
    assert_eq!((nodes, end), at_once);
    reader.release_all(&mut [&mut kept, &mut whole, &mut part]);
}

/// Holds through `api` that a walk paused at a node that has gone since has nothing
/// below it, and goes on to the node after it.
///
/// # Panics
///
/// When it answers otherwise.
pub fn past_a_gone_node(api: Api) {
    let mut app = MockApp::start_tree_after(api);
    let mut reader = Reader::new();
    let (start, mut kept) = reached(&app, Child::Notes, |steps| reader.keep(steps));
    let mut first = reader.keep(vec![below(&start, Budget::of::<2>())]);
    app.apply("disconnect box");
    let resume = paused(&first[0], Budget::MAX).expect("a pause");
    let mut rest = reader.keep(vec![resume]);
    assert_eq!(
        walked(&rest[0]),
        (rows(&[("Plums", None)]), "Done".to_owned())
    );
    reader.release_all(&mut [&mut kept, &mut first, &mut rest]);
}

/// The provider method that a paused walk going on through `api` is held in, once a
/// worker abandoned meanwhile has made no call after it.
///
/// # Panics
///
/// When it answers the walk, or a step after it.
pub fn held_going_on(api: Api) -> String {
    let mut app = MockApp::start_tree(api);
    let (held, outcome) = hung_after(&mut app, Child::Notes, |run, start| {
        let first = batch(vec![below(&start, Budget::of::<2>())]);
        let Outcome::Ran(first) = run(Job::Steps(run_of(1, first))) else {
            panic!("the first part did not run");
        };
        let resume = paused(&first.finish()[0], Budget::MAX).expect("a pause");
        let reads = (0..8).map(|_| read(start.clone(), &[PropertyId::Name]));
        std::iter::once(resume).chain(reads).collect()
    });
    assert!(
        outcome.is_none(),
        "the run stops at the held step: {outcome:?}"
    );
    held
}
