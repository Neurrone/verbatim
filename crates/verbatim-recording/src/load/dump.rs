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

use super::check::{check, foreign};
use super::start::Starts;
use super::{Cuts, Lacks, LoadError, Log, Numbered, Piece, Read, header_of};
use crate::blob::Hash;
use crate::dump::{CopyRecord, DUMP_FILE, DumpRecord, SectionRecord, ring_file};
use crate::ids::LogId;
use crate::line::{Header, Kind, Line, Stopped};
use crate::ring::{Frame, FrameKind, parse, unbegun};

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

/// What came of one section of a dump.
#[derive(Debug)]
pub enum Section {
    /// Its log.
    Loaded(Box<Log>),
    /// Its ring's file does not read, or its image does not load.
    Rejected(LoadError),
    /// It was not copied, and why.
    NotCopied(String),
    /// Its process had not begun its ring.
    NotBegun,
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
pub fn load_dump(id: LogId, image: &[u8]) -> Result<Log, LoadError> {
    let image_error = |why: String| LoadError::Image { log: id, why };
    let (words, []) = image.as_chunks::<8>() else {
        return Err(image_error(format!(
            "{} bytes are no whole number of words",
            image.len()
        )));
    };
    let words: Vec<u64> = words.iter().map(|word| u64::from_le_bytes(*word)).collect();
    let window = parse(&words).map_err(image_error)?;
    let mut held = Held::default();
    let mut take = |piece| held.take(piece);
    let mut reading = Reading::begin(id, &window.start, window.from_start, &mut take)?;
    for frame in window.ring {
        // None ends a dump's log.
        let _ = reading.frame(frame, Gaps::Kept, &mut take)?;
    }
    let read = reading.end()?;
    held.log(id, read)
}

/// The pieces of a log, held to load it whole.
#[derive(Default)]
pub(super) struct Held {
    store: BTreeMap<Hash, Vec<u8>>,
    lines: Vec<Line>,
    /// The lines' numbers.
    framed: Vec<NonZeroU64>,
}

impl Held {
    /// Takes the next piece.
    pub(super) fn take(&mut self, piece: Piece) {
        match piece {
            Piece::Blob(hash, bytes) => drop(self.store.insert(hash, bytes)),
            Piece::Line(Numbered { n, line }) => {
                self.framed.push(n);
                self.lines.push(line);
            }
        }
    }

    /// `id`'s log, which `read` tells of, its lines held to the format's rules.
    pub(super) fn log(self, id: LogId, read: Read) -> Result<Log, LoadError> {
        let store = (&self.store, Cuts::Kept);
        let log = check(id, read.header, read.lacks, self.lines, store)?;
        for (numbered, framed) in log.lines.iter().zip(self.framed) {
            if framed != numbered.n {
                return Err(LoadError::Rule {
                    log: id,
                    n: numbered.n,
                    why: format!("the ring numbered this line {framed}"),
                });
            }
        }
        Ok(log)
    }
}

/// A log being read forward, a frame at a time: what it is besides its pieces so
/// far, and what judges its next frame.
pub(super) struct Reading {
    id: LogId,
    read: Read,
    /// The number of the start region's last line.
    first: NonZeroU64,
    /// Where a replay of it can start; none where it begins at its process's start.
    starts: Option<Starts>,
    /// The number of the last line written before the ring's first frame held,
    /// which that frame says: a line's is the one before its own and
    /// the lines its `gap` counts, a blob's the one it names.
    before: Option<u64>,
}

impl Reading {
    /// `id`'s log from its `start` region's frames, whose blobs and lines `take` is
    /// given, before its ring's, from the ring's first or not as `from_start` says.
    ///
    /// # Errors
    ///
    /// The start region is not what its writer writes.
    pub(super) fn begin(
        id: LogId,
        start: &[Frame],
        from_start: bool,
        take: &mut impl FnMut(Piece),
    ) -> Result<Self, LoadError> {
        let mut store = BTreeMap::new();
        let (header, lines) = start_lines(id, start, &mut store)?;
        let first = lines.last().map_or(NonZeroU64::MIN, |line| line.n);
        let mut reading = Self {
            id,
            read: Read {
                header,
                lacks: None,
                last: first,
                stopped: None,
                startless: false,
            },
            first,
            starts: (!from_start).then(Starts::default),
            before: None,
        };
        let blobs = store.into_iter();
        blobs.for_each(|(hash, bytes)| reading.give(Piece::Blob(hash, bytes), take));
        let lines = lines.into_iter();
        lines.for_each(|line| reading.give(Piece::Line(line), take));
        Ok(reading)
    }

    /// Gives `take` the next piece.
    fn give(&mut self, piece: Piece, take: &mut impl FnMut(Piece)) {
        if let Some(starts) = &mut self.starts {
            starts.piece(&piece);
        }
        if let Piece::Line(line) = &piece {
            self.read.last = line.n;
            self.read.stopped = if let Kind::Stopped(Stopped { why }) = &line.line.kind {
                Some(why.clone())
            } else {
                None
            };
        }
        take(piece);
    }

    fn error(&self, why: String) -> LoadError {
        LoadError::Image { log: self.id, why }
    }

    /// Reads the ring's next frame, and gives `take` its blob or line; or gives why
    /// the log ends before it, where `gaps` has it do so.
    ///
    /// # Errors
    ///
    /// As [`load_dump`], from its frames on, but for the format's rules.
    pub(super) fn frame(
        &mut self,
        frame: Frame,
        gaps: Gaps,
        take: &mut impl FnMut(Piece),
    ) -> Result<Option<String>, LoadError> {
        match frame.kind {
            FrameKind::Blob { hash, after } => {
                let newest = Some(self.read.last).filter(|newest| *newest > self.first);
                if let Some(newest) = newest.filter(|newest| newest.get() != after) {
                    return Err(self.error(format!(
                        "a blob frame after line {after} follows line {newest}"
                    )));
                }
                self.before.get_or_insert(after);
                self.give(Piece::Blob(hash, frame.bytes), take);
            }
            FrameKind::Line(n) => {
                if n <= self.read.last {
                    return Err(self.error(format!("line {n} comes after a later line")));
                }
                let line = line(self.id, &frame.bytes, n);
                let counted = match line.as_ref().map(|line| &line.kind) {
                    Ok(Kind::Gap(gap)) => gap.lost.get(),
                    _ => 0,
                };
                let before = n.get().saturating_sub(1).saturating_sub(counted);
                self.before.get_or_insert(before);
                match (&line, gaps) {
                    (Err(why), Gaps::EndTheLog) => return Ok(Some(why.to_string())),
                    (Ok(_), Gaps::EndTheLog) if counted > 0 => {
                        let why = format!("line {n} says that lines before it were lost");
                        return Ok(Some(why));
                    }
                    _ => {}
                }
                self.give(Piece::Line(own(self.id, n, line?)?), take);
            }
            FrameKind::Header => {
                return Err(self.error("a header in the ring".to_owned()));
            }
        }
        Ok(None)
    }

    /// What the log is besides its pieces, every frame read.
    ///
    /// # Errors
    ///
    /// Its ring's first frame held is from before the start region's end.
    pub(super) fn end(mut self) -> Result<Read, LoadError> {
        if let Some(starts) = &self.starts {
            let first = self.first;
            let count = self.before.unwrap_or(first.get()).checked_sub(first.get());
            let count = count.ok_or_else(|| {
                self.error(format!(
                    "the window begins before the start region's line {first}"
                ))
            })?;
            let first = first.saturating_add(1);
            self.read.lacks = Some(Lacks { first, count });
            self.read.startless = starts.points().next().is_none();
        }
        Ok(self.read)
    }
}

/// Line `n` of `id`'s log, refused where it is another process's.
fn own(id: LogId, n: NonZeroU64, line: Line) -> Result<Numbered, LoadError> {
    if line.p == id {
        return Ok(Numbered { n, line });
    }
    let why = foreign(id, line.p);
    Err(LoadError::Rule { log: id, n, why })
}

/// The start region's header and numbered lines, its blobs put in
/// `store`: blobs, then the header, then lines numbered from 1.
pub(super) fn start_lines(
    id: LogId,
    frames: &[Frame],
    store: &mut BTreeMap<Hash, Vec<u8>>,
) -> Result<(Header, Vec<Numbered>), LoadError> {
    let image_error = |why: &str| LoadError::Image {
        log: id,
        why: why.to_owned(),
    };
    let mut header = None;
    let mut lines: Vec<Numbered> = Vec::new();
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
                lines.push(own(id, *n, line(id, &frame.bytes, *n)?)?);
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
