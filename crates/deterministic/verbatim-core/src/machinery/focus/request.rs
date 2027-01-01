//! One request of the rules' own on a focus: facts of the controls met so far, and
//! the ways from them to others, whose facts are read as each is found.

use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;

use verbatim_model::State;
use verbatim_model::property::{BesideIdentity, PropertyId, PropertyValue, props};
use verbatim_protocol::peer::batch::{Earlier, MAX_STEPS, Subject};
use verbatim_protocol::peer::plan::{Answers, Asks as _, Handle, Plan, Prepared};
use verbatim_protocol::peer::set::PropertyReads;
use verbatim_protocol::peer::step::{
    Ancestors, Chosen, Found, PathAnswer, PathFrom, PausedTreeRef, Read, ReadNode, ResumeTree,
    Subtree, TreeAnswer, TreeEnd,
};
use verbatim_protocol::peer::walk::{
    Budget, Depth, DepthAndPause, NamedChild, RawPath, Relation, StepMove, UpBy,
};
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::{Failure, Identity, NoPlace, NodeRef, StepFailed};
use verbatim_rule_matcher::{Ask, ControlNumber, End, Many, NamedBy, Question, Questions, Way};
use verbatim_rule_types::{
    ChildCount, ControlFlag, FocusFlag, MOST_CONTROLS_SEEN, OneStep, Pattern, Text, window_facts,
};

use crate::machinery::focus::parents_of;
use crate::machinery::settings_apps_and_rules::rules::source::of_window;
use naming::Naming;

/// One question to a control the rules have met.
#[derive(Debug)]
pub(super) struct Asked {
    of: ControlNumber,
    what: What,
    /// The facts asked of it, or of each control there.
    asks: Vec<Ask>,
    set: BTreeSet<BesideIdentity>,
}

/// What one of those is about.
#[derive(Debug)]
enum What {
    /// The control of this node itself.
    Own(NodeRef),
    /// The control at this place beside it.
    At(NodeRef, OneStep),
    Named(Naming),
    /// These above it.
    Above(NodeRef, Above),
    /// These of its children.
    Children(NodeRef, Children),
}

impl What {
    /// The way from `node` that is asked for, or `None` for its own facts, where that
    /// interface has an answer to it; else what it names no child by.
    fn of(node: &NodeRef, way: Option<Way>) -> Result<Self, NamedBy> {
        let node = node.clone();
        Ok(match way {
            None => Self::Own(node),
            Some(Way::One(step)) => Self::At(node, step),
            Some(Way::Named(by)) => Self::Named(Naming::of(node, by).ok_or(by)?),
            Some(Way::Many(many)) => match many {
                Many::Ancestors => Self::Above(node, Above::InProgram),
                Many::AncestorsPastEdge => Self::Above(node, Above::PastEdge),
                Many::Children => Self::Children(node, Children::All),
                Many::ChildrenToActive => Self::Children(node, Children::ToActive),
                Many::ChildrenPast(count) => Self::Children(node, Children::Past(count)),
            },
        })
    }
}

/// The question which child a control names.
mod naming {
    use super::{
        BTreeSet, BesideIdentity, Chosen, Earlier, NamedBy, NamedChild, NodeRef, PathFrom,
        PhantomData, RawPath, Relation, StepMove, Subject,
    };

    /// One that the control's interface has: UI Automation has none for the child with
    /// the focus, so an element is asked for its selected one alone. Made only by
    /// [`Naming::of`].
    #[derive(Debug)]
    pub(super) struct Naming {
        node: NodeRef,
        by: NamedBy,
    }

    impl Naming {
        /// Which child the control of `node` names `by` this, `None` where it can name
        /// none.
        pub(super) fn of(node: NodeRef, by: NamedBy) -> Option<Self> {
            match (&node, by) {
                (NodeRef::Uia(_), NamedBy::Focus) => None,
                (NodeRef::Uia(_), NamedBy::Selection)
                | (NodeRef::Msaa(_) | NodeRef::Window(_), _) => Some(Self { node, by }),
            }
        }

        pub(super) const fn by(&self) -> NamedBy {
            self.by
        }

        const fn relation(&self) -> Relation {
            Relation::Names(match self.by {
                NamedBy::Focus => NamedChild::Focused,
                NamedBy::Selection => NamedChild::Selected,
            })
        }

        /// The path to the child, which is asked for `set`.
        pub(super) fn child(&self, set: BTreeSet<BesideIdentity>) -> PathFrom<Chosen> {
            PathFrom {
                start: Subject::from(&self.node),
                path: RawPath::of([self.relation()]),
                set,
            }
        }

        /// The path to the parent that `child`, which [`Self::child`] answered, says it
        /// has. It goes on from that answer, so the control is asked for its child once.
        pub(super) fn parent(child: Earlier<NodeRef>) -> PathFrom<()> {
            PathFrom {
                start: child.into(),
                path: RawPath::of([Relation::Move(StepMove::Parent)]),
                set: PhantomData,
            }
        }
    }
}

/// What became of one of those that its control answered.
#[derive(Debug)]
pub(super) enum Answered {
    Whole(Learned),
    /// Its walk paused before it had what was asked, and is to be resumed.
    Paused(Rest),
}

/// What one of those had for an answer, with the facts it was asked for. One that
/// is gone answers nothing, and its questions are then unreadable, so that a `not`
/// around one holds.
#[derive(Debug)]
pub(super) struct Learned {
    pub(super) of: ControlNumber,
    pub(super) asks: Vec<Ask>,
    pub(super) told: Told,
}

/// The answer itself.
#[derive(Debug)]
pub(super) enum Told {
    /// Facts of the control.
    Own(Met),
    /// The control at a place beside it, `None` where there is none.
    At(OneStep, Option<Met>),
    /// The child it names, with the parent that child says it has.
    Named(NamedBy, Option<(Met, Option<Identity>)>),
    /// Several controls near it.
    Listed(Many, Vec<Met>, End),
}

/// A request of the rules' own, which answers each question beside whose it is.
type RequestOf<T> = Prepared<Vec<(T, Answered)>>;

/// The rest of a walk whose budget went on children that the reader left out, as it
/// does one that is gone: those it answered are too few to say how many there are.
#[derive(Debug)]
pub(super) struct Rest {
    of: ControlNumber,
    asks: Vec<Ask>,
    before: Before,
    walk: PausedTreeRef<Chosen>,
    budget: Budget,
}

impl Rest {
    /// The request that walks on, for `whose`.
    pub(super) fn request<T: Send + 'static>(self, whose: T) -> RequestOf<T> {
        let mut request = Request::new();
        let walk = request.plan.add(ResumeTree::new(self.walk, self.budget));
        request.steps.push(Step {
            whose,
            of: self.of,
            asks: self.asks,
            answers: Awaited::Rest(self.before, walk),
        });
        request.prepared()
    }
}

/// What a walk over children had before the part of it that is awaited.
#[derive(Debug)]
struct Before {
    children: Children,
    met: Vec<Met>,
    /// The budgets of all its parts, with the awaited one's.
    spent: Budget,
}

/// Which children a walk over them is for.
#[derive(Clone, Copy, Debug)]
enum Children {
    All,
    /// The first that is focused or selected, alone.
    ToActive,
    /// None past one more than this many.
    Past(ChildCount),
}

/// Which controls above one a walk up is for.
#[derive(Clone, Copy, Debug)]
enum Above {
    InProgram,
    PastEdge,
}

impl From<Above> for Many {
    fn from(above: Above) -> Self {
        match above {
            Above::InProgram => Self::Ancestors,
            Above::PastEdge => Self::AncestorsPastEdge,
        }
    }
}

impl From<Children> for Many {
    fn from(children: Children) -> Self {
        match children {
            Children::All => Self::Children,
            Children::ToActive => Self::ChildrenToActive,
            Children::Past(count) => Self::ChildrenPast(count),
        }
    }
}

/// A control that a request read.
#[derive(Debug)]
pub(super) struct Met {
    pub(super) node: NodeRef,
    pub(super) identity: Option<Identity>,
    pub(super) reads: PropertyReads,
}

impl Met {
    fn of(found: Found<Chosen>) -> Self {
        Self {
            node: found.node,
            identity: found.identity,
            reads: found.read.into_reads(),
        }
    }
}

impl Asked {
    /// What `questions` ask, each control and way once, of the controls that `node`
    /// has the node of: what is asked of `own` before the rest. With them what is known
    /// with no request, that a control names no child by what its interface cannot ask.
    pub(super) fn all<'a>(
        own: ControlNumber,
        questions: &Questions,
        node: impl Fn(ControlNumber) -> Option<&'a NodeRef>,
    ) -> (Vec<Self>, Vec<Learned>) {
        let mut by_place: BTreeMap<(ControlNumber, Option<Way>), Vec<Ask>> = BTreeMap::new();
        for question in questions.iter() {
            let (at, ask) = match question {
                Question::Fact(of, ask) => ((of, None), Some(ask)),
                Question::Way(from, way) => ((from, Some(way)), None),
                Question::There(from, way, ask) => ((from, Some(way)), Some(ask)),
            };
            by_place.entry(at).or_default().extend(ask);
        }
        let (of_own, of_others): (Vec<_>, Vec<_>) =
            by_place.into_iter().partition(|((of, _), _)| *of == own);
        let (mut asked, mut known) = (Vec::new(), Vec::new());
        for ((of, way), asks) in of_own.into_iter().chain(of_others) {
            let set: BTreeSet<_> = asks.iter().filter_map(|ask| property(*ask)).collect();
            if way.is_none() && set.is_empty() {
                continue;
            }
            let Some(node) = node(of) else {
                continue;
            };
            match What::of(node, way) {
                Ok(what) => asked.push(Self {
                    of,
                    what,
                    asks,
                    set,
                }),
                Err(by) => known.push(Learned {
                    of,
                    asks,
                    told: Told::Named(by, None),
                }),
            }
        }
        (asked, known)
    }

    /// How many steps ask it: a named child is asked for its parent in another.
    const fn steps(&self) -> usize {
        match self.what {
            What::Named(_) => 2,
            What::Own(_) | What::At(..) | What::Above(..) | What::Children(..) => 1,
        }
    }

    /// The requests that ask `all` of them, each of as many steps as one may have, and
    /// answer each beside whose question it is.
    ///
    /// # Errors
    ///
    /// [`NoPlace`] where a step could not name the one it goes on from, a defect.
    pub(super) fn requests<T: Send + 'static>(
        all: Vec<(T, Self)>,
    ) -> Result<Vec<RequestOf<T>>, NoPlace> {
        let mut requests = Vec::new();
        let mut request = Request::new();
        for (whose, asked) in all {
            let steps = asked.steps();
            if request.count.saturating_add(steps) > MAX_STEPS {
                let full = std::mem::replace(&mut request, Request::new());
                requests.push(full.prepared());
            }
            request.count = request.count.saturating_add(steps);
            request.add(whose, asked)?;
        }
        if !request.steps.is_empty() {
            requests.push(request.prepared());
        }
        Ok(requests)
    }
}

/// A request as it is made, of the questions of several `T`.
struct Request<T> {
    plan: Plan,
    /// How many steps the plan has.
    count: usize,
    steps: Vec<Step<T>>,
}

/// One question's steps.
struct Step<T> {
    whose: T,
    of: ControlNumber,
    asks: Vec<Ask>,
    answers: Awaited,
}

/// Where the answer to one is.
enum Awaited {
    Own(Handle<ReadNode<Chosen>>),
    At(OneStep, Handle<PathFrom<Chosen>>),
    Named {
        by: NamedBy,
        child: Handle<PathFrom<Chosen>>,
        parent: Handle<PathFrom<()>>,
    },
    Ancestors(Above, Handle<Ancestors<Chosen>>),
    Children(Before, Handle<Subtree<Chosen>>),
    Rest(Before, Handle<ResumeTree<Chosen>>),
}

impl<T: Send + 'static> Request<T> {
    fn new() -> Self {
        Self {
            plan: Plan::new(),
            count: 0,
            steps: Vec::new(),
        }
    }

    fn add(&mut self, whose: T, asked: Asked) -> Result<(), NoPlace> {
        let Asked {
            of,
            what,
            mut asks,
            mut set,
        } = asked;
        let plan = &mut self.plan;
        let answers = match what {
            What::Own(node) => Awaited::Own(plan.add(Read::chosen(&node, set).with_node())),
            What::At(node, step) => {
                let there = PathFrom {
                    start: Subject::from(&node),
                    path: RawPath::of([Relation::Move(move_of(step))]),
                    set,
                };
                Awaited::At(step, plan.add(there))
            }
            What::Named(naming) => {
                let child = plan.add(naming.child(set));
                let parent = plan.add(Naming::parent(plan.earlier(&child)?));
                Awaited::Named {
                    by: naming.by(),
                    child,
                    parent,
                }
            }
            What::Above(node, above) => {
                let up_by = match above {
                    Above::InProgram => UpBy::Parent,
                    Above::PastEdge => {
                        // Only this walk says which of these windows has the keyboard
                        // focus, so a rule that asks for their states later has them
                        // from here.
                        set.insert(BesideIdentity::of::<props::States>());
                        asks.push(Ask::States);
                        UpBy::ParentPastEdge
                    }
                };
                Awaited::Ancestors(above, plan.add(parents_of(&node, up_by, None, set)))
            }
            What::Children(node, which) => children(plan, (Subject::from(&node), which), set),
        };
        self.steps.push(Step {
            whose,
            of,
            asks,
            answers,
        });
        Ok(())
    }

    fn prepared(self) -> RequestOf<T> {
        let Self { plan, steps, .. } = self;
        plan.prepare().parsed(move |mut answers| {
            let mut answered = Vec::new();
            for step in steps {
                let Step {
                    whose,
                    of,
                    asks,
                    answers: awaited,
                } = step;
                let one = match awaited.told(&mut answers) {
                    None => None,
                    Some(Part::Told(told)) => Some(Answered::Whole(Learned { of, asks, told })),
                    Some(Part::Paused(before, walk, budget)) => Some(Answered::Paused(Rest {
                        of,
                        asks,
                        before,
                        walk,
                        budget,
                    })),
                };
                answered.extend(one.map(|one| (whose, one)));
            }
            Ok(answered)
        })
    }
}

/// What one part of an answer came to.
enum Part {
    Told(Told),
    /// The walk is to go on for this budget, after what it had.
    Paused(Before, PausedTreeRef<Chosen>, Budget),
}

impl Before {
    /// What the walk came to with the part `tree`. A list that could not be read,
    /// though its control answers, has none that a rule finds; `None` where the
    /// control had no answer.
    fn with(mut self, tree: Result<TreeAnswer<Chosen>, StepFailed>) -> Option<Part> {
        let tree = match tree {
            Ok(tree) => tree,
            Err(StepFailed::Failed(Failure::Call(_))) => {
                return Some(self.ends(End::Unread));
            }
            Err(StepFailed::Failed(_) | StepFailed::NotThere | StepFailed::Refused(_)) => {
                return None;
            }
        };
        let met = tree.nodes.into_iter().map(|branch| Met::of(branch.node));
        self.met.extend(met);
        Some(match tree.end {
            TreeEnd::Done => self.ends(End::Whole),
            TreeEnd::Stopped(_) => self.ends(End::Unread),
            // Its reader lets a walk go as this drops it.
            TreeEnd::Paused { why: _, walk } => match self.more() {
                Some((more, spent)) => Part::Paused(Self { spent, ..self }, walk, more),
                None => self.ends(End::More),
            },
        })
    }

    fn ends(self, end: End) -> Part {
        Part::Told(Told::Listed(self.children.into(), self.met, end))
    }

    /// The budget to go on for, and all then spent, `None` once what it has is enough or
    /// it may see no more: as many again as were asked for, so that a long list takes few
    /// requests.
    fn more(&self) -> Option<(Budget, Budget)> {
        let Children::Past(count) = self.children else {
            return None;
        };
        if self.met.len() > usize::from(count.get()) {
            return None;
        }
        let spent = u16::from(self.spent);
        let then = spent.saturating_mul(2).min(MOST_CONTROLS_SEEN);
        // Nought is no budget.
        let more = Budget::try_from(then.saturating_sub(spent)).ok()?;
        Some((more, Budget::try_from(then).ok()?))
    }
}

impl Awaited {
    /// The answer among `answers`, `None` where the control had none, whatever the
    /// reason, since a rule tells no two of them apart.
    fn told(self, answers: &mut Answers) -> Option<Part> {
        let told = match self {
            Self::Children(before, step) => return before.with(answers.get(step)),
            Self::Rest(before, step) => return before.with(answers.get(step)),
            Self::Own(step) => answers.get(step).ok().map(Met::of).map(Told::Own),
            Self::At(step, there) => match answers.get(there).ok() {
                Some(PathAnswer::Node(there)) => Some(Told::At(step, Some(Met::of(there)))),
                Some(PathAnswer::Missed { .. }) => Some(Told::At(step, None)),
                // One stands there, in a window whose process this reader does not
                // ask, so it is neither read nor missing.
                Some(PathAnswer::Msaa { .. }) | None => None,
            },
            Self::Named { by, child, parent } => match answers.get(child).ok() {
                Some(PathAnswer::Node(child)) => {
                    let parent = match answers.get(parent).ok() {
                        Some(PathAnswer::Node(parent)) => parent.identity,
                        Some(PathAnswer::Missed { .. } | PathAnswer::Msaa { .. }) | None => None,
                    };
                    Some(Told::Named(by, Some((Met::of(child), parent))))
                }
                Some(PathAnswer::Missed { .. } | PathAnswer::Msaa { .. }) => {
                    Some(Told::Named(by, None))
                }
                None => None,
            },
            Self::Ancestors(above, step) => match answers.get(step).ok() {
                Some(walked) => {
                    let end = match walked.end {
                        CrossingWalkEnd::Exhausted | CrossingWalkEnd::ProcessBoundary => End::Whole,
                        CrossingWalkEnd::Most
                        | CrossingWalkEnd::Matched
                        | CrossingWalkEnd::Before(_) => End::More,
                        CrossingWalkEnd::ParentFailed { .. } | CrossingWalkEnd::PlainFrom(_) => {
                            End::Unread
                        }
                    };
                    let met = walked.nodes.into_iter().map(Met::of).collect();
                    Some(Told::Listed(above.into(), met, end))
                }
                None => None,
            },
        };
        told.map(Part::Told)
    }
}

/// The move that takes a rule's step.
const fn move_of(step: OneStep) -> StepMove {
    match step {
        OneStep::Parent => StepMove::Parent,
        OneStep::Previous => StepMove::Previous,
        OneStep::Next => StepMove::Next,
        OneStep::FirstChild => StepMove::FirstChild,
        OneStep::LastChild => StepMove::LastChild,
    }
}

/// The walk over the children of `start` that `children` needs, past none that is not
/// needed and over no more than a rule may see, added to `plan`.
fn children(
    plan: &mut Plan,
    (start, children): (Subject<NodeRef>, Children),
    set: BTreeSet<BesideIdentity>,
) -> Awaited {
    const MOST: Budget = Budget::of::<MOST_CONTROLS_SEEN>();
    let one_level = DepthAndPause::down_to(Depth::of::<1>());
    let (levels, budget) = match children {
        Children::All => (one_level, MOST),
        Children::ToActive => (DepthAndPause::active_child(), MOST),
        Children::Past(count) => (one_level, Budget::past(count)),
    };
    let walk = Subtree {
        start,
        enter: None,
        levels,
        budget,
        set,
    };
    let before = Before {
        children,
        met: Vec::new(),
        spent: budget,
    };
    Awaited::Children(before, plan.add(walk))
}

/// Whether `reads`, of a walk that asked for the states, say that the control is
/// focused.
pub(super) fn is_focused(reads: &PropertyReads) -> Option<bool> {
    let states = reads.answer(PropertyId::States)?.value.as_ref();
    let states = states.ok().and_then(Option::as_ref);
    Some(matches!(states, Some(PropertyValue::States(states)) if states.contains(State::Focused)))
}

/// The property that a control is asked to answer `ask`, `None` for what no read
/// gives.
pub(super) const fn property(ask: Ask) -> Option<BesideIdentity> {
    Some(match ask {
        Ask::RawWindowClass | Ask::WindowClass | window_facts! { of_window! {} } => {
            BesideIdentity::of::<props::RawWindow>()
        }
        Ask::ParentWindowClass => BesideIdentity::of::<props::ParentWindowClass>(),
        Ask::TopLevelWindowClass => BesideIdentity::of::<props::TopLevelWindowClass>(),
        Ask::Text(text) => Text::property(text),
        Ask::Role => BesideIdentity::of::<props::Role>(),
        Ask::States => BesideIdentity::of::<props::States>(),
        Ask::ControlType => BesideIdentity::of::<props::ControlType>(),
        Ask::Attributes => BesideIdentity::of::<props::Ia2Attributes>(),
        Ask::Supports(Pattern::Text) => BesideIdentity::of::<props::HasTextPattern>(),
        Ask::Flag(ControlFlag::IsWindowContent) => BesideIdentity::of::<props::NativeWindow>(),
        Ask::Focus(FocusFlag::FocusInside) => BesideIdentity::of::<props::FocusInside>(),
        Ask::Focus(FocusFlag::WindowFocused) => BesideIdentity::of::<props::WindowFocused>(),
        Ask::UnwrappedWindowClass
        | Ask::ApplicationVersion
        | Ask::Presentation
        | Ask::Focus(FocusFlag::IsCurrentFocus | FocusFlag::InCurrentFocusWindow)
        | Ask::Supports(Pattern::Value | Pattern::Selection | Pattern::Table) => return None,
    })
}
