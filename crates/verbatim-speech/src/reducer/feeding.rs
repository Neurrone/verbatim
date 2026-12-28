//! What goes to the audio thread and what comes back: the records pushed,
//! how much of them has not come back, and a loss.

use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use verbatim_audio::{MIX, OutputGeneration, RING, RoomNumber, records_of};
use verbatim_log::{self as log, Category, SpanKind};
use verbatim_model::{UtteranceEnding, UtteranceId};
use verbatim_protocol::peer::Time;
use verbatim_protocol::speech::SpeechProgress;

use super::handing::Rest;
use super::messages::{Chunk, Effect, Played, Record, ToPlane};
use super::utterance::Started;
use super::{Pause, State, Step, after, no_device};

/// The records one read of a host may bring, with those of the parts handed
/// on beside it: 280 ms of audio is 56, where a host writes 60 ms or 1,102 frames
/// at a time.
pub const LARGEST_READ: u32 = 256;

/// How much live audio may not have come back while a host is read on: a
/// starting value (Claude, 2026-12-23).
const AHEAD: Duration = Duration::from_secs(1);

/// How much of a part's audio is asked back at once.
const STRETCH: Duration = Duration::from_millis(250);

/// How long nothing may come back of the device before it is
/// logged (Claude, 2026-12-23).
const STALLED: Duration = Duration::from_secs(5);

/// What was pushed and has not come back: one count over all parts, never
/// reset.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Unreturned {
    /// Closed by the record each is keyed by.
    stretches: BTreeMap<RoomNumber, Closed>,
    /// Not closed yet: of the part being synthesized.
    open: Option<Stretch>,
    next: RoomNumber,
    /// The last part whose start was told: parts start in order.
    begun: Option<OutputGeneration>,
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
            begun: None,
            watch: Watch::Since(Time(0)),
        }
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

    /// Whether a pause holds what is held: words have begun since the last cut,
    /// which raises the lowest live generation past all that had. NVDA's stream
    /// runs from then on, between utterances too
    /// (`nvda/nvdaHelper/local/wasapi.cpp` 650 to 659). A second drop behind what
    /// is about to begin, after one behind the part that just ended, raises it
    /// with no cut, so a pause between those two does nothing.
    pub(super) fn can_pause(&self) -> bool {
        (self.waits() || !self.handed.is_empty()) && self.unreturned.begun >= Some(self.lowest)
    }

    /// Whether a part may be handed on: a read in flight, issued while
    /// [`has_room`](Self::has_room) held, still fits beside it.
    pub(super) fn fits_part(&self) -> bool {
        let kept = LARGEST_READ.saturating_mul(2);
        self.unreturned.records().saturating_add(kept) <= RING
    }

    /// When the device is judged to have stalled: something live, or
    /// anything at all where what waits is held back for it, has not come back.
    /// A sound alone in its part comes back only as it ends, so once such a part has
    /// begun it is not judged, nor is what has no audio behind it, which waits
    /// for that end. Audio behind it is, since it is mixed over the sound at once.
    pub(super) fn stalled_at(&self) -> Option<Time> {
        let (Pause::Off, Watch::Since(moved)) = (self.pause, self.unreturned.watch) else {
            return None;
        };
        let held_back = self.waits() && !self.fits_part();
        let begun = self.unreturned.begun;
        let mut behind_sound = false;
        let mut closed = self.unreturned.stretches.values();
        let oldest = closed.find(|closed| {
            let Stretch {
                generation, audio, ..
            } = closed.stretch;
            if !self.is_live(generation) {
                return held_back;
            }
            behind_sound = audio.is_zero() && (behind_sound || begun >= Some(generation));
            !behind_sound
        })?;
        Some(after(oldest.at.max(moved), STALLED))
    }
}

/// How many records `chunk`'s `frames` frames are once converted to
/// [`MIX`], one more than they fill, and how long they play. A converter
/// holds some frames back until a later chunk or the part's end, so a chunk
/// can bring a few records more than its own count. Over a part the count is
/// never too low, and [`LARGEST_READ`] leaves room for the few.
fn measure(chunk: Chunk, frames: u32) -> (u32, Duration) {
    let rate = NonZeroU64::from(chunk.sample_rate);
    let converted = u64::from(frames)
        .saturating_mul(u64::from(MIX.sample_rate.get()))
        .div_ceil(rate.get());
    let records = records_of(converted).saturating_add(1);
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
        (generation, utterance): (OutputGeneration, Option<UtteranceId>),
        message: usize,
        chunk: Chunk,
        skip: u32,
    ) {
        let frames = chunk.frames.saturating_sub(skip);
        let (records, audio) = measure(chunk, frames);
        self.count(generation, records, audio);
        self.give(Effect::Lane(Record::Frames {
            generation,
            message,
            skip,
            utterance,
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
                        self.give(Effect::spoke(SpeechProgress::Mark {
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
            Played::Lost { through } => self.lost(through),
        }
    }

    fn started(&mut self, generation: OutputGeneration, at: Time, clocked: bool) {
        self.state.unreturned.begun = Some(generation);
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
        // The record the start finishes goes ahead of it, as at an end.
        let latency = self.state.latency.started(utterance, clocked, at);
        self.finish_latency(latency);
        self.give(Effect::Plane(ToPlane::Started {
            utterance,
            trace,
            at,
        }));
    }

    /// The part `generation` played to its end: its utterance ends if it was
    /// the last, and its last mark is told first if playback skipped it or its
    /// synthesis failed before it, as NVDA handles an index that was skipped
    /// (`nvda/source/speech/manager.py` 670 to 715). One with nothing handed on
    /// and a rest to come waits at the front of the queue.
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
            (None, Rest::From(rest)) => {
                on.utterance.reached(rest);
                self.state.queue.push_front(on.utterance);
            }
            (None, rest @ (Rest::Nothing | Rest::Failed(_))) => {
                let ending = match rest {
                    Rest::Failed(why) => UtteranceEnding::Failed(why),
                    Rest::From(_) | Rest::Nothing => UtteranceEnding::Completed,
                };
                if let Some(utterance) = on.utterance.id().caller()
                    && let Some(mark) = on.utterance.last_mark_unreached()
                {
                    self.give(Effect::spoke(SpeechProgress::Mark {
                        utterance,
                        mark,
                        reached: at,
                    }));
                }
                self.end(on.utterance, ending, at);
            }
        }
    }

    /// The audio thread could open no stream, or was given another output device, and
    /// lost all up to `through`:
    /// everything held ends with it, unless the first part held is later, since a
    /// key or a drop has then let go of what was lost. An earlier end of that part
    /// would have come first, so it was lost with the rest.
    fn lost(&mut self, through: OutputGeneration) {
        let first = self.state.handed.front();
        if first.is_some_and(|on| on.parts.first().generation <= through) {
            self.stop(&no_device());
        }
    }

    /// Logs a device from which nothing has come back for
    /// [`STALLED`], once.
    pub(super) fn judge_stall(&mut self) {
        if self.state.stalled_at().is_some_and(|at| at <= self.now) {
            self.state.unreturned.watch = Watch::Logged;
            log::defect!(
                Category::Audio,
                "speech was given to the audio device and nothing came back of it for {STALLED:?}"
            );
        }
    }

    /// The host's synthesis of `generation` failed, or the host ended at it:
    /// what it gave plays, and the rest of the utterance is not said.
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
        self.finish_part(generation);
    }
}
