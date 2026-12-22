//! A process's copied ring read as a log ([`crate::copying`]): its frames
//! file with the rest its parent saved laid over it, read forward by each
//! frame's length, and whether the log is whole. A file's length proves
//! nothing: the log ends at the first frame that is malformed or does not
//! follow the last by the ring's own number, so at a hole, at zeros, or where
//! the bytes end inside a frame, and before a `gap` line or a text that is no
//! line.

use super::dump::{Dumped, Gaps, load_window};
use super::{LoadError, Log};
use crate::copying::{Stored, stored};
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
        /// early, in words.
        short: Option<String>,
    },
    /// Copying began in mid-run, and the files hold no whole frame from there
    /// on: how many lines were written before is not known.
    Empty,
    /// The process was ended before its start was written.
    NotRecorded,
}

/// `bytes` as words, without a last one cut short.
fn words(bytes: &[u8]) -> Vec<u64> {
    let (words, _) = bytes.as_chunks::<8>();
    words.iter().map(|word| u64::from_le_bytes(*word)).collect()
}

/// The place `bytes` after `at`.
fn past(at: u64, bytes: usize) -> u64 {
    at.saturating_add(u64::try_from(bytes).unwrap_or(u64::MAX))
}

/// The ring's bytes `file` holds, with `rest`'s laid over them at their own
/// place; as they are where the rest begins past their end, and none where it
/// begins before them.
fn laid(file: &Stored<'_>, rest: &Stored<'_>) -> Option<Vec<u8>> {
    let from = usize::try_from(rest.at.checked_sub(file.at)?).ok()?;
    let Some((before, _)) = file.ring.split_at_checked(from) else {
        return Some(file.ring.to_vec());
    };
    // Its copier may have gone on after the rest was read.
    let after = file.ring.get(from.checked_add(rest.ring.len())?..);
    Some([before, rest.ring, after.unwrap_or_default()].concat())
}

/// Loads `id`'s log from its frames file's bytes, `file`, and those of its
/// rest, where its parent saved one.
///
/// # Errors
///
/// A file is another's, the rest is not whole or begins before the file does,
/// or the log's lines break one of the format's rules, as for
/// [`load_dump`](super::load_dump).
pub fn load_frames(id: LogId, file: &[u8], rest: Option<&[u8]>) -> Result<FramesLog, LoadError> {
    let image = |why: String| LoadError::Image { log: id, why };
    let Some(file) = stored(file).map_err(image)? else {
        return Ok(FramesLog::NotRecorded);
    };
    let start = run(&words(file.start), Some(0));
    if start.broken.is_some() {
        return Ok(FramesLog::NotRecorded);
    }
    let whole = |rest| stored(rest)?.ok_or_else(|| "its rest is not whole".to_owned());
    let rest = rest.map(whole).transpose().map_err(image)?;
    let stream = match &rest {
        None => file.ring.to_vec(),
        Some(rest) => laid(&file, rest)
            .ok_or_else(|| image("its rest begins before its file does".to_owned()))?,
    };
    let from_start = file.at == 0;
    let ring = run(&words(&stream), from_start.then_some(0));
    if !from_start && ring.frames.is_empty() {
        return Ok(FramesLog::Empty);
    }
    let window = FrameWindow {
        start: start.frames,
        ring: ring.frames,
        from_start,
    };
    let (log, before) = load_window(id, &window, Gaps::EndTheLog)?;
    let held = before.as_ref().map_or(window.ring.len(), |end| end.held);
    let held: usize = window.ring.iter().take(held).map(|frame| frame.words).sum();
    let at = past(file.at, held.saturating_mul(8));
    let ring_end = rest.map(|rest| past(rest.at, rest.ring.len()));
    let short = match (stopped(log.log()), ring_end) {
        (Some(StopWhy::Quit), _) => None,
        (Some(StopWhy::Failed(why)), _) => Some(format!("its recorder failed: {why}")),
        (None, Some(end)) if at >= end => None,
        (None, end) => Some(match (before.map(|end| end.why).or(ring.broken), end) {
            (Some(why), _) => format!("it ends at {at}: {why}"),
            (None, Some(end)) => format!("it ends at {at}, and its ring at {end}"),
            (None, None) => format!("it ends at {at}, and nothing says where its ring did"),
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
