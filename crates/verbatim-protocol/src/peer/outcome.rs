//! What a batch answers: each step's outcome, and the provider probes its
//! answers carry.

use serde::{Deserialize, Serialize};
use verbatim_model::objects::Probe;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_names_ids::NamesIds;
use verbatim_windows_calls::failure::AppFailure;

use super::batch::{Done, StepRefusal};
use super::failure::Failure;
use super::ids::names_no_ids;
use super::subject::Slot;
use super::walk_answers::{ReaderNodeAnswer, ReaderPathAnswer, SubtreeAnswer};

/// What a step found not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Missing {
    /// An object named by a reference, that the reader does not have or that
    /// is of another sort.
    Id,
    /// The object its subject names by no id, or the caret of a text that has
    /// none.
    Object,
}

/// One step's outcome.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum StepOutcome {
    /// Its answer.
    Done(Done),
    /// Refused.
    Refused(StepRefusal),
    /// What it names is not there.
    NotThere(Missing),
    /// It failed, so.
    Failed(Failure),
    /// Not run, since its condition does not hold or tests a step that has no
    /// answer.
    Skipped,
}

/// A batch's result: each step's outcome.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct Results {
    /// The outcomes, in the steps' order.
    pub steps: Vec<StepOutcome>,
}

impl Results {
    /// Every provider probe its steps made, for Core to write as its
    /// verdicts as the answer arrives: each walk's, and each read of
    /// [`PropertyId::UiaProvider`].
    #[must_use]
    pub fn probes(&self) -> Vec<Probe> {
        let done = self.steps.iter().filter_map(|step| match step {
            StepOutcome::Done(done) => Some(done),
            StepOutcome::Refused(_)
            | StepOutcome::NotThere(_)
            | StepOutcome::Failed(_)
            | StepOutcome::Skipped => None,
        });
        done.flat_map(Done::probes).collect()
    }
}

impl Done {
    /// The provider probes this answer carries.
    fn probes(&self) -> Vec<Probe> {
        match self {
            Self::Read(read) => read.probe().into_iter().collect(),
            Self::Test(tested) => tested.node.probe().into_iter().collect(),
            Self::IsOneOf(_)
            | Self::Activate(_)
            | Self::TakeFocus(())
            | Self::Caret(_)
            | Self::ReadText(_)
            | Self::ReadRange(_)
            | Self::CompareSelection(_)
            | Self::Select(_)
            | Self::Locate(_)
            | Self::MoveBySentence(_)
            | Self::Visible(_)
            | Self::Move(_)
            | Self::FindText(_)
            | Self::ReadColours(_)
            | Self::ComparePoints(_)
            | Self::PathFrom(ReaderPathAnswer::Missed { .. } | ReaderPathAnswer::Msaa { .. }) => {
                Vec::new()
            }
            Self::PathFrom(ReaderPathAnswer::Node(node)) => node.probe().into_iter().collect(),
            Self::UiaControllerFor(nodes) => {
                nodes.iter().filter_map(ReaderNodeAnswer::probe).collect()
            }
            Self::ReadTextWithFormatting(read) => {
                let chunks = read.chunks.iter();
                let controls = chunks.flat_map(|chunk| chunk.fields().controls());
                controls.filter_map(ReaderNodeAnswer::probe).collect()
            }
            Self::Ancestors(walked) => {
                let read = walked.nodes.iter().filter_map(ReaderNodeAnswer::probe);
                walked.probes.iter().copied().chain(read).collect()
            }
            Self::Subtree(walked) | Self::Resume(walked) => walked.probes(),
        }
    }
}

impl SubtreeAnswer {
    /// The provider probes this answer carries.
    fn probes(&self) -> Vec<Probe> {
        match self {
            Self::Tree(tree) => {
                let read = tree.nodes.iter().filter_map(|each| each.node.probe());
                tree.probes.iter().copied().chain(read).collect()
            }
            Self::Uia(tree) => {
                let nodes = tree.nodes.iter();
                nodes.filter_map(|each| each.node.probe()).collect()
            }
        }
    }
}

impl<R: Slot> ReaderNodeAnswer<R> {
    /// Its read of [`PropertyId::UiaProvider`], when it made one.
    fn probe(&self) -> Option<Probe> {
        // A value of another kind, or a failed read, is malformed, which the
        // read's own parse refuses for the job that asked it; it holds no
        // probe to write.
        match &self.values.answer(PropertyId::UiaProvider)?.value {
            Ok(Some(PropertyValue::Probe(probe))) => Some(*probe),
            Ok(Some(_) | None)
            | Err(AppFailure::TimedOut | AppFailure::Unreadable | AppFailure::Code(_)) => None,
        }
    }
}

names_no_ids!(Missing, StepRefusal);
