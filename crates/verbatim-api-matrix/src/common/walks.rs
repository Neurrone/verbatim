//! The steps that walk from a node, and what they answered, for the walk
//! kinds' cells.

use verbatim_model::WindowHandle;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::PropertyReads;
use verbatim_protocol::peer::batch::{BatchStep, Done, Op, ReadSet, StepOutcome, Subject};
use verbatim_protocol::peer::reference::{NodeRef, ReaderNodeRef, ReaderRef, UiaNode};
use verbatim_protocol::peer::walk::{
    Ancestors, Budget, DepthAndPause, NodeReads, PathFrom, RawPath, Relation, Resume, ResumeTree,
    ResumeUiaTree, StepMove, Subtree, UiaControllerFor, UiaWalker, UpBy, WalkOrder, WalkStop,
};
use verbatim_protocol::peer::walk_answers::{
    ReaderCrossingWalkEnd, ReaderPathAnswer, ReaderTreeEnd, SubtreeAnswer,
};

use super::{Reached, read_value};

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

/// Which tree a walk down goes down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// NVDA's children.
    Children,
    /// UI Automation's raw walker's.
    Walker,
}

/// A walk of every node below `start`, with no depth given, reading each
/// name, pausing after `budget` nodes.
pub fn below(start: &Reached, way: Way, budget: Budget) -> Op {
    let levels = DepthAndPause::default();
    let order = WalkOrder::Depth;
    let set = &[PropertyId::Name];
    let step = match way {
        Way::Children => Subtree::Raw {
            start: start.clone().into(),
            enter: None,
            levels,
            order,
            reads: NodeReads::always(ReadSet::of(set)),
            budget,
        },
        Way::Walker => Subtree::Uia {
            start: start.uia(),
            walker: UiaWalker::Raw,
            enter: None,
            levels,
            order,
            reads: NodeReads::always(ReadSet::of_an_element(set)),
            budget,
        },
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
pub fn walked(outcome: &StepOutcome) -> (Nodes, String) {
    match answered(outcome) {
        SubtreeAnswer::Tree(tree) => {
            let nodes = tree.nodes.iter();
            let nodes = nodes.map(|at| (name(&at.node.values), at.parent));
            (nodes.collect(), ended(&tree.end))
        }
        SubtreeAnswer::Uia(tree) => {
            let nodes = tree.nodes.iter();
            let nodes = nodes.map(|at| (name(&at.node.values), at.parent));
            (nodes.collect(), ended(&tree.end))
        }
    }
}

/// The step that goes on with the walk down `outcome` paused, for `budget`
/// nodes; none when it did not pause.
pub fn paused(outcome: &StepOutcome, budget: Budget) -> Option<Op> {
    let step = match answered(outcome) {
        SubtreeAnswer::Tree(tree) => match &tree.end {
            ReaderTreeEnd::Paused { walk, .. } => {
                Resume::Tree(ResumeTree::fixture(walk.clone(), budget))
            }
            ReaderTreeEnd::Done | ReaderTreeEnd::Stopped(_) => return None,
        },
        SubtreeAnswer::Uia(tree) => match &tree.end {
            ReaderTreeEnd::Paused { walk, .. } => {
                Resume::UiaTree(ResumeUiaTree::fixture(walk.clone(), budget))
            }
            ReaderTreeEnd::Done | ReaderTreeEnd::Stopped(_) => return None,
        },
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

fn ended<P>(end: &ReaderTreeEnd<P>) -> String {
    match end {
        ReaderTreeEnd::Done => "Done".to_owned(),
        ReaderTreeEnd::Paused { why, .. } => format!("{why:?}"),
        ReaderTreeEnd::Stopped(why) => format!("{why:?}"),
    }
}
