//! The conformance corpus and its expectations: streams written chunk by chunk into a terminal and read
//! after each chunk, and what the real console host and Windows Terminal
//! answered. `cargo xtask regenerate-terminal-conformance-expectations`
//! writes the expectations; [`replay`] checks the simulated terminal
//! against them.

#![expect(
    clippy::disallowed_methods,
    reason = "reads the conformance corpus: listed under the determinism rule's exceptions"
)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::{Flavor, Query, Run, Terminal, screen_rows};

/// A stream of the corpus: what a program writes, in chunks, the terminal
/// read after each.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Stream {
    /// What the stream exercises.
    pub about: String,
    /// The chunks, each written whole before the terminal is read.
    pub chunks: Vec<Chunk>,
    /// For a recorded stream, when each chunk came, in milliseconds from
    /// the program's start; empty for a stream written by hand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at_ms: Vec<u64>,
}

/// One chunk of a stream: the bytes a program wrote at once. A chunk is
/// kept as its text, or, when it is not text on its own, as when it ends
/// or starts inside a character's encoding, as its bytes in hexadecimal
/// (`{"hex": "c3"}`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(from = "ChunkForm", into = "ChunkForm")]
pub struct Chunk(Vec<u8>);

impl Chunk {
    /// The chunk's bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl From<Vec<u8>> for Chunk {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

impl From<String> for Chunk {
    fn from(text: String) -> Self {
        Self(text.into_bytes())
    }
}

impl From<&str> for Chunk {
    fn from(text: &str) -> Self {
        Self(text.as_bytes().to_vec())
    }
}

/// How a chunk is kept in a stream's file.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum ChunkForm {
    /// Text.
    Text(String),
    /// Bytes that are not text on their own, in hexadecimal.
    Bytes {
        /// Two hexadecimal digits a byte.
        hex: String,
    },
}

impl From<ChunkForm> for Chunk {
    fn from(form: ChunkForm) -> Self {
        match form {
            ChunkForm::Text(text) => Self(text.into_bytes()),
            ChunkForm::Bytes { hex } => Self(
                (0..hex.len() / 2)
                    .filter_map(|at| u8::from_str_radix(hex.get(at * 2..at * 2 + 2)?, 16).ok())
                    .collect(),
            ),
        }
    }
}

impl From<Chunk> for ChunkForm {
    fn from(chunk: Chunk) -> Self {
        match String::from_utf8(chunk.0) {
            Ok(text) => Self::Text(text),
            Err(error) => Self::Bytes {
                hex: error
                    .as_bytes()
                    .iter()
                    .fold(String::new(), |mut hex, byte| {
                        let _ = write!(hex, "{byte:02x}");
                        hex
                    }),
            },
        }
    }
}

/// For each chunk of `stream`, whether the stream's bytes up to its end
/// end inside a character's encoding, so that a terminal holds the
/// character's first bytes until the rest come.
#[must_use]
pub fn inside_character(stream: &Stream) -> Vec<bool> {
    let mut tail: Vec<u8> = Vec::new();
    stream
        .chunks
        .iter()
        .map(|chunk| {
            tail.extend_from_slice(chunk.as_bytes());
            // The last byte that is not a continuation byte, and how many
            // bytes its character takes.
            let lead = tail
                .iter()
                .rposition(|byte| byte & 0xc0 != 0x80)
                .filter(|&at| tail.len() - at <= 4);
            let inside = lead.is_some_and(|at| {
                let needs = match tail[at] {
                    0xc0..=0xdf => 2,
                    0xe0..=0xef => 3,
                    0xf0..=0xf7 => 4,
                    _ => 1,
                };
                tail.len() - at < needs
            });
            if inside {
                let at = lead.unwrap_or(0);
                tail.drain(..at);
            } else {
                tail.clear();
            }
            inside
        })
        .collect()
}

/// What one read of a real terminal answered after a chunk.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent answers of one read, as the read program gives them"
)]
pub struct Answer {
    /// The text from the read's start to the document's end.
    pub text: String,
    /// The screen's text.
    pub screen: String,
    /// Whether the read started at the start it was given.
    pub from_start: bool,
    /// Whether that start was refused.
    pub shrank: bool,
    /// Whether the read started at the document's start.
    pub at_document_start: bool,
    /// Whether the screen starts at the document's start.
    pub alternate: bool,
    /// The document's first row.
    pub first_row: String,
    /// How many rows the caret moved to reach the document's end.
    pub caret_rows_to_end: u32,
    /// The caret's row as the provider expands the caret to a line.
    pub caret_line: String,
    /// The caret's column in that row.
    pub caret_column: usize,
    /// Each screen row's stretches of one foreground and background.
    pub colours: Vec<Vec<Run>>,
}

/// What a real terminal answered to a whole stream.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Expectation {
    /// The terminal.
    pub flavor: Flavor,
    /// Its width in cells.
    pub width: usize,
    /// Its screen's height in rows.
    pub height: usize,
    /// The answer after each chunk.
    pub answers: Vec<Answer>,
}

/// The rows of history above the screen each terminal keeps by default,
/// as the conformance runs use them.
#[must_use]
pub fn history(flavor: Flavor) -> usize {
    match flavor {
        Flavor::ConsoleHost => 9001 - 30,
        Flavor::WindowsTerminal => 9001,
    }
}

/// The folder of this crate's conformance files.
#[must_use]
pub fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("conformance")
}

/// The file a stream's expectation for `flavor` is kept in.
#[must_use]
pub fn expectation_path(stream: &str, flavor: Flavor) -> PathBuf {
    let flavor = match flavor {
        Flavor::ConsoleHost => "console-host",
        Flavor::WindowsTerminal => "windows-terminal",
    };
    folder()
        .join("expected")
        .join(format!("{stream}.{flavor}.json"))
}

/// The corpus's streams, by name, in name order.
///
/// # Panics
///
/// When the streams folder or a stream cannot be read.
#[must_use]
pub fn streams() -> Vec<(String, Stream)> {
    let mut streams: Vec<(String, Stream)> = std::fs::read_dir(folder().join("streams"))
        .expect("the streams folder")
        .map(|entry| {
            let path = entry.expect("a stream file").path();
            let name = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .expect("a stream's name")
                .to_owned();
            let text = std::fs::read_to_string(&path).expect("a stream's file");
            let stream: Stream = serde_json::from_str(&text).expect("a stream's contents");
            (name, stream)
        })
        .collect();
    streams.sort_by(|left, right| left.0.cmp(&right.0));
    streams
}

/// A half of the corpus's streams, every other one in name order, so that
/// the kinds of stream, which share a name's start, fall evenly in both. A
/// test over the whole corpus that is too long is one over each half.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    /// The first stream, the third and so on.
    Odd,
    /// The second stream, the fourth and so on.
    Even,
}

/// The streams of `half` of the corpus, by name, in name order.
///
/// # Panics
///
/// As [`streams`].
#[must_use]
pub fn half(half: Half) -> Vec<(String, Stream)> {
    let before = match half {
        Half::Odd => 0,
        Half::Even => 1,
    };
    streams().into_iter().skip(before).step_by(2).collect()
}

/// The simulated terminal's answers to `stream`, read as the runner reads
/// a real terminal: after each chunk, from where the read before said to
/// start.
///
/// # Panics
///
/// When a simulated read is refused, which a stream of the corpus never
/// asks for.
#[must_use]
pub fn simulate(stream: &Stream, flavor: Flavor, width: usize, height: usize) -> Vec<Answer> {
    let mut terminal = Terminal::new(flavor, width, height, history(flavor));
    let mut query = Query::default();
    let mut answers = Vec::new();
    for chunk in &stream.chunks {
        terminal.write(chunk.as_bytes());
        let snapshot = terminal.snapshot(&query).expect("a simulated read");
        query = Query {
            start: Some(snapshot.next_start),
            screen_rows: screen_rows(&snapshot.screen),
            count: false,
            above: 0,
        };
        answers.push(Answer {
            text: snapshot.text,
            screen: snapshot.screen,
            from_start: snapshot.from_start,
            shrank: snapshot.shrank,
            at_document_start: snapshot.at_document_start,
            alternate: snapshot.alternate,
            first_row: snapshot.first_row,
            caret_rows_to_end: snapshot.caret_rows_to_end,
            caret_line: snapshot.caret_line,
            caret_column: snapshot.caret_column,
            colours: terminal.colours(),
        });
    }
    answers
}

/// Where the colours Verbatim's read program reads in the simulated
/// terminal differ from the colours the real terminal showed cell by cell
/// after each chunk of `stream`: one line per differing read, empty when
/// they agree.
///
/// # Panics
///
/// When a simulated read is refused, which a stream of the corpus never
/// asks for.
#[must_use]
pub fn replay_program_colours(stream: &Stream, expected: &Expectation) -> Vec<String> {
    let mut terminal = Terminal::new(
        expected.flavor,
        expected.width,
        expected.height,
        history(expected.flavor),
    );
    let mut differences = Vec::new();
    for (index, (chunk, want)) in stream.chunks.iter().zip(&expected.answers).enumerate() {
        terminal.write(chunk.as_bytes());
        let read = terminal.program_colours().expect("a simulated read");
        if read != want.colours {
            let row = read
                .iter()
                .zip(&want.colours)
                .position(|(read, want)| read != want);
            differences.push(format!(
                "after chunk {index}: real {} rows, read {}; first differing row {row:?}: real {:?}, read {:?}",
                want.colours.len(),
                read.len(),
                row.and_then(|row| want.colours.get(row)),
                row.and_then(|row| read.get(row)),
            ));
        }
    }
    differences
}

/// Where two texts first differ: their lengths, and each text's lines
/// around the first difference, padding trimmed and line breaks shown.
fn text_difference(real: &str, simulated: &str) -> String {
    let at = real
        .chars()
        .zip(simulated.chars())
        .position(|(real, simulated)| real != simulated)
        .unwrap_or_else(|| real.chars().count().min(simulated.chars().count()));
    let around = |text: &str| -> String {
        let chars: Vec<char> = text.chars().collect();
        let from = at.saturating_sub(130);
        let to = (at + 130).min(chars.len());
        chars[from.min(to)..to]
            .iter()
            .collect::<String>()
            .split("\r\n")
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join(" | ")
    };
    format!(
        "lengths real {}, simulated {}; first difference at {at}; real [{}], simulated [{}]",
        real.chars().count(),
        simulated.chars().count(),
        around(real),
        around(simulated)
    )
}

/// Where the simulated terminal's answers to `stream` differ from what the
/// real terminal answered: one line per differing field of each read,
/// empty when they agree.
#[must_use]
pub fn replay(stream: &Stream, expected: &Expectation) -> Vec<String> {
    let got = simulate(stream, expected.flavor, expected.width, expected.height);
    let mut differences = Vec::new();
    for (index, (want, got)) in expected.answers.iter().zip(&got).enumerate() {
        let mut fields = String::new();
        macro_rules! field {
            ($name:ident) => {
                if want.$name != got.$name {
                    let _ = write!(
                        fields,
                        "\n  {}: real {:?}, simulated {:?}",
                        stringify!($name),
                        want.$name,
                        got.$name
                    );
                }
            };
        }
        macro_rules! text_field {
            ($name:ident) => {
                if want.$name != got.$name {
                    let _ = write!(
                        fields,
                        "\n  {}: {}",
                        stringify!($name),
                        text_difference(&want.$name, &got.$name)
                    );
                }
            };
        }
        text_field!(text);
        text_field!(screen);
        field!(from_start);
        field!(shrank);
        field!(at_document_start);
        field!(alternate);
        text_field!(first_row);
        field!(caret_rows_to_end);
        text_field!(caret_line);
        field!(caret_column);
        if want.colours != got.colours {
            let row = want
                .colours
                .iter()
                .zip(&got.colours)
                .position(|(want, got)| want != got);
            let _ = write!(
                fields,
                "\n  colours: real {} rows, simulated {}; first differing row {row:?}: real {:?}, simulated {:?}",
                want.colours.len(),
                got.colours.len(),
                row.and_then(|row| want.colours.get(row)),
                row.and_then(|row| got.colours.get(row)),
            );
        }
        if !fields.is_empty() {
            differences.push(format!("after chunk {index}:{fields}"));
        }
    }
    if expected.answers.len() != got.len() {
        differences.push(format!(
            "{} answers expected, {} simulated",
            expected.answers.len(),
            got.len()
        ));
    }
    differences
}
