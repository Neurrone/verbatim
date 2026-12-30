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
use super::reference::NodeRef;
use super::subject::Slot;
use super::walk_answers::{
    ReaderNodeAnswer, ReaderPathAnswer, ReaderPathEnd, ReaderTested, SubtreeAnswer,
};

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

impl Probes for ReaderPathAnswer<NodeRef> {
    fn probes(&self) -> Vec<Probe> {
        match self {
            Self::Missed { .. } | Self::Msaa { .. } => Vec::new(),
            Self::Node(node) => node.probe().into_iter().collect(),
            Self::Each(ends) => {
                let nodes = ends.iter().filter_map(|end| match end {
                    Ok(ReaderPathEnd::Node(node)) => Some(node),
                    Ok(ReaderPathEnd::Missed { .. } | ReaderPathEnd::Msaa { .. }) | Err(_) => None,
                });
                nodes.filter_map(ReaderNodeAnswer::probe).collect()
            }
        }
    }
}

/// The provider probes an answer carries, said of each answer's type, so that a
/// step whose answer holds a node cannot leave them out.
pub(super) trait Probes {
    /// Them.
    fn probes(&self) -> Vec<Probe>;
}

/// Answers that hold no node.
macro_rules! no_probes {
    ($($type:ty),+ $(,)?) => {
        $(impl $crate::peer::outcome::Probes for $type {
            fn probes(&self) -> Vec<Probe> {
                Vec::new()
            }
        })+
    };
}
pub(super) use no_probes;

impl<T: Probes> Probes for Vec<T> {
    fn probes(&self) -> Vec<Probe> {
        self.iter().flat_map(Probes::probes).collect()
    }
}

impl<T: Probes> Probes for Option<T> {
    fn probes(&self) -> Vec<Probe> {
        self.iter().flat_map(Probes::probes).collect()
    }
}

impl<R: Slot> Probes for ReaderNodeAnswer<R> {
    fn probes(&self) -> Vec<Probe> {
        self.probe().into_iter().collect()
    }
}

impl Probes for ReaderTested {
    fn probes(&self) -> Vec<Probe> {
        self.node.probes()
    }
}

impl Probes for super::fields::ReaderFormattedChunks {
    fn probes(&self) -> Vec<Probe> {
        let chunks = self.chunks.iter();
        let controls = chunks.flat_map(|chunk| chunk.fields().controls());
        controls.filter_map(ReaderNodeAnswer::probe).collect()
    }
}

impl Probes for super::walk_answers::ReaderCrossingWalkAnswer {
    fn probes(&self) -> Vec<Probe> {
        let read = self.nodes.iter().filter_map(ReaderNodeAnswer::probe);
        self.probes.iter().copied().chain(read).collect()
    }
}

impl Probes for SubtreeAnswer {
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
    pub(super) fn probe(&self) -> Option<Probe> {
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
