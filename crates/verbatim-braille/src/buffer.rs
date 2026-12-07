//! Fixed-size cell windows with generation-checked routing.

use crate::{Error, Translation};
use std::num::NonZeroUsize;

/// Identity of one displayed window. It changes on content and pan changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Generation(u64);

/// A padded display window. Padding has no routing destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// The identity a driver's routing gesture must return.
    pub generation: Generation,
    /// Exactly the configured number of cells; cursor dots are an overlay.
    pub cells: Vec<u8>,
    /// The cursor within this window, if visible.
    pub cursor: Option<usize>,
}

/// One translation and its current display window; no timers, I/O or threads.
pub struct DisplayBuffer {
    translation: Translation,
    width: NonZeroUsize,
    start: usize,
    generation: Generation,
}

impl DisplayBuffer {
    /// Create a single or multi-row window of `cells` cells.
    ///
    /// # Errors
    /// The cell count must be between 1 and 4096.
    pub fn new(cells: usize) -> Result<Self, Error> {
        let Some(width) = NonZeroUsize::new(cells).filter(|width| width.get() <= 4096) else {
            return Err(Error::Invalid(
                "display size must be between 1 and 4096 cells",
            ));
        };
        Ok(Self {
            translation: Translation::new(Vec::new(), Vec::new(), Vec::new(), None)?,
            width,
            start: 0,
            generation: Generation(0),
        })
    }

    fn next_generation(&self) -> Result<Generation, Error> {
        self.generation
            .0
            .checked_add(1)
            .map(Generation)
            .ok_or(Error::Invalid("braille generation exhausted"))
    }

    /// Replace the content, showing the caret's page when there is a caret.
    /// Failure leaves the previous content intact.
    ///
    /// # Errors
    /// Returns an error if the generation counter is exhausted.
    pub fn show(&mut self, translation: Translation) -> Result<(), Error> {
        let next = self.next_generation()?;
        self.start = translation
            .cursor
            .map_or(0, |p| (p / self.width).saturating_mul(self.width.get()));
        self.translation = translation;
        self.generation = next;
        Ok(())
    }

    /// Pan one display window. Return false at the corresponding boundary.
    ///
    /// # Errors
    /// Returns an error if a changed window would exhaust the generation counter.
    pub fn pan(&mut self, forward: bool) -> Result<bool, Error> {
        let next = if forward {
            let Some(next) = self.start.checked_add(self.width.get()) else {
                return Ok(false);
            };
            let length = self.translation.cells.len().saturating_add(usize::from(
                self.translation.cursor == Some(self.translation.cells.len()),
            ));
            if next >= length {
                return Ok(false);
            }
            next
        } else {
            if self.start == 0 {
                return Ok(false);
            }
            self.start.saturating_sub(self.width.get())
        };
        let generation = self.next_generation()?;
        self.start = next;
        self.generation = generation;
        Ok(true)
    }

    /// Render without changing content. A blink only changes the cursor dots.
    #[must_use]
    pub fn frame(&self, cursor_dots: u8) -> Frame {
        let mut cells = vec![0; self.width.get()];
        for (target, source) in cells
            .iter_mut()
            .zip(self.translation.cells.iter().skip(self.start))
        {
            *target = *source;
        }
        let cursor = self
            .translation
            .cursor
            .and_then(|p| p.checked_sub(self.start))
            .filter(|&p| p < self.width.get());
        if let Some(cell) = cursor.and_then(|p| cells.get_mut(p)) {
            *cell |= cursor_dots;
        }
        Frame {
            generation: self.generation,
            cells,
            cursor,
        }
    }

    /// Resolve a routing key against the content actually shown to the user.
    /// Late keys from another window and keys over padding resolve to nothing.
    #[must_use]
    pub fn route(&self, generation: Generation, cell: usize) -> Option<usize> {
        if generation != self.generation || cell >= self.width.get() {
            return None;
        }
        let absolute = self.start.checked_add(cell)?;
        if let Some(&text) = self.translation.cell_to_text.get(absolute) {
            return Some(text);
        }
        (self.translation.cursor == Some(absolute) && absolute == self.translation.cells.len())
            .then_some(self.translation.text_to_cell.len())
    }
}
