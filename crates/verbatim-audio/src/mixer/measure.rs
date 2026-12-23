//! The audio pass's cost at its worst, measured against the device period
//! it must fit: run with
//! `cargo test -p verbatim-audio --release --lib -- --ignored --nocapture audio_pass`.
//!
//! The worst case is the mixer's one format ([`MIX`]) on a 40 ms device queue
//! with the speech source full: every pass
//! drains a lane holding as many frames as the source has room for, copies
//! them into the store, and mixes and writes a whole device queue, since
//! the device here plays everything between passes. It is measured with no
//! tap, and with the sound file's off and on. A pass that a cut has empty the
//! reducer's full ring is measured beside it.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rtrb::RingBuffer;
use verbatim_model::{Origin, Tenths, TraceId, UtteranceId};

use super::builder::audio_loop;
use super::records::Outbound;
use super::run::Pass;
use super::timed::{REPORTS, Timed};
use super::{
    MixerBuilder, OUTBOUND, OutputGeneration, Played, RING, RoomNumber, recover, source_capacity,
};
use crate::{AudioDevice, AudioError, DeviceEvents, MIX, SilentWake};

/// The trace of every utterance here: no test reads it.
const TRACE: TraceId = TraceId::new(Origin::Core(NonZeroU32::MIN), NonZeroU64::MIN);

/// The device's queue: 40 ms.
const BUFFER: NonZeroU32 = NonZeroU32::new(1_920).unwrap();

/// What a pass must fit: one device period of 10 ms, the period the
/// store's margin is sized for (`store::RESERVE_MS`).
const BUDGET: Duration = Duration::from_millis(10);

/// Passes measured, after one that fills the source from empty.
const PASSES: u64 = 400;

/// Whether the mixer has the tap that records to a sound file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sound {
    NoTap,
    Off,
    On,
}

/// A device that has played everything written by each pass's start.
struct Drained;

impl AudioDevice for Drained {
    fn open(&mut self) -> Result<NonZeroU32, AudioError> {
        Ok(BUFFER)
    }

    fn queued_frames(&mut self) -> Result<u32, AudioError> {
        Ok(0)
    }

    fn write(&mut self, _samples: &[f32]) -> Result<(), AudioError> {
        Ok(())
    }

    fn start(&mut self) -> Result<(), AudioError> {
        Ok(())
    }

    fn stop(&mut self) {}

    fn wait(&mut self, _timeout: Duration) -> Result<(), AudioError> {
        Ok(())
    }
}

#[test]
#[ignore = "a measurement: run in release, as the module says"]
fn the_audio_pass_fits_a_device_period_at_its_worst() {
    for sound in [Sound::NoTap, Sound::Off, Sound::On] {
        fits(sound);
    }
    a_cut_fits();
}

fn fits(sound: Sound) {
    let events = SilentWake::default();
    let mut builder = MixerBuilder::new(Box::new(events.clone()), MIX, move || Box::new(Drained));
    let speech = builder.source(Arc::new(|_, _| {})).expect("a source");
    let mut lane = builder.speech_lane(speech);
    let folder = verbatim_test_temp::TempFolder::new("audio-measure");
    let recorder = (sound != Sound::NoTap).then(|| builder.record_sound(|_| 7).expect("a tap"));
    let (out, mut ring) = RingBuffer::new(OUTBOUND);
    let delivery = events.signal().expect("an event");
    let MixerBuilder {
        shared,
        sources,
        tap,
        ..
    } = builder;
    let (mut audio, _listeners) = audio_loop(&shared, sources, out, &delivery, tap);
    let (reports, _reported) = RingBuffer::new(REPORTS);
    let mut device = Timed::new(Box::new(Drained), reports, delivery);
    recover::open(&mut audio, &mut device);
    if let Some(recorder) = recorder.as_ref().filter(|_| sound == Sound::On) {
        recorder.start(folder.join("speech.wav"));
    }

    let capacity = source_capacity(MIX);
    let channels = usize::from(MIX.channels.get());
    let full = vec![1_000_i16; usize::try_from(capacity).unwrap() * channels];
    let mut times = Vec::with_capacity(usize::try_from(PASSES).unwrap());
    for id in 0..=PASSES {
        let utterance = UtteranceId(id);
        lane.register(utterance, TRACE, 0);
        let released = lane
            .lane
            .source
            .released
            .load(std::sync::atomic::Ordering::Acquire);
        let room = capacity - (lane.pushed - released);
        let samples = usize::try_from(room).unwrap() * channels;
        assert!(lane.write(utterance, MIX, &full[..samples]).is_continue());
        lane.finish(utterance);

        let at = Instant::now();
        let pass = audio.pass(&mut device);
        let took = at.elapsed();
        assert!(matches!(pass, Pass::Wait(_)), "the pass ends in a wait");
        if id > 0 {
            times.push(took);
        }
        while ring.pop().is_ok() {}
    }
    // Every pass mixed and wrote a whole device queue.
    assert_eq!(audio.queue.written, (PASSES + 1) * u64::from(BUFFER.get()));

    let what = format!("{channels} channels, sound file {sound:?}");
    judge(&what, times);
}

/// The reducer's ring full of thirty-two parts, cut once the source holds all it
/// can of them: the pass drops that, takes every record left and gives back every
/// room.
fn a_cut_fits() {
    const PARTS: u32 = 32;
    let events = SilentWake::default();
    let mut builder = MixerBuilder::new(Box::new(events.clone()), MIX, move || Box::new(Drained));
    let (mut lane, control) = builder.parts(Box::new(|_| {})).expect("a source");
    let (out, mut ring) = RingBuffer::new(OUTBOUND);
    let delivery = events.signal().expect("an event");
    let MixerBuilder {
        shared,
        sources,
        tap,
        ..
    } = builder;
    let (mut audio, _listeners) = audio_loop(&shared, sources, out, &delivery, tap);
    let (reports, _reported) = RingBuffer::new(REPORTS);
    let mut device = Timed::new(Box::new(Drained), reports, delivery);
    recover::open(&mut audio, &mut device);

    // A record's worth of audio.
    let block = [1_000_i16; 480];
    let mut next = OutputGeneration(0);
    let mut times = Vec::new();
    for _ in 0..PASSES {
        let mut rooms = 0;
        for _ in 0..PARTS {
            lane.register(next).expect("room");
            for _ in 0..(RING / PARTS - 2) / 2 {
                lane.frames(next, MIX, &block).expect("room");
                lane.room(RoomNumber(0)).expect("room");
                rooms += 1;
            }
            next = next.next();
        }
        // The source takes what it can; the rest stands in the ring.
        assert!(matches!(audio.pass(&mut device), Pass::Wait(_)));
        control.lowest(next);
        let at = Instant::now();
        let pass = audio.pass(&mut device);
        times.push(at.elapsed());
        assert!(matches!(pass, Pass::Wait(_)), "the pass ends in a wait");
        let mut back = 0;
        while let Ok(sent) = ring.pop() {
            back += u32::from(matches!(
                sent,
                Outbound::Played {
                    played: Played::Room(_),
                    ..
                }
            ));
        }
        assert_eq!(back, rooms, "every room is back after the pass");
    }
    judge("a full ring cut", times);
}

/// Prints `times`, those of the passes of `what`, and fails past the budget.
fn judge(what: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let median = times[times.len() / 2];
    let p99 = times[times.len() * 99 / 100];
    let worst = times[times.len() - 1];
    println!(
        "audio pass at {} Hz, {what}, {PASSES} passes: median {median:?}, p99 {p99:?}, maximum {worst:?}",
        MIX.sample_rate
    );
    assert!(
        worst <= BUDGET,
        "the audio pass took {} ms at its slowest, past the {} ms budget",
        Tenths::of(worst),
        Tenths::of(BUDGET)
    );
}
