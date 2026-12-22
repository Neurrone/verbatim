//! A ring's layout: its four header words, its start region, its panic
//! slots and its frames, as plain values, which the writer and the loader
//! share.

/// The magic word's tag, its high 32 bits: `VbRg`.
const MAGIC_TAG: u64 = 0x5662_5267;

/// The layout's version, the magic word's bits 16 to 31.
const RING_VERSION: u64 = 1;

/// The word holding `start_end`: where the start region ends, in bytes
/// from the section's start; [`NOT_BEGUN`] or [`ABANDONED`] before.
pub(super) const START_END: usize = 1;

/// The word holding `reserved`: the absolute byte offset the writer has
/// claimed up to.
pub(super) const RESERVED: usize = 2;

/// The word holding `written`: the absolute byte offset of the end of the
/// last whole frame.
pub(super) const WRITTEN: usize = 3;

/// The header's words, before the start region.
pub(super) const HEADER_WORDS: usize = 4;

/// `start_end` while the start is being written.
pub(super) const NOT_BEGUN: u64 = 0;

/// `start_end` once the recorder could not start.
pub(super) const ABANDONED: u64 = u64::MAX;

/// The panic slots.
pub const SLOTS: usize = 8;

/// A panic slot's bytes in a process's ring (Claude, 2026-12-20).
pub const SLOT_BYTES: usize = 64 * 1024;

/// A panic slot's words before its input's bytes: its sequence word, the
/// panic's line number, the input's line number, what became of the
/// input, and the input's length.
pub(super) const SLOT_HEAD: usize = 5;

/// The fewest words a panic slot has: its head and one word of bytes.
pub(super) const MIN_SLOT_WORDS: usize = SLOT_HEAD + 1;

/// The most words a panic slot has, those of [`SLOT_BYTES`].
pub(super) const MAX_SLOT_WORDS: usize = SLOT_BYTES / 8;

/// The fewest words a ring holds after its slots.
pub(super) const MIN_RING_WORDS: usize = 8;

/// A frame's words before its bytes: the ring's sequence number, the
/// kind, a number and the length in bytes. The number is a line's own; a
/// blob's is the last line framed before it, zero before the first, so
/// that a window holding no line still counts the lines overwritten; the
/// header's is zero.
pub(super) const FRAME_HEAD: usize = 4;

/// A frame of the header line.
pub(super) const KIND_HEADER: u64 = 1;

/// A frame of a numbered line.
pub(super) const KIND_LINE: u64 = 2;

/// A frame of a blob: its hash's 32 bytes, then its bytes.
pub(super) const KIND_BLOB: u64 = 3;

/// A slot whose input's bytes were copied.
pub(super) const SLOT_COPIED: u64 = 1;

/// A slot whose input's frame had been overwritten.
pub(super) const SLOT_OVERWRITTEN: u64 = 2;

/// A slot whose input was longer than the slot.
pub(super) const SLOT_TOO_LONG: u64 = 3;

/// A slot whose input is in no ring frame: it was lost.
pub(super) const SLOT_NOT_IN_RING: u64 = 4;

/// The magic word of a ring whose slots have `slot_words` words.
pub(super) fn magic(slot_words: usize) -> u64 {
    MAGIC_TAG << 32 | RING_VERSION << 16 | word(slot_words)
}

/// `n` as a word; every count here fits one.
pub(super) fn word(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// Where a begun ring's parts are, in words from the section's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Layout {
    /// A panic slot's words.
    pub(super) slot_words: usize,
    /// The first slot's first word: the start region's end.
    pub(super) slots: usize,
    /// The ring's first word.
    pub(super) ring: usize,
    /// The ring's words.
    pub(super) capacity: usize,
}

impl Layout {
    /// The layout a section of `len` words holds, from its `magic` word and
    /// its `start_end`.
    ///
    /// # Errors
    ///
    /// The magic word is not this layout's, the process had not begun or
    /// abandoned its log, or the parts do not fit.
    pub(super) fn of(magic: u64, start_end: u64, len: usize) -> Result<Self, String> {
        if magic >> 32 != MAGIC_TAG || (magic >> 16) & 0xFFFF != RING_VERSION {
            return Err(format!(
                "{magic:#018x} is not a ring of layout {RING_VERSION}"
            ));
        }
        let slot_words = usize::try_from(magic & 0xFFFF).unwrap_or(0);
        if !(MIN_SLOT_WORDS..=MAX_SLOT_WORDS).contains(&slot_words) {
            return Err(format!("a panic slot of {slot_words} words"));
        }
        let start = match start_end {
            NOT_BEGUN => return Err("the process had not begun its log".to_owned()),
            ABANDONED => return Err("the process abandoned its log".to_owned()),
            bytes if !bytes.is_multiple_of(8) => {
                return Err(format!("the start region ends at byte {bytes}, not a word"));
            }
            bytes => usize::try_from(bytes / 8).unwrap_or(usize::MAX),
        };
        Self::after_start(slot_words, start, len)
            .ok_or_else(|| format!("a start region of {start} words leaves no ring in {len}"))
    }

    /// The layout once the start region ends at word `start`; none when no
    /// ring fits after it.
    pub(super) fn after_start(slot_words: usize, start: usize, len: usize) -> Option<Self> {
        if start < HEADER_WORDS {
            return None;
        }
        let ring = slot_words.checked_mul(SLOTS)?.checked_add(start)?;
        let capacity = len.checked_sub(ring)?;
        (capacity >= MIN_RING_WORDS).then_some(Self {
            slot_words,
            slots: start,
            ring,
            capacity,
        })
    }

    /// Each slot's sequence word.
    pub(super) fn slot_seqs(&self) -> Vec<usize> {
        (0..SLOTS).filter_map(|k| self.slot(k)).collect()
    }

    /// Slot `k`'s first word, its sequence word.
    pub(super) fn slot(&self, k: usize) -> Option<usize> {
        self.slot_words.checked_mul(k)?.checked_add(self.slots)
    }

    /// The bytes a slot holds of its input.
    pub(super) fn slot_room(&self) -> usize {
        self.slot_words.saturating_sub(SLOT_HEAD).saturating_mul(8)
    }

    /// The ring's bytes.
    pub(super) fn capacity_bytes(&self) -> u64 {
        word(self.capacity).saturating_mul(8)
    }

    /// The place below which a writer that has claimed up to `reserved` may
    /// have overwritten the ring's bytes.
    pub(super) fn overwritten(&self, reserved: u64) -> u64 {
        reserved.saturating_sub(self.capacity_bytes())
    }

    /// The section's index of the ring's word at absolute word offset `at`.
    pub(super) fn index(&self, at: u64) -> usize {
        let within = at.checked_rem(word(self.capacity)).unwrap_or(0);
        usize::try_from(within)
            .unwrap_or(0)
            .saturating_add(self.ring)
    }
}

/// The words of a frame of `len` bytes; none past what a count holds.
pub(super) fn frame_words(len: usize) -> Option<usize> {
    len.div_ceil(8).checked_add(FRAME_HEAD)?.checked_add(1)
}

/// `bytes` as little-endian words, the last padded with zeros.
pub(super) fn packed(bytes: &[u8]) -> impl Iterator<Item = u64> + '_ {
    bytes.chunks(8).map(|chunk| {
        let mut word = [0_u8; 8];
        for (to, from) in word.iter_mut().zip(chunk) {
            *to = *from;
        }
        u64::from_le_bytes(word)
    })
}

/// The `len` bytes `words` hold, little-endian; none when a padding byte is
/// not zero or the words are too few.
pub(super) fn unpacked(words: impl Iterator<Item = u64>, len: usize) -> Option<Vec<u8>> {
    let mut bytes: Vec<u8> = Vec::with_capacity(len);
    for word in words.take(len.div_ceil(8)) {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    if bytes.len() < len {
        return None;
    }
    let padding = bytes.split_off(len);
    padding.iter().all(|&byte| byte == 0).then_some(bytes)
}
