//! How a length of time reads to a person: milliseconds to a tenth.

use std::fmt;
use std::time::Duration;

/// Microseconds shown as milliseconds to the nearest tenth, rounded half
/// up, exactly and with no cap: how every length of time a person reads is
/// shown, while data keeps its microseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tenths(pub u64);

impl Tenths {
    /// A measured length of time, its microseconds capped at the largest
    /// count.
    #[must_use]
    pub fn of(length: Duration) -> Self {
        Self(u64::try_from(length.as_micros()).unwrap_or(u64::MAX))
    }
}

impl fmt::Display for Tenths {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // At most a hundredth of the clock's range and one more, so the sum
        // is exact.
        let tenths = (self.0 / 100).saturating_add(u64::from(self.0 % 100 >= 50));
        write!(formatter, "{}.{}", tenths / 10, tenths % 10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The times shown are exact tenths, rounded half up, with no cap.
    #[test]
    fn milliseconds_are_shown_to_the_nearest_tenth() {
        let shown = [0, 49, 50, 149, 150, 9_950, u64::MAX].map(|us| Tenths(us).to_string());
        assert_eq!(
            shown,
            [
                "0.0",
                "0.0",
                "0.1",
                "0.1",
                "0.2",
                "10.0",
                "18446744073709551.6"
            ]
        );
    }

    /// A measured length shows the same, and one past the count's range
    /// shows the largest.
    #[test]
    fn a_measured_length_shows_its_milliseconds() {
        assert_eq!(
            Tenths::of(Duration::from_micros(12_345)).to_string(),
            "12.3"
        );
        assert_eq!(Tenths::of(Duration::MAX), Tenths(u64::MAX));
    }
}
