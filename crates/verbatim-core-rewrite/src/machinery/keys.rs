//! The key line: the keys the keyboard hook held or deferred that Core has
//! yet to send, in the hook's order (`docs/design/rewrite/design.md`, "What
//! Core may ask"). It is the driver's own, written as keys arrive, as a job
//! lets its key go, and as a held key's time runs out.

use std::collections::VecDeque;
use std::sync::mpsc::Sender;
use std::time::Duration;

use verbatim_model::KeySeq;
use verbatim_model::peer::Time;
use verbatim_model::stroke::{HeldStroke, SentTransition, Stroke};
use verbatim_names_ids::{NamesIds, NamesPlaces};

use super::ids::NotSend;
use super::tickets::{Drops, Due, Notice};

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

/// A key the hook held back, which its press's job owns. Dropping it sends
/// the key, unless it was dropped or sent already.
#[derive(Debug, NamesPlaces)]
pub struct HeldKey {
    key: KeySeq,
    drops: Drops,
}

impl HeldKey {
    pub(super) const fn new(key: KeySeq, drops: Sender<Notice>) -> Self {
        Self {
            key,
            drops: Drops(drops),
        }
    }

    /// Its number, by which its job asks what became of it.
    #[must_use]
    pub const fn number(&self) -> KeySeq {
        self.key
    }
}

impl Drop for HeldKey {
    fn drop(&mut self) {
        // With the driver gone there is nothing left to send it.
        let _ = self.drops.0.send(Notice::Key(self.key));
    }
}

/// What became of a held key while its job waited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyState {
    /// It is still to be sent.
    Held,
    /// It was sent.
    Sent,
    /// It will never be sent.
    Dropped,
}

/// One place in the line.
#[derive(Debug, NamesIds)]
enum InLine {
    /// A held key, which holds the line until it is let go or released.
    Held {
        key: KeySeq,
        stroke: HeldStroke,
        release: Due,
    },
    /// A held key let go behind another that holds the line.
    Passed(HeldStroke),
    /// A held key that will never be sent. It holds nothing, and stays for
    /// its job to find until the job lets it go.
    Dropped(KeySeq),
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
    /// What became of the held key `key`, whose job still owns it. The job
    /// asks again after a wait, since its time may have run out meanwhile.
    #[must_use]
    pub fn state(&self, key: KeySeq) -> KeyState {
        let found = self.line.iter().find_map(|place| match place {
            InLine::Held { key: held, .. } if *held == key => Some(KeyState::Held),
            InLine::Dropped(dropped) if *dropped == key => Some(KeyState::Dropped),
            _ => None,
        });
        // A sent key has left the line.
        found.unwrap_or(KeyState::Sent)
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

    /// The running job passes `key`, and with it every held key ahead, each
    /// a paused job's; what may go now, up to the next held key.
    pub(super) fn pass(&mut self, key: KeySeq) -> Vec<SentTransition> {
        if self.state(key) == KeyState::Held {
            self.release(|held| held <= key);
        }
        self.let_go(key)
    }

    /// The job of `key` let it go, or its time ran out; what may go now.
    pub(super) fn let_go(&mut self, key: KeySeq) -> Vec<SentTransition> {
        self.line
            .retain(|place| !matches!(place, InLine::Dropped(dropped) if *dropped == key));
        self.release(|held| held == key);
        self.ready()
    }

    /// Lets the held keys that `which` names be sent.
    fn release(&mut self, which: impl Fn(KeySeq) -> bool) {
        for place in &mut self.line {
            if let InLine::Held { key, stroke, .. } = place
                && which(*key)
            {
                *place = InLine::Passed(stroke.clone());
            }
        }
    }

    /// Drops every key not yet sent.
    pub(super) fn reset(&mut self) {
        self.line.retain_mut(|place| {
            if let InLine::Held { key, .. } = place {
                *place = InLine::Dropped(*key);
            }
            matches!(place, InLine::Dropped(_))
        });
    }

    /// Takes what no held key is ahead of.
    fn ready(&mut self) -> Vec<SentTransition> {
        let mut sent = Vec::new();
        let mut held = false;
        for place in std::mem::take(&mut self.line) {
            held |= matches!(place, InLine::Held { .. });
            match place {
                InLine::Passed(stroke) if !held => sent.push(SentTransition::Held(stroke)),
                InLine::Deferred { stroke, pressed } if !held => {
                    sent.push(SentTransition::Deferred { stroke, pressed });
                }
                place => self.line.push_back(place),
            }
        }
        sent
    }
}
