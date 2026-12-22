//! A ring's copied image read: its four header words parsed strictly, its
//! start region, the window of whole frames its copy holds, and its panic
//! slots, each typed and bounded by the image's length.

use std::num::NonZeroU64;

use super::layout::{
    FRAME_HEAD, HEADER_WORDS, KIND_BLOB, KIND_HEADER, KIND_LINE, Layout, NOT_BEGUN, RESERVED,
    SLOT_COPIED, SLOT_HEAD, SLOT_NOT_IN_RING, SLOT_OVERWRITTEN, SLOT_TOO_LONG, START_END, WRITTEN,
    frame_words, unpacked, word,
};
use super::words::Copied;
use crate::blob::Hash;
use crate::recorder::hash_of;

/// A frame's kind, as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FrameKind {
    /// The header line.
    Header,
    /// A numbered line, with its number.
    Line(NonZeroU64),
    /// A blob.
    Blob {
        /// Its hash, which its bytes were found to hash to.
        hash: Hash,
        /// The number of the last line framed before it; zero before the
        /// first.
        after: u64,
    },
}

/// One frame, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Frame {
    /// The ring's sequence number, counted in the start region and in the
    /// ring each from 0.
    pub(crate) seq: u64,
    /// Its kind.
    pub(crate) kind: FrameKind,
    /// Its bytes: a line's text, newline included, or a blob's bytes.
    pub(crate) bytes: Vec<u8>,
}

/// What a ring's image holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Window {
    /// The start region's frames, in order.
    pub(crate) start: Vec<Frame>,
    /// The ring's whole frames in the copy's window, oldest first.
    pub(crate) ring: Vec<Frame>,
    /// Whether the window reaches the ring's first frame, so that no
    /// frame was overwritten before it.
    pub(crate) from_start: bool,
}

/// Whether `image`'s ring was not begun when it was copied, its process
/// just started: its start region was not in, so it holds no line to load.
#[must_use]
pub fn unbegun(image: &[u8]) -> bool {
    let (words, _) = image.as_chunks::<8>();
    words
        .get(START_END)
        .is_some_and(|word| u64::from_le_bytes(*word) == NOT_BEGUN)
}

/// The image's words, `image`, read as a ring.
///
/// # Errors
///
/// A header word is not what a ring's writer writes, or a frame in the
/// start region or the window is malformed or out of sequence.
pub(crate) fn parse(image: &[u64]) -> Result<Window, String> {
    let header = |index: usize| image.get(index).copied().ok_or("the image has no header");
    let layout = Layout::of(header(0)?, header(START_END)?, image.len())?;
    let written = header(WRITTEN)?;
    let reserved = header(RESERVED)?;
    if !written.is_multiple_of(8) || !reserved.is_multiple_of(8) || reserved < written {
        return Err(format!(
            "written {written} and reserved {reserved} are not a writer's"
        ));
    }
    let start = start_region(image, &layout)?;
    let (ring, from_start) = window(image, &layout, written, reserved)?;
    Ok(Window {
        start,
        ring,
        from_start,
    })
}

/// Frames read forward, one after another.
pub(crate) struct Run {
    /// The frames, whole and each numbered after the one before.
    pub(crate) frames: Vec<Frame>,
    /// The words they take.
    pub(crate) words: usize,
    /// Why what follows them is no next frame; none at the words' end.
    pub(crate) broken: Option<String>,
}

/// The frames `words` begin with, the first numbered `next` where that is
/// known.
pub(crate) fn run(words: &[u64], mut next: Option<u64>) -> Run {
    let mut frames = Vec::new();
    let mut at = 0_usize;
    let broken = loop {
        let Some(rest) = words.get(at..).filter(|rest| !rest.is_empty()) else {
            break None;
        };
        let read = |k: u64| {
            usize::try_from(k)
                .ok()
                .and_then(|index| rest.get(index).copied())
        };
        let (frame, count) = match frame(&read, word(rest.len()), None) {
            Ok(read) => read,
            Err(why) => break Some(why),
        };
        if let Some(next) = next
            && frame.seq != next
        {
            break Some(format!("frame {} comes where {next} is next", frame.seq));
        }
        next = frame.seq.checked_add(1);
        at = at.saturating_add(count);
        frames.push(frame);
    };
    Run {
        frames,
        words: at,
        broken,
    }
}

/// The start region's frames, which fill it exactly, numbered from 0.
fn start_region(image: &[u64], layout: &Layout) -> Result<Vec<Frame>, String> {
    let region = image
        .get(HEADER_WORDS..layout.slots)
        .ok_or("the image ends inside its start region")?;
    let run = run(region, Some(0));
    match run.broken {
        None => Ok(run.frames),
        Some(why) => Err(format!("the start region: {why}")),
    }
}

/// The ring's whole frames between `max(written, reserved)` less the
/// capacity and `written`, oldest first, and whether they reach its first.
fn window(
    image: &[u64],
    layout: &Layout,
    written: u64,
    reserved: u64,
) -> Result<(Vec<Frame>, bool), String> {
    let lower = layout.overwritten(written.max(reserved));
    let at_word = |at: u64| image.get(layout.index(at)).copied();
    let mut frames: Vec<Frame> = Vec::new();
    let mut end = written;
    while end > lower {
        let len = at_word((end / 8).saturating_sub(1)).ok_or("the image ends inside its ring")?;
        let count = usize::try_from(len)
            .ok()
            .and_then(frame_words)
            .filter(|&count| count <= layout.capacity)
            .ok_or_else(|| format!("a frame of {len} bytes ends at {end}"))?;
        let Some(first) = end.checked_sub(word(count).saturating_mul(8)) else {
            return Err(format!("a frame ending at {end} starts before the ring"));
        };
        if first < lower {
            break;
        }
        let read = |k: u64| at_word((first / 8).saturating_add(k));
        let (frame, _) = frame(&read, word(count), Some(len))?;
        if let Some(newer) = frames.last()
            && frame.seq.checked_add(1) != Some(newer.seq)
        {
            return Err(format!(
                "frame {} is followed by frame {}",
                frame.seq, newer.seq
            ));
        }
        if (frame.seq == 0) != (first == 0) {
            return Err(format!("frame {} starts at {first}", frame.seq));
        }
        frames.push(frame);
        end = first;
    }
    frames.reverse();
    let from_start = end == 0;
    Ok((frames, from_start))
}

/// The frame whose words `read` gives from its first, within `room` words,
/// and its words; `end`, its length as its last word holds it, where the
/// frame was found from its end.
fn frame(
    read: &impl Fn(u64) -> Option<u64>,
    room: u64,
    end: Option<u64>,
) -> Result<(Frame, usize), String> {
    let short = || "a frame runs past its region".to_owned();
    let head: Vec<u64> = (0..word(FRAME_HEAD))
        .map(read)
        .collect::<Option<_>>()
        .ok_or_else(short)?;
    let &[seq, kind, number, len] = head.as_slice() else {
        return Err(short());
    };
    if let Some(end) = end
        && end != len
    {
        return Err(format!("frame {seq} says {len} bytes, its end {end}"));
    }
    let size = usize::try_from(len).map_err(|error| format!("a length of {len}: {error}"))?;
    let count = frame_words(size)
        .filter(|&count| word(count) <= room)
        .ok_or_else(short)?;
    let body = word(FRAME_HEAD);
    let words = word(size.div_ceil(8));
    let tail = read(body.saturating_add(words)).ok_or_else(short)?;
    if tail != len {
        return Err(format!("frame {seq} says {len} bytes, then {tail}"));
    }
    let bytes = unpacked(
        (0..words).filter_map(|k| read(body.saturating_add(k))),
        size,
    )
    .ok_or_else(|| format!("frame {seq}'s padding is not zero"))?;
    let kind = match (kind, NonZeroU64::new(number)) {
        (KIND_HEADER, None) => FrameKind::Header,
        (KIND_LINE, Some(n)) => FrameKind::Line(n),
        (KIND_BLOB, _) => return blob(seq, number, bytes).map(|frame| (frame, count)),
        _ => return Err(format!("frame {seq} has kind {kind} and number {number}")),
    };
    Ok((Frame { seq, kind, bytes }, count))
}

/// A blob frame's hash and bytes, after line `after`, refused unless the
/// bytes hash to it.
fn blob(seq: u64, after: u64, mut bytes: Vec<u8>) -> Result<Frame, String> {
    if bytes.len() < 32 {
        return Err(format!("blob frame {seq} holds no hash"));
    }
    let rest = bytes.split_off(32);
    let digest: [u8; 32] = bytes
        .try_into()
        .map_err(|_short: Vec<u8>| format!("blob frame {seq}'s hash"))?;
    let hash = Hash::new(digest);
    if hash_of(&rest) != hash {
        return Err(format!("blob frame {seq}'s bytes do not hash to {hash}"));
    }
    Ok(Frame {
        seq,
        kind: FrameKind::Blob { hash, after },
        bytes: rest,
    })
}

/// A copy's panic slots, in order, up to the first slot holding a word no
/// writer writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slots {
    /// Each slot read.
    pub slots: Vec<Slot>,
    /// The first slot refused, and why: the slots after it are not read.
    pub rejected: Option<(usize, String)>,
}

/// One panic slot, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slot {
    /// No panic has filled it.
    Empty,
    /// It was being written, or was written again, during the copy.
    Torn,
    /// A panic's input.
    Held(Held),
}

/// A panic slot's content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    /// The `panic` line's number.
    pub panic: NonZeroU64,
    /// The input line's number.
    pub input: NonZeroU64,
    /// What became of the input line.
    pub content: Input,
}

/// What a panic slot holds of its input line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// Its text, newline included.
    Copied(Vec<u8>),
    /// Its frame had been overwritten before the panic.
    Overwritten,
    /// It was longer than a slot.
    TooLong,
    /// It is in no ring frame: it was lost. No input line is written
    /// before the ring begins.
    NotInRing,
}

/// The panic slots of `copied`, each typed and bounded by the image's
/// length, stopping at the first slot holding a word no writer writes.
///
/// # Errors
///
/// The image's header is not a begun ring's.
pub fn parse_slots(copied: &Copied) -> Result<Slots, String> {
    let image = &copied.image;
    let header = |index: usize| image.get(index).copied().ok_or("the image has no header");
    let layout = Layout::of(header(0)?, header(START_END)?, image.len())?;
    let mut slots = Vec::new();
    for (k, seq) in layout.slot_seqs().into_iter().enumerate() {
        let after = copied.slots_after.get(k).copied();
        match slot(image, &layout, seq, after) {
            Ok(slot) => slots.push(slot),
            Err(why) => {
                return Ok(Slots {
                    slots,
                    rejected: Some((k, why)),
                });
            }
        }
    }
    Ok(Slots {
        slots,
        rejected: None,
    })
}

/// The slot whose sequence word is at `seq`, which the copy loaded again
/// after its words as `after`.
fn slot(image: &[u64], layout: &Layout, seq: usize, after: Option<u64>) -> Result<Slot, String> {
    let read = |k: usize| {
        seq.checked_add(k)
            .and_then(|index| image.get(index).copied())
            .ok_or_else(|| "the slot runs past the image".to_owned())
    };
    let sequence = read(0)?;
    if sequence % 2 == 1 || after != Some(sequence) {
        return Ok(Slot::Torn);
    }
    let head = [read(1)?, read(2)?, read(3)?, read(4)?];
    if sequence == 0 {
        return if head == [0; 4] {
            Ok(Slot::Empty)
        } else {
            Err("an empty slot holds words".to_owned())
        };
    }
    let [panic, input, state, len] = head;
    let (Some(panic), Some(input)) = (NonZeroU64::new(panic), NonZeroU64::new(input)) else {
        return Err(format!("a slot of panic {panic} and input {input}"));
    };
    if input >= panic {
        return Err(format!(
            "panic {panic}'s input {input} does not come before it"
        ));
    }
    let content = match (state, len) {
        (SLOT_COPIED, len) if len <= word(layout.slot_room()) => {
            let size = usize::try_from(len).unwrap_or(0);
            let words = (0..size.div_ceil(8)).map(|k| read(SLOT_HEAD.saturating_add(k)));
            let words: Vec<u64> = words.collect::<Result<_, _>>()?;
            Input::Copied(
                unpacked(words.into_iter(), size)
                    .ok_or_else(|| "a slot's padding is not zero".to_owned())?,
            )
        }
        (SLOT_OVERWRITTEN, 0) => Input::Overwritten,
        (SLOT_TOO_LONG, 0) => Input::TooLong,
        (SLOT_NOT_IN_RING, 0) => Input::NotInRing,
        (state, len) => return Err(format!("a slot of state {state} and length {len}")),
    };
    Ok(Slot::Held(Held {
        panic,
        input,
        content,
    }))
}
