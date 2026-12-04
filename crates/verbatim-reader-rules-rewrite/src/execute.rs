//! The step executor: runs a batch's steps through a [`Platform`], one
//! segment after another. The steps over a text are in `execute/text.rs`.

mod look;
mod text;

use std::sync::Arc;

use verbatim_model::matcher::Matcher;
use verbatim_model::peer::batch::{
    Ancestry, BatchStep, Condition, Descendant, Descended, Done, Followed, Following, Holds,
    Missing, NodeRead, Op, Order, StepOutcome, StepPlace, StepRefusal, Subject, Tested, View, Walk,
    WalkEnd,
};
use verbatim_model::peer::{Bound, IdKind, IdName, IdPlace};
use verbatim_model::property::{PropertyId, PropertyValues};

use crate::arena::{Arena, Held, Key, Made, Names, Node};
use crate::node::Finder;
use crate::platform::{self, CallError, Platform, Transit};
use crate::run::{Found, Opened, Run};
use crate::text::Miss;
use crate::values::{self, Object, cache_for};

/// Whether a worker runs this step: the root answers the others itself, as
/// it does a wait, whose checks are jobs of their own.
#[must_use]
pub fn of_worker(op: &Op) -> bool {
    let desktop = matches!(op, Op::Follow(step) if matches!(step.of, Followed::Desktop(_)));
    !desktop && !matches!(op, Op::Ping(_) | Op::Barrier(_) | Op::WaitForCaret(_))
}

/// Whether this step begins a job of its own, so that a `Cancel` read
/// before it is in time: it acts on the application.
const fn acts(op: &Op) -> bool {
    matches!(op, Op::Activate(_) | Op::Select(_) | Op::MoveBySentence(_))
}

/// Steps one after another that one job runs, which a platform may answer
/// in one call.
#[derive(Debug)]
pub struct Segment<'a, P: Platform> {
    pub(crate) run: &'a mut Run<P::Element>,
    pub(crate) arena: &'a mut Arena<P>,
    /// What its batch names.
    pub(crate) names: &'a Names<P::Element>,
}

/// Why a step has no answer.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Unanswered {
    Refused(StepRefusal),
    NotThere(Missing),
    Failed,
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

const UNSUPPORTED: Unanswered = Unanswered::Refused(StepRefusal::Unsupported);

impl<P: Platform> Segment<'_, P> {
    /// The steps it runs.
    pub fn steps(&self) -> impl Iterator<Item = &BatchStep> {
        let steps = self.run.batch.steps().iter().skip(self.run.place());
        let mut followed = false;
        steps.enumerate().map_while(move |(place, step)| {
            let begins = followed || (place > 0 && acts(&step.op));
            // The root makes a follow's registration at once.
            followed = matches!(step.op, Op::Follow(_));
            (of_worker(&step.op) && !begins).then_some(step)
        })
    }

    /// Answers them by ordinary calls.
    pub fn by_calls(mut self, platform: &mut P) {
        let batch = Arc::clone(&self.run.batch);
        let steps = batch.steps().iter().skip(self.run.place());
        for step in steps.take(self.steps().count()) {
            if acts(&step.op) && matches!(self.run.due, Bound::At(due) if platform.now() > due) {
                self.run.skip_rest();
                return;
            }
            let mut found = Found::default();
            let outcome = match self.step(platform, step, &mut found) {
                Ok(done) => StepOutcome::Done(done),
                Err(unanswered) => unanswered.into(),
            };
            self.run.answer_with(outcome, found);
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
        let holds = match when.test {
            Holds::Step { on, .. } => match self.run.holds(on) {
                Some(holds) => holds,
                None => return Ok(false),
            },
            Holds::NotAfter { point, than } => {
                let Some(subject) = op.subject() else {
                    return Err(UNSUPPORTED);
                };
                let node = self.one(platform, subject)?;
                match self.order(platform, &node, (point, than)) {
                    Ok(order) => order != Order::After,
                    Err(Unanswered::Skipped) => return Ok(false),
                    Err(missing @ Unanswered::NotThere(Missing::Id(_))) => return Err(missing),
                    Err(_) => false,
                }
            }
        };
        Ok(holds != when.negated)
    }

    #[expect(clippy::too_many_lines, reason = "an arm for each step")]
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
                let nodes = self
                    .finder(platform)
                    .related(&node, step.relation, &cache)?;
                Done::Related(self.read_all(platform, nodes, &step.set, found)?)
            }
            Op::Ancestors(step) => {
                let node = self.one(platform, &step.subject)?;
                let cache = cache_for(&step.set);
                let walk = (step.until.as_slice(), step.depth);
                let (nodes, end) = self.finder(platform).ancestors(&node, walk, &cache)?;
                let ancestors = self.read_all(platform, nodes, &step.set, found)?;
                found.holds |= matches!(end, WalkEnd::Met(_));
                Done::Ancestors(Ancestry { ancestors, end })
            }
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
                    let Some(Held::Node(known)) = self.held(name.place()) else {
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
            Op::Follow(step) => {
                let Followed::Object {
                    subject,
                    group,
                    extra,
                } = &step.of
                else {
                    return Err(UNSUPPORTED);
                };
                let mut nodes = vec![self.one(platform, subject)?];
                if let Some(extra) = extra {
                    nodes.extend(self.by_id(platform, extra)?);
                }
                let elements = nodes.iter().filter_map(|node| match &node.object {
                    Object::Uia(element) => Some(Transit::of(element.clone())),
                    // The listener hears the events of an MSAA object.
                    Object::Msaa(_) => None,
                });
                let elements = elements.collect();
                let node = nodes.swap_remove(0);
                let node = self.keep(platform, node);
                self.run.opened.push(Opened {
                    number: step.number,
                    node,
                    elements,
                    group: *group,
                });
                Done::Follow(Following::Opened)
            }
            op => return self.text_step(platform, op, found),
        })
    }

    fn held(&self, place: IdPlace) -> Option<Held<P>> {
        self.arena.named(self.names.get(&place)?)
    }

    /// What a message's id names.
    fn named<K>(&self, name: &IdName<K>) -> Answered<Held<P>> {
        let missing = Unanswered::NotThere(Missing::Id(name.place()));
        self.held(name.place()).ok_or(missing)
    }

    /// The node a key names.
    fn kept(&self, key: Key) -> Answered<Node<P>> {
        match self.arena.get(key) {
            Some(Held::Node(node)) => Ok(node.clone()),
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
            Subject::Node(name) => return self.by_id(platform, name),
            Subject::Token(name) => return self.by_id(platform, name),
            Subject::Result(of) => {
                let nodes = self.earlier(*of)?.nodes.iter();
                return nodes.map(|key| self.kept(*key)).collect();
            }
            Subject::Item { of, index } => {
                let key = self.earlier(*of)?.nodes.get(*index as usize);
                let key = *key.ok_or(Unanswered::NotThere(Missing::Object))?;
                return Ok(vec![self.kept(key)?]);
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
            Subject::Focus => self.finder(platform).focus(),
        };
        Ok(vec![found?])
    }

    fn by_id<K>(&mut self, platform: &mut P, name: &IdName<K>) -> Answered<Vec<Node<P>>> {
        let missing = Unanswered::NotThere(Missing::Id(name.place()));
        let Held::Node(node) = self.named(name)? else {
            return Err(missing);
        };
        self.finder(platform).still(&node).map_err(|_| missing)?;
        Ok(vec![node])
    }

    /// What an earlier step found.
    fn earlier(&self, of: StepPlace) -> Answered<&Found> {
        match self.run.outcome(of) {
            Some(StepOutcome::Done(_)) => {}
            Some(StepOutcome::Skipped) => return Err(Unanswered::Skipped),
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
        let made = self.keep(platform, node);
        found.nodes.push(made.key);
        found.holds = true;
        Ok(NodeRead {
            node: self.run.bring(made),
            window,
            values,
        })
    }

    fn keep(&mut self, platform: &mut P, node: Node<P>) -> Made {
        Made {
            kind: IdKind::Node,
            window: Some(node.window),
            runtime_id: self.finder(platform).runtime_id(&node.object),
            key: self.arena.keep(Held::Node(node)),
        }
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
