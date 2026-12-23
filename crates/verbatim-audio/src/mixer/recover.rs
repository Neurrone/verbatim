//! The audio thread's recovery path, kept out of the loop's module: opening
//! the device, a stream lost, no device to play on, sounds converted for a
//! device that has just opened, and stopping at shutdown. The one place the
//! device's [`State`] changes. Here the audio thread may log, convert and
//! allocate, since it runs only when the device opens or fails.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use verbatim_log::{self as log, Category};
use verbatim_model::UtteranceEnding;

use super::records::Unplayable;
use super::run::AudioLoop;
use super::state::{Change, DeviceReport, State, Stream, Why};
use super::store::{Kind, MARGIN_MS, SAMPLES};
use super::timed::Timed;
use super::{PUBLISHED_ABSENT, pack_format, record_generation, source_capacity};
use crate::{AudioDevice, AudioError, DeviceFormat, OpenError, OpenOn, Refusal};

/// Whether the mixer can play `format`: a source's capacity of it, with a
/// device period's margin, fits the samples each source reserves.
fn fits(format: DeviceFormat) -> bool {
    let margin = u64::from(format.sample_rate.get())
        .saturating_mul(u64::try_from(MARGIN_MS).unwrap_or(u64::MAX))
        / 1_000;
    source_capacity(format)
        .saturating_add(margin)
        .saturating_mul(u64::from(format.channels.get()))
        <= u64::try_from(SAMPLES).unwrap_or(u64::MAX)
}

/// Opens the device, on `on`.
pub(crate) fn open(audio: &mut AudioLoop, device: &mut Timed, on: OpenOn) {
    match device.open() {
        Ok(format) if fits(format) => opened(audio, device, format, on),
        Ok(format) => {
            device.refuse(Refusal::Format);
            absent(audio, device, Why::TooLarge(format));
        }
        Err(error) => unopened(audio, device, error, on),
    }
    audio.end_pass();
}

/// Opens the device again as it asked, on `on`, an open stream let go first.
pub(crate) fn reopen(audio: &mut AudioLoop, device: &mut Timed, on: OpenOn) {
    if audio.state.playing().is_some() {
        lose(audio, device, "the device asked to be reopened".to_owned());
    }
    open(audio, device, on);
}

/// The stream failed with `error`: another is opened at once, unless this one
/// had played nothing, which counts as an open that failed and waits for a
/// notice or the retry as one does.
pub(crate) fn failed(audio: &mut AudioLoop, device: &mut Timed, error: &AudioError) {
    // Only an open stream is asked anything that can fail.
    let State::Playing(stream) = audio.state else {
        return;
    };
    let unplayed = audio.queue.played == stream.from;
    lose(audio, device, error.to_string());
    if unplayed {
        device.refuse(Refusal::Stream);
        let error = OpenError::Failed(format!("it failed before it had played: {error}"));
        unopened(audio, device, error, stream.on);
        audio.end_pass();
    } else {
        open(audio, device, OpenOn::Evidence);
    }
}

/// Lets go of the open stream, for `why`: what it had queued is discarded,
/// every source rewound to what had played and what is due reported. The
/// sources keep what they hold until the next open says what becomes of it.
fn lose(audio: &mut AudioLoop, device: &mut Timed, why: String) {
    let clocked = device.has_clock();
    device.stop();
    let queue = &mut audio.queue;
    queue.device = queue.device.stopped();
    queue.written = queue.played;
    queue.keep_nothing_for_the_tap();
    let played = queue.played;
    for run in &mut audio.sources {
        run.store.discarded(played, true);
    }
    audio.fire(clocked, Instant::now());
    audio.state = State::Opening {
        held: audio.state.held(),
    };
    changed(audio, device, Change::Opening(why));
}

/// A stream opened in `format`: ready for it, the mix and the tap's pending
/// frames have their room, and the format is published to the producers, each
/// woken. The next pass has the sounds that waited converted ([`convert`]).
fn opened(audio: &mut AudioLoop, device: &mut Timed, format: DeviceFormat, on: OpenOn) {
    let samples = usize::try_from(format.buffer_frames.get())
        .unwrap_or(usize::MAX)
        .saturating_mul(usize::from(format.channels.get()));
    audio.mix.clear();
    audio.mix.reserve(samples);
    audio.queue.keep_nothing_for_the_tap();
    audio.queue.tap_pending.reserve(samples);
    let held = audio.state.held();
    let same = held.is_some_and(|was| {
        (was.sample_rate, was.channels) == (format.sample_rate, format.channels)
    });
    if !same {
        if held.is_some() {
            // The frames converted for the old format cannot play in this
            // one, so every utterance not yet ended fails.
            for run in &mut audio.sources {
                run.store
                    .end_all(|| Kind::Unplayable(Unplayable::FormatChanged));
            }
        }
        // Modular: records name only the generation's low bits. Raised too
        // when no device had opened or none could play, so that frames
        // converted before then, still in a lane, never play in this stream.
        audio.generation = record_generation(audio.generation.wrapping_add(1));
        for run in &mut audio.sources {
            run.store.set_channels(usize::from(format.channels.get()));
        }
    }
    audio.state = State::Playing(Stream {
        format,
        from: audio.queue.played,
        on,
    });
    // The buffer first: a producer that reads the format has it.
    audio
        .shared
        .buffer_frames
        .store(format.buffer_frames.get(), Ordering::Release);
    audio
        .shared
        .format
        .store(pack_format(audio.generation, format), Ordering::Release);
    changed(audio, device, Change::Playing(format));
    audio.fire(device.has_clock(), Instant::now());
    tell_producers(audio);
}

/// An open failed with `error`. While the device was opening, and this was not
/// yet the retry, what is held waits for that; else nothing can play.
fn unopened(audio: &mut AudioLoop, device: &mut Timed, error: OpenError, on: OpenOn) {
    match (error, &audio.state, on) {
        (OpenError::NoDevice(error), _, _) => absent(audio, device, Why::NoDevice(error)),
        (OpenError::Failed(error), State::Opening { .. }, OpenOn::Evidence) => {
            device.report(DeviceReport::OpenFailed(error));
        }
        (OpenError::Failed(error), _, _) => absent(audio, device, Why::Failed(error)),
    }
}

/// Nothing can play, for `why`: all that is held ends failed, now, so that
/// none of it plays when a device opens later, and every producer waiting for
/// the device or for room is woken to find so.
fn absent(audio: &mut AudioLoop, device: &mut Timed, why: Why) {
    if let State::Absent(was) = &audio.state
        && *was == why
    {
        return;
    }
    audio.state = State::Absent(why.clone());
    audio
        .shared
        .format
        .store(PUBLISHED_ABSENT, Ordering::Release);
    changed(audio, device, Change::Absent(why));
    audio.fail_all();
    audio.fire(false, Instant::now());
    tell_producers(audio);
}

/// Has the delivery thread log `change`, and writes it to the recording.
fn changed(audio: &mut AudioLoop, device: &mut Timed, change: Change) {
    if let Some(passes) = audio.passes.as_mut() {
        passes.device(Instant::now(), change.clone());
    }
    device.report(DeviceReport::Changed(change));
}

/// Tells each producer how many of its frames have been let go of, and wakes
/// it, whatever it waits for.
fn tell_producers(audio: &mut AudioLoop) {
    for run in &mut audio.sources {
        let released = run.store.take_release_count();
        run.control.released.store(released, Ordering::Release);
        run.control.room.set();
    }
}

/// Converts the sounds asked for before a device had opened, for the open
/// stream's format, each on the one thread that knows both; with no open
/// stream they go on waiting.
pub(crate) fn convert(audio: &mut AudioLoop) {
    let Some(format) = audio.state.playing() else {
        return;
    };
    let generation = audio.generation;
    for run in &mut audio.sources {
        for error in run.store.convert(format, generation) {
            log::warning!(
                Category::Audio,
                %error,
                "a sound that waited for the audio device cannot be converted to its format; it is not played"
            );
        }
    }
}

/// Waits on the device, for at most `timeout`. A failed wait, which only an
/// event handle that is not live causes, is a defect that would leave Verbatim
/// silent, so it panics: Core ends, and is started again.
#[expect(
    clippy::panic,
    reason = "a panic on the audio thread is what has Core started again"
)]
pub(crate) fn wait(device: &mut Timed, timeout: Duration) {
    if let Err(error) = device.wait(timeout) {
        panic!("the audio thread's wait failed: {error}");
    }
}

/// Stops at shutdown: the device stops, every utterance still registered
/// ends cancelled, and every ending and every voice leaves through the
/// outbound ring, waiting on the device between tries while the delivery
/// thread makes room. Every producer waiting for room is woken, to find the
/// mixer stopped.
pub(crate) fn shut_down(audio: &mut AudioLoop, device: &mut Timed) {
    device.stop();
    audio.queue.device = audio.queue.device.stopped();
    for run in &mut audio.sources {
        run.store
            .end_all(|| Kind::Ended(UtteranceEnding::Cancelled));
    }
    loop {
        audio.fire(device.has_clock(), Instant::now());
        audio.end_pass();
        let done = audio
            .sources
            .iter()
            .all(|run| run.store.nothing_retired() && !run.store.events_pending());
        if done {
            break;
        }
        // The delivery thread wakes it once it has taken half the ring.
        wait(device, Duration::MAX);
    }
    for run in &audio.sources {
        run.control.room.set();
    }
    audio.delivery.set();
}
