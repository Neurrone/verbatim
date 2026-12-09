//! The navigator object's record: NVDA's `globalVars.navigatorObject`
//! (`api.py` 294 to 356), with the review position in it, NVDA's
//! `reviewPosition` (235 to 244). Each change is a transition of this one
//! record, made in a job at the front of Core's queue
//! (`books/dev/src/reference/crates/verbatim-core-rewrite.md`, "The
//! navigator").

use verbatim_model::peer::batch::{Candidates, Point, PointOf, StepPlace, Subject};
use verbatim_model::peer::step::Step;
use verbatim_model::peer::{Handle, IdRef, NoPlace, Node, Object, PeerGeneration, Plan};

use super::cx::Cx;
use super::focus::{Focus, FocusGeneration, FocusHandle, FocusNode};
use super::reducer::{Decision, NotKept, Shared};
use super::text::HeldRange;
use super::thing::Thing;
use crate::core::{Core, NotSend};

/// The navigator object, with the review position in each variant where
/// one is valid.
// TODO(port): `FromReview { range }`, a review position whose object is the
// navigator, with its first writer, flat or document review
// (`docs/roadmap/product.md` line 517).
#[derive(Debug, Default)]
enum Navigator {
    /// None held: before a commit sets it, while the navigator does not
    /// follow the focus, or after its node's reader ended.
    #[default]
    Unheld,
    /// The committed focus, whichever commit holds it; its review position
    /// is in the focus's node.
    Focus { review: Review },
    /// An object a command reached, which is not the committed focus.
    Object { node: IdRef<Node>, review: Review },
}

/// The record, with the marker that keeps it in Core.
#[derive(Debug, Default)]
pub struct Navigation {
    now: Navigator,
    _not_send: NotSend,
}

/// The review position: NVDA's `reviewPosition`, which belongs to the
/// navigator object (`api.py` 235 to 291). Every change of the navigator
/// starts it `Unset`, as `setNavigatorObject` drops it (332 to 334). The
/// range's node is the navigator's own.
#[derive(Clone, Debug)]
pub enum Review {
    /// None is stored, NVDA's `reviewPosition` of `None`: a press makes one
    /// from the caret, else the start (`review.py` 19 to 38).
    Unset,
    /// This range of the navigator's text, boxed so that an unset position
    /// costs the record no room.
    Text {
        /// The range.
        range: Box<HeldRange>,
    },
}

/// Whether the object a move reached is the committed focus, by the
/// reader's `IsOneOf` at the move (Claude, 2026-12-09).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reached {
    /// It is the committed focus.
    TheFocus,
    /// It is another object.
    Other,
}

/// What a navigator command finds at its first turn: NVDA's
/// `getNavigatorObject`, with its review position.
#[derive(Debug)]
pub enum At {
    /// No navigator object: none held, or the committed focus has no node.
    Unheld,
    /// The committed focus, with its node.
    Focus {
        /// The focus.
        focus: FocusNode,
        /// Its review position.
        review: Review,
    },
    /// Another object.
    Object {
        /// The object.
        object: NavigatorObject,
        /// Its review position.
        review: Review,
    },
}

/// An object a navigator command asks about, which is not the committed
/// focus: the navigator's, or one a move reached. Only the machinery makes
/// one, from the record or an answer.
#[derive(Clone, Debug)]
pub struct NavigatorObject {
    node: IdRef<Node>,
}

/// A question about the navigator object, the focus's or another's: a plan
/// whose steps name it through [`NavigatorPlan::about`].
#[derive(Debug)]
pub struct NavigatorPlan {
    node: IdRef<Node>,
    plan: Plan,
}

impl Navigation {
    /// The navigator follows the focus, NVDA's `setFocusObject` with
    /// `followFocus` on (`api.py` 189 to 190): whatever it was, it becomes
    /// the committed focus with no review position.
    pub(super) fn followed(&mut self) {
        self.now = Navigator::Focus {
            review: Review::Unset,
        };
    }

    /// The navigator does not follow a commit: on the old focus it stays on
    /// the old focus's object `held`, its review position kept, or none when
    /// the old focus had no node (`api.py` 189); otherwise it is unchanged.
    pub(super) fn left(&mut self, held: Option<IdRef<Node>>) {
        let now = std::mem::take(&mut self.now);
        self.now = match (now, held) {
            (Navigator::Focus { review }, Some(node)) => Navigator::Object { node, review },
            (Navigator::Focus { .. }, None) => Navigator::Unheld,
            (other @ (Navigator::Unheld | Navigator::Object { .. }), _) => other,
        };
    }

    /// A command moved the navigator to `object`, NVDA's
    /// `setNavigatorObject` (317 to 334): the committed focus when it is
    /// `TheFocus`, with no review position either way.
    pub(crate) fn moved(&mut self, object: NavigatorObject, reached: Reached) {
        self.now = match reached {
            Reached::TheFocus => Navigator::Focus {
                review: Review::Unset,
            },
            Reached::Other => Navigator::Object {
                node: object.node,
                review: Review::Unset,
            },
        };
    }

    /// To focus: the navigator is the committed focus, with `review`
    /// (`globalCommands.py` 1669 to 1676).
    pub(crate) fn back_to_focus(&mut self, review: Review) {
        self.now = Navigator::Focus { review };
    }

    /// The reader `run` ended: an object it kept is no longer held, and a
    /// range it kept in the focus is dropped. NVDA keeps a dead object,
    /// whose calls fail; Verbatim holds none.
    pub(super) fn ended(&mut self, run: PeerGeneration) {
        let of = |node: &IdRef<Node>| node.object().map(Object::of) == Some(run);
        match &self.now {
            Navigator::Object { node, .. } if of(node) => self.now = Navigator::Unheld,
            Navigator::Focus {
                review: Review::Text { range },
            } if of_run(range, run) => {
                self.now = Navigator::Focus {
                    review: Review::Unset,
                };
            }
            Navigator::Unheld | Navigator::Focus { .. } | Navigator::Object { .. } => {}
        }
    }

    /// Writes `review` while the navigator is the committed focus and
    /// `focus` holds the commit `of` with its node found, as NVDA's
    /// `handleCaretMove` returns for an object that is not the navigator
    /// (`review.py` 172 to 173); otherwise gives it back.
    fn review_to(
        &mut self,
        focus: &Focus,
        of: FocusGeneration,
        review: Review,
    ) -> Result<(), Review> {
        match &mut self.now {
            Navigator::Focus { review: held } if focus.found_is(of) => {
                *held = review;
                Ok(())
            }
            Navigator::Unheld | Navigator::Focus { .. } | Navigator::Object { .. } => Err(review),
        }
    }

    /// What a command finds: the navigator, with the committed focus's node
    /// when it is the focus.
    fn at(&self, focus: &Focus) -> At {
        match &self.now {
            Navigator::Unheld => At::Unheld,
            Navigator::Focus { review } => match focus.node() {
                Some(focus) => At::Focus {
                    focus,
                    review: review.clone(),
                },
                None => At::Unheld,
            },
            Navigator::Object { node, review } => At::Object {
                object: NavigatorObject { node: node.clone() },
                review: review.clone(),
            },
        }
    }

    /// Its variant as words, and the node it holds, for a test.
    #[cfg(test)]
    pub(crate) const fn test_state(&self) -> (&'static str, Option<&IdRef<Node>>) {
        match &self.now {
            Navigator::Unheld => ("unheld", None),
            Navigator::Focus {
                review: Review::Unset,
            } => ("focus", None),
            Navigator::Focus {
                review: Review::Text { .. },
            } => ("focus text", None),
            Navigator::Object {
                node,
                review: Review::Unset,
            } => ("object", Some(node)),
            Navigator::Object {
                node,
                review: Review::Text { .. },
            } => ("object text", Some(node)),
        }
    }
}

/// Whether `range` is held by the reader `run`.
fn of_run(range: &HeldRange, run: PeerGeneration) -> bool {
    let anchor = range.start().anchor();
    anchor.object().map(Object::of) == Some(run)
}

impl Core {
    /// What a navigator command finds at its first turn.
    #[must_use]
    pub fn navigator(&self) -> At {
        self.navigation.at(&self.focus)
    }

    /// The review position while the navigator is the committed focus, with
    /// the focus's node, read together from one commit.
    #[must_use]
    pub fn review(&self) -> Option<(FocusNode, Review)> {
        match self.navigation.at(&self.focus) {
            At::Focus { focus, review } => Some((focus, review)),
            At::Unheld | At::Object { .. } => None,
        }
    }
}

impl Shared {
    /// Writes the review position of the commit `of`, or drops it: a range
    /// for a commit no longer held, or while the navigator is not the focus,
    /// is logged, and a follow's `Unset` is not, as NVDA's `handleCaretMove`
    /// returns for an object no longer the navigator (`review.py` 165 to
    /// 176).
    pub(super) fn review_to(&mut self, of: FocusGeneration, review: Review) {
        let core = &mut self.core;
        match core.navigation.review_to(&core.focus, of, review) {
            Ok(()) | Err(Review::Unset) => {}
            Err(Review::Text { .. }) => self.log(Decision::NotFocused(NotKept::Review)),
        }
    }
}

impl Cx {
    /// Writes `review` as the review position of the committed focus, if
    /// `focus` names the commit held and the navigator is the focus;
    /// otherwise drops it, logging a range.
    pub fn review_to(&mut self, focus: &FocusNode, review: Review) {
        let of = focus.generation();
        self.with(true, |shared| shared.review_to(of, review));
    }

    /// The committed focus as an event's control, while `focus` names the
    /// commit held, for speech about it.
    #[must_use]
    pub fn focus_handle(&self, focus: &FocusNode) -> Option<FocusHandle> {
        let of = focus.generation();
        self.read_for(
            |core, &of| {
                let handle = core.focus.handle()?;
                (handle.generation() == of).then_some(handle)
            },
            of,
        )
    }
}

impl NavigatorObject {
    /// The object a move reached, by its node in the answer.
    #[must_use]
    pub const fn reached(node: IdRef<Node>) -> Self {
        Self { node }
    }

    /// A question about it.
    #[must_use]
    pub fn plan(&self) -> NavigatorPlan {
        NavigatorPlan {
            node: self.node.clone(),
            plan: Plan::new(),
        }
    }

    /// The committed focus `focus` as an `IsOneOf`'s candidate, when it is
    /// held by the reader that holds this object, which alone can compare
    /// the two.
    #[must_use]
    pub fn candidates_beside(&self, focus: &FocusNode) -> Option<Candidates> {
        let run = |node: &IdRef<Node>| node.object().map(Object::of);
        let same = run(&self.node).is_some() && run(&self.node) == run(focus.node());
        same.then(|| focus.candidates())
    }
}

impl FocusNode {
    /// The focus as the navigator object a command asks about, without the
    /// number of its commit, as say-all's [`FocusNode::keep`] keeps it.
    #[must_use]
    pub fn navigator_object(&self) -> NavigatorObject {
        NavigatorObject {
            node: self.node.clone(),
        }
    }

    /// The focus's node as an `IsOneOf`'s candidate, without lending it.
    #[must_use]
    pub fn candidates(&self) -> Candidates {
        Candidates::Equal(self.node.clone(), Vec::new())
    }
}

impl NavigatorPlan {
    /// Adds a step about the object: `step` is given a subject naming it, a
    /// new one for each step.
    pub fn about<S: Step>(&mut self, step: impl FnOnce(Subject) -> S) -> Handle<S> {
        let subject = Subject::from(&self.node);
        self.plan.add(step(subject))
    }

    /// Adds a step that names something else, such as an earlier step's
    /// answer.
    pub fn add<S: Step>(&mut self, step: S) -> Handle<S> {
        self.plan.add(step)
    }

    /// Adds a step that runs only when `condition` holds.
    pub fn add_if<S: Step>(
        &mut self,
        step: S,
        condition: S::Condition,
    ) -> Handle<verbatim_model::peer::step::If<S>> {
        self.plan.add_if(step, condition)
    }

    /// How a later step names the step of `handle`.
    ///
    /// # Errors
    ///
    /// [`NoPlace`] when `handle` names no step of this plan.
    pub fn place<S>(&self, handle: &Handle<S>) -> Result<StepPlace, NoPlace> {
        self.plan.place(handle)
    }

    /// What the step of `handle` answers, as a later step's subject.
    ///
    /// # Errors
    ///
    /// As [`place`](Self::place).
    pub fn result<S>(&self, handle: &Handle<S>) -> Result<Subject, NoPlace> {
        self.plan.result(handle)
    }

    /// A point of what the step of `handle` answers.
    ///
    /// # Errors
    ///
    /// As [`place`](Self::place).
    pub fn point<S>(&self, handle: &Handle<S>, of: PointOf) -> Result<Point, NoPlace> {
        self.plan.point(handle, of)
    }

    /// What it is about, and the plan, to ask with [`Cx::ask`]: a node whose
    /// reader has ended is answered "not there", unsent.
    #[must_use]
    pub fn asked(self) -> (Thing, Plan) {
        (Thing::from(&self.node), self.plan)
    }
}

// So a waiting job holds no `Cx`.
const _: () = {
    const fn sent<T: Send>() {}
    sent::<Review>();
    sent::<At>();
    sent::<NavigatorObject>();
    sent::<NavigatorPlan>();
};
