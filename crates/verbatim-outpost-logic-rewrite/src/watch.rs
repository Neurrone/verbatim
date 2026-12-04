//! When a caret key's effect is looked for: at once, then at intervals, and
//! soon after an event of the text (`docs/parity/text.md`).

use verbatim_model::peer::Time;
use verbatim_model::peer::batch::CaretWait;
use verbatim_reader_rules_rewrite::worker::Look;

/// How long after the key an event of the text is its effect.
const EVENT_US: u64 = 60_000;

/// How long after the key the word at the caret is compared.
const WORD_US: u64 = 30_000;

/// A watch for a key's effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Watch {
    passed_at: Time,
    poll_us: u64,
    ends: Time,
    events: bool,
    word: bool,
    /// When it looks next.
    pub(crate) next: Time,
    /// Whether an event brought that look forward.
    brought: bool,
}

const fn after(time: Time, by: u64) -> Time {
    Time(time.0.saturating_add(by))
}

impl Watch {
    /// A watch that looks at once.
    pub(crate) fn new(wait: &CaretWait, now: Time) -> Self {
        Self {
            passed_at: wait.passed_at,
            poll_us: u64::from(wait.poll_us),
            ends: after(wait.passed_at, u64::from(wait.bound_us)),
            events: wait.events,
            word: wait.effect.unit,
            next: now,
            brought: false,
        }
    }

    /// The look due now, after which the next is an interval on, or the
    /// last.
    pub(crate) fn look(&mut self, now: Time) -> Look {
        let word = self.word && (self.brought || now >= after(self.passed_at, WORD_US));
        let last = now >= self.ends;
        self.brought = false;
        self.next = after(now, self.poll_us).min(self.ends).max(now);
        Look { word, last }
    }

    /// Takes an event of the text: one soon after the key brings the next
    /// look forward.
    pub(crate) fn heard(&mut self, at: Time) {
        if self.events && at >= self.passed_at && at <= after(self.passed_at, EVENT_US) {
            self.brought = true;
            self.next = at;
        }
    }
}
