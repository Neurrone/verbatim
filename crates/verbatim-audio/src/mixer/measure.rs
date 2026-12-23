//! The audio pass's cost at its worst, measured against the device period
//! it must fit: run with
//! `cargo test -p verbatim-audio --release --lib -- --ignored --nocapture audio_pass`.
//!
//! The worst case is the largest format the mixer accepts (8 channels at
//! 192 kHz, a 40 ms device queue) with the speech source full: every pass
//! drains a lane holding as many frames as the source has room for, copies
//! them into the store, and mixes and writes a whole device queue, since
//! the device here plays everything between passes. The same is measured at an
//! ordinary format, and each with no tap, and with the sound file's off and on.

use std::num::{NonZeroU16, NonZeroU32, NonZeroU64};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rtrb::RingBuffer;
use verbatim_model::{Origin, Tenths, TraceId, UtteranceId};

use super::builder::audio_loop;
use super::run::Pass;
use super::timed::{REPORTS, Timed};
use super::{MixerBuilder, OUTBOUND, recover, source_capacity};
use crate::{
    AudioDevice, AudioError, DeviceEvents, DeviceFormat, OpenError, OpenOn, Refusal, SilentWake,
};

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

/// An ordinary device's format, with a 10 ms queue.
const ORDINARY: DeviceFormat = DeviceFormat {
    sample_rate: NonZeroU32::new(48_000).unwrap(),
    channels: NonZeroU16::new(2).unwrap(),
    buffer_frames: NonZeroU32::new(480).unwrap(),
};

/// Whether the mixer has the tap that records to a sound file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sound {
    NoTap,
    Off,
    On,
}

/// A device that has played everything written by each pass's start.
struct Drained(DeviceFormat);

impl AudioDevice for Drained {
    fn open(&mut self, _on: OpenOn) -> Result<DeviceFormat, OpenError> {
        Ok(self.0)
    }

    fn refuse(&mut self, _refusal: Refusal) {}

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
    for format in [WORST, ORDINARY] {
        for sound in [Sound::NoTap, Sound::Off, Sound::On] {
            fits(format, sound);
        }
    }
}

fn fits(format: DeviceFormat, sound: Sound) {
    let events = SilentWake::default();
    let mut builder =
        MixerBuilder::new(Box::new(events.clone()), move || Box::new(Drained(format)));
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
    let mut audio = audio_loop(&shared, sources, out, &delivery, tap);
    let (reports, _reported) = RingBuffer::new(REPORTS);
    let mut device = Timed::new(Box::new(Drained(format)), reports, delivery);
    recover::open(&mut audio, &mut device, OpenOn::Evidence);
    if let Some(recorder) = recorder.as_ref().filter(|_| sound == Sound::On) {
        recorder.start(folder.join("speech.wav"));
    }

    let pcm = format.pcm();
    let capacity = source_capacity(format);
    let channels = usize::from(format.channels.get());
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
        (PASSES + 1) * u64::from(format.buffer_frames.get())
    );

    times.sort_unstable();
    let median = times[times.len() / 2];
    let p99 = times[times.len() * 99 / 100];
    let worst = times[times.len() - 1];
    println!(
        "audio pass at {} Hz, {channels} channels, sound file {sound:?}, {PASSES} passes: median {median:?}, p99 {p99:?}, maximum {worst:?}",
        format.sample_rate
    );
    assert!(
        worst <= BUDGET,
        "the audio pass took {} ms at its slowest, past the {} ms budget",
        Tenths::of(worst),
        Tenths::of(BUDGET)
    );
}
