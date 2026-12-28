//! The join of what is read of one unit of text: its stretches of text and
//! its controls, in reading order, into the one list and the one text of an
//! answer, within an answer's limits. It makes no call.

use verbatim_model::{Format, MAX_CHUNK_BYTES};
use verbatim_protocol::peer::AppFailure;
use verbatim_protocol::peer::batch::{
    ControlStart, EndEdge, Inner, ListedText, MAX_CONTROLS, MAX_OPENING, MAX_RUNS, Piece,
    StartEdge, TextRun,
};

use crate::text::small;

/// The list has no room for what comes next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Full;

/// How the read of a unit ended.
#[derive(Clone, Copy, Debug)]
pub(super) enum Ended {
    /// The whole of it is read.
    Whole,
    /// The list has no more room: the rest is left out.
    Full,
    /// The rest is read as plain text alone, for this reason.
    Plain(AppFailure),
}

/// A control as it starts.
#[derive(Debug)]
pub(super) struct Start<C> {
    /// It.
    pub(super) control: C,
    /// Whether it starts here.
    pub(super) edge: StartEdge,
    /// What is in it.
    pub(super) inner: Inner,
    /// Whether its range is empty.
    pub(super) empty: bool,
}

/// A piece not yet joined: a place in the text is a count of UTF-16 units.
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "the runs are most of a list, so boxing them saves nothing"
)]
enum Part<C> {
    Start(Start<C>),
    /// Text up to `end`.
    Run {
        end: usize,
        format: Result<Format, AppFailure>,
    },
    End(EndEdge),
}

/// A control open where the list has got to.
#[derive(Clone, Copy, Debug)]
struct Level {
    /// Whether the list has its start, so takes its end.
    listed: bool,
    /// Whether text of it was read.
    passed: bool,
}

/// A place a read can stop at: strictly inside the innermost open control, or
/// inside the unit when none is open. So no control is left with none of its
/// text, nor with its end beyond the text it has.
#[derive(Clone, Copy, Debug)]
struct Clean {
    parts: usize,
    units: usize,
    /// How many controls with a start in the list are open there.
    listed: usize,
}

/// What is read of a unit so far.
#[derive(Debug)]
pub(super) struct List<C> {
    parts: Vec<Part<C>>,
    /// The runs' texts, joined as the application gives them, so that a
    /// character split between two runs is whole.
    units: Vec<u16>,
    /// The length `units` has as UTF-8, a split character counted as more.
    bytes: usize,
    /// The controls open, outermost first, below the unit itself.
    open: Vec<Level>,
    unit: Level,
    controls: usize,
    runs: usize,
    outer_missing: bool,
    clean: Option<Clean>,
}

/// How many controls and how many runs `pieces` have.
pub(super) fn counts<C>(pieces: &[Piece<C>]) -> (usize, usize) {
    let controls = pieces.iter().filter_map(Piece::control).count();
    (controls, pieces.iter().filter_map(Piece::run).count())
}

impl<C> List<C> {
    pub(super) const fn new() -> Self {
        Self {
            parts: Vec::new(),
            units: Vec::new(),
            bytes: 0,
            open: Vec::new(),
            unit: Level {
                listed: false,
                passed: false,
            },
            controls: 0,
            runs: 0,
            outer_missing: false,
            clean: None,
        }
    }

    /// Notes that what comes next, text or a control with some, may be left to
    /// a plain read, whose text is a run more.
    pub(super) fn note_clean(&mut self) {
        if self.runs < MAX_RUNS && self.open.last().unwrap_or(&self.unit).passed {
            self.clean = Some(Clean {
                parts: self.parts.len(),
                units: self.units.len(),
                listed: self.open.iter().filter(|level| level.listed).count(),
            });
        }
    }

    /// A control starts. One the application no longer has is `None`: what is
    /// in it is still read. Until there is text, only the innermost
    /// [`MAX_OPENING`] of the controls open are kept, so the text opens in no
    /// more, whatever empty ones are dropped, and there is room for it.
    pub(super) fn start(&mut self, start: Option<Start<C>>) -> Result<(), Full> {
        if start.is_some() {
            let open = self.open.iter().filter(|level| level.listed).count();
            if self.units.is_empty() && open == MAX_OPENING {
                self.leave_outermost();
            }
            if self.controls == MAX_CONTROLS {
                return Err(Full);
            }
        }
        self.open.push(Level {
            listed: start.is_some(),
            passed: false,
        });
        if let Some(start) = start {
            self.controls = self.controls.saturating_add(1);
            self.parts.push(Part::Start(start));
        }
        Ok(())
    }

    /// Leaves out the outermost control open and what is before the next one
    /// in it, which is controls with no text.
    fn leave_outermost(&mut self) {
        let mut open = Vec::new();
        for (place, part) in self.parts.iter().enumerate() {
            match part {
                Part::Start(_) => open.push(place),
                Part::End(_) => {
                    open.pop();
                }
                Part::Run { .. } => {}
            }
        }
        let next = open.get(1).copied().unwrap_or(self.parts.len());
        for part in self.parts.drain(..next) {
            match part {
                Part::Start(_) => self.controls = self.controls.saturating_sub(1),
                Part::Run { .. } => self.runs = self.runs.saturating_sub(1),
                Part::End(_) => {}
            }
        }
        self.outer_missing = true;
        if let Some(outermost) = self.open.iter_mut().find(|level| level.listed) {
            outermost.listed = false;
        }
    }

    /// The innermost open control ends.
    pub(super) fn end(&mut self, edge: EndEdge) {
        let Some(level) = self.open.pop() else {
            return;
        };
        if level.listed {
            self.parts.push(Part::End(edge));
        }
        if level.passed {
            self.pass();
        }
    }

    fn pass(&mut self) {
        self.open.last_mut().unwrap_or(&mut self.unit).passed = true;
    }

    /// Text of one formatting. Text formatted as the text just before it is
    /// joins it.
    pub(super) fn text(
        &mut self,
        units: &[u16],
        format: Result<Format, AppFailure>,
    ) -> Result<(), Full> {
        let end = self.units.len().saturating_add(units.len());
        match self.parts.last_mut() {
            Some(Part::Run { .. }) if units.is_empty() => return Ok(()),
            Some(Part::Run {
                end: last,
                format: same,
            }) if *same == format => *last = end,
            Some(Part::Run { .. } | Part::Start(_) | Part::End(_)) | None => {
                if self.runs == MAX_RUNS {
                    return Err(Full);
                }
                self.runs = self.runs.saturating_add(1);
                self.parts.push(Part::Run { end, format });
            }
        }
        if units.is_empty() {
            return Ok(());
        }
        self.units.extend_from_slice(units);
        let bytes = String::from_utf16_lossy(units).len();
        self.bytes = self.bytes.saturating_add(bytes);
        self.pass();
        if self.bytes > MAX_CHUNK_BYTES {
            Err(Full)
        } else {
            Ok(())
        }
    }

    /// The unit's list and text. `plain` is its whole text as a plain read
    /// gives it, which is answered when the list was full before any text.
    pub(super) fn joined(mut self, ended: Ended, plain: &str) -> ListedText<C> {
        let ended = match ended {
            Ended::Full if self.units.is_empty() && !plain.is_empty() => {
                Ended::Plain(AppFailure::Unreadable)
            }
            Ended::Whole | Ended::Full | Ended::Plain(_) => ended,
        };
        let mut open = self.open.iter().filter(|level| level.listed).count();
        if let Ended::Plain(_) = ended {
            open = self.go_back();
        }
        let whole = matches!(ended, Ended::Whole);
        drop_edge_empties(&mut self.parts, whole);
        let edge = match ended {
            // A read that ends whole leaves none open.
            Ended::Whole | Ended::Full => EndEdge::Later,
            Ended::Plain(_) => EndEdge::Unread,
        };
        self.parts.extend((0..open).map(|_| Part::End(edge)));
        if let Ended::Plain(why) = ended {
            self.units
                .extend(plain.encode_utf16().skip(self.units.len()));
            self.parts.push(Part::Run {
                end: self.units.len(),
                format: Err(why),
            });
        }
        merge_runs(&mut self.parts);
        if !self
            .parts
            .iter()
            .any(|part| matches!(part, Part::Run { .. }))
        {
            self.parts.push(Part::Run {
                end: self.units.len(),
                format: Ok(Format::default()),
            });
        }
        let (text, cut) = crate::text::chunk_text(&self.units);
        ListedText {
            pieces: placed(self.parts, &self.units, &text),
            text,
            outer_missing: self.outer_missing,
            truncated: cut || matches!(ended, Ended::Full),
        }
    }

    /// Drops what was read after the last clean place, and answers how many
    /// listed controls are open there. With none, nothing read is kept.
    fn go_back(&mut self) -> usize {
        let clean = self.clean.unwrap_or(Clean {
            parts: 0,
            units: 0,
            listed: 0,
        });
        if clean.parts == 0 {
            self.outer_missing = false;
        }
        self.parts.truncate(clean.parts);
        self.units.truncate(clean.units);
        // Text read after the place may have joined the run before it.
        if let Some(Part::Run { end, .. }) = self.parts.last_mut() {
            *end = clean.units;
        }
        clean.listed
    }
}

/// Drops each empty control that is the first or the last in what it is in, as
/// NVDA skips it (`NVDAObjects/UIA/__init__.py` 984 to 993), but counted among
/// the controls answered. One that gave text all the same is not empty. A read that ended before its whole is read does not
/// show which is the last where it stopped.
fn drop_edge_empties<C>(parts: &mut Vec<Part<C>>, whole: bool) {
    /// What is in one control: the place each starts, ends, and is empty.
    type Within = Vec<(usize, usize, bool)>;
    fn edges(within: &Within, last_known: bool, out: &mut Vec<(usize, usize)>) {
        let last = within.last().filter(|_| last_known);
        let edges = within.first().into_iter().chain(last);
        out.extend(
            edges
                .filter(|(.., empty)| *empty)
                .map(|(at, to, _)| (*at, *to)),
        );
    }
    let mut dropped = Vec::new();
    // Each control open, with where it starts in the list and in the text.
    let mut open: Vec<(usize, Option<usize>, Within)> = Vec::new();
    let mut text = 0;
    let mut top: Within = Vec::new();
    for (place, part) in parts.iter().enumerate() {
        match part {
            Part::Start(start) => {
                open.push((place, start.empty.then_some(text), Vec::new()));
            }
            Part::Run { end, .. } => text = *end,
            Part::End(_) => {
                let Some((at, empty, within)) = open.pop() else {
                    continue;
                };
                edges(&within, true, &mut dropped);
                let around = open.last_mut().map_or(&mut top, |(.., within)| within);
                around.push((at, place, empty == Some(text)));
            }
        }
    }
    for (.., within) in &open {
        edges(within, false, &mut dropped);
    }
    edges(&top, whole, &mut dropped);
    if dropped.is_empty() {
        return;
    }
    // One control dropped may be in another, so what is dropped goes on to the
    // furthest end of those that started.
    dropped.sort_unstable();
    let mut dropped = dropped.into_iter().peekable();
    let mut dropped_to = None;
    let mut place = 0..;
    parts.retain(|_| {
        let Some(place) = place.next() else {
            return true;
        };
        while let Some((_, to)) = dropped.next_if(|(at, _)| *at <= place) {
            dropped_to = dropped_to.max(Some(to));
        }
        dropped_to < Some(place)
    });
}

/// Makes one run of neighbours of equal formatting, which a control dropped
/// between them leaves.
fn merge_runs<C>(parts: &mut Vec<Part<C>>) {
    parts.dedup_by(|next, last| match (next, last) {
        (
            Part::Run { end, format },
            Part::Run {
                end: last,
                format: before,
            },
        ) if format == before => {
            *last = *end;
            true
        }
        _ => false,
    });
}

/// The pieces of `parts` with their places as byte offsets in `text`, what
/// `units` decodes to, cut. What is past the cut is dropped, and the controls
/// open there end later. A place inside a character is its start.
fn placed<C>(parts: Vec<Part<C>>, units: &[u16], text: &str) -> Vec<Piece<C>> {
    let mut decoded = char::decode_utf16(units.iter().copied())
        .map(|character| character.unwrap_or(char::REPLACEMENT_CHARACTER));
    let (mut at, mut byte) = (0_usize, 0_usize);
    let mut next = decoded.next();
    let mut pieces = Vec::with_capacity(parts.len());
    let mut open = 0_usize;
    for part in parts {
        match part {
            Part::Start(start) => {
                open = open.saturating_add(1);
                pieces.push(Piece::Start(ControlStart {
                    control: start.control,
                    edge: start.edge,
                    inner: start.inner,
                }));
            }
            Part::End(edge) => {
                open = open.saturating_sub(1);
                pieces.push(Piece::End(edge));
            }
            Part::Run { end, format } => {
                while let Some(character) = next {
                    let past = character.len_utf16().saturating_add(at);
                    if past > end {
                        break;
                    }
                    at = past;
                    byte = character.len_utf8().saturating_add(byte);
                    next = decoded.next();
                }
                let cut = byte > text.len();
                pieces.push(Piece::Run(TextRun {
                    end: small(byte.min(text.len())),
                    format,
                }));
                if cut {
                    pieces.extend((0..open).map(|_| Piece::End(EndEdge::Later)));
                    break;
                }
            }
        }
    }
    pieces
}

#[cfg(test)]
#[path = "list_tests.rs"]
mod tests;
