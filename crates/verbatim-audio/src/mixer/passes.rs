//! The audio thread's records for a run's recording
//! (`books/dev/src/explanation/design/recording.md`, "What is recorded, and where"): each pass that wrote frames
//! or found an underrun, and each opening of the device. The audio thread
//! may neither block nor take a lock, and its outbound ring is not to be
//! shared, so with recording on it pushes these into a ring of their own,
//! which the delivery thread drains each time it wakes for its reports,
//! and writes. A record that finds the ring full is dropped, never a
//! sound, and counted in the next record that fits.

use std::time::Instant;

use rtrb::{Consumer, Producer, RingBuffer};
use serde_json::json;
use verbatim_recording::line::{Pass, Recorded};
use verbatim_recording::recorder::{Observed, Recorder};

use crate::DeviceFormat;

/// How many records the ring holds: a second and more of passes at the
/// shortest period the mixer waits.
const RECORDS: usize = 1024;

/// What the audio thread records.
#[derive(Debug)]
pub(crate) enum AudioRecord {
    /// A pass that wrote frames or found an underrun.
    Pass(PassRecord),
    /// The device was opened, or silence in its place.
    Opened {
        /// The format it renders.
        format: DeviceFormat,
        /// What was opened.
        how: OpenedAs,
    },
}

/// What an opening of the device gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenedAs {
    /// The device, in a format the mixer plays.
    Device,
    /// Real-time silence: the device's format was larger than the mixer
    /// reserves for.
    TooLarge,
    /// Real-time silence: the device could not be opened.
    Failed,
}

impl OpenedAs {
    /// Its name in the `device` line.
    const fn name(self) -> &'static str {
        match self {
            Self::Device => "device",
            Self::TooLarge => "silence, the format too large",
            Self::Failed => "silence, the device failed",
        }
    }
}

/// One pass, as the audio thread read and decided it.
#[derive(Debug)]
pub(crate) struct PassRecord {
    /// When the pass began.
    pub(crate) at: Instant,
    /// The frames the device had queued, as the pass read them.
    pub(crate) padding: u64,
    /// The frames it wrote.
    pub(crate) frames: u64,
    /// A hash of the frames, FNV-1a over each sample's bits.
    pub(crate) hash: u64,
    /// The device ran dry with an utterance under way.
    pub(crate) underrun: bool,
    /// Each source's cancel generation and pause, as the pass decided on
    /// them.
    pub(crate) sources: Sources,
    /// Whether the outbound ring had room at the pass's end.
    pub(crate) room: bool,
}

/// How many sources a pass record holds, so that the audio thread makes
/// one with no allocation; a pass over more counts the rest.
const RECORDED_SOURCES: usize = 8;

/// The sources of a pass record: the first [`RECORDED_SOURCES`], each its
/// cancel generation and pause, and the count of the rest.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Sources {
    first: [(u64, bool); RECORDED_SOURCES],
    count: usize,
}

impl Sources {
    /// Adds a source.
    pub(crate) fn push(&mut self, source: (u64, bool)) {
        if let Some(slot) = self.first.get_mut(self.count) {
            *slot = source;
        }
        self.count = self.count.saturating_add(1);
    }

    /// The sources held.
    fn recorded(&self) -> impl Iterator<Item = &(u64, bool)> {
        self.first.iter().take(self.count)
    }

    /// How many sources were past the record's room.
    fn unrecorded(&self) -> usize {
        self.count.saturating_sub(RECORDED_SOURCES)
    }
}

/// A record in the ring: the pass count when it was made, the records
/// dropped for want of room since one last fitted, and the record.
type Entry = (u64, u64, AudioRecord);

/// The audio thread's end: the ring, the passes' count and the records
/// dropped since one last fitted.
pub(crate) struct Passes {
    ring: Producer<Entry>,
    next: u64,
    dropped: u64,
}

impl Passes {
    /// Pushes a pass, numbered in turn, unless the ring is full.
    pub(crate) fn pass(&mut self, pass: PassRecord) {
        let n = self.next;
        self.next = self.next.saturating_add(1);
        self.push(n, AudioRecord::Pass(pass));
    }

    /// Pushes the device's opening.
    pub(crate) fn opened(&mut self, format: DeviceFormat, how: OpenedAs) {
        self.push(self.next, AudioRecord::Opened { format, how });
    }

    fn push(&mut self, n: u64, record: AudioRecord) {
        match self.ring.push((n, self.dropped, record)) {
            Ok(()) => self.dropped = 0,
            Err(rtrb::PushError::Full(_)) => self.dropped = self.dropped.saturating_add(1),
        }
    }
}

/// The delivery thread's end: the ring, where its lines go and how a
/// pass's time is placed on the run's clock.
pub(crate) struct PassWriter {
    ring: Consumer<Entry>,
    recorder: &'static Recorder,
    clock: fn(Instant) -> u64,
}

impl PassWriter {
    /// Writes every record in the ring.
    pub(crate) fn drain(&mut self) {
        while let Ok((n, dropped, record)) = self.ring.pop() {
            self.write(n, dropped, record);
        }
    }

    fn write(&self, n: u64, dropped: u64, record: AudioRecord) {
        match record {
            AudioRecord::Pass(pass) => {
                let at = (self.clock)(pass.at);
                let sources: Vec<_> = pass
                    .sources
                    .recorded()
                    .map(|&(cancel, paused)| json!({"cancel": cancel, "paused": paused}))
                    .collect();
                self.recorder.observe_json(|| {
                    let inputs = verbatim_recording::line::Json::of(&json!({
                        "sources": sources,
                        "sources_unrecorded": pass.sources.unrecorded(),
                        "room": pass.room,
                        "dropped_before": dropped,
                    }))?;
                    Ok(Observed::Pass(Pass {
                        n,
                        at,
                        padding: pass.padding,
                        frames: pass.frames,
                        hash: pass.hash,
                        underrun: pass.underrun,
                        inputs,
                    }))
                });
            }
            AudioRecord::Opened { format, how } => self.recorder.observe_json(|| {
                Recorded::of(
                    "open",
                    &json!({
                        "opened": how.name(),
                        "rate": format.sample_rate,
                        "channels": format.channels,
                        "buffer": format.buffer_frames,
                        "dropped_before": dropped,
                    }),
                )
                .map(Observed::Device)
            }),
        }
    }
}

/// The two ends of the records' ring, for `recorder`, or none when it does
/// not record.
pub(crate) fn ends(
    recorder: &'static Recorder,
    clock: fn(Instant) -> u64,
) -> Option<(Passes, PassWriter)> {
    if matches!(recorder, Recorder::Off) {
        return None;
    }
    let (ring, taken) = RingBuffer::new(RECORDS);
    Some((
        Passes {
            ring,
            next: 1,
            dropped: 0,
        },
        PassWriter {
            ring: taken,
            recorder,
            clock,
        },
    ))
}

/// FNV-1a over each sample's bits.
pub(crate) fn hash(samples: &[f32]) -> u64 {
    verbatim_recording::hash::fnv1a(
        samples
            .iter()
            .flat_map(|sample| sample.to_bits().to_le_bytes()),
    )
}
