//! A simulated terminal for Verbatim's tests: a VT emulator whose rows carry identities through scrolls,
//! rotation and clears, answering the questions Verbatim's read program
//! asks of a terminal's UI Automation provider as the console host or
//! Windows Terminal does. Its answers are checked against the real
//! terminals by the conformance expectations under `conformance/`, which
//! this crate's tests replay. Used by tests only.
//!
//! Tier: tool. A simulated terminal for tests: a VT emulator whose rows carry identities, answering the questions Verbatim's read program asks of a terminal's UI Automation provider as the console host or Windows Terminal answers them. It is used by tests only and depends on no Windows bindings, so the vocabulary crates' tests can use it; the tier check does not cover it, since it is no product code. Start reading at `Terminal`, `oracle` and `conformance`.
//!
//! - The emulator's answers are checked against the real terminals by the expectations in `conformance/expected`, recorded on a desktop and never in continuous integration, with each terminal's default history, the Campbell colour scheme and a 120 by 30 size; the changed expectation files are reviewed in their commit.
//! - Nothing on this branch writes an expectation: the command that did, `regenerate-terminal-conformance-expectations`, is in the `conformance` module of `xtask` on the `legacy` branch, played its streams through the old product's code, and returns with the terminal phase (`docs/roadmap/terminals.md`). Until then `cargo xtask record-terminal-streams` can record a program's stream, but a stream without its expectations fails `tests/integration/conformance.rs`, so it is not committed.
//! - Row identities follow rows through scrolls, rotation and clears, which no real terminal exposes; the oracle uses them only to know whether a held row left the buffer, never to decide what a reader must say.
//! - The oracle does not decide what must be heard, which is the speech rules' business: it checks that every silence has a true reason, judging by text as a reader can observe it. A reason is accepted when any explanation consistent with what the reads showed makes it true.
//! - Not modelled: wide characters, autowrap turned off (mode 7) and the colon form of true colour.

#![cfg_attr(test, allow(clippy::wildcard_enum_match_arm))]
// This crate is deleted in the rewrite's deletion order, so its
// violations of the panic-free lints are not fixed.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::map_err_ignore,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

pub mod conformance;
mod grid;
pub mod oracle;
mod provider;
mod vt;

pub use grid::{
    Buffer, Cell, Colour, Cursor, DEFAULT_BACKGROUND, DEFAULT_FOREGROUND, Grid, PALETTE, Row,
    RowId, Style,
};
pub use provider::{Flavor, Position, Query, Range, Refused};

use provider::Provider;

/// What one read of a terminal answers: the read program's snapshot, as
/// its fields are compared with the real terminals'.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent answers of one read, as the read program gives them"
)]
pub struct Snapshot {
    /// The text from the read's start to the document's end, padding and
    /// line breaks included.
    pub text: String,
    /// The screen's text.
    pub screen: String,
    /// Whether the read started at the query's start.
    pub from_start: bool,
    /// Whether the query's start was refused.
    pub shrank: bool,
    /// Whether the read started at the document's start.
    pub at_document_start: bool,
    /// Whether the screen starts at the document's start.
    pub alternate: bool,
    /// The document's first row.
    pub first_row: String,
    /// How many rows the caret moved to reach the document's end.
    pub caret_rows_to_end: u32,
    /// The caret's row, as the provider expands the caret to a line.
    pub caret_line: String,
    /// The caret's column in that row.
    pub caret_column: usize,
    /// Where the next read starts.
    pub next_start: Range,
    /// How many rows the read holds above the start it was asked for: as
    /// many as the query asked, or fewer when the document's start came
    /// first.
    pub above: u32,
    /// For a count read whose start was refused, how many rows lie above
    /// where it began; `None` for any other read.
    pub rows_above: Option<u32>,
}

/// A stretch of a row in one foreground and background, as shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Run {
    /// Its first column.
    pub column: usize,
    /// Its length in cells.
    pub length: usize,
    /// Its foreground, `0x00BBGGRR`.
    pub foreground: Colour,
    /// Its background, `0x00BBGGRR`.
    pub background: Colour,
}

/// A simulated terminal.
pub struct Terminal {
    grid: Grid,
    parser: vte::Parser,
    flavor: Flavor,
    writes: u64,
}

impl Terminal {
    /// An empty terminal of `flavor`, `width` cells by `height` rows, its
    /// history holding up to `history` rows above the screen.
    #[must_use]
    pub fn new(flavor: Flavor, width: usize, height: usize, history: usize) -> Self {
        Self {
            grid: Grid::new(width, height, history, flavor == Flavor::ConsoleHost),
            parser: vte::Parser::new(),
            flavor,
            writes: 0,
        }
    }

    /// Writes `bytes` to the terminal, as a program writes to its output.
    pub fn write(&mut self, bytes: &[u8]) {
        self.writes += 1;
        let mut performer = vt::Performer {
            grid: &mut self.grid,
        };
        self.parser.advance(&mut performer, bytes);
    }

    /// How many times [`Terminal::write`] has been called.
    #[must_use]
    pub fn writes(&self) -> u64 {
        self.writes
    }

    /// The terminal's state, row identities included.
    #[must_use]
    pub fn grid(&self) -> &Grid {
        &self.grid
    }

    fn provider(&self) -> Provider<'_> {
        Provider {
            grid: &self.grid,
            row_includes_break: self.flavor == Flavor::WindowsTerminal,
            wrapping_rows_count: self.flavor == Flavor::ConsoleHost,
        }
    }

    /// One read, as Verbatim's read program takes it.
    ///
    /// # Errors
    ///
    /// [`Refused`] when the provider would fail a call the read makes.
    pub fn snapshot(&self, query: &Query) -> Result<Snapshot, Refused> {
        self.provider()
            .snapshot(query)
            .map(|(snapshot, _)| snapshot)
    }

    /// One read, as [`Terminal::snapshot`] takes it, with the coordinate of
    /// the first row its text covers and those rows as they truly are,
    /// identities included.
    pub(crate) fn observe(
        &self,
        query: &Query,
    ) -> Result<(Snapshot, usize, Vec<oracle::Seen>), Refused> {
        let provider = self.provider();
        let (snapshot, start) = provider.snapshot(query)?;
        Ok((snapshot, start, provider.seen(start)))
    }

    /// The main buffer's rows from its first to the document's end, as
    /// they truly are, their text as a read gives it; empty while the
    /// alternate screen is up.
    pub(crate) fn document(&self) -> Vec<oracle::Seen> {
        if self.grid.alternate.is_some() {
            Vec::new()
        } else {
            self.provider().seen(0)
        }
    }

    /// The colours of the screen's rows, each row's stretches of one
    /// foreground and background.
    #[must_use]
    pub fn colours(&self) -> Vec<Vec<Run>> {
        self.provider().colours()
    }

    /// The colours as Verbatim's read program reads them, checking
    /// stretches as the providers answer them and reading cell by cell only
    /// where a stretch is of several colours: the same runs as
    /// [`Terminal::colours`] when the program reads them right.
    ///
    /// # Errors
    ///
    /// [`Refused`] when the provider would fail a call the read makes.
    pub fn program_colours(&self) -> Result<Vec<Vec<Run>>, Refused> {
        self.provider().program_colours()
    }

    /// The text of a range, as `GetText` gives it.
    ///
    /// # Errors
    ///
    /// [`Refused`] when the range lies beyond the active buffer.
    pub fn text(&self, range: Range) -> Result<String, Refused> {
        self.provider().text(range)
    }

    /// The whole document, as `DocumentRange` gives it.
    #[must_use]
    pub fn document_range(&self) -> Range {
        self.provider().document()
    }

    /// The screen, as the first of `GetVisibleRanges` gives it.
    #[must_use]
    pub fn visible(&self) -> Range {
        self.provider().visible()
    }

    /// The caret, an empty range at the cursor, as `GetCaretRange` gives
    /// it.
    #[must_use]
    pub fn caret(&self) -> Range {
        self.provider().caret()
    }

    /// An empty range at `at` moved by `count` lines, as `Move` by line
    /// moves it, with how many it moved.
    ///
    /// # Errors
    ///
    /// [`Refused`] when `at` lies beyond the active buffer.
    pub fn move_rows(&self, at: Position, count: isize) -> Result<(Position, isize), Refused> {
        self.provider().move_rows(at, count)
    }

    /// The row holding `at`, as `ExpandToEnclosingUnit` by line gives it.
    ///
    /// # Errors
    ///
    /// [`Refused`] when `at` lies beyond the active buffer.
    pub fn row_of(&self, at: Position) -> Result<Range, Refused> {
        self.provider().row_of(at)
    }

    /// Compares two endpoints, as `CompareEndpoints` does.
    ///
    /// # Errors
    ///
    /// [`Refused`] when either lies beyond the active buffer.
    pub fn compare(&self, left: Position, right: Position) -> Result<i32, Refused> {
        self.provider().compare(left, right)
    }
}

/// How many rows a screen's text holds, as Verbatim counts them: each line
/// as many rows as its padded length fills at the screen's width. Every
/// line's padded length is a whole number of rows, so the width is the
/// narrowest line's, leaving out the last line, which Windows Terminal cuts
/// one cell short when it is the buffer's last row.
#[must_use]
pub fn screen_rows(screen: &str) -> u32 {
    let lines: Vec<&str> = screen
        .strip_suffix("\r\n")
        .unwrap_or(screen)
        .split("\r\n")
        .collect();
    let measured = if lines.len() > 1 {
        &lines[..lines.len() - 1]
    } else {
        &lines[..]
    };
    let width = measured
        .iter()
        .map(|line| line.chars().count())
        .filter(|&cells| cells > 0)
        .min()
        .unwrap_or(0);
    if width == 0 {
        return 0;
    }
    let rows: usize = lines
        .iter()
        .map(|line| line.chars().count().div_ceil(width).max(1))
        .sum();
    u32::try_from(rows).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
