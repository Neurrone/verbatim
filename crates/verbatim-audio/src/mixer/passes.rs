//! The audio thread's records for a run's recording:
//! each pass that wrote frames
//! or found an underrun, and each opening of the device. The audio thread
//! may neither wait, nor allocate, nor take a lock, and its outbound ring is
//! not to be shared, so with recording on it pushes these into a ring of
//! their own, which the delivery thread drains each time it wakes for its
//! reports, and writes. The audio thread does not wake it for a record, so one
//! who needs every pass so far in the log, as a recording stops or Core ends,
//! asks for it ([`PassRecorder`]). A record that finds the ring full is dropped, never
//! a sound, and counted in the next record that fits, or, for those after
//! the last that fitted, sent as the audio thread's end drops its end of the
//! ring. The delivery thread gives each count to the recorder as lost: a
//! recording's log ends as `Failed`, naming the ring, and a trace counts it
//! in a `gap` line.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError};
use std::time::{Duration, Instant};

use rtrb::{Consumer, Producer, RingBuffer};
use serde_json::json;
use verbatim_log::{self as log, Category};
use verbatim_recording::line::{Pass, Recorded};
use verbatim_recording::recorder::{Carrier, Observed, Recorder, SpeechLines as _, carrier};

use crate::{DeviceFormat, Signal};

/// How many records the ring holds. While one utterance with no mark plays,
/// nothing wakes the delivery thread, so they are all the ring takes: the
/// passes of about two minutes, at some 70 a second on a device in shared mode.
const RECORDS: usize = 8192;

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

/// The audio thread's end: the ring, the passes' count, the records
/// dropped since one last fitted, and where its drop sends those. It holds
/// no recorder, so the audio thread writes no line.
pub(crate) struct Passes {
    ring: Producer<Entry>,
    next: u64,
    dropped: u64,
    ended: SyncSender<u64>,
}

impl Drop for Passes {
    /// Sends the records dropped after the last that fitted, into the
    /// channel's one place, made beforehand, so nothing is allocated.
    fn drop(&mut self) {
        if self.dropped > 0 {
            let _ = self.ended.try_send(self.dropped);
        }
    }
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

/// The delivery thread's end: the ring, the count the audio thread's end
/// sends, where its lines go and how a pass's time is placed on the run's
/// clock.
pub(crate) struct PassWriter {
    ring: Consumer<Entry>,
    ended: Receiver<u64>,
    /// Who waits for the passes so far, each let go of once they are written.
    asked: Receiver<SyncSender<()>>,
    lines: Carrier<carrier::Speech>,
    clock: fn(Instant) -> u64,
}

impl PassWriter {
    /// Writes every record in the ring, then lets go of each who asked for
    /// that before.
    pub(crate) fn drain(&mut self) {
        // Taken first: the ring then holds every pass before each was asked.
        let asked: Vec<_> = self.asked.try_iter().collect();
        while let Ok((n, dropped, record)) = self.ring.pop() {
            if let Some(dropped) = NonZeroU64::new(dropped) {
                self.lost(dropped);
            }
            self.write(n, record);
        }
        drop(asked);
    }

    /// Counts `dropped` records lost, which ends what a recording gives of the log.
    fn lost(&self, dropped: NonZeroU64) {
        log::warning!(
            Category::Recording,
            dropped,
            "audio passes were lost from this process's log, since their ring was full: a recording's log ends here"
        );
        self.lines.lost(dropped);
    }

    /// Writes every record in the ring and, once the audio thread's end of
    /// it has gone, the records it dropped after the last that fitted:
    /// whether it has gone, so that the delivery thread ends only after.
    pub(crate) fn end(&mut self) -> bool {
        self.drain();
        match self.ended.try_recv() {
            Ok(dropped) => {
                if let Some(dropped) = NonZeroU64::new(dropped) {
                    self.lost(dropped);
                }
                true
            }
            Err(TryRecvError::Disconnected) => true,
            Err(TryRecvError::Empty) => false,
        }
    }

    fn write(&self, n: u64, record: AudioRecord) {
        match record {
            AudioRecord::Pass(pass) => {
                let at = (self.clock)(pass.at);
                let sources: Vec<_> = pass
                    .sources
                    .recorded()
                    .map(|&(cancel, paused)| json!({"cancel": cancel, "paused": paused}))
                    .collect();
                self.lines.observe(|| {
                    let inputs = verbatim_recording::line::Json::of(&json!({
                        "sources": sources,
                        "sources_unrecorded": pass.sources.unrecorded(),
                        "room": pass.room,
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
            AudioRecord::Opened { format, how } => self.lines.observe(|| {
                Recorded::of(
                    "open",
                    &json!({
                        "opened": how.name(),
                        "rate": format.sample_rate,
                        "channels": format.channels,
                        "buffer": format.buffer_frames,
                    }),
                )
                .map(Observed::Device)
            }),
        }
    }
}

/// Has the delivery thread write the passes so far, from any thread but the
/// audio thread.
#[derive(Clone)]
pub struct PassRecorder {
    asked: Sender<SyncSender<()>>,
    /// The delivery thread's event.
    wake: Arc<dyn Signal>,
}

impl PassRecorder {
    /// Waits, for no longer than `within`, until every pass made before this
    /// call is in the process's log: whether they are. A mixer that has ended
    /// wrote its last as it did.
    #[must_use]
    pub fn written(&self, within: Duration) -> bool {
        // Never sent through: the writer's letting go of it is the answer.
        let (held, answer) = mpsc::sync_channel(1);
        // Refused, and let go of, only where the writer has gone.
        let _ = self.asked.send(held);
        self.wake.set();
        answer.recv_timeout(within) == Err(RecvTimeoutError::Disconnected)
    }
}

/// The two ends of the records' ring, for `recorder`, and what asks for its
/// passes by `wake`, the delivery thread's event; or none when it does not
/// record.
pub(crate) fn ends(
    recorder: &'static Recorder,
    clock: fn(Instant) -> u64,
    wake: Arc<dyn Signal>,
) -> Option<(Passes, PassWriter, PassRecorder)> {
    if matches!(recorder, Recorder::Off) {
        return None;
    }
    let (ring, taken) = RingBuffer::new(RECORDS);
    let (ended, ends) = mpsc::sync_channel(1);
    let (asks, asked) = mpsc::channel();
    Some((
        Passes {
            ring,
            next: 1,
            dropped: 0,
            ended,
        },
        PassWriter {
            ring: taken,
            ended: ends,
            asked,
            lines: Carrier::of(recorder),
            clock,
        },
        PassRecorder { asked: asks, wake },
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

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use verbatim_log::LineKind;
    use verbatim_recording::ids::LogId;
    use verbatim_recording::memory::Memory;
    use verbatim_test_log::{kinds, logged};

    use super::*;

    fn core() -> LogId {
        LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        }
    }

    /// An event that nothing waits on.
    struct Unwaited;

    impl Signal for Unwaited {
        fn set(&self) {}

        fn wait(&self) -> Result<(), crate::AudioError> {
            Ok(())
        }
    }

    /// The ring's two ends, with no delivery thread.
    fn unwoken(recorder: &'static Recorder) -> (Passes, PassWriter) {
        let (passes, writer, _) = ends(recorder, |_| 7, Arc::new(Unwaited)).unwrap();
        (passes, writer)
    }

    fn record() -> PassRecord {
        PassRecord {
            at: Instant::now(),
            padding: 0,
            frames: 1,
            hash: 0,
            underrun: false,
            sources: Sources::default(),
            room: true,
        }
    }

    /// A pass that finds the ring full leaves a `gap`, the log goes on, and a
    /// warning says so.
    #[test]
    fn a_full_ring_leaves_a_gap() {
        let memory = Memory::start(core()).unwrap();
        let (mut passes, mut writer) = unwoken(memory.recorder);
        for _ in 0..=RECORDS {
            passes.pass(record());
        }
        writer.drain();
        passes.pass(record());
        let ((), lines) = logged(|| writer.drain());
        assert_eq!(kinds(&lines), [LineKind::Warning]);
        let written = memory.written().unwrap();
        let names: Vec<&str> = written.iter().map(|(kind, _)| *kind).collect();
        assert_eq!(names.len(), RECORDS + 2);
        assert_eq!(names[RECORDS..], ["gap", "pass"]);
        assert_eq!(written[RECORDS].1, r#"{"lost":1}"#);
    }

    /// Passes dropped after the last that fitted reach the recorder once
    /// the audio thread's end has gone, and the delivery thread's end waits
    /// for it.
    #[test]
    fn passes_dropped_at_the_end_are_lost_once_the_audio_thread_has_gone() {
        let memory = Memory::start(core()).unwrap();
        let (mut passes, mut writer) = unwoken(memory.recorder);
        for _ in 0..=RECORDS {
            passes.pass(record());
        }
        assert!(!writer.end(), "ended with the audio thread's end there");
        drop(passes);
        assert!(writer.end());
        // The next line of any thread's follows the loss.
        let (mut passes, mut writer) = unwoken(memory.recorder);
        passes.pass(record());
        writer.drain();
        let written = memory.written().unwrap();
        assert_eq!(written.len(), RECORDS + 2);
        assert_eq!(written[RECORDS], ("gap", r#"{"lost":1}"#.to_owned()));
    }
}
