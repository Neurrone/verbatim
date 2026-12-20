//! A process's ring, copied into a dump, read as a log: its start region,
//! then the window of whole frames its copy holds, after a leading `gap`
//! where frames were overwritten below the window.

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use super::check::check;
use super::{Cuts, LoadError, Log, header_of};
use crate::ids::LogId;
use crate::line::{Gap, Header, Kind, Line, Origin};
use crate::ring::{Frame, FrameKind, parse};

/// A dump's log, by whether it replays.
#[derive(Clone, Debug, PartialEq)]
pub enum Dumped {
    /// The window reaches the ring's first frame, so the log holds every
    /// line since the process's start and replays from it.
    FromStart(Log),
    /// Frames were overwritten below the window: the log begins with a
    /// `gap` after its start, and holds no whole checkpoint to replay
    /// from.
    NoWholeCheckpoint(Log),
}

/// Loads `id`'s log from the image of its ring, `image`, as a dump holds
/// it: its words, little-endian.
///
/// # Errors
///
/// The image is not a whole number of words, a header word is not a
/// ring's, a frame is malformed or out of sequence, a line is not a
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
    let mut store = BTreeMap::new();
    let (header, start) = start_lines(id, &window.start, &mut store)?;
    let last = start.last().map_or(0, |(n, _)| n.get());
    let mut ring: Vec<(NonZeroU64, Line)> = Vec::new();
    for frame in &window.ring {
        match &frame.kind {
            FrameKind::Blob(hash) => {
                store.insert(*hash, frame.bytes.clone());
            }
            FrameKind::Line(n) => {
                if ring.last().is_some_and(|(before, _)| before >= n) || n.get() <= last {
                    return Err(image_error(format!("line {n} comes after a later line")));
                }
                ring.push((*n, line(id, &frame.bytes, *n)?));
            }
            FrameKind::Header => {
                return Err(image_error("a header in the ring".to_owned()));
            }
        }
    }
    // Below an unbroken window, the loader's numbering, checked against
    // the frames' below, is the whole check.
    let gap = if window.from_start {
        None
    } else {
        let thread = start.first().map(|(_, line)| line.th);
        thread.and_then(|thread| leading_gap(&mut ring, last, thread))
    };
    let mut expected: Vec<Option<NonZeroU64>> = Vec::new();
    let mut lines: Vec<Line> = Vec::new();
    for (n, line) in start {
        expected.push(Some(n));
        lines.push(line);
    }
    if let Some(gap) = gap {
        expected.push(None);
        lines.push(gap);
    }
    for (n, line) in ring {
        expected.push(Some(n));
        lines.push(line);
    }
    let log = check(id, header, lines, None, &store, Cuts::Unfinalized)?;
    for (numbered, expected) in log.lines.iter().zip(expected) {
        if let Some(n) = expected
            && n != numbered.n
        {
            return Err(LoadError::Rule {
                log: id,
                n: numbered.n,
                why: format!("the ring numbered this line {n}"),
            });
        }
    }
    Ok(if window.from_start {
        Dumped::FromStart(log)
    } else {
        Dumped::NoWholeCheckpoint(log)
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
            (FrameKind::Blob(hash), _) => {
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

/// The `gap` line that counts the lines overwritten between the start
/// region's `last` line and the window's first, numbered as the loader
/// numbers it: it takes the number before the window's first line and
/// counts those before it. Where only one line is missing, or the window
/// begins with the recorder's own `gap`, that first line goes into the gap
/// too, since a gap counts at least one line besides its own. Written by
/// `thread`, the start's.
fn leading_gap(ring: &mut Vec<(NonZeroU64, Line)>, last: u64, thread: Origin) -> Option<Line> {
    let (first, line) = ring.first()?;
    let missing = first.get().checked_sub(last)?.checked_sub(1)?;
    let (t, p) = (line.t, line.p);
    let counted = match (missing, &line.kind) {
        (0, _) => return None,
        (missing, Kind::Gap(_)) | (missing @ 1, _) => {
            let counted = NonZeroU64::new(missing)?;
            ring.remove(0);
            counted
        }
        (missing, _) => NonZeroU64::new(missing.saturating_sub(1))?,
    };
    Some(Line {
        p,
        th: thread,
        t,
        kind: Kind::Gap(Gap { lost: counted }),
    })
}
