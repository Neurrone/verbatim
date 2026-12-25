//! The answers that hold references to a text's positions and selections,
//! each as a message has it and as Core holds it.
//! A field added to one
//! does not compile until the other, and the turn between them, has it.

use serde::{Deserialize, Serialize};
use verbatim_names_ids::NamesIds;

use super::fields::{FormattedText, ReaderFields};
use super::ids::{NamesIds, SeenRef};
use super::program::NonEmpty;
use super::reference::{
    Anchor, Baseline, CoreRef, FormattedTextNodeRef, Holding, IntoCore, ReaderRef,
};
use super::walk_answers::ReaderNodeAnswer;
use verbatim_model::{EditSelection, MAX_CHUNK_BYTES, TextUnit};

/// A selection's ends, held.
#[derive(Debug)]
pub struct HeldSelection {
    /// Its start.
    pub start: CoreRef<Anchor>,
    /// Its end.
    pub end: CoreRef<Anchor>,
    /// Whether its start is the text's.
    pub at_text_start: bool,
}

/// A [`HeldSelection`] in a message.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderHeldSelection {
    /// Its start.
    pub start: ReaderRef<Anchor>,
    /// Its end.
    pub end: ReaderRef<Anchor>,
    /// Whether its start is the text's.
    pub at_text_start: bool,
}

impl IntoCore for ReaderHeldSelection {
    type Core = HeldSelection;

    fn into_core(self, by: &mut Holding<'_>) -> HeldSelection {
        let Self {
            start,
            end,
            at_text_start,
        } = self;
        HeldSelection {
            start: start.into_core(by),
            end: end.into_core(by),
            at_text_start,
        }
    }
}

/// A [`Caret`](super::batch::Caret)'s answer.
#[derive(Debug)]
pub struct CaretAt {
    /// The caret.
    pub caret: CoreRef<Anchor>,
    /// The selection, when something is selected.
    pub selection: Option<HeldSelection>,
    /// The selection's range, the next baseline.
    pub held: CoreRef<Baseline>,
    /// The selection's character offsets, where the text counts by them.
    pub offsets: Option<EditSelection>,
    /// The caret's character offset, the code points before it from the
    /// text's start, when asked.
    pub char_offset: Option<u32>,
}

/// A [`CaretAt`] in a message.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderCaretAt {
    /// The caret.
    pub caret: ReaderRef<Anchor>,
    /// The selection, when something is selected.
    pub selection: Option<ReaderHeldSelection>,
    /// The selection's range, the next baseline.
    pub held: ReaderRef<Baseline>,
    /// The selection's character offsets, where the text counts by them.
    pub offsets: Option<EditSelection>,
    /// The caret's character offset, the code points before it from the
    /// text's start, when asked.
    pub char_offset: Option<u32>,
}

impl IntoCore for ReaderCaretAt {
    type Core = CaretAt;

    fn into_core(self, by: &mut Holding<'_>) -> CaretAt {
        let Self {
            caret,
            selection,
            held,
            offsets,
            char_offset,
        } = self;
        CaretAt {
            caret: caret.into_core(by),
            selection: selection.map(|each| each.into_core(by)),
            held: held.into_core(by),
            offsets,
            char_offset,
        }
    }
}

/// What a chunk answers beside its text, checked against the text as the
/// chunk decodes.
pub trait OfText {
    /// Whether its places are places of `text`.
    fn fits(&self, text: &str) -> bool;
}

/// `offset`, moved back to the start of the character of `text` it is inside.
/// One past the text's end stays there.
pub(super) fn rounded_in(text: &str, offset: u32) -> u32 {
    let at = usize::try_from(offset).unwrap_or(usize::MAX);
    if at >= text.len() {
        return offset;
    }
    // The start is not after `offset`, so it fits.
    u32::try_from(text.floor_char_boundary(at)).unwrap_or(offset)
}

/// `offset`, cut to `text`'s end and moved back to the start of the character
/// it is inside.
pub(super) fn cut_to(text: &str, offset: u32) -> u32 {
    let end = u32::try_from(text.len()).unwrap_or(u32::MAX);
    rounded_in(text, offset.min(end))
}

impl OfText for () {
    fn fits(&self, _text: &str) -> bool {
        true
    }
}

/// One unit of text, `F` being what its read answers beside the text: nothing
/// for a plain read, or its [`Fields`](super::fields::Fields).
#[derive(Debug)]
pub struct Chunk<F = ()> {
    /// The unit.
    pub unit: TextUnit,
    /// The text, at most [`MAX_CHUNK_BYTES`].
    pub text: String,
    /// Its start.
    pub start: CoreRef<Anchor>,
    /// The byte offset of the point the read was about.
    pub offset: u32,
    /// What is read of it beside the text.
    pub fields: F,
    /// Whether it is known to be the text's first.
    pub first: bool,
    /// Whether it is known to be the text's last.
    pub last: bool,
    /// Whether it was cut.
    pub truncated: bool,
}

impl<F> Chunk<F> {
    /// The chunk with `fields` in place of its own.
    pub(super) fn with_fields<G>(self, fields: G) -> Chunk<G> {
        Chunk {
            unit: self.unit,
            text: self.text,
            start: self.start,
            offset: self.offset,
            fields,
            first: self.first,
            last: self.last,
            truncated: self.truncated,
        }
    }
}

/// A [`Chunk`] in a message. One whose offset is not a character boundary
/// of its text, or whose fields are not of its text, is neither made
/// ([`Self::new`], [`Self::with_controls`]) nor decoded:
///
/// ```compile_fail,E0616
/// use verbatim_protocol::peer::batch::ReaderChunk;
///
/// fn cut(chunk: &mut ReaderChunk<()>) {
///     chunk.text = String::new();
/// }
/// ```
#[derive(Debug, Serialize, Deserialize)]
#[serde(
    try_from = "UncheckedChunk<F>",
    bound(deserialize = "F: OfText + serde::de::DeserializeOwned")
)]
pub struct ReaderChunk<F> {
    unit: TextUnit,
    text: String,
    start: ReaderRef<Anchor>,
    offset: u32,
    fields: F,
    first: bool,
    last: bool,
    truncated: bool,
}

// Written by hand, as [`Piece`](super::fields::Piece)'s is.
impl<F: NamesIds> NamesIds for ReaderChunk<F> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        let Self {
            unit: _,
            text: _,
            start,
            offset: _,
            fields,
            first: _,
            last: _,
            truncated: _,
        } = self;
        start.names_ids(seen);
        fields.names_ids(seen);
    }
}

/// A [`ReaderChunk`] before its offset and its fields are checked.
#[derive(Debug, Deserialize)]
pub struct UncheckedChunk<F> {
    /// The unit.
    pub unit: TextUnit,
    /// The text, at most [`MAX_CHUNK_BYTES`].
    pub text: String,
    /// Its start.
    pub start: ReaderRef<Anchor>,
    /// The byte offset of the point the read was about.
    pub offset: u32,
    /// What is read of it beside the text.
    pub fields: F,
    /// Whether it is known to be the text's first.
    pub first: bool,
    /// Whether it is known to be the text's last.
    pub last: bool,
    /// Whether it was cut.
    pub truncated: bool,
}

impl<F: OfText> TryFrom<UncheckedChunk<F>> for ReaderChunk<F> {
    type Error = &'static str;

    fn try_from(chunk: UncheckedChunk<F>) -> Result<Self, Self::Error> {
        if chunk.text.len() > MAX_CHUNK_BYTES {
            return Err("a chunk is longer than the most one carries");
        }
        let offset = usize::try_from(chunk.offset);
        if !offset.is_ok_and(|offset| chunk.text.is_char_boundary(offset)) {
            return Err("a chunk's offset is not a character boundary of its text");
        }
        if !chunk.fields.fits(&chunk.text) {
            return Err("a chunk's runs are not its text, in order and by whole characters");
        }
        Ok(Self {
            unit: chunk.unit,
            text: chunk.text,
            start: chunk.start,
            offset: chunk.offset,
            fields: chunk.fields,
            first: chunk.first,
            last: chunk.last,
            truncated: chunk.truncated,
        })
    }
}

impl ReaderChunk<()> {
    /// The chunk of a plain read. An offset inside a character is moved back
    /// to that character's start.
    ///
    /// # Errors
    ///
    /// What it breaks: its text is too long, or its offset is not of its text.
    pub fn new(mut chunk: UncheckedChunk<()>) -> Result<Self, &'static str> {
        chunk.offset = rounded_in(&chunk.text, chunk.offset);
        Self::try_from(chunk)
    }
}

impl ReaderChunk<ReaderFields> {
    /// The chunk of a unit read with its controls and its formatting, which
    /// starts at `start`; `last` when it is known to be the text's last.
    #[must_use]
    pub fn with_controls(
        unit: TextUnit,
        text: FormattedText<ReaderNodeAnswer<FormattedTextNodeRef>>,
        start: ReaderRef<Anchor>,
        last: bool,
    ) -> Self {
        Self {
            unit,
            text: text.text,
            start,
            offset: text.offset,
            fields: ReaderFields {
                pieces: text.pieces,
                outer_missing: text.outer_missing,
            },
            first: false,
            last,
            truncated: text.truncated,
        }
    }
}

impl<F> ReaderChunk<F> {
    /// The unit.
    #[must_use]
    pub const fn unit(&self) -> TextUnit {
        self.unit
    }

    /// The text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Its start.
    #[must_use]
    pub const fn start(&self) -> &ReaderRef<Anchor> {
        &self.start
    }

    /// The byte offset of the point the read was about.
    #[must_use]
    pub const fn offset(&self) -> u32 {
        self.offset
    }

    /// What is read of it beside the text.
    #[must_use]
    pub const fn fields(&self) -> &F {
        &self.fields
    }

    /// Whether it is known to be the text's first.
    #[must_use]
    pub const fn first(&self) -> bool {
        self.first
    }

    /// Whether it is known to be the text's last.
    #[must_use]
    pub const fn last(&self) -> bool {
        self.last
    }

    /// Whether it was cut.
    #[must_use]
    pub const fn truncated(&self) -> bool {
        self.truncated
    }

    /// The chunk as Core holds it, its fields as `fields` parses them first,
    /// so that Core holds its start only once they are right.
    pub(super) fn parse<'h, G, E>(
        self,
        by: &mut Holding<'h>,
        fields: impl FnOnce(F, &mut Holding<'h>) -> Result<G, E>,
    ) -> Result<Chunk<G>, E> {
        let fields = fields(self.fields, by)?;
        Ok(Chunk {
            unit: self.unit,
            text: self.text,
            start: self.start.into_core(by),
            offset: self.offset,
            fields,
            first: self.first,
            last: self.last,
            truncated: self.truncated,
        })
    }
}

impl IntoCore for ReaderChunk<()> {
    type Core = Chunk;

    fn into_core(self, by: &mut Holding<'_>) -> Chunk {
        let Ok(chunk) = self.parse(by, |(), _by| Ok::<_, std::convert::Infallible>(()));
        chunk
    }
}

/// A [`ReadText`](super::batch::ReadText)'s answer.
#[derive(Debug)]
pub struct Chunks {
    /// How many units the movement went, signed as asked.
    pub moved: i32,
    /// The units, at least one: a read that finds none fails.
    pub chunks: NonEmpty<Chunk>,
    /// For a trimmed read, runs of lines of one padded length.
    pub padded: Option<Vec<(u32, u32)>>,
    /// The first chunk's character offset, the code points before it from
    /// the text's start, when asked.
    pub char_offset: Option<u32>,
}

/// A [`Chunks`] in a message.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderChunks {
    /// How many units the movement went, signed as asked.
    pub moved: i32,
    /// The units, at least one: a read that finds none fails.
    pub chunks: NonEmpty<ReaderChunk<()>>,
    /// For a trimmed read, runs of lines of one padded length.
    pub padded: Option<Vec<(u32, u32)>>,
    /// The first chunk's character offset, the code points before it from
    /// the text's start, when asked.
    pub char_offset: Option<u32>,
}

impl IntoCore for ReaderChunks {
    type Core = Chunks;

    fn into_core(self, by: &mut Holding<'_>) -> Chunks {
        let Self {
            moved,
            chunks,
            padded,
            char_offset,
        } = self;
        Chunks {
            moved,
            chunks: chunks.map(|each| each.into_core(by)),
            padded,
            char_offset,
        }
    }
}

/// Where a move by sentence took the caret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, NamesIds)]
pub enum Sentence {
    /// To this sentence.
    Moved(String),
    /// To the text's end, past its last sentence.
    End,
    /// Nowhere: it was at the text's start, whose first sentence this is.
    StayedAtStart(String),
}

/// A [`MoveBySentence`](super::batch::MoveBySentence)'s answer.
#[derive(Debug)]
pub struct SentenceMoved {
    /// Where the caret went.
    pub to: Sentence,
    /// The line the caret is on.
    pub line: Chunk,
    /// The next selection baseline.
    pub baseline: CoreRef<Baseline>,
}

/// A [`SentenceMoved`] in a message.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderSentenceMoved {
    /// Where the caret went.
    pub to: Sentence,
    /// The line the caret is on.
    pub line: ReaderChunk<()>,
    /// The next selection baseline.
    pub baseline: ReaderRef<Baseline>,
}

impl IntoCore for ReaderSentenceMoved {
    type Core = SentenceMoved;

    fn into_core(self, by: &mut Holding<'_>) -> SentenceMoved {
        let Self { to, line, baseline } = self;
        SentenceMoved {
            to,
            line: line.into_core(by),
            baseline: baseline.into_core(by),
        }
    }
}

/// A [`Visible`](super::batch::Visible)'s answer.
#[derive(Debug)]
pub struct VisibleText {
    /// Its start.
    pub start: CoreRef<Anchor>,
    /// Its end.
    pub end: CoreRef<Anchor>,
    /// Whether it starts at the text's start.
    pub at_text_start: bool,
    /// Its text, each line without the spaces at its end.
    pub text: String,
    /// Runs of lines of one padded length.
    pub padded: Vec<(u32, u32)>,
}

/// A [`VisibleText`] in a message.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderVisibleText {
    /// Its start.
    pub start: ReaderRef<Anchor>,
    /// Its end.
    pub end: ReaderRef<Anchor>,
    /// Whether it starts at the text's start.
    pub at_text_start: bool,
    /// Its text, each line without the spaces at its end.
    pub text: String,
    /// Runs of lines of one padded length.
    pub padded: Vec<(u32, u32)>,
}

impl IntoCore for ReaderVisibleText {
    type Core = VisibleText;

    fn into_core(self, by: &mut Holding<'_>) -> VisibleText {
        let Self {
            start,
            end,
            at_text_start,
            text,
            padded,
        } = self;
        VisibleText {
            start: start.into_core(by),
            end: end.into_core(by),
            at_text_start,
            text,
            padded,
        }
    }
}

/// A [`Move`](super::batch::Move)'s answer.
#[derive(Debug)]
pub struct Moved {
    /// How many units it went, signed as asked.
    pub moved: i32,
    /// Where it started.
    pub from: CoreRef<Anchor>,
    /// Where it landed.
    pub to: CoreRef<Anchor>,
    /// The landing's character offset, the code points before it from the
    /// text's start, when asked.
    pub char_offset: Option<u32>,
}

/// A [`Moved`] in a message.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderMoved {
    /// How many units it went, signed as asked.
    pub moved: i32,
    /// Where it started.
    pub from: ReaderRef<Anchor>,
    /// Where it landed.
    pub to: ReaderRef<Anchor>,
    /// The landing's character offset, the code points before it from the
    /// text's start, when asked.
    pub char_offset: Option<u32>,
}

impl IntoCore for ReaderMoved {
    type Core = Moved;

    fn into_core(self, by: &mut Holding<'_>) -> Moved {
        let Self {
            moved,
            from,
            to,
            char_offset,
        } = self;
        Moved {
            moved,
            from: from.into_core(by),
            to: to.into_core(by),
            char_offset,
        }
    }
}
