//! The alignment's computations (`books/dev/src/explanation/design/terminal-model.md`, "The
//! alignment"): the longest common subsequence of rows with the tie-break
//! of fewest blocks and then fewest rows moved, and the pairing of the
//! rows left between kept rows by likeness.

use std::collections::BTreeMap;

/// A kept row's worth in an alignment's score, above any number of blocks.
const KEPT: i64 = 1 << 42;
/// A block's cost in an alignment's score, above any number of rows moved.
const BLOCK: i64 = 1 << 21;
/// No predecessor.
const NONE: u32 = u32::MAX;

/// A kept pair found by the dynamic programming: old row `old` is new row
/// `new`, after the pair `prev` in the best alignment ending in it.
struct Match {
    old: usize,
    new: usize,
    prev: u32,
}

/// The longest common subsequence of the old rows `old` names and the new
/// rows `new` names (indices, each in increasing order), two rows kept when
/// `matches` says so of their positions in `old` and `new`, as pairs of an
/// old row's index and a new row's.
///
/// Among alignments that keep equally many rows, the one whose kept rows
/// move in the fewest blocks wins, a block being a run of kept pairs with
/// one shift (new index less old index), and then the one with the fewest
/// rows whose shift is not `fixed`, the shift of a row that did not move.
///
/// The dynamic programming runs over every cell of `old` by `new` once:
/// the best alignment ending in a kept pair either continues the block of
/// the best earlier pair on the same shift, which needs no new block, or
/// follows the best pair anywhere above and to the left of it, which
/// starts one; both are kept as running maxima, so each cell is a
/// comparison of two integers and a few additions.
pub(super) fn keep(
    old: &[usize],
    new: &[usize],
    matches: impl Fn(usize, usize) -> bool,
    fixed: isize,
) -> Vec<(usize, usize)> {
    let m = new.len();
    let (Some(&first_old), Some(&last_old), Some(&first_new), Some(&last_new)) =
        (old.first(), old.last(), new.first(), new.last())
    else {
        return Vec::new();
    };
    // Shifts run from the first new row less the last old row to the last
    // new row less the first old row.
    let low = isize_of(first_new).saturating_sub(isize_of(last_old));
    let span = usize::try_from(
        isize_of(last_new)
            .saturating_sub(isize_of(first_old))
            .saturating_sub(low)
            .saturating_add(1),
    )
    .unwrap_or(0);
    // Every cell starts with no pair, as each table is made.
    let empty = (0, NONE);
    let mut same: Vec<(i64, u32)> = vec![empty; span];
    let mut above: Vec<(i64, u32)> = vec![empty; m];
    let mut here: Vec<(i64, u32)> = vec![empty; m];
    let mut found: Vec<Match> = Vec::new();
    for (i, &old_index) in old.iter().enumerate() {
        let mut left = empty;
        for (j, &new_index) in new.iter().enumerate() {
            let mut best = above.get(j).copied().unwrap_or(empty);
            if left.0 > best.0 {
                best = left;
            }
            if matches(i, j) {
                let shift = isize_of(new_index).saturating_sub(isize_of(old_index));
                let moved = i64::from(shift != fixed);
                let diagonal = j
                    .checked_sub(1)
                    .and_then(|diagonal| above.get(diagonal))
                    .copied()
                    .unwrap_or(empty);
                let mut score = diagonal
                    .0
                    .saturating_add(KEPT)
                    .saturating_sub(BLOCK)
                    .saturating_sub(moved);
                let mut prev = diagonal.1;
                let slot = usize::try_from(shift.saturating_sub(low)).unwrap_or(0);
                let run = same.get(slot).copied().unwrap_or(empty);
                let continued = run.0.saturating_add(KEPT).saturating_sub(moved);
                if run.1 != NONE && continued > score {
                    score = continued;
                    prev = run.1;
                }
                let id = u32::try_from(found.len()).unwrap_or(NONE);
                found.push(Match {
                    old: old_index,
                    new: new_index,
                    prev,
                });
                if let Some(same) = same.get_mut(slot)
                    && score > same.0
                {
                    *same = (score, id);
                }
                if score > best.0 {
                    best = (score, id);
                }
            }
            if let Some(here) = here.get_mut(j) {
                *here = best;
            }
            left = best;
        }
        std::mem::swap(&mut above, &mut here);
    }
    let mut pairs = Vec::new();
    let mut at = above.last().map_or(NONE, |last| last.1);
    while at != NONE {
        let Some(pair) = usize::try_from(at).ok().and_then(|at| found.get(at)) else {
            break;
        };
        pairs.push((pair.old, pair.new));
        at = pair.prev;
    }
    pairs.reverse();
    pairs
}

fn isize_of(value: usize) -> isize {
    isize::try_from(value).unwrap_or(isize::MAX)
}

/// The mask of a character at `positions`, in increasing order: `words`
/// 64-bit words, bit `at % 64` of word `at / 64` set for each position.
fn mask(positions: &[usize], words: usize) -> Box<[u64]> {
    let mut rest = positions.iter().peekable();
    (0..words)
        .map(|word| {
            let mut bits = 0_u64;
            while let Some(at) = rest.next_if(|&&at| at / 64 == word) {
                bits |= 1 << (at % 64);
            }
            bits
        })
        .collect()
}

/// One row's characters, prepared for comparing by likeness.
pub(super) struct Likeness {
    chars: Vec<char>,
    /// How many 64-bit words a mask of the row's positions takes.
    words: usize,
    /// For each ASCII character the row holds, the bits of its positions,
    /// `words` words; other characters' are in `other`.
    ascii: [Option<Box<[u64]>>; 128],
    other: BTreeMap<char, Box<[u64]>>,
}

impl Likeness {
    pub(super) fn of(text: &str) -> Self {
        let chars: Vec<char> = text.chars().collect();
        let words = chars.len().div_ceil(64).max(1);
        // Each character's positions, in order.
        let mut positions: BTreeMap<char, Vec<usize>> = BTreeMap::new();
        for (at, &c) in chars.iter().enumerate() {
            positions.entry(c).or_default().push(at);
        }
        let mut ascii: [Option<Box<[u64]>>; 128] = std::array::from_fn(|_| None);
        let mut other = BTreeMap::new();
        for (c, positions) in positions {
            let mask = mask(&positions, words);
            match usize::try_from(u32::from(c))
                .ok()
                .and_then(|code| ascii.get_mut(code))
            {
                Some(entry) => *entry = Some(mask),
                None => {
                    other.insert(c, mask);
                }
            }
        }
        Self {
            chars,
            words,
            ascii,
            other,
        }
    }

    /// The bits of `c`'s positions, if the row holds it.
    fn mask(&self, c: char) -> Option<&[u64]> {
        // An ASCII character's mask is in `ascii`, any other's in `other`.
        match usize::try_from(u32::from(c))
            .ok()
            .and_then(|code| self.ascii.get(code))
        {
            Some(entry) => entry.as_deref(),
            None => self.other.get(&c).map(|mask| &**mask),
        }
    }

    /// How many characters `other` shares with this row in order: the
    /// length of their longest common subsequence, by the bit-parallel
    /// method, one pass over `other` with a few word operations per
    /// character.
    fn common(&self, other: &[char]) -> usize {
        let words = self.words;
        let mut v = vec![u64::MAX; words];
        for &c in other {
            let Some(mask) = self.mask(c) else {
                continue;
            };
            let mut carry = 0_u64;
            for (word, &mask) in v.iter_mut().zip(mask) {
                let kept = *word & mask;
                let rest = *word & !mask;
                let (sum, first) = word.overflowing_add(kept);
                let (sum, second) = sum.overflowing_add(carry);
                carry = u64::from(first || second);
                *word = sum | rest;
            }
        }
        // The bits past the row's length are outside it, whatever the
        // carries left in them.
        let mut zeros: u32 = 0;
        for (word, bits) in v.iter().enumerate() {
            let length = self
                .chars
                .len()
                .saturating_sub(word.saturating_mul(64))
                .min(64);
            let inside = if length == 64 {
                u64::MAX
            } else {
                (1_u64 << length).saturating_sub(1)
            };
            zeros = zeros.saturating_add((!bits & inside).count_ones());
        }
        usize::try_from(zeros).unwrap_or(0)
    }

    /// Whether two rows are alike ("The alignment"): neither blank, and
    /// sharing in order at least half the characters of the longer.
    pub(super) fn alike(&self, other: &Self) -> bool {
        let (a, b) = (&self.chars, &other.chars);
        if a.is_empty() || b.is_empty() {
            return false;
        }
        let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
        if short.len().saturating_mul(2) < long.len() {
            return false;
        }
        self.common(b).saturating_mul(2) >= long.len()
    }
}

/// A row left between two kept rows, offered to [`pair`]: its index, its
/// likeness, and `slot`, what the caller writes once it is paired.
pub(super) struct Candidate<T> {
    pub(super) at: usize,
    pub(super) likeness: Likeness,
    pub(super) slot: T,
}

/// Where the pairing's walk goes from an old row and a new row.
#[derive(Clone, Copy)]
enum Step {
    /// Pairs them, and goes on to the next of each.
    Take,
    /// Leaves the old row unpaired, and goes on to the next old row.
    Down,
    /// Leaves the new row unpaired, and goes on to the next new row.
    Right,
}

/// The pairing of the rows left between two kept rows as rewrites: an
/// order-keeping matching of alike rows, as many pairs as there can be,
/// and among those the most whose shift (new index less old index) is
/// `prefer`, the shift of the kept row beside them. Each pair is an old
/// candidate and a new one, moved out of `old` and `new`.
///
/// The best matching of the old rows from each one on with the new rows
/// from each one on is found from the last old row up, a row of values at
/// a time from the row below it, each cell keeping only its step. The walk
/// then follows the steps from the first old and new rows, taking the
/// candidates in order, so that no position is looked up.
pub(super) fn pair<A, B>(
    old: Vec<Candidate<A>>,
    new: Vec<Candidate<B>>,
    prefer: isize,
) -> Vec<(Candidate<A>, Candidate<B>)> {
    // The best matching of the old rows below with the new rows from each
    // one on, and past the last new row, where it is 0; below the last old
    // row, 0 throughout.
    let mut below = vec![0_i64; new.len().saturating_add(1)];
    // Each old row's steps, from the last old row up.
    let mut steps: Vec<Vec<Step>> = Vec::with_capacity(old.len());
    for old_row in old.iter().rev() {
        let mut values = Vec::with_capacity(below.len());
        let mut row_steps = Vec::with_capacity(new.len());
        // Past the last new row, nothing is matched.
        let mut right = 0_i64;
        values.push(right);
        let diagonals = below.iter().skip(1);
        for (new_row, (&down, &diagonal)) in new.iter().zip(below.iter().zip(diagonals)).rev() {
            // What keeping the old row as the new one adds, when they are
            // alike.
            let weight = old_row.likeness.alike(&new_row.likeness).then(|| {
                let shift = isize_of(new_row.at).saturating_sub(isize_of(old_row.at));
                KEPT.saturating_add(i64::from(shift == prefer))
            });
            let mut value = down.max(right);
            if let Some(weight) = weight {
                value = value.max(diagonal.saturating_add(weight));
            }
            let step = if weight.is_some_and(|weight| value == diagonal.saturating_add(weight)) {
                Step::Take
            } else if value == down {
                Step::Down
            } else {
                Step::Right
            };
            values.push(value);
            row_steps.push(step);
            right = value;
        }
        values.reverse();
        row_steps.reverse();
        below = values;
        steps.push(row_steps);
    }
    steps.reverse();
    // The walk: `taken` new rows are behind it, and `waiting` holds the new
    // row it stood on when it last went down.
    let mut pairs = Vec::new();
    let mut new_rows = new.into_iter();
    let mut waiting: Option<Candidate<B>> = None;
    let mut taken: usize = 0;
    'rows: for (old_row, row_steps) in old.into_iter().zip(steps) {
        let rest = waiting.take().into_iter().chain(new_rows.by_ref());
        for (step, new_row) in row_steps.into_iter().skip(taken).zip(rest) {
            match step {
                Step::Take => {
                    pairs.push((old_row, new_row));
                    taken = taken.saturating_add(1);
                    continue 'rows;
                }
                Step::Down => {
                    waiting = Some(new_row);
                    continue 'rows;
                }
                Step::Right => taken = taken.saturating_add(1),
            }
        }
        // Past the last new row.
        break;
    }
    pairs
}
