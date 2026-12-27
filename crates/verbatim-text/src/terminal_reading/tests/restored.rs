//! A reader restored from its serialized form, and a read given twice, say the
//! same.

use verbatim_term_sim::conformance::{self, Half, Stream, history};
use verbatim_term_sim::{Flavor, Query, Terminal};

use super::{Term, start_of};
use crate::terminal_reading::{KeyKind, Settings, Speech, Step, TerminalReader, Unit};
use crate::terminal_rows::{Read, ReadText};

// The reader restored from its serialized form, as a replay is to
// restore Core's state from the trace, once Core reads terminals.

/// The steps of a session of typing at a prompt, output, a redrawn row and
/// a recalled line, in which after `restore_after` inputs the reader is
/// serialized and restored and the rest are given to the restored reader.
fn session(restore_after: Option<usize>) -> Vec<Step> {
    let mut term = Term::new(20, 5, 10);
    let mut steps = Vec::new();
    let inputs: [&dyn Fn(&mut Term) -> Step; 10] = [
        &|term| term.write("$ ", 100),
        &|term| term.typed("l", 1000),
        &|term| term.write_coloured("l", 1050),
        &|term| term.typed("s", 1200),
        &|term| term.write_coloured("s", 1250),
        &|term| term.key(KeyKind::Enter, 2000),
        &|term| term.write("\r\none\r\nprogress 10%\r\n", 2050),
        &|term| term.write("\x1b[Aprogress 20%\r\n$ ", 5000),
        &|term| term.key(KeyKind::Caret(Unit::Line), 6000),
        &|term| term.write_coloured("ls", 6050),
    ];
    for (taken, input) in inputs.iter().enumerate() {
        steps.push(input(&mut term));
        if restore_after == Some(taken + 1) {
            let json = serde_json::to_string(&term.reader).expect("the reader serializes");
            let restored: TerminalReader =
                serde_json::from_str(&json).expect("the reader deserializes");
            assert_eq!(restored, term.reader, "the restored reader is the reader");
            term.reader = restored;
        }
    }
    steps
}

#[test]
fn a_reader_serialized_mid_session_and_restored_gives_the_same_steps() {
    let whole = session(None);
    for restore_after in 1..whole.len() {
        assert_eq!(
            session(Some(restore_after)),
            whole,
            "restored after {restore_after} inputs"
        );
    }
}

// A read identical to the last, which the outpost could leave unsent
// (decision 1 of the plan for moving the reader into Core).

/// One read of `terminal` at `at_ms` as the outpost takes it, given to
/// `reader`, read again at once as a count read or with its history block
/// when the rules ask, and the query of the next read.
fn corpus_read(
    terminal: &Terminal,
    reader: &mut TerminalReader,
    query: &mut Query,
    at_ms: u64,
) -> Step {
    let mut taken = 0;
    loop {
        let snapshot = terminal.snapshot(query).expect("a simulated read");
        taken += 1;
        let read = Read {
            text: ReadText::unpadded(&snapshot.text),
            start: start_of(query, &snapshot),
            screen: snapshot.screen,
            at_document_start: snapshot.at_document_start,
            alternate: snapshot.alternate,
            first_row: snapshot.first_row,
            caret_rows_to_end: snapshot.caret_rows_to_end,
            caret_line: snapshot.caret_line,
            caret_column: snapshot.caret_column,
            at_ms,
            above: usize::try_from(snapshot.above).expect("a few rows"),
        };
        let step = reader.read(&read, false, None);
        let height = step.outcome.as_ref().map_or(0, |outcome| outcome.height);
        let screen_rows = u32::try_from(height).expect("a small screen");
        if step.count_read || step.history_block {
            assert_eq!(taken, 1, "a read is taken again at most once");
            *query = if step.count_read {
                Query {
                    count: true,
                    ..*query
                }
            } else {
                Query {
                    start: None,
                    screen_rows,
                    count: false,
                    above: screen_rows,
                }
            };
            continue;
        }
        let blank = step.outcome.as_ref().is_some_and(|outcome| outcome.blank);
        *query = Query {
            start: if blank {
                query.start
            } else {
                Some(snapshot.next_start)
            },
            screen_rows,
            count: false,
            above: u32::try_from(reader.memory().above()).expect("a small screen"),
        };
        return step;
    }
}

/// What the rules say over a corpus stream in `flavor`, read as the oracle
/// reads it, a read after each chunk and one after the quiet period, with
/// the quiet-period timer run when it comes due, as Core runs it; and, with
/// `twice`, each read followed by another with nothing written between, at
/// the time of the read after it: the read the outpost would take next,
/// identical to the last but for its time. A read taken again says and
/// withholds nothing.
fn corpus_speech((name, stream): (&str, &Stream), flavor: Flavor, twice: bool) -> Vec<Speech> {
    const QUIET_MS: u64 = 10_000;
    let mut terminal = Terminal::new(flavor, 120, 30, history(flavor));
    let mut reader = TerminalReader::new(Settings::default());
    let mut query = Query::default();
    let mut speech = Vec::new();
    let mut due: Option<u64> = None;
    // The timer, run at each time it came due before `at_ms`.
    let timers = |reader: &mut TerminalReader,
                  due: &mut Option<u64>,
                  speech: &mut Vec<Speech>,
                  at_ms: u64| {
        while let Some(at) = due.filter(|at| *at <= at_ms) {
            let step = reader.timer(at);
            speech.extend(step.speech);
            *due = step.timer;
        }
    };
    let time = |chunk: usize| {
        stream
            .at_ms
            .get(chunk)
            .copied()
            .unwrap_or(u64::try_from(chunk).expect("a few chunks") * 10)
    };
    let last = time(stream.chunks.len().saturating_sub(1)) + QUIET_MS;
    for chunk in 0..=stream.chunks.len() {
        if let Some(bytes) = stream.chunks.get(chunk) {
            terminal.write(bytes.as_bytes());
        }
        let at_ms = if chunk < stream.chunks.len() {
            time(chunk)
        } else {
            last
        };
        timers(&mut reader, &mut due, &mut speech, at_ms);
        let step = corpus_read(&terminal, &mut reader, &mut query, at_ms);
        speech.extend(step.speech);
        due = step.timer;
        if twice {
            let next_ms = if chunk + 1 < stream.chunks.len() {
                time(chunk + 1)
            } else {
                last
            };
            timers(&mut reader, &mut due, &mut speech, next_ms);
            let again = corpus_read(&terminal, &mut reader, &mut query, next_ms);
            due = again.timer;
            assert_eq!(
                (again.speech, again.withheld),
                (Vec::new(), Vec::new()),
                "{name} in {flavor:?}: the read after chunk {chunk} taken again at {next_ms} says nothing"
            );
        }
    }
    speech
}

/// Every stream of `half` of the corpus in `flavor`, each read given twice,
/// says what it says with each read given once. Each half in each flavor is
/// a test of its own, so that none is long.
fn reads_given_twice(flavor: Flavor, half: Half) {
    let corpus = conformance::half(half);
    assert!(!corpus.is_empty(), "the corpus has no streams");
    for (name, stream) in &corpus {
        assert_eq!(
            corpus_speech((name, stream), flavor, true),
            corpus_speech((name, stream), flavor, false),
            "{name} in {flavor:?}"
        );
    }
}

#[test]
fn the_corpus_s_odd_streams_in_the_console_host_say_the_same_with_each_read_given_twice() {
    reads_given_twice(Flavor::ConsoleHost, Half::Odd);
}

#[test]
fn the_corpus_s_even_streams_in_the_console_host_say_the_same_with_each_read_given_twice() {
    reads_given_twice(Flavor::ConsoleHost, Half::Even);
}

#[test]
fn the_corpus_s_odd_streams_in_windows_terminal_say_the_same_with_each_read_given_twice() {
    reads_given_twice(Flavor::WindowsTerminal, Half::Odd);
}

#[test]
fn the_corpus_s_even_streams_in_windows_terminal_say_the_same_with_each_read_given_twice() {
    reads_given_twice(Flavor::WindowsTerminal, Half::Even);
}
