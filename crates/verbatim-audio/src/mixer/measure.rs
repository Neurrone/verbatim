//! The audio pass's cost at its worst, measured against the device period
//! it must fit: run with
//! `cargo test -p verbatim-audio --release --lib -- --ignored --nocapture audio_pass`.
//!
//! The worst case is the largest format the mixer accepts (8 channels at
//! 192 kHz, a 40 ms device queue) with the speech source full: every pass
//! drains a lane holding as many frames as the source has room for, copies
//! them into the store, and mixes and writes a whole device queue, since
//! the device here plays everything between passes.

use std::num::{NonZeroU16, NonZeroU32, NonZeroU64};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rtrb::RingBuffer;
use verbatim_model::{Origin, Tenths, TraceId, UtteranceId};

use super::builder::audio_loop;
use super::run::Pass;
use super::{MixerBuilder, OUTBOUND, recover, source_capacity};
use crate::fallback::Fallback;
use crate::{AudioDevice, AudioError, DeviceEvents, DeviceFormat, SilentWake};

/// The trace of every utterance here: no test reads it.
const TRACE: TraceId = TraceId::new(Origin::Core(NonZeroU32::MIN), NonZeroU64::MIN);

/// The largest format the mixer accepts, with a 40 ms queue.
const WORST: DeviceFormat = DeviceFormat {
    sample_rate: NonZeroU32::new(192_000).unwrap(),
    channels: NonZeroU16::new(8).unwrap(),
    buffer_frames: NonZeroU32::new(7_680).unwrap(),
};

/// What a pass must fit: one device period of 10 ms, the period the
/// store's margin is sized for (`store::MARGIN_MS`).
const BUDGET: Duration = Duration::from_millis(10);

/// Passes measured, after one that fills the source from empty.
const PASSES: u64 = 400;

/// A device that has played everything written by each pass's start.
struct Drained;

impl AudioDevice for Drained {
    fn open(&mut self) -> Result<DeviceFormat, AudioError> {
        Ok(WORST)
    }

    fn refuse(&mut self) {}

    fn open_failed(&self) -> bool {
        false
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
    let events = SilentWake::default();
    let mut builder = MixerBuilder::new(Box::new(events.clone()), || Box::new(Drained));
    let speech = builder.source(Arc::new(|_, _| {})).expect("a source");
    let mut lane = builder.speech_lane(speech);
    let (out, mut ring) = RingBuffer::new(OUTBOUND);
    let delivery = events.signal().expect("an event");
    let tap_signal = events.signal().expect("an event");
    let MixerBuilder {
        shared, sources, ..
    } = builder;
    let mut audio = audio_loop(&shared, sources, out, &delivery, None);
    let mut device = Fallback::new(Box::new(Drained));
    recover::open(&mut audio, &mut device, &tap_signal);

    let pcm = WORST.pcm();
    let capacity = source_capacity(WORST);
    let channels = usize::from(WORST.channels.get());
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
        assert!(lane.write(utterance, pcm, &full[..samples]).is_continue());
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
    assert_eq!(
        audio.queue.written,
        (PASSES + 1) * u64::from(WORST.buffer_frames.get())
    );

    times.sort_unstable();
    let median = times[times.len() / 2];
    let p99 = times[times.len() * 99 / 100];
    let worst = times[times.len() - 1];
    println!(
        "audio pass at its worst, {PASSES} passes: median {} ms, p99 {} ms, maximum {} ms",
        Tenths::of(median),
        Tenths::of(p99),
        Tenths::of(worst)
    );
    assert!(
        worst <= BUDGET,
        "the audio pass took {} ms at its slowest, past the {} ms budget",
        Tenths::of(worst),
        Tenths::of(BUDGET)
    );
}
