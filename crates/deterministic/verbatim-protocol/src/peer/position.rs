//! A reader's count of its own messages to Core, kept on both ends of the
//! pipe: every message on the pipe counts, at the reader as it is sent and
//! at Core as it is stepped, whatever Core makes of it. A message
//! the reader replaced while it waited never reaches the pipe, so it is
//! never counted.

use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};

use super::message::Handled;

/// The place of a reader's message among those it sent, counted from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Position(pub NonZeroU64);

/// How many of its messages beyond the last `handled` it received a reader
/// may have on its way. The resilience phase's flood measurement will set it.
pub const WINDOW: u64 = 64;

/// One end's count of a reader's messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Counted(Handled);

impl Default for Counted {
    fn default() -> Self {
        Self(Handled::NoneYet)
    }
}

impl Counted {
    /// Counts a message on the pipe, as the reader sends it or as Core
    /// steps it: the position it gives the message.
    pub fn count(&mut self) -> Position {
        let next = match self.0 {
            Handled::NoneYet => NonZeroU64::MIN,
            Handled::Through(Position(last)) => last.saturating_add(1),
        };
        self.0 = Handled::Through(Position(next));
        Position(next)
    }

    /// How far it has counted.
    #[must_use]
    pub const fn through(self) -> Handled {
        self.0
    }

    /// How many messages lie after `handled`.
    #[must_use]
    pub const fn beyond(self, handled: Handled) -> u64 {
        const fn count(handled: Handled) -> u64 {
            match handled {
                Handled::NoneYet => 0,
                Handled::Through(Position(position)) => position.get(),
            }
        }
        count(self.0).saturating_sub(count(handled))
    }
}
