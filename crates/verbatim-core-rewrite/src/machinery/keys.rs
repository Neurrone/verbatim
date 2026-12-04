//! The key line: the keys the keyboard hook held or deferred that Core has
//! yet to send, in the hook's order (`docs/design/rewrite/design.md`, "What
//! Core may ask"). It is the driver's own, written as keys arrive, as a job
//! passes one, and as a held key's time runs out.

use std::collections::VecDeque;
use std::time::Duration;

use verbatim_model::KeySeq;
use verbatim_model::peer::Time;
use verbatim_model::stroke::{HeldStroke, SentTransition, Stroke};
use verbatim_names_ids::NamesIds;

use super::ids::NotSend;
use super::tickets::Due;

/// How long after its press a held key is sent if no job has passed it, so
/// the keyboard stays alive.
pub(super) const RELEASE_AFTER: Duration = Duration::from_millis(150);

/// A key press, as the keyboard hook reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Press {
    /// Its number.
    pub(super) key: KeySeq,
    /// The stroke the hook held back, if it did.
    pub(super) held: Option<HeldStroke>,
    /// When the hook saw it.
    pub(super) at: Time,
}

impl Press {
    /// The press numbered `key`, which the hook saw at `at`, with the stroke
    /// it held back, if it did.
    #[must_use]
    pub const fn new(key: KeySeq, held: Option<HeldStroke>, at: Time) -> Self {
        Self { key, held, at }
    }
}

/// One place in the line.
#[derive(Debug, NamesIds)]
enum InLine {
    /// A held key, which holds the line until it is passed or released.
    Held {
        key: KeySeq,
        stroke: HeldStroke,
        release: Due,
    },
    /// A held key passed behind another that holds the line.
    Passed(HeldStroke),
    /// A key that came behind a held one.
    Deferred { stroke: Stroke, pressed: bool },
}

/// The line of keys.
#[derive(Debug, Default, NamesIds)]
pub struct KeyLine {
    line: VecDeque<InLine>,
    not_send: NotSend,
}

impl KeyLine {
    /// Whether the held key `key` is still to be sent. A job asks again
    /// after a wait, since the key's time may have run out meanwhile.
    #[must_use]
    pub fn holds(&self, key: KeySeq) -> bool {
        self.line
            .iter()
            .any(|place| matches!(place, InLine::Held { key: held, .. } if *held == key))
    }

    /// The hook held `key` back, to be sent at `release` at the latest.
    pub(super) fn hold(&mut self, key: KeySeq, stroke: HeldStroke, release: Due) {
        self.line.push_back(InLine::Held {
            key,
            stroke,
            release,
        });
    }

    /// The hook deferred a key behind a held one; what may go now.
    pub(super) fn defer(&mut self, stroke: Stroke, pressed: bool) -> Vec<SentTransition> {
        self.line.push_back(InLine::Deferred { stroke, pressed });
        self.ready()
    }

    /// Passes the held key `key`; what may go now, up to the next held key
    /// not passed.
    pub(super) fn pass(&mut self, key: KeySeq) -> Vec<SentTransition> {
        for place in &mut self.line {
            if let InLine::Held {
                key: held, stroke, ..
            } = place
                && *held == key
            {
                *place = InLine::Passed(stroke.clone());
            }
        }
        self.ready()
    }

    /// Drops every key not yet sent, as the hook did with its own line.
    pub(super) fn reset(&mut self) {
        self.line.clear();
    }

    /// Takes what nothing unsent is ahead of.
    fn ready(&mut self) -> Vec<SentTransition> {
        let mut sent = Vec::new();
        while let Some(place) = self.line.pop_front() {
            match place {
                InLine::Held { .. } => {
                    self.line.push_front(place);
                    break;
                }
                InLine::Passed(stroke) => sent.push(SentTransition::Held(stroke)),
                InLine::Deferred { stroke, pressed } => {
                    sent.push(SentTransition::Deferred { stroke, pressed });
                }
            }
        }
        sent
    }
}
