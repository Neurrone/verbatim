//! The form of a line of the log, one per event: the UTC time in
//! microseconds, the process, the kind's word, what it is about and the
//! trace id in brackets, then the message and its fields. One form for
//! every process, so that their files merge by time.

use std::fmt;

use crate::LineKind;

/// What comes before a line's message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head<'a> {
    /// When it was written, such as `2026-12-17T09:52:33.590112Z`.
    pub time: &'a str,
    /// The process that wrote it, such as `outpost-7`.
    pub process: &'a str,
    /// What it says happened.
    pub kind: LineKind,
    /// A category's word, or a third-party crate's target.
    pub about: &'a str,
    /// The trace it belongs to, if it names one.
    pub trace: Option<&'a str>,
}

impl fmt::Display for Head<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            time,
            process,
            kind,
            about,
            trace,
        } = self;
        let trace = trace.unwrap_or(NO_TRACE);
        write!(f, "{time} {process} {} {about} [{trace}]", kind.word())
    }
}

/// What stands in the trace id's place in a line with none.
const NO_TRACE: &str = "-";

/// A line of the log, read back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line<'a> {
    /// What comes before its message.
    pub head: Head<'a>,
    /// Its message and fields.
    pub said: &'a str,
}

impl<'a> Line<'a> {
    /// Reads `text`, one line of a log; none for a line no call wrote,
    /// such as a panic's.
    #[must_use]
    pub fn parse(text: &'a str) -> Option<Self> {
        let mut parts = text.splitn(6, ' ');
        let (time, process, word) = (parts.next()?, parts.next()?, parts.next()?);
        let (about, trace) = (parts.next()?, parts.next()?);
        let trace = trace.strip_prefix('[')?.strip_suffix(']')?;
        Some(Self {
            head: Head {
                time,
                process,
                kind: LineKind::ALL.into_iter().find(|kind| kind.word() == word)?,
                about,
                trace: (trace != NO_TRACE).then_some(trace),
            },
            said: parts.next().unwrap_or_default(),
        })
    }
}

/// Whether `line`, one line of a log, is a panic's, which every process's hook
/// writes: `thread '<name>' panicked at <file>:<line>:<column>:` after its time.
#[must_use]
pub fn states_a_panic(line: &str) -> bool {
    Line::parse(line).is_none() && line.contains("' panicked at ")
}

/// Whether `line`, one line of a log, states a defect of Verbatim's own: a
/// [`defect!`](crate::defect!) line, or a panic's, since a panic is a defect,
/// caught or not. The end-to-end suite fails a run whose logs hold one.
#[must_use]
pub fn states_a_defect(line: &str) -> bool {
    Line::parse(line).is_some_and(|read| read.head.kind == LineKind::Defect) || states_a_panic(line)
}

#[cfg(test)]
mod tests {
    use super::{Head, Line};
    use crate::{Category, LineKind};

    /// A line of each kind is read back as it was written, with a trace
    /// and without.
    #[test]
    fn a_line_is_read_back_as_it_was_written() {
        for kind in LineKind::ALL {
            for trace in [None, Some("core-1:17")] {
                let head = Head {
                    time: "2026-12-17T09:52:33.590112Z",
                    process: "outpost-7",
                    kind,
                    about: Category::Uia.word(),
                    trace,
                };
                let text = format!("{head} a read failed why=Busy");
                let said = "a read failed why=Busy";
                assert_eq!(Line::parse(&text), Some(Line { head, said }));
            }
        }
    }

    /// A panic's line, and one in another form, are no call's.
    #[test]
    fn a_line_no_call_wrote_is_none() {
        for other in [
            "",
            "2026-12-17T09:52:33.590112Z thread 'main' panicked at src/main.rs:1:1:",
            "2026-12-17T09:52:33.590112Z  INFO verbatim: an old line",
            "2026-12-17T09:52:33.590112Z core-1 loud uia [-] no such word",
        ] {
            assert_eq!(Line::parse(other), None, "{other}");
        }
    }
}
