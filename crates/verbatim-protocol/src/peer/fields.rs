//! Text with the controls it is in and its formatting: NVDA's
//! `getTextWithFields` (`textInfos/__init__.py` 449), as a flat list in reading
//! order, in a message and as Core holds it. The list is checked once, as it
//! is made or decoded, so that whoever holds one can walk it without testing
//! its balance (`docs/design/rewrite/text-with-formatting.md`).

use serde::{Deserialize, Serialize};
use verbatim_model::Format;
use verbatim_names_ids::NamesIds;
use verbatim_windows_calls::failure::AppFailure;

use super::batch::Malformed;
use super::ids::{NamesIds, SeenRef};
use super::program::NonEmpty;
use super::reference::{FormattedTextNodeRef, Holding};
use super::set::PropertySet;
use super::step::Found;
use super::text_answers::{Chunk, OfText, ReaderChunk, rounded_in};
use super::walk_answers::ReaderNodeAnswer;

/// The most controls one list holds, a stand-in counting as one.
pub const MAX_CONTROLS: usize = 2048;

/// The most runs one list holds, a stand-in's among them.
pub const MAX_RUNS: usize = 2048;

/// The most opening controls, those before the first run, stand-in or end:
/// deeper text keeps its innermost ones, so there is always room for text.
pub const MAX_OPENING: usize = 1024;

/// A piece of the list. `C` is a control as it is held: a [`Found`], or a
/// node's answer in a message.
#[derive(Debug, Serialize, Deserialize)]
pub enum Piece<C> {
    /// A control starts.
    Start(ControlStart<C>),
    /// Text.
    Run(TextRun),
    /// A leaf with no text, whole: its run only marks its place. It has no
    /// end.
    StandIn {
        /// It.
        control: C,
        /// Its place.
        run: TextRun,
    },
    /// The last control started that is not yet ended ends.
    End(EndEdge),
}

/// A control's start.
#[derive(Debug, Serialize, Deserialize)]
pub struct ControlStart<C> {
    /// The control.
    pub control: C,
    /// Whether it starts at this place.
    pub edge: StartEdge,
    /// What is in it.
    pub inner: Inner,
}

/// Where a control starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartEdge {
    /// At this place.
    Here,
    /// Before what was read.
    Earlier,
}

/// Where a control ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EndEdge {
    /// At this place.
    Here,
    /// Beyond what was read.
    Later,
    /// The source did not ask.
    Unread,
}

/// What is between a control's start and its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Inner {
    /// Text and controls, each read in turn.
    Contents,
    /// A leaf's own text and nothing else, which is real text.
    LeafText,
}

/// Text of one formatting, from the last run's end to `end`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextRun {
    /// A byte offset in the chunk's text.
    pub end: u32,
    /// Its formatting. `Err` when the text is plain: its formatting, or which
    /// controls are in it, could not be read, or time ran short.
    pub format: Result<Format, AppFailure>,
}

// Written by hand, since Core holds a piece with a control that names no
// message's id, so the type itself cannot ask that its control does.
impl<C: NamesIds> NamesIds for Piece<C> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        match self {
            Self::Start(ControlStart {
                control,
                edge: _,
                inner: _,
            })
            | Self::StandIn { control, run: _ } => control.names_ids(seen),
            Self::Run(_) | Self::End(_) => {}
        }
    }
}

impl<C> Piece<C> {
    /// Its run, when it is one or has one.
    #[must_use]
    pub const fn run(&self) -> Option<&TextRun> {
        match self {
            Self::Run(run) | Self::StandIn { run, .. } => Some(run),
            Self::Start(_) | Self::End(_) => None,
        }
    }

    /// Its control, when it starts or is one.
    #[must_use]
    pub const fn control(&self) -> Option<&C> {
        match self {
            Self::Start(ControlStart { control, .. }) | Self::StandIn { control, .. } => {
                Some(control)
            }
            Self::Run(_) | Self::End(_) => None,
        }
    }

    /// It with its control as `keep` gives it.
    pub fn with_control<D>(self, keep: impl FnOnce(C) -> D) -> Piece<D> {
        let Ok(piece) = self.turned(|control| Ok::<_, std::convert::Infallible>(keep(control)));
        piece
    }

    /// It with its control as `turn` gives it.
    fn turned<D, E>(self, turn: impl FnOnce(C) -> Result<D, E>) -> Result<Piece<D>, E> {
        Ok(match self {
            Self::Start(ControlStart {
                control,
                edge,
                inner,
            }) => Piece::Start(ControlStart {
                control: turn(control)?,
                edge,
                inner,
            }),
            Self::Run(run) => Piece::Run(run),
            Self::StandIn { control, run } => Piece::StandIn {
                control: turn(control)?,
                run,
            },
            Self::End(edge) => Piece::End(edge),
        })
    }
}

/// Whether `pieces` are balanced and within their limits. Nothing is asked of
/// a list whose outer controls are left out: it opens in the most controls one
/// carries, or in fewer when some of those went during the read and were
/// dropped.
fn check<C>(pieces: &[Piece<C>]) -> Result<(), &'static str> {
    // What is in each control started and not yet ended, outermost first.
    let mut open: Vec<Inner> = Vec::new();
    for piece in pieces {
        let within = open.last();
        if piece.control().is_some() && within == Some(&Inner::LeafText) {
            return Err("a control is inside a leaf");
        }
        match piece {
            Piece::Start(start) => open.push(start.inner),
            Piece::End(_) => {
                open.pop().ok_or("a control ends that did not start")?;
            }
            Piece::Run(_) | Piece::StandIn { .. } => {}
        }
    }
    if !open.is_empty() {
        return Err("a control that started does not end");
    }
    let runs = pieces.iter().filter_map(Piece::run).count();
    if runs == 0 {
        return Err("the text has no run");
    }
    if runs > MAX_RUNS || pieces.iter().filter_map(Piece::control).count() > MAX_CONTROLS {
        return Err("the text has more controls or runs than the most one carries");
    }
    let starts = pieces.iter().map(|piece| matches!(piece, Piece::Start(_)));
    let opening = starts.take_while(|starts| *starts).count();
    if opening > MAX_OPENING {
        return Err("the text opens in more controls than the most one carries");
    }
    Ok(())
}

/// A [`Fields`] in a message. One that is not balanced or passes a limit is
/// neither made nor decoded.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
#[serde(try_from = "ListFields")]
pub struct ReaderFields {
    pieces: Vec<Piece<ReaderNodeAnswer<FormattedTextNodeRef>>>,
    outer_missing: bool,
}

/// A [`ReaderFields`] before it is checked.
#[derive(Deserialize)]
struct ListFields {
    pieces: Vec<Piece<ReaderNodeAnswer<FormattedTextNodeRef>>>,
    outer_missing: bool,
}

impl TryFrom<ListFields> for ReaderFields {
    type Error = &'static str;

    fn try_from(fields: ListFields) -> Result<Self, Self::Error> {
        Self::new(fields.pieces, fields.outer_missing)
    }
}

impl ReaderFields {
    /// The list of `pieces`, with whether outer controls were left out, the
    /// text being too deep.
    ///
    /// # Errors
    ///
    /// What the list breaks: it is not balanced, has something other than
    /// text in a leaf, has no run, or passes a limit.
    pub fn new(
        pieces: Vec<Piece<ReaderNodeAnswer<FormattedTextNodeRef>>>,
        outer_missing: bool,
    ) -> Result<Self, &'static str> {
        check(&pieces)?;
        Ok(Self {
            pieces,
            outer_missing,
        })
    }

    /// The list, in reading order.
    #[must_use]
    pub fn pieces(&self) -> &[Piece<ReaderNodeAnswer<FormattedTextNodeRef>>] {
        &self.pieces
    }

    /// Its controls.
    pub(super) fn controls(&self) -> impl Iterator<Item = &ReaderNodeAnswer<FormattedTextNodeRef>> {
        self.pieces.iter().filter_map(Piece::control)
    }

    /// The list as Core holds it, each control read as the set `S`.
    fn parse<S: PropertySet>(self, by: &mut Holding<'_>) -> Result<Fields<S>, Malformed> {
        let pieces = self.pieces.into_iter();
        let pieces = pieces.map(|piece| piece.turned(|control| Found::parse(control, by)));
        Ok(Fields {
            pieces: pieces.collect::<Result<_, _>>()?,
            outer_missing: self.outer_missing,
        })
    }
}

impl OfText for ReaderFields {
    /// The runs go forward by whole characters, to the text's end.
    fn fits(&self, text: &str) -> bool {
        let mut last = 0;
        for run in self.pieces.iter().filter_map(Piece::run) {
            let end = usize::try_from(run.end).ok();
            let Some(end) = end.filter(|end| *end >= last && text.is_char_boundary(*end)) else {
                return false;
            };
            last = end;
        }
        last == text.len()
    }

    fn rounded(mut self, text: &str) -> Self {
        for piece in &mut self.pieces {
            if let Piece::Run(run) | Piece::StandIn { run, .. } = piece {
                run.end = rounded_in(text, run.end);
            }
        }
        self
    }
}

/// The controls and the formatting of a text: balanced, in reading order and
/// within its limits. Only the parse of a decoded answer and
/// [`Chunk::unformatted`] make one:
///
/// ```compile_fail,E0451
/// use verbatim_protocol::peer::step::Fields;
///
/// fn unbalanced<S>() -> Fields<S> {
///     Fields { pieces: Vec::new(), outer_missing: false }
/// }
/// ```
#[derive(Debug)]
pub struct Fields<S> {
    pieces: Vec<Piece<Found<S, FormattedTextNodeRef>>>,
    /// Whether outer controls were left out, the text being too deep.
    outer_missing: bool,
}

impl<S> Fields<S> {
    /// The list, in reading order.
    #[must_use]
    pub fn pieces(&self) -> &[Piece<Found<S, FormattedTextNodeRef>>] {
        &self.pieces
    }

    /// Whether outer controls were left out, the text being too deep.
    #[must_use]
    pub const fn outer_missing(&self) -> bool {
        self.outer_missing
    }
}

impl Chunk {
    /// The chunk as speech takes it: one run, in no control, of formatting
    /// its source does not give.
    #[must_use]
    pub fn unformatted<S>(self) -> Chunk<Fields<S>> {
        // At most `MAX_CHUNK_BYTES`, as each chunk that decodes is.
        let end = u32::try_from(self.text.len()).unwrap_or(u32::MAX);
        let run = TextRun {
            end,
            format: Ok(Format::default()),
        };
        self.with_fields(Fields {
            pieces: vec![Piece::Run(run)],
            outer_missing: false,
        })
    }
}

/// A [`ReadTextWithFormatting`](super::step::ReadTextWithFormatting)'s
/// answer.
#[derive(Debug)]
pub struct FormattedChunks<S> {
    /// The units, at least one: a read that finds none fails.
    pub chunks: NonEmpty<Chunk<Fields<S>>>,
    /// The first chunk's character offset, the code points before it from
    /// the text's start, when asked.
    pub char_offset: Option<u32>,
}

/// A [`FormattedChunks`] in a message.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderFormattedChunks {
    /// The units, at least one: a read that finds none fails.
    pub chunks: NonEmpty<ReaderChunk<ReaderFields>>,
    /// The first chunk's character offset, the code points before it from
    /// the text's start, when asked.
    pub char_offset: Option<u32>,
}

impl ReaderFormattedChunks {
    /// The answer as Core holds it, each control read as the set `S`.
    ///
    /// # Errors
    ///
    /// [`Malformed`] when a control's properties are not those of `S`.
    pub(super) fn parse<S: PropertySet>(
        self,
        by: &mut Holding<'_>,
    ) -> Result<FormattedChunks<S>, Malformed> {
        let Self {
            chunks,
            char_offset,
        } = self;
        let chunks = chunks.try_map(|chunk| chunk.parse(by, ReaderFields::parse))?;
        Ok(FormattedChunks {
            chunks,
            char_offset,
        })
    }
}
