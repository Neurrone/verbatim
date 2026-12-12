//! The terms a batch of steps shares between Verbatim's two products: a
//! batch's bounds, the relations and views a walk takes, a condition's
//! check, and the results and refusals of reads of text. The rewrite's
//! peer batch (`crates/verbatim-protocol/src/peer/batch.rs`) re-exports
//! them, and the old product's batch (`old/verbatim-model-old/src/batch.rs`)
//! names them; `Op` and the other old names in these comments are that
//! batch's.

use serde::{Deserialize, Serialize};

/// The most operations a batch holds: the largest, a terminal's caret
/// key's wait with its window read and colours, and the watch's window
/// read with the search for its mark's line and the colours.
pub const MAX_STEPS: usize = 16;

/// The deepest a walk up or down the tree goes.
pub const MAX_DEPTH: u32 = 64;

/// The most nodes a walk down the tree visits.
pub const MAX_NODES: u32 = 4_096;

/// The most units one read of text reads, chunk by chunk.
pub const MAX_UNITS: u16 = 32;

/// The most units one whole read reads, as one span
/// (`Op::ReadText`'s `whole`): a terminal's "Lines spoken in full" at
/// their most.
pub const MAX_WHOLE_UNITS: u16 = crate::MAX_TERMINAL_LINES;

/// The most `FindText` calls one search makes.
pub const MAX_FIND_CALLS: u8 = 200;

/// The most matches one search answers.
pub const MAX_FIND_MATCHES: u8 = 20;

/// Which way a `Op::Related` steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Relation {
    /// The parent.
    Parent,
    /// The first child.
    FirstChild,
    /// The last child.
    LastChild,
    /// The next sibling.
    NextSibling,
    /// The previous sibling.
    PreviousSibling,
    /// The objects its controller-for relation names.
    ControllerFor,
    /// Its first selected item.
    FirstSelectedItem,
}

/// Which view of the tree a `Op::Descendants` walks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum View {
    /// Every element.
    Raw,
    /// Only control elements.
    Control,
}

/// The two parts of a caret wait's effect test beyond the caret and the
/// selection moving and the characters beside the caret changing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EffectTest {
    /// Whether a change of the unit at the caret counts.
    pub unit: bool,
    /// Whether a change of the caret's line counts.
    pub line: bool,
}

/// What a `Condition` tests of the step it names: a condition carries
/// no matcher of its own, a `Test` step holds it (Claude, 2026-11-21).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Check {
    /// A `Op::Test` matched.
    Matched,
    /// A node or a non-empty list was found, an ancestor Core knows met,
    /// a place found, an effect seen, or text selected at a caret
    /// (`OpKind::finds`), so a read of the selection runs only when its
    /// ends differ (Claude, 2026-11-22).
    Found,
}

/// A `Op::ReadRange`'s result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RangeText {
    /// The text, cut to [`crate::MAX_RANGE_BYTES`]; a trimmed read's is
    /// whole, bounded only by its message's frame (Claude, 2026-11-26).
    pub text: String,
    /// Whether it was cut.
    pub truncated: bool,
    /// For a trimmed read, each line's padded length, as
    /// `Chunks::padded`.
    #[serde(default)]
    pub padded: Option<Vec<(u32, u32)>>,
}

/// One match a `Op::FindText` answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundText {
    /// How many units a move from the start of the match's unit to the
    /// text's end went.
    pub to_end: u32,
    /// The text read from the start of the match's unit, as the provider
    /// gave it.
    pub text: String,
}

/// A point's place in text that counts by offsets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextOffset {
    /// The point's offset from the text's start.
    pub offset: u32,
    /// The text's length.
    pub length: u32,
}

/// A `Op::Locate`'s result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Located {
    /// The point on the screen, in pixels, when the provider can tell.
    pub screen: Option<(i32, i32)>,
    /// Its offset, where the text counts by offsets.
    pub offset: Option<TextOffset>,
}

/// Why an operation was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StepRefusal {
    /// The subject has no text interface.
    NoText,
    /// The text has no such unit (UI Automation has no sentence).
    NoSuchUnit,
    /// The subject cannot do what was asked.
    Unsupported,
    /// A point Core holds lies past the text's end, or the provider will
    /// not compare it with the text.
    OutsideText,
}
