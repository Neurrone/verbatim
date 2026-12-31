//! The audio thread's records for a run's recording: each pass that wrote frames or found
//! an underrun, what the device was asked beside its queue, and what became of each
//! stream. The audio thread may neither wait, nor allocate, nor take a lock, and its outbound ring is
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

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError};
use std::time::{Duration, Instant};

use rtrb::{Consumer, Producer, RingBuffer};
use serde_json::{Value, json};
use verbatim_log::{self as log, Category};
use verbatim_recording::line::{Pass, Recorded};
use verbatim_recording::recorder::{Carrier, Observed, Recorder, SpeechLines as _, carrier};

use super::state::Change;
use crate::numbers::float_to_u32;
use crate::{ClockReading, Signal};

/// How many records the ring holds. While one utterance with no mark plays,
/// nothing wakes the delivery thread, so they are all the ring takes: the
/// passes of about two minutes, at some 70 a second on a device in shared mode, each of
/// which writes white noise too where the settings have it.
const RECORDS: usize = 16_384;

/// What the audio thread records.
#[derive(Debug)]
pub(crate) enum AudioRecord {
    /// A pass that wrote frames or found an underrun.
    Pass(PassRecord),
    /// What the device's clock answered, if it gave a time.
    Clock(Option<ClockReading>),
    /// The frames of white noise the device was given.
    Noise(NonZeroU32),
    /// What became of a stream, at a time.
    Device(Instant, Change),
    /// The stream kept awake was stopped, its awake time over, at a time.
    Asleep(Instant),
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
    /// The loudest of its samples ([`hash_and_loudest`]).
    pub(crate) loudest: f32,
    /// The device ran dry with an utterance under way.
    pub(crate) underrun: bool,
    /// Each source's lowest live part and pause, as the pass decided on
    /// them.
    pub(crate) sources: Sources,
    /// Whether the outbound ring had room at the pass's end.
    pub(crate) room: bool,
}

/// What the device was asked, beside its queue, since the pass's line before, as the
/// delivery thread gathers it for the next. The clock is
/// asked before a pass's line is made, by that pass or by one before it that wrote no
/// frames and so has no line; such a reading is kept until a later one takes its place,
/// and what it told as heard has a line of its own. The
/// noise is written after the line is made, so a pass's own is in the next one's. What
/// follows the last pass of a stream, or the last when someone asks for the passes so far
/// or as the mixer ends, has a `device` line of its own.
#[derive(Clone, Copy, Debug, Default)]
struct Since {
    /// What the device's clock answered last.
    clock: Clock,
    /// The frames of white noise it was given.
    noise: u64,
}

/// An answer of the device's clock.
#[derive(Clone, Copy, Debug, Default)]
enum Clock {
    /// It was not asked.
    #[default]
    Unasked,
    /// It gave no time.
    Unread,
    /// Where it was, and when.
    At(ClockReading),
}

impl Since {
    /// Its two parts as a line has them, a time placed by `clock`; none where the
    /// device was asked nothing.
    fn recorded(self, clock: fn(Instant) -> u64) -> Option<(Value, u64)> {
        let read = match self.clock {
            Clock::Unasked if self.noise == 0 => return None,
            Clock::Unasked => json!("unasked"),
            Clock::Unread => json!("unread"),
            Clock::At(ClockReading { frames, at }) => json!({"frames": frames, "at": clock(at)}),
        };
        Some((read, self.noise))
    }
}

/// How many sources a pass record holds, so that the audio thread makes
/// one with no allocation; a pass over more counts the rest.
const RECORDED_SOURCES: usize = 8;

/// The sources of a pass record: the first [`RECORDED_SOURCES`], each its
/// lowest live part and pause, and the count of the rest.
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

    /// Pushes the clock's answer.
    pub(crate) fn clock(&mut self, reading: Option<ClockReading>) {
        self.push(self.next, AudioRecord::Clock(reading));
    }

    /// Pushes that the device was given `frames` of white noise, if any.
    pub(crate) fn noise(&mut self, frames: u32) {
        if let Some(frames) = NonZeroU32::new(frames) {
            self.push(self.next, AudioRecord::Noise(frames));
        }
    }

    /// Pushes what became of a stream, at `at`.
    pub(crate) fn device(&mut self, at: Instant, change: Change) {
        self.push(self.next, AudioRecord::Device(at, change));
    }

    /// Pushes that the stream kept awake was stopped, at `at`.
    pub(crate) fn asleep(&mut self, at: Instant) {
        self.push(self.next, AudioRecord::Asleep(at));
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
    since: Since,
}

impl PassWriter {
    /// Writes every record in the ring, then, where someone asked for that before, what
    /// the device was asked after the last pass, and lets go of each who asked.
    pub(crate) fn drain(&mut self) {
        // Taken first: the ring then holds every pass before each was asked.
        let asked: Vec<_> = self.asked.try_iter().collect();
        while let Ok((n, dropped, record)) = self.ring.pop() {
            if let Some(dropped) = NonZeroU64::new(dropped) {
                self.lost(dropped);
            }
            self.write(n, record);
        }
        if !asked.is_empty() {
            self.after_the_last_pass();
        }
        drop(asked);
    }

    /// Writes what the device was asked since the last pass's line, which the next one's
    /// then lacks.
    fn after_the_last_pass(&mut self) {
        let since = std::mem::take(&mut self.since);
        if let Some((clock, noise)) = since.recorded(self.clock) {
            self.lines.observe(|| {
                let asked = json!({"clock": clock, "noise": noise});
                Recorded::of("after the last pass", &asked).map(Observed::Device)
            });
        }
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
            }
            Err(TryRecvError::Disconnected) => {}
            Err(TryRecvError::Empty) => return false,
        }
        self.after_the_last_pass();
        true
    }

    fn write(&mut self, n: u64, record: AudioRecord) {
        match record {
            AudioRecord::Clock(read) => {
                self.since.clock = read.map_or(Clock::Unread, Clock::At);
            }
            AudioRecord::Noise(frames) => {
                self.since.noise = self.since.noise.saturating_add(u64::from(frames.get()));
            }
            AudioRecord::Pass(pass) => {
                let at = (self.clock)(pass.at);
                let sources: Vec<_> = pass
                    .sources
                    .recorded()
                    .map(|&(lowest, paused)| json!({"lowest": lowest, "paused": paused}))
                    .collect();
                let since = std::mem::take(&mut self.since).recorded(self.clock);
                let (clock, noise) = since.unwrap_or_else(|| (json!("unasked"), 0));
                self.lines.observe(|| {
                    let inputs = verbatim_recording::line::Json::of(&json!({
                        "sources": sources,
                        "sources_unrecorded": pass.sources.unrecorded(),
                        "room": pass.room,
                        "clock": clock,
                        "noise": noise,
                    }))?;
                    Ok(Observed::Pass(Pass {
                        n,
                        at,
                        padding: pass.padding,
                        frames: pass.frames,
                        hash: pass.hash,
                        // Rounded up, so that only silence is 0.
                        loudest: float_to_u32((f64::from(pass.loudest) * 32_768.0).ceil()),
                        underrun: pass.underrun,
                        inputs,
                    }))
                });
            }
            AudioRecord::Device(at, change) => {
                self.after_the_last_pass();
                self.lines.observe(|| {
                    let (what, state) = change.recorded();
                    let at = (self.clock)(at);
                    Recorded::of(what, &json!({"at": at, "state": state})).map(Observed::Device)
                });
            }
            AudioRecord::Asleep(at) => self.lines.observe(|| {
                let at = (self.clock)(at);
                Recorded::of("asleep", &json!({ "at": at })).map(Observed::Device)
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
    /// call, and what the device was asked after the last of them, is in the process's
    /// log: whether they are. It waits for the delivery thread alone. A mixer that has ended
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
    if matches!(recorder, Recorder::Off { .. }) {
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
            since: Since::default(),
        },
        PassRecorder { asked: asks, wake },
    ))
}

/// FNV-1a over each sample's bits, and the loudest of `samples`, its sign left
/// out, 0 for none. The loudest is found as the hash reads each: the hash waits on
/// its own multiplications, so it costs the audio thread no measured time there,
/// where a walk of its own did.
pub(crate) fn hash_and_loudest(samples: &[f32]) -> (u64, f32) {
    let mut loudest = 0.0_f32;
    let hash = verbatim_recording::hash::fnv1a(samples.iter().flat_map(|sample| {
        loudest = loudest.max(sample.abs());
        sample.to_bits().to_le_bytes()
    }));
    (hash, loudest)
}

#[cfg(test)]
mod tests {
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
            loudest: 0.0,
            underrun: false,
            sources: Sources::default(),
            room: true,
        }
    }

    /// A pass's line says how loud it was: 0 for silence alone, however quiet the
    /// rest, and the most for full scale, on either side of zero.
    #[test]
    fn a_pass_says_how_loud_it_was() {
        let memory = Memory::start(core()).unwrap();
        let (mut passes, mut writer) = unwoken(memory.recorder);
        let heard: [(&[f32], u64); 6] = [
            (&[], 0),
            (&[0.0, -0.0], 0),
            (&[0.0, 1.0e-9], 1),
            (&[0.25, -0.5, 0.125], 16_384),
            (&[0.5, -1.0], 32_768),
            (&[1.0, 0.0], 32_768),
        ];
        for (samples, _) in heard {
            passes.pass(PassRecord {
                loudest: hash_and_loudest(samples).1,
                ..record()
            });
        }
        writer.drain();
        let said: Vec<_> = (memory.written().unwrap().iter())
            .map(|(_, line)| {
                let line: serde_json::Value = serde_json::from_str(line).unwrap();
                line["loudest"].as_u64().unwrap()
            })
            .collect();
        assert_eq!(said, heard.map(|(_, loud)| loud));
    }

    /// A pass's line holds what the device's clock answered last and all the noise it was
    /// given since the line before, by a pass that has no line too, and each once.
    #[test]
    fn a_pass_holds_what_the_device_was_asked_since_the_line_before() {
        let memory = Memory::start(core()).unwrap();
        let (mut passes, mut writer) = unwoken(memory.recorder);
        let reading = |frames| ClockReading {
            frames,
            at: Instant::now(),
        };
        passes.pass(record());
        passes.clock(Some(reading(3)));
        passes.noise(480);
        passes.clock(Some(reading(5)));
        passes.noise(20);
        passes.pass(record());
        passes.clock(None);
        passes.pass(record());
        writer.drain();
        let said: Vec<_> = (memory.written().unwrap().iter())
            .map(|(_, line)| {
                let line: serde_json::Value = serde_json::from_str(line).unwrap();
                let inputs = &line["inputs"];
                (inputs["clock"].clone(), inputs["noise"].clone())
            })
            .collect();
        let expected = [
            (json!("unasked"), json!(0)),
            (json!({"frames": 5, "at": 7}), json!(500)),
            (json!("unread"), json!(0)),
        ];
        assert_eq!(said, expected);
    }

    /// What the device was asked of a stream is written before what became of the
    /// stream, and never in the first pass's line of the next.
    #[test]
    fn a_streams_last_reading_is_written_before_its_end() {
        let memory = Memory::start(core()).unwrap();
        let (mut passes, mut writer) = unwoken(memory.recorder);
        let reading = ClockReading {
            frames: 5,
            at: Instant::now(),
        };
        passes.clock(Some(reading));
        passes.device(Instant::now(), Change::Closed("lost".to_owned()));
        passes.device(Instant::now(), Change::NotOpened("none".to_owned()));
        passes.pass(record());
        writer.drain();
        let written = memory.written().unwrap();
        let said: Vec<_> = (written.iter())
            .map(|(_, line)| {
                let line: serde_json::Value = serde_json::from_str(line).unwrap();
                let clock = line
                    .pointer("/inputs/clock")
                    .or(line.pointer("/item/clock"));
                (line["what"].clone(), clock.cloned())
            })
            .collect();
        let expected = [
            (
                json!("after the last pass"),
                Some(json!({"frames": 5, "at": 7})),
            ),
            (json!("closed"), None),
            (json!("open failed"), None),
            (Value::Null, Some(json!("unasked"))),
        ];
        assert_eq!(said, expected);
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
