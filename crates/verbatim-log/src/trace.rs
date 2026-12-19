//! The trace a thread's lines are about
//! (`books/dev/src/reference/adr/0011-logging-and-latency.md`, "Decisions"): [`under`] runs a piece of
//! work inside a `tracing` span that holds its id, and each line written in
//! it shows the id in its head.

use std::fmt::Debug;

use tracing::error_span;
use tracing::field::{Field, Visit};
use tracing::span::Attributes;
use verbatim_model::TraceId;

/// The target of every span of [`under`], which each process's filter
/// passes at any level.
pub const SPANS: &str = "verbatim::trace";

/// The field of a span that holds its trace's id.
const TRACE: &str = "trace";

/// What a piece of work is, which names its span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanKind {
    /// A reader's callback, for one event Windows delivers.
    Event,
    /// A reader's worker or its registration thread, for one job.
    Job,
    /// A main thread, for one effect its reducer decided.
    Effect,
    /// The lines about one utterance, on the threads that play it and judge
    /// its latency.
    Speech,
    /// One utterance's synthesis.
    Synthesis,
}

/// Runs `work` as a piece of work of `kind` for `trace`, whose id each line
/// it writes on this thread shows; with no trace it opens no span.
pub fn under<R>(kind: SpanKind, trace: impl Into<Option<TraceId>>, work: impl FnOnce() -> R) -> R {
    let Some(trace) = trace.into() else {
        return work();
    };
    // A span's name is fixed where it is written.
    let span = match kind {
        SpanKind::Event => error_span!(target: SPANS, "event", trace = %trace),
        SpanKind::Job => error_span!(target: SPANS, "job", trace = %trace),
        SpanKind::Effect => error_span!(target: SPANS, "effect", trace = %trace),
        SpanKind::Speech => error_span!(target: SPANS, "speech", trace = %trace),
        SpanKind::Synthesis => error_span!(target: SPANS, "synthesis", trace = %trace),
    };
    span.in_scope(work)
}

/// The trace a new span holds; `None` for a span of another's making.
#[must_use]
pub fn trace_of(span: &Attributes<'_>) -> Option<TraceId> {
    let mut found = Found(None);
    span.record(&mut found);
    found.0
}

/// The trace among a span's fields.
struct Found(Option<TraceId>);

impl Visit for Found {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        if field.name() == TRACE {
            self.0 = format!("{value:?}").parse().ok();
        }
    }
}
