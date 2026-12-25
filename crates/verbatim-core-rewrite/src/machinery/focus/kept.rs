//! A focus a job may keep across its waits: its node, its plans, and the
//! subjects they name.

use std::marker::PhantomData;

use verbatim_model::{FormatSet, TextUnit};
use verbatim_protocol::peer::batch::{Chunk, Point, PointOf, StepPlace, StepRefusal, Subject};
use verbatim_protocol::peer::plan::Prepared;
use verbatim_protocol::peer::step::{Fields, GivesNodes, ReadText, ReadTextWithFormatting, Step};
use verbatim_protocol::peer::{
    ActionNodeRef, Answers, Asks, CoreRef, Earlier, FormattedTextNodeRef, Handle, MsaaNodeRef,
    NoPlace, NodeRef, Plan, StepFailed, TextNodeRef, UiaNode,
};

use super::record::FocusNode;
use crate::features::TextControl;
use crate::machinery::thing::Thing;

pub use keeping::KeptNode;

/// A kept node and its one maker alone, so that the compiler refuses any
/// other: nothing else belongs in this module.
mod keeping {
    use super::{FocusNode, NodeRef};

    /// Say-all's node: the node of a committed focus without the number of
    /// its commit, so that no code judges the focus by it. Only
    /// [`FocusNode::keep`] makes one. It is NVDA's `self.reader.obj`
    /// (`speech/sayAll.py` 240 to 249), the object say-all reads until it
    /// stops, whatever is focused since.
    #[derive(Debug, serde::Serialize, serde::Deserialize)]
    pub struct KeptNode {
        #[serde(with = "crate::machinery::saved::held")]
        node: NodeRef,
    }

    impl FocusNode {
        /// Its node without its stamp, for say-all to read whatever is
        /// focused since.
        #[must_use]
        pub fn keep(self) -> KeptNode {
            KeptNode {
                node: self.node_ref().clone(),
            }
        }
    }

    impl KeptNode {
        /// Its node, to name in a question about it.
        pub(super) const fn node(&self) -> &NodeRef {
            &self.node
        }
    }
}

/// A question about the node a [`KeptNode`] keeps: a plan whose steps name
/// the node through [`KeptPlan::about`]. Made only by [`KeptNode::plan`].
#[derive(Debug)]
pub struct KeptPlan {
    node: NodeRef,
    plan: Plan,
}

/// A question about the focus: a plan whose steps name the focus's node
/// through [`FocusPlan::about`]. Made only by [`FocusNode::plan`].
#[derive(Debug)]
pub struct FocusPlan {
    focus: FocusNode,
    plan: Plan,
}

/// Implements the steps of a question about the focus.
macro_rules! about_focus {
    ($question:ident, $plan:ident) => {
        impl $question {
            /// Adds a step about the focus: `step` is given a subject naming
            /// its node, a new one for each step. Moving that subject into
            /// another question works against this, and no review allows it.
            pub fn about<S: Step>(
                &mut self,
                step: impl FnOnce(Subject<NodeRef>) -> S,
            ) -> Handle<S> {
                let subject = self.focus.subject();
                self.$plan.add(step(subject))
            }

            /// Adds a step about the focus's text, as [`about`](Self::about).
            ///
            /// # Errors
            ///
            /// The refusal a reader answers a text step of a node with no
            /// text a step reads ([`text_subject`]), and no step is added.
            pub fn about_text<S: Step>(
                &mut self,
                step: impl FnOnce(Subject<TextNodeRef>) -> S,
            ) -> Result<Handle<S>, StepFailed> {
                let subject = text_subject(self.focus.node_ref())?;
                Ok(self.$plan.add(step(subject)))
            }

            /// Adds a step acting on the focus, as [`about`](Self::about).
            ///
            /// # Errors
            ///
            /// The refusal a reader answers an act on a node with no action
            /// ([`action_subject`]), and no step is added.
            pub fn about_action<S: Step>(
                &mut self,
                step: impl FnOnce(Subject<ActionNodeRef>) -> S,
            ) -> Result<Handle<S>, StepFailed> {
                let subject = action_subject(self.focus.node_ref())?;
                Ok(self.$plan.add(step(subject)))
            }

            /// Adds a step that names something else, such as an earlier
            /// step's answer.
            pub fn add<S: Step>(&mut self, step: S) -> Handle<S> {
                self.$plan.add(step)
            }

            /// How a later step names the step of `handle`.
            ///
            /// # Errors
            ///
            /// [`NoPlace`] when `handle` names no step of this plan, which a
            /// job passes up as a defect.
            pub fn place<S>(&self, handle: &Handle<S>) -> Result<StepPlace, NoPlace> {
                self.$plan.place(handle)
            }

            /// What the step of `handle` answers, as a later step's subject.
            ///
            /// # Errors
            ///
            /// As `place`.
            pub fn earlier<S: GivesNodes>(
                &self,
                handle: &Handle<S>,
            ) -> Result<Earlier<S::Node>, NoPlace> {
                self.$plan.earlier(handle)
            }

            /// A point of what the step of `handle` answers.
            ///
            /// # Errors
            ///
            /// As `place`.
            pub fn point<S>(&self, handle: &Handle<S>, of: PointOf) -> Result<Point, NoPlace> {
                self.$plan.point(handle, of)
            }

            /// The focus it is about.
            #[must_use]
            pub const fn focus(&self) -> &FocusNode {
                &self.focus
            }
        }
    };
}

about_focus!(FocusPlan, plan);

/// The subject of a text step about `node`: a UI Automation element, or a
/// plain MSAA object, whose text the reader reads when it is an edit
/// control's client object, as NVDA's `Edit` gives `EditTextInfo`
/// (`NVDAObjects/window/edit.py` 1037 to 1045), and refuses as no text
/// otherwise. An `IAccessible2` object is refused as no text, as no text
/// step reads one until the `IAccessible2` text item, and a plain window,
/// which has no object, as a reader refuses any step that needs one.
///
/// # Errors
///
/// That refusal.
pub(crate) fn text_subject(node: &NodeRef) -> Result<Subject<TextNodeRef>, StepFailed> {
    match node {
        NodeRef::Uia(node) => Ok(Subject::<TextNodeRef>::from(node)),
        NodeRef::Msaa(MsaaNodeRef::Plain(node)) => Ok(Subject::<TextNodeRef>::from(node)),
        // TODO(port): `IAccessible2`'s text, the `IAccessible2` text item.
        NodeRef::Msaa(MsaaNodeRef::Ia2(_)) => Err(StepFailed::Refused(StepRefusal::NoText)),
        NodeRef::Window(_) => Err(StepFailed::Refused(StepRefusal::Unsupported)),
    }
}

/// The subject of an act on `node`: a UI Automation element or an MSAA
/// object. A plain window, which has no object, is refused as a reader
/// refuses an act on one.
///
/// # Errors
///
/// That refusal.
pub(crate) fn action_subject(node: &NodeRef) -> Result<Subject<ActionNodeRef>, StepFailed> {
    match node {
        NodeRef::Uia(node) => Ok(Subject::<CoreRef<UiaNode>>::from(node).into()),
        NodeRef::Msaa(node) => Ok(Subject::<MsaaNodeRef>::from(node).into()),
        NodeRef::Window(_) => Err(StepFailed::Refused(StepRefusal::Unsupported)),
    }
}

impl FocusNode {
    /// A question about the focus.
    #[must_use]
    pub fn plan(&self) -> FocusPlan {
        FocusPlan {
            focus: self.clone(),
            plan: Plan::new(),
        }
    }
}

/// A unit of the focus's text that is to be spoken, asked by
/// [`FocusPlan::spoken_text`].
#[derive(Debug)]
pub(crate) enum SpokenText {
    /// Of UI Automation: its controls and formatting are read with it.
    Formatted(Handle<ReadTextWithFormatting<TextControl>>),
    /// Of a classic edit control, whose messages tell of neither.
    Plain(Handle<ReadText>),
}

impl SpokenText {
    /// The unit, with the controls it is in and its formatting: one run in no
    /// control, of formatting not given, for a classic edit control.
    ///
    /// # Errors
    ///
    /// Why it has none.
    pub(crate) fn of(self, got: &mut Answers) -> Result<Chunk<Fields<TextControl>>, StepFailed> {
        Ok(match self {
            Self::Formatted(read) => got.get(read)?.chunks.into_last(),
            Self::Plain(read) => got.get(read)?.chunks.into_last().unformatted(),
        })
    }
}

impl FocusPlan {
    /// Adds the read of one `unit` of the focus's text at `at` that is to be
    /// spoken, with the `formats` the settings report. A text that is only
    /// compared is read by `ReadText`.
    ///
    /// # Errors
    ///
    /// As [`about_text`](Self::about_text).
    pub(crate) fn spoken_text(
        &mut self,
        at: Point,
        unit: TextUnit,
        formats: FormatSet,
    ) -> Result<SpokenText, StepFailed> {
        if let NodeRef::Uia(element) = self.focus.node_ref() {
            let subject = Subject::<FormattedTextNodeRef>::from(element);
            return Ok(SpokenText::Formatted(self.plan.add(
                ReadTextWithFormatting {
                    subject,
                    at,
                    unit,
                    count: 1,
                    formats,
                    char_offset: false,
                    set: PhantomData,
                },
            )));
        }
        self.about_text(|subject| ReadText {
            subject,
            at,
            unit,
            movement: None,
            count: 1,
            whole: false,
            trim: false,
            char_offset: false,
        })
        .map(SpokenText::Plain)
    }

    /// The request, the focus it is about, kept for its late result, and
    /// what it is about.
    pub(in crate::machinery) fn prepare(self) -> (Thing, FocusNode, Prepared<Answers>) {
        let about = self.focus.thing();
        (about, self.focus, self.plan.prepare())
    }
}

impl KeptNode {
    /// A question about its node.
    #[must_use]
    pub fn plan(&self) -> KeptPlan {
        KeptPlan {
            node: self.node().clone(),
            plan: Plan::new(),
        }
    }
}

impl KeptPlan {
    /// Adds a step about the node: `step` is given a subject naming it, a
    /// new one for each step.
    pub fn about<S: Step>(&mut self, step: impl FnOnce(Subject<NodeRef>) -> S) -> Handle<S> {
        let subject = Subject::<NodeRef>::from(&self.node);
        self.plan.add(step(subject))
    }

    /// Adds a step about the node's text, as [`about`](Self::about).
    ///
    /// # Errors
    ///
    /// As [`FocusPlan::about_text`].
    pub fn about_text<S: Step>(
        &mut self,
        step: impl FnOnce(Subject<TextNodeRef>) -> S,
    ) -> Result<Handle<S>, StepFailed> {
        let subject = text_subject(&self.node)?;
        Ok(self.plan.add(step(subject)))
    }

    /// Adds a step that names something else, such as an earlier step's
    /// answer.
    pub fn add<S: Step>(&mut self, step: S) -> Handle<S> {
        self.plan.add(step)
    }

    /// How a later step names the step of `handle`.
    ///
    /// # Errors
    ///
    /// [`NoPlace`] when `handle` names no step of this plan.
    pub fn place<S>(&self, handle: &Handle<S>) -> Result<StepPlace, NoPlace> {
        self.plan.place(handle)
    }

    /// A point of what the step of `handle` answers.
    ///
    /// # Errors
    ///
    /// As [`place`](Self::place).
    pub fn point<S>(&self, handle: &Handle<S>, of: PointOf) -> Result<Point, NoPlace> {
        self.plan.point(handle, of)
    }

    /// What it is about, and the plan, to ask with [`Cx::ask`](crate::Cx::ask): a node whose
    /// reader has ended is answered "not there", unsent.
    #[must_use]
    pub fn asked(self) -> (Thing, Plan) {
        (Thing::from(&self.node), self.plan)
    }
}
