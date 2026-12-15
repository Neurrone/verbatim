//! Each row's hash, and the rows that have text.

use super::splitting::{crlf_lines, split_lines};
use super::{OldRow, Row};

/// The rows of `text`, a read's text from a row's start, split as the
/// memory splits a read ("Rows"): its lines split at line breaks, each
/// into rows of `width` cells, padding trimmed from each line's last row
/// only. For a caller that reads rows the memory does not keep, such as the
/// history above them, at the width a read found.
#[must_use]
pub fn rows_of(text: &str, width: usize) -> Vec<Row> {
    let text = text.strip_suffix("\r\n").unwrap_or(text);
    let rows = text
        .len()
        .checked_div(width.saturating_add(2))
        .unwrap_or(0)
        .saturating_add(1);
    split_lines(crlf_lines(text).map(|line| (line, 0)), rows, width)
}

/// Whether a read's screen shows text: anything but padding, line breaks
/// and other white space ("A read with no text"). The one test of it, for
/// the memory, which takes a read whose screen shows no text where the last
/// read's did as one between a program's clear and its reprint, and for the
/// caller that keeps where the next read starts.
#[must_use]
pub fn shows_text(screen: &str) -> bool {
    !crate::trim_padding(screen).trim().is_empty()
}

/// A 64-bit hash of `text`: the same in every process and build, so hashes
/// kept in the memory compare across reads. It takes the text eight bytes
/// at a time, read as little-endian words: each word is mixed into the hash
/// by a 64 by 64 to 128-bit multiplication whose two halves are folded
/// together, the length mixed in first and a last multiplication spreading
/// every bit over the result.
#[must_use]
pub fn hash(text: &str) -> u64 {
    let bytes = text.as_bytes();
    let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let mut hash = fold(length ^ HASH_SEED, HASH_FACTOR);
    let (words, rest) = bytes.as_chunks::<8>();
    for word in words {
        hash = fold(hash ^ u64::from_le_bytes(*word), HASH_FACTOR);
    }
    if !rest.is_empty() {
        let mut eight = [0; 8];
        for (slot, byte) in eight.iter_mut().zip(rest) {
            *slot = *byte;
        }
        hash = fold(hash ^ u64::from_le_bytes(eight), HASH_FACTOR);
    }
    fold(hash ^ HASH_SEED, HASH_FINISH)
}

/// The constants of [`hash`], numbers with their bits spread evenly: the
/// first 64 bits of the fractional parts of the golden ratio, the square
/// root of 2 and the square root of 3, the two factors odd.
const HASH_FACTOR: u64 = 0x9e37_79b9_7f4a_7c15;
const HASH_SEED: u64 = 0x6a09_e667_f3bc_c908;
const HASH_FINISH: u64 = 0xbb67_ae85_84ca_a73b;

/// The 128-bit product of `a` and `b`, its high and low halves combined
/// by exclusive or.
fn fold(a: u64, b: u64) -> u64 {
    // Never wraps: a product of two 64-bit numbers fits in 128 bits.
    let product = u128::from(a).wrapping_mul(u128::from(b));
    let high = u64::try_from(product >> 64).unwrap_or(u64::MAX);
    let low = u64::try_from(product & u128::from(u64::MAX)).unwrap_or(u64::MAX);
    high ^ low
}

/// What a row of the last read the alignment has not kept yet is.
pub(super) const GONE: OldRow = OldRow::Gone { lingering: false };

/// Whether `rows` has row `at` and it has text.
pub(super) fn has_text(rows: &[Row], at: usize) -> bool {
    rows.get(at).is_some_and(|row| !row.is_blank())
}

/// The indices of `rows` with text, in order.
pub(super) fn text_rows(rows: &[Row]) -> Vec<usize> {
    rows.iter()
        .enumerate()
        .filter(|(_, row)| !row.is_blank())
        .map(|(at, _)| at)
        .collect()
}

/// The hashes of the rows of `rows` at `indices`, in order.
pub(super) fn hashes<'a>(rows: &'a [Row], indices: &'a [usize]) -> impl Iterator<Item = u64> + 'a {
    indices
        .iter()
        .filter_map(|&at| rows.get(at))
        .map(|row| row.hash)
}

/// Whether old row `from` of `old` and new row `to` of `rows` have the same
/// text, as their hashes say.
pub(super) fn same_hash(old: &[Row], from: usize, rows: &[Row], to: usize) -> bool {
    matches!((old.get(from), rows.get(to)), (Some(old), Some(new)) if old.hash == new.hash)
}
