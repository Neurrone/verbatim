//! Compare mode: each step's expectations recorded beside what NVDA said.

use std::time::{Duration, Instant};

use verbatim_control::protocol::Request;

use super::{Absorbed, IDLE_ANSWER_MARGIN, Mode, SpeechCollector};
use crate::compare::CompareStep;

impl SpeechCollector {
    /// From now on this scenario runs against NVDA and asserts nothing
    /// ([`crate::compare`]). [`expect`](Self::expect),
    /// [`expect_sequence`](Self::expect_sequence) and
    /// [`expect_within`](Self::expect_within) record their texts against
    /// the step under way and wait for `AwaitIdle`'s answer, which NVDA's
    /// sink gives once NVDA has queued nothing for the quiet period, so
    /// what the scenario does next, input or not, does not run ahead of
    /// NVDA. [`expect_started`](Self::expect_started) and
    /// [`expect_queued`](Self::expect_queued) record their texts and return
    /// placeholders without waiting for the quiet period, only until NVDA
    /// has queued speech in the step, since they assert speech the next
    /// input interrupts, which follows at once, as the second press of a
    /// key pressed twice does. The assertions on endings, pauses and
    /// resumes return at once, and [`ending_of`](Self::ending_of) answers
    /// `None`. [`require_all_asserted`](Self::require_all_asserted), before
    /// every input and every action that changes what is in front, and
    /// [`expect_nothing_more`](Self::expect_nothing_more) close the step:
    /// they wait for `AwaitIdle`'s answer in the same way, unless NVDA was
    /// found quiet and the timeline has had nothing since, and record the
    /// step as a [`CompareStep`] from what the timeline holds since the
    /// step before and the texts expected. A step whose speech the next
    /// input interrupts is closed without waiting and without being
    /// recorded: it stays open, and its expectations and what NVDA queued
    /// are recorded with the next step's, as one unit with both inputs,
    /// since NVDA's speech for a rapid double press cannot be told apart
    /// press by press. [`take_until`](Self::take_until),
    /// [`take_until_idle`](Self::take_until_idle) and
    /// [`take_all_queued`](Self::take_all_queued) cannot keep their
    /// promises without Verbatim, and fail as a harness error.
    pub fn compare_mode(&mut self) {
        self.mode = Mode::Compare;
    }

    /// Whether the collector is in compare mode.
    #[must_use]
    pub fn is_comparing(&self) -> bool {
        self.mode == Mode::Compare
    }

    /// Every step compare mode has recorded, the one under way included
    /// when anything is recorded for it, closed without waiting, after
    /// absorbing what NVDA said that has arrived: for the report, once the
    /// scenario has ended, passed or failed. Empty outside compare mode.
    pub fn take_steps(&mut self) -> Vec<CompareStep> {
        if self.mode != Mode::Compare {
            return Vec::new();
        }
        self.take_remaining();
        self.record_step();
        std::mem::take(&mut self.steps.steps)
    }

    /// In compare mode, records `texts` as expected in the step under way,
    /// waits for NVDA to be quiet ([`Self::settle`]), and returns `true`;
    /// otherwise returns `false`.
    pub(super) fn record_expected<'a>(&mut self, texts: impl IntoIterator<Item = &'a str>) -> bool {
        if self.mode != Mode::Compare {
            return false;
        }
        self.steps
            .expected
            .extend(texts.into_iter().map(str::to_owned));
        self.settle();
        true
    }

    /// In compare mode, records `texts`, speech the next input interrupts,
    /// as expected in the step under way without waiting for NVDA to be
    /// quiet, which leaves the step open ([`Self::close_step`]), and
    /// returns `true`; otherwise returns `false`. It waits only until NVDA
    /// has queued speech in the step, if it has not yet: the evidence that
    /// the speech to interrupt has started, as
    /// [`expect_started`](Self::expect_started) waits for Verbatim's
    /// utterance to start playing, so the interrupting input comes when it
    /// does in a run against Verbatim, and never before NVDA has spoken.
    /// When NVDA queues nothing within the step timeout, a note says so.
    pub(super) fn record_interrupted<'a>(
        &mut self,
        texts: impl IntoIterator<Item = &'a str>,
    ) -> bool {
        if self.mode != Mode::Compare {
            return false;
        }
        self.steps
            .expected
            .extend(texts.into_iter().map(str::to_owned));
        self.steps.unsettled = true;
        let deadline = Instant::now() + self.step_timeout;
        while self.pending.is_empty() {
            if Instant::now() >= deadline {
                self.timeline.push_note(&format!(
                    "NVDA queued no speech within {:?} for the next input to interrupt",
                    self.step_timeout
                ));
                break;
            }
            if let Err(error) = self.read_by(deadline) {
                self.fail(&format!("the speech connection failed: {error}"));
            }
        }
        true
    }

    /// In compare mode, waits for NVDA to be quiet (`AwaitIdle`), reads
    /// what has arrived, and marks how many entries the timeline then
    /// held, as they were when the answer came.
    fn settle(&mut self) {
        self.await_idle(None, self.step_timeout);
        let count = self.timeline.entry_count();
        self.read_arrived();
        self.steps.settled_at = Some(count);
        self.steps.unsettled = false;
    }

    /// In compare mode, makes the next wait for NVDA's speech start its
    /// quiet period at NVDA's first entry ([`RequestSink::await_first_entry`](super::RequestSink::await_first_entry)).
    pub(crate) fn await_first_entry(&mut self) {
        self.sink.await_first_entry();
    }

    /// Closes compare mode's step under way, before an input or an action
    /// or at the end. A step whose speech the next input interrupts
    /// ([`Self::record_interrupted`]) is left open, without waiting: what
    /// it expected and what NVDA queued are recorded with the next step's,
    /// as one unit. Any other step waits for NVDA to be quiet, unless NVDA
    /// was found quiet and the timeline has had no entry since, which
    /// rules out an input or an action since, as each puts an entry on
    /// the timeline as it starts its step; then the step is recorded.
    pub(super) fn close_step(&mut self) {
        if self.mode != Mode::Compare {
            return;
        }
        if std::mem::take(&mut self.steps.unsettled) {
            self.timeline.push_note(
                "the next input or action follows at once and cuts this speech off, so the two are compared as one",
            );
        } else {
            if self.steps.settled_at != Some(self.timeline.entry_count()) {
                self.settle();
            }
            self.record_step();
        }
        self.pending.clear();
        self.pauses.clear();
    }

    /// Records compare mode's step under way from the timeline's entries
    /// since the step before and the texts expected, unless it has nothing
    /// at all to report.
    fn record_step(&mut self) {
        let comparison = &mut self.steps;
        let (entries, next) = self.timeline.step_since(comparison.from);
        let step = CompareStep::new(
            entries,
            std::mem::take(&mut comparison.expected),
            comparison.from == 0,
        );
        comparison.from = next;
        comparison.steps.extend(step);
    }

    /// Fails as a harness error in compare mode, naming `method`, which
    /// needs Verbatim's own speech to keep its promise.
    pub(super) fn refuse_in_compare_mode(&self, method: &str) {
        if self.mode == Mode::Compare {
            self.fail(&format!(
                "harness error: SpeechCollector::{method} needs Verbatim's speech and has no NVDA equivalent, so this scenario cannot be compared"
            ));
        }
    }

    /// Asks Verbatim, on this connection, to answer once it has handled
    /// the input numbered `after_input` and everything before it, and is
    /// idle, and reads every frame until the answer: every utterance
    /// queued before it is then read. `bound` bounds the wait for idleness.
    pub(super) fn await_idle(&mut self, after_input: Option<u64>, bound: Duration) {
        let id = match self.sink.send(Request::AwaitIdle {
            after_input,
            timeout_ms: u64::try_from(bound.as_millis()).unwrap_or(u64::MAX),
        }) {
            Ok(id) => id,
            Err(error) => self.fail(&format!(
                "could not ask Verbatim whether it is idle: {error}"
            )),
        };
        let deadline = Instant::now() + bound + IDLE_ANSWER_MARGIN;
        loop {
            match self.read_by(deadline) {
                Ok(Some(Absorbed::Reply { to, error })) if to == id => {
                    if let Some(error) = error {
                        self.fail(&format!("Verbatim did not become idle: {error}"));
                    }
                    break;
                }
                Ok(_) => {}
                Err(error) => self.fail(&format!("the speech connection failed: {error}")),
            }
            if Instant::now() >= deadline {
                self.fail("Verbatim did not answer whether it is idle");
            }
        }
    }
}
