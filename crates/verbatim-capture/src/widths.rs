//! Conversions between pointer-sized and 64-bit integers. Verbatim runs on
//! 64-bit Windows alone, where the two are one size: each conversion moves
//! the eight bytes as they are, and builds on no other target.

/// A pointer-sized value as 64 bits.
pub(crate) const fn wide(value: usize) -> u64 {
    u64::from_ne_bytes(value.to_ne_bytes())
}

/// A signed pointer-sized value as 64 bits.
pub(crate) const fn wide_signed(value: isize) -> i64 {
    i64::from_ne_bytes(value.to_ne_bytes())
}

/// A 64-bit value as a pointer-sized one.
pub(crate) const fn narrow(value: u64) -> usize {
    usize::from_ne_bytes(value.to_ne_bytes())
}

/// A count Windows gives as 32 bits, as a length.
pub(crate) fn count(value: u32) -> usize {
    narrow(u64::from(value))
}
