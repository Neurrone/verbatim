//! What every run is checked by
//! (`docs/design/rewrite/design.md`, "Invariants, checked every run"), and
//! the ways a peer can be made to break it.

use std::fmt;
use std::sync::mpsc::Sender;

use verbatim_model::{KeySeq, UtteranceId};

/// A rule a run keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Core awaits each request it sent until its peer answers or ends, or
    /// Core cancels it. Once all is quiet, the peer's side agrees.
    SameRequests,
    /// A request ends once.
    OneEnding,
    /// No request outlives its due time, or its window's hang by a second.
    DueTimes,
    /// Every utterance ends once.
    Utterances,
    /// A key reaches the program once, in the order pressed, as soon as its
    /// job lets it go and before what is asked next, and after 150 ms at the
    /// latest. Core keeps nothing of it once its job has ended.
    Keys,
    /// Whatever the record awaits wakes it.
    Woken,
    /// Every event Core took reaches its job with its element, in order,
    /// unless its reader has ended.
    Told,
    /// What waited when a job pumped has run when the job goes on.
    Pumped,
    /// Blocking work answers the job that began it.
    Work,
    /// Core gives up a wait at a check alone, once the user has left its window
    /// and the focus's.
    Left,
    /// With no faults, a read for a live window is sent and answered, unless a
    /// cause or a check ends it.
    Sent,
    /// A read ends by the causes its owner declares, as soon as one holds,
    /// and by no other.
    Aborts,
    /// Core ends no process that works, and once all is quiet only those it
    /// uses run.
    Processes,
    /// Core neither panics nor runs for ever.
    Panics,
    /// Core asks by the protocol's rules, and a reader keeps every id Core's
    /// records name.
    Protocol,
    /// What a job just read is there for it to name, and each answer about an
    /// element is about that one.
    Named,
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

/// The most objects of one reader Core's records name: the probe's record
/// keeps a node, the elements of two events and a follow of a node.
pub const MOST_KEPT: usize = 4;

/// What a job tells the simulator.
#[derive(Debug)]
pub enum Report {
    /// It found a rule broken.
    Broke(Broken),
    /// It passes its held key.
    Passes(KeySeq),
    /// The job of this key has ended, whether or not it ran.
    Ended(KeySeq),
    /// The record awaits this utterance.
    Awaits(UtteranceId),
    /// A wait about this window was given up, 0 for blocking work.
    Left(u64),
    /// A read about this window was not answered, "not responding".
    Silent(u64),
    /// Its blocking work answered this.
    Worked(Option<String>),
}

/// Where a job tells the simulator.
#[derive(Clone, Debug)]
pub struct Reports(pub(crate) Sender<Report>);

impl Reports {
    /// Tells it `report`.
    pub(crate) fn tell(&self, report: Report) {
        // With the run over there is no one to tell.
        let _ = self.0.send(report);
    }

    /// Tells it that `rule` was broken.
    pub(crate) fn broke(&self, rule: Rule, how: impl Into<String>) {
        self.tell(Report::Broke(Broken::new(rule, how)));
    }
}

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
    /// It answers a step as one of another kind.
    Malformed,
    /// Its reading worker answers for how it is.
    PingsItsWorker,
    /// The shell wakes Core early.
    WakesEarly,
    /// The shell never wakes Core.
    NeverWakes,
    /// The shell wakes Core late.
    WakesLate,
    /// The shell never finishes blocking work.
    LosesWork,
    /// The shell answers a check with what was in front at the one before.
    StaleFront,
}
