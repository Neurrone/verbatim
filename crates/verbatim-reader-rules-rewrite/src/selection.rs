// A part of NonVisual Desktop Access (NVDA)
// Copyright (C) 2006-2026 NV Access Limited, Peter Vágner, Aleksey Sadovoy, Babbage B.V., Bill Dengler, Julien Cochuyt, Derek Riemer, Cyrille Bougot, Leonard de Ruijter, Łukasz Golonka, Cary-rowen
// This file may be used under the terms of the GNU General Public License, version 2 or later, as modified by the NVDA license.
// For full terms and any additional permissions, see the NVDA license file: https://github.com/nvaccess/nvda/blob/master/copying.txt

//! Which parts of a selection changed since the one held before it, as
//! NVDA works it out (`speech.speakSelectionChange`, `speech/speech.py`
//! 1361 to 1389): one rule for every source, from how the ends compare. A
//! source reads the text of the parts the rule names: calls here
//! ([`Text::difference`]), a remote program's registers
//! (`programs/read.rs`), or an edit control's text (`execute/edit_text.rs`).

use std::cmp::Ordering;

use verbatim_model::{
    MAX_SELECTION_TEXT_BYTES, NewSelection, SelectedText, SelectionChange, SelectionDifference,
};
use verbatim_windows_calls::api::uia::Endpoint;

use crate::execute::order_of;
use crate::platform::{Apis, Call, TextLength};
use crate::text::{Text, small, utf8};

/// How a selection's ends compare with the held one's, once an end has
/// moved.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ends {
    /// The new start with the old one.
    pub(crate) start: Ordering,
    /// The new end with the old one.
    pub(crate) end: Ordering,
    /// Whether nothing is selected now.
    pub(crate) new_empty: bool,
    /// Whether the held range holds nothing now.
    pub(crate) old_empty: bool,
    /// The new start with the old end.
    pub(crate) start_to_end: Ordering,
    /// The new end with the old start.
    pub(crate) end_to_start: Ordering,
}

/// A part that changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// The whole new selection, selected.
    New,
    /// The whole old one, unselected.
    Old,
    /// Between the two starts, selected.
    StartOut,
    /// Between the two ends, selected.
    EndOut,
    /// Between the two starts, unselected.
    StartIn,
    /// Between the two ends, unselected.
    EndIn,
}

impl Part {
    const fn selected(self) -> bool {
        matches!(self, Self::New | Self::StartOut | Self::EndOut)
    }
}

/// The parts that changed, in the order NVDA speaks them.
fn parts(ends: Ends) -> Vec<Part> {
    let apart = ends.start_to_end.is_gt() || ends.end_to_start.is_lt();
    let changed = if ends.new_empty || ends.old_empty || apart {
        [
            (!ends.new_empty).then_some(Part::New),
            None,
            (!ends.old_empty).then_some(Part::Old),
            None,
        ]
    } else {
        [
            ends.start.is_lt().then_some(Part::StartOut),
            ends.end.is_gt().then_some(Part::EndOut),
            ends.start.is_gt().then_some(Part::StartIn),
            ends.end.is_lt().then_some(Part::EndIn),
        ]
    };
    changed.into_iter().flatten().collect()
}

/// The difference `ends` tell, `whole` saying whether the whole new
/// selection is asked for; `read` gives what a part holds now.
pub(crate) fn difference<E>(
    ends: Ends,
    whole: bool,
    mut read: impl FnMut(Part) -> Result<Vec<u16>, E>,
) -> Result<SelectionDifference, E> {
    let mut changed = Vec::new();
    for part in parts(ends) {
        changed.push(SelectionChange {
            selected: part.selected(),
            text: selected(&read(part)?),
        });
    }
    let now = if ends.new_empty {
        NewSelection::Nothing
    } else if whole {
        NewSelection::Text(selected(&read(Part::New)?))
    } else {
        NewSelection::NotAsked
    };
    Ok(SelectionDifference::Changed {
        start: order_of(ends.start),
        end: order_of(ends.end),
        parts: changed,
        now,
    })
}

/// Text cut for the way to Core, and how many characters the whole has.
fn selected(units: &[u16]) -> SelectedText {
    let whole = String::from_utf16_lossy(units);
    SelectedText {
        characters: small(verbatim_text::graphemes(&whole).len()),
        text: utf8(units, MAX_SELECTION_TEXT_BYTES).0,
    }
}

impl<P: Apis> Text<'_, P> {
    /// How the selection `new` differs from `old`, given how their starts
    /// and their ends compare.
    pub(crate) fn difference(
        &mut self,
        (new, old): (&P::Range, &P::Range),
        (start, end): (Ordering, Ordering),
        whole: bool,
    ) -> Call<SelectionDifference> {
        use Endpoint::{End, Start};
        if start.is_eq() && end.is_eq() {
            return Ok(SelectionDifference::Unchanged);
        }
        let ends = Ends {
            start,
            end,
            new_empty: self.ends((new, End), (new, Start))?.is_eq(),
            old_empty: self.ends((old, End), (old, Start))?.is_eq(),
            start_to_end: self.ends((new, Start), (old, End))?,
            end_to_start: self.ends((new, End), (old, Start))?,
        };
        difference(ends, whole, |part| {
            // Between two ends: the outer range, its other end put where the
            // inner one begins or ends, as NVDA's `setEndPoint` does.
            let (outer, set, inner, at) = match part {
                Part::New => return self.platform.text(new, TextLength::Whole),
                Part::Old => return self.platform.text(old, TextLength::Whole),
                Part::StartOut => (new, End, old, Start),
                Part::EndOut => (new, Start, old, End),
                Part::StartIn => (old, End, new, Start),
                Part::EndIn => (old, Start, new, End),
            };
            let range = self.platform.set_end(outer, set, inner, at)?;
            self.platform.text(&range, TextLength::Whole)
        })
    }

    /// Where an endpoint of one range lies by one of another.
    pub(crate) fn ends(
        &mut self,
        (one, end): (&P::Range, Endpoint),
        (other, other_end): (&P::Range, Endpoint),
    ) -> Call<Ordering> {
        Ok(self.platform.compare(one, end, other, other_end)?.cmp(&0))
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::Order;

    use super::*;

    /// What changed from the offsets `old` to `new` of "abcdefgh", as an
    /// edit control's ends compare.
    fn changed(old: (usize, usize), new: (usize, usize)) -> SelectionDifference {
        let text: Vec<u16> = "abcdefgh".encode_utf16().collect();
        let ends = Ends {
            start: new.0.cmp(&old.0),
            end: new.1.cmp(&old.1),
            new_empty: new.0 == new.1,
            old_empty: old.0 == old.1,
            start_to_end: new.0.cmp(&old.1),
            end_to_start: new.1.cmp(&old.0),
        };
        let Ok(difference) = difference(ends, false, |part| {
            let (from, to) = match part {
                Part::New => new,
                Part::Old => old,
                Part::StartOut => (new.0, old.0),
                Part::EndOut => (old.1, new.1),
                Part::StartIn => (old.0, new.0),
                Part::EndIn => (new.1, old.1),
            };
            Ok::<_, std::convert::Infallible>(text[from..to].to_vec())
        });
        difference
    }

    fn said(difference: &SelectionDifference) -> Vec<(bool, &str)> {
        let SelectionDifference::Changed { parts, .. } = difference else {
            panic!("{difference:?}");
        };
        parts
            .iter()
            .map(|part| (part.selected, part.text.text.as_str()))
            .collect()
    }

    /// Every way two selections can lie, against NVDA's rule.
    #[test]
    fn the_parts_are_nvdas_and_in_its_order() {
        type Case = (
            (usize, usize),
            (usize, usize),
            &'static [(bool, &'static str)],
        );
        let cases: [Case; 12] = [
            ((2, 2), (4, 4), &[]),
            ((2, 2), (2, 4), &[(true, "cd")]),
            // An empty old selection inside the new one is selected once.
            ((3, 3), (1, 5), &[(true, "bcde")]),
            ((2, 4), (4, 4), &[(false, "cd")]),
            ((2, 4), (1, 4), &[(true, "b")]),
            ((2, 4), (2, 5), &[(true, "e")]),
            ((2, 5), (3, 5), &[(false, "c")]),
            ((2, 5), (2, 4), &[(false, "e")]),
            ((2, 4), (1, 5), &[(true, "b"), (true, "e")]),
            // Selected before unselected, whichever end each is at.
            ((2, 4), (3, 5), &[(true, "e"), (false, "c")]),
            // Touching is not apart: the parts between are the wholes.
            ((2, 4), (4, 6), &[(true, "ef"), (false, "cd")]),
            ((2, 4), (5, 7), &[(true, "fg"), (false, "cd")]),
        ];
        for (old, new, parts) in cases {
            assert_eq!(said(&changed(old, new)), parts, "{old:?} to {new:?}");
        }
        let SelectionDifference::Changed {
            start, end, now, ..
        } = changed((2, 4), (1, 4))
        else {
            panic!("an end moved");
        };
        assert_eq!(
            (start, end, now),
            (Order::Before, Order::Same, NewSelection::NotAsked)
        );
    }

    /// A long selection is counted whole and carried cut.
    #[test]
    fn a_long_text_is_counted_whole_and_cut() {
        let units: Vec<u16> = "é".repeat(5000).encode_utf16().collect();
        let read = selected(&units);
        assert_eq!((read.characters, read.text.len()), (5000, 4096));
    }
}
