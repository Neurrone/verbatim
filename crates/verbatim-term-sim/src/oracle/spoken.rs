//! The check of what a read said and of what it says of the rows: new, grown,
//! changed or gone.

use std::collections::BTreeMap;

use super::judge::{Check, Hold, ReadState, resolve_holds};
use super::lines::{Line, Lines, line_at, line_number, starts_line};
use super::{Reason, Spoken, Violation, Withheld};

/// Checks one report of read `index`.
pub(super) fn check_spoken(
    check: &mut Check,
    index: usize,
    spoken: &Spoken,
    state: &mut ReadState,
) {
    let rows = &check.reads[index].rows;
    let (row, text) = match spoken {
        Spoken::Held { text } => {
            // The held line itself is reported: what is said covers its
            // change from a vanished line it could be a change of.
            let held = check.holds.iter().position(|hold| {
                !text.is_empty()
                    && hold
                        .befores
                        .iter()
                        .any(|before| covers_change(before, &hold.text, text))
            });
            match held {
                Some(at) => {
                    check.holds.remove(at);
                }
                // A line held that was not new needed no hold, but what is
                // said of it is still the end of a line a read showed.
                None if !text.is_empty()
                    && check
                        .shown
                        .iter()
                        .any(|shown| shown.ends_with(text.as_str())) => {}
                None => check.violations.push(Violation::Unheld {
                    read: index,
                    said: text.clone(),
                }),
            }
            return;
        }
        Spoken::Line { row, text }
        | Spoken::Growth { row, text }
        | Spoken::Redrawn { row, text } => (*row, text),
        Spoken::Summary { rows: counted } => {
            for row in counted.clone() {
                if !starts_line(rows, row) {
                    check
                        .violations
                        .push(Violation::NotALine { read: index, row });
                    continue;
                }
                if let Some(number) = line_number(check, index, row) {
                    check.say(index, row, number, true, state);
                }
            }
            return;
        }
    };
    if !starts_line(rows, row) {
        check
            .violations
            .push(Violation::NotALine { read: index, row });
        return;
    }
    let padded = line_at(rows, row);
    let shown = padded.trim_end();
    let whole = matches!(spoken, Spoken::Line { .. });
    let quoted = if whole {
        text == shown
    } else {
        !text.is_empty() && shown.contains(text.as_str())
    };
    if !quoted {
        let with_padding = if whole {
            text.trim_end() == shown
        } else {
            !text.is_empty() && padded.contains(text.as_str())
        };
        check.violations.push(if with_padding {
            Violation::Padded {
                read: index,
                row,
                said: text.clone(),
            }
        } else {
            Violation::Misquoted {
                read: index,
                row,
                said: text.clone(),
                shown: shown.to_owned(),
            }
        });
        return;
    }
    let Some(number) = line_number(check, index, row) else {
        return;
    };
    let line = check.lines_of(index).list[number].clone();
    match spoken {
        Spoken::Line { .. } => check.say(index, row, number, true, state),
        Spoken::Growth { .. } => {
            let before = &state.heard[number];
            let grown = format!("{before}{text}");
            if !before.is_empty() && *before != line.text && line.text.starts_with(&grown) {
                if grown == line.text {
                    check.say(index, row, number, false, state);
                } else {
                    state.heard[number] = grown;
                }
            } else if check.regrown(&line.text, text) {
                // A line that lost text and gained it back, and more.
                check.say(index, row, number, false, state);
            }
        }
        Spoken::Redrawn { .. } => {
            // A redrawn row's speech of the whole line says it, as a line
            // left unreported under a blank screen must be.
            if *text == line.text {
                state.said[number] = true;
            }
            state.redrawn.push((number, row, text.clone()));
        }
        Spoken::Summary { .. } | Spoken::Held { .. } => {}
    }
}

/// Whether `said`, a part of `after`, covers every character of `after`
/// from the first that differs from `before` to the last, counted from the
/// end, or touches where characters were taken out when `after` only lost
/// some.
pub(super) fn covers_change(before: &str, after: &str, said: &str) -> bool {
    let (before, after, said): (Vec<char>, Vec<char>, Vec<char>) = (
        before.chars().collect(),
        after.chars().collect(),
        said.chars().collect(),
    );
    let prefix = before
        .iter()
        .zip(&after)
        .take_while(|(a, b)| a == b)
        .count();
    let longest_suffix = before.len().min(after.len()) - prefix;
    let suffix = before
        .iter()
        .rev()
        .zip(after.iter().rev())
        .take(longest_suffix)
        .take_while(|(a, b)| a == b)
        .count();
    let end = after.len() - suffix;
    (0..=after.len().saturating_sub(said.len())).any(|start| {
        after[start..].starts_with(&said) && start <= prefix && start + said.len() >= end
    })
}

/// Whether `old` and `new` differ in exactly one character, neither a
/// letter or a digit.
fn spinner_step(old: &str, new: &str) -> bool {
    let (old, new): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
    old.len() == new.len() && {
        let differing: Vec<(char, char)> = old
            .iter()
            .zip(&new)
            .filter(|(a, b)| a != b)
            .map(|(&a, &b)| (a, b))
            .collect();
        matches!(differing[..], [(a, b)] if !a.is_alphanumeric() && !b.is_alphanumeric())
    }
}

/// `text` with its spaces left out.
pub(super) fn without_spaces(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// A change a line of the last read on the main screen that is no longer
/// shown as often must justify, one each.
enum Claim {
    /// A redrawn row's speech of a new line: the line, the row named, and
    /// what was said.
    Redrawn(usize, usize, String),
    /// A spinner, an unfinished word or a volatile row withheld, and the
    /// line.
    Withheld(Withheld, usize),
}

/// The vanished lines' texts (see the module's documentation), one for
/// each time a text of the last read on the main screen, on a line the
/// smallest consistent rotation leaves in the buffer, is no longer shown
/// as often in `lines`, a read's.
pub(super) fn vanished(check: &Check, lines: &Lines) -> Vec<String> {
    check.last_lines().map_or_else(Vec::new, |last| {
        let mut counts: BTreeMap<&String, usize> = BTreeMap::new();
        for line in &last.list {
            // On the alternate screen shown in place of the last read the
            // rows start at the read's first, and nothing rotates.
            if check.alternate.is_some() || line.rows.start >= check.rotation {
                *counts.entry(&line.text).or_default() += 1;
            }
        }
        let mut texts: Vec<(&String, usize)> = counts.into_iter().collect();
        texts.sort();
        texts
            .into_iter()
            .flat_map(|(text, count)| {
                std::iter::repeat_n(text.clone(), count.saturating_sub(lines.count(text)))
            })
            .collect()
    })
}

/// Notes the texts of `lines` that appeared while a line of the lines
/// judged against vanished: under some pairing, each is a row that changed
/// (see [`Reason::Volatile`]).
pub(super) fn note_changes(check: &mut Check, lines: &Lines) {
    if vanished(check, lines).is_empty() {
        return;
    }
    let last = check.last_lines();
    let appeared: Vec<String> = lines
        .texts
        .iter()
        .filter(|(text, numbers)| numbers.len() > last.map_or(0, |last| last.count(text)))
        .map(|(text, _)| text.clone())
        .collect();
    check.changes.extend(appeared);
}

/// Checks the redrawn rows' speech and what read `index` withheld, each
/// reason's premise, and resolves the holds of earlier reads; holds made
/// now wait for later reads.
pub(super) fn check_changes(check: &mut Check, index: usize, state: &mut ReadState) {
    let reads = check.reads;
    let read = &reads[index];
    let lines = check.shared(index);
    let mut claims: Vec<Claim> = state
        .redrawn
        .iter()
        .filter(|(number, _, _)| state.new[*number])
        .map(|(number, row, text)| Claim::Redrawn(*number, *row, text.clone()))
        .collect();
    // Withholdings judged: the withholding, the line, the premise, and the
    // vanished lines a claim could be a change of.
    let mut settled: Vec<(Withheld, usize, bool, Vec<String>)> = Vec::new();
    for withheld in &read.heard.withheld {
        let row = withheld.row;
        if !starts_line(&read.rows, row) {
            check
                .violations
                .push(Violation::NotALine { read: index, row });
            continue;
        }
        let Some(number) = line_number(check, index, row) else {
            continue;
        };
        state.accounted[number] = true;
        if !state.new[number] {
            continue;
        }
        let premise = match withheld.reason {
            Reason::UnfinishedWord | Reason::Spinner | Reason::Volatile => {
                claims.push(Claim::Withheld(*withheld, number));
                continue;
            }
            reason @ (Reason::HeldForKeys | Reason::LostText | Reason::WrittenBack) => {
                premise(check, index, &lines, &lines.list[number], reason)
            }
        };
        settled.push((*withheld, number, premise, Vec::new()));
    }
    if !claims.is_empty() {
        let vanished = vanished(check, &lines);
        let edges: Vec<Vec<usize>> = claims
            .iter()
            .map(|claim| {
                vanished
                    .iter()
                    .enumerate()
                    .filter(|(_, old)| match claim {
                        Claim::Redrawn(number, _, said) => {
                            let text = &lines.list[*number].text;
                            // A line that lost text is judged by what was
                            // said of it.
                            covers_change(old, text, said) || check.regained(old, text, said)
                        }
                        Claim::Withheld(withheld, number) => {
                            let text = &lines.list[*number].text;
                            match withheld.reason {
                                Reason::Spinner => spinner_step(old, text),
                                Reason::Volatile => check.changes.contains(*old),
                                Reason::UnfinishedWord
                                | Reason::HeldForKeys
                                | Reason::LostText
                                | Reason::WrittenBack => {
                                    text.len() > old.len() && text.starts_with(old.as_str())
                                }
                            }
                        }
                    })
                    .map(|(slot, _)| slot)
                    .collect()
            })
            .collect();
        let matched = matching(&edges, vanished.len());
        for ((claim, matched), slots) in claims.into_iter().zip(matched).zip(&edges) {
            match claim {
                Claim::Redrawn(number, row, said) => {
                    // Text erased and written back is text heard before
                    // ("Limits"), so a redrawn row's speech of its change
                    // from a line that vanished at an earlier read says it.
                    let text = &lines.list[number].text;
                    let written_back = || {
                        check
                            .written
                            .iter()
                            .any(|old| covers_change(old, text, &said))
                    };
                    if matched.is_some() || written_back() {
                        check.say(index, row, number, false, state);
                    }
                }
                Claim::Withheld(withheld, number) => {
                    let befores = slots.iter().map(|&slot| vanished[slot].clone()).collect();
                    // A line held and said with its new text at the same
                    // read, by a redrawn row's speech matched to the line
                    // that vanished, needs no line of its own.
                    let said = state.said[number] && withheld.reason == Reason::Volatile;
                    settled.push((withheld, number, matched.is_some() || said, befores));
                }
            }
        }
    }
    resolve_holds(check, index, state);
    for (withheld, number, premise, befores) in settled {
        // A line whose silence needs no later report counts as heard
        // whole, so what grows from it is its growth.
        if premise && matches!(withheld.reason, Reason::Spinner | Reason::LostText) {
            state.heard[number].clone_from(&lines.list[number].text);
        }
        if premise && withheld.reason == Reason::LostText {
            let said = lost_from(check, &lines, &lines.list[number]);
            state.lost.push((number, said));
        }
        settle(
            check,
            (index, withheld),
            &lines.list[number],
            (premise, befores),
            state.said[number],
        );
    }
}

/// Whether the premise of `reason`, a reason judged without a vanished
/// line matched to it, holds for `line`, a new line of read `index`'s
/// `lines`: a row that lost text, or text written back; a row held for
/// keys cannot, since the oracle's streams press none.
fn premise(check: &Check, index: usize, lines: &Lines, line: &Line, reason: Reason) -> bool {
    match reason {
        Reason::LostText => !lost_from(check, lines, line).is_empty(),
        Reason::WrittenBack => {
            let _ = index;
            let now = without_spaces(&line.text);
            check
                .erased
                .iter()
                .any(|erased| erased.len() >= now.len() && erased.contains(&now))
        }
        Reason::Volatile | Reason::UnfinishedWord | Reason::HeldForKeys | Reason::Spinner => false,
    }
}

/// What was reported of each line of the last read on the main screen that
/// `line`, a new line of `lines`, only lost text from: compared without
/// spaces, the line that covered its row, placed by the smallest consistent
/// rotation, or a vanished line, as the parts of a line split in two, that
/// contains its text and is longer. Empty when it gained or changed text.
fn lost_from(check: &Check, lines: &Lines, line: &Line) -> Vec<String> {
    let Some(last) = check.last_lines() else {
        return Vec::new();
    };
    let now = without_spaces(&line.text);
    let shorter = |before: &str| {
        let before = without_spaces(before);
        before.len() > now.len() && before.contains(&now)
    };
    let covering = last
        .covering(check.followed(line))
        .filter(|&number| shorter(&last.list[number].text));
    let in_buffer = |number: &usize| {
        check.alternate.is_some() || last.list[*number].rows.start >= check.rotation
    };
    let vanished = last
        .texts
        .iter()
        .filter(|(before, numbers)| {
            numbers.iter().filter(|number| in_buffer(number)).count() > lines.count(before)
                && shorter(before)
        })
        .flat_map(|(_, numbers)| numbers.iter().copied().filter(in_buffer));
    covering
        .into_iter()
        .chain(vanished)
        .map(|number| check.heard[number].clone())
        .collect()
}

/// A withholding at read `index` of `line` whose premise is `premise`, with
/// the vanished lines `befores` it could be a change of: a violation when false,
/// and a hold to resolve when true, a hold, and the line not `said` with its
/// new text at the same read, as a reader says a held row at once when it
/// has scrolled above the screen.
fn settle(
    check: &mut Check,
    (index, withheld): (usize, Withheld),
    line: &Line,
    (premise, befores): (bool, Vec<String>),
    said: bool,
) {
    if !premise {
        check.violations.push(Violation::FalseReason {
            read: index,
            row: withheld.row,
            text: line.text.clone(),
            reason: withheld.reason,
        });
    } else if !said && matches!(withheld.reason, Reason::Volatile | Reason::UnfinishedWord) {
        check.holds.push(Hold {
            read: index,
            row: withheld.row,
            text: line.text.clone(),
            befores,
            reason: withheld.reason,
        });
    }
}

/// A largest matching of claims to slots, each claim's slots listed in
/// `edges`: the slot each claim is matched to, the earlier claims
/// preferred when not every claim can be matched.
fn matching(edges: &[Vec<usize>], slots: usize) -> Vec<Option<usize>> {
    fn augment(
        claim: usize,
        edges: &[Vec<usize>],
        owner: &mut [Option<usize>],
        seen: &mut [bool],
    ) -> bool {
        for &slot in &edges[claim] {
            if seen[slot] {
                continue;
            }
            seen[slot] = true;
            if owner[slot].is_none_or(|other| augment(other, edges, owner, seen)) {
                owner[slot] = Some(claim);
                return true;
            }
        }
        false
    }
    let mut owner = vec![None; slots];
    for claim in 0..edges.len() {
        let mut seen = vec![false; slots];
        augment(claim, edges, &mut owner, &mut seen);
    }
    let mut matched = vec![None; edges.len()];
    for (slot, claim) in owner.into_iter().enumerate() {
        if let Some(claim) = claim {
            matched[claim] = Some(slot);
        }
    }
    matched
}
