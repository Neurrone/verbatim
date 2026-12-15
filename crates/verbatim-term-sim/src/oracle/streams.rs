//! Streams to check a reader on: every short one, and random ones.

use std::fmt::Write as _;

use proptest::prelude::*;
use proptest::test_runner::{Config, RngAlgorithm, RngSeed};

use crate::conformance::{Chunk, Stream};
use crate::{Flavor, Terminal};

/// A terminal's size for the oracle's streams.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    /// Its width in cells.
    pub width: usize,
    /// Its screen's height in rows.
    pub height: usize,
    /// The rows of history above the screen.
    pub history: usize,
}

impl Size {
    /// The random streams' terminal: small enough that floods fill its
    /// history and words wrap.
    pub const SMALL: Self = Self {
        width: 12,
        height: 5,
        history: 6,
    };

    /// The exhaustive cases' terminal.
    pub const TINY: Self = Self {
        width: 4,
        height: 3,
        history: 1,
    };

    /// An empty terminal of this size.
    #[must_use]
    pub fn terminal(self, flavor: Flavor) -> Terminal {
        Terminal::new(flavor, self.width, self.height, self.history)
    }
}

/// The words the random streams write: repeated texts, a space inside a
/// line, and a word longer than the small terminal's width.
pub const WORDS: [&str; 6] = ["ok", "cat", "dog", "hello", "a b", "wrapping-word"];

/// The status rows the random streams draw as a footer or a header: a
/// spinner whose symbol alone changes, and a timer that ticks.
pub const STATUSES: [&str; 3] = ["\u{280b} 1s", "\u{2819} 1s", "\u{2819} 2s"];

/// Pieces of text split inside a character's encoding, as a program
/// streaming bytes writes them: "café" split inside its "é", and a check
/// mark split after its second byte.
pub const PIECES: [&[u8]; 4] = [b"caf\xc3", b"\xa9", b"ok \xe2\x9c", b"\x93"];

/// One of the operations programs do to a terminal
/// (`books/dev/src/explanation/design/terminal-model.md`, "The model"), as the oracle's streams
/// write them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Text written at the cursor.
    Write(&'static str),
    /// Bytes written at the cursor, which may end or start inside a
    /// character's encoding.
    Bytes(&'static [u8]),
    /// The row erased and the cursor returned to its start, then text
    /// written, as a program rewrites its last line for each token.
    Rewrite(&'static str),
    /// A line feed alone.
    LineFeed,
    /// A carriage return alone.
    CarriageReturn,
    /// A carriage return and a line feed, as programs end a line.
    Newline,
    /// The cursor moved to a row and column, counted from 1.
    MoveTo {
        /// The row.
        row: u8,
        /// The column.
        column: u8,
    },
    /// The cursor moved down (positive) or up (negative) by rows.
    MoveRows(i8),
    /// The cursor moved right (positive) or left (negative) by columns.
    MoveColumns(i8),
    /// Erase in line: 0 from the cursor, 1 to it, 2 the whole row.
    EraseLine(u8),
    /// Erase from the cursor to the screen's end.
    EraseBelow,
    /// A footer drawn on the screen's last row with the cursor saved and
    /// restored around it.
    Footer(&'static str),
    /// The screen's bottom two rows erased and drawn again, as Ink redraws
    /// its region, leaving the cursor at their end.
    Redraw(&'static str),
    /// A header drawn on the screen's first row with the cursor saved and
    /// restored around it.
    Header(&'static str),
    /// Rows erased upward from the cursor's, the cursor left at the start
    /// of the highest, as Ink erases its region before drawing it again.
    EraseLines(u8),
    /// The end of the row from a column erased and a word written on the
    /// next row, as a program that wraps its own text moves a partly
    /// written word down.
    WordDown {
        /// The column the moved word started at, counted from 1.
        column: u8,
        /// The word, written again on the next row.
        word: &'static str,
    },
    /// A row inserted above a footer on the screen's last row: the
    /// screen's first row deleted, and a row inserted above the footer,
    /// the cursor left at its start.
    InsertAboveFooter,
    /// The screen erased and text written from its top, as a program
    /// repaints its screen each frame.
    Repaint(&'static str),
    /// A row above the cursor's rewritten in bold with the cursor saved and
    /// restored around it, as a Markdown renderer restyles a line once its
    /// markup closes.
    Restyle {
        /// How many rows above the cursor's.
        rows: u8,
        /// The row's new text.
        text: &'static str,
    },
    /// A scroll region from row `top` to row `bottom`, counted from 1.
    Region {
        /// Its first row.
        top: u8,
        /// Its last row.
        bottom: u8,
    },
    /// The scroll region reset to the whole screen.
    ResetRegion,
    /// Rows inserted at the cursor.
    InsertRows(u8),
    /// Rows deleted at the cursor.
    DeleteRows(u8),
    /// `lines` lines of `word` and a number, each ended with a newline.
    Flood {
        /// How many lines.
        lines: u8,
        /// The word each starts with.
        word: &'static str,
    },
    /// The cursor sent home and the screen erased, as `cls` does.
    Clear,
    /// The history erased.
    ClearHistory,
    /// The alternate screen entered, the cursor saved (mode 1049).
    EnterAlternate,
    /// The alternate screen left, the cursor restored.
    LeaveAlternate,
}

impl Op {
    /// What a program writes for this operation.
    #[must_use]
    pub fn bytes(self) -> Vec<u8> {
        match self {
            Self::Bytes(bytes) => bytes.to_vec(),
            other @ (Self::Write(_)
            | Self::Rewrite(_)
            | Self::LineFeed
            | Self::CarriageReturn
            | Self::Newline
            | Self::MoveTo { .. }
            | Self::MoveRows(_)
            | Self::MoveColumns(_)
            | Self::EraseLine(_)
            | Self::EraseBelow
            | Self::Footer(_)
            | Self::Redraw(_)
            | Self::Header(_)
            | Self::EraseLines(_)
            | Self::WordDown { .. }
            | Self::InsertAboveFooter
            | Self::Repaint(_)
            | Self::Restyle { .. }
            | Self::Region { .. }
            | Self::ResetRegion
            | Self::InsertRows(_)
            | Self::DeleteRows(_)
            | Self::Flood { .. }
            | Self::Clear
            | Self::ClearHistory
            | Self::EnterAlternate
            | Self::LeaveAlternate) => other.text().into_bytes(),
        }
    }

    /// What a program writes for an operation that writes text.
    fn text(self) -> String {
        match self {
            Self::Write(text) => text.to_owned(),
            Self::Bytes(bytes) => String::from_utf8_lossy(bytes).into_owned(),
            Self::Rewrite(text) => format!("\r\x1b[2K{text}"),
            Self::LineFeed => "\n".to_owned(),
            Self::CarriageReturn => "\r".to_owned(),
            Self::Newline => "\r\n".to_owned(),
            Self::MoveTo { row, column } => format!("\x1b[{row};{column}H"),
            Self::MoveRows(rows) => match rows {
                0 => String::new(),
                1.. => format!("\x1b[{rows}B"),
                _ => format!("\x1b[{}A", rows.unsigned_abs()),
            },
            Self::MoveColumns(columns) => match columns {
                0 => String::new(),
                1.. => format!("\x1b[{columns}C"),
                _ => format!("\x1b[{}D", columns.unsigned_abs()),
            },
            Self::EraseLine(mode) => format!("\x1b[{mode}K"),
            Self::EraseBelow => "\x1b[J".to_owned(),
            Self::Footer(text) => format!("\x1b7\x1b[99;1H\x1b[2K{text}\x1b8"),
            Self::Redraw(text) => format!("\x1b[99;1H\x1b[A\r\x1b[J{text}\r\n~{text}"),
            Self::Header(text) => format!("\x1b7\x1b[1;1H\x1b[2K{text}\x1b8"),
            Self::EraseLines(rows) => {
                "\x1b[2K\x1b[1A".repeat(usize::from(rows.saturating_sub(1))) + "\x1b[2K\x1b[G"
            }
            Self::WordDown { column, word } => format!("\x1b[{column}G\x1b[K\r\n{word}"),
            Self::InsertAboveFooter => "\x1b[H\x1b[M\x1b[99;1H\x1b[A\x1b[L".to_owned(),
            Self::Repaint(text) => format!("\x1b[H\x1b[2J{text}"),
            Self::Restyle { rows, text } => {
                format!("\x1b7\x1b[{rows}A\r\x1b[2K\x1b[1m{text}\x1b[m\x1b8")
            }
            Self::Region { top, bottom } => format!("\x1b[{top};{bottom}r"),
            Self::ResetRegion => "\x1b[r".to_owned(),
            Self::InsertRows(rows) => format!("\x1b[{rows}L"),
            Self::DeleteRows(rows) => format!("\x1b[{rows}M"),
            Self::Flood { lines, word } => (1..=lines).fold(String::new(), |mut flood, line| {
                let _ = write!(flood, "{word}{line}\r\n");
                flood
            }),
            Self::Clear => "\x1b[H\x1b[2J".to_owned(),
            Self::ClearHistory => "\x1b[3J".to_owned(),
            Self::EnterAlternate => "\x1b[?1049h".to_owned(),
            Self::LeaveAlternate => "\x1b[?1049l".to_owned(),
        }
    }
}

/// A stream of operations, read after each step marked `true` and after
/// the last: each chunk is the operations up to a read, so the stream has
/// the corpus's shape, and its `about` lists the steps.
#[must_use]
pub fn stream(steps: &[(Op, bool)]) -> Stream {
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut chunk: Vec<u8> = Vec::new();
    for (op, read) in steps {
        chunk.extend_from_slice(&op.bytes());
        if *read {
            chunks.push(std::mem::take(&mut chunk).into());
        }
    }
    if !chunk.is_empty() {
        chunks.push(chunk.into());
    }
    Stream {
        about: format!("{steps:?}"),
        chunks,
        at_ms: Vec::new(),
    }
}

/// The exhaustive cases' alphabet, for [`Size::TINY`]: a short word, one
/// that wraps, ending a line, a carriage return, the cursor up a row,
/// erasing to the row's end, clearing the screen, and both switches of
/// screen.
pub const TINY_ALPHABET: [Op; 9] = [
    Op::Write("ab"),
    Op::Write("cdefg"),
    Op::Newline,
    Op::CarriageReturn,
    Op::MoveRows(-1),
    Op::EraseLine(0),
    Op::Clear,
    Op::EnterAlternate,
    Op::LeaveAlternate,
];

/// Every stream of 1 to `longest` operations of `alphabet`, read after each
/// operation, shortest first.
#[must_use]
pub fn every_stream(alphabet: &[Op], longest: usize) -> Vec<Stream> {
    let mut streams = Vec::new();
    let mut sequences: Vec<Vec<Op>> = vec![Vec::new()];
    for _ in 0..longest {
        sequences = sequences
            .iter()
            .flat_map(|sequence| {
                alphabet.iter().map(move |&op| {
                    let mut longer = sequence.clone();
                    longer.push(op);
                    longer
                })
            })
            .collect();
        streams.extend(sequences.iter().map(|sequence| {
            let steps: Vec<(Op, bool)> = sequence.iter().map(|&op| (op, true)).collect();
            stream(&steps)
        }));
    }
    streams
}

/// One operation of the random streams, with their weights: words written
/// and lines ended most often, and every other operation of [`Op`] with
/// arguments on [`Size::SMALL`]; footers and headers draw words or
/// [`STATUSES`].
pub fn random_op() -> impl Strategy<Value = Op> {
    let word = || prop::sample::select(&WORDS[..]);
    let status = || prop::sample::select([&WORDS[..], &STATUSES[..]].concat());
    prop_oneof![
        4 => word().prop_map(Op::Write),
        1 => prop::sample::select(&PIECES[..]).prop_map(Op::Bytes),
        1 => word().prop_map(Op::Rewrite),
        4 => Just(Op::Newline),
        1 => Just(Op::LineFeed),
        1 => Just(Op::CarriageReturn),
        1 => (1..=5_u8, 1..=12_u8).prop_map(|(row, column)| Op::MoveTo { row, column }),
        1 => (-3..=3_i8).prop_map(Op::MoveRows),
        1 => (-6..=6_i8).prop_map(Op::MoveColumns),
        1 => (0..=2_u8).prop_map(Op::EraseLine),
        1 => Just(Op::EraseBelow),
        1 => status().prop_map(Op::Footer),
        1 => word().prop_map(Op::Redraw),
        1 => status().prop_map(Op::Header),
        1 => (1..=3_u8).prop_map(Op::EraseLines),
        1 => (1..=12_u8, word()).prop_map(|(column, word)| Op::WordDown { column, word }),
        1 => Just(Op::InsertAboveFooter),
        1 => word().prop_map(Op::Repaint),
        1 => (1..=3_u8, word()).prop_map(|(rows, text)| Op::Restyle { rows, text }),
        1 => (1..=5_u8, 1..=5_u8).prop_map(|(top, bottom)| Op::Region { top, bottom }),
        1 => Just(Op::ResetRegion),
        1 => (1..=2_u8).prop_map(Op::InsertRows),
        1 => (1..=2_u8).prop_map(Op::DeleteRows),
        1 => (8..=16_u8, word()).prop_map(|(lines, word)| Op::Flood { lines, word }),
        1 => Just(Op::Clear),
        1 => Just(Op::ClearHistory),
        1 => Just(Op::EnterAlternate),
        1 => Just(Op::LeaveAlternate),
    ]
}

/// The steps of a random stream: 1 to 39 operations of [`random_op`], each
/// followed by a read or not, for [`stream`].
pub fn random_steps() -> impl Strategy<Value = Vec<(Op, bool)>> {
    prop::collection::vec((random_op(), any::<bool>()), 1..40)
}

/// The random streams' configuration, every field written out:
/// `Config::default()` reads `PROPTEST_` environment variables, which would
/// let the machine change what is checked. A fixed seed makes every run
/// check the same streams, and no failure files are kept: a failure prints
/// its shrunk steps.
#[must_use]
pub fn random_config() -> Config {
    Config {
        cases: 512,
        max_local_rejects: 65_536,
        max_global_rejects: 1024,
        max_flat_map_regens: 1_000_000,
        failure_persistence: None,
        source_file: None,
        test_name: None,
        fork: false,
        timeout: 0,
        max_shrink_time: 0,
        max_shrink_iters: u32::MAX,
        max_default_size_range: 100,
        result_cache: proptest::test_runner::noop_result_cache,
        verbose: 0,
        rng_algorithm: RngAlgorithm::ChaCha,
        rng_seed: RngSeed::Fixed(20_261_023),
        _non_exhaustive: (),
    }
}
