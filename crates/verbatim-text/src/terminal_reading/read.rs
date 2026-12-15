//! One read handled: every row judged, in the order of the rules.

use super::caret::{above_read, suggestion};
use super::difference::{Difference, below_cut, changed_from, put};
use super::keys::{Move, Owner};
use super::line_state::{Change, Hold, LineState, RowState, Wait};
use super::step::{ColourRun, Reason, Speech, Step, Unit, Withheld};
use super::{Caret, Screen, TYPED_LIMIT_MS, TerminalReader, VOLATILE_MS, quiet_period, window_end};
use crate::is_space;
use crate::terminal_rows::{NewRow, OldRow, Read, Row, TerminalMemory, Text};

impl TerminalReader {
    /// One read of the terminal, with whether it waited for the speech
    /// queue, and the screen's colour runs, row by row from the screen's
    /// top to the document's end, when the read took them (every read in a
    /// key's window, but one taken before Core's request for them came).
    pub fn read(&mut self, read: &Read, waited: bool, colours: Option<&[Vec<ColourRun>]>) -> Step {
        // The memory is taken out while the read is handled, so its rows are
        // read in place rather than copied.
        let mut memory = std::mem::take(&mut self.memory);
        let step = self.handle(&mut memory, read, waited, colours);
        self.memory = memory;
        step
    }

    /// One read, against `memory`, as [`TerminalReader::read`].
    #[expect(
        clippy::too_many_lines,
        reason = "one read's rules in the design's order, each a short step"
    )]
    fn handle(
        &mut self,
        memory: &mut TerminalMemory,
        read: &Read,
        waited: bool,
        colours: Option<&[Vec<ColourRun>]>,
    ) -> Step {
        let now = read.at_ms;
        // The screen's shape as the last read the memory took found it,
        // `(0, 0)` before the first. A lost read with output unreported,
        // whose memory starts again, never changes it, since a changed
        // shape starts the memory again first ("Starting again").
        let shape = (memory.width(), memory.height());
        let mut outcome = memory.read(read, self.settings.report_new_output);
        if outcome.history_block {
            return Step {
                history_block: true,
                timer: self.due(),
                outcome: Some(outcome),
                ..Step::default()
            };
        }
        if outcome.blank {
            // A read whose screen shows no text changes nothing ("A read with
            // no text").
            return Step {
                timer: self.due(),
                outcome: Some(outcome),
                ..Step::default()
            };
        }
        if outcome.count_read {
            if self.settings.report_new_output {
                return Step {
                    count_read: true,
                    timer: self.due(),
                    outcome: Some(outcome),
                    ..Step::default()
                };
            }
            // With nothing reported nothing waits, so a lost read asks
            // nothing: the memory starts again from it ("The read").
            self.screen = Screen::default();
            outcome = memory.restart(read);
        }
        self.reads = self.reads.saturating_add(1);
        let previous = std::mem::take(&mut self.screen);
        // The memory alone decides which rows linger, for how long, and
        // which came back ("Lingering"): the line states kept follow it, a
        // row taken back by this read until its line takes the state.
        let still_lingering = memory.lingering_ids();
        self.lingering.retain(|(id, _)| {
            still_lingering.contains(id) || outcome.returned.iter().any(|&(_, back)| back == *id)
        });
        for &(from, id) in &outcome.lingered {
            if let Some(line) = previous.row(from).and_then(|row| row.line.clone()) {
                self.lingering.push((id, line));
            }
        }
        // The read's rows, all of them until the read is handled.
        let rows: &[Row] = memory.rows().kept();
        // A line above the rows kept once the read is handled, holding
        // nothing, needs no history beyond this read.
        let keep_from = memory.first_kept();
        let mut screen = Screen {
            // The outcome has a kind for each of the read's rows.
            rows: outcome
                .rows
                .iter()
                .zip(rows)
                .map(|(kind, row)| RowState {
                    hash: row.hash,
                    text: row.text.clone(),
                    colours: match kind {
                        NewRow::Kept { from, .. }
                        | NewRow::Grown { from }
                        | NewRow::Rewritten { from, .. } => {
                            previous.row(*from).and_then(|row| row.colours.clone())
                        }
                        NewRow::New | NewRow::Returned { .. } | NewRow::Shown => None,
                    },
                    line: None,
                    start: 0,
                })
                .collect(),
            caret: None,
            top: rows.len().saturating_sub(outcome.height),
            skipped: 0,
        };
        for line in &outcome.lines {
            for row in line.rows.clone() {
                if let Some(row) = screen.rows.get_mut(row) {
                    row.start = line.rows.start;
                }
            }
        }
        let mut caret = outcome.caret.and_then(|row| {
            let line = outcome.lines.iter().find(|line| line.rows.contains(&row))?;
            // The line's rows above the caret's, `row` being one of its.
            let before: usize = rows
                .iter()
                .take(row)
                .skip(line.rows.start)
                .map(|row| row.text.chars().count())
                .sum();
            let text = line.text.to_string();
            // Without a suggestion after the caret, which is not the line's
            // text ("Suggestions").
            let shown = self
                .suggestion
                .as_ref()
                .and_then(|suggested| text.strip_suffix(suggested.as_str()))
                .map_or_else(|| text.clone(), |shown| shown.trim_end().to_owned());
            let column = before.saturating_add(read.caret_column);
            Some(Caret {
                row,
                line: line.rows.start,
                text,
                column,
                shown,
                typing: column,
            })
        });
        let new_colours: Option<Vec<Option<&Vec<ColourRun>>>> = colours.map(|colours| {
            let skip = rows.len().saturating_sub(colours.len());
            (0..rows.len())
                .map(|row| row.checked_sub(skip).and_then(|at| colours.get(at)))
                .collect()
        });
        let resized = shape != (0, 0) && shape != (outcome.width, outcome.height);
        let silent = self.fresh || !self.focused || outcome.first || resized;
        let report = self.settings.report_new_output && !silent;
        let mut step = Step::default();
        // Whether the read lies in the keys' window: its changes are theirs
        // unless a line's own history says otherwise.
        let window = self.owner(now, None) == Owner::Keys;
        // The last read's caret, mapped through the alignment: when the
        // caret's row went but its line's first row stayed, as when a
        // wrapped line is erased, the caret was on that line, at its column.
        let mapped = |caret: &Caret| match (outcome.old.get(caret.row), outcome.old.get(caret.line))
        {
            (Some(OldRow::Kept(to) | OldRow::Rewritten(to)), _)
            | (_, Some(OldRow::Kept(to) | OldRow::Rewritten(to))) => Some(Caret {
                row: *to,
                line: screen.rows.get(*to)?.start,
                ..caret.clone()
            }),
            _ => None,
        };
        let before = previous.caret.as_ref().and_then(mapped);
        if let Some(keys) = self.keys.open_mut() {
            // Typing not shown within its limit is dropped unspoken.
            keys.typed
                .retain(|(_, at)| now <= at.saturating_add(TYPED_LIMIT_MS));
            keys.origin = keys.origin.as_ref().and_then(mapped);
        }
        let movement = Move::of(caret.as_ref(), before.as_ref(), &outcome, rows);
        // Every read in the keys' window has the colours, but one the
        // outpost took before Core's request for them came ("Colours"):
        // that read leaves the emphasis, the suggestion and text after the
        // caret that was not typed to the next read, which has them.
        let window_colours = window && colours.is_some();
        let mut answered: Option<usize> = None;
        // The caret's line's text after the caret held for a read with
        // colours.
        let mut colours_held: Option<String> = None;
        let mut key_speech: Vec<Speech> = Vec::new();
        if window && !silent {
            let answer = self.caret_step(
                (caret.as_mut(), before.as_ref(), movement),
                (rows, new_colours.as_deref()),
                &mut key_speech,
            );
            (answered, colours_held) = (answer.line, answer.held);
        }
        // The review position follows a caret that moved, whatever moved
        // it ("The review anchor"). A caret on the last read's row and
        // column, with no rows moved up and no resize, did not move, even
        // on a blank row, which the alignment pairs with none. Otherwise it
        // moved when it is not where the alignment carried the last read's
        // caret, or when the alignment could not carry it, unless the
        // screen was resized and the caret kept its column along its line.
        let moved = |caret: &Caret| {
            let Some(old) = previous.caret.as_ref() else {
                return true;
            };
            if !resized
                && outcome.rotation == 0
                && (old.row, old.column) == (caret.row, caret.column)
            {
                return false;
            }
            match &before {
                Some(before) => (before.row, before.column) != (caret.row, caret.column),
                None => !resized || old.column != caret.column,
            }
        };
        step.followed =
            self.settings.review_follows_caret && self.focused && caret.as_ref().is_some_and(moved);
        screen.caret.clone_from(&caret);
        // The lines, top to bottom.
        let mut items: Vec<(usize, Speech)> = Vec::new();
        // New lines, each with its text, or none when it is blank.
        let mut fresh_lines: Vec<(usize, Option<Text>)> = Vec::new();
        let mut emphasis_candidates: Vec<usize> = Vec::new();
        let old_caret = previous.caret.clone();
        // The old lines whose history a line of the read carries.
        let mut carried: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
        for line in &outcome.lines {
            let start = line.rows.start;
            // The kinds of its rows, the outcome having one for each row.
            let kinds = outcome.rows.iter().take(line.rows.end).skip(start);
            // A line the read's first row continues keeps its start, above
            // the read, from the line its first row was in.
            // A read from the document's start has nothing above it: its
            // first row was split off its line, or the line's start left a
            // full history, and either way it is a line of its own.
            let continued = outcome.continued && start == 0 && !read.at_document_start;
            let cut_text = match (continued, kinds.clone().next()) {
                (
                    true,
                    Some(
                        NewRow::Kept { from, .. }
                        | NewRow::Grown { from }
                        | NewRow::Rewritten { from, .. },
                    ),
                ) => above_read(&previous, *from),
                _ => String::new(),
            };
            let cut = cut_text.len();
            let joined: Text;
            let text: &Text = if cut_text.is_empty() {
                &line.text
            } else {
                joined = Text::from(format!("{cut_text}{}", line.text));
                &joined
            };
            // Whether the line's history is kept once the read is handled
            // ([`put`]), so a line above the rows kept that holds nothing
            // needs none built.
            let kept = line.rows.end > keep_from;
            // The text from a part of it, never from above the cut: the
            // line's own text is all of it below the cut.
            let part = |from: &str| below_cut(from, &line.text).to_owned();
            let first = line
                .rows
                .clone()
                .find(|&row| rows.get(row).is_some_and(|row| !row.is_blank()))
                .unwrap_or(start);
            let first_kind = outcome.rows.get(first);
            // A line's history carries from the old line its first row with
            // text started, or that the read's first row continues; a row
            // split off a line starts a line of its own.
            let base = match first_kind.copied() {
                Some(
                    NewRow::Kept { from, .. }
                    | NewRow::Grown { from }
                    | NewRow::Rewritten { from, .. },
                ) => previous
                    .start(from)
                    .filter(|&old| old == from || (continued && first == start))
                    .and_then(|old| {
                        carried.insert(old);
                        previous.row(old)
                    })
                    .and_then(|row| row.line.as_deref().cloned()),
                // The lingering row the memory took back here, by its number.
                Some(NewRow::Returned { .. }) => outcome
                    .returned
                    .iter()
                    .find(|&&(row, _)| row == first)
                    .and_then(|&(_, id)| {
                        let at = self.lingering.iter().position(|(kept, _)| *kept == id)?;
                        Some(*self.lingering.remove(at).1)
                    }),
                _ => None,
            };
            // A row rewritten alone, away from its neighbours, keeps what it
            // last said and starts its change history afresh ("The
            // alignment").
            let base = match first_kind {
                Some(NewRow::Rewritten { alone: true, .. }) => base.map(|old| LineState {
                    text: old.text,
                    said: old.said,
                    input: old.input,
                    cut: old.cut,
                    ..LineState::default()
                }),
                _ => base,
            };
            // The text of the old line a row split off a line was in.
            let split = match first_kind.copied() {
                Some(NewRow::Kept { from, .. }) if base.is_none() => previous
                    .start(from)
                    .and_then(|old| previous.row(old))
                    .and_then(|row| row.line.as_ref())
                    .map(|line| line.text.clone()),
                _ => None,
            };
            let changed = line.rows.clone().zip(kinds.clone()).any(|(row, kind)| {
                rows.get(row).is_some_and(|row| !row.is_blank())
                    && matches!(
                        kind,
                        NewRow::New | NewRow::Grown { .. } | NewRow::Rewritten { .. }
                    )
            });
            // A line with a lingering row taken back is text heard before
            // ("Lingering"): its silence, when nothing new is in it or it
            // only lost text, is that of text written back.
            let written_back = kinds
                .clone()
                .any(|kind| matches!(kind, NewRow::Returned { .. }));
            let lost_reason = if written_back {
                Reason::WrittenBack
            } else {
                Reason::LostText
            };
            if answered == Some(start) {
                let mut state = base.map_or_else(
                    || LineState::read(text),
                    |mut base| {
                        base.text.clone_from(text);
                        base.said.clone_from(text);
                        base
                    },
                );
                state.input = true;
                state.cut = cut;
                state.hold = state
                    .hold
                    .with_wait(colours_held.take().map_or(Wait::Nothing, Wait::Colours));
                put(&mut screen, &line.rows, keep_from, state);
                continue;
            }
            if line.text.is_empty() {
                if kinds.clone().all(|kind| *kind == NewRow::New) {
                    fresh_lines.push((start, None));
                }
                if kept {
                    put(&mut screen, &line.rows, keep_from, LineState::default());
                }
                continue;
            }
            if silent || !report {
                // Nothing waits, so only a kept line needs its history.
                if kept {
                    let mut state = base.unwrap_or_default();
                    state.cut = cut;
                    state.text.clone_from(text);
                    state.settle();
                    put(&mut screen, &line.rows, keep_from, state);
                }
                continue;
            }
            // A read with colours in the keys' window settles text held for
            // them, whatever the caret step made of the read ("Colours"):
            // gone, it is dropped; still shown in the typing's colours, it
            // is text gained; in other colours, it is a suggestion, spoken
            // as it appears ("Suggestions").
            let mut base = base;
            if window_colours
                && let Some(state) = &mut base
                && let Some(after) = state.hold.take_colours()
                && let Some(new_colours) = &new_colours
                && let Some((before_after, _)) = line.text.rsplit_once(after.as_str())
            {
                let mut column = before_after.chars().count();
                let mut row = start;
                while row.saturating_add(1) < line.rows.end
                    && let Some(width) = rows.get(row).map(|row| row.text.chars().count())
                    && column >= width
                {
                    column = column.saturating_sub(width);
                    row = row.saturating_add(1);
                }
                let held_at = Caret {
                    row,
                    line: row,
                    text: String::new(),
                    column,
                    shown: String::new(),
                    typing: column,
                };
                let row = start;
                key_speech.push(
                    if suggestion(&held_at, rows, new_colours)
                        .is_some_and(|other| other.starts_with(after.as_str()))
                    {
                        Speech::Suggestion { row, text: after }
                    } else {
                        Speech::Gained { row, text: after }
                    },
                );
            }
            let Some(mut state) = base.map(|mut base| {
                base.cut = cut;
                base
            }) else {
                // New output, unless it is the input the shell reprinted
                // ("New text").
                let reprint = caret.as_ref().is_some_and(|caret| caret.line == start)
                    && self.reprinted(text, old_caret.as_ref(), &previous, &outcome, start);
                if reprint {
                    // The input the shell reprinted says nothing; its history
                    // records it as input below.
                } else if changed {
                    fresh_lines.push((start, Some(text.clone())));
                } else if written_back {
                    step.withheld.push(Withheld {
                        row: start,
                        reason: lost_reason,
                    });
                } else if let Some(old) = split.filter(|old| old != text) {
                    // Kept rows split off a line: silent when that line held
                    // their text, spoken as a change otherwise.
                    if Difference::new(&old, text).lost {
                        step.withheld.push(Withheld {
                            row: start,
                            reason: Reason::LostText,
                        });
                    } else {
                        items.push((
                            start,
                            Speech::Changed {
                                row: start,
                                text: line.text.to_string(),
                            },
                        ));
                    }
                }
                // A new line waits for nothing, so only a kept one needs its
                // history: its text, and whether it is the input reprinted.
                if kept {
                    let mut state = LineState::read(text);
                    state.input = reprint;
                    put(&mut screen, &line.rows, keep_from, state);
                }
                continue;
            };
            let old_text = state.text.clone();
            if !changed {
                // Kept rows are silent, wherever they moved; a line that
                // only lost text is silent too, and rows joined into a
                // line no read held speak it.
                if old_text != *text {
                    if Difference::new(&old_text, text).lost {
                        step.withheld.push(Withheld {
                            row: start,
                            reason: lost_reason,
                        });
                        state.hold.drop_word();
                    } else {
                        items.push((
                            start,
                            Speech::Changed {
                                row: start,
                                text: line.text.to_string(),
                            },
                        ));
                        state.said.clone_from(text);
                    }
                    state.text.clone_from(text);
                } else if window_colours && caret.as_ref().is_none_or(|caret| caret.line != start) {
                    emphasis_candidates.push(start);
                }
                // The cursor leaving a growing line speaks its held word.
                if state.hold.holds_word() && caret.as_ref().is_none_or(|caret| caret.line != start)
                {
                    if let Some(released) = self.held(&state) {
                        items.push((start, released.at(start)));
                    }
                    state.said.clone_from(text);
                    state.hold = state.hold.with_wait(Wait::Nothing);
                }
                put(&mut screen, &line.rows, keep_from, state);
                continue;
            }
            state.text.clone_from(text);
            if !window {
                state.unprompted_ms = Some(now);
            }
            // Growth is spoken from what was said when the line as last read
            // was all heard, or held back only by its unfinished word; a line
            // that lost text or was held for another reason since is spoken
            // by the changed-word rule below.
            let heard = state.said == old_text || state.hold.holds_word();
            if line.grew_from.is_some() && heard && text.starts_with(&*state.said) {
                // A growing line speaks what it gained, holding back an
                // unfinished last word ("Growing lines").
                let due_ms = now
                    .saturating_add(quiet_period(state.grew_ms.map(|at| now.saturating_sub(at))));
                state.grew_ms = Some(now);
                let unfinished = caret.as_ref().is_some_and(|caret| {
                    caret.line == start
                        && caret.column == text.chars().count()
                        && !text.ends_with(is_space)
                });
                let end = if unfinished {
                    text.rfind(is_space).map_or(0, |at| {
                        let space = text
                            .get(at..)
                            .and_then(|rest| rest.chars().next())
                            .map_or(1, char::len_utf8);
                        at.saturating_add(space)
                    })
                } else {
                    text.len()
                };
                let said = state.said.len();
                // Spaces alone wait with the word after them.
                let end = if text
                    .get(said.min(end)..end)
                    .is_none_or(|gained| gained.trim().is_empty())
                {
                    said.min(end)
                } else {
                    end
                };
                if end > said {
                    let heard = text.prefix(end);
                    items.push((
                        start,
                        Speech::Growth {
                            row: start,
                            text: heard.after(said.max(cut)).to_string(),
                        },
                    ));
                    state.said = if end == text.len() {
                        text.clone()
                    } else {
                        heard
                    };
                }
                if end < text.len() {
                    step.withheld.push(Withheld {
                        row: start,
                        reason: Reason::UnfinishedWord,
                    });
                    state.hold = state.hold.with_wait(Wait::Word { due_ms });
                } else {
                    state.hold = state.hold.with_wait(Wait::Nothing);
                }
                put(&mut screen, &line.rows, keep_from, state);
                continue;
            }
            // A redrawn row ("Changed rows"), or a row a key changed away from
            // the caret ("Rows the keys own"), compared once.
            let (difference, changed) = Difference::with_changed(&old_text, text);
            let caret_line = caret.as_ref().is_some_and(|caret| caret.line == start);
            // "Rows the keys own".
            if !caret_line && self.owner(now, Some(&state)) == Owner::Keys {
                if difference.gained {
                    key_speech.push(Speech::Answer {
                        row: start,
                        text: line.text.to_string(),
                    });
                    state.said.clone_from(text);
                    state.hold = state.hold.with_wait(Wait::Nothing);
                } else if difference.lost {
                    step.withheld.push(Withheld {
                        row: start,
                        reason: lost_reason,
                    });
                    state.hold.drop_word();
                } else {
                    step.withheld.push(Withheld {
                        row: start,
                        reason: Reason::HeldForKeys,
                    });
                    state.hold = state.hold.with_wait(Wait::Keys);
                }
                put(&mut screen, &line.rows, keep_from, state);
                continue;
            }
            if difference.lost {
                step.withheld.push(Withheld {
                    row: start,
                    reason: lost_reason,
                });
                state.hold.drop_word();
                put(&mut screen, &line.rows, keep_from, state);
                continue;
            }
            if difference.spinner() {
                step.withheld.push(Withheld {
                    row: start,
                    reason: Reason::Spinner,
                });
                if !state.hold.holds() {
                    state.said.clone_from(text);
                }
                put(&mut screen, &line.rows, keep_from, state);
                continue;
            }
            let interval = state.changed.map(|change| now.saturating_sub(change.at_ms));
            let volatile = state.hold.is_volatile()
                || interval.is_some_and(|interval| interval <= VOLATILE_MS)
                || (waited
                    && state
                        .changed
                        .is_some_and(|change| change.read == self.reads.saturating_sub(1)));
            state.changed = Some(Change {
                at_ms: now,
                read: self.reads,
            });
            if volatile {
                state.hold = Hold::Settling {
                    due_ms: now.saturating_add(quiet_period(interval)),
                };
                step.withheld.push(Withheld {
                    row: start,
                    reason: Reason::Volatile,
                });
            } else {
                // From where it first differs from what it last said or
                // from its last read, whichever is earlier.
                // The earlier is the longer rest of the text; what it last
                // said, when it is its last read, differs where that does.
                let from_read = (old_text != *text).then_some(changed);
                let from_said = (state.said != old_text && *state.said != **text)
                    .then(|| changed_from(&state.said, text));
                let first = from_read
                    .into_iter()
                    .chain(from_said)
                    .max_by_key(|from| from.len());
                if let Some(at) = first.and_then(|first| self.word_start(text, first)) {
                    items.push((
                        start,
                        Speech::Changed {
                            row: start,
                            text: part(at),
                        },
                    ));
                }
                state.said.clone_from(text);
                state.hold = Hold::default();
            }
            put(&mut screen, &line.rows, keep_from, state);
        }
        // Gained emphasis: a row whose colours changed while its text did
        // not ("Rows the keys own").
        if window_colours
            && !silent
            && let Some(new_colours) = &new_colours
            && let Some(row) = Self::emphasis(&emphasis_candidates, &screen, new_colours)
            && let Some(line) = screen.rows.get_mut(row).and_then(|row| row.line.as_mut())
        {
            key_speech.push(Speech::Answer {
                row,
                text: line.text.to_string(),
            });
            line.said.clone_from(&line.text);
        }
        if let Some(new_colours) = &new_colours {
            for (row, colours) in new_colours.iter().enumerate() {
                if let Some(colours) = colours
                    && let Some(row) = screen.rows.get_mut(row)
                {
                    row.colours = Some((*colours).clone());
                }
            }
        }
        // New output, every line in order, blank ones included, for Core's
        // flood policy, which counts them ("New text"); a blank row is a
        // line only once a row with text is below it. After a lost read,
        // the lines follow its mark, which a read that reports nothing, as
        // the focus's, does not give ("The focus").
        while fresh_lines.last().is_some_and(|(_, text)| text.is_none()) {
            fresh_lines.pop();
        }
        if report && let Some(lost) = outcome.lost {
            items.push((0, Speech::LostRead(lost)));
        }
        items.reserve(fresh_lines.len());
        // A blank line's text, the same empty string for each.
        let blank = Text::default();
        for (row, text) in fresh_lines {
            let text = text.unwrap_or_else(|| blank.clone());
            items.push((row, Speech::Line { row, text }));
        }
        // Mostly in order already: sorted only when they are not, which a
        // stable sort would leave as they are.
        if !items.is_sorted_by_key(|(row, _)| *row) {
            items.sort_by_key(|(row, _)| *row);
        }
        if resized && !outcome.first {
            // Resizing speaks nothing but the caret's line if it changed;
            // the memory finds the review position again ("Starting again").
            if let Some(caret) = &caret
                && old_caret.as_ref().is_none_or(|old| old.text != caret.text)
                && self.focused
            {
                key_speech.push(Speech::Caret {
                    row: caret.line,
                    unit: Unit::Line,
                    text: caret.text.clone(),
                });
            }
        }
        // A held line the rotation carried above the read's start, with no
        // line of the read carrying it, is spoken as it was last read,
        // before the read's output. What an overflow pushed out while held
        // is not heard ("Limits").
        let held: Vec<Speech> = if report {
            previous
                .rows
                .iter()
                .enumerate()
                .map(|(index, row)| (index.saturating_add(previous.skipped), row))
                .filter(|&(old, _)| previous.start(old) == Some(old) && !carried.contains(&old))
                .filter(|&(old, _)| {
                    matches!(outcome.old.get(old), Some(OldRow::Above | OldRow::Left))
                })
                .filter_map(|(_, row)| row.line.as_ref())
                .filter_map(|line| self.held(line))
                .map(|released| Speech::Held {
                    text: released.into_text(),
                })
                .collect()
        } else {
            Vec::new()
        };
        self.fresh = false;
        self.screen = screen;
        // The read's speech in the items' own space: the answers to keys
        // and the held lines go before them.
        step.speech = items.into_iter().map(|(_, speech)| speech).collect();
        step.speech.splice(0..0, key_speech.into_iter().chain(held));
        if report {
            self.release(now, &mut step.speech);
        }
        if self
            .keys
            .newest()
            .is_some_and(|newest| now > window_end(newest.at_ms))
        {
            self.keys.close();
        }
        // Of the read, only what "The memory" needs is kept.
        let dropped = memory.trim();
        self.screen.trim(dropped);
        step.timer = self.due();
        step.outcome = Some(outcome);
        step
    }
}
