//! An utterance the reducer holds, the duty to end it, and its pieces.

use std::num::NonZeroUsize;
use std::sync::mpsc::Sender;

use serde::{Deserialize, Serialize};
use verbatim_model::{SpeechMark, TraceId, UtteranceId};
use verbatim_text::Segmenter;

use crate::driver::{IndexMark, SoundCue, SpeechItem, SpeechSequence};

/// The most characters a synthesizer is given at once.
pub const PIECE: NonZeroUsize = NonZeroUsize::new(1_000).unwrap();

/// An utterance and its trace, whose [`UtteranceEnd`] was dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Dropped {
    pub(super) utterance: UtteranceId,
    pub(super) trace: TraceId,
}

/// The duty to tell an utterance's one end, given up as it is told
/// ([`told`](Self::told)). It cannot be copied, and dropping it has the
/// reducer tell the end, which is a defect.
#[derive(Debug, Serialize, Deserialize)]
#[must_use]
pub(super) struct UtteranceEnd {
    utterance: UtteranceId,
    trace: TraceId,
    /// Where a drop says so; none once the end is told.
    #[serde(with = "super::saved::ends")]
    drops: Option<Sender<Dropped>>,
}

impl UtteranceEnd {
    pub(super) const fn new(
        utterance: UtteranceId,
        trace: TraceId,
        drops: Sender<Dropped>,
    ) -> Self {
        Self {
            utterance,
            trace,
            drops: Some(drops),
        }
    }

    pub(super) const fn utterance(&self) -> UtteranceId {
        self.utterance
    }

    pub(super) const fn trace(&self) -> TraceId {
        self.trace
    }

    /// The end is being told.
    pub(super) fn told(mut self) -> (UtteranceId, TraceId) {
        self.drops = None;
        (self.utterance, self.trace)
    }
}

impl Drop for UtteranceEnd {
    fn drop(&mut self) {
        if let Some(drops) = &self.drops {
            // With the reducer gone there is no one to tell.
            let _ = drops.send(Dropped {
                utterance: self.utterance,
                trace: self.trace,
            });
        }
    }
}

/// A place in an utterance's sequence: before its item `item`, or at the
/// byte `offset` of that item's text. Only this module makes one, so it is
/// never past the sequence's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(super) struct Place {
    item: usize,
    offset: usize,
}

impl Place {
    /// The start of any sequence.
    pub(super) const START: Self = Self { item: 0, offset: 0 };
}

/// Whether an utterance's start has been told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Started {
    No,
    Yes,
}

/// Whether a host ended while it owed a part of an utterance, which outlives
/// one such end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum HandedBack {
    Never,
    Once,
}

/// An utterance held.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Utterance {
    pub(super) end: UtteranceEnd,
    sequence: SpeechSequence,
    /// The last place reached: its start, a piece's end or a mark.
    from: Place,
    pub(super) started: Started,
    pub(super) handed_back: HandedBack,
}

/// A part of a sequence, as it is handed on.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Piece {
    /// What the host is given: the pitch in force first, where one is, and
    /// each sound as the mark of its place in the whole utterance.
    pub(super) sequence: SpeechSequence,
    /// Where the next one starts; none for the last.
    pub(super) rest: Option<Place>,
}

impl Utterance {
    pub(super) const fn new(sequence: SpeechSequence, end: UtteranceEnd) -> Self {
        Self {
            end,
            sequence,
            from: Place::START,
            started: Started::No,
            handed_back: HandedBack::Never,
        }
    }

    pub(super) const fn id(&self) -> UtteranceId {
        self.end.utterance()
    }

    pub(super) const fn trace(&self) -> TraceId {
        self.end.trace()
    }

    /// The last place reached.
    pub(super) const fn from(&self) -> Place {
        self.from
    }

    /// `place` was reached.
    pub(super) fn reached(&mut self, place: Place) {
        self.from = self.from.max(place);
    }

    /// `mark` was reached.
    pub(super) fn reached_mark(&mut self, mark: SpeechMark) {
        let of = SpeechItem::Mark(IndexMark::Speech(mark));
        if let Some(item) = self.sequence.items.iter().position(|item| *item == of) {
            self.reached(Place {
                item: item.saturating_add(1),
                offset: 0,
            });
        }
    }

    /// Its last mark, if it was not reached.
    pub(super) fn last_mark_unreached(&self) -> Option<SpeechMark> {
        let items = self.sequence.items.iter().enumerate().rev();
        let mut marks = items.filter_map(|(at, item)| match item {
            SpeechItem::Mark(IndexMark::Speech(mark)) => Some((at, *mark)),
            SpeechItem::Mark(IndexMark::Sound(_))
            | SpeechItem::Text(_)
            | SpeechItem::Pitch(_)
            | SpeechItem::Sound(_) => None,
        });
        let (at, mark) = marks.next()?;
        (at >= self.from.item).then_some(mark)
    }

    /// The sound at the place [`Piece::sequence`] gives the mark `index`.
    pub(super) fn sound(&self, index: u32) -> Option<&SoundCue> {
        let sounds = self.sequence.items.iter().filter_map(|item| match item {
            SpeechItem::Sound(cue) => Some(cue),
            SpeechItem::Text(_) | SpeechItem::Mark(_) | SpeechItem::Pitch(_) => None,
        });
        sounds.into_iter().nth(usize::try_from(index).ok()?)
    }

    /// The piece that starts at `from`: all that is left, or at most
    /// [`PIECE`] characters of its text, cut where
    /// [`piece_end`](Segmenter::piece_end) says. A mark, a sound or a pitch
    /// change at a cut goes with the piece after it.
    pub(super) fn piece(&self, from: Place) -> Piece {
        let rest = self.cut_after(from);
        let mut items = Vec::new();
        if let Some(pitch) = self.pitch_at(from) {
            items.push(SpeechItem::Pitch(pitch));
        }
        let mut sound: u32 = 0;
        for (at, item) in self.sequence.items.iter().enumerate() {
            let starts = if at == from.item { from.offset } else { 0 };
            let ends = rest.filter(|rest| rest.item == at);
            let within = at >= from.item
                && rest.is_none_or(|rest| at < rest.item || (at == rest.item && rest.offset > 0));
            match item {
                SpeechItem::Text(text) if within => {
                    let ends = ends.map_or(text.len(), |rest| rest.offset);
                    let text = text.get(starts..ends).unwrap_or_default();
                    items.push(SpeechItem::Text(text.to_owned()));
                }
                SpeechItem::Sound(_) => {
                    if within {
                        items.push(SpeechItem::Mark(IndexMark::Sound(sound)));
                    }
                    sound = sound.saturating_add(1);
                }
                SpeechItem::Mark(_) | SpeechItem::Pitch(_) if within => items.push(item.clone()),
                SpeechItem::Text(_) | SpeechItem::Mark(_) | SpeechItem::Pitch(_) => {}
            }
        }
        Piece {
            sequence: SpeechSequence {
                utterance: self.sequence.utterance,
                trace_id: self.sequence.trace_id,
                language: self.sequence.language.clone(),
                items,
            },
            rest,
        }
    }

    /// The pitch change in force at `place`, none for the configured pitch.
    fn pitch_at(&self, place: Place) -> Option<i32> {
        let before = self.sequence.items.get(..place.item)?;
        let pitch = before.iter().rev().find_map(|item| match item {
            SpeechItem::Pitch(pitch) => Some(*pitch),
            SpeechItem::Text(_) | SpeechItem::Mark(_) | SpeechItem::Sound(_) => None,
        });
        pitch.filter(|pitch| *pitch != 0)
    }

    /// Where the piece that starts at `from` ends, none where it is the
    /// last. The text of its items is judged as one, since a mark or a pitch
    /// change can stand in a sentence, or a word.
    fn cut_after(&self, from: Place) -> Option<Place> {
        // Each text from `from` on, up to one character past a piece.
        let mut window = String::new();
        let mut texts = Vec::new();
        let mut left = PIECE.get().saturating_add(1);
        for (at, item) in self.sequence.items.iter().enumerate().skip(from.item) {
            let SpeechItem::Text(text) = item else {
                continue;
            };
            let starts = if at == from.item { from.offset } else { 0 };
            texts.push((at, starts, window.len()));
            for character in text.get(starts..).unwrap_or_default().chars().take(left) {
                window.push(character);
                left = left.saturating_sub(1);
            }
            if left == 0 {
                break;
            }
        }
        let language = self.sequence.language.as_deref();
        let end = Segmenter::new().piece_end(&window, PIECE, language)?;
        let (item, starts, within) = texts.into_iter().rev().find(|(.., at)| *at < end)?;
        let offset = starts.saturating_add(end.saturating_sub(within));
        let whole = matches!(self.sequence.items.get(item),
            Some(SpeechItem::Text(text)) if offset >= text.len());
        Some(if whole {
            Place {
                item: item.saturating_add(1),
                offset: 0,
            }
        } else {
            Place { item, offset }
        })
    }
}
