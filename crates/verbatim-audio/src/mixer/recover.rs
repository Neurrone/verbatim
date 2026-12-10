//! The audio thread's recovery path, kept out of the loop's module: opening
//! the device, reopening it after an error or a request, and stopping at
//! shutdown. Here the audio thread may log and allocate, since it runs only
//! when the device opens or fails (`books/dev/src/explanation/design/ownership.md`).

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use tracing::warn;
use verbatim_model::UtteranceEnding;

use super::run::AudioLoop;
use super::store::{MARGIN_MS, SAMPLES};
use super::{FORMAT_CHANGED, pack_format, record_generation, source_capacity};
use crate::fallback::Fallback;
use crate::{AudioDevice, AudioError, DeviceFormat, Signal};

/// Whether the mixer can play `format`: a source's capacity of it, with a
/// device period's margin, fits the samples each source reserves. A
/// format that does not is played as silence until the device reopens.
fn fits(format: DeviceFormat) -> bool {
    let margin = u64::from(format.sample_rate.get())
        .saturating_mul(u64::try_from(MARGIN_MS).unwrap_or(u64::MAX))
        / 1_000;
    source_capacity(format)
        .saturating_add(margin)
        .saturating_mul(u64::from(format.channels.get()))
        <= u64::try_from(SAMPLES).unwrap_or(u64::MAX)
}

/// Opens the device, or real-time silence in its place, and makes ready
/// for its format: the mix and the tap's pending frames get their room,
/// the tap is told, and the format is published.
pub(crate) fn open(audio: &mut AudioLoop, device: &mut Fallback, tap_signal: &Arc<dyn Signal>) {
    let (format, how) = device.open_or_silence(fits);
    if let Some(passes) = audio.passes.as_mut() {
        passes.opened(format, how);
    }
    let samples = usize::try_from(format.buffer_frames.get())
        .unwrap_or(usize::MAX)
        .saturating_mul(usize::from(format.channels.get()));
    audio.mix.clear();
    audio.mix.reserve(samples);
    audio.queue.tap_pending.clear();
    audio.queue.tap_pending.reserve(samples);
    if let Some(tap) = audio.tap.as_mut() {
        tap.opened(format, tap_signal);
    }
    let changed = match audio.format {
        // The first open: nothing was converted for another format.
        None => true,
        Some(was) if (was.sample_rate, was.channels) == (format.sample_rate, format.channels) => {
            false
        }
        Some(_) => {
            // A device that comes back in a different format cannot play
            // the frames already converted for the old one, so every
            // utterance not yet ended fails.
            let ending = UtteranceEnding::Failed(FORMAT_CHANGED.to_owned());
            for run in &mut audio.sources {
                run.store.end_all(&ending);
            }
            true
        }
    };
    if changed {
        // Modular: records name only the generation's low bits.
        audio.generation = record_generation(audio.generation.wrapping_add(1));
        for run in &mut audio.sources {
            run.store.set_channels(usize::from(format.channels.get()));
        }
    }
    audio.format = Some(format);
    audio
        .shared
        .format
        .store(pack_format(audio.generation, format), Ordering::Release);
    audio
        .shared
        .buffer_frames
        .store(format.buffer_frames.get(), Ordering::Release);
}

/// Recovers from a device error, or a request to reopen when `error` is
/// `None`: discards what was queued, rewinds every source to what had
/// played, reports what is due, and opens the device again. Every producer
/// waiting for room is woken, since a format change frees it all.
pub(crate) fn recover(
    audio: &mut AudioLoop,
    device: &mut Fallback,
    tap_signal: &Arc<dyn Signal>,
    error: Option<AudioError>,
) {
    let error =
        error.unwrap_or_else(|| AudioError::Device("the device asked to be reopened".to_owned()));
    warn!(target: "verbatim::audio", %error, "reopening the audio device");
    device.stop();
    let queue = &mut audio.queue;
    queue.device = queue.device.stopped();
    queue.written = queue.played;
    queue.tap_pending.clear();
    let played = queue.played;
    for run in &mut audio.sources {
        run.store.discarded(played, true);
    }
    audio.fire(device.has_clock(), Instant::now());
    open(audio, device, tap_signal);
    audio.fire(device.has_clock(), Instant::now());
    for run in &mut audio.sources {
        let released = run.store.take_release_count();
        run.control.released.store(released, Ordering::Release);
        run.control.room.set();
    }
    audio.end_pass();
}

/// Stops at shutdown: the device stops, every utterance still registered
/// ends cancelled, and every ending and every voice leaves through the
/// outbound ring, waiting on the device between tries while the delivery
/// thread makes room. Every producer waiting for room is woken, to find the
/// mixer stopped. A failed wait, a defect logged where the audio thread
/// first met it, stops the tries: the endings the ring had no room for are
/// lost.
pub(crate) fn shut_down(audio: &mut AudioLoop, device: &mut Fallback) {
    device.stop();
    audio.queue.device = audio.queue.device.stopped();
    for run in &mut audio.sources {
        run.store.end_all(&UtteranceEnding::Cancelled);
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
        if let Err(error) = device.wait(Duration::MAX) {
            tracing::error!(target: verbatim_model::DEFECT_TARGET, %error,
                "the audio thread's wait failed while stopping; endings the ring had no room for are lost");
            break;
        }
    }
    for run in &audio.sources {
        run.control.room.set();
    }
    audio.delivery.set();
}
