//! A read whose set of properties is chosen as the program runs, as the rules of
//! extensions choose what is asked of a control: every value in an answer names
//! its own property, so the set need not be known where the answer is parsed.

use verbatim_model::property::PropertyId;

use super::sealed::Sealed;
use super::{Found, GivesNodes, ReadNode, Step, asked};
use crate::peer::batch::{self, BatchStep, Done, Malformed, Op};
use crate::peer::properties::{NodeApi, ReadSet};
use crate::peer::read::{PropertyReads, SetMismatch};
use crate::peer::reference::{Holding, NodeRef};
use crate::peer::set::{PropertySet, of_node};

/// What was read of a set chosen as the program runs. Nothing of it was checked
/// yet, so only [`Self::answers`] gives it.
#[derive(Debug)]
pub struct Chosen(PropertyReads);

impl Chosen {
    /// What a node of `api` answered of `set`, the one that was asked of it, in
    /// its order: none for a property its API has no read for.
    ///
    /// # Errors
    ///
    /// [`Malformed`] unless each of the others was answered once, with a value of
    /// its type, and nothing else was.
    pub fn answers(self, set: &[PropertyId], api: NodeApi) -> Result<PropertyReads, Malformed> {
        of_node(set, api, self.0).map_err(|_mismatch| Malformed::Properties)
    }
}

/// It names no property, since those are the step's: [`Choosing`] adds them.
impl PropertySet for Chosen {
    const PROPERTIES: &'static [PropertyId] = &[];

    fn parse(values: PropertyReads) -> Result<Self, SetMismatch> {
        Ok(Self(values))
    }

    fn of_node(_api: NodeApi, values: PropertyReads) -> Result<Self, SetMismatch> {
        Self::parse(values)
    }
}

/// The step `S` of [`Chosen`], reading a set of each node it answers.
#[derive(Debug)]
pub struct Choosing<S> {
    step: S,
    set: Vec<PropertyId>,
}

impl<S> Choosing<S> {
    /// `step`, reading `set`.
    #[must_use]
    pub const fn new(step: S, set: Vec<PropertyId>) -> Self {
        Self { step, set }
    }
}

impl<S> Sealed for Choosing<S> {}

impl GivesNodes for Choosing<ReadNode<Chosen>> {
    type Node = NodeRef;
}

impl Step for Choosing<ReadNode<Chosen>> {
    type Answer = Found<Chosen>;
    type Condition = <ReadNode<Chosen> as Step>::Condition;

    fn op(self, when: Option<Self::Condition>) -> Op {
        let Self { step, set } = self;
        let ReadNode(read) = step;
        let step = batch::Read {
            subject: read.subject,
            set: asked::<Chosen>().with(&ReadSet::<NodeRef>::of(&set)),
        };
        BatchStep { step, when }.into()
    }

    fn parse(done: Done, places: usize, by: &mut Holding<'_>) -> Result<Found<Chosen>, Malformed> {
        <ReadNode<Chosen> as Step>::parse(done, places, by)
    }
}
