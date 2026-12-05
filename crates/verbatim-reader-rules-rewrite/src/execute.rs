//! The step executor: runs a batch's steps through a [`Platform`], one
//! segment after another. The steps over a text are in `execute/text.rs`.

mod look;
mod text;

use std::sync::Arc;

use verbatim_model::matcher::Matcher;
use verbatim_model::peer::batch::{
    Ancestry, BatchStep, Condition, Descendant, Descended, Done, Followed, Holds, Missing,
    NodeRead, Op, Order, StepOutcome, StepPlace, StepRefusal, Subject, Tested, Verdict, View, Walk,
    WalkEnd,
};
use verbatim_model::peer::{Bound, Id, IdRef, NamesIds};
use verbatim_model::property::{PropertyId, PropertyValues};

use crate::arena::{Arena, Held, Names, Node};
use crate::event::read_program;
use crate::node::{Crossing, Finder};
use crate::platform::{self, CallError, Platform, Transit};
use crate::run::{Found, Opened, Owners, Run};
use crate::text::Miss;
use crate::values::{self, Object, cache_for};

/// Whether a worker runs this step: the root answers the others itself, as
/// it does a wait, whose checks are jobs of their own.
#[must_use]
pub fn of_worker(op: &Op) -> bool {
    let filters = matches!(op, Op::Follow(step) if matches!(step.of, Followed::Filters(_)));
    !filters && !matches!(op, Op::Ping(_) | Op::Barrier(_) | Op::WaitForCaret(_))
}

/// Whether this step begins a job of its own, so that a `Cancel` read
/// before it is in time: it acts on the application.
const fn acts(op: &Op) -> bool {
    matches!(
        op,
        Op::Activate(_) | Op::TakeFocus(_) | Op::Select(_) | Op::MoveBySentence(_)
    )
}

/// Steps one after another that one job runs, which a platform may answer
/// in one call.
#[derive(Debug)]
pub struct Segment<'a, P: Platform> {
    pub(crate) run: &'a mut Run<P::Element>,
    pub(crate) arena: &'a mut Arena<P>,
    /// What its batch is lent.
    pub(crate) names: &'a Names<P::Element>,
}

/// Why a step has no answer.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Unanswered {
    Refused(StepRefusal),
    NotThere(Missing),
    Failed,
    /// Its condition does not hold, or tests a step that has no answer.
    Skipped,
}

impl From<CallError> for Unanswered {
    fn from(error: CallError) -> Self {
        match error {
            CallError::Gone => Self::NotThere(Missing::Object),
            CallError::Failed => Self::Failed,
        }
    }
}

impl From<Miss> for Unanswered {
    fn from(miss: Miss) -> Self {
        match miss {
            Miss::NoSuchUnit => Self::Refused(StepRefusal::NoSuchUnit),
            Miss::Call(error) => error.into(),
        }
    }
}

impl From<Unanswered> for StepOutcome {
    fn from(unanswered: Unanswered) -> Self {
        match unanswered {
            Unanswered::Refused(refusal) => Self::Refused(refusal),
            Unanswered::NotThere(missing) => Self::NotThere(missing),
            Unanswered::Failed => Self::Failed,
            Unanswered::Skipped => Self::Skipped,
        }
    }
}

type Answered<T> = Result<T, Unanswered>;

/// Of a reference to an object no longer there, of the wrong sort, or of
/// another reader.
const GONE: Unanswered = Unanswered::NotThere(Missing::Id);

const UNSUPPORTED: Unanswered = Unanswered::Refused(StepRefusal::Unsupported);

impl<P: Platform> Segment<'_, P> {
    /// The steps it runs.
    pub fn steps(&self) -> impl Iterator<Item = &BatchStep> {
        let steps = self.run.batch.steps().iter().skip(self.run.place());
        steps.enumerate().map_while(|(place, step)| {
            let begins = place > 0 && acts(&step.op);
            (of_worker(&step.op) && !begins).then_some(step)
        })
    }

    /// Answers them by ordinary calls.
    pub fn by_calls(mut self, platform: &mut P) {
        let batch = Arc::clone(&self.run.batch);
        let steps = batch.steps().iter().skip(self.run.place());
        for step in steps.take(self.steps().count()) {
            if acts(&step.op) && matches!(self.run.due, Bound::At(due) if platform.now() > due) {
                self.run.fail_rest();
                return;
            }
            let mut found = Found::default();
            let mut outcome = match self.step(platform, step, &mut found) {
                Ok(done) => StepOutcome::Done(done),
                Err(unanswered) => unanswered.into(),
            };
            if let Owners::Read(programs) = &mut self.run.owners {
                outcome.names_ids(&mut |named| {
                    if let Some(window) = named.window() {
                        read_program(platform, programs, &window);
                    }
                });
            }
            self.run.answer_with(outcome, found);
        }
    }

    /// What a walk of this run is lent, with Core's standing `verdicts`.
    fn crossing<'v>(&self, verdicts: &'v [Verdict]) -> Crossing<'v> {
        Crossing {
            verdicts,
            stops_at_msaa: self.run.stops_at_msaa(),
            probes: Vec::new(),
        }
    }

    fn finder<'b>(&'b self, platform: &'b mut P) -> Finder<'b, P> {
        Finder {
            platform,
            arena: self.arena,
            names: self.names,
        }
    }

    /// Whether a step's condition lets it run.
    fn runs(&mut self, platform: &mut P, op: &Op, when: &Condition) -> Answered<bool> {
        let holds = match &when.test {
            Holds::Step { on, .. } => match self.run.holds(*on) {
                Some(holds) => holds,
                None => return Ok(false),
            },
            Holds::NotAfter { point, than } => {
                let Some(subject) = op.subject() else {
                    return Err(UNSUPPORTED);
                };
                let node = self.one(platform, subject)?;
                self.order(platform, &node, (point, than))? != Order::After
            }
        };
        Ok(holds != when.negated)
    }

    /// Gives `subject` the keyboard focus, by its own API's call.
    fn take_focus(&mut self, platform: &mut P, subject: &Subject) -> Answered<()> {
        let node = self.one(platform, subject)?;
        match &node.object {
            Object::Uia(element) => platform.set_focus(element)?,
            Object::Msaa(object) => platform.take_focus(object)?,
        }
        Ok(())
    }

    fn step(&mut self, platform: &mut P, step: &BatchStep, found: &mut Found) -> Answered<Done> {
        if let Some(when) = &step.when
            && !self.runs(platform, &step.op, when)?
        {
            return Err(Unanswered::Skipped);
        }
        Ok(match &step.op {
            Op::Read(step) => {
                let subject = self.one(platform, &step.subject)?;
                Done::Read(self.read(platform, subject, &step.set, found)?)
            }
            Op::Test(step) => {
                let subject = self.one(platform, &step.subject)?;
                let set = step.matcher.properties();
                let node = self.read(platform, subject, &set, found)?;
                let matched = matches(&step.matcher, &node.values)?;
                found.holds = matched;
                Done::Test(Tested { matched, node })
            }
            Op::Related(step) => {
                let node = self.one(platform, &step.subject)?;
                let cache = cache_for(&step.set);
                // A parent it reads takes no verdict, and keeps no probe.
                let mut crossing = self.crossing(&[]);
                let nodes =
                    self.finder(platform)
                        .related(&node, step.relation, &mut crossing, &cache)?;
                Done::Related(self.read_all(platform, nodes, &step.set, found)?)
            }
            Op::Ancestors(step) => self.ancestors(platform, step, found)?,
            Op::Descendants(step) => {
                let starts = self.subjects(platform, &step.subject)?;
                let mut down = Down {
                    walk: &step.walk,
                    set: &step.set,
                    visited: 0,
                    complete: true,
                    nodes: Vec::new(),
                };
                for (root, start) in (0..).zip(starts) {
                    let at = At {
                        root,
                        parent: None,
                        depth: 0,
                    };
                    self.descend(platform, &mut down, start, at, found)?;
                }
                Done::Descendants(Descended {
                    nodes: down.nodes,
                    complete: down.complete,
                })
            }
            Op::IsOneOf(step) => {
                let node = self.one(platform, &step.subject)?;
                let equal = step.equal.iter().map(|name| (name, false));
                let names = equal.chain(step.at_address.iter().map(|name| (name, true)));
                let mut which = None;
                for (place, (name, at_address)) in (0..).zip(names) {
                    // A node no longer kept is none the subject is.
                    let Some(Held::Node(known)) = self.held(name.id()) else {
                        continue;
                    };
                    let mut finder = self.finder(platform);
                    let is = if at_address {
                        finder.at_address(&node, &known)?
                    } else {
                        finder.same(&node, &known)?
                    };
                    if is {
                        which = Some(place);
                        break;
                    }
                }
                found.holds = which.is_some();
                Done::IsOneOf(which)
            }
            Op::TakeFocus(step) => Done::TakeFocus(self.take_focus(platform, &step.subject)?),
            Op::Follow(step) => {
                let Followed::Object { node, group, extra } = &step.of else {
                    return Err(UNSUPPORTED);
                };
                let mut elements = Vec::new();
                for followed in [Some(node), extra.as_ref()].into_iter().flatten() {
                    // The listener hears the events of an MSAA object.
                    if let Object::Uia(element) = self.by_id(platform, followed)?.object {
                        elements.push(Transit::of(element));
                    }
                }
                self.run.opened = Some(Opened {
                    elements,
                    group: *group,
                });
                Done::Follow(())
            }
            op => return self.text_step(platform, op, found),
        })
    }

    fn held(&self, id: Id) -> Option<Held<P>> {
        self.arena.get(id, self.names)
    }

    /// Keeps an object for its batch.
    fn keep(&mut self, held: Held<P>) -> Id {
        let id = self.arena.keep(held);
        self.run.kept.push(id);
        id
    }

    /// The node an earlier step found.
    fn kept(&self, id: Id) -> Answered<Node<P>> {
        match self.held(id) {
            Some(Held::Node(node)) => Ok(node),
            _ => Err(Unanswered::NotThere(Missing::Object)),
        }
    }

    fn one(&mut self, platform: &mut P, subject: &Subject) -> Answered<Node<P>> {
        let first = self.subjects(platform, subject)?.into_iter().next();
        first.ok_or(Unanswered::NotThere(Missing::Object))
    }

    /// The objects a subject names.
    fn subjects(&mut self, platform: &mut P, subject: &Subject) -> Answered<Vec<Node<P>>> {
        let found = match subject {
            Subject::Node(name) => return Ok(vec![self.by_id(platform, name)?]),
            Subject::Token(name, _) => return Ok(vec![self.by_id(platform, name)?]),
            Subject::Result(of) => {
                let nodes = self.earlier(*of)?.nodes.iter();
                return nodes.map(|id| self.kept(*id)).collect();
            }
            Subject::Item { of, index } => {
                let id = self.earlier(*of)?.nodes.get(*index as usize);
                let id = *id.ok_or(Unanswered::NotThere(Missing::Object))?;
                return Ok(vec![self.kept(id)?]);
            }
            Subject::Msaa { ids, redirect } => self.finder(platform).msaa(*ids, *redirect),
            Subject::Route(route) => self.finder(platform).route(route),
            Subject::Window {
                which,
                backend,
                visible,
            } => {
                let found = self.finder(platform).window(which, *backend, *visible);
                found.ok_or(UNSUPPORTED)?
            }
            Subject::Focus(_) => self.finder(platform).focus(),
        };
        Ok(vec![found?])
    }

    fn by_id<K>(&mut self, platform: &mut P, name: &IdRef<K>) -> Answered<Node<P>> {
        let Some(Held::Node(node)) = self.held(name.id()) else {
            return Err(GONE);
        };
        self.finder(platform).still(&node).map_err(|_| GONE)?;
        Ok(node)
    }

    /// What an earlier step found.
    fn earlier(&self, of: StepPlace) -> Answered<&Found> {
        match self.run.outcome(of) {
            Some(StepOutcome::Done(_)) => {}
            _ => return Err(Unanswered::NotThere(Missing::Object)),
        }
        let found = self.run.found.get(usize::from(of.0));
        found.ok_or(Unanswered::Failed)
    }

    /// Reads an object for the answer, an element's properties together.
    fn read(
        &mut self,
        platform: &mut P,
        mut node: Node<P>,
        set: &[PropertyId],
        found: &mut Found,
    ) -> Answered<NodeRead> {
        if let Object::Uia(element) = &node.object {
            node.object = Object::Uia(platform.refresh(element, &cache_for(set))?);
        }
        self.read_cached(platform, node, set, found)
    }

    /// A walk up from its subject, with the probes it made.
    fn ancestors(
        &mut self,
        platform: &mut P,
        step: &verbatim_model::peer::batch::Ancestors,
        found: &mut Found,
    ) -> Answered<Done> {
        let node = self.one(platform, &step.subject)?;
        let cache = cache_for(&step.set);
        let walk = (step.until.as_slice(), step.depth, step.include_subject);
        let mut crossing = self.crossing(&step.verdicts);
        let (nodes, end) = self
            .finder(platform)
            .ancestors(&node, walk, &mut crossing, &cache)?;
        let probes = crossing.probes;
        let ancestors = self.read_all(platform, nodes, &step.set, found)?;
        found.holds |= matches!(end, WalkEnd::Met(_));
        Ok(Done::Ancestors(Ancestry {
            ancestors,
            end,
            probes,
        }))
    }

    fn read_all(
        &mut self,
        platform: &mut P,
        nodes: Vec<Node<P>>,
        set: &[PropertyId],
        found: &mut Found,
    ) -> Answered<Vec<NodeRead>> {
        let nodes = nodes.into_iter();
        nodes
            .map(|node| self.read_cached(platform, node, set, found))
            .collect()
    }

    fn read_cached(
        &mut self,
        platform: &mut P,
        node: Node<P>,
        set: &[PropertyId],
        found: &mut Found,
    ) -> Answered<NodeRead> {
        let values = values::read(platform, (&node.object, node.window.handle), set)?;
        let window = node.window;
        let id = self.keep(Held::Node(node));
        found.nodes.push(id);
        found.holds = true;
        Ok(NodeRead {
            node: IdRef::sent(id, Some(window)),
            window,
            values,
        })
    }

    /// Visits a node and what is under it.
    fn descend(
        &mut self,
        platform: &mut P,
        down: &mut Down<'_>,
        mut node: Node<P>,
        at: At,
        found: &mut Found,
    ) -> Answered<()> {
        let walk = down.walk;
        if down.visited >= walk.nodes || down.nodes.len() >= walk.limit as usize {
            down.complete = false;
            return Ok(());
        }
        down.visited += 1;
        let mut wanted = down.set.to_vec();
        for matcher in walk.matcher.iter().chain(&walk.prune) {
            wanted.extend(matcher.properties());
        }
        let cache = cache_for(&wanted);
        if at.depth == 0
            && let Object::Uia(element) = &node.object
        {
            node.object = Object::Uia(platform.refresh(element, &cache)?);
        }
        let values = values::read(platform, (&node.object, node.window.handle), &wanted)?;
        if at.depth > 0
            && let Some(prune) = &walk.prune
            && matches(prune, &values)?
        {
            return Ok(());
        }
        let mut under = At {
            depth: at.depth + 1,
            ..at
        };
        let matched = match &walk.matcher {
            Some(matcher) => matches(matcher, &values)?,
            None => true,
        };
        if matched && (at.depth > 0 || walk.include_subject) {
            let place = u32::try_from(down.nodes.len()).map_err(|_| Unanswered::Failed)?;
            down.nodes.push(Descendant {
                node: self.read_cached(platform, node.clone(), down.set, found)?,
                parent: at.parent,
                root: at.root,
            });
            under.parent = Some(place);
        }
        if at.depth < walk.depth {
            for child in self.children(platform, &node, walk.view, &cache)? {
                self.descend(platform, down, child, under, found)?;
            }
        }
        Ok(())
    }

    fn children(
        &mut self,
        platform: &mut P,
        node: &Node<P>,
        view: View,
        cache: &[i32],
    ) -> Answered<Vec<Node<P>>> {
        let mut objects = Vec::new();
        match &node.object {
            Object::Uia(element) => {
                let view = match view {
                    View::Raw => platform::Condition::Raw,
                    View::Control => platform::Condition::Control,
                };
                let first = platform::Walk::FirstChild;
                let mut next = platform.walk(element, first, &view, cache)?;
                while let Some(child) = next {
                    next = platform.walk(&child, platform::Walk::Next, &view, cache)?;
                    objects.push(Object::Uia(child));
                }
            }
            Object::Msaa(object) => {
                let children = platform.object_children(object)?;
                objects.extend(children.into_iter().map(Object::Msaa));
            }
        }
        let mut finder = self.finder(platform);
        let nodes = objects.into_iter().map(|object| finder.node(object));
        Ok(nodes.collect::<Result<_, _>>()?)
    }
}

fn matches(matcher: &Matcher, values: &PropertyValues) -> Answered<bool> {
    matcher.evaluate(&mut |id| {
        let answer = values.answer(id).ok_or(Unanswered::Failed)?;
        Ok(answer.value.clone())
    })
}

/// A walk down the tree, with how far it has come.
struct Down<'a> {
    walk: &'a Walk,
    set: &'a [PropertyId],
    visited: u32,
    complete: bool,
    nodes: Vec<Descendant>,
}

/// Where a walk down the tree is.
#[derive(Clone, Copy)]
struct At {
    root: u32,
    parent: Option<u32>,
    depth: u32,
}
