//! The log lines a test's code writes.
//!
//! While one subscriber alone lives, `tracing` asks a call's first caller's
//! own subscriber whether the call is wanted, and keeps the answer for every
//! thread: "never", when that caller is another test's thread, which has
//! none. [`logged`] keeps a second subscriber alive for good, so that
//! `tracing` asks them all.
//!
//! The limit: a thread with no subscriber may find one alone alive, and
//! store its "never" only after [`logged`] has made the second. That call
//! then writes no line until another subscriber is made. It takes another
//! thread's first use of the same call at the moment of the process's first
//! [`logged`]. Nothing here can wait for that thread: `tracing` lists a call
//! only once its answer is stored.
//!
//! Tier: tool; a dev-dependency only. `logged(work)` answers what the closure returned and each `Line` it logged on that thread. A test takes its lines here, never with a subscriber of its own. `verbatim-process-record` tests the form of a line through the product's own subscriber instead.

#![cfg_attr(test, allow(clippy::wildcard_enum_match_arm))]
// A test-only crate, which may panic as test code does.
#![allow(clippy::expect_used, clippy::missing_panics_doc)]

use std::fmt::Debug;
use std::num::NonZeroU64;
use std::sync::{Arc, LazyLock, Mutex};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Dispatch, Event, Metadata, Subscriber};
use verbatim_log::LineKind;
use verbatim_model::TraceId;

/// A line as it was logged.
#[derive(Debug, PartialEq, Eq)]
pub struct Line {
    /// What it says happened.
    pub kind: LineKind,
    /// Its category's word.
    pub category: String,
    /// Its text, without its fields.
    pub message: String,
    /// Each field's name and value, in order.
    pub fields: Vec<(&'static str, String)>,
    /// The trace of the innermost span it was logged in that has one
    /// (`verbatim_log::under`).
    pub trace: Option<TraceId>,
}

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        let value = format!("{value:?}");
        if field.name() == "message" {
            self.message = value;
        } else {
            self.fields.push((field.name(), value));
        }
    }
}

/// Keeps each line, with its trace.
#[derive(Default)]
struct Lines(Mutex<Kept>);

/// What [`Lines`] keeps.
#[derive(Default)]
struct Kept {
    lines: Vec<Line>,
    /// The trace of each span made, by the span's id, from 1.
    spans: Vec<Option<TraceId>>,
    /// The spans entered and not yet left, innermost last, all on the thread
    /// of [`logged`], whose subscriber no other thread's lines reach.
    entered: Vec<Id>,
}

impl Kept {
    /// The trace of a line logged now.
    fn trace(&self) -> Option<TraceId> {
        self.entered.iter().rev().find_map(|span| {
            let place = usize::try_from(span.into_u64()).ok()?.checked_sub(1)?;
            *self.spans.get(place)?
        })
    }
}

impl Subscriber for Lines {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, span: &Attributes<'_>) -> Id {
        let mut kept = self.0.lock().expect("the lines");
        kept.spans.push(verbatim_log::trace_of(span));
        let count = u64::try_from(kept.spans.len()).ok();
        Id::from_non_zero_u64(count.and_then(NonZeroU64::new).expect("a span's id"))
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn event(&self, event: &Event<'_>) {
        let (kind, category) = LineKind::of(event.metadata());
        let mut kept = self.0.lock().expect("the lines");
        let trace = kept.trace();
        let mut line = Line {
            kind,
            category: category.to_owned(),
            message: String::new(),
            fields: Vec::new(),
            trace,
        };
        event.record(&mut line);
        kept.lines.push(line);
    }
    fn enter(&self, span: &Id) {
        let mut kept = self.0.lock().expect("the lines");
        kept.entered.push(span.clone());
    }
    fn exit(&self, span: &Id) {
        let mut kept = self.0.lock().expect("the lines");
        if let Some(at) = kept.entered.iter().rposition(|one| one == span) {
            kept.entered.remove(at);
        }
    }
}

/// The second subscriber, which always lives and is no thread's.
static ANOTHER: LazyLock<Dispatch> = LazyLock::new(|| Dispatch::new(Lines::default()));

/// Runs `work`, and answers what it returns and the lines it logs on this
/// thread, in order.
pub fn logged<T>(work: impl FnOnce() -> T) -> (T, Vec<Line>) {
    LazyLock::force(&ANOTHER);
    let lines = Arc::new(Lines::default());
    let got = tracing::subscriber::with_default(Arc::clone(&lines), work);
    let lines = std::mem::take(&mut lines.0.lock().expect("the lines").lines);
    (got, lines)
}

/// The kind of each of `lines`, for a test that checks no more.
#[must_use]
pub fn kinds(lines: &[Line]) -> Vec<LineKind> {
    lines.iter().map(|line| line.kind).collect()
}

#[cfg(test)]
mod tests {
    use verbatim_log::{Category, LineKind, SpanKind, under};
    use verbatim_model::{Origin, TraceIds};

    use super::{Line, logged};

    /// Each part of a line is read. That a call another thread made first is
    /// taken is tested in `verbatim-core-shell` (`src/tests.rs`), since this
    /// crate, on a reducer's tests' path, may start no thread.
    #[test]
    fn each_part_of_a_line_is_read() {
        let (got, lines) = logged(|| {
            verbatim_log::defect!(Category::Uia, code = 5, what = %"a", "a line");
            7
        });
        assert_eq!(got, 7);
        let line = Line {
            kind: LineKind::Defect,
            category: "uia".to_owned(),
            message: "a line".to_owned(),
            fields: vec![("code", "5".to_owned()), ("what", "a".to_owned())],
            trace: None,
        };
        assert_eq!(lines, [line]);
    }

    /// A line has the trace of the innermost span it is logged in.
    #[test]
    fn a_line_has_its_innermost_spans_trace() {
        let mut ids = TraceIds::new(Origin::Nvda);
        let (outer, inner) = (ids.next(), ids.next());
        let line = || verbatim_log::info!(Category::General, "a line");
        let ((), lines) = logged(|| {
            under(SpanKind::Job, outer, || {
                under(SpanKind::Effect, inner, line);
                line();
            });
            line();
        });
        let traces: Vec<_> = lines.iter().map(|line| line.trace).collect();
        assert_eq!(traces, [Some(inner), Some(outer), None]);
    }
}
