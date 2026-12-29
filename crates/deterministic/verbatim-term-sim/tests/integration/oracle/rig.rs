//! What a check found, the streams it runs on, and what a reader says.

use verbatim_term_sim::conformance::Stream;
use verbatim_term_sim::oracle::{
    Heard, Op, Reader, Reason, Size, Spoken, Violation, Withheld, observe, stream,
};
use verbatim_term_sim::{Flavor, Refused, Snapshot};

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

/// Five lines on the five-row screen, then two more, which scroll the
/// screen up two rows.
pub(super) fn scroll() -> Stream {
    stream(&[
        (Op::Write("a\r\nb\r\nc\r\nd\r\ne"), true),
        (Op::Write("\r\nf\r\n"), true),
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
