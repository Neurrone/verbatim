//! A process's ring, copied into a dump, read as a log: its start region,
//! then the window of whole frames its copy holds, every line frame kept
//! with its number, after the numbers overwritten below the window, which
//! the log counts but holds no line for.
//!
//! A dump's sections are copied one after another while their processes run,
//! so each log ends at its own copy's end, and one may hold a message read
//! that its sender's holds no line of ([`load_dump_folder`]).

use std::collections::BTreeMap;
use std::fs;
use std::num::NonZeroU64;
use std::path::Path;

use super::check::check;
use super::start::start_points;
use super::{Cuts, LoadError, Log, header_of};
use crate::dump::{CopyRecord, DUMP_FILE, DumpRecord, SectionRecord, ring_file};
use crate::ids::LogId;
use crate::line::{Header, Kind, Line};
use crate::ring::{Frame, FrameKind, FrameWindow, parse, unbegun};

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

impl Dumped {
    /// The log.
    #[must_use]
    pub const fn log(&self) -> &Log {
        match self {
            Self::FromStart(log)
            | Self::FromCheckpoint { log, .. }
            | Self::NoWholeCheckpoint { log, .. } => log,
        }
    }
}

/// What a `gap` line in the ring, or a frame whose text is no line, does to
/// its log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gaps {
    /// A `gap` line is kept, and the lines it counts are lost; a text that is
    /// no line refuses the log: a dump's.
    Kept,
    /// The log ends before either: a recording's, which holds every line,
    /// and whose file may hold zeros inside a line.
    EndTheLog,
}

/// Where a log ends before its window's last frame.
pub(super) struct Before {
    /// How many of the window's frames come before that.
    pub(super) held: usize,
    /// What the next one is.
    pub(super) why: String,
}

/// What came of one section of a dump.
#[derive(Debug)]
pub enum Section {
    /// Its log.
    Loaded(Box<Dumped>),
    /// Its ring's file does not read, or its image does not load.
    Rejected(LoadError),
    /// It was not copied, and why.
    NotCopied(String),
    /// Its process had not begun its ring.
    NotBegun,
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

/// Loads the dump in `folder`: what came of each section, in the order
/// copied. A section that does not load loses no other.
///
/// # Errors
///
/// The dump's record cannot be read, or is no dump's.
pub fn load_dump_folder(folder: &Path) -> Result<Vec<(LogId, Section)>, LoadError> {
    let read = |name: &str| {
        let path = folder.join(name);
        fs::read(&path).map_err(|error| LoadError::Io { path, error })
    };
    let record = DumpRecord::parse(&read(DUMP_FILE)?).map_err(|why| LoadError::Header { why })?;
    let sections = record.sections.into_iter().map(|section| {
        let SectionRecord { log, copy, .. } = section;
        let outcome = match copy {
            CopyRecord::Failed { why } => Section::NotCopied(why),
            CopyRecord::Copied { .. } => read(&ring_file(log))
                .and_then(|image| load_section(log, &image))
                .unwrap_or_else(Section::Rejected),
        };
        (log, outcome)
    });
    Ok(sections.collect())
}

/// Loads one section of a dump.
///
/// # Errors
///
/// As [`load_dump`].
fn load_section(id: LogId, image: &[u8]) -> Result<Section, LoadError> {
    if unbegun(image) {
        return Ok(Section::NotBegun);
    }
    Ok(Section::Loaded(Box::new(load_dump(id, image)?)))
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
    let image_error = |why: String| LoadError::Image { log: id, why };
    let (words, []) = image.as_chunks::<8>() else {
        return Err(image_error(format!(
            "{} bytes are no whole number of words",
            image.len()
        )));
    };
    let words: Vec<u64> = words.iter().map(|word| u64::from_le_bytes(*word)).collect();
    let window = parse(&words).map_err(image_error)?;
    load_window(id, &window, Gaps::Kept).map(|(dumped, _)| dumped)
}

/// Loads `id`'s log from the frames of `window`, and says where it ends early,
/// where `gaps` has something end it.
///
/// # Errors
///
/// As [`load_dump`], from its frames on.
pub(super) fn load_window(
    id: LogId,
    window: &FrameWindow,
    gaps: Gaps,
) -> Result<(Dumped, Option<Before>), LoadError> {
    let image_error = |why: String| LoadError::Image { log: id, why };
    let mut ended = None;
    let mut store = BTreeMap::new();
    let (header, start) = start_lines(id, &window.start, &mut store)?;
    let last = start.last().map_or(0, |(n, _)| n.get());
    // The number of the last line written before the window's first
    // frame, which the frame says: a line's is the one before its own and
    // the lines its `gap` counts, a blob's the one it names.
    let mut before: Option<u64> = None;
    let mut ring: Vec<(NonZeroU64, Line)> = Vec::new();
    for (held, frame) in window.ring.iter().enumerate() {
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
                let line = line(id, &frame.bytes, *n);
                let counted = match line.as_ref().map(|line| &line.kind) {
                    Ok(Kind::Gap(gap)) => gap.lost.get(),
                    _ => 0,
                };
                before.get_or_insert(n.get().saturating_sub(1).saturating_sub(counted));
                let why = match (&line, gaps) {
                    (Err(why), Gaps::EndTheLog) => Some(why.to_string()),
                    (Ok(_), Gaps::EndTheLog) if counted > 0 => {
                        Some(format!("line {n} says that lines before it were lost"))
                    }
                    _ => None,
                };
                if let Some(why) = why {
                    ended = Some(Before { held, why });
                    break;
                }
                ring.push((*n, line?));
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
    let log = check(id, header, lines, &store, Cuts::Kept, overwritten)?;
    for (numbered, expected) in log.lines.iter().zip(expected) {
        if expected != numbered.n {
            return Err(LoadError::Rule {
                log: id,
                n: numbered.n,
                why: format!("the ring numbered this line {expected}"),
            });
        }
    }
    if window.from_start {
        return Ok((Dumped::FromStart(log), ended));
    }
    let dumped = match start_points(&log).last() {
        Some(&start) => Dumped::FromCheckpoint {
            log,
            overwritten,
            start,
        },
        None => Dumped::NoWholeCheckpoint { log, overwritten },
    };
    Ok((dumped, ended))
}

/// The start region's header and numbered lines, its blobs put in
/// `store`: blobs, then the header, then lines numbered from 1.
pub(super) fn start_lines(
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
