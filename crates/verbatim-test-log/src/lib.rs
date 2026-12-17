//! The log lines a test's code writes
//! (`books/dev/src/reference/crates/verbatim-test-log.md`).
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

// A test-only crate, which may panic as test code does
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(clippy::expect_used, clippy::missing_panics_doc)]

use std::fmt::Debug;
use std::sync::{Arc, LazyLock, Mutex};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Dispatch, Event, Metadata, Subscriber};
use verbatim_log::LineKind;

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

/// Keeps each line.
#[derive(Default)]
struct Lines(Mutex<Vec<Line>>);

impl Subscriber for Lines {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn event(&self, event: &Event<'_>) {
        let (kind, category) = LineKind::of(event.metadata());
        let mut line = Line {
            kind,
            category: category.to_owned(),
            message: String::new(),
            fields: Vec::new(),
        };
        event.record(&mut line);
        self.0.lock().expect("the lines").push(line);
    }
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}

/// The second subscriber, which always lives and is no thread's.
static ANOTHER: LazyLock<Dispatch> = LazyLock::new(|| Dispatch::new(Lines::default()));

/// Runs `work`, and answers what it returns and the lines it logs on this
/// thread, in order.
pub fn logged<T>(work: impl FnOnce() -> T) -> (T, Vec<Line>) {
    LazyLock::force(&ANOTHER);
    let lines = Arc::new(Lines::default());
    let got = tracing::subscriber::with_default(Arc::clone(&lines), work);
    let lines = std::mem::take(&mut *lines.0.lock().expect("the lines"));
    (got, lines)
}

/// The kind of each of `lines`, for a test that checks no more.
#[must_use]
pub fn kinds(lines: &[Line]) -> Vec<LineKind> {
    lines.iter().map(|line| line.kind).collect()
}

#[cfg(test)]
mod tests {
    use verbatim_log::{Category, LineKind};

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
        };
        assert_eq!(lines, [line]);
    }
}
