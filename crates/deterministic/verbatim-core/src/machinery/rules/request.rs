//! One request of the rules' own on a focus: facts of the controls met so far, and
//! the ways from them to others, whose facts are read as each is found.

use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;

use verbatim_model::State;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::{MAX_STEPS, Malformed, Subject};
use verbatim_protocol::peer::plan::{Answers, Asks as _, Handle, Plan, Prepared};
use verbatim_protocol::peer::set::PropertyReads;
use verbatim_protocol::peer::step::{
    Ancestors, Choosing, Chosen, Found, PathAnswer, PathFrom, Read, ReadNode, Subtree, TreeEnd,
};
use verbatim_protocol::peer::walk::{
    Budget, Depth, DepthAndPause, NamedChild, Pause, RawPath, Relation, StepMove,
};
use verbatim_protocol::peer::walk_answers::{CrossingWalkEnd, PauseWhy};
use verbatim_protocol::peer::{Identity, Matcher, NodeApi, NodeRef, NonEmpty};
use verbatim_rule_matcher::{Ask, ControlNumber, End, Many, NamedBy, Question, Questions, Way};
use verbatim_rule_types::{
    ControlFlag, FocusFlag, MOST_CONTROLS_SEEN, Pattern, Text, window_facts,
};

use super::source::of_window;
use crate::machinery::focus::parents_of;

/// One question to a control the rules have met.
#[derive(Debug)]
pub(super) struct Asked {
    of: ControlNumber,
    node: NodeRef,
    /// The way from it that is asked for, `None` for facts of its own.
    way: Option<Way>,
    /// The facts asked of it, or of each control there.
    asks: Vec<Ask>,
    set: Vec<PropertyId>,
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
    /// The child it names, with the parent that child says it has.
    Named(NamedBy, Option<(Met, Option<Identity>)>),
    /// Several controls near it.
    Listed(Many, Vec<Met>, End),
}

/// A control that a request read.
#[derive(Debug)]
pub(super) struct Met {
    pub(super) node: NodeRef,
    pub(super) identity: Option<Identity>,
    pub(super) reads: PropertyReads,
}

impl Met {
    fn of(found: Found<Chosen>, set: &[PropertyId]) -> Result<Self, Malformed> {
        let api = NodeApi::of_held(&found.node);
        Ok(Self {
            node: found.node,
            identity: found.identity,
            reads: found.read.answers(set, api)?,
        })
    }
}

impl Asked {
    /// What `questions` ask, each control and way once, of the controls that `node`
    /// has the node of: what is asked of `own` before the rest.
    pub(super) fn all<'a>(
        own: ControlNumber,
        questions: &Questions,
        node: impl Fn(ControlNumber) -> Option<&'a NodeRef>,
    ) -> Vec<Self> {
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
        let asked = of_own
            .into_iter()
            .chain(of_others)
            .filter_map(|((of, way), asks)| {
                let set: BTreeSet<_> = asks.iter().filter_map(|ask| property(*ask)).collect();
                (way.is_some() || !set.is_empty()).then_some(())?;
                Some(Self {
                    of,
                    node: node(of)?.clone(),
                    way,
                    asks,
                    set: set.into_iter().collect(),
                })
            });
        asked.collect()
    }

    /// How many steps ask it: a named child is asked for its parent in another.
    const fn steps(&self) -> usize {
        match self.way {
            Some(Way::Named(_)) => 2,
            None | Some(Way::One(_) | Way::Many(_)) => 1,
        }
    }

    /// The requests that ask `all` of them, each of as many steps as one may have.
    pub(super) fn requests(all: Vec<Self>) -> Vec<Prepared<Vec<Learned>>> {
        let mut requests = Vec::new();
        let mut request = Request::default();
        for asked in all {
            let steps = asked.steps();
            if request.count.saturating_add(steps) > MAX_STEPS {
                requests.push(std::mem::take(&mut request).prepared());
            }
            request.count = request.count.saturating_add(steps);
            request.add(asked);
        }
        if !request.steps.is_empty() {
            requests.push(request.prepared());
        }
        requests
    }
}

/// A request as it is made.
#[derive(Default)]
struct Request {
    plan: Plan,
    /// How many steps the plan has.
    count: usize,
    steps: Vec<Step>,
}

/// One question's steps.
struct Step {
    of: ControlNumber,
    asks: Vec<Ask>,
    set: Vec<PropertyId>,
    answers: Awaited,
}

/// Where the answer to one is.
enum Awaited {
    Own(Handle<Choosing<ReadNode<Chosen>>>),
    Named {
        by: NamedBy,
        child: Handle<Choosing<PathFrom<Chosen>>>,
        parent: Handle<PathFrom<()>>,
    },
    Ancestors(Handle<Choosing<Ancestors<Chosen>>>),
    Children(Many, Handle<Choosing<Subtree<Chosen>>>),
}

impl Request {
    fn add(&mut self, asked: Asked) {
        let Asked {
            of,
            node,
            way,
            asks,
            set,
        } = asked;
        let plan = &mut self.plan;
        let start = || Subject::from(&node);
        let chosen = set.clone();
        let answers = match way {
            None => {
                let read = Read::<Chosen>::of(&node).with_node();
                Awaited::Own(plan.add(Choosing::new(read, chosen)))
            }
            // No rule that loads yet asks for one: its relative is refused by name.
            Some(Way::One(_)) => return,
            Some(Way::Named(by)) => {
                let named = Relation::Names(match by {
                    NamedBy::Focus => NamedChild::Focused,
                    NamedBy::Selection => NamedChild::Selected,
                });
                let child = PathFrom {
                    start: start(),
                    path: RawPath::of([named]),
                    set: PhantomData,
                };
                let parent = PathFrom {
                    start: start(),
                    path: RawPath::of([named, Relation::Move(StepMove::Parent)]),
                    set: PhantomData,
                };
                Awaited::Named {
                    by,
                    child: plan.add(Choosing::new(child, chosen)),
                    parent: plan.add(parent),
                }
            }
            Some(Way::Many(Many::Ancestors)) => {
                let walk = parents_of(&node, None);
                Awaited::Ancestors(plan.add(Choosing::new(walk, chosen)))
            }
            Some(Way::Many(
                many @ (Many::Children | Many::ChildrenToActive | Many::ChildrenPast(_)),
            )) => {
                let (levels, budget) = children(many);
                let walk = Subtree {
                    start: start(),
                    enter: None,
                    levels,
                    budget,
                    set: PhantomData,
                };
                Awaited::Children(many, plan.add(Choosing::new(walk, chosen)))
            }
        };
        self.steps.push(Step {
            of,
            asks,
            set,
            answers,
        });
    }

    fn prepared(self) -> Prepared<Vec<Learned>> {
        let Self { plan, steps, .. } = self;
        plan.prepare().parsed(move |mut answers| {
            let mut learned = Vec::new();
            for step in steps {
                let Step {
                    of,
                    asks,
                    set,
                    answers: awaited,
                } = step;
                if let Some(told) = awaited.told(&mut answers, &set)? {
                    learned.push(Learned { of, asks, told });
                }
            }
            Ok(learned)
        })
    }
}

impl Awaited {
    /// The answer among `answers`, `None` where the control had none, whatever the
    /// reason, since a rule tells no two of them apart.
    fn told(self, answers: &mut Answers, set: &[PropertyId]) -> Result<Option<Told>, Malformed> {
        Ok(match self {
            Self::Own(step) => match answers.get(step).ok() {
                Some(found) => Some(Told::Own(Met::of(found, set)?)),
                None => None,
            },
            Self::Named { by, child, parent } => match answers.get(child).ok() {
                Some(PathAnswer::Node(child)) => {
                    let parent = match answers.get(parent).ok() {
                        Some(PathAnswer::Node(parent)) => parent.identity,
                        Some(PathAnswer::Missed { .. } | PathAnswer::Msaa { .. }) | None => None,
                    };
                    Some(Told::Named(by, Some((Met::of(child, set)?, parent))))
                }
                Some(PathAnswer::Missed { .. } | PathAnswer::Msaa { .. }) => {
                    Some(Told::Named(by, None))
                }
                None => None,
            },
            Self::Ancestors(step) => match answers.get(step).ok() {
                Some(walked) => {
                    let end = match walked.end {
                        CrossingWalkEnd::Exhausted => End::Whole,
                        CrossingWalkEnd::Most
                        | CrossingWalkEnd::Matched
                        | CrossingWalkEnd::Before(_) => End::More,
                        CrossingWalkEnd::ProcessBoundary
                        | CrossingWalkEnd::ParentFailed { .. }
                        | CrossingWalkEnd::PlainFrom(_)
                        | CrossingWalkEnd::Msaa(_) => End::Unread,
                    };
                    let met = walked.nodes.into_iter().map(|node| Met::of(node, set));
                    let met = met.collect::<Result<_, _>>()?;
                    Some(Told::Listed(Many::Ancestors, met, end))
                }
                None => None,
            },
            Self::Children(many, step) => match answers.get(step).ok() {
                Some(tree) => {
                    let end = match tree.end {
                        TreeEnd::Done => End::Whole,
                        // Its reader lets the walk go as this drops it.
                        TreeEnd::Paused {
                            why: PauseWhy::Matched | PauseWhy::Budget,
                            walk: _,
                        } => End::More,
                        TreeEnd::Stopped(_) => End::Unread,
                    };
                    let met = tree.nodes.into_iter();
                    let met = met.map(|branch| Met::of(branch.node, set));
                    let met = met.collect::<Result<_, _>>()?;
                    Some(Told::Listed(many, met, end))
                }
                None => None,
            },
        })
    }
}

/// How far a walk over the children goes for `many`: past none that is not needed,
/// and over no more than a rule may see. A bound that could not be made is left out,
/// since the whole list answers a shorter one too.
fn children(many: Many) -> (DepthAndPause, Budget) {
    const CHILDREN: Depth = Depth::of::<1>();
    let whole = (
        DepthAndPause::down_to(CHILDREN),
        Budget::of::<MOST_CONTROLS_SEEN>(),
    );
    match many {
        Many::Ancestors | Many::Children => whole,
        Many::ChildrenToActive => {
            let active = NonEmpty::of(
                Matcher::HasState(State::Focused),
                [Matcher::HasState(State::Selected)],
            );
            let pause = Pause {
                at: Matcher::any(active),
                from_depth: CHILDREN,
            };
            let levels = DepthAndPause::new(Some(CHILDREN), Some(pause));
            (levels.unwrap_or(whole.0), whole.1)
        }
        Many::ChildrenPast(count) => {
            let budget = Budget::try_from(count.get().saturating_add(1));
            (whole.0, budget.unwrap_or(whole.1))
        }
    }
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
pub(super) const fn property(ask: Ask) -> Option<PropertyId> {
    Some(match ask {
        Ask::RawWindowClass | Ask::WindowClass | window_facts! { of_window! {} } => {
            PropertyId::RawWindow
        }
        Ask::ParentWindowClass => PropertyId::ParentWindowClass,
        Ask::TopLevelWindowClass => PropertyId::TopLevelWindowClass,
        Ask::Text(text) => Text::property(text),
        Ask::Role => PropertyId::Role,
        Ask::States => PropertyId::States,
        Ask::ControlType => PropertyId::ControlType,
        Ask::Attributes => PropertyId::Ia2Attributes,
        Ask::Supports(Pattern::Text) => PropertyId::HasTextPattern,
        Ask::Flag(ControlFlag::IsWindowContent) => PropertyId::NativeWindow,
        Ask::Focus(FocusFlag::FocusInside) => PropertyId::FocusInside,
        Ask::Focus(FocusFlag::WindowFocused) => PropertyId::WindowFocused,
        Ask::UnwrappedWindowClass
        | Ask::ApplicationVersion
        | Ask::Presentation
        | Ask::Focus(FocusFlag::IsCurrentFocus | FocusFlag::InCurrentFocusWindow)
        | Ask::Supports(Pattern::Value | Pattern::Selection | Pattern::Table) => return None,
    })
}
