//! The answers that hold references to a text's positions and selections,
//! each as a message has it and as Core holds it
//! (`docs/design/typed-protocol.md`, section 3.1). A field added to one
//! does not compile until the other, and the turn between them, has it.

use serde::{Deserialize, Serialize};
use verbatim_names_ids::NamesIds;

use super::program::NonEmpty;
use super::reference::{Anchor, Baseline, CoreRef, Holding, IntoCore, ReaderRef};
use verbatim_model::{EditSelection, FormatRun, LanguageRun, MAX_CHUNK_BYTES, TextUnit};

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

/// One unit of text.
#[derive(Debug)]
pub struct Chunk {
    /// The unit.
    pub unit: TextUnit,
    /// The text, at most [`MAX_CHUNK_BYTES`].
    pub text: String,
    /// Its start.
    pub start: CoreRef<Anchor>,
    /// The byte offset of the point the read was about.
    pub offset: u32,
    /// The languages of spans of it.
    pub languages: Vec<LanguageRun>,
    /// The formatting of stretches of it.
    pub formats: Vec<FormatRun>,
    /// Whether it is known to be the text's first.
    pub first: bool,
    /// Whether it is known to be the text's last.
    pub last: bool,
    /// Whether it was cut.
    pub truncated: bool,
}

/// A [`Chunk`] in a message. One whose offsets are not character boundaries
/// of its text does not decode.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
#[serde(try_from = "ChunkFields")]
pub struct ReaderChunk {
    /// The unit.
    pub unit: TextUnit,
    /// The text, at most [`MAX_CHUNK_BYTES`].
    pub text: String,
    /// Its start.
    pub start: ReaderRef<Anchor>,
    /// The byte offset of the point the read was about.
    pub offset: u32,
    /// The languages of spans of it.
    pub languages: Vec<LanguageRun>,
    /// The formatting of stretches of it.
    pub formats: Vec<FormatRun>,
    /// Whether it is known to be the text's first.
    pub first: bool,
    /// Whether it is known to be the text's last.
    pub last: bool,
    /// Whether it was cut.
    pub truncated: bool,
}

/// A [`ReaderChunk`] before its offsets are checked.
#[derive(Deserialize)]
struct ChunkFields {
    unit: TextUnit,
    text: String,
    start: ReaderRef<Anchor>,
    offset: u32,
    languages: Vec<LanguageRun>,
    formats: Vec<FormatRun>,
    first: bool,
    last: bool,
    truncated: bool,
}

impl TryFrom<ChunkFields> for ReaderChunk {
    type Error = &'static str;

    fn try_from(fields: ChunkFields) -> Result<Self, Self::Error> {
        let at = |offset: u32| {
            usize::try_from(offset).is_ok_and(|offset| fields.text.is_char_boundary(offset))
        };
        let languages = fields.languages.iter().map(|run| (run.start, run.end));
        let formats = fields.formats.iter().map(|run| (run.start, run.end));
        if fields.text.len() > MAX_CHUNK_BYTES {
            return Err("a chunk is longer than the most one carries");
        }
        if !at(fields.offset)
            || languages
                .chain(formats)
                .any(|(start, end)| start > end || !at(start) || !at(end))
        {
            return Err("a chunk's offset is not a character boundary of its text");
        }
        Ok(Self {
            unit: fields.unit,
            text: fields.text,
            start: fields.start,
            offset: fields.offset,
            languages: fields.languages,
            formats: fields.formats,
            first: fields.first,
            last: fields.last,
            truncated: fields.truncated,
        })
    }
}

impl IntoCore for ReaderChunk {
    type Core = Chunk;

    fn into_core(self, by: &mut Holding<'_>) -> Chunk {
        let Self {
            unit,
            text,
            start,
            offset,
            languages,
            formats,
            first,
            last,
            truncated,
        } = self;
        Chunk {
            unit,
            text,
            start: start.into_core(by),
            offset,
            languages,
            formats,
            first,
            last,
            truncated,
        }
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
    pub chunks: NonEmpty<ReaderChunk>,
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
    pub line: ReaderChunk,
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
