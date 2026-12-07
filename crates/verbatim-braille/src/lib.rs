//! Translation and cell windows, independent of a display's transport.
//!
//! Positions in this API count Unicode scalar values, never UTF-8 bytes or
//! UTF-16 code units. A window's generation identifies the content addressed
//! by a routing key. Translation is deliberately outside Core's reducer.

mod buffer;
mod rust_louis;
#[cfg(test)]
mod tests;

pub use buffer::{DisplayBuffer, Frame, Generation};
pub use rust_louis::RustLouis;

use std::fmt;

/// A translation failure or an invalid display operation.
#[derive(Debug)]
pub enum Error {
    /// Invalid or unsupported input, with the reason.
    Invalid(&'static str),
    /// Translation exceeded the configured output limit.
    OutputLimit,
    /// The Rust translator could not compile its tables.
    Tables(Box<::louis::Error>),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(reason) => f.write_str(reason),
            Self::OutputLimit => f.write_str("braille translation exceeds the output limit"),
            Self::Tables(error) => write!(f, "cannot compile braille tables: {error}"),
        }
    }
}

impl std::error::Error for Error {}

/// Translated cells and both position maps, validated at construction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Translation {
    cells: Vec<u8>,
    cell_to_text: Vec<usize>,
    text_to_cell: Vec<usize>,
    cursor: Option<usize>,
}

impl Translation {
    /// Construct a translation. Maps count scalar values in the source text.
    /// The cursor may address the end of the cells (a caret after the text).
    /// A deleted source character may also map to the end of the cells.
    ///
    /// # Errors
    /// Returns an error for mismatched map lengths or positions outside the text or cells.
    pub fn new(
        cells: Vec<u8>,
        cell_to_text: Vec<usize>,
        text_to_cell: Vec<usize>,
        cursor: Option<usize>,
    ) -> Result<Self, Error> {
        if cells.len() != cell_to_text.len()
            || cell_to_text.iter().any(|&p| p >= text_to_cell.len())
            || text_to_cell.iter().any(|&p| p > cells.len())
            || cursor.is_some_and(|p| p > cells.len())
        {
            return Err(Error::Invalid("invalid braille position map"));
        }
        Ok(Self {
            cells,
            cell_to_text,
            text_to_cell,
            cursor,
        })
    }

    /// Eight-dot patterns, bit zero being dot one.
    #[must_use]
    pub fn cells(&self) -> &[u8] {
        &self.cells
    }

    /// Source scalar position for every cell, including contraction indicators.
    #[must_use]
    pub fn cell_to_text(&self) -> &[usize] {
        &self.cell_to_text
    }

    /// Cell position for every source scalar value.
    #[must_use]
    pub fn text_to_cell(&self) -> &[usize] {
        &self.text_to_cell
    }

    /// Translated caret position.
    #[must_use]
    pub fn cursor(&self) -> Option<usize> {
        self.cursor
    }
}
