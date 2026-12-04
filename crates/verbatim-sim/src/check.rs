//! What every run is checked by
//! (`docs/design/rewrite/design.md`, "Invariants, checked every run"), and
//! the ways a peer can be made to break it.

use std::fmt;

/// A rule a run keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Once all is quiet, a peer has open exactly the requests Core awaits.
    SameRequests,
    /// A request ends once.
    OneEnding,
    /// No request outlives its due time.
    DueTimes,
    /// Every utterance ends once.
    Utterances,
    /// A cause aborts only the stages that declare it.
    Aborts,
    /// Core asks by the protocol's rules, and a reader keeps every id Core's
    /// records name.
    Protocol,
    /// What a job just read is there for it to name.
    Named,
    /// A reader keeps nothing else once Core has stepped it.
    Released,
    /// Once all is quiet, a reader keeps what Core's records name alone, at
    /// most [`MOST_KEPT`] objects however long the run.
    Leaks,
    /// Core is woken when a timer is due, and at no other time.
    Wakes,
    /// No reader waits on its window for ever.
    Windows,
    /// The queue drains once all is quiet.
    Drains,
    /// Core's messages and its jobs have no defect.
    Defects,
    /// No job acts on what changed since it read it.
    Carried,
    /// The same choices give the same run.
    Determinism,
}

/// The most objects Core's records name: the probe's record keeps a node and
/// a token, and its request names a node.
pub const MOST_KEPT: usize = 3;

/// A rule a run broke, and how.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Broken {
    /// The rule.
    pub rule: Rule,
    /// How.
    pub how: String,
}

impl Broken {
    pub(crate) fn new(rule: Rule, how: impl Into<String>) -> Self {
        let how = how.into();
        Self { rule, how }
    }
}

impl fmt::Display for Broken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?}: {}", self.rule, self.how)
    }
}

/// A peer's deliberate mistake, or the shell's, by which a test sees a rule
/// broken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrong {
    /// It ignores a cancel.
    KeepsCancelled,
    /// It answers a batch twice.
    AnswersTwice,
    /// It never ends an utterance.
    LosesUtterances,
    /// It ends an utterance twice.
    EndsUtterancesTwice,
    /// It answers that Core aborted the read.
    SaysAborted,
    /// It releases what Core names.
    ReleasesAll,
    /// It releases nothing.
    ReleasesNothing,
    /// It keeps what it found for a cancelled batch.
    KeepsUnsent,
    /// It counts messages it never sent.
    Miscounts,
    /// It answers with an id it does not bring.
    Malformed,
    /// The shell wakes Core early.
    WakesEarly,
    /// The shell never wakes Core.
    NeverWakes,
    /// The shell wakes Core late.
    WakesLate,
    /// The shell never finishes blocking work.
    LosesWork,
}
