//! The check of a whole run: what is held, what each read may say, and what is
//! left at the end.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use super::lines::{
    Line, Lines, alternate_keys, alternate_lines, erased_since_last, last_main, moved_beyond,
    smallest_rotation, starts_line,
};
use super::moved::{check_moved, check_review};
use super::spoken::{
    check_changes, check_spoken, covers_change, note_changes, vanished, without_spaces,
};
use super::{Limit, Observation, Reason, Violation};
use crate::RowId;

/// A line a reader holds, waiting to be reported or replaced.
pub(super) struct Hold {
    pub(super) read: usize,
    pub(super) row: usize,
    pub(super) text: String,
    /// The vanished lines the hold could be a change of, under some
    /// pairing, one of which a redrawn row's speech resolving it covers the
    /// change from.
    pub(super) befores: Vec<String>,
    pub(super) reason: Reason,
}

/// What the check carries from read to read.
pub(super) struct Check<'a> {
    pub(super) reads: &'a [Observation],
    /// Whether the main screen's history went away, as when the alternate
    /// screen opens or the history is erased, which a reader cannot tell
    /// apart (`books/dev/src/explanation/design/terminal-model.md`, "Screens"), and has not
    /// come back.
    aside: bool,
    /// Each read's lines; `None` for a read on the alternate screen.
    pub(super) lines: Vec<Option<Rc<Lines>>>,
    /// The lines the last read showed on the alternate screen, when it was
    /// up and no read showed the switch to it, since the main screen had no
    /// history: a reader cannot tell it from the main screen ("Screens"),
    /// so the next read is judged against it.
    pub(super) alternate: Option<Rc<Lines>>,
    /// Every text a line had at the reads checked so far: on the main
    /// screen, its lines; on the alternate screen, the lines the read
    /// showed.
    pub(super) shown: BTreeSet<String>,
    /// The last read on the main screen checked so far.
    last: Option<usize>,
    /// What was reported of each line of that read, from its start.
    pub(super) heard: Vec<String>,
    /// For each text, how many lines with it were reported while it stayed
    /// on the main screen.
    covered: BTreeMap<String, usize>,
    /// The texts that appeared at a read on the main screen checked so far
    /// while a line vanished there: under some pairing, a row that changed
    /// to that text (see [`Reason::Volatile`]).
    pub(super) changes: BTreeSet<String>,
    /// The smallest rotation consistent with the history the last read on
    /// the main screen showed and the read checked (see the module's
    /// documentation); 0 when the last read is the alternate screen's.
    pub(super) rotation: usize,
    /// What was said of each text of a line withheld as having lost text,
    /// while a line with that text is shown (see [`Reason::LostText`]).
    lost: BTreeMap<String, Vec<String>>,
    /// The texts of the lines that vanished at a read on the main screen
    /// checked so far, without spaces (see [`Reason::WrittenBack`]).
    pub(super) erased: BTreeSet<String>,
    /// The same texts as they were, for a redrawn row's speech of a line
    /// written back with a change.
    pub(super) written: BTreeSet<String>,
    /// The rows the main buffer rotated out up to the read checked.
    rotated: BTreeSet<RowId>,
    pub(super) holds: Vec<Hold>,
    /// The new lines a read left unreported under [`Limit::BlankScreen`]:
    /// the read, the coordinate of the line's first row, and its text.
    deferred: Vec<(usize, usize, String)>,
    pub(super) violations: Vec<Violation>,
}

/// What one read's check accumulates, for each line of a read on the main
/// screen.
pub(super) struct ReadState {
    /// Whether the line is new.
    pub(super) new: Vec<bool>,
    /// Whether it is reported with its new text or withheld.
    pub(super) accounted: Vec<bool>,
    /// Whether a report said its new text.
    pub(super) said: Vec<bool>,
    /// What was reported of it, from its start.
    pub(super) heard: Vec<String>,
    /// The redrawn rows' speech: the line, the row named, and what was
    /// said.
    pub(super) redrawn: Vec<(usize, usize, String)>,
    /// The lines withheld as having lost text whose premise holds, and what
    /// was said of each.
    pub(super) lost: Vec<(usize, Vec<String>)>,
    /// The lowest coordinate a new line reported next may have.
    latest: usize,
}

impl Check<'_> {
    /// The lines of read `index`, which is on the main screen.
    pub(super) fn lines_of(&self, index: usize) -> &Lines {
        self.lines[index]
            .as_ref()
            .expect("a read on the main screen")
    }

    /// The lines of read `index`, which is on the main screen, shared.
    pub(super) fn shared(&self, index: usize) -> Rc<Lines> {
        Rc::clone(
            self.lines[index]
                .as_ref()
                .expect("a read on the main screen"),
        )
    }

    /// The lines of the last read on the main screen before this one, or of
    /// the alternate screen when no read showed the switch to it.
    pub(super) fn last_lines(&self) -> Option<&Lines> {
        self.alternate
            .as_deref()
            .or_else(|| self.last.and_then(|last| self.lines[last].as_deref()))
    }

    /// Whether `said`, speech of a redrawn row now showing `text`, says
    /// what it gained beyond what was said of a line with `old`, a text of
    /// a line withheld as having lost text (see [`Reason::LostText`]).
    pub(super) fn regained(&self, old: &str, text: &str, said: &str) -> bool {
        self.lost.get(old).is_some_and(|before| {
            before
                .iter()
                .any(|before| covers_change(before, text, said))
        })
    }

    /// Whether `growth` completes `text` from what was said of a line
    /// withheld as having lost text (see [`Reason::LostText`]).
    pub(super) fn regrown(&self, text: &str, growth: &str) -> bool {
        self.lost
            .values()
            .flatten()
            .any(|said| !said.is_empty() && format!("{said}{growth}") == text)
    }

    /// Whether `line` is new: no read checked so far showed its text.
    fn is_new(&self, line: &Line) -> bool {
        !self.shown.contains(&line.key)
            && (!line.cut || !self.shown.iter().any(|shown| shown.ends_with(&line.key)))
    }

    /// What was reported of the line `line` grew from: the longest of
    /// what was reported of the lines of the last read on the main screen
    /// whose text begins `line`'s and is shorter.
    fn grown_from(&self, line: &Line) -> String {
        let Some(last) = self.last_lines() else {
            return String::new();
        };
        let grown = line
            .text
            .char_indices()
            .skip(1)
            .flat_map(|(end, _)| last.with(&line.text[..end]))
            .map(|&number| self.heard[number].clone());
        // A line whose start left the buffer grew from what is left of a
        // line reported whole: the longest end of it that begins this one.
        let cut = last
            .list
            .iter()
            .zip(&self.heard)
            .filter(|(old, heard)| line.cut && **heard == old.text)
            .filter_map(|(old, _)| {
                old.text
                    .char_indices()
                    .map(|(start, _)| &old.text[start..])
                    .find(|rest| rest.len() < line.text.len() && line.text.starts_with(rest))
                    .map(str::to_owned)
            });
        grown.chain(cut).max_by_key(String::len).unwrap_or_default()
    }

    /// What was reported of `line`, a line that is not new: what was
    /// reported of a line with its text at the last read on the main
    /// screen, the one at its place, followed (see [`Check::followed`]),
    /// first, or else its whole text.
    fn carried(&self, line: &Line) -> String {
        let Some(last) = self.last_lines() else {
            return line.text.clone();
        };
        let place = self.followed(line);
        let same = last.with(&line.text);
        same.iter()
            .find(|&&number| last.list[number].place == place)
            .or_else(|| same.first())
            .map_or_else(|| line.text.clone(), |&number| self.heard[number].clone())
    }

    /// The coordinate at the last read on the main screen of the first row
    /// of `line`, a line of the read checked, when the buffer held that row
    /// then under the smallest consistent rotation (see the module's
    /// documentation): its coordinate now plus that rotation. `None` when
    /// that is past the last read's rows, and when the last read is the
    /// alternate screen's.
    fn held_at_last(&self, line: &Line) -> Option<usize> {
        let last = self.last.filter(|_| self.alternate.is_none())?;
        let then = line.rows.start + self.rotation;
        (then < self.reads[last].main.len()).then_some(then)
    }

    /// The place at the last read on the main screen of `line`, a line of
    /// the read checked: where its first row was then (see
    /// [`Check::held_at_last`]), counted from that read's screen's top,
    /// and otherwise its place, as for a row written since, which a reader
    /// sees only on the screen there.
    pub(super) fn followed(&self, line: &Line) -> isize {
        match (self.held_at_last(line), self.last) {
            (Some(then), Some(last)) => {
                isize::try_from(then).unwrap_or(isize::MAX)
                    - isize::try_from(self.reads[last].screen_top).unwrap_or(isize::MAX)
            }
            _ => line.place,
        }
    }

    /// `number`, a line of read `index`, reported with its new text, as a
    /// line or in a summary when `counted`, naming row `row`.
    pub(super) fn say(
        &mut self,
        index: usize,
        row: usize,
        number: usize,
        counted: bool,
        state: &mut ReadState,
    ) {
        let line = self.lines_of(index).list[number].clone();
        let shown = self.lines_of(index).count(&line.text);
        let covered = self.covered.entry(line.text.clone()).or_default();
        if *covered >= shown {
            if counted {
                self.violations.push(Violation::Repeated {
                    read: index,
                    row,
                    text: line.text,
                });
                return;
            }
        } else {
            *covered += 1;
        }
        if counted && state.new[number] && !state.accounted[number] {
            if line.rows.start < state.latest {
                self.violations.push(Violation::OutOfOrder {
                    read: index,
                    row,
                    text: line.text.clone(),
                });
            } else {
                state.latest = line.rows.start;
            }
        }
        state.accounted[number] = true;
        state.said[number] = true;
        state.heard[number] = line.text;
    }
}

/// Every violation of the invariants by the reads of a run: in the order of
/// the reads, each read's reports in order, then what it withheld, then
/// the lines it missed, then its mapping, then its review position; and
/// then the holds no later read resolved.
#[must_use]
pub fn check(reads: &[Observation]) -> Vec<Violation> {
    let lines = reads
        .iter()
        .map(|read| (!read.alternate).then(|| Rc::new(Lines::of(read))))
        .collect();
    let mut check = Check {
        reads,
        lines,
        shown: BTreeSet::new(),
        last: None,
        heard: Vec::new(),
        covered: BTreeMap::new(),
        changes: BTreeSet::new(),
        rotation: 0,
        lost: BTreeMap::new(),
        erased: BTreeSet::new(),
        written: BTreeSet::new(),
        rotated: BTreeSet::new(),
        deferred: Vec::new(),
        aside: false,
        alternate: None,
        holds: Vec::new(),
        violations: Vec::new(),
    };
    for index in 0..reads.len() {
        check_read(&mut check, index);
    }
    let Check {
        holds,
        mut violations,
        ..
    } = check;
    for hold in holds {
        // Every read after the hold showing no text, none can resolve it:
        // the reader's timer speaks it then, which reads do not run
        // ([`Limit::BlankScreen`]).
        let after = &reads[hold.read + 1..];
        if !after.is_empty()
            && after
                .iter()
                .all(|read| read.heard.limits.contains(&Limit::BlankScreen))
        {
            continue;
        }
        violations.push(Violation::FalseReason {
            read: hold.read,
            row: hold.row,
            text: hold.text,
            reason: hold.reason,
        });
    }
    violations.retain(|violation| !excused(reads, violation));
    violations
}

/// Whether a listed limit the reader stated at the violation's read
/// accepts it, its precondition holding in the ground truth.
fn excused(reads: &[Observation], violation: &Violation) -> bool {
    let (read, coordinate, text) = match violation {
        Violation::Missed {
            read,
            coordinate,
            text,
        } => (*read, Some(*coordinate), Some(text.as_str())),
        Violation::Repeated { read, text, .. } => (*read, None, Some(text.as_str())),
        Violation::Mismapped { read, .. } | Violation::ReviewMoved { read, .. } => {
            (*read, None, None)
        }
        Violation::FalseReason { .. }
        | Violation::OutOfOrder { .. }
        | Violation::Misquoted { .. }
        | Violation::Padded { .. }
        | Violation::NotALine { .. }
        | Violation::Unheld { .. }
        | Violation::ReviewOutside { .. }
        | Violation::FalseLimit { .. } => return false,
    };
    let observed = &reads[read];
    let limits = &observed.heard.limits;
    let above_screen = coordinate.is_some_and(|coordinate| coordinate < observed.screen_top);
    if above_screen && limits.contains(&Limit::LostRead) && moved_beyond(reads, read) {
        return true;
    }
    if let Some(coordinate) = coordinate
        && limits.contains(&Limit::Rewritten)
        && ((coordinate < observed.start && erased_since_last(reads, read))
            || kept_on_a_copy(reads, read).is_some_and(|copy| coordinate < copy))
    {
        return true;
    }
    limits.contains(&Limit::RepeatedText)
        && !observed.rotated.is_empty()
        && (block_fits_twice(reads, read)
            || text.is_some_and(|text| {
                observed
                    .main
                    .iter()
                    .filter(|seen| seen.text.trim_end() == text)
                    .count()
                    != 1
            }))
}

/// The coordinate of the topmost row of read `index` that the reader took
/// for a row of the read before it with text, when that row is a copy of
/// its text and the row itself left the buffer since: the last read's rows
/// found by their text fit where repeated text sits.
fn kept_on_a_copy(reads: &[Observation], index: usize) -> Option<usize> {
    let previous = &reads[index.checked_sub(1)?];
    let read = &reads[index];
    let left: BTreeSet<RowId> = read.rotated.iter().copied().collect();
    read.heard
        .moved
        .as_ref()?
        .iter()
        .enumerate()
        .filter_map(|(from, to)| Some((previous.rows.get(from)?, *to)))
        .filter_map(|(old, to)| Some((old, to?, read.rows.get(to?)?)))
        .filter(|(old, _, new)| {
            left.contains(&old.id)
                && old.id != new.id
                && !old.text.trim_end().is_empty()
                && old.text.trim_end() == new.text.trim_end()
        })
        .map(|(_, to, _)| read.start + to)
        .min()
}

/// Whether the last read's rows with text, its screen and the history
/// block above it, fit read `index`'s main screen equally well at more than
/// one place: the shift that puts most of them on rows with their text is
/// not the only one.
fn block_fits_twice(reads: &[Observation], index: usize) -> bool {
    let Some(last) = last_main(reads, index) else {
        return false;
    };
    let height = last.main.len().saturating_sub(last.screen_top);
    let old = &last.main[last.screen_top.saturating_sub(height)..];
    let mut at: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (to, seen) in reads[index].main.iter().enumerate() {
        let text = seen.text.trim_end();
        if !text.is_empty() {
            at.entry(text).or_default().push(to);
        }
    }
    let mut votes: BTreeMap<isize, usize> = BTreeMap::new();
    for (from, seen) in old.iter().enumerate() {
        for &to in at.get(seen.text.trim_end()).into_iter().flatten() {
            let shift = isize::try_from(to).unwrap_or(isize::MAX)
                - isize::try_from(from).unwrap_or(isize::MAX);
            *votes.entry(shift).or_default() += 1;
        }
    }
    let best = votes.values().copied().max().unwrap_or(0);
    best > 0 && votes.values().filter(|&&count| count == best).count() > 1
}

/// Checks read `index`.
fn check_read(check: &mut Check, index: usize) {
    let reads = check.reads;
    let read = &reads[index];
    check.rotated.extend(read.rotated.iter().copied());
    let main = check.lines[index].is_some();
    let mut state = ReadState {
        new: Vec::new(),
        accounted: Vec::new(),
        said: Vec::new(),
        heard: Vec::new(),
        redrawn: Vec::new(),
        lost: Vec::new(),
        latest: 0,
    };
    if main {
        check.rotation = match (&check.alternate, check.last) {
            (None, Some(last)) => smallest_rotation(&reads[last], read),
            _ => 0,
        };
        let lines = check.shared(index);
        // The first read whose screen shows text after a blank screen
        // judges what the blank screen hid as new here.
        let shows = read.main[read.screen_top.min(read.main.len())..]
            .iter()
            .any(|seen| !seen.text.trim_end().is_empty());
        for line in &lines.list {
            let hidden = shows && check.deferred.iter().any(|(_, _, text)| *text == line.text);
            let new = check.is_new(line) || hidden;
            state.new.push(new);
            state.heard.push(if new {
                check.grown_from(line)
            } else {
                check.carried(line)
            });
        }
        state.accounted = vec![false; lines.list.len()];
        state.said = vec![false; lines.list.len()];
        // A line of the last read on the main screen that the full history
        // rotated out since, or that was erased with the history, took its
        // text off the screen, so its report no longer covers a line with
        // that text printed again. The history is erased from the buffer's
        // front, so the rows erased since are the last read's first rows.
        let erased: usize = match (&check.alternate, check.last) {
            (None, Some(last)) => reads[last + 1..=index].iter().map(|read| read.erased).sum(),
            _ => 0,
        };
        #[expect(clippy::map_unwrap_or, reason = "this crate is due for deletion")]
        let left: Vec<String> = check
            .last_lines()
            .map(|last| {
                last.list
                    .iter()
                    .filter(|line| check.rotated.contains(&line.first) || line.rows.end <= erased)
                    .map(|line| line.text.clone())
                    .collect()
            })
            .unwrap_or_default();
        for text in left {
            if let Some(covered) = check.covered.get_mut(&text) {
                *covered = covered.saturating_sub(1);
            }
        }
        let now = check.shared(index);
        uncover(&mut check.covered, |text| now.count(text));
        for spoken in &read.heard.spoken {
            check_spoken(check, index, spoken, &mut state);
        }
        check_changes(check, index, &mut state);
        finish_main(check, index, &state);
    } else {
        // While the alternate screen is up the main screen's lines are not
        // on the screen, but those the alternate screen also shows.
        let shown = alternate_lines(&read.rows);
        uncover(&mut check.covered, |text| {
            shown.get(text).copied().unwrap_or_default()
        });
        // The alternate screen replaces the main screen's text on the
        // screen, so a hold whose text it does not show is resolved.
        check.holds.retain(|hold| shown.contains_key(&hold.text));
        // What the alternate screen shows counts as shown: a reader cannot
        // always tell the screens apart ("Screens"), so a line it showed
        // here that a program prints again on the main screen is not new.
        check.shown.extend(alternate_keys(&read.rows));
        // With no history on the main screen no read shows the switch, so
        // what this read showed is what the next is judged against, as if
        // all of it was heard.
        // A blank screen is not noticed ("A read with no text"), on either
        // screen: the next read is judged against the read before it.
        let blank = read.heard.limits.contains(&Limit::BlankScreen);
        if blank && !shown.is_empty() {
            check.violations.push(Violation::FalseLimit {
                read: index,
                limit: Limit::BlankScreen,
            });
        }
        let unseen = check.last.is_none_or(|last| reads[last].screen_top == 0);
        if !(blank && shown.is_empty()) {
            let lines = Lines::alternate(read);
            // A reader that cannot tell the screens apart may take a line
            // changed here for a row of the screen before that changed.
            if unseen {
                note_changes(check, &lines);
            }
            check.alternate = unseen.then(|| Rc::new(lines));
            if let Some(lines) = &check.alternate {
                check.heard = lines.list.iter().map(|line| line.text.clone()).collect();
            }
        }
        // Nothing on the alternate screen must be accounted for; only
        // what is reported is checked against the read.
        for spoken in &read.heard.spoken {
            check_spoken(check, index, spoken, &mut state);
        }
        for withheld in &read.heard.withheld {
            if !starts_line(&read.rows, withheld.row) {
                check.violations.push(Violation::NotALine {
                    read: index,
                    row: withheld.row,
                });
            }
        }
    }
    let previous = index.checked_sub(1).map(|previous| &reads[previous]);
    let switched = previous.is_some_and(|previous| {
        let opened = !at_top(previous) && at_top(read);
        let closed = check.aside && at_top(previous) && !at_top(read);
        if opened {
            check.aside = true;
        } else if closed {
            check.aside = false;
        }
        previous.alternate != read.alternate || opened || closed
    });
    if let Some(previous) = previous.filter(|_| !switched) {
        if let Some(moved) = &read.heard.moved {
            check_moved(&mut check.violations, index, previous, read, moved);
        }
        check_review(&mut check.violations, index, Some(previous), read);
    } else {
        check_review(&mut check.violations, index, None, read);
    }
}

/// Whether the screen of `read` starts at the document's start, with
/// nothing above it: so the alternate screen, and the main screen before
/// it has a history or after the history is erased.
fn at_top(read: &Observation) -> bool {
    read.alternate || read.screen_top == 0
}

/// Lines no longer on the screen are no longer covered: each text's
/// count is at most `count` gives for it.
fn uncover(covered: &mut BTreeMap<String, usize>, count: impl Fn(&str) -> usize) {
    covered.retain(|text, covered| {
        *covered = (*covered).min(count(text));
        *covered > 0
    });
}

/// The holds a report at read `index` or the main screen's text resolves:
/// a report said the held text's line (a redrawn row's speech covering its
/// change from the vanished line the hold was matched to), or no line has
/// the held text any more: it was replaced while unreported, written over,
/// erased or deleted, which some consistent explanation makes of a row that
/// left a full history too.
pub(super) fn resolve_holds(check: &mut Check, index: usize, state: &ReadState) {
    let lines = check.lines[index]
        .as_ref()
        .expect("a read on the main screen");
    let said: BTreeSet<&str> = lines
        .list
        .iter()
        .zip(&state.said)
        .filter(|(_, said)| **said)
        .map(|(line, _)| line.text.as_str())
        .collect();
    check.holds.retain(|hold| {
        let redrawn = state.redrawn.iter().any(|(number, _, text)| {
            let line = &lines.list[*number].text;
            *line == hold.text
                && hold
                    .befores
                    .iter()
                    .any(|before| before != line && covers_change(before, line, text))
        });
        let resolved = said.contains(hold.text.as_str()) || redrawn || lines.count(&hold.text) == 0;
        !resolved
    });
}

/// The lines read `index` missed, and what the next read on the main
/// screen is checked against.
fn finish_main(check: &mut Check, index: usize, state: &ReadState) {
    let lines = check.shared(index);
    let read = &check.reads[index];
    let blank = read.heard.limits.contains(&Limit::BlankScreen);
    let screen_text = read.main[read.screen_top.min(read.main.len())..]
        .iter()
        .any(|seen| !seen.text.trim_end().is_empty());
    if blank && screen_text {
        check.violations.push(Violation::FalseLimit {
            read: index,
            limit: Limit::BlankScreen,
        });
    }
    // The first read whose screen shows text after a blank screen judged
    // what the blank screen hid as new, so each line left unreported is
    // accounted for there, or its text was replaced.
    if screen_text {
        check.deferred.clear();
    }
    for (number, line) in lines.list.iter().enumerate() {
        if state.new[number] && !state.accounted[number] {
            if blank {
                check
                    .deferred
                    .push((index, line.rows.start, line.text.clone()));
            } else {
                check.violations.push(Violation::Missed {
                    read: index,
                    coordinate: line.rows.start,
                    text: line.text.clone(),
                });
            }
        }
    }
    // A blank screen is not noticed: the next read is judged against the
    // read before it, as the reader aligns it, though what it showed counts
    // as shown.
    if blank && !screen_text {
        check
            .shown
            .extend(lines.list.iter().map(|line| line.key.clone()));
        return;
    }
    // The lines that vanished, whose text may be written back.
    let gone = vanished(check, &lines);
    check
        .erased
        .extend(gone.iter().map(|text| without_spaces(text)));
    check.written.extend(gone);
    // What was said of a line that lost text is kept while a line with its
    // text is shown.
    check.lost.retain(|text, _| lines.count(text) > 0);
    for (number, said) in &state.lost {
        check
            .lost
            .entry(lines.list[*number].text.clone())
            .or_default()
            .extend(said.iter().cloned());
    }
    note_changes(check, &lines);
    check
        .shown
        .extend(lines.list.iter().map(|line| line.key.clone()));
    check.last = Some(index);
    check.alternate = None;
    check.heard.clone_from(&state.heard);
}
