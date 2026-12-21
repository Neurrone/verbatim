//! A process's ring, copied into a dump, read as a log: its start region,
//! then the window of whole frames its copy holds, every line frame kept
//! with its number, after the numbers overwritten below the window, which
//! the log counts but holds no line for.
//!
//! A dump of several sections is cut at one time ([`load_dump_folder`];
//! `docs/design/trace.md`, "The common window"), so that every message a
//! log holds read, the log of its sender holds sent.

use std::collections::BTreeMap;
use std::fs;
use std::num::NonZeroU64;
use std::path::Path;

use super::check::check;
use super::start::start_points;
use super::{Cuts, Ending, LoadError, Log, Span, header_of};
use crate::dump::{CopyRecord, DUMP_FILE, DumpRecord, SectionRecord, ring_file};
use crate::ids::LogId;
use crate::line::{Header, Kind, Line};
use crate::ring::{Frame, FrameKind, parse, unbegun};

/// A dump's log, by whether it replays.
#[derive(Clone, Debug, PartialEq)]
pub enum Dumped {
    /// The window reaches the ring's first frame, so the log holds every
    /// line since the process's start and replays from it.
    FromStart(Log),
    /// Frames were overwritten below the window, and the log replays from
    /// its newest root part a replay may start at ([`super::usable`]).
    FromCheckpoint {
        /// The log: its start region's lines, then the window's, each
        /// with its own number.
        log: Log,
        /// The line numbers overwritten between them.
        overwritten: Option<Overwritten>,
        /// The root part's number.
        start: NonZeroU64,
    },
    /// Frames were overwritten below the window, and no root part in it
    /// is one a replay may start at.
    NoWholeCheckpoint {
        /// The log: its start region's lines, then the window's, each
        /// with its own number.
        log: Log,
        /// The line numbers overwritten between them; none where only
        /// blobs were.
        overwritten: Option<Overwritten>,
    },
}

/// Line numbers a ring overwrote below its window, which a dump's log
/// counts lost, as after a `gap`, though no line of its own stands for
/// them: every number between the start region's and the window's lines
/// belongs to a line, so a `gap` line, which takes a number, would take a
/// kept line's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overwritten {
    /// The first: the one after the start region's last line.
    pub first: NonZeroU64,
    /// How many.
    pub count: NonZeroU64,
}

/// The time a dump of `sections` is cut at: the least of the clock reads
/// its writer made just before each copy of a live section, none where no
/// live section was copied. An ended process's section is whole, so it
/// bounds nothing.
///
/// A line is timed under its recorder's lock and published after, so a
/// copy may lack a line timed before its bound: the one being written. The
/// cut still keeps no `receive` without its `send`: a message is written to
/// its pipe only once its `send` is published, so where the copy lacks the
/// `send`, the message was read after the copy's bound, and its `receive`
/// is cut.
#[must_use]
pub fn bound(sections: &[SectionRecord]) -> Option<u64> {
    let live = sections.iter().filter(|section| !section.ended);
    live.filter_map(|section| match &section.copy {
        CopyRecord::Copied { clock_us, .. } => Some(*clock_us),
        CopyRecord::Failed { .. } => None,
    })
    .min()
}

/// Loads the dump in `folder`: each copied section's log, every one cut at
/// the dump's [`bound`], in the order copied. A section whose process had
/// not begun its ring, or began it after the bound, holds no line of the
/// window and is left out.
///
/// # Errors
///
/// A file cannot be read, the record is no dump's, or a ring's image does
/// not load ([`load_dump`]).
pub fn load_dump_folder(folder: &Path) -> Result<Vec<(LogId, Dumped)>, LoadError> {
    let read = |name: &str| {
        let path = folder.join(name);
        fs::read(&path).map_err(|error| LoadError::Io { path, error })
    };
    let record = DumpRecord::parse(&read(DUMP_FILE)?).map_err(|why| LoadError::Header { why })?;
    let at = bound(&record.sections);
    let mut logs = Vec::new();
    for section in &record.sections {
        if let CopyRecord::Failed { .. } = section.copy {
            continue;
        }
        let image = read(&ring_file(section.log))?;
        if unbegun(&image) {
            continue;
        }
        if let Some(dumped) = load_section(section.log, &image, (section.ended, at))? {
            logs.push((section.log, dumped));
        }
    }
    Ok(logs)
}

/// Loads one section of a dump cut at `at`, of a process that had `ended`
/// before its copy or still ran: none where no line of it comes before the
/// cut.
///
/// # Errors
///
/// As [`load_dump`].
fn load_section(
    id: LogId,
    image: &[u8],
    (ended, at): (bool, Option<u64>),
) -> Result<Option<Dumped>, LoadError> {
    let mut held = held(id, image)?;
    if let Some(at) = at {
        let log = &mut held.log;
        // A log's lines are in order of their times, which are read under
        // the lock that numbers them.
        let kept = log.lines.partition_point(|line| line.line.t < at);
        if !ended || kept < log.lines.len() {
            log.ending = Ending::Cut { at };
        }
        log.lines.truncate(kept);
        if log.lines.is_empty() {
            return Ok(None);
        }
    }
    Ok(Some(held.dumped()))
}

/// Loads `id`'s log from the image of its ring, `image`, as a dump holds
/// it: its words, little-endian.
///
/// # Errors
///
/// The image is not a whole number of words, a header word is not a
/// ring's, a frame is malformed or out of sequence, a blob frame names a
/// line other than the window's last before it, a line is not a
/// recording's line, a line's number is not the one the loader gives it,
/// or a line breaks one of the format's rules.
pub fn load_dump(id: LogId, image: &[u8]) -> Result<Dumped, LoadError> {
    Ok(held(id, image)?.dumped())
}

/// What a ring's image holds.
struct Held {
    log: Log,
    /// Whether the window reaches the ring's first frame.
    from_start: bool,
    overwritten: Option<Overwritten>,
}

impl Held {
    /// The log, by whether it replays.
    fn dumped(self) -> Dumped {
        let Self {
            log,
            from_start,
            overwritten,
        } = self;
        if from_start {
            return Dumped::FromStart(log);
        }
        match start_points(&log).last() {
            Some(&start) => Dumped::FromCheckpoint {
                log,
                overwritten,
                start,
            },
            None => Dumped::NoWholeCheckpoint { log, overwritten },
        }
    }
}

/// Reads `id`'s ring's `image`, as [`load_dump`] says.
fn held(id: LogId, image: &[u8]) -> Result<Held, LoadError> {
    let image_error = |why: String| LoadError::Image { log: id, why };
    let (words, []) = image.as_chunks::<8>() else {
        return Err(image_error(format!(
            "{} bytes are no whole number of words",
            image.len()
        )));
    };
    let words: Vec<u64> = words.iter().map(|word| u64::from_le_bytes(*word)).collect();
    let window = parse(&words).map_err(image_error)?;
    let mut store = BTreeMap::new();
    let (header, start) = start_lines(id, &window.start, &mut store)?;
    let last = start.last().map_or(0, |(n, _)| n.get());
    // The number of the last line written before the window's first
    // frame, which the frame says: a line's is the one before its own and
    // the lines its `gap` counts, a blob's the one it names.
    let mut before: Option<u64> = None;
    let mut ring: Vec<(NonZeroU64, Line)> = Vec::new();
    for frame in &window.ring {
        let newest = ring.last().map(|(n, _)| n.get());
        match &frame.kind {
            FrameKind::Blob { hash, after } => {
                if newest.is_some_and(|newest| newest != *after) {
                    return Err(image_error(format!(
                        "a blob frame after line {after} follows line {}",
                        newest.unwrap_or(0)
                    )));
                }
                before.get_or_insert(*after);
                store.insert(*hash, frame.bytes.clone());
            }
            FrameKind::Line(n) => {
                if newest.is_some_and(|newest| newest >= n.get()) || n.get() <= last {
                    return Err(image_error(format!("line {n} comes after a later line")));
                }
                let line = line(id, &frame.bytes, *n)?;
                let counted = if let Kind::Gap(gap) = &line.kind {
                    gap.lost.get()
                } else {
                    0
                };
                before.get_or_insert(n.get().saturating_sub(1).saturating_sub(counted));
                ring.push((*n, line));
            }
            FrameKind::Header => {
                return Err(image_error("a header in the ring".to_owned()));
            }
        }
    }
    let overwritten = if window.from_start {
        None
    } else {
        let count = before.unwrap_or(last).checked_sub(last).ok_or_else(|| {
            image_error(format!(
                "the window begins before the start region's line {last}"
            ))
        })?;
        NonZeroU64::new(count).and_then(|count| {
            Some(Overwritten {
                first: NonZeroU64::new(last.checked_add(1)?)?,
                count,
            })
        })
    };
    let mut expected: Vec<NonZeroU64> = Vec::new();
    let mut lines: Vec<Line> = Vec::new();
    for (n, line) in start.into_iter().chain(ring) {
        expected.push(n);
        lines.push(line);
    }
    let log = check(
        id,
        header,
        lines,
        None,
        &store,
        Cuts::Kept,
        Span::Window(overwritten),
    )?;
    for (numbered, expected) in log.lines.iter().zip(expected) {
        if expected != numbered.n {
            return Err(LoadError::Rule {
                log: id,
                n: numbered.n,
                why: format!("the ring numbered this line {expected}"),
            });
        }
    }
    Ok(Held {
        log,
        from_start: window.from_start,
        overwritten,
    })
}

/// The start region's header and numbered lines, its blobs put in
/// `store`: blobs, then the header, then lines numbered from 1.
fn start_lines(
    id: LogId,
    frames: &[Frame],
    store: &mut BTreeMap<crate::blob::Hash, Vec<u8>>,
) -> Result<(Header, Vec<(NonZeroU64, Line)>), LoadError> {
    let image_error = |why: &str| LoadError::Image {
        log: id,
        why: why.to_owned(),
    };
    let mut header = None;
    let mut lines: Vec<(NonZeroU64, Line)> = Vec::new();
    for frame in frames {
        match (&frame.kind, &header) {
            (FrameKind::Blob { hash, .. }, _) => {
                store.insert(*hash, frame.bytes.clone());
            }
            (FrameKind::Header, None) => header = Some(header_of(&frame.bytes)?),
            (FrameKind::Header, Some(_)) => {
                return Err(image_error("a second header in the start region"));
            }
            (FrameKind::Line(_), None) => {
                return Err(image_error("a line before the start region's header"));
            }
            (FrameKind::Line(n), Some(_)) => {
                let next = u64::try_from(lines.len())
                    .ok()
                    .and_then(|count| count.checked_add(1));
                if Some(n.get()) != next {
                    return Err(image_error(
                        "the start region's lines are not numbered from 1",
                    ));
                }
                lines.push((*n, line(id, &frame.bytes, *n)?));
            }
        }
    }
    let header = header.ok_or_else(|| image_error("the start region holds no header"))?;
    if lines.is_empty() {
        return Err(image_error("the start region holds no line"));
    }
    Ok((header, lines))
}

/// The line a frame's `text` holds, numbered `n`.
fn line(id: LogId, text: &[u8], n: NonZeroU64) -> Result<Line, LoadError> {
    serde_json::from_slice::<Line>(text).map_err(|error| LoadError::Line {
        source: format!("{id}'s ring"),
        place: usize::try_from(n.get()).unwrap_or(usize::MAX),
        why: error.to_string(),
    })
}
