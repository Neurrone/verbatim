//! The walk kinds: what their requests refuse, and what Core's parse of each
//! answer checks, one test for each place it names and each end.

use std::marker::PhantomData;

use verbatim_model::objects::{Probe, ProviderAnswer};
use verbatim_model::property::props;
use verbatim_model::{Role, WindowHandle};

use super::{FAILED, Named, answer_to, encoded, name};
use crate::peer::batch::{Batch, Done, Known, Malformed, Op, Results, StepOutcome, Verdict};
use crate::peer::fixtures::{focus_subject, node, node_read, request, result, sent, window};
use crate::peer::plan::Plan;
use crate::peer::step::{
    Ancestors, NodePlace, PathAnswer, PathFrom, PathFromEach, PausedTreeRef, PausedUiaTreeRef,
    ResumeTree, ResumeUiaTree, Subtree, TreeAnswer, TreeEnd, UiaControllerFor, UiaSubtree,
    UiaTreeAnswer,
};
use crate::peer::walk::{
    self, Budget, Depth, DepthAndPause, LevelsError, Pause, RawPath, Relation, Starts, StepMove,
    Steps, UiaWalker, UpBy, WalkStop,
};
use crate::peer::walk_answers::{
    CrossingWalkEnd, PauseWhy, ReaderCrossingWalkAnswer, ReaderCrossingWalkEnd, ReaderNodeAnswer,
    ReaderPathAnswer, ReaderPathEnd, ReaderTreeAnswer, ReaderTreeEnd, ReaderUiaTreeAnswer, StopWhy,
    SubtreeAnswer, TreeNode,
};
use crate::peer::*;

const PARENT: Relation = Relation::Move(StepMove::Parent);
const NEXT: Relation = Relation::Move(StepMove::Next);

/// A name's read.
fn item(number: u64) -> ReaderNodeAnswer<NodeRef> {
    node_read(number, 1, name("Item"))
}

/// The same of a step that answers only elements.
fn element(number: u64) -> ReaderNodeAnswer<CoreRef<UiaNode>> {
    ReaderNodeAnswer {
        node: sent(number, 1),
        values: item(number).values,
    }
}

fn done(done: Done) -> Answer<Results> {
    result(request(3), StepOutcome::Done(done))
}

fn button() -> Matcher {
    Matcher::is::<props::Role>(Role::Button)
}

fn path(relations: RawPath) -> PathFrom<Named> {
    PathFrom {
        start: focus_subject(),
        path: relations,
        set: PhantomData,
    }
}

fn ancestors(before: Vec<Known>) -> Ancestors<Named> {
    Ancestors {
        start: focus_subject(),
        up: UpBy::Parent,
        include_start: false,
        stop: WalkStop {
            before,
            at: None,
            most: Some(Steps::of::<8>()),
        },
        set: PhantomData,
    }
}

fn subtree() -> Subtree<Named> {
    Subtree {
        start: focus_subject(),
        enter: Some(button()),
        levels: DepthAndPause::default(),
        budget: Budget::MAX,
        set: PhantomData,
    }
}

fn uia_subtree() -> UiaSubtree<Named> {
    UiaSubtree {
        start: focus_subject(),
        walker: UiaWalker::Raw,
        enter: None,
        levels: DepthAndPause::default(),
        budget: Budget::MAX,
        set: PhantomData,
    }
}

/// A count decodes only within its bounds, which its constants are made
/// within as they compile.
#[test]
fn a_count_past_its_bounds_is_refused() {
    assert_eq!(Steps::new(0), None);
    assert_eq!(Steps::new(100), Some(Steps::MAX));
    assert_eq!(Steps::new(101), None);
    assert_eq!(Depth::new(101), None);
    assert_eq!(Budget::new(4096), Some(Budget::MAX));
    assert_eq!(Budget::new(4097), None);
    assert_eq!(Budget::MAX.get(), 4096);
    assert!(serde_json::from_str::<Steps>("100").is_ok());
    for past in ["0", "101"] {
        assert!(serde_json::from_str::<Steps>(past).is_err());
        assert!(serde_json::from_str::<Depth>(past).is_err());
    }
    for past in ["0", "4097"] {
        assert!(serde_json::from_str::<Budget>(past).is_err());
    }
}

/// A path of more than ten relations is made neither from a list nor by
/// decoding; one of none is the start.
#[test]
fn a_path_of_eleven_relations_is_refused() {
    assert!(RawPath::try_from(vec![PARENT; 10]).is_ok());
    assert!(RawPath::try_from(vec![PARENT; 11]).is_err());
    assert_eq!(RawPath::of([]).relations(), []);
    let decoded = |count| serde_json::from_str::<RawPath>(&encoded(&vec![PARENT; count]));
    assert!(decoded(10).is_ok());
    assert!(decoded(11).is_err());
}

/// A pause from a level below every one the walk reaches is refused, as it
/// is made and as it decodes.
#[test]
fn a_pause_below_its_walks_depth_is_refused() {
    let pause = |from_depth| {
        Some(Pause {
            at: button(),
            from_depth,
        })
    };
    let (two, three) = (Depth::of::<2>(), Depth::of::<3>());
    let taken = DepthAndPause::new(Some(two), pause(two)).unwrap();
    assert_eq!(
        DepthAndPause::new(Some(two), pause(three)),
        Err(LevelsError)
    );
    assert!(DepthAndPause::new(None, pause(three)).is_ok());
    let text = encoded(&taken);
    assert_eq!(serde_json::from_str::<DepthAndPause>(&text).unwrap(), taken);
    let deeper = text.replace(r#""from_depth":2"#, r#""from_depth":3"#);
    assert_ne!(deeper, text);
    assert!(serde_json::from_str::<DepthAndPause>(&deeper).is_err());
}

/// A path's answer is its last node, or the place of the relation that gave
/// none or took the listener into a window read through MSAA, one of the
/// path's.
#[test]
fn a_path_misses_only_at_one_of_its_relations() {
    let ask = || path(RawPath::of([PARENT, NEXT]));
    let node = Done::PathFrom(ReaderPathAnswer::Node(item(7)));
    let found = answer_to(ask(), done(node)).unwrap().unwrap();
    assert!(matches!(found, PathAnswer::Node(found) if found.node.id() == sent_id(7)));
    let missed = |at| answer_to(ask(), done(Done::PathFrom(ReaderPathAnswer::Missed { at })));
    let Ok(Ok(PathAnswer::Missed { at })) = missed(1) else {
        panic!("a miss");
    };
    assert_eq!(at.get(), 1);
    assert_eq!(missed(2).unwrap_err(), Malformed::Walk);
    let window = WindowHandle::of::<51>();
    let msaa = |at| {
        let answer = ReaderPathAnswer::Msaa { at, window };
        answer_to(ask(), done(Done::PathFrom(answer)))
    };
    let Ok(Ok(PathAnswer::Msaa { at, window: ended })) = msaa(1) else {
        panic!("a window read through MSAA");
    };
    assert_eq!((at.get(), ended), (1, window));
    assert_eq!(msaa(2).unwrap_err(), Malformed::Walk);
}

/// A path from each of several starts answers as many as it was given, each of
/// its misses at one of the path's relations, and never as a path from one start
/// does; nor does that answer as this.
#[test]
fn a_path_from_each_of_several_starts_answers_each() {
    let ask = |starts| PathFromEach::<Named> {
        starts: Starts::new(vec![node(7, 1); starts]).unwrap(),
        path: RawPath::of([PARENT, NEXT]),
        set: PhantomData,
    };
    let each = |ends| done(Done::PathFrom(ReaderPathAnswer::Each(ends)));
    let ends = |at| {
        vec![
            Ok(ReaderPathEnd::Node(item(8))),
            Ok(ReaderPathEnd::Missed { at }),
            Err(NoAnswer::Gone),
        ]
    };
    let answered = answer_to(ask(3), each(ends(1))).unwrap().unwrap();
    let [
        Ok(PathAnswer::Node(found)),
        Ok(PathAnswer::Missed { at }),
        Err(NoAnswer::Gone),
    ] = answered.as_slice()
    else {
        panic!("{answered:?}");
    };
    assert_eq!((found.node.id(), at.get()), (sent_id(8), 1));
    let refused = |starts, answer| answer_to(ask(starts), answer).unwrap_err();
    assert_eq!(refused(3, each(ends(2))), Malformed::Walk);
    assert_eq!(refused(2, each(ends(1))), Malformed::Walk);
    assert_eq!(refused(4, each(ends(1))), Malformed::Walk);
    let alone = done(Done::PathFrom(ReaderPathAnswer::Node(item(8))));
    assert_eq!(refused(1, alone), Malformed::Kind);
    let one = answer_to(path(RawPath::of([PARENT])), each(ends(0)));
    assert_eq!(one.unwrap_err(), Malformed::Kind);
    assert!(Starts::new(Vec::new()).is_none());
    assert!(Starts::new(vec![node(7, 1); Starts::MOST + 1]).is_none());
}

fn sent_id(number: u64) -> Id {
    node(number, 1).id()
}

/// A walk up that ended before a node Core named names one of its list, and
/// its place finds what Core kept for it.
#[test]
fn a_walk_up_ends_before_one_of_the_nodes_it_was_given() {
    let before = || vec![Known::Node(node(8, 1)), Known::Node(node(9, 1))];
    let ended = |place| {
        let walked = ReaderCrossingWalkAnswer {
            nodes: vec![item(7)],
            end: ReaderCrossingWalkEnd::Before(place),
            probes: Vec::new(),
        };
        answer_to(ancestors(before()), done(Done::Ancestors(walked)))
    };
    let walked = ended(1).unwrap().unwrap();
    let CrossingWalkEnd::Before(place) = walked.end else {
        panic!("{:?}", walked.end);
    };
    assert_eq!(place.of(&["first", "second"]), Some(&"second"));
    assert_eq!(place.of(&["another list"]), None);
    assert_eq!(ended(2).unwrap_err(), Malformed::Walk);
}

/// Each other end of a walk up is parsed as itself, with the nodes' set and
/// the probes.
#[test]
fn each_end_of_a_walk_up_is_parsed_as_itself() {
    let at = WindowHandle::of::<5>();
    let probe = Probe {
        window: at,
        thread: verbatim_model::ThreadId::new(2).unwrap(),
        answer: ProviderAnswer::NoProvider,
        began_us: 4,
    };
    let why = NoAnswer::Failed(AppFailure::TimedOut);
    for (sent, parsed) in [
        (ReaderCrossingWalkEnd::Matched, CrossingWalkEnd::Matched),
        (ReaderCrossingWalkEnd::Most, CrossingWalkEnd::Most),
        (ReaderCrossingWalkEnd::Exhausted, CrossingWalkEnd::Exhausted),
        (
            ReaderCrossingWalkEnd::ProcessBoundary,
            CrossingWalkEnd::ProcessBoundary,
        ),
        (
            ReaderCrossingWalkEnd::ParentFailed {
                why,
                from: Some(at),
            },
            CrossingWalkEnd::ParentFailed {
                why,
                from: Some(at),
            },
        ),
        (
            ReaderCrossingWalkEnd::PlainFrom(at),
            CrossingWalkEnd::PlainFrom(at),
        ),
        (ReaderCrossingWalkEnd::Msaa(at), CrossingWalkEnd::Msaa(at)),
    ] {
        let walked = ReaderCrossingWalkAnswer {
            nodes: vec![node_read(7, 1, name("Desktop"))],
            end: sent,
            probes: vec![probe],
        };
        let answer = done(Done::Ancestors(walked));
        let text = encoded(&answer);
        let back: Answer<Results> = serde_json::from_str(&text).unwrap();
        assert_eq!(encoded(&back), text);
        let walked = answer_to(ancestors(Vec::new()), back).unwrap().unwrap();
        assert_eq!(walked.end, parsed);
        assert_eq!(walked.probes, [probe]);
        let [found] = walked.nodes.as_slice() else {
            panic!("one node");
        };
        assert_eq!(format!("{:?}", found.window), format!("{:?}", window(1)));
        let read = found.read.name().map(|name| name.map(String::as_str));
        assert_eq!(read, Ok(Some("Desktop")));
    }
}

/// A part of a [`Subtree`], its nodes under these parents.
fn part(parents: &[Option<u32>], end: ReaderTreeEnd<walk_answers::PausedTree>) -> SubtreeAnswer {
    SubtreeAnswer::Tree(ReaderTreeAnswer {
        nodes: (1..)
            .zip(parents)
            .map(|(number, &parent)| TreeNode {
                node: item(number),
                parent,
            })
            .collect(),
        probes: Vec::new(),
        end,
    })
}

/// The same of a [`UiaSubtree`].
fn uia_part(
    parents: &[Option<u32>],
    end: ReaderTreeEnd<walk_answers::PausedUiaTree>,
) -> SubtreeAnswer {
    SubtreeAnswer::Uia(ReaderUiaTreeAnswer {
        nodes: (1..)
            .zip(parents)
            .map(|(number, &parent)| TreeNode {
                node: element(number),
                parent,
            })
            .collect(),
        end,
    })
}

fn paused<P>() -> ReaderTreeEnd<P> {
    ReaderTreeEnd::Paused {
        why: PauseWhy::Budget,
        walk: sent(90, 1),
    }
}

fn places<S, N, P>(tree: &TreeAnswer<S, N, P>) -> Vec<Option<usize>> {
    let nodes = tree.nodes.iter();
    nodes
        .map(|branch| branch.parent.map(NodePlace::get))
        .collect()
}

/// A subtree's nodes parse only when each one's parent comes before it.
#[test]
fn a_walk_down_parses_only_with_each_parent_earlier() {
    let parsed = |parents: &[_]| {
        answer_to(
            subtree(),
            done(Done::Subtree(part(parents, ReaderTreeEnd::Done))),
        )
    };
    let tree = parsed(&[None, Some(0), None, Some(2)]).unwrap().unwrap();
    assert!(matches!(tree.end, TreeEnd::Done));
    assert_eq!(places(&tree), [None, Some(0), None, Some(2)]);
    for wrong in [[None, Some(1)], [None, Some(5)], [Some(0), None]] {
        assert_eq!(parsed(&wrong).unwrap_err(), Malformed::Walk, "{wrong:?}");
    }
    let by_walker = uia_part(&[None, Some(1)], ReaderTreeEnd::Done);
    let refused = answer_to(uia_subtree(), done(Done::Subtree(by_walker))).unwrap_err();
    assert_eq!(refused, Malformed::Walk);
}

/// A walk ended whole says why, with what it read.
#[test]
fn a_walk_down_ended_whole_keeps_its_nodes() {
    for why in [StopWhy::Repeated, StopWhy::TooDeep] {
        let sent = part(&[None], ReaderTreeEnd::Stopped(why));
        let tree = answer_to(subtree(), done(Done::Subtree(sent)));
        let tree = tree.unwrap().unwrap();
        assert!(matches!(tree.end, TreeEnd::Stopped(found) if found == why));
        assert_eq!(tree.nodes.len(), 1);
    }
}

fn paused_tree(tree: TreeAnswer<Named>) -> PausedTreeRef<Named> {
    let TreeEnd::Paused { why, walk } = tree.end else {
        panic!("a pause");
    };
    assert_eq!(why, PauseWhy::Budget);
    walk
}

fn paused_uia_tree(tree: UiaTreeAnswer<Named>) -> PausedUiaTreeRef<Named> {
    let TreeEnd::Paused { walk, .. } = tree.end else {
        panic!("a pause");
    };
    walk
}

/// A later part's parents count on from the parts before it, and its answer
/// is of its own kind of walk.
#[test]
fn a_resumed_parts_parents_count_on_from_the_parts_before_it() {
    let first = || {
        let sent = part(&[None, Some(0)], paused());
        let tree = answer_to(subtree(), done(Done::Subtree(sent)));
        paused_tree(tree.unwrap().unwrap())
    };
    let next = |walk, answer| {
        let resumed = ResumeTree::new(walk, Budget::of::<1>());
        answer_to(resumed, done(Done::Resume(answer)))
    };
    let second = next(first(), part(&[Some(1), Some(2)], paused()))
        .unwrap()
        .unwrap();
    assert_eq!(places(&second), [Some(1), Some(2)]);
    let third = next(paused_tree(second), part(&[Some(3)], ReaderTreeEnd::Done));
    assert_eq!(places(&third.unwrap().unwrap()), [Some(3)]);
    let itself = next(first(), part(&[Some(2)], ReaderTreeEnd::Done));
    assert_eq!(itself.unwrap_err(), Malformed::Walk);
    let other = next(first(), uia_part(&[None], ReaderTreeEnd::Done));
    assert_eq!(other.unwrap_err(), Malformed::Kind);

    let sent = uia_part(&[None], paused());
    let tree = answer_to(uia_subtree(), done(Done::Subtree(sent)));
    let walk = paused_uia_tree(tree.unwrap().unwrap());
    let resumed = ResumeUiaTree::new(walk, Budget::of::<1>());
    let sent = uia_part(&[Some(0)], ReaderTreeEnd::Done);
    let tree = answer_to(resumed, done(Done::Resume(sent)));
    assert_eq!(places(&tree.unwrap().unwrap()), [Some(0)]);
}

/// An element's controller-for relation answers elements, each with its set.
#[test]
fn a_controller_for_relation_answers_elements() {
    let ask = UiaControllerFor::<Named> {
        start: focus_subject(),
        set: PhantomData,
    };
    let answer = done(Done::UiaControllerFor(vec![element(3), element(4)]));
    let found = answer_to(ask, answer).unwrap().unwrap();
    let ids: Vec<_> = found.iter().map(|found| found.node.id()).collect();
    assert_eq!(ids, [sent_id(3), sent_id(4)]);
}

/// A node with no window in its reference is refused, since Core keeps
/// each with one.
#[test]
fn a_node_with_no_window_is_malformed() {
    let mut read = item(7);
    read.node = ReaderNodeRef::Uia(ReaderRef::sent(sent_id(7), None));
    let answer = done(Done::PathFrom(ReaderPathAnswer::Node(read)));
    let refused = answer_to(path(RawPath::of([])), answer).unwrap_err();
    assert_eq!(refused, Malformed::Windowless);
}

/// Every walk that may cross into another window is sent Core's standing
/// verdicts, once for its batch, and no other asks for them.
#[test]
fn a_walk_across_windows_is_sent_the_standing_verdicts() {
    fn sent(asked: impl plan::Asks, standing: Verdict) -> Vec<Verdict> {
        let asked = asked.prepare().with_verdicts(|| vec![standing]);
        asked.into_batch().0.unwrap().verdicts().to_vec()
    }
    let standing = Verdict {
        window: WindowHandle::of::<9>(),
        backend: verbatim_model::Backend::Msaa,
    };
    let walks = part(&[None], paused());
    let tree = answer_to(subtree(), done(Done::Subtree(walks)));
    let resumed = ResumeTree::new(paused_tree(tree.unwrap().unwrap()), Budget::MAX);
    assert_eq!(sent(path(RawPath::of([PARENT])), standing), [standing]);
    assert_eq!(sent(ancestors(Vec::new()), standing), [standing]);
    assert_eq!(sent(subtree(), standing), [standing]);
    assert_eq!(sent(resumed, standing), [standing]);
    assert_eq!(sent(uia_subtree(), standing), []);
    let read = step::Read::<Named>::of(focus_subject::<NodeRef>());
    assert_eq!(sent(read, standing), []);
}

/// Each walk travels and returns the same, a resume by its paused walk's
/// id, which is what turns it to the worker that keeps it.
#[test]
fn each_walk_travels_and_returns_the_same() {
    let sent_tree = part(&[None], paused());
    let tree = answer_to(subtree(), done(Done::Subtree(sent_tree)));
    let walk = paused_tree(tree.unwrap().unwrap());
    let mut plan = Plan::new();
    plan.add(path(RawPath::of([PARENT, NEXT])));
    plan.add(ancestors(vec![Known::Node(node(8, 1))]));
    plan.add(subtree());
    plan.add(uia_subtree());
    plan.add(ResumeTree::new(walk, Budget::of::<7>()));
    let (batch, _) = plan::Asks::prepare(plan).into_batch();
    let run = PeerGeneration(request(2));
    let (batch, taken) = Addressed::to(run, batch.unwrap());
    let held: Vec<_> = taken.holds.iter().map(|object| object.id()).collect();
    assert_eq!(held, [Id::mint(Keeper::Root, 90)]);
    let text = encoded(&batch);
    let back: Batch = serde_json::from_str(&text).unwrap();
    assert_eq!(encoded(&back), text);
    let Some(Op::Resume(resume)) = back.steps().last() else {
        panic!("{back:?}");
    };
    let walk::Resume::Tree(tree) = &resume.step else {
        panic!("{resume:?}");
    };
    assert_eq!(tree.paused().id(), Id::mint(Keeper::Root, 90));
    assert_eq!(tree.budget(), Budget::of::<7>());
}

/// A walk's failure is its step's.
#[test]
fn a_walk_that_failed_answers_why() {
    let answer = result(request(3), StepOutcome::Failed(FAILED));
    let failed = answer_to(subtree(), answer).unwrap().unwrap_err();
    assert_eq!(failed, NotRead::Step(StepFailed::Failed(FAILED)));
}
