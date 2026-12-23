//! One pass of the audio thread: it reads the controls of the reducer's parts,
//! drains every lane, reads each other source's cancel generation and pause, then
//! fires events, then mixes and writes
//! the device. It takes no lock, waits on nothing, allocates nothing and
//! frees nothing; `cargo xtask ci` holds this module to the audio rule
//! (`xtask/src/ownership.rs`). Its thread waits only in the device's own
//! wait, between passes, and opens a stream and recovers from its errors on the
//! recovery path (`recover.rs`), outside this module.
//!
//! With no stream open a pass takes every record and acts on every cancel and
//! pause, but mixes nothing and tells nothing as reached. Whether one is to be
//! opened is decided after that, from what then wants to play
//! ([`AudioLoop::should_open`]).
//!
//! The order of a pass is what makes a cancel exact: a record pushed after
//! the synth thread saw a cancel is drained in the same pass as the raised
//! generation it follows, since the queue thread raises the generation
//! before it cancels the job's token, so an utterance that the cancel cut
//! never ends completed.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use rtrb::{Consumer, Producer};

use super::part_lane::Controls;
use super::records::{Key, Outbound, Record};
use super::state::Stream;
use super::store::SourceState;
use super::{Shared, SourceShared, source_capacity};
use crate::{AudioDevice, AudioError, AudioTap, Signal};

/// How much audio must be ready before a stopped device is started, unless
/// the utterance whose audio plays next is already complete: 10 ms. A
/// complete one starts it at once, whatever follows it is still being
/// written, so a short utterance is never held back by the next one's
/// writer. Without it, an utterance whose
/// first write is only a few frames (what is left once leading silence is
/// trimmed) starts the device, which plays them and runs dry before the
/// next frames arrive: an audible click.
const START_MS: u32 = 10;

/// The audio thread's longest wait between checks while playing.
const PLAYING_WAIT: Duration = Duration::from_millis(100);

/// The audio thread's wait while idle: until a producer, a cancel, a pause
/// or the default device's change wakes it, so idle the thread does not wake to
/// look.
const IDLE_WAIT: Duration = Duration::MAX;

/// What the audio thread does after a pass.
pub(crate) enum Pass {
    /// Waits on the device, for at most this long.
    Wait(Duration),
    /// Recovers the open stream, which failed with the error.
    Failed(AudioError),
    /// Opens a stream, since something wants to play and none is open on the
    /// default device.
    Open,
    /// Stops: the mixer is being dropped.
    Shutdown,
}

/// One producer's lane, as the audio thread takes from it: a ring of
/// records, each carrying what it adds, frames included.
pub(crate) struct LaneIn {
    pub(crate) records: Consumer<Record>,
}

/// One source, as the audio thread runs it: its store, its atomics and the
/// lanes that play on it, together, so nothing pairs them by number.
pub(crate) struct SourceRun {
    pub(crate) store: SourceState,
    pub(crate) control: Arc<SourceShared>,
    /// The reducer's controls, where the source takes its parts.
    pub(crate) parts: Option<Arc<Controls>>,
    pub(crate) lanes: Vec<LaneIn>,
}

/// Whether the device runs, and whether it ran dry while an utterance was
/// part-way through, with nothing written to it since. Running dry is an
/// audible gap if more of that utterance then plays; an utterance whose
/// trailing silence was trimmed also runs the device dry, harmlessly. The
/// mark outlives the device stopping, since a device that ran dry is then
/// stopped, and the gap is judged when more is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Device {
    Stopped { ran_dry: bool },
    Running { ran_dry: bool },
}

impl Device {
    pub(crate) fn running(self) -> bool {
        matches!(self, Self::Running { .. })
    }

    /// The device stopped, keeping whether it had run dry.
    pub(crate) fn stopped(self) -> Self {
        match self {
            Self::Stopped { ran_dry } | Self::Running { ran_dry } => Self::Stopped { ran_dry },
        }
    }

    /// The same state, its gap judged.
    fn judged(self) -> Self {
        match self {
            Self::Stopped { .. } => Self::Stopped { ran_dry: false },
            Self::Running { .. } => Self::Running { ran_dry: false },
        }
    }

    fn ran_dry(self) -> bool {
        match self {
            Self::Stopped { ran_dry } | Self::Running { ran_dry } => ran_dry,
        }
    }
}

/// The device's queue as the audio thread keeps it: whether the device
/// runs, the mix positions written and played, and, for the tap, the
/// mixed frames written and not yet played.
pub(crate) struct Queue {
    pub(crate) device: Device,
    /// Mix positions: frames written to the device, and played.
    pub(crate) written: u64,
    pub(crate) played: u64,
    /// For the tap: the mixed frames from mix position `tapped` to `written`,
    /// written to the device and not yet played.
    pub(crate) tap_pending: VecDeque<f32>,
    pub(crate) tapped: u64,
}

impl Queue {
    /// Stops the device if it runs and takes back what it had queued.
    /// Returns whether it ran, in which case the sources forget its clock.
    fn discard(&mut self, device: &mut dyn AudioDevice, queued: &mut u64) -> bool {
        let ran = self.device.running();
        if ran {
            device.stop();
            self.device = self.device.stopped();
        }
        self.written = self.played;
        self.keep_nothing_for_the_tap();
        *queued = 0;
        ran
    }

    /// Lets go of what is kept for the tap, which gets what is written from here
    /// on.
    pub(crate) fn keep_nothing_for_the_tap(&mut self) {
        self.tap_pending.clear();
        self.tapped = self.written;
    }
}

/// The audio thread's state, which nothing else reads or writes.
pub(crate) struct AudioLoop {
    pub(crate) shared: Arc<Shared>,
    pub(crate) sources: Vec<SourceRun>,
    pub(crate) out: Producer<Outbound>,
    /// The delivery thread's event.
    pub(crate) delivery: Arc<dyn Signal>,
    /// The stream it plays through.
    pub(crate) stream: Stream,
    pub(crate) queue: Queue,
    /// The mix position at which the device's clock last started from zero.
    pub(crate) clock_base: u64,
    pub(crate) mix: Vec<f32>,
    pub(crate) tap: Option<Box<dyn AudioTap>>,
    /// The underruns sent to the delivery thread; the count itself is the
    /// shared one, which only this thread writes.
    pub(crate) underruns_sent: u64,
    /// Something went into the outbound ring this pass.
    pub(crate) sent: bool,
    /// The ring of this thread's records, while the run is recorded.
    pub(crate) passes: Option<super::passes::Passes>,
}

impl AudioLoop {
    /// One pass, ending in what the thread does next.
    pub(crate) fn pass(&mut self, device: &mut dyn AudioDevice) -> Pass {
        if self.shared.shutdown.load(Ordering::Acquire) {
            return Pass::Shutdown;
        }
        let at = Instant::now();
        let mut queued = 0;
        if self.stream.buffer().is_some() {
            queued = match device.queued_frames() {
                Ok(queued) => u64::from(queued),
                Err(error) => return Pass::Failed(error),
            };
            let queue = &mut self.queue;
            queued = queued.min(queue.written.saturating_sub(queue.played));
            let played = queue.written.saturating_sub(queued);
            if played > queue.played {
                queue.played = played;
                self.stream = self.stream.used();
            }
        }
        self.feed_tap();
        let padding = queued;
        let underrun = self.queue.device.running()
            && queued == 0
            && self.sources.iter().any(|run| run.store.mid_utterance());
        if underrun {
            self.queue.device = Device::Running { ran_dry: true };
        }

        self.read_part_controls(device, &mut queued);
        self.drain(device, &mut queued);
        self.read_controls(device, &mut queued);
        self.fire(device.has_clock(), at);
        self.heard_by_clock(device, at);
        self.publish_room();
        // What the old stream had played was read and told above, so that
        // another is given nothing again that was heard.
        if self.should_open(device.needs_reopen(), at) {
            self.end_pass();
            return Pass::Open;
        }

        let frames = self.frames_to_mix(queued);
        if frames > 0 {
            self.note_underrun();
            self.mix_sources(frames);
            let running = self.queue.device.running();
            if !running {
                // The device's clock starts again from zero at this frame.
                self.clock_base = self.queue.written;
            }
            let result = device
                .write(&self.mix)
                .and_then(|()| if running { Ok(()) } else { device.start() });
            if let Err(error) = result {
                self.end_pass();
                return Pass::Failed(error);
            }
            self.queue.written = self.queue.written.saturating_add(frames);
            if self.tap.as_ref().is_some_and(|tap| tap.on()) {
                self.queue.tap_pending.extend(self.mix.iter().copied());
            } else {
                self.queue.keep_nothing_for_the_tap();
            }
            self.queue.device = Device::Running { ran_dry: false };
            self.record_pass(at, padding, frames, underrun);
        } else if self.queue.device.running() && queued == 0 {
            device.stop();
            self.queue.device = self.queue.device.stopped();
            self.forget_clock();
        }
        if frames == 0 && underrun {
            self.record_pass(at, padding, 0, underrun);
        }
        self.end_pass();
        Pass::Wait(if self.queue.device.running() {
            PLAYING_WAIT
        } else if self.more_to_take() {
            Duration::ZERO
        } else if let Stream::Reopening { due } = self.stream {
            due.saturating_duration_since(at)
        } else {
            IDLE_WAIT
        })
    }

    /// Whether another stream is to be opened now, `at`, where `changed` says
    /// that the default device has changed since the last was. Only for what
    /// wants to play: an open stream is kept while nothing does, and one that
    /// failed is then waited for no longer.
    fn should_open(&mut self, changed: bool, at: Instant) -> bool {
        if !self.sources.iter().any(|run| run.store.wants_to_play()) {
            self.stream = match self.stream {
                Stream::Reopening { .. } => Stream::Closed,
                Stream::Closed | Stream::Fresh(_) | Stream::Used(_) => self.stream.used(),
            };
            return false;
        }
        match self.stream {
            Stream::Closed => true,
            Stream::Fresh(_) | Stream::Used(_) => changed,
            Stream::Reopening { due } => changed || at >= due,
        }
    }

    /// Whether a lane holds a record that the pass had no room for and that
    /// there is room for now, by what the pass ended: nothing else would bring
    /// another pass. With the outbound ring full, the delivery thread wakes
    /// this one once it has made room there.
    pub(crate) fn more_to_take(&self) -> bool {
        !self.out.is_full()
            && self.sources.iter().any(|run| {
                run.lanes.iter().any(|lane| {
                    let next = lane.records.peek();
                    next.is_ok_and(|record| admits(&run.store, true, record))
                })
            })
    }

    /// Pushes the pass's record, while the run is recorded: `frames`
    /// written of the mix, which holds just what it wrote, after reading
    /// `padding` queued.
    fn record_pass(&mut self, at: Instant, padding: u64, frames: u64, underrun: bool) {
        let Some(passes) = self.passes.as_mut() else {
            return;
        };
        let mut sources = super::passes::Sources::default();
        for run in &self.sources {
            sources.push((run.store.shown_generation(), run.store.paused));
        }
        let mixed: &[f32] = if frames == 0 { &[] } else { &self.mix };
        passes.pass(super::passes::PassRecord {
            at,
            padding,
            frames,
            hash: super::passes::hash(mixed),
            underrun,
            sources,
            room: !self.out.is_full(),
        });
    }

    /// Wakes the delivery thread when this pass sent it anything.
    pub(crate) fn end_pass(&mut self) {
        if self.sent {
            self.sent = false;
            self.delivery.set();
        }
    }

    /// Gives the tap the frames that have played since it was last fed.
    fn feed_tap(&mut self) {
        let Some(tap) = self.tap.as_mut() else {
            return;
        };
        let queue = &mut self.queue;
        if !tap.on() {
            queue.keep_nothing_for_the_tap();
        } else if queue.played > queue.tapped {
            let count = usize::try_from(queue.played.saturating_sub(queue.tapped))
                .unwrap_or(usize::MAX)
                .saturating_mul(usize::from(self.shared.format.channels.get()));
            let count = count.min(queue.tap_pending.len());
            if let Some(played) = queue.tap_pending.make_contiguous().get(..count) {
                tap.played(played);
            }
            queue.tap_pending.drain(..count);
            queue.tapped = queue.played;
        }
    }

    /// Takes every record its source has room for from every lane, in each
    /// lane's order. A lane's source gets its room event when the pass took
    /// any record and left the lane at most half full: a level, read after
    /// the drain, so a producer that found the lane full is woken by the
    /// first pass that leaves it half free, whenever it filled it.
    ///
    /// A failure discards the device's queue, which rewinds every source,
    /// those before and after the failing one as well as itself, before the
    /// next record is taken.
    pub(crate) fn drain(&mut self, device: &mut dyn AudioDevice, queued: &mut u64) {
        let mut index: usize = 0;
        loop {
            let (before, rest) = self.sources.split_at_mut(index);
            // The end of the sources.
            let Some((run, after)) = rest.split_first_mut() else {
                return;
            };
            index = index.saturating_add(1);
            let SourceRun {
                store,
                control,
                parts: _,
                lanes,
            } = run;
            for lane in lanes.iter_mut() {
                let capacity = lane.records.buffer().capacity();
                let mut took: usize = 0;
                while let Ok(record) = lane.records.peek() {
                    if !admits(store, !self.out.is_full(), record) {
                        break;
                    }
                    // The record just peeked at.
                    let Ok(record) = lane.records.pop() else {
                        break;
                    };
                    took = took.saturating_add(1);
                    match record {
                        Record::Register {
                            utterance,
                            trace_id,
                            generation: registered,
                        } => store.register(utterance, trace_id, registered),
                        Record::RegisterPart(part) => store.register_part(part),
                        Record::Frames { key, block } => store.frames(key, &block),
                        Record::Mark { key, mark } => store.mark(key, mark),
                        Record::Sound { key, voice } => {
                            store.voice(Some(key), voice, &mut self.out);
                            self.sent = true;
                        }
                        Record::Play { voice } => {
                            store.voice(None, voice, &mut self.out);
                            self.sent = true;
                        }
                        Record::PlayToEnd {
                            utterance,
                            trace_id,
                            voice,
                        } => {
                            store.play_to_end(utterance, trace_id, voice);
                        }
                        Record::Finish { key } => store.finish(key),
                        Record::Room(room) => store.room(room),
                        Record::Fail { utterance, reason } => {
                            // A failure discards the device's queue, so what
                            // of the utterance had been queued is not heard
                            // either.
                            let ran = self.queue.discard(device, queued);
                            let played = self.queue.played;
                            for other in before.iter_mut().chain(after.iter_mut()) {
                                other.store.discarded(played, ran);
                            }
                            store.discarded(played, ran);
                            if let Some(reason) = store.fail(utterance, reason) {
                                let _ = self.out.push(Outbound::Reason(reason));
                                self.sent = true;
                            }
                        }
                    }
                }
                if took > 0 && lane.records.slots() <= capacity / 2 {
                    control.room.set();
                }
            }
        }
    }

    /// Reads the controls of each source of parts, before any of its records,
    /// and drops what they say is not live. The device's queue is discarded only
    /// where it holds some of that, or as speech is paused or resumed.
    pub(crate) fn read_part_controls(&mut self, device: &mut dyn AudioDevice, queued: &mut u64) {
        for index in 0..self.sources.len() {
            let Some(run) = self.sources.get_mut(index) else {
                return;
            };
            let Some(parts) = &run.parts else {
                continue;
            };
            let read = parts.read();
            run.store.set_live(&read);
            let turned = read.paused != run.store.paused;
            if turned || run.store.drops_from_device() {
                self.discard(device, queued);
            }
            if let Some(run) = self.sources.get_mut(index) {
                run.store.drop_dead();
                if turned {
                    run.store.set_paused(read.paused);
                }
            }
        }
    }

    /// Reads the cancel generation and pause of each source of utterances: a raised
    /// generation or a changed pause discards the device's queue, then the
    /// cancel or the pause is applied against what has played.
    pub(crate) fn read_controls(&mut self, device: &mut dyn AudioDevice, queued: &mut u64) {
        let mut utterances = self.sources.iter().filter(|run| run.parts.is_none());
        let changed = utterances.any(|run| {
            run.control.cancel_generation.load(Ordering::Acquire) > run.store.generation
                || run.control.paused.load(Ordering::Acquire) != run.store.paused
        });
        if !changed {
            return;
        }
        self.discard(device, queued);
        let utterances = self.sources.iter_mut().filter(|run| run.parts.is_none());
        for SourceRun { store, control, .. } in utterances {
            let generation = control.cancel_generation.load(Ordering::Acquire);
            if generation > store.generation {
                store.cancel_older(generation);
                store.generation = generation;
            }
            let paused = control.paused.load(Ordering::Acquire);
            if paused != store.paused {
                store.set_paused(paused);
            }
        }
    }

    /// Discards the device's queue and rewinds every source to what has
    /// played, so a request is carried out against what was heard.
    fn discard(&mut self, device: &mut dyn AudioDevice, queued: &mut u64) {
        let ran = self.queue.discard(device, queued);
        let played = self.queue.played;
        for run in &mut self.sources {
            run.store.discarded(played, ran);
        }
    }

    /// Sends every event whose moment has played, and what each source is
    /// done with, voices retired in this pass included, while the ring has
    /// room. With no stream open nothing is reached or
    /// completed. A start waits for the device's clock when `clocked`, the device
    /// having one ([`AudioDevice::has_clock`]).
    pub(crate) fn fire(&mut self, clocked: bool, at: Instant) {
        let played = self.stream.buffer().map(|_| self.queue.played);
        for (index, run) in self.sources.iter_mut().enumerate() {
            let fired = run.store.fire(index, played, clocked, at, &mut self.out);
            let flushed = run.store.flush_retired(&mut self.out);
            self.sent |= fired || flushed;
        }
    }

    /// Reports, for each utterance whose start has played, whether the
    /// device's clock has passed its first frame, and when, from one reading
    /// of the clock, read only while the device runs.
    fn heard_by_clock(&mut self, device: &mut dyn AudioDevice, at: Instant) {
        if !self.queue.device.running() || !self.sources.iter().any(|run| run.store.awaits_clock())
        {
            return;
        }
        let Some(reading) = device.clock_position() else {
            return;
        };
        let rate = f64::from(self.shared.format.sample_rate.get());
        let clock = self.clock_base.saturating_add(reading.frames);
        for (index, run) in self.sources.iter_mut().enumerate() {
            self.sent |=
                run.store
                    .heard_by_clock(index, clock, rate, reading.age, at, &mut self.out);
        }
    }

    /// Publishes how many frames each source has let go of, and sets the
    /// room event of a source that let go of frames this pass and has at
    /// least half its room free: a level, so a producer that waits after
    /// this still finds it set.
    fn publish_room(&mut self) {
        let capacity = source_capacity(self.shared.format);
        for SourceRun { store, control, .. } in &mut self.sources {
            let Some(released) = store.take_release() else {
                continue;
            };
            control.released.store(released, Ordering::Release);
            if capacity.saturating_sub(store.held()) >= capacity / 2 {
                control.room.set();
            }
        }
    }

    /// Forgets every start waiting for the device's clock.
    pub(crate) fn forget_clock(&mut self) {
        for run in &mut self.sources {
            run.store.forget_clock();
        }
    }

    /// How many frames to mix now: as many as the device has room for and
    /// some source has, except that a stopped device waits for
    /// [`START_MS`] of audio unless the utterance whose audio plays next is
    /// complete (zero then
    /// means wait; each record wakes the audio thread).
    fn frames_to_mix(&self, queued: u64) -> u64 {
        // Nothing is mixed while no stream is open.
        let Some(buffer) = self.stream.buffer() else {
            return 0;
        };
        let room = u64::from(buffer.get()).saturating_sub(queued);
        let written = self.queue.written;
        let available = self
            .sources
            .iter()
            .map(|run| run.store.mixable(written))
            .max()
            .unwrap_or(0);
        let frames = room.min(available);
        let start_frames = u64::from(
            self.shared
                .format
                .sample_rate
                .get()
                .saturating_mul(START_MS)
                / 1_000,
        );
        let still_writing = self
            .sources
            .iter()
            .any(|run| run.store.mixable(written) > 0 && run.store.next_still_written());
        if !self.queue.device.running() && frames < start_frames && still_writing {
            0
        } else {
            frames
        }
    }

    /// Counts an underrun when the device ran dry and more of an utterance
    /// it was part-way through is about to play, publishes the count, and
    /// sends it for the delivery thread to report while the ring has room.
    fn note_underrun(&mut self) {
        if self.queue.device.ran_dry() && self.sources.iter().any(|run| run.store.mid_utterance()) {
            self.shared.underruns.fetch_add(1, Ordering::AcqRel);
        }
        // Judged once, whether or not the write that follows succeeds: a
        // device that fails it and is reopened counts no second gap.
        self.queue.device = self.queue.device.judged();
        let underruns = self.shared.underruns.load(Ordering::Acquire);
        if underruns > self.underruns_sent && !self.out.is_full() {
            let _ = self.out.push(Outbound::Underrun(underruns));
            self.underruns_sent = underruns;
            self.sent = true;
        }
    }

    /// Sums the next `frames` frames of every source into the mix.
    fn mix_sources(&mut self, frames: u64) {
        let channels = usize::from(self.shared.format.channels.get());
        let samples = usize::try_from(frames)
            .unwrap_or(usize::MAX)
            .saturating_mul(channels);
        self.mix.clear();
        self.mix.resize(samples, 0.0);
        let written = self.queue.written;
        for run in &mut self.sources {
            run.store.mix_into(frames, written, &mut self.mix);
        }
        for sample in &mut self.mix {
            *sample = sample.clamp(-1.0, 1.0);
        }
    }
}

/// Whether `store`, and the outbound ring when `ring` says it has room,
/// have room for what `record` adds.
fn admits(store: &SourceState, ring: bool, record: &Record) -> bool {
    match record {
        // Let go of as it is taken, a sound's memory by the ring.
        Record::Frames { key, .. } | Record::Mark { key, .. } | Record::Finish { key }
            if store.lets_go_of(*key) =>
        {
            true
        }
        Record::Sound { key, .. } if store.lets_go_of(*key) => ring,
        Record::RegisterPart(part) => store.lets_go_of(Key::Part(*part)) || store.admits_register(),
        Record::Room(_) => store.admits_room(),
        Record::Register { .. } => store.admits_register(),
        Record::Frames { block, .. } => store.admits_frames(block.samples().len()),
        Record::Mark { .. } | Record::Finish { .. } => store.admits_event(),
        Record::Sound { .. } | Record::Play { .. } => ring && store.admits_voice(),
        Record::PlayToEnd { .. } => store.admits_voice() && store.admits_register(),
        Record::Fail { .. } => ring && store.admits_event(),
    }
}
