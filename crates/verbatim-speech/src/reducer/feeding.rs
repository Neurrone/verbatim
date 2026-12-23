//! What goes to the audio thread and what comes back: the records pushed,
//! how much of them has not come back, and the device.

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use verbatim_log::{self as log, Category, SpanKind};
use verbatim_model::UtteranceEnding;
use verbatim_protocol::peer::Time;

use super::messages::{
    Chunk, DeviceState, Effect, Opened, OutputGeneration, Played, Record, RoomNumber, ToCore,
    ToPlane,
};
use super::utterance::Started;
use super::{Pause, State, Step, after, no_device};

/// The records the lane's ring holds.
pub const RING: u32 = 4_096;

/// The records one read of a host may bring, with those of the parts handed
/// on beside it: 280 ms of audio in the largest format, eight channels at
/// 192 kHz, where a host writes 60 ms or 1,102 frames at a time.
pub const LARGEST_READ: u32 = 896;

/// The samples a record of audio holds.
const BLOCK: u32 = 480;

/// How much live audio may not have come back while a host is read on: a
/// starting value (Claude, 2026-12-23).
const AHEAD: Duration = Duration::from_secs(1);

/// How much of a part's audio is asked back at once.
const STRETCH: Duration = Duration::from_millis(250);

/// How long nothing may come back of a device that plays before it is
/// logged (Claude, 2026-12-23).
const STALLED: Duration = Duration::from_secs(5);

/// The device, as the audio thread told it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Device {
    /// It is being opened, for the first time or after a loss.
    Opening(Option<Opened>),
    Playing(Opened),
    Absent,
}

/// What was pushed and has not come back: one count over all parts, never
/// reset.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Unreturned {
    /// Closed by the record each is keyed by.
    stretches: BTreeMap<RoomNumber, Closed>,
    /// Not closed yet: of the part being synthesized.
    open: Option<Stretch>,
    next: RoomNumber,
    watch: Watch,
}

/// The records of one part between two asked back.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Stretch {
    generation: OutputGeneration,
    records: u32,
    audio: Duration,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Closed {
    stretch: Stretch,
    at: Time,
}

/// The watch on a device from which nothing comes back.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum Watch {
    /// Since the last event or resume.
    Since(Time),
    /// It was logged, and nothing has come since.
    Logged,
}

impl Unreturned {
    pub(super) const fn new() -> Self {
        Self {
            stretches: BTreeMap::new(),
            open: None,
            next: RoomNumber(1),
            watch: Watch::Since(Time(0)),
        }
    }

    /// The part whose stretch is open.
    pub(super) fn open(&self) -> Option<OutputGeneration> {
        self.open.map(|open| open.generation)
    }

    /// Something came back, or speech was resumed.
    pub(super) fn moved(&mut self, now: Time) {
        self.watch = Watch::Since(now);
    }

    fn all(&self) -> impl Iterator<Item = &Stretch> {
        let closed = self.stretches.values().map(|closed| &closed.stretch);
        closed.chain(&self.open)
    }

    /// The records that have not come back.
    pub(super) fn records(&self) -> u32 {
        self.all()
            .fold(0, |sum: u32, stretch| sum.saturating_add(stretch.records))
    }
}

impl State {
    /// Whether a host is read on.
    fn has_room(&self) -> bool {
        let live = self.unreturned.all();
        let audio: Duration = live
            .filter(|stretch| self.is_live(stretch.generation))
            .map(|stretch| stretch.audio)
            .fold(Duration::ZERO, Duration::saturating_add);
        audio < AHEAD && self.unreturned.records().saturating_add(LARGEST_READ) <= RING
    }

    /// When a device that plays is judged to have stalled.
    pub(super) fn stalled_at(&self) -> Option<Time> {
        let (Device::Playing(_), Pause::Off, Watch::Since(moved)) =
            (self.device, self.pause, self.unreturned.watch)
        else {
            return None;
        };
        let mut closed = self.unreturned.stretches.values();
        let oldest = closed.find(|closed| self.is_live(closed.stretch.generation))?;
        Some(after(oldest.at.max(moved), STALLED))
    }
}

/// How many records `chunk`'s `frames` frames are once converted for
/// `opened`, one more than they fill, and how long they play. A converter
/// holds some frames back until a later chunk or the part's end, so a chunk
/// can bring a few records more than its own count. Over a part the count is
/// never too low, and [`LARGEST_READ`] leaves room for the few.
fn measure(chunk: Chunk, frames: u32, opened: Opened) -> (u32, Duration) {
    let rate = NonZeroU64::from(chunk.sample_rate);
    let converted = u64::from(frames)
        .saturating_mul(u64::from(opened.sample_rate.get()))
        .div_ceil(rate.get());
    let block = u64::from(BLOCK / NonZeroU32::from(opened.channels)).max(1);
    let records = converted.div_ceil(block).saturating_add(1);
    let audio = u64::from(frames).saturating_mul(1_000_000) / rate;
    (
        u32::try_from(records).unwrap_or(u32::MAX),
        Duration::from_micros(audio),
    )
}

impl Step<'_> {
    /// Has the host read on where little enough has not come back.
    pub(super) fn read_on(&mut self) {
        if (self.state.synth.starts() || self.state.has_room())
            && let Some(host) = self.state.synth.read_on(self.now)
        {
            self.give(Effect::ReadOn(host));
        }
    }

    /// Pushes `record` of `generation`, of no audio.
    pub(super) fn push(&mut self, generation: OutputGeneration, record: Record) {
        self.count(generation, 1, Duration::ZERO);
        self.give(Effect::Lane(record));
    }

    /// Pushes the audio of the read's message `message`, less its `skip` first
    /// frames, and asks it back once a stretch is full.
    pub(super) fn push_audio(
        &mut self,
        generation: OutputGeneration,
        message: usize,
        chunk: Chunk,
        skip: u32,
    ) {
        let Some(opened) = self.state.device.opened() else {
            return;
        };
        let frames = chunk.frames.saturating_sub(skip);
        let (records, audio) = measure(chunk, frames, opened);
        self.count(generation, records, audio);
        self.give(Effect::Lane(Record::Frames {
            generation,
            message,
            skip,
        }));
        let open = self.state.unreturned.open.as_ref();
        if open.is_some_and(|open| open.audio >= STRETCH) {
            self.close_stretch();
        }
    }

    /// Everything of `generation` has been pushed.
    pub(super) fn finish_part(&mut self, generation: OutputGeneration) {
        self.push(generation, Record::Finish { generation });
        self.close_stretch();
    }

    fn count(&mut self, generation: OutputGeneration, records: u32, audio: Duration) {
        let open = self.state.unreturned.open.get_or_insert(Stretch {
            generation,
            records: 0,
            audio: Duration::ZERO,
        });
        open.records = open.records.saturating_add(records);
        open.audio = open.audio.saturating_add(audio);
    }

    /// Asks back the stretch that is open, if one is.
    pub(super) fn close_stretch(&mut self) {
        let unreturned = &mut self.state.unreturned;
        let Some(mut stretch) = unreturned.open.take() else {
            return;
        };
        stretch.records = stretch.records.saturating_add(1);
        let number = unreturned.next;
        unreturned.next = RoomNumber(number.0.saturating_add(1));
        let at = self.now;
        unreturned.stretches.insert(number, Closed { stretch, at });
        self.give(Effect::Lane(Record::Room(number)));
    }

    /// Takes what the audio thread did. What it did with a part no longer
    /// held is nothing.
    pub(super) fn take_played(&mut self, played: Played) {
        self.state.unreturned.moved(self.now);
        match played {
            Played::Started {
                generation,
                at,
                clocked,
            } => self.started(generation, at, clocked),
            Played::Heard { generation, at } => {
                if let Some(on) = self.state.holds(generation)
                    && let Some(on) = self.state.handed.get(on)
                {
                    let latency = self.state.latency.heard(on.utterance.id(), at);
                    self.finish_latency(latency);
                }
            }
            Played::Mark {
                generation,
                mark,
                at,
            } => {
                if let Some(on) = self.state.holds(generation)
                    && let Some(on) = self.state.handed.get_mut(on)
                {
                    on.utterance.reached_mark(mark);
                    if let Some(utterance) = on.utterance.id().caller() {
                        self.give(Effect::Core(ToCore::Mark {
                            utterance,
                            mark,
                            reached: at,
                        }));
                    }
                }
            }
            Played::Finished { generation, at } => self.finished(generation, at),
            Played::Room(number) => {
                if self.state.unreturned.stretches.remove(&number).is_none() {
                    log::defect!(
                        Category::Speech,
                        ?number,
                        "a stretch came back that was not out"
                    );
                }
            }
            Played::SoundEnded(sound) => self.give(Effect::Told(sound)),
            Played::Device(device) => self.take_device(device),
        }
    }

    fn started(&mut self, generation: OutputGeneration, at: Time, clocked: bool) {
        let Some(on) = self.state.holds(generation) else {
            return;
        };
        let Some(on) = self.state.handed.get_mut(on) else {
            return;
        };
        if on.utterance.started == Started::Yes {
            return;
        }
        on.utterance.started = Started::Yes;
        let (utterance, trace) = (on.utterance.id(), on.utterance.trace());
        self.give(Effect::Plane(ToPlane::Started {
            utterance,
            trace,
            at,
        }));
        let latency = self.state.latency.started(utterance, clocked, at);
        self.finish_latency(latency);
    }

    /// The part `generation` played to its end: its utterance ends if it was
    /// the last, its last mark told first if playback skipped it. One with
    /// nothing handed on and a rest to come waits at the front of the queue.
    fn finished(&mut self, generation: OutputGeneration, at: Time) {
        // Parts end in order, so it is the first held or none.
        let first = self.state.handed.front();
        if first.is_none_or(|on| on.parts.first().generation != generation) {
            return;
        }
        let Some(mut on) = self.state.handed.pop_front() else {
            return;
        };
        match (on.parts.without_first(), on.rest) {
            (Some(parts), rest) => {
                on.utterance.reached(parts.first().from);
                self.state.handed.push_front(super::HandedOn {
                    utterance: on.utterance,
                    parts,
                    rest,
                });
            }
            (None, Some(rest)) => {
                on.utterance.reached(rest);
                self.state.queue.push_front(on.utterance);
            }
            (None, None) => {
                if let Some(utterance) = on.utterance.id().caller()
                    && let Some(mark) = on.utterance.last_mark_unreached()
                {
                    self.give(Effect::Core(ToCore::Mark {
                        utterance,
                        mark,
                        reached: at,
                    }));
                }
                self.end(on.utterance, UtteranceEnding::Completed, at);
            }
        }
    }

    fn take_device(&mut self, device: DeviceState) {
        match (device, self.state.device) {
            (DeviceState::Opening, Device::Playing(opened)) => {
                self.state.device = Device::Opening(Some(opened));
            }
            // With none, it is told as it plays.
            (DeviceState::Opening, Device::Opening(_) | Device::Absent) => {}
            (DeviceState::Playing(opened), before) => {
                self.state.device = Device::Playing(opened);
                // What was converted for the epoch before cannot play.
                if before
                    .opened()
                    .is_some_and(|before| before.epoch != opened.epoch)
                    && let Some(on) = self.state.handed.front()
                {
                    self.drop_from(on.parts.first().generation);
                }
            }
            (DeviceState::Absent, _) => {
                self.state.device = Device::Absent;
                self.stop(&no_device());
            }
        }
    }

    /// Logs a device that plays and from which nothing has come back for
    /// [`STALLED`], once.
    pub(super) fn judge_stall(&mut self) {
        if self.state.stalled_at().is_some_and(|at| at <= self.now) {
            self.state.unreturned.watch = Watch::Logged;
            log::defect!(
                Category::Audio,
                "speech was given to a playing device and nothing came back of it for {STALLED:?}"
            );
        }
    }

    /// The host's synthesis of `generation` failed: its utterance ends.
    pub(super) fn synthesis_failed(&mut self, generation: OutputGeneration, why: &str) {
        let Some(at) = self.state.holds(generation) else {
            return;
        };
        let Some((utterance, trace)) = self
            .state
            .handed
            .get(at)
            .map(|on| (on.utterance.id(), on.utterance.trace()))
        else {
            return;
        };
        log::under(SpanKind::Synthesis, trace, || {
            log::warning!(Category::Synthesizers, %utterance, why, "synthesis failed");
        });
        self.fail(at, why);
    }
}
