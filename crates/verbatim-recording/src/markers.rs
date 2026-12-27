//! The runner's own file, `markers.jsonl`: what a scenario's runner did and
//! when, one JSON object a line: a line for each step, written before the
//! step's input is sent, and one for the last step's end. A marker holds the recorded machine's raw
//! performance counter, since the runner has no reading of the run's
//! clock; sealing places it there by the recording's header.
//!
//! The step that starts the reader is marked with the counter read before the launch,
//! and its line written once the reader has started, since the guardian refuses a
//! folder that is not empty.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::line::{Header, placed};

/// The file's name in a recording's folder.
pub const MARKERS: &str = "markers.jsonl";

/// One line of `markers.jsonl`: what the runner did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    /// The recorded machine's raw performance counter, read before the
    /// step's input was sent.
    pub counter: i64,
    /// The token of the runner's run, which the names of what its scenario
    /// opened hold, and so what Verbatim said of them.
    pub run: String,
    /// What it did.
    pub did: Did,
}

/// What a runner did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Did {
    /// A step is about to be done.
    Step {
        /// Which, as its heading in the scenario's speech files begins:
        /// `step 2`.
        name: String,
        /// What it does, all its actions in order, as its heading goes on.
        act: String,
    },
    /// The last step ended, all it said heard: what Verbatim says after is
    /// no step's. A run whose last step ends with Verbatim's exit has none,
    /// since Verbatim has gone.
    End,
}

/// A step as its heading in the scenario's speech files.
impl fmt::Display for Did {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Step { name, act } => write!(f, "{name}: {act}"),
            Self::End => f.write_str("the end of the steps"),
        }
    }
}

impl Marker {
    /// Its line's text, newline included.
    ///
    /// # Errors
    ///
    /// It cannot be written as JSON, which no marker's content makes.
    pub fn text(&self) -> Result<String, serde_json::Error> {
        let mut text = serde_json::to_string(self)?;
        text.push('\n');
        Ok(text)
    }
}

/// A marker with its place on the run's clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedMarker {
    /// When, in microseconds on the run's clock.
    pub t: u64,
    /// The marker.
    pub marker: Marker,
}

/// What is wrong with a line of `markers.jsonl`.
#[derive(Debug, PartialEq, Eq)]
pub enum MarkerFault {
    /// It has no newline: its write was cut.
    Cut,
    /// It is no marker, and why.
    Unread(String),
    /// Its counter, this one, has no place on the run's clock.
    Unplaced(i64),
}

/// Why `markers.jsonl` could not be loaded.
#[derive(Debug, PartialEq, Eq)]
pub struct MarkersError {
    /// The line's place in the file, from 1.
    pub place: usize,
    /// What is wrong with it.
    pub fault: MarkerFault,
}

impl fmt::Display for MarkersError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{MARKERS}, line {}: ", self.place)?;
        match &self.fault {
            MarkerFault::Cut => f.write_str("it is cut, with no newline"),
            MarkerFault::Unread(why) => write!(f, "no marker: {why}"),
            MarkerFault::Unplaced(counter) => write!(
                f,
                "its counter {counter} has no place on the recording's clock"
            ),
        }
    }
}

impl std::error::Error for MarkersError {}

/// Loads `markers.jsonl` from its bytes, each marker placed on the clock of
/// the recording whose header is `header`.
///
/// # Errors
///
/// A line is cut, is no marker, or has a counter the clock has no place for.
pub fn load_markers(bytes: &[u8], header: &Header) -> Result<Vec<PlacedMarker>, MarkersError> {
    let mut markers = Vec::new();
    for (index, line) in bytes.split_inclusive(|&byte| byte == b'\n').enumerate() {
        let bad = |fault| MarkersError {
            place: index.saturating_add(1),
            fault,
        };
        let text = line
            .strip_suffix(b"\n")
            .ok_or_else(|| bad(MarkerFault::Cut))?;
        let marker: Marker = serde_json::from_slice(text)
            .map_err(|error| bad(MarkerFault::Unread(error.to_string())))?;
        let t = placed(marker.counter, header.frequency, header.offset)
            .ok_or_else(|| bad(MarkerFault::Unplaced(marker.counter)))?;
        markers.push(PlacedMarker { t, marker });
    }
    Ok(markers)
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use super::*;
    use crate::line::{Profile, VERSION, VideoStart, Windows};
    use crate::utf16::Utf16;

    /// A header whose counter counts ten a second, on a clock 1,000
    /// microseconds ahead of it.
    fn header() -> Header {
        Header {
            version: VERSION,
            commit: "x".to_owned(),
            profile: Profile::Debug,
            windows: Windows {
                build: 1,
                revision: 1,
                display_version: Utf16::from("25H2"),
                uia_core: Utf16::from("1"),
            },
            frequency: NonZeroU64::new(10).unwrap(),
            offset: 1_000,
            video: VideoStart::None,
        }
    }

    fn marker(counter: i64) -> Marker {
        Marker {
            counter,
            run: "mwp1l".to_owned(),
            did: Did::Step {
                name: "step 1".to_owned(),
                act: "press alt".to_owned(),
            },
        }
    }

    #[test]
    fn a_marker_is_one_line_and_is_placed_by_the_header() {
        let text = marker(30).text().unwrap();
        assert_eq!(
            text,
            "{\"counter\":30,\"run\":\"mwp1l\",\"did\":{\"step\":{\"name\":\"step 1\",\"act\":\"press alt\"}}}\n"
        );
        let both = format!("{text}{}", marker(45).text().unwrap());
        let placed = |t, counter| PlacedMarker {
            t,
            marker: marker(counter),
        };
        assert_eq!(
            load_markers(both.as_bytes(), &header()),
            Ok(vec![placed(3_001_000, 30), placed(4_501_000, 45)])
        );
        assert_eq!(load_markers(b"", &header()), Ok(Vec::new()));
    }

    /// Each fault names its line: the second here, after a good one.
    #[test]
    fn a_line_that_is_cut_no_marker_or_unplaced_is_refused() {
        let first = marker(30).text().unwrap();
        let why = |second: &str| {
            load_markers(format!("{first}{second}").as_bytes(), &header())
                .unwrap_err()
                .to_string()
        };
        let whole = marker(45).text().unwrap();
        assert_eq!(
            why(whole.trim_end()),
            "markers.jsonl, line 2: it is cut, with no newline"
        );
        for no_marker in [
            "\n",
            "{\"counter\":45,\"step\":\"step 2\"}\n",
            "{\"counter\":45,\"step\":\"step 2\",\"act\":\"\",\"more\":1}\n",
        ] {
            let why = why(no_marker);
            assert!(
                why.starts_with("markers.jsonl, line 2: no marker: "),
                "{why}"
            );
        }
        assert_eq!(
            why(&marker(-1).text().unwrap()),
            "markers.jsonl, line 2: its counter -1 has no place on the recording's clock"
        );
    }
}
