//! A reader's count of its own messages to Core, kept on both ends of the
//! pipe by one table, [`Fate::counts`].

use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};

use super::message::Handled;

/// The place of a reader's message among those it sent, counted from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Position(pub NonZeroU64);

/// How many of its messages beyond the last `handled` it received a reader
/// may have on its way. Set by the flood measurement of the product phase.
pub const WINDOW: u64 = 64;

/// What became of a reader's message, on either end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fate {
    /// The reader wrote it to its pipe.
    Sent,
    /// The reader replaced it, still waiting, by a newer one of its key.
    Coalesced,
    /// Core took it.
    Stepped,
    /// Core took it, and no longer awaits its request.
    Late,
    /// Core could not parse it.
    Refused,
}

impl Fate {
    /// Every fate.
    pub const ALL: [Self; 5] = [
        Self::Sent,
        Self::Coalesced,
        Self::Stepped,
        Self::Late,
        Self::Refused,
    ];

    /// Whether the message has a position at the end that gave it this
    /// fate. A message counts once it is on the pipe, and every message on
    /// the pipe counts, whatever Core makes of it.
    #[must_use]
    pub const fn counts(self) -> bool {
        match self {
            Self::Sent | Self::Stepped | Self::Late | Self::Refused => true,
            Self::Coalesced => false,
        }
    }
}

/// One end's count of a reader's messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counted(Handled);

impl Default for Counted {
    fn default() -> Self {
        Self(Handled::NoneYet)
    }
}

impl Counted {
    /// Counts a message by its `fate`.
    pub fn count(&mut self, fate: Fate) {
        if fate.counts() {
            let next = match self.0 {
                Handled::NoneYet => NonZeroU64::MIN,
                Handled::Through(Position(last)) => last.saturating_add(1),
            };
            self.0 = Handled::Through(Position(next));
        }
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

crate::names_no_ids!(Counted, Handled);
