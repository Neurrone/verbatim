//! A check that failed: where, why, and the report of it.

use std::fmt::Write as _;
use std::ops::Range;

use verbatim_model::{TraceId, UtteranceEnding};

use super::Utterance;
use super::expected::{Expected, Said};
use crate::timeline::Timeline;

/// A failed speech assertion: the payload a [`SpeechCollector`](super::SpeechCollector)
/// assertion unwinds with, which [`crate::registry`] reports with
/// [`FailurePoint::report`] once the run's logs are collected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeechFailure {
    /// What failed: the expected and heard sequences, and where they first
    /// differ, for a mismatch.
    pub message: String,
    /// Where it failed. Its trace is the trace of the utterance the
    /// assertion failed on, or, when it failed on none (an utterance never
    /// queued), of the newest utterance heard in the step.
    pub point: FailurePoint,
    /// Whether a wait for speech ran out: an utterance not queued, not
    /// started or not ended in time, rather than speech that differed. The
    /// run then dumps Verbatim ([`crate::registry`]).
    pub waited_out: bool,
}

/// Where a scenario failed, for its report: a failed speech assertion's
/// ([`SpeechFailure`]), or, for any other failure, the step under way
/// when it was found ([`FailurePoint::now`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailurePoint {
    /// The failing step's trace ID; `None` when the step heard nothing
    /// with one.
    pub trace: Option<TraceId>,
    /// The failing step's entries on the timeline
    /// ([`Timeline::current_step`]).
    pub step: Range<usize>,
}

impl FailurePoint {
    /// The step under way on `timeline` now, traced by its newest
    /// utterance that has a trace.
    #[must_use]
    pub fn now(timeline: &Timeline) -> Self {
        let step = timeline.current_step();
        Self {
            trace: timeline.last_trace_in(step.clone()),
            step,
        }
    }

    /// The failure as printed: `message`; `trace_lines`, every log line
    /// carrying the failing step's trace, in time order
    /// ([`crate::artifacts::failure_lines`]), or why they could not be read; and `timeline` with each earlier step on
    /// one line and the failing step in full.
    #[must_use]
    pub fn report(
        &self,
        message: &str,
        timeline: &Timeline,
        trace_lines: Result<&[String], &str>,
    ) -> String {
        let mut out = format!("{message}\n\n");
        let trace = self.trace.map_or_else(
            || {
                "the failing step's trace: none, since the step heard nothing that carries a trace ID"
                    .to_owned()
            },
            |trace| format!("the failing step's trace, {trace}"),
        );
        match trace_lines {
            Err(error) => {
                let _ = writeln!(out, "{trace}; the logs could not be read: {error}");
            }
            Ok([]) if self.trace.is_some() => {
                let _ = writeln!(out, "{trace}; no log line carries it");
            }
            Ok([]) => {
                let _ = writeln!(out, "{trace}");
            }
            Ok(lines) => {
                let _ = writeln!(
                    out,
                    "{trace}; the lines carrying it in Verbatim's log and the outposts' logs, in time order:"
                );
                for line in lines {
                    let _ = writeln!(out, "{line}");
                }
            }
        }
        let _ = write!(
            out,
            "\ntimeline, each earlier step on one line and the failing step in full:\n{}",
            timeline.render_failed_step(self.step.clone())
        );
        out
    }
}

/// Why one reading of an expected sequence, each optional utterance said
/// a given number of times, does not match the speech.
#[derive(Clone, Debug)]
pub(super) enum RuledOut {
    /// Its utterance at this index differs from the one said there.
    Differs(usize),
    /// Its utterance at `at` ended otherwise than expected, or, `None`,
    /// had not ended by the deadline.
    Ending {
        at: usize,
        ending: Option<UtteranceEnding>,
    },
    /// Its utterance at this index was not queued by the deadline.
    Missing(usize),
}

/// The expected sequence as `declared`, and the actual one, `{:?}`
/// escaped, with the index of the first utterance that differs between
/// `resolved`, the expected sequence as matched so far, each optional
/// utterance as many times as it was said, and `actual`, and, when both
/// have one there, the first character that differs in it.
pub(super) fn describe_mismatch(
    resolved: &[Expected],
    actual: &[Utterance],
    declared: &[Expected],
) -> String {
    let declared_texts: Vec<String> = declared
        .iter()
        .map(|item| match item.said {
            Said::Once => format!("{:?}", item.text),
            Said::UpTo(1) => format!("{:?} (optional)", item.text),
            Said::UpTo(times) => format!("{:?} (optional, up to {times} times)", item.text),
        })
        .collect();
    let expected_texts: Vec<&str> = resolved.iter().map(|item| item.text.as_str()).collect();
    let actual_texts: Vec<&str> = actual.iter().map(|item| item.text.as_str()).collect();
    let mut out = String::new();
    let _ = writeln!(out, "speech did not match");
    let _ = writeln!(out, "expected: [{}]", declared_texts.join(", "));
    let _ = writeln!(out, "actual:   {actual_texts:?}");
    let first = expected_texts
        .iter()
        .zip(&actual_texts)
        .position(|(want, got)| want != got);
    match first {
        Some(index) => {
            let want = expected_texts[index];
            let got = actual_texts[index];
            let character = want
                .chars()
                .zip(got.chars())
                .position(|(a, b)| a != b)
                .unwrap_or_else(|| want.chars().count().min(got.chars().count()));
            let _ = write!(
                out,
                "first difference: utterance {index}, character {character}: expected {want:?}, got {got:?}"
            );
        }
        None => {
            let _ = write!(
                out,
                "first difference: utterance {} is missing",
                actual_texts.len()
            );
        }
    }
    out
}
