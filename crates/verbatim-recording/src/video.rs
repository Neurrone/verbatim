//! The video's own file, `video.jsonl` (`docs/design/recording.md`,
//! sections 6.2 and 7.5): written by the recording process's frame thread
//! alone, one JSON object a line, appended as the video runs. A crash
//! during a write leaves at most one torn line, its last, which the loader
//! reads by the same rule as a log's.

use std::fmt;
use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};

/// One line of `video.jsonl`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoLine {
    /// The video's first frame is in ffmpeg: its start, the video start.
    VideoStart {
        /// The first frame's present time, in microseconds on the run's
        /// clock.
        at: u64,
        /// Frames a second.
        rate: u32,
        /// The screen's width, in pixels.
        width: u32,
        /// The screen's height, in pixels.
        height: u32,
    },
    /// A frame slot written more than one interval after its due time.
    VideoLate {
        /// The slot, counted from 0 at the video start.
        slot: u64,
        /// How late its write was, in microseconds.
        late: u64,
    },
    /// The capture ended.
    VideoEnd {
        /// The frames written.
        frames: u64,
        /// How it ended.
        how: VideoEnd,
    },
}

/// How a capture ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoEnd {
    /// Its input was closed and ffmpeg exited within its bound.
    Closed,
    /// ffmpeg did not exit within 15 s of its input closing, and was ended.
    Killed,
    /// It failed while running, with the error.
    Failed(String),
    /// It never started, with why.
    NotStarted(String),
}

/// `video.jsonl`, loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Video {
    /// Its whole lines, in order.
    pub lines: Vec<VideoLine>,
    /// The bytes of a torn last line, cut off by this load.
    pub torn: Option<NonZeroU64>,
}

impl Video {
    /// The video start, if the video started.
    #[must_use]
    pub fn start(&self) -> Option<u64> {
        self.lines.iter().find_map(|line| match line {
            VideoLine::VideoStart { at, .. } => Some(*at),
            VideoLine::VideoLate { .. } | VideoLine::VideoEnd { .. } => None,
        })
    }

    /// How the capture ended, if its end was written.
    #[must_use]
    pub fn end(&self) -> Option<&VideoEnd> {
        self.lines.iter().find_map(|line| match line {
            VideoLine::VideoEnd { how, .. } => Some(how),
            VideoLine::VideoStart { .. } | VideoLine::VideoLate { .. } => None,
        })
    }
}

/// Why `video.jsonl` could not be loaded.
#[derive(Debug, PartialEq, Eq)]
pub struct VideoError {
    /// The line's place in the file, from 1.
    pub place: usize,
    /// Why.
    pub why: String,
}

impl fmt::Display for VideoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "video.jsonl, line {}: {}", self.place, self.why)
    }
}

impl std::error::Error for VideoError {}

/// One line's text, newline included.
///
/// # Errors
///
/// It cannot be written as JSON, which no line's content makes.
pub fn line_text(line: &VideoLine) -> Result<String, serde_json::Error> {
    let mut text = serde_json::to_string(line)?;
    text.push('\n');
    Ok(text)
}

/// Loads `video.jsonl` from its bytes: whole lines, then at most one torn
/// line, which is the file's cut. Its rules: `video_start` is the first
/// line unless the capture never started, whose `video_end` is then the
/// only line; `video_late` comes between the start and the end; and
/// nothing follows `video_end`.
///
/// # Errors
///
/// A line is not a video line, or breaks one of the rules.
pub fn load_video(bytes: &[u8]) -> Result<Video, VideoError> {
    let (whole, torn) = match bytes.iter().rposition(|&byte| byte == b'\n') {
        Some(newline) => bytes.split_at(newline.saturating_add(1)),
        None => bytes.split_at(0),
    };
    let mut lines = Vec::new();
    for (index, text) in whole
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty())
        .enumerate()
    {
        let place = index.saturating_add(1);
        let bad = |why: String| VideoError { place, why };
        let line: VideoLine =
            serde_json::from_slice(text).map_err(|error| bad(error.to_string()))?;
        let started = matches!(lines.first(), Some(VideoLine::VideoStart { .. }));
        let ended = lines
            .iter()
            .any(|line| matches!(line, VideoLine::VideoEnd { .. }));
        if ended {
            return Err(bad("a line after the video's end".to_owned()));
        }
        match &line {
            VideoLine::VideoStart { .. } if !lines.is_empty() => {
                return Err(bad("a second start".to_owned()));
            }
            VideoLine::VideoLate { .. } if !started => {
                return Err(bad("a late slot before the video's start".to_owned()));
            }
            VideoLine::VideoEnd {
                how: VideoEnd::NotStarted(_),
                ..
            } if started => {
                return Err(bad("a video that started ends as never started".to_owned()));
            }
            VideoLine::VideoEnd {
                how: VideoEnd::Closed | VideoEnd::Killed | VideoEnd::Failed(_),
                ..
            } if !started => {
                return Err(bad("a video that never started ends as run".to_owned()));
            }
            VideoLine::VideoStart { .. }
            | VideoLine::VideoLate { .. }
            | VideoLine::VideoEnd { .. } => {}
        }
        lines.push(line);
    }
    let torn = NonZeroU64::new(u64::try_from(torn.len()).map_err(|error| VideoError {
        place: lines.len().saturating_add(1),
        why: format!("a torn line longer than a file can be: {error}"),
    })?);
    Ok(Video { lines, torn })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> VideoLine {
        VideoLine::VideoStart {
            at: 1_000,
            rate: 15,
            width: 1920,
            height: 1080,
        }
    }

    fn text(lines: &[VideoLine]) -> String {
        lines.iter().map(|line| line_text(line).unwrap()).collect()
    }

    #[test]
    fn a_video_reads_back_with_its_start_and_a_torn_last_line() {
        let lines = vec![
            start(),
            VideoLine::VideoLate {
                slot: 3,
                late: 90_000,
            },
            VideoLine::VideoEnd {
                frames: 40,
                how: VideoEnd::Closed,
            },
        ];
        let written = text(&lines);
        assert!(
            written.starts_with("{\"video_start\":{\"at\":1000,"),
            "{written}"
        );
        let video = load_video(written.as_bytes()).unwrap();
        assert_eq!(video.lines, lines);
        assert_eq!(video.start(), Some(1_000));
        assert_eq!(video.end(), Some(&VideoEnd::Closed));
        let torn = format!("{}{{\"video_la", text(&lines[..1]));
        let video = load_video(torn.as_bytes()).unwrap();
        assert_eq!(video.torn, NonZeroU64::new(10));
        assert_eq!(video.end(), None);
    }

    #[test]
    fn a_video_whose_start_is_missing_or_out_of_place_is_refused() {
        let late = VideoLine::VideoLate { slot: 1, late: 1 };
        let closed = VideoLine::VideoEnd {
            frames: 0,
            how: VideoEnd::Closed,
        };
        for lines in [
            vec![late.clone()],
            vec![closed.clone()],
            vec![start(), start()],
            vec![start(), closed.clone(), late],
            vec![
                start(),
                VideoLine::VideoEnd {
                    frames: 0,
                    how: VideoEnd::NotStarted("no ffmpeg".to_owned()),
                },
            ],
        ] {
            assert!(load_video(text(&lines).as_bytes()).is_err(), "{lines:?}");
        }
        let never = vec![VideoLine::VideoEnd {
            frames: 0,
            how: VideoEnd::NotStarted("no ffmpeg".to_owned()),
        }];
        assert_eq!(load_video(text(&never).as_bytes()).unwrap().start(), None);
    }
}
