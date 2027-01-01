//! Say-all's record: the
//! node it reads, NVDA's `self.reader.obj`, its reader position, and the
//! tickets of its utterances not yet spoken, inside the state that awaits
//! them, so that leaving it drops them (`speech/sayAll.py` 217 to 446).
//! Its reading and its commands come with the feature; this is what they
//! stand on.

use std::collections::BTreeMap;

use verbatim_model::UtteranceId;

use crate::core::NotSend;
use crate::machinery::commands_and_events::commands::{SayAllAtPress, SayAllMode};
use crate::machinery::control::KeptNode;
use crate::machinery::jobs::tickets::Ticket;
use crate::machinery::text::HeldRange;

/// Say-all's record.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct SayAll {
    state: State,
    _not_send: NotSend,
}

/// Say-all's lifecycle.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
enum State {
    /// It does not read.
    #[default]
    Idle,
    /// It reads `node` in `mode`, from `reader`, with its utterances not yet
    /// spoken, each by its number.
    Running {
        mode: SayAllMode,
        node: KeptNode,
        /// Read by say-all's reading, built next, and saved with Core.
        reader: HeldRange,
        spoken: BTreeMap<UtteranceId, Ticket>,
    },
    /// It has read the last unit, and waits for the utterances not yet
    /// spoken.
    Finishing {
        mode: SayAllMode,
        node: KeptNode,
        spoken: BTreeMap<UtteranceId, Ticket>,
    },
}

impl SayAll {
    /// It starts to read `node` in `mode` from `reader`, in place of any run,
    /// whose tickets it drops.
    pub fn start(&mut self, mode: SayAllMode, node: KeptNode, reader: HeldRange) {
        self.state = State::Running {
            mode,
            node,
            reader,
            spoken: BTreeMap::new(),
        };
    }

    /// Keeps the ticket of `utterance` while it runs; otherwise
    /// the ticket is dropped.
    pub fn keep(&mut self, utterance: UtteranceId, ticket: Ticket) {
        if let State::Running { spoken, .. } = &mut self.state {
            spoken.insert(utterance, ticket);
        }
    }

    /// It has read the last unit (NVDA's delta of 0, `speech/sayAll.py` 272
    /// to 280): it waits for the utterances not yet spoken, or is done when
    /// there are none.
    pub fn finish(&mut self) {
        self.state = match std::mem::take(&mut self.state) {
            State::Running {
                mode, node, spoken, ..
            } if !spoken.is_empty() => State::Finishing { mode, node, spoken },
            State::Running { .. } | State::Idle => State::Idle,
            finishing @ State::Finishing { .. } => finishing,
        };
    }

    /// It stops, NVDA's `SayAllHandler.stop`, and drops its node and every
    /// ticket.
    pub fn stop(&mut self) {
        self.state = State::Idle;
    }

    /// The node it reads, while it runs or finishes.
    #[must_use]
    pub const fn node(&self) -> Option<&KeptNode> {
        match &self.state {
            State::Running { node, .. } | State::Finishing { node, .. } => Some(node),
            State::Idle => None,
        }
    }

    /// Whether it reads, and in which mode, NVDA's `isRunning`: also while
    /// it finishes.
    #[must_use]
    pub const fn reads(&self) -> SayAllAtPress {
        match &self.state {
            State::Running { mode, .. } | State::Finishing { mode, .. } => {
                SayAllAtPress::Running(*mode)
            }
            State::Idle => SayAllAtPress::NotRunning,
        }
    }

    /// How many of its utterances it awaits.
    #[must_use]
    pub fn awaited(&self) -> usize {
        match &self.state {
            State::Running { spoken, .. } | State::Finishing { spoken, .. } => spoken.len(),
            State::Idle => 0,
        }
    }
}
