//! What a replayed Core dropped or answered, counted as its own only where
//! the work that did it finished (`books/dev/src/explanation/design/replay.md`, "Where a thread's log ends"). A turn that stops at a miss drops the reducer
//! and whatever was in flight, which live Core never does, and those drops
//! say something too: an open pipe that it strayed, a reply that it was
//! abandoned. Each goes on one channel, which the shell settles after each
//! step and each effect, and at the end of a turn nothing stopped; a stop
//! discards what is left on it.

use std::sync::mpsc::{Receiver, Sender, channel};

use verbatim_core_rewrite::Answered;
use verbatim_protocol::peer::PeerGeneration;

/// One thing a value of the replayed Core's said as it went.
#[derive(Debug)]
enum Told {
    /// This launched child's open pipe was dropped undischarged.
    Stray(PeerGeneration),
    /// A reply was given this, or dropped unanswered.
    Answered(String),
}

/// What the replayed Core's pipes and replies told, and the answers of the
/// work that finished.
#[derive(Debug)]
pub(super) struct Finished {
    teller: Sender<Told>,
    /// Told since the last settling, by work that has not finished.
    told: Receiver<Told>,
    answered: Vec<String>,
}

impl Finished {
    /// Nothing told yet.
    pub(super) fn new() -> Self {
        let (teller, told) = channel();
        Self {
            teller,
            told,
            answered: Vec::new(),
        }
    }

    /// What a launched child's open pipe does, dropped undischarged.
    pub(super) fn stray(&self) -> impl Fn(PeerGeneration) + Send + Sync + use<> {
        let teller = self.teller.clone();
        move |generation| {
            // The receiver lives as long as the replay.
            let _ = teller.send(Told::Stray(generation));
        }
    }

    /// Where a reply's answer goes.
    pub(super) fn answer<T: std::fmt::Debug>(&self) -> impl Fn(Answered<T>) + Send + Sync + use<T> {
        let teller = self.teller.clone();
        move |answered| {
            // The receiver lives as long as the replay.
            let _ = teller.send(Told::Answered(format!("{answered:?}")));
        }
    }

    /// The work under way finished: its answers are Core's, and the open
    /// pipes it dropped, given here, its defects.
    #[must_use]
    pub(super) fn settle(&mut self) -> Vec<PeerGeneration> {
        let mut strayed = Vec::new();
        for told in self.told.try_iter() {
            match told {
                Told::Stray(generation) => strayed.push(generation),
                Told::Answered(answer) => self.answered.push(answer),
            }
        }
        strayed
    }

    /// The work under way stopped, and what it held was dropped by the
    /// replay: nothing told since the last settling is Core's.
    pub(super) fn discard(&self) {
        self.told.try_iter().for_each(drop);
    }

    /// The answers settled since the last call.
    pub(super) fn answered(&mut self) -> Vec<String> {
        std::mem::take(&mut self.answered)
    }
}
