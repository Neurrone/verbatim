//! What the caret's line says after a key: where the caret landed, what the line
//! gained, its suggestion and its emphasis.

use super::difference::{Compared, blanked, byte_offset, character_at, compare, cut_after};
use super::keys::{CaretAnswer, Move};
use super::line_state::RowColours;
use super::step::{ColourRun, KeyKind, Speech, Unit};
use super::{Caret, Screen, TerminalReader};
use crate::terminal_rows::{NewRow, OldRow, Outcome, Row};
use crate::{WordRules, is_space};

impl TerminalReader {
    #[expect(
        clippy::too_many_lines,
        reason = "the cases of the caret's line rule in order, each short"
    )]
    /// The caret step ("The caret's line"), the one place the keys' kinds
    /// are read: the caret's line when the keys own the read, compared with
    /// the last read's caret `before` by the read's `movement`. The caret
    /// back where the keys started, on its line unchanged, says nothing;
    /// after Enter nothing either, its answer being only new output; on a
    /// new line, the line is output; on another line already there, that
    /// line is spoken, or the unit of a character or word key; along its
    /// line, typing echoed, the key's unit or the landing rule, text gained
    /// or lost, or the line changed some other way. Sets the caret's view
    /// of its line as the typing shows it.
    pub(super) fn caret_step(
        &mut self,
        (caret, before, movement): (Option<&mut Caret>, Option<&Caret>, Move),
        (rows, colours): (&[Row], RowColours<'_>),
        speech: &mut Vec<Speech>,
    ) -> CaretAnswer {
        let (Some(caret), Some(keys)) = (caret, self.keys.open()) else {
            return CaretAnswer::default();
        };
        // The caret back where the keys found it, on its line unchanged,
        // from another line the last read left it on: the keys moved
        // nothing, and the program's cursor moves while it drew are not
        // spoken. A line the last read showed with other text under the
        // caret changed, and is answered against that read.
        if let Some(origin) = &keys.origin
            && caret.row == origin.row
            && caret.column == origin.typing
            && caret.text == origin.shown
            && before.is_none_or(|before| before.line != caret.line || before.shown == caret.text)
        {
            return CaretAnswer::default();
        }
        // In a terminal Enter's answer is only new output, never the caret's
        // line, as NVDA turns off its new-line announcement in terminals
        // (`docs/parity/terminals.md`, "Typing"): what Enter changed is read
        // as output, and a line the caret moved onto, such as the screen's
        // first row a clear homes it to before it erases, says nothing.
        if keys.kinds.last() == Some(&KeyKind::Enter) {
            return CaretAnswer::default();
        }
        let unit = keys.kinds.iter().rev().find_map(|kind| match kind {
            KeyKind::Caret(unit) => Some(*unit),
            KeyKind::Typed(_)
            | KeyKind::Enter
            | KeyKind::Forget
            | KeyKind::Delete
            | KeyKind::Other => None,
        });
        let line_key = keys.kinds.contains(&KeyKind::Caret(Unit::Line));
        let deleted = keys.kinds.last() == Some(&KeyKind::Delete);
        // A line key with a character typed at once after it: the recalled
        // line's change is spoken once with the character in it, "echo
        // onex", not the whole line ("Keys and their window").
        let typed_after = line_key
            && keys
                .kinds
                .iter()
                .rev()
                .take_while(|kind| **kind != KeyKind::Caret(Unit::Line))
                .any(|kind| matches!(kind, KeyKind::Typed(_)));
        // Everything typed since the keys began, which a suggestion follows.
        let typed_since: String = keys
            .kinds
            .iter()
            .filter_map(|kind| match kind {
                KeyKind::Typed(text) => Some(text.as_str()),
                KeyKind::Caret(_)
                | KeyKind::Enter
                | KeyKind::Forget
                | KeyKind::Delete
                | KeyKind::Other => None,
            })
            .collect();
        // Typing not yet shown.
        let typed: String = keys.typed.iter().map(|(text, _)| text.as_str()).collect();
        // A suggestion after the caret in other colours than the typing; in
        // a read without colours, the last suggestion where it still shows,
        // less what was typed along it ("Colours").
        let suggestion = match colours {
            Some(colours) => suggestion(caret, rows, colours),
            None => self.carried_suggestion(caret, &typed_since),
        };
        // The line as the typing shows it: the suggestion blanked where it
        // is, from the caret, whatever follows it.
        let mut shown = blanked(&caret.text, caret.column, suggestion.as_deref());
        let mut answer = None;
        let mut held = None;
        // Where the next character typed goes: the caret, but for a caret
        // held on the last cell of a row the typing filled, its wrap
        // pending, which the next character follows.
        let mut column = caret.column;
        if matches!(movement, Move::New | Move::RowShown) {
            // A new line at the caret is output (Enter, a new prompt); an
            // empty row appearing where the caret already is says nothing.
            return CaretAnswer::default();
        }
        if !matches!(movement, Move::Still | Move::Along) {
            // The caret ended on another line that was already there: that
            // line is spoken whatever changed on it ("The caret's line").
            if before.is_some() || unit.is_some() {
                let unit = unit.filter(|unit| *unit != Unit::Line && !line_key);
                speech.push(self.unit_at(caret, unit.unwrap_or(Unit::Line)));
                answer = Some(caret.line);
            }
        } else if let Some(before) = before {
            let (mut at, mut compared) = compare(before, &shown, caret.column, &typed);
            // Without colours, text after the caret on its row that was not
            // typed may be a suggestion: when the line with it blanked is
            // the typing or a move, it waits for a read with colours
            // ("Colours").
            if colours.is_none() && !compared.clean() {
                // The caret's line's rows to its row, both of the read.
                let row_end = rows
                    .iter()
                    .take(caret.row.saturating_add(1))
                    .skip(caret.line)
                    .map(|row| row.text.chars().count())
                    .sum();
                if let Some((cut, after)) = cut_after(&shown, caret.column, row_end) {
                    let (cut_at, cut_compared) = compare(before, &cut, caret.column, &typed);
                    if cut_compared.clean() {
                        (shown, at, compared, held) = (cut, cut_at, cut_compared, Some(after));
                        answer = Some(caret.line);
                    }
                }
            }
            column = at;
            match compared {
                Compared::Unchanged => {}
                Compared::Moved => {
                    let text = match unit {
                        Some(unit) => self.unit_at(caret, unit),
                        None => self.landing(caret, before),
                    };
                    speech.push(text);
                    answer = Some(caret.line);
                }
                Compared::Echo { echoed, rest } => {
                    if !echoed.is_empty() {
                        speech.push(Speech::Echo {
                            row: caret.line,
                            text: echoed.clone(),
                        });
                    }
                    if !rest.trim().is_empty() {
                        speech.push(Speech::Gained {
                            row: caret.line,
                            text: rest.trim().to_owned(),
                        });
                    }
                    if let Some(keys) = self.keys.open_mut() {
                        let mut count = echoed.chars().count();
                        keys.typed.retain(|(text, _)| {
                            let take = count >= text.chars().count();
                            if take {
                                count = count.saturating_sub(text.chars().count());
                            }
                            !take
                        });
                    }
                    answer = Some(caret.line);
                }
                Compared::Other(difference) => {
                    // A line changed some other way drops the held typing
                    // and speaks what it shows ("Typing echo").
                    if let Some(keys) = self.keys.open_mut() {
                        keys.typed.clear();
                    }
                    let (prefix, removed, inserted) = (
                        difference.start_chars(),
                        difference.removed(),
                        difference.inserted(),
                    );
                    if line_key && !typed_after {
                        speech.push(self.unit_at(caret, Unit::Line));
                    } else if removed.is_empty() && !inserted.trim().is_empty() {
                        speech.push(Speech::Gained {
                            row: caret.line,
                            text: inserted.trim().to_owned(),
                        });
                    } else if inserted.is_empty()
                        && prefix == caret.column
                        && !removed.trim().is_empty()
                    {
                        // Delete speaks what it leaves at the caret.
                        if deleted {
                            speech.push(self.unit_at(caret, Unit::Character));
                        } else {
                            speech.push(Speech::Lost {
                                row: caret.line,
                                text: removed.trim().to_owned(),
                            });
                        }
                    } else if let Some(changed) = self.changed_start(&before.shown, &shown) {
                        speech.push(Speech::Changed {
                            row: caret.line,
                            text: changed.to_owned(),
                        });
                    }
                    answer = Some(caret.line);
                }
            }
        }
        caret.shown = shown;
        caret.typing = column;
        if let Some(suggested) = suggestion {
            // A suggestion carried through a read without colours is the
            // last one still showing: nothing to say, nothing to keep.
            if colours.is_some() {
                let repeated = self.suggestion.as_ref().is_some_and(|last| {
                    *last == suggested
                        || last.strip_prefix(typed_since.as_str()) == Some(suggested.as_str())
                });
                if !repeated && !suggested.is_empty() {
                    speech.push(Speech::Suggestion {
                        row: caret.line,
                        text: suggested.clone(),
                    });
                }
                self.suggestion = Some(suggested);
            }
            answer = Some(caret.line);
        } else if colours.is_some() {
            self.suggestion = None;
        }
        CaretAnswer { line: answer, held }
    }

    /// The last suggestion as it still shows after the caret in a read
    /// without colours, less what was typed along it: its end that follows
    /// the caret, the rest of it the end of `typed` ("Colours").
    fn carried_suggestion(&self, caret: &Caret, typed: &str) -> Option<String> {
        let last = self.suggestion.as_deref()?;
        let after: String = caret.text.chars().skip(caret.column).collect();
        last.char_indices()
            .map(|(at, _)| at)
            .find(|&at| {
                last.get(..at).is_some_and(|head| typed.ends_with(head))
                    && last.get(at..).is_some_and(|tail| after.starts_with(tail))
            })
            .and_then(|at| last.get(at..))
            .map(str::to_owned)
    }

    /// The caret's line spoken in `unit` at the caret.
    fn unit_at(&self, caret: &Caret, unit: Unit) -> Speech {
        let text = match unit {
            Unit::Line => caret.text.clone(),
            Unit::Character => character_at(&caret.text, caret.column),
            Unit::Word => self.word_at(&caret.text, caret.column),
        };
        Speech::Caret {
            row: caret.line,
            unit,
            text,
        }
    }

    /// The word at character `column` of `text`, or empty past its end.
    fn word_at(&self, text: &str, column: usize) -> String {
        let Some(offset) = byte_offset(text, column) else {
            return String::new();
        };
        self.segmenter
            .word_at(text, offset, WordRules::for_text(text, None))
            .and_then(|word| text.get(word))
            .map_or_default(str::to_owned)
    }

    /// The landing rule ("The caret's line"): one character moved, that
    /// character; the start or end of the line, the character there; the
    /// start or end of a word, the word there; otherwise the character.
    fn landing(&self, caret: &Caret, before: &Caret) -> Speech {
        let length = caret.text.chars().count();
        let column = caret.column;
        let moved = column.abs_diff(before.typing);
        let unit = if moved == 1 || column == 0 || column >= length {
            Unit::Character
        } else {
            let chars: Vec<char> = caret.text.chars().collect();
            let word = |c: char| !is_space(c);
            // Within the line: 0 < column < length.
            let here = chars.get(column).copied().is_some_and(word);
            let before = column
                .checked_sub(1)
                .and_then(|before| chars.get(before))
                .copied()
                .is_some_and(word);
            let at_start = here && !before;
            let at_end = before && !here;
            if at_start || at_end {
                Unit::Word
            } else {
                Unit::Character
            }
        };
        let text = match unit {
            Unit::Word => {
                let chars: Vec<char> = caret.text.chars().collect();
                if chars.get(column).is_some_and(|&c| !is_space(c)) {
                    self.word_at(&caret.text, column)
                } else {
                    self.word_at(&caret.text, column.saturating_sub(1))
                }
            }
            Unit::Character | Unit::Line => character_at(&caret.text, column),
        };
        Speech::Caret {
            row: caret.line,
            unit,
            text,
        }
    }

    /// Whether the new line at the caret, `text` starting at row `start`,
    /// is the shell reprinting the input below new rows ("Reprinted input"): it
    /// equals the caret's line as last read, with any typing since, that
    /// line held input and is still above, and new rows lie between.
    pub(super) fn reprinted(
        &self,
        text: &str,
        old: Option<&Caret>,
        previous: &Screen,
        outcome: &Outcome,
        start: usize,
    ) -> bool {
        let Some(old) = old else {
            return false;
        };
        let held = previous
            .row(old.line)
            .and_then(|row| row.line.as_ref())
            .is_some_and(|line| line.input);
        let above = match outcome.old.get(old.line) {
            Some(OldRow::Kept(to)) if *to < start => *to,
            _ => return false,
        };
        let between = outcome
            .rows
            .get(above.saturating_add(1)..start)
            .is_some_and(|between| between.contains(&NewRow::New));
        let typed: String = self
            .keys
            .open()
            .map_or_default(|keys| keys.typed.iter().map(|(text, _)| text.as_str()).collect());
        let with_typing = {
            let mut line = old.text.clone();
            line.extend(std::iter::repeat_n(
                ' ',
                old.column.saturating_sub(old.text.chars().count()),
            ));
            let at = byte_offset(&line, old.column).unwrap_or(line.len());
            line.insert_str(at, &typed);
            line.trim_end().to_owned()
        };
        held && between && (text == old.text || text == with_typing)
    }

    /// The row that gained emphasis among `candidates`, lines whose text
    /// did not change ("Rows the keys own"): of those whose colours changed,
    /// or were read for the first time, the one whose colours now differ
    /// from both its neighbours'.
    pub(super) fn emphasis(
        candidates: &[usize],
        screen: &Screen,
        colours: &[Option<&Vec<ColourRun>>],
    ) -> Option<usize> {
        let now = |row: usize| colours.get(row).copied().flatten();
        let stands_out = |row: usize| {
            let Some(own) = now(row) else {
                return false;
            };
            row > 0
                && now(row.saturating_sub(1)).is_some_and(|above| above != own)
                && now(row.saturating_add(1)).is_some_and(|below| below != own)
        };
        let mut picked = candidates.iter().copied().filter(|&row| {
            now(row).is_some_and(|new| {
                screen
                    .rows
                    .get(row)
                    .is_some_and(|state| state.colours.as_ref().is_none_or(|old| old != new))
            }) && stands_out(row)
        });
        match (picked.next(), picked.next()) {
            (Some(row), None) => Some(row),
            _ => None,
        }
    }
}

/// The start of the line holding row `from` of `previous`, counted from
/// its read's first row, up to that row: the part of a line above a read
/// whose first row continues it.
pub(super) fn above_read(previous: &Screen, from: usize) -> String {
    let Some(start) = previous.start(from) else {
        return String::new();
    };
    let own: String = (start..from)
        .filter_map(|row| previous.row(row))
        .map(|row| &*row.text)
        .collect();
    let earlier = previous
        .row(start)
        .and_then(|row| row.line.as_ref())
        .and_then(|line| line.text.get(..line.cut))
        .unwrap_or_default();
    format!("{earlier}{own}")
}

/// The suggestion on the caret's row: its text after the caret in colours
/// other than the cell before the caret's, the typing's ("Suggestions").
pub(super) fn suggestion(
    caret: &Caret,
    rows: &[Row],
    colours: &[Option<&Vec<ColourRun>>],
) -> Option<String> {
    let runs = colours.get(caret.row).copied().flatten()?;
    let row = rows.get(caret.row)?;
    let column = caret.column.saturating_sub(
        rows.get(caret.line..caret.row)?
            .iter()
            .map(|row| row.text.chars().count())
            .sum::<usize>(),
    );
    if column == 0 {
        return None;
    }
    let at = |cell: usize| {
        runs.iter()
            .find(|run| cell >= run.column && cell < run.column.saturating_add(run.length))
            .map(|run| (run.foreground, run.background))
    };
    let typing = at(column.saturating_sub(1))?;
    let chars: Vec<char> = row.text.chars().collect();
    let end = (column..chars.len())
        .take_while(|&cell| at(cell).is_some_and(|colour| colour != typing))
        .last()?;
    let text: String = chars.get(column..=end)?.iter().collect();
    let text = text.trim_end().to_owned();
    (!text.is_empty()).then_some(text)
}
