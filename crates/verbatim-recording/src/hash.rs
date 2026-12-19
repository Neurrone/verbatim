//! The hash a recording keeps of content it does not keep, such as an
//! audio chunk's samples or a pass's frames (`books/dev/src/explanation/design/recording.md`,
//! "What is recorded, and where"): 64-bit FNV-1a, which a replay recomputes over the same
//! bytes.

/// FNV-1a over `bytes`.
pub fn fnv1a(bytes: impl IntoIterator<Item = u8>) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;
    bytes.into_iter().fold(OFFSET, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(PRIME)
    })
}

#[cfg(test)]
mod tests {
    /// The published FNV-1a 64 values of the empty input and of "a".
    #[test]
    fn it_matches_the_published_values() {
        assert_eq!(super::fnv1a([]), 0xcbf2_9ce4_8422_2325);
        assert_eq!(super::fnv1a(*b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
