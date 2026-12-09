//! What the keyboard hook tells Core of a key, once it has decided the key
//! and carried out its effect on speech: the rewrite's report, which Core
//! resolves against its own records as it takes it
//! (`books/dev/src/reference/crates/verbatim-input-windows.md`, "Core's
//! ports").

use verbatim_model::KeySeq;

use crate::KeyEvent;
use crate::state::{Act, Decision, Verdict};

/// What the hook tells Core, in the order it decided keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromHook {
    /// A key transition Core takes something from.
    Key(HookedKey),
    /// An end-to-end harness's numbered key stroke has been decided
    /// (`crate::harness`): everything it caused was told before this.
    Handled(u64),
}

/// A key transition the hook decided, with its number and its time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookedKey {
    key: KeySeq,
    at_us: u64,
    event: KeyEvent,
    decision: Decision,
}

impl HookedKey {
    /// The transition `event`, numbered `key` (a press's own number, a
    /// release its press's), decided at `at_us` on the run's clock as
    /// `decision` says, when Core takes something from it: a press that
    /// does something to speech or is not swallowed alone, a transition
    /// deferred behind a held key, or a gesture with a mask. Any other,
    /// an ordinary release, is told nothing, so that it wakes no thread.
    #[must_use]
    pub fn for_core(key: KeySeq, at_us: u64, event: KeyEvent, decision: Decision) -> Option<Self> {
        let hooked = Self {
            key,
            at_us,
            event,
            decision,
        };
        let deferred = matches!(hooked.decision.verdict(), Verdict::Defer(_));
        let masked = matches!(hooked.decision.act, Act::Gesture { mask: Some(_), .. });
        (hooked.reaches_core() || deferred || masked).then_some(hooked)
    }

    /// Whether its press reaches Core as a press: every press that does
    /// something to speech, so that say-all stops at its cut, and every
    /// other but one swallowed with no gesture, the Verbatim modifier's own.
    #[must_use]
    pub fn reaches_core(&self) -> bool {
        let named = self.decision.emitted().or(self.decision.observed());
        let swallowed = self.decision.verdict() == Verdict::Swallow && named.is_none();
        self.event.pressed && (!swallowed || self.decision.speech.is_some())
    }

    /// Its number.
    #[must_use]
    pub const fn key(&self) -> KeySeq {
        self.key
    }

    /// When the hook decided it, in microseconds on the run's clock.
    #[must_use]
    pub const fn at_us(&self) -> u64 {
        self.at_us
    }

    /// The transition.
    #[must_use]
    pub const fn event(&self) -> KeyEvent {
        self.event
    }

    /// What the hook decided.
    #[must_use]
    pub const fn decision(&self) -> &Decision {
        &self.decision
    }
}
