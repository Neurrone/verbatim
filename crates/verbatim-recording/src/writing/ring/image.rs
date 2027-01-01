//! A ring's copied image read: its four header words parsed strictly, its
//! start region, the window of whole frames its copy holds, and its panic
//! slots, each typed and bounded by the image's length.

use std::io::{self, Read};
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
    /// The words it takes in the ring.
    pub(crate) words: usize,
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

/// Frames read forward from a ring's bytes, one after another, each given as it
/// is read.
pub(crate) struct Frames<R> {
    bytes: R,
    /// How many whole words of them are not read yet.
    left: u64,
    /// The number the next frame has, where that is known.
    number: Option<u64>,
    /// Why what follows the last frame is no next frame; none at the bytes'
    /// end, and before it is known.
    pub(crate) broken: Option<String>,
}

impl<R: Read> Frames<R> {
    /// The frames that the `len` bytes `bytes` gives begin with, the first
    /// numbered `number` where that is known.
    pub(crate) const fn new(bytes: R, len: u64, number: Option<u64>) -> Self {
        Self {
            bytes,
            left: len / 8,
            number,
            broken: None,
        }
    }

    /// Reads on until `held` is `words` long.
    fn fill(&mut self, held: &mut Vec<u8>, words: usize) -> io::Result<()> {
        let from = held.len();
        held.resize(from.max(words.saturating_mul(8)), 0);
        (self.bytes).read_exact(held.get_mut(from..).unwrap_or_default())
    }

    /// Reads the next frame, within `room` words, or why what is there is none.
    fn frame(&mut self, room: u64) -> io::Result<Result<Frame, String>> {
        let within = |words: &usize| word(*words) <= room;
        let mut held = Vec::new();
        self.fill(&mut held, Some(FRAME_HEAD).filter(within).unwrap_or(0))?;
        // One too long for what is left is refused before it is read.
        let len = held.as_chunks::<8>().0.last().copied();
        let len = len.and_then(|len| usize::try_from(u64::from_le_bytes(len)).ok());
        let whole = len.and_then(frame_words).filter(within);
        self.fill(&mut held, whole.unwrap_or(0))?;
        let (words, _) = held.as_chunks::<8>();
        let read = |k: u64| {
            let word = words.get(usize::try_from(k).ok()?)?;
            Some(u64::from_le_bytes(*word))
        };
        Ok(
            frame(&read, room, None).and_then(|frame| match self.number {
                Some(next) if frame.seq != next => {
                    Err(format!("frame {} comes where {next} is next", frame.seq))
                }
                _ => Ok(frame),
            }),
        )
    }
}

impl<R: Read> Iterator for Frames<R> {
    type Item = io::Result<Frame>;

    fn next(&mut self) -> Option<Self::Item> {
        // Nothing follows what is no frame.
        let room = std::mem::take(&mut self.left);
        if room == 0 {
            return None;
        }
        match self.frame(room) {
            Ok(Ok(frame)) => {
                self.number = frame.seq.checked_add(1);
                self.left = room.saturating_sub(word(frame.words));
                Some(Ok(frame))
            }
            Ok(Err(why)) => {
                self.broken = Some(why);
                None
            }
            Err(error) => Some(Err(error)),
        }
    }
}

/// The frames `bytes`, a region's, begin with, numbered from 0, and why what
/// follows them is no next frame.
pub(crate) fn run(bytes: &[u8]) -> (Vec<Frame>, Option<String>) {
    let mut frames = Frames::new(bytes, word(bytes.len()), Some(0));
    // Bytes in memory read without fail.
    let read = frames.by_ref().map_while(Result::ok).collect();
    (read, frames.broken)
}

/// The start region's frames, which fill it exactly, numbered from 0.
fn start_region(image: &[u64], layout: &Layout) -> Result<Vec<Frame>, String> {
    let region = image
        .get(HEADER_WORDS..layout.slots)
        .ok_or("the image ends inside its start region")?;
    let region: Vec<u8> = region.iter().flat_map(|word| word.to_le_bytes()).collect();
    match run(&region) {
        (frames, None) => Ok(frames),
        (_, Some(why)) => Err(format!("the start region: {why}")),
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
        let frame = frame(&read, word(count), Some(len))?;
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

/// The frame whose words `read` gives from its first, within `room` words;
/// `end`, its length as its last word holds it, where the
/// frame was found from its end.
fn frame(read: &impl Fn(u64) -> Option<u64>, room: u64, end: Option<u64>) -> Result<Frame, String> {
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
    let (kind, bytes) = match (kind, NonZeroU64::new(number)) {
        (KIND_HEADER, None) => (FrameKind::Header, bytes),
        (KIND_LINE, Some(n)) => (FrameKind::Line(n), bytes),
        (KIND_BLOB, _) => blob(seq, number, bytes)?,
        _ => return Err(format!("frame {seq} has kind {kind} and number {number}")),
    };
    Ok(Frame {
        seq,
        kind,
        bytes,
        words: count,
    })
}

/// A blob frame's kind and bytes, after line `after`, refused unless the
/// bytes hash to it.
fn blob(seq: u64, after: u64, mut bytes: Vec<u8>) -> Result<(FrameKind, Vec<u8>), String> {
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
    Ok((FrameKind::Blob { hash, after }, rest))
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
