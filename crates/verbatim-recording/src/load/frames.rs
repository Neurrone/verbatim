//! A process's copied ring read as a log ([`crate::copying`]): its frames
//! file with the rest its parent saved laid over it, read forward by each
//! frame's length, and whether the log is whole. A file's length proves
//! nothing: the log ends at the first frame that is malformed or does not
//! follow the last by the ring's own number, so at a hole, at zeros, or where
//! the bytes end inside a frame, and before a `gap` line or a text that is no
//! line.

use std::num::NonZeroU64;

use super::dump::{Before, Dumped, Gaps, load_window};
use super::{LoadError, Log};
use crate::copying::{FramesHead, rest_of};
use crate::ids::LogId;
use crate::line::{Kind, StopWhy, Stopped};
use crate::ring::{FrameWindow, run};

/// What came of a process's frames file.
#[derive(Clone, Debug, PartialEq)]
pub enum FramesLog {
    /// Its log.
    Loaded {
        /// The log, by whether it replays.
        log: Box<Dumped>,
        /// None where it is whole: its frames run unbroken to the `stopped`
        /// line of a quit, or to the end its rest gives. Otherwise why it ends
        /// early.
        short: Option<Short>,
    },
    /// The process was ended before its start was written.
    NotRecorded,
}

/// Why a log ends early.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Short {
    /// Its recorder stopped for a failure.
    Failed(String),
    /// Lines were lost, which the `gap` line numbered so counts.
    Gap(NonZeroU64),
    /// The text of the line numbered so is no line, with why.
    NoLine(NonZeroU64, String),
    /// Its frames end before its ring did, or nothing says where the ring
    /// ended.
    Frames {
        /// The place in the ring its last frame ends at.
        at: u64,
        /// Where the ring ended, as its rest says.
        ring: Option<u64>,
        /// Why what follows is no next frame; none at the bytes' end.
        why: Option<String>,
    },
}

/// `bytes` as words, without a last one cut short.
fn words(bytes: &[u8]) -> Vec<u64> {
    let (words, _) = bytes.as_chunks::<8>();
    words.iter().map(|word| u64::from_le_bytes(*word)).collect()
}

/// `copied`, the ring's bytes from the place `began`, with `rest` laid over it
/// at its own place, `at`; as it is where the rest begins past its end.
fn laid(copied: &[u8], began: u64, (at, rest): (u64, &[u8])) -> Option<Vec<u8>> {
    let from = usize::try_from(at.checked_sub(began)?).ok()?;
    let Some((before, _)) = copied.split_at_checked(from) else {
        return Some(copied.to_vec());
    };
    // Its copier may have gone on after the rest was read.
    let after = copied.get(from.checked_add(rest.len())?..);
    Some([before, rest, after.unwrap_or_default()].concat())
}

/// Loads `id`'s log from its frames file's bytes, `file`, and those of its
/// rest, where its parent saved one.
///
/// # Errors
///
/// A file is another's, the rest begins before the file does, or the log's
/// lines break one of the format's rules, as for
/// [`load_dump`](super::load_dump).
pub fn load_frames(id: LogId, file: &[u8], rest: Option<&[u8]>) -> Result<FramesLog, LoadError> {
    let image = |why: String| LoadError::Image { log: id, why };
    let Some(head) = FramesHead::of(file).map_err(image)? else {
        return Ok(FramesLog::NotRecorded);
    };
    let Some((start, copied)) = head.split(file) else {
        return Ok(FramesLog::NotRecorded);
    };
    let start = run(&words(start), Some(0));
    if start.broken.is_some() {
        return Ok(FramesLog::NotRecorded);
    }
    let rest = rest.map(rest_of).transpose().map_err(image)?.flatten();
    let stream = match rest {
        None => copied.to_vec(),
        Some(rest) => laid(copied, head.began, rest)
            .ok_or_else(|| image("its rest begins before its file does".to_owned()))?,
    };
    let from_start = head.began == 0;
    let ring = run(&words(&stream), from_start.then_some(0));
    let at = u64::try_from(ring.words)
        .unwrap_or(u64::MAX)
        .saturating_mul(8)
        .saturating_add(head.began);
    let ring_end =
        rest.map(|(at, rest)| at.saturating_add(u64::try_from(rest.len()).unwrap_or(u64::MAX)));
    let window = FrameWindow {
        start: start.frames,
        ring: ring.frames,
        from_start,
    };
    let (log, before) = load_window(id, &window, Gaps::EndTheLog)?;
    let short = match (before, stopped(log.log())) {
        (Some(Before::Gap(n)), _) => Some(Short::Gap(n)),
        (Some(Before::NoLine(n, why)), _) => Some(Short::NoLine(n, why.to_string())),
        (None, Some(StopWhy::Failed(why))) => Some(Short::Failed(why.clone())),
        (None, Some(StopWhy::Quit)) => None,
        (None, None) if ring_end.is_some_and(|end| at >= end) => None,
        (None, None) => Some(Short::Frames {
            at,
            ring: ring_end,
            why: ring.broken,
        }),
    };
    Ok(FramesLog::Loaded {
        log: Box::new(log),
        short,
    })
}

/// Why `log`'s recorder stopped, where its last line says so.
fn stopped(log: &Log) -> Option<&StopWhy> {
    if let Kind::Stopped(Stopped { why }) = &log.lines.last()?.line.kind {
        Some(why)
    } else {
        None
    }
}
