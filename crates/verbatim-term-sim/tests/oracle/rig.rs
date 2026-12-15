//! What a check found, the streams it runs on, and what a reader says.

use std::collections::BTreeSet;

use verbatim_term_sim::conformance::{Stream, history, streams};
use verbatim_term_sim::oracle::{
    Heard, Op, Reader, Reason, Size, Spoken, Violation, Withheld, observe, stream,
};
use verbatim_term_sim::{Flavor, Refused, Snapshot};

use crate::readers::{Truth, Whole};

/// A read's text as rows of `width`, padding left out.
pub(super) fn rows(snapshot: &Result<Snapshot, Refused>, width: usize) -> Vec<String> {
    let text = &snapshot.as_ref().expect("a simulated read").text;
    let text = text.strip_suffix("\r\n").unwrap_or(text);
    text.split("\r\n")
        .flat_map(|line| {
            let chars: Vec<char> = line.chars().collect();
            chars
                .chunks(width)
                .map(|row| row.iter().collect::<String>().trim_end().to_owned())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The violations of a reader over `stream` in a terminal of `size`.
pub(super) fn violations_in(
    stream: &Stream,
    size: Size,
    reader: &mut dyn Reader,
) -> Vec<Violation> {
    let mut terminal = size.terminal(Flavor::ConsoleHost);
    observe(&mut terminal, stream, reader).violations()
}

/// The violations of a reader over `stream` in a small console host.
pub(super) fn violations(stream: &Stream, reader: &mut dyn Reader) -> Vec<Violation> {
    violations_in(stream, Size::SMALL, reader)
}

/// The violations of the ground-truth reader over `stream`.
pub(super) fn truth_violations(stream: &Stream, flavor: Flavor, size: Size) -> Vec<Violation> {
    let learned = observe(&mut size.terminal(flavor), stream, &mut Whole);
    let mut truth = Truth {
        reads: learned.reads,
        at: 0,
        shown: BTreeSet::new(),
        review: None,
    };
    observe(&mut size.terminal(flavor), stream, &mut truth).violations()
}

/// The conformance corpus's terminal in the console host.
pub(super) fn corpus_size() -> Size {
    Size {
        width: 120,
        height: 30,
        history: history(Flavor::ConsoleHost),
    }
}

/// The stream of the corpus named `name`.
pub(super) fn corpus_stream(name: &str) -> Stream {
    streams()
        .into_iter()
        .find_map(|(found, stream)| (found == name).then_some(stream))
        .expect("the stream is in the corpus")
}

/// Five lines on the five-row screen, then two more, which scroll the
/// screen up two rows.
pub(super) fn scroll() -> Stream {
    stream(&[
        (Op::Write("a\r\nb\r\nc\r\nd\r\ne"), true),
        (Op::Write("\r\nf\r\n"), true),
    ])
}

/// A footer on the screen's last row, drawn with the cursor saved and
/// restored, below the scroll region the output scrolls in; it shows "dog"
/// before the program prints "dog" as output, and then "eel".
pub(super) fn footer() -> Stream {
    stream(&[
        (Op::Region { top: 1, bottom: 4 }, false),
        (Op::Footer("dog"), false),
        (Op::Write("cat\r\n"), true),
        (Op::Write("dog\r\n"), false),
        (Op::Footer("eel"), true),
    ])
}

/// Ten lines, which fill the history, then eight more, which rotate it.
pub(super) fn flood() -> Stream {
    stream(&[
        (
            Op::Flood {
                lines: 10,
                word: "a",
            },
            true,
        ),
        (
            Op::Flood {
                lines: 8,
                word: "b",
            },
            true,
        ),
    ])
}

/// A line, a clear that a read catches, and the line printed again.
pub(super) fn reprint() -> Stream {
    stream(&[
        (Op::Write("ok\r\n"), true),
        (Op::Clear, true),
        (Op::Write("ok\r\n"), true),
    ])
}

/// A row written and then erased and rewritten after a carriage return,
/// read after each write.
pub(super) fn rewritten(texts: &[&'static str]) -> Stream {
    let steps: Vec<(Op, bool)> = texts
        .iter()
        .enumerate()
        .flat_map(|(index, &text)| {
            let rewrite =
                (index > 0).then_some([(Op::CarriageReturn, false), (Op::EraseLine(2), false)]);
            rewrite
                .into_iter()
                .flatten()
                .chain([(Op::Write(text), true)])
        })
        .collect();
    stream(&steps)
}

pub(super) fn line(row: usize, text: &str) -> Spoken {
    Spoken::Line {
        row,
        text: text.to_owned(),
    }
}

pub(super) fn growth(row: usize, text: &str) -> Spoken {
    Spoken::Growth {
        row,
        text: text.to_owned(),
    }
}

pub(super) fn redrawn(row: usize, text: &str) -> Spoken {
    Spoken::Redrawn {
        row,
        text: text.to_owned(),
    }
}

pub(super) fn says(spoken: Vec<Spoken>) -> Heard {
    Heard {
        spoken,
        ..Heard::default()
    }
}

pub(super) fn holds(spoken: Vec<Spoken>, withheld: &[(usize, Reason)]) -> Heard {
    Heard {
        spoken,
        withheld: withheld
            .iter()
            .map(|&(row, reason)| Withheld { row, reason })
            .collect(),
        ..Heard::default()
    }
}

pub(super) fn missed(read: usize, coordinate: usize, text: &str) -> Violation {
    Violation::Missed {
        read,
        coordinate,
        text: text.to_owned(),
    }
}

pub(super) fn false_reason(read: usize, row: usize, text: &str, reason: Reason) -> Violation {
    Violation::FalseReason {
        read,
        row,
        text: text.to_owned(),
        reason,
    }
}
