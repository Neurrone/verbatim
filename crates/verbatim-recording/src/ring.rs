//! A process's ring: the [`Sink`] and [`Store`] of a traced run, over a
//! slice of `AtomicU64` that a section shared with the process's parent
//! maps, so that the parent can copy the process's newest lines after it
//! died.
//!
//! The section holds four header words (the magic and version,
//! `start_end`, `reserved` and `written`), then the start region, what
//! [`Recorder::start`](crate::recorder::Recorder::start) writes, never
//! overwritten; then [`SLOTS`] panic slots; then the ring, addressed by
//! absolute byte offset modulo its capacity, so a frame may wrap past its
//! end. A frame holds the ring's own sequence number, its kind (the
//! header, a numbered line or a blob), a number (a line's own, or for a
//! blob the last line framed before it), its length, its bytes padded to a
//! word, and its length again; a blob frame's bytes are its hash and its
//! bytes.
//!
//! The ring's [`Sink`] and [`Store`] share one plain lock, since a blob is
//! stored outside the recorder's lock. A frame is written under it on the
//! writing thread with no system call, no wake-up and no allocation, and
//! the writer never waits: it overwrites the oldest bytes. A line or blob
//! longer than the ring is lost. As a `panic` line is written, the ring
//! copies the thread's last input line's frame into the next panic slot,
//! so it survives the ring's later laps; the ninth overwrites the oldest.
//!
//! The ring's stores and the copy are the one module of hand-written
//! concurrency ([`words`]); the loader reads a copy ([`image`],
//! [`crate::load::load_dump`]). A [`RingReader`] reads the frames' bytes in
//! pieces while the writer runs ([`crate::copying`]).
//!
//! Limits: a blob is written each time it is stored, since the ring keeps
//! no set of what it holds; a blob longer than the ring stops recording,
//! since a store's failure does.

mod image;
mod layout;
mod words;

use std::num::NonZeroU64;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, PoisonError};

use crate::blob::Hash;
use crate::recorder::{
    Appended, InputLine, Losses, NumberedLine, Offered, Placed, Role, Sink, Store, Window,
};

pub(crate) use image::{Frame, FrameKind, Window as FrameWindow, parse, run};
pub use image::{Held, Input, Slot, Slots, parse_slots, unbegun};
use layout::{
    FRAME_HEAD, HEADER_WORDS, KIND_BLOB, KIND_HEADER, KIND_LINE, Layout, MAX_SLOT_WORDS,
    MIN_SLOT_WORDS, SLOT_COPIED, SLOT_NOT_IN_RING, SLOT_OVERWRITTEN, SLOT_TOO_LONG, frame_words,
    magic, packed, word,
};
pub use layout::{SLOT_BYTES, SLOTS};
#[cfg(test)]
pub(crate) use words::BETWEEN_STORES;
pub(crate) use words::Position;
pub use words::{Copied, Piece, RingReader, WordSource, copy};

/// A ring's writing state, under its lock.
struct Writer<W> {
    /// The section's words.
    words: words::Words<W>,
    /// A panic slot's words.
    slot_words: usize,
    /// The number of the last line framed, which a blob frame holds; zero
    /// before the first.
    last_line: u64,
    /// Where it is in its life.
    phase: Phase,
}

/// A ring's life: its start region, then its ring; or abandoned.
enum Phase {
    /// The start region is being written.
    Starting {
        /// Its next frame's first word.
        end: usize,
        /// Its next frame's sequence number.
        seq: u64,
    },
    /// The ring is being written.
    Begun(Lapping),
    /// The recorder could not start; nothing more is written.
    Abandoned,
}

/// A begun ring's writing state.
struct Lapping {
    /// Where its parts are.
    layout: Layout,
    /// The absolute byte offset of the next frame.
    head: u64,
    /// The next frame's sequence number.
    seq: u64,
    /// The panics copied into slots.
    panics: u64,
}

/// A frame's kind and number, as its head holds them.
#[derive(Clone, Copy)]
struct Head {
    kind: u64,
    number: u64,
}

/// What a frame's writing gave.
enum Framed {
    /// Written at this place, taking this many bytes of the ring.
    At(Placed, u64),
    /// Longer than the ring.
    TooLong,
    /// Not written: the start region is full, or the ring abandoned.
    Refused(String),
}

/// A ring's [`Sink`].
pub struct RingSink<W> {
    ring: Arc<Mutex<Writer<W>>>,
}

/// A ring's [`Store`], sharing its sink's lock.
pub struct RingStore<W> {
    ring: Arc<Mutex<Writer<W>>>,
}

/// A new ring over `words`, which hold zeros, its panic slots of
/// `slot_bytes` each: [`SLOT_BYTES`] in a process's section, fewer in a
/// test.
///
/// # Errors
///
/// The slots' size is not a whole number of words between 48 bytes and
/// [`SLOT_BYTES`], or the words are too few for the header, the slots and
/// a ring.
pub fn ring<W>(words: W, slot_bytes: usize) -> Result<(RingSink<W>, RingStore<W>), String>
where
    W: AsRef<[AtomicU64]> + Send,
{
    let slot_words = slot_bytes / 8;
    if !slot_bytes.is_multiple_of(8) || !(MIN_SLOT_WORDS..=MAX_SLOT_WORDS).contains(&slot_words) {
        return Err(format!("a panic slot of {slot_bytes} bytes"));
    }
    let words = words::Words::new(words);
    if Layout::after_start(slot_words, HEADER_WORDS, words.len()).is_none() {
        return Err(format!("{} words hold no ring", words.len()));
    }
    words.put(std::iter::once((0, magic(slot_words))));
    let writer = Arc::new(Mutex::new(Writer {
        words,
        slot_words,
        last_line: 0,
        phase: Phase::Starting {
            end: HEADER_WORDS,
            seq: 0,
        },
    }));
    Ok((
        RingSink {
            ring: Arc::clone(&writer),
        },
        RingStore { ring: writer },
    ))
}

impl<W: AsRef<[AtomicU64]>> Writer<W> {
    /// Writes one frame of `head` over `payload`, the words before the
    /// bytes, then `bytes`.
    fn frame(&mut self, head: Head, payload: &[u64], bytes: &[u8]) -> Framed {
        let len = payload.len().saturating_mul(8).saturating_add(bytes.len());
        let Some(count) = frame_words(len) else {
            return Framed::TooLong;
        };
        let values = |seq: u64| {
            [seq, head.kind, head.number, word(len)]
                .into_iter()
                .chain(payload.iter().copied())
                .chain(packed(bytes))
                .chain(std::iter::once(word(len)))
        };
        match &mut self.phase {
            Phase::Starting { end, seq } => {
                let fits = end.checked_add(count).and_then(|after| {
                    Layout::after_start(self.slot_words, after, self.words.len())
                });
                let Some(after) = fits.map(|layout| layout.slots) else {
                    return Framed::Refused(
                        "the log's start does not fit the ring's section".to_owned(),
                    );
                };
                self.words.put((*end..after).zip(values(*seq)));
                *end = after;
                *seq = seq.saturating_add(1);
                Framed::At(Placed::NotInRing, word(count).saturating_mul(8))
            }
            Phase::Begun(lapping) => {
                if count > lapping.layout.capacity {
                    return Framed::TooLong;
                }
                let at = lapping.head;
                let end = at.saturating_add(word(count).saturating_mul(8));
                let first = at / 8;
                let layout = lapping.layout;
                let indexes = (0..word(count)).map(|k| layout.index(first.saturating_add(k)));
                self.words.frame(end, indexes.zip(values(lapping.seq)));
                lapping.head = end;
                lapping.seq = lapping.seq.saturating_add(1);
                Framed::At(Placed::Ring(at), word(count).saturating_mul(8))
            }
            Phase::Abandoned => Framed::Refused("the ring was abandoned".to_owned()),
        }
    }

    /// Copies `input`'s frame into the next panic slot, as the `panic`
    /// line numbered `panic` is written; nothing before the ring begun.
    fn panic_slot(&mut self, panic: NonZeroU64, input: InputLine) {
        let Phase::Begun(lapping) = &mut self.phase else {
            return;
        };
        let layout = lapping.layout;
        let k = usize::try_from(lapping.panics.checked_rem(word(SLOTS)).unwrap_or(0)).unwrap_or(0);
        lapping.panics = lapping.panics.saturating_add(1);
        let Some(seq) = layout.slot(k) else {
            return;
        };
        let oldest = lapping.head.saturating_sub(layout.capacity_bytes());
        let (state, frame) = match input.at {
            Placed::NotInRing => (SLOT_NOT_IN_RING, None),
            Placed::Ring(at) if at < oldest => (SLOT_OVERWRITTEN, None),
            Placed::Ring(at) => {
                let first = at / 8;
                let len = self
                    .words
                    .own(layout.index(first.saturating_add(3)))
                    .unwrap_or(0);
                if len > word(layout.slot_room()) {
                    (SLOT_TOO_LONG, None)
                } else {
                    (SLOT_COPIED, Some((first, len)))
                }
            }
        };
        let (first, len) = frame.unwrap_or((0, 0));
        let bytes_from = first.saturating_add(word(FRAME_HEAD));
        let words = &self.words;
        let copied = (0..len.div_ceil(8)).map(|k| {
            words
                .own(layout.index(bytes_from.saturating_add(k)))
                .unwrap_or(0)
        });
        let head = [panic.get(), input.n.get(), state, len];
        let values = head.into_iter().chain(copied);
        // The single writer left the word even.
        let next = words.own(seq).unwrap_or(0).saturating_add(2);
        let indexes = (seq.saturating_add(1)..).take(layout.slot_words.saturating_sub(1));
        words.slot(seq, next, indexes.zip(values));
    }

    /// Writes `line` as a frame, filling a panic slot first for a `panic`
    /// line.
    fn line(&mut self, line: NumberedLine<'_>) -> Appended {
        if let Role::Panic(Some(input)) = line.role {
            self.panic_slot(line.n, input);
        }
        let framed = self.frame(
            Head {
                kind: KIND_LINE,
                number: line.n.get(),
            },
            &[],
            line.text,
        );
        if matches!(framed, Framed::At(..)) {
            self.last_line = line.n.get();
        }
        appended(framed)
    }
}

/// What a frame's writing gave, as a sink answers.
fn appended(framed: Framed) -> Appended {
    match framed {
        Framed::At(at, took) => Appended::Written { at, took },
        Framed::TooLong => Appended::Lost,
        Framed::Refused(why) => Appended::Failed(why),
    }
}

impl<W> RingSink<W> {
    /// The writer, a poisoned lock taken as it is.
    fn writer(&self) -> std::sync::MutexGuard<'_, Writer<W>> {
        self.ring.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<W: AsRef<[AtomicU64]> + Send> Sink for RingSink<W> {
    fn append(&mut self, line: Offered<'_>) -> Appended {
        let mut writer = self.writer();
        match line {
            Offered::Header(text) => appended(writer.frame(
                Head {
                    kind: KIND_HEADER,
                    number: 0,
                },
                &[],
                text,
            )),
            Offered::Line(line) => writer.line(line),
        }
    }

    fn append_last(&mut self, lines: &[NumberedLine<'_>]) -> Appended {
        let mut writer = self.writer();
        let mut last = Appended::Written {
            at: Placed::NotInRing,
            took: 0,
        };
        for line in lines {
            last = writer.line(*line);
            if !matches!(last, Appended::Written { .. }) {
                break;
            }
        }
        last
    }

    fn begun(&mut self) {
        let mut writer = self.writer();
        let Phase::Starting { end, .. } = writer.phase else {
            return;
        };
        let Some(layout) = Layout::after_start(writer.slot_words, end, writer.words.len()) else {
            return;
        };
        writer.phase = Phase::Begun(Lapping {
            layout,
            head: 0,
            seq: 0,
            panics: 0,
        });
        writer.words.publish_start(word(end).saturating_mul(8));
    }

    fn abandon(&mut self) {
        let mut writer = self.writer();
        writer.phase = Phase::Abandoned;
        writer.words.publish_start(layout::ABANDONED);
    }

    /// The ring's own bytes, once begun; before, or abandoned, none: no
    /// checkpoint is due.
    fn window(&self) -> Window {
        let writer = self.writer();
        let Phase::Begun(lapping) = &writer.phase else {
            return Window::Whole;
        };
        let bytes = u64::try_from(lapping.layout.capacity)
            .unwrap_or(u64::MAX)
            .saturating_mul(8);
        NonZeroU64::new(bytes).map_or(Window::Whole, Window::Bytes)
    }

    /// A ring is a window, lapped all the same, so a loss is a `gap`.
    fn losses(&self) -> Losses {
        Losses::Counted
    }
}

impl<W: AsRef<[AtomicU64]> + Send> Store for RingStore<W> {
    fn put(&self, hash: Hash, _: &str, bytes: &[u8]) -> Result<u64, String> {
        let digest = hash.digest();
        let mut payload = [0_u64; 4];
        for (word, from) in payload.iter_mut().zip(packed(&digest)) {
            *word = from;
        }
        let mut writer = self.ring.lock().unwrap_or_else(PoisonError::into_inner);
        let head = Head {
            kind: KIND_BLOB,
            number: writer.last_line,
        };
        match writer.frame(head, &payload, bytes) {
            Framed::At(_, took) => Ok(took),
            Framed::TooLong => Err(format!(
                "a blob of {} bytes is longer than the ring",
                bytes.len()
            )),
            Framed::Refused(why) => Err(why),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
