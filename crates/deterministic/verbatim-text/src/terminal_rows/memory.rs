//! The memory: a read taken in, its history trimmed, and its screens set aside
//! and taken back.

use std::collections::BTreeMap;

use super::anchors::line_start;
use super::classify::remember;
use super::hashing::shows_text;
use super::matching::{
    Aligned, align_read, align_screen, all_new, isize_of, keep_places, line_offset, positions,
    refind,
};
use super::splitting::{caret_row, grew_from, lines, measure, split_rows};
use super::{
    Anchor, LingerId, Lost, MARKS, NewRow, OldRow, Outcome, Read, ReadCaret, ReadStart, Row, Rows,
    Screen, Switch,
};

/// The screen a new screen replaced ("The aside screen"): for each text of
/// its rows with text, the hash and the least distance from the document's
/// end a row with it had at that read, 1 for the last row. Kept for
/// recognition only, to tell that screen coming back from a flood; never
/// spoken. Its command marks are set aside with it, each by its place
/// counted from that read's end, and come back at those places when the
/// screen does ("Features and settings"): the screen that replaced it,
/// such as a full-screen program's, starts at the document's start, where
/// a mark kept at its place would lie above that start and be dropped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct Aside {
    rows: BTreeMap<u64, usize>,
    marks: Vec<Anchor>,
    /// How many rows the read the marks are counted in held.
    total: usize,
}

impl Aside {
    /// The aside screen of `memory`, the last read's screen and history
    /// block, which a new screen replaced.
    fn of(memory: &Screen) -> Self {
        let total = memory.rows.len();
        let mut rows = BTreeMap::new();
        for (at, row) in memory.rows.iter().enumerate() {
            if !row.is_blank() {
                let distance = total.saturating_sub(at);
                rows.entry(row.hash)
                    .and_modify(|kept: &mut usize| *kept = (*kept).min(distance))
                    .or_insert(distance);
            }
        }
        Self {
            rows,
            marks: memory.marks.clone(),
            total: memory.total(),
        }
    }

    /// Whether a row with text of the aside screen is in `rows`, a read to
    /// the document's end, at its place or higher: no nearer the
    /// document's end than it was, since rows move only up and the end
    /// only down.
    fn found(&self, rows: &[Row]) -> bool {
        let total = rows.len();
        rows.iter().enumerate().any(|(at, row)| {
            !row.is_blank()
                && self
                    .rows
                    .get(&row.hash)
                    .is_some_and(|&distance| total.saturating_sub(at) >= distance)
        })
    }
}

/// The memory of one terminal ("The memory"), kept while the terminal
/// exists, across focus changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TerminalMemory {
    screen: Option<Screen>,
    /// The screen the last new screen replaced ("The aside screen"), until
    /// a read keeps something of the last read with its own screen below
    /// the document's start, or another new screen replaces it.
    aside: Option<Aside>,
    /// The number the next row to linger gets ([`LingerId`]).
    next_linger: u64,
    /// The number the next place gets ([`TerminalMemory::add_place`]).
    next_place: u64,
}

impl TerminalMemory {
    /// An empty memory, before the terminal's first read.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many rows the next read takes above its start ("The read"): one
    /// screen, as the last read found it; none before the first.
    #[must_use]
    pub fn above(&self) -> usize {
        self.height()
    }

    /// The screen's height in rows as the last read the memory took found
    /// it; 0 before the first.
    #[must_use]
    pub fn height(&self) -> usize {
        self.screen.as_ref().map_or(0, |screen| screen.height)
    }

    /// The screen's width in cells as the last read the memory took found
    /// it; 0 before the first.
    #[must_use]
    pub fn width(&self) -> usize {
        self.screen.as_ref().map_or(0, |screen| screen.width)
    }

    /// The caret as the last read the memory took found it, when it was in
    /// that read: a read with no text leaves it, as it leaves the rows.
    #[must_use]
    pub fn caret(&self) -> Option<ReadCaret> {
        self.screen.as_ref().and_then(|screen| screen.caret)
    }

    /// Whether the last read the memory took started at the document's
    /// start.
    #[must_use]
    pub fn at_document_start(&self) -> bool {
        self.screen
            .as_ref()
            .is_some_and(|screen| screen.at_document_start)
    }

    /// The rows of the last read, counted from its first row, of which
    /// the memory keeps those from a screen above the next read's start on
    /// once the read is trimmed ([`TerminalMemory::trim`]).
    #[must_use]
    pub fn rows(&self) -> Rows<'_> {
        self.screen.as_ref().map_or(
            Rows {
                above: 0,
                kept: &[],
            },
            |screen| Rows {
                above: screen.skipped,
                kept: &screen.rows,
            },
        )
    }

    /// The row of the last read from which the memory keeps rows once the
    /// read is trimmed: a screen above the next read's start.
    #[must_use]
    pub fn first_kept(&self) -> usize {
        self.screen.as_ref().map_or(0, |screen| {
            screen.skipped.saturating_add(screen.trim_point())
        })
    }

    /// Keeps of the last read only what the next read needs: a screen above
    /// the next read's start and the rows below it. The reading rules call
    /// it once
    /// they have handled a read, and every read first trims what the last
    /// left; the rows keep their places, so nothing counted from the last
    /// read's first row moves. Returns how many rows it dropped.
    pub fn trim(&mut self) -> usize {
        self.screen.as_mut().map_or(0, Screen::trim)
    }

    /// An anchor on row `row` of the last read at `column`, clamped to the
    /// row's text, when the memory keeps the row.
    #[must_use]
    pub fn anchor(&self, row: usize, column: usize) -> Option<Anchor> {
        let screen = self.screen.as_ref()?;
        let found = screen.row(row)?;
        Some(Anchor {
            row: isize_of(row),
            column: column.min(found.text.chars().count()),
            line_hash: found.line_hash,
        })
    }

    /// Keeps a place at `anchor`, a position the caller holds in the
    /// terminal's text, such as the start of a row of text it sent on, and
    /// returns its number. A place moves with its row, and is dropped on a
    /// new screen or when its row cannot be followed, as when the history
    /// overflowed and its line was not found again. Before the first read
    /// it is only numbered.
    pub fn add_place(&mut self, anchor: Anchor) -> u64 {
        self.next_place = self.next_place.saturating_add(1);
        let number = self.next_place;
        if let Some(screen) = &mut self.screen {
            screen.places.push((number, anchor));
        }
        number
    }

    /// Where place `number` is now, `None` once it was dropped
    /// ([`TerminalMemory::add_place`]).
    #[must_use]
    pub fn place(&self, number: u64) -> Option<Anchor> {
        let screen = self.screen.as_ref()?;
        screen
            .places
            .iter()
            .find(|(kept, _)| *kept == number)
            .map(|(_, anchor)| *anchor)
    }

    /// Forgets place `number`.
    pub fn drop_place(&mut self, number: u64) {
        if let Some(screen) = &mut self.screen {
            screen.places.retain(|(kept, _)| *kept != number);
        }
    }

    /// The command marks, in the order they were set.
    #[must_use]
    pub fn marks(&self) -> &[Anchor] {
        self.screen.as_ref().map_or(&[], |screen| &screen.marks)
    }

    /// Sets a command mark on the line holding row `row` of the last read,
    /// at the line's first row, or the first row kept of it, unless one is
    /// there already, and returns the mark there. The oldest mark goes past
    /// [`MARKS`]. Does nothing before the first read or on a row the memory
    /// does not keep.
    pub fn add_mark(&mut self, row: usize) -> Option<Anchor> {
        let screen = self.screen.as_mut()?;
        let index = screen.index(row)?;
        let first = line_start(&screen.rows, index);
        let mark = Anchor {
            row: isize_of(screen.skipped.saturating_add(first)),
            column: 0,
            line_hash: screen.rows.get(first)?.line_hash,
        };
        if !screen.marks.contains(&mark) {
            if screen.marks.len() >= MARKS {
                screen.marks.remove(0);
            }
            screen.marks.push(mark);
        }
        screen.newest_mark = Some(mark);
        Some(mark)
    }

    /// The rows lingering as the last read left them, by their numbers:
    /// none before a first read ("Lingering").
    #[must_use]
    pub fn lingering_ids(&self) -> Vec<LingerId> {
        self.screen
            .as_ref()
            .map_or_default(|screen| screen.lingering.iter().map(|row| row.id).collect())
    }

    /// The command mark [`TerminalMemory::add_mark`] set or returned last,
    /// where it is now: followed across reads as every mark is, and `None`
    /// once it is dropped, by a read or [`TerminalMemory::replace_mark`].
    #[must_use]
    pub fn newest_mark(&self) -> Option<Anchor> {
        self.screen.as_ref()?.newest_mark
    }

    /// Puts command mark `mark` at `to`, where its line was found when a
    /// command looked for it, or drops it with `None` ("Features and
    /// settings"). Does nothing when there is no such mark.
    pub fn replace_mark(&mut self, mark: Anchor, to: Option<Anchor>) {
        let Some(screen) = &mut self.screen else {
            return;
        };
        let Some(at) = screen.marks.iter().position(|kept| *kept == mark) else {
            return;
        };
        if screen.newest_mark == Some(mark) {
            screen.newest_mark = to;
        }
        match to {
            Some(to) => {
                if let Some(kept) = screen.marks.get_mut(at) {
                    *kept = to;
                }
            }
            None => {
                screen.marks.remove(at);
            }
        }
    }

    /// Aligns `read` with the memory, and takes it as the memory's last
    /// read, unless [`Outcome::count_read`] leaves it to the caller or
    /// [`Outcome::blank`] says its screen shows no text; `report` is
    /// whether new output is reported, without which a lost read is left to
    /// the caller to start the memory again. What the last read left
    /// untrimmed is trimmed first ([`TerminalMemory::trim`]).
    pub fn read(&mut self, read: &Read, report: bool) -> Outcome {
        self.trim();
        let last_height = self.screen.as_ref().map(|screen| screen.height);
        let (width, height) = measure(&read.screen, &read.caret_line, last_height);
        let rows = split_rows(&read.text, width);
        let caret = caret_row(rows.len(), read.caret_rows_to_end);
        let shape = Outcome {
            caret,
            width,
            height,
            ..Outcome::default()
        };
        let Some(current) = self.screen.take() else {
            // A first read takes only the screen: when the document goes on
            // above it, it is read again with its history block, as the
            // read says it was asked, however many reads were lost between.
            let asked = match read.start {
                ReadStart::HistoryBlock { height } => height.get(),
                _ if read.above == 0 && !read.at_document_start => {
                    return Outcome {
                        history_block: true,
                        ..shape
                    };
                }
                ReadStart::First
                | ReadStart::Kept
                | ReadStart::Other
                | ReadStart::Refused
                | ReadStart::Counted { .. } => 0,
            };
            let next = Screen::fresh(rows, read, (width, height), asked);
            let outcome = Outcome {
                first: true,
                rows: vec![NewRow::New; next.rows.len()],
                lines: lines(&next.rows),
                ..shape
            };
            self.screen = Some(next);
            return outcome;
        };
        // A changed width or height rewraps every row: the memory starts
        // again ("Starting again").
        if (width, height) != (current.width, current.height) {
            return self.start_again(&current, rows, read, &shape);
        }
        // A read whose screen shows no text where the last read's had text
        // is a read between a program's clear and its reprint: it changes
        // nothing ("A read with no text"), where the next read starts
        // included, which the caller keeps as the last read placed it.
        if current.shows_text && !shows_text(&read.screen) {
            self.screen = Some(current);
            return Outcome {
                blank: true,
                ..shape
            };
        }
        let had_text = current.rows.iter().any(|row| !row.is_blank());
        let refused = !read.start.kept();
        let trusted = !refused && positions(&current, &rows, read);
        let aligned = align_read(&current, &rows, read, caret, trusted);
        let shape = Outcome {
            by_text: !trusted,
            rewritten: if refused {
                aligned.kept_text || aligned.paired
            } else {
                !trusted && aligned.fixed > aligned.place
            },
            ..shape
        };
        // Whether this is a different screen: nothing of the last read
        // survives, rows below the caret included, and the read's own screen
        // starts at the document's start, or the screen a new screen
        // replaced is back ("Screens", "The aside screen"). With neither,
        // it is a clear followed by more than a screen of output, a flood
        // past the buffer, or a program closing over history whose page kept
        // no row of the aside screen: a lost read.
        let nothing = had_text && !aligned.kept_text && !aligned.paired;
        if nothing && (read.alternate || self.aside_found(&rows)) {
            return self.screens(&current, rows, read, &shape);
        }
        // A lost read: a read that keeps nothing in any other case, or
        // positions not trusted, the start not refused, and nothing the
        // last read had at or above the caret kept, or kept equally well at
        // more than one place ("A lost read"). With new output reported, it
        // is handled within itself, but after a start that shrank, whose
        // rows above the read a count read counts first; without, the
        // caller starts the memory again.
        let lost = !trusted && !refused && had_text && (aligned.lost() || aligned.ambiguous);
        let at = ((width, height), caret);
        if nothing || lost {
            let (aligned, lost) = match read.start {
                _ if lost && aligned.ambiguous && report => (
                    align_screen(&current, (&rows, height), read, caret),
                    Lost::Uncounted,
                ),
                ReadStart::Counted { rows_above } => {
                    (all_new(aligned), Lost::About { above: rows_above })
                }
                _ if read.start == ReadStart::Refused || !report => {
                    self.screen = Some(current);
                    return Outcome {
                        count_read: true,
                        ..shape
                    };
                }
                ReadStart::First
                | ReadStart::HistoryBlock { .. }
                | ReadStart::Kept
                | ReadStart::Other
                | ReadStart::Refused => (all_new(aligned), Lost::MoreThan),
            };
            self.drop_aside(&aligned, read);
            let shape = Outcome {
                lost: Some(lost),
                by_text: true,
                ..shape
            };
            let (mut next, lingered) =
                remember(&current, (rows, &aligned, read), at, &mut self.next_linger);
            if !refused {
                keep_places(&mut next, &current, &aligned);
            }
            return self.finish(&current, (next, lingered), &aligned, &shape, Switch::None);
        }
        self.drop_aside(&aligned, read);
        let (next, lingered) =
            remember(&current, (rows, &aligned, read), at, &mut self.next_linger);
        self.finish(&current, (next, lingered), &aligned, &shape, Switch::None)
    }

    /// Whether the aside screen is in `rows` ([`Aside::found`]).
    fn aside_found(&self, rows: &[Row]) -> bool {
        self.aside.as_ref().is_some_and(|aside| aside.found(rows))
    }

    /// Drops the aside screen when `read`, aligned as `aligned`, kept
    /// something of the last read and its own screen does not start at the
    /// document's start: back in a shell with history, the screen it
    /// replaced is not coming back ("The aside screen").
    fn drop_aside(&mut self, aligned: &Aligned, read: &Read) {
        if (aligned.kept_text || aligned.paired) && !read.alternate {
            self.aside = None;
        }
    }

    /// Takes `read`, for which [`TerminalMemory::read`] asked for a count
    /// read, without that read, as when "report new output" is off and
    /// nothing is read that is not needed ("The read"): the memory starts
    /// again from it ("Starting again").
    pub fn restart(&mut self, read: &Read) -> Outcome {
        let last_height = self.screen.as_ref().map(|screen| screen.height);
        let (width, height) = measure(&read.screen, &read.caret_line, last_height);
        let rows = split_rows(&read.text, width);
        let caret = caret_row(rows.len(), read.caret_rows_to_end);
        let shape = Outcome {
            caret,
            width,
            height,
            ..Outcome::default()
        };
        if let Some(current) = self.screen.take() {
            return self.start_again(&current, rows, read, &shape);
        }
        let next = Screen::fresh(rows, read, (width, height), 0);
        let outcome = Outcome {
            first: true,
            rows: vec![NewRow::New; next.rows.len()],
            lines: lines(&next.rows),
            ..shape
        };
        self.screen = Some(next);
        outcome
    }

    /// The memory after a read aligned with `current`, as `next`, with the
    /// rows that started to linger, `lingered`, and the outcome.
    fn finish(
        &mut self,
        current: &Screen,
        (mut next, lingered): (Screen, Vec<(usize, LingerId)>),
        aligned: &Aligned,
        shape: &Outcome,
        switch: Switch,
    ) -> Outcome {
        // The read's first row continues a line from above it when the old
        // row it was did.
        let continued = match aligned.new.first() {
            Some(
                NewRow::Kept { from, .. } | NewRow::Grown { from } | NewRow::Rewritten { from, .. },
            ) => match *from {
                0 => current.continued,
                index => current
                    .rows
                    .get(index.saturating_sub(1))
                    .is_some_and(|row| row.wraps),
            },
            _ => false,
        };
        next.continued = continued;
        let skip = current.skipped;
        let kinds: Vec<NewRow> = aligned
            .new
            .iter()
            .map(|kind| match *kind {
                NewRow::Kept { from, moved } => NewRow::Kept {
                    from: from.saturating_add(skip),
                    moved,
                },
                NewRow::Grown { from } => NewRow::Grown {
                    from: from.saturating_add(skip),
                },
                NewRow::Rewritten { from, moved, alone } => NewRow::Rewritten {
                    from: from.saturating_add(skip),
                    moved,
                    alone,
                },
                other @ (NewRow::New | NewRow::Returned { .. } | NewRow::Shown) => other,
            })
            .collect();
        let lines = lines(&next.rows)
            .into_iter()
            .map(|mut line| {
                line.grew_from = grew_from(&line, &aligned.new, current, continued);
                line
            })
            .collect();
        let outcome = Outcome {
            rows: kinds,
            old: aligned.fates(current),
            lines,
            rotation: aligned.rotation,
            switch,
            continued,
            lingered,
            returned: aligned.returned.clone(),
            ..*shape
        };
        self.screen = Some(next);
        outcome
    }

    /// A read that keeps nothing of the last read and pairs nothing, a new
    /// screen ("Screens"): its visible rows are new and its rows above them
    /// silent. The places are dropped, and the last read's
    /// screen and history block are set aside with its command marks in
    /// place of any earlier aside screen, whose marks come back at their
    /// places when this read is that screen coming back ("The aside
    /// screen").
    fn screens(
        &mut self,
        current: &Screen,
        rows: Vec<Row>,
        read: &Read,
        shape: &Outcome,
    ) -> Outcome {
        let (width, height) = (shape.width, shape.height);
        let back = self.aside.take().filter(|aside| aside.found(&rows));
        self.aside = Some(Aside::of(current));
        let old = vec![OldRow::Gone { lingering: false }; current.total()];
        let mut next = Screen::fresh(rows, read, (width, height), current.height);
        if let Some(back) = back {
            next.keep_marks(&back.marks, None, back.total);
        }
        let screen = next.screen_start();
        let kinds = (0..next.rows.len())
            .map(|row| {
                if row < screen {
                    NewRow::Shown
                } else {
                    NewRow::New
                }
            })
            .collect();
        let outcome = Outcome {
            rows: kinds,
            old,
            lines: lines(&next.rows),
            switch: Switch::New,
            lost: None,
            // A new screen keeps no lingering row.
            lingered: Vec::new(),
            returned: Vec::new(),
            ..*shape
        };
        self.screen = Some(next);
        outcome
    }

    /// The memory started again from `read` ("Starting again"): every row's
    /// history begins afresh and nothing is aligned; each anchor is found
    /// by its line's text nearest its old place, or else a place is
    /// dropped, and a command mark
    /// keeps its place, counted from the read's end, to be found by its
    /// text when a command looks for it.
    fn start_again(
        &mut self,
        current: &Screen,
        rows: Vec<Row>,
        read: &Read,
        shape: &Outcome,
    ) -> Outcome {
        let mut next = Screen::fresh(rows, read, (shape.width, shape.height), current.height);
        let total = current.total();
        let found =
            |anchor: &Anchor| refind(*anchor, total, line_offset(current, anchor), &next.rows);
        next.places = current
            .places
            .iter()
            .filter_map(|(number, anchor)| Some((*number, found(anchor)?)))
            .collect();
        next.keep_marks(&current.marks, current.newest_mark, total);
        let outcome = Outcome {
            rows: vec![NewRow::New; next.rows.len()],
            old: vec![OldRow::Gone { lingering: false }; total],
            lines: lines(&next.rows),
            // Starting again keeps no lingering row.
            lingered: Vec::new(),
            returned: Vec::new(),
            ..*shape
        };
        self.screen = Some(next);
        outcome
    }
}
