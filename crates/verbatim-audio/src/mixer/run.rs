//! One pass of the audio thread: it reads the controls of the reducer's parts,
//! drains every lane, fires events, then mixes and writes
//! the device. It takes no lock, waits on nothing, allocates nothing and
//! frees nothing; `cargo xtask ci` holds this module to the audio rule
//! (`xtask/src/ownership.rs`). Its thread waits only in the device's own
//! wait, between passes, and opens a stream and recovers from its errors on the
//! recovery path (`recover.rs`), outside this module.
//!
//! With no stream open a pass takes every record and acts on every cut and
//! pause, but mixes nothing and tells nothing as reached. Whether one is to be
//! opened is decided after that, from what then wants to play
//! ([`AudioLoop::should_open`]).

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use rtrb::{Consumer, Producer};

use super::Shared;
use super::part_lane::Controls;
use super::records::{Asked, DeviceChoice, Outbound, Record};
use super::state::Stream;
use super::store::{ClockAt, PassClock, SourceState};
use crate::{AudioDevice, AudioError, AudioTap, LastTry, Signal, Until};

/// How much audio must be ready before a device that plays nothing, stopped or
/// awake, is given it, unless the part whose audio plays next is already
/// complete: 10 ms. A complete one is given at once, though what follows it is
/// still being written, so a short part is never held back by the next one's
/// synthesis. Without it, a device given a part's first write of only a few
/// frames (what is left once leading silence is trimmed) plays them and runs dry
/// before the next frames arrive: an audible click.
const START_MS: u32 = 10;

/// The longest wait between checks while playing, of the thread of a lane of sounds too.
pub(super) const PLAYING_WAIT: Duration = Duration::from_millis(100);

/// The audio thread's wait while the device is stopped: until a producer, a cut,
/// a pause or a notice of the output devices wakes it, so idle the thread does not
/// wake to look. Awake, it waits as well for the awake time's end, and where white
/// noise plays until more of it is due ([`AudioDevice::noise`]), and for nothing
/// else.
const IDLE_WAIT: Duration = Duration::MAX;

/// What the audio thread does after a pass.
pub(crate) enum Pass {
    /// Waits on the device for what the first names, for at most this long.
    Wait(Until, Duration),
    /// Recovers the open stream, which failed with the error.
    Failed(AudioError),
    /// Opens a stream, since something wants to play, or the device is to be kept
    /// awake, and none is open on the device to play on.
    Open,
    /// Changes over to the output device chosen.
    Device(DeviceChoice),
    /// Stops: the mixer is being dropped.
    Shutdown,
}

/// One source, as the audio thread runs it: its store, its controls and its lane,
/// together, so nothing pairs them by number.
pub(crate) struct SourceRun {
    pub(crate) store: SourceState,
    pub(crate) controls: Arc<Controls>,
    /// Records, each carrying what it adds, frames included.
    pub(crate) lane: Consumer<Record>,
}

/// What the device does, and whether it ran dry while a part was
/// part-way through, with nothing written to it since. Running dry is an
/// audible gap if more of that part then plays; a part whose
/// trailing silence was trimmed also runs the device dry, harmlessly. The
/// mark outlives the device's running, since a device that ran dry is then
/// awake or stopped, and the gap is judged when more is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Device {
    /// Its stream is stopped, or there is none: a device that sleeps may.
    Stopped { ran_dry: bool },
    /// It plays frames given to it, some of which had not played at the last
    /// pass.
    Running { ran_dry: bool },
    /// Its stream is started and has nothing to play, which Windows makes up with
    /// silence, so that the device does not sleep before `until`.
    Awake { ran_dry: bool, until: Instant },
}

impl Device {
    pub(crate) fn running(self) -> bool {
        matches!(self, Self::Running { .. })
    }

    /// The device stopped, keeping whether it had run dry.
    pub(crate) fn stopped(self) -> Self {
        Self::Stopped {
            ran_dry: self.ran_dry(),
        }
    }

    /// The device started with nothing to play, keeping whether it had run dry.
    fn awake(self, until: Instant) -> Self {
        Self::Awake {
            ran_dry: self.ran_dry(),
            until,
        }
    }

    /// The same state, its gap judged.
    fn judged(self) -> Self {
        match self {
            Self::Stopped { .. } => Self::Stopped { ran_dry: false },
            Self::Running { .. } => Self::Running { ran_dry: false },
            Self::Awake { until, .. } => Self::Awake {
                ran_dry: false,
                until,
            },
        }
    }

    fn ran_dry(self) -> bool {
        match self {
            Self::Stopped { ran_dry } | Self::Running { ran_dry } | Self::Awake { ran_dry, .. } => {
                ran_dry
            }
        }
    }
}

/// The device's queue as the audio thread keeps it: what the device
/// does, the mix positions written and played, and, for the tap, the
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
    /// Stops the device if it runs and takes back what it had queued. One that
    /// is awake holds nothing and stays so.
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
    /// How long the device is kept awake once nothing is left to play
    /// ([`PlayerConfig::awake_seconds`](verbatim_settings::PlayerConfig::awake_seconds)).
    pub(crate) awake: Duration,
    pub(crate) sources: Vec<SourceRun>,
    /// What is asked of the device, by each lane of sounds.
    pub(crate) asked: Vec<Consumer<Asked>>,
    /// When the sound told of last, which another device plays, ends: the awake time
    /// runs from no earlier. As it was told when the sound was given, so a cut or a slow
    /// open does not change it.
    pub(crate) sounding: Instant,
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
        let ran = self.queue.device.running();
        let underrun = ran && queued == 0 && self.sources.iter().any(|run| run.store.mid_part());
        if underrun {
            self.queue.device = Device::Running { ran_dry: true };
        }

        self.read_part_controls(device, &mut queued);
        self.drain();
        self.tell(device, at);
        match self.take_asked(device, at) {
            Ok(None) => {}
            Ok(Some(choice)) => {
                self.end_pass();
                return Pass::Device(choice);
            }
            Err(error) => {
                self.end_pass();
                return Pass::Failed(error);
            }
        }
        // What the old stream had played was read and told above, so that
        // another is given nothing again that was heard.
        if self.should_open(device, at) {
            self.end_pass();
            return Pass::Open;
        }

        let frames = self.frames_to_mix(queued);
        if frames > 0 {
            self.note_underrun();
            self.mix_sources(frames);
            let result = match self.queue.device {
                Device::Stopped { .. } => {
                    // The device's clock starts again from zero at this frame.
                    self.clock_base = self.queue.written;
                    device.write(&self.mix).and_then(|()| device.start())
                }
                Device::Running { .. } | Device::Awake { .. } => device.write(&self.mix),
            };
            if let Err(error) = result {
                self.end_pass();
                return Pass::Failed(error);
            }
            self.stream = self.stream.given();
            self.queue.written = self.queue.written.saturating_add(frames);
            if self.tap.as_ref().is_some_and(|tap| tap.on()) {
                self.queue.tap_pending.extend(self.mix.iter().copied());
            } else {
                self.queue.keep_nothing_for_the_tap();
            }
            self.queue.device = Device::Running { ran_dry: false };
            self.record_pass(at, padding, frames, underrun);
        } else if queued == 0
            && let Err(error) = self.rest(device, ran, at)
        {
            self.end_pass();
            return Pass::Failed(error);
        }
        if frames == 0 && underrun {
            self.record_pass(at, padding, 0, underrun);
        }
        self.end_pass();
        let awake = matches!(self.queue.device, Device::Awake { .. });
        if awake && device.needs_reopen(LastTry::Opened) {
            return Pass::Open;
        }
        let running = self.queue.device.running();
        // An awake time that runs keeps its end, though none is to follow what plays.
        let noisy = awake || running && !self.awake.is_zero();
        let more_noise = device.noise(noisy).unwrap_or(IDLE_WAIT);
        if running {
            return Pass::Wait(Until::Played, PLAYING_WAIT.min(more_noise));
        }
        let timeout = if self.more_to_take() {
            Duration::ZERO
        } else if let Stream::Reopening { due } | Stream::Retrying { due, .. } = self.stream {
            due.saturating_duration_since(at)
        } else if let Device::Awake { until, .. } = self.queue.device {
            until.saturating_duration_since(at)
        } else {
            IDLE_WAIT
        };
        Pass::Wait(Until::Woken, timeout.min(more_noise))
    }

    /// Takes what is asked of the device, up to the choice of another, which is given
    /// back: what stands behind it is taken once that was tried. A pass alone takes it,
    /// never a loss (`recover.rs`, `lose`): a sound given behind a choice would be taken
    /// before the device chosen is open, and that would not be kept awake for it.
    fn take_asked(
        &mut self,
        device: &mut dyn AudioDevice,
        at: Instant,
    ) -> Result<Option<DeviceChoice>, AudioError> {
        for lane in 0..self.asked.len() {
            while let Some(Ok(asked)) = self.asked.get_mut(lane).map(Consumer::pop) {
                match asked {
                    Asked::Device(choice) => return Ok(Some(choice)),
                    Asked::Awake(awake) => self.awake = awake,
                    Asked::Sounding(end) => {
                        self.sounding = end;
                        self.keep_awake_for_a_sound(device, at)?;
                    }
                }
            }
        }
        Ok(None)
    }

    /// The device is to be awake from now, `at`, until the awake time after a sound just
    /// told of. One that plays is, once it rests. With no stream open, one is opened as
    /// after one that failed as it played ([`Stream::Reopening`]), and at once.
    fn keep_awake_for_a_sound(
        &mut self,
        device: &mut dyn AudioDevice,
        at: Instant,
    ) -> Result<(), AudioError> {
        let until = self.awake_from(at);
        match (self.stream, self.queue.device) {
            (Stream::Closed | Stream::Missing { .. } | Stream::Retrying { .. }, _) => {
                self.stream = Stream::Reopening { due: at };
            }
            (Stream::Reopening { .. }, _) | (_, Device::Running { .. }) => {}
            (_, Device::Awake { ran_dry, .. }) => {
                if let Some(until) = until {
                    self.queue.device = Device::Awake { ran_dry, until };
                }
            }
            (_, Device::Stopped { .. }) => {
                if let Some(until) = until {
                    self.start_awake(device, until)?;
                }
            }
        }
        Ok(())
    }

    /// When a device that has nothing to play from `at` on is kept awake until, counted
    /// from the end of a sound that plays longer; `None` where it is never kept so.
    pub(crate) fn awake_from(&self, at: Instant) -> Option<Instant> {
        at.max(self.sounding)
            .checked_add(self.awake)
            .filter(|_| !self.awake.is_zero())
    }

    /// When the awake time that runs now ends: a stream is kept started for it, or
    /// none could be opened to be. `None` where none runs.
    pub(crate) fn awake_until(&self) -> Option<Instant> {
        match (self.queue.device, self.stream) {
            (Device::Awake { until, .. }, _)
            | (_, Stream::Retrying { until, .. } | Stream::Missing { until }) => Some(until),
            (Device::Stopped { .. } | Device::Running { .. }, _) => None,
        }
        .filter(|until| Instant::now() < *until)
    }

    /// Starts the open stream, which has nothing to play, to be kept awake `until`
    /// then. One that fails counts as awake, so that another is opened for it.
    pub(crate) fn start_awake(
        &mut self,
        device: &mut dyn AudioDevice,
        until: Instant,
    ) -> Result<(), AudioError> {
        // Its clock starts again from zero, and does not count the time it has
        // nothing to play.
        self.clock_base = self.queue.written;
        self.queue.device = self.queue.device.awake(until);
        device.start()
    }

    /// Whether a source wants to play.
    pub(crate) fn wants_to_play(&self) -> bool {
        self.sources.iter().any(|run| run.store.wants_to_play())
    }

    /// Nothing is queued, and a pass at `at` has nothing to write. A device that
    /// `ran` until this pass, which found it dry or cut or paused what it held, is
    /// kept awake for the settings' time, or stopped if that is none; one that is
    /// awake is stopped once its time is over.
    fn rest(
        &mut self,
        device: &mut dyn AudioDevice,
        ran: bool,
        at: Instant,
    ) -> Result<(), AudioError> {
        match self.queue.device {
            Device::Awake { until, .. } if at >= until => {
                device.stop();
                self.queue.device = self.queue.device.stopped();
                if let Some(passes) = self.passes.as_mut() {
                    passes.asleep(at);
                }
            }
            Device::Running { .. } | Device::Stopped { .. } if ran => {
                match self.awake_from(at) {
                    Some(until) if self.queue.device.running() => {
                        self.queue.device = self.queue.device.awake(until);
                    }
                    Some(until) => self.start_awake(device, until)?,
                    None if self.queue.device.running() => {
                        device.stop();
                        self.queue.device = self.queue.device.stopped();
                    }
                    None => {}
                }
                self.forget_clock();
            }
            Device::Awake { .. } | Device::Running { .. } | Device::Stopped { .. } => {}
        }
        Ok(())
    }

    /// Whether another stream is to be opened now, `at`, which a notice may ask of
    /// the `device` ([`AudioDevice::needs_reopen`]): for what
    /// wants to play, or where none is open to be kept awake. An open stream that
    /// nothing wants is kept, and the end of the pass sees whether it is awake.
    /// Where what a stream that failed was playing is cut or paused, the awake time
    /// runs from then, and another is opened as if it had failed awake.
    fn should_open(&mut self, device: &dyn AudioDevice, at: Instant) -> bool {
        let changed = |went| device.needs_reopen(went);
        let wants = self.wants_to_play();
        match self.stream {
            Stream::Closed => wants,
            Stream::Fresh(..) | Stream::Rested(..) | Stream::Used(_) if wants => {
                changed(LastTry::Opened)
            }
            Stream::Fresh(..) | Stream::Rested(..) | Stream::Used(_) => {
                self.stream = self.stream.rested();
                false
            }
            Stream::Reopening { due } if wants => changed(LastTry::Opened) || at >= due,
            Stream::Reopening { .. } => {
                let awake = self.awake_from(at);
                self.stream = awake.map_or(Stream::Closed, |until| Stream::Missing { until });
                awake.is_some()
            }
            Stream::Retrying { .. } | Stream::Missing { .. } if wants => true,
            Stream::Retrying { due, until } if at < until => changed(LastTry::Failed) || at >= due,
            Stream::Missing { until } if at < until => changed(LastTry::Failed),
            Stream::Retrying { .. } | Stream::Missing { .. } => {
                self.stream = Stream::Closed;
                false
            }
        }
    }

    /// Whether a lane holds a record that the pass had no room for and that
    /// there is room for now, by what the pass ended: nothing else would bring
    /// another pass. With the outbound ring full, the delivery thread wakes
    /// this one once it has made room there.
    pub(crate) fn more_to_take(&self) -> bool {
        !self.out.is_full()
            && self.sources.iter().any(|run| {
                let next = run.lane.peek();
                next.is_ok_and(|record| admits(&run.store, true, record))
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
            sources.push((u64::from(run.store.lowest().0), run.store.paused));
        }
        let mixed: &[f32] = if frames == 0 { &[] } else { &self.mix };
        let (hash, loudest) = super::passes::hash_and_loudest(mixed);
        passes.pass(super::passes::PassRecord {
            at,
            padding,
            frames,
            hash,
            loudest,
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
    /// lane's order.
    pub(crate) fn drain(&mut self) {
        for SourceRun { store, lane, .. } in &mut self.sources {
            while let Ok(record) = lane.peek() {
                if !admits(store, !self.out.is_full(), record) {
                    break;
                }
                // The record just peeked at.
                let Ok(record) = lane.pop() else {
                    break;
                };
                match record {
                    Record::Register(part) => store.register(part),
                    Record::Frames { part, block } => store.frames(part, &block),
                    Record::Mark { part, mark } => store.mark(part, mark),
                    Record::Sound { part, voice } => {
                        store.sound(part, voice, &mut self.out);
                        self.sent = true;
                    }
                    Record::Finish { part } => store.finish(part),
                    Record::Room(room) => store.room(room),
                }
            }
        }
    }

    /// Reads the controls of each source, before any of its records,
    /// and drops what they say is not live. The device's queue is discarded only
    /// where it holds some of that, or as speech is paused or resumed.
    pub(crate) fn read_part_controls(&mut self, device: &mut dyn AudioDevice, queued: &mut u64) {
        for index in 0..self.sources.len() {
            let Some(run) = self.sources.get_mut(index) else {
                return;
            };
            let read = run.controls.read();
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
    /// completed. A start waits for the device's `clock` where it has one.
    pub(crate) fn fire(&mut self, clock: &mut PassClock<'_>, at: Instant) {
        let played = self.stream.buffer().map(|_| self.queue.played);
        for (index, run) in self.sources.iter_mut().enumerate() {
            let fired = run.store.fire(index, played, clock, at, &mut self.out);
            let flushed = run.store.flush_retired(&mut self.out);
            self.sent |= fired || flushed;
        }
    }

    /// Sends what the pass at `at` finds reached ([`fire`](Self::fire)), and, for
    /// each part whose start has played, when the device's clock passed its first
    /// frame. The clock is read only while the device runs.
    fn tell(&mut self, device: &mut dyn AudioDevice, at: Instant) {
        let running = self.queue.device.running();
        let base = self.clock_base;
        let rate = f64::from(self.shared.format.sample_rate.get());
        let has_clock = device.has_clock();
        let mut read = || {
            let reading = running.then(|| device.clock_position()).flatten()?;
            Some(ClockAt {
                mix: base.saturating_add(reading.frames),
                at: reading.at,
                rate,
            })
        };
        let mut clock = if has_clock {
            PassClock::Unread(&mut read)
        } else {
            PassClock::Absent
        };
        self.fire(&mut clock, at);
        for (index, run) in self.sources.iter_mut().enumerate() {
            self.sent |= run.store.heard_by_clock(index, &mut clock, &mut self.out);
        }
    }

    /// Forgets every start waiting for the device's clock.
    pub(crate) fn forget_clock(&mut self) {
        for run in &mut self.sources {
            run.store.forget_clock();
        }
    }

    /// How many frames to mix now: as many as the device has room for and
    /// some source has, except that a device that plays nothing waits for
    /// [`START_MS`] of audio unless the part whose audio plays next is
    /// complete (zero then
    /// means wait; each push wakes the audio thread).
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

    /// Counts an underrun when the device ran dry and more of a part
    /// it was part-way through is about to play, publishes the count, and
    /// sends it for the delivery thread to report while the ring has room.
    fn note_underrun(&mut self) {
        if self.queue.device.ran_dry() && self.sources.iter().any(|run| run.store.mid_part()) {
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
        Record::Frames { part, .. } | Record::Mark { part, .. } | Record::Finish { part }
            if store.lets_go_of(*part) =>
        {
            true
        }
        Record::Sound { part, .. } if store.lets_go_of(*part) => ring,
        Record::Register(part) => store.lets_go_of(*part) || store.admits_register(),
        Record::Room(_) => store.admits_room(),
        Record::Frames { block, .. } => store.admits_frames(block.samples().len()),
        Record::Mark { .. } | Record::Finish { .. } => store.admits_event(),
        Record::Sound { .. } => ring && store.admits_sound(),
    }
}
