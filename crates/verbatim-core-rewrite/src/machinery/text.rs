//! Text a record keeps: a range whose two ends are positions a reader holds.
//! A range keeps no
//! node: the record that keeps it names its node beside it, so the node is
//! not held twice.

use verbatim_protocol::peer::{Anchor, CoreRef};

/// A position a reader holds: an anchor, and a byte offset into the text of
/// the chunk that began at it.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct TextPos {
    #[serde(with = "crate::machinery::saved::held")]
    anchor: CoreRef<Anchor>,
    offset: u32,
}

impl TextPos {
    /// The position `offset` bytes into the chunk that began at `anchor`, as
    /// an answer resolves it.
    #[must_use]
    pub const fn new(anchor: CoreRef<Anchor>, offset: u32) -> Self {
        Self { anchor, offset }
    }

    /// Its anchor.
    #[must_use]
    pub const fn anchor(&self) -> &CoreRef<Anchor> {
        &self.anchor
    }

    /// Its offset into the anchor's chunk.
    #[must_use]
    pub const fn offset(&self) -> u32 {
        self.offset
    }
}

/// A range a record keeps, its node held beside it.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct HeldRange {
    start: TextPos,
    end: TextPos,
}

impl HeldRange {
    /// The range from `start` to `end`.
    #[must_use]
    pub const fn new(start: TextPos, end: TextPos) -> Self {
        Self { start, end }
    }

    /// The range collapsed at `at`.
    #[must_use]
    pub fn collapsed(at: TextPos) -> Self {
        Self {
            start: at.clone(),
            end: at,
        }
    }

    /// Its start.
    #[must_use]
    pub const fn start(&self) -> &TextPos {
        &self.start
    }

    /// Its end.
    #[must_use]
    pub const fn end(&self) -> &TextPos {
        &self.end
    }
}
