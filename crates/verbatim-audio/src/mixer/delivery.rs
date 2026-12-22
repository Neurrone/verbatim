//! The delivery thread: it takes the audio thread's records from the outbound ring,
//! runs each source's playback listener with the time the audio thread
//! read, logs the underrun warning, and frees what the audio thread is done
//! with, so that none of this runs on the audio thread.

use rtrb::Consumer;
use verbatim_log::{self as log, Category};

use verbatim_model::UtteranceEnding;

use super::passes::PassWriter;
use super::records::Outbound;
use super::{FORMAT_CHANGED, PlaybackListener};
use crate::{PlaybackEvent, Signal, Waker};

/// Runs the delivery thread until the audio thread has stopped and every
/// record has been taken, the passes' included, or its wait fails. After a drain that took at
/// least half the ring it wakes the audio thread, so events held back for
/// room go out without waiting for its next period: the audio thread
/// holds events back only when it finds the ring full, and the drain that
/// empties a full ring takes all of it. A failed wait, which only an event
/// handle that is not live causes, is logged as a defect and ends
/// delivery, rather than spinning: no listener hears of playback again.
pub(crate) fn run(
    mut ring: Consumer<Outbound>,
    listeners: &[PlaybackListener],
    signal: &dyn Signal,
    audio: &Waker,
    mut passes: Option<PassWriter>,
) {
    let capacity = ring.buffer().capacity();
    loop {
        if let Some(passes) = passes.as_mut() {
            passes.drain();
        }
        let mut took: usize = 0;
        while let Ok(record) = ring.pop() {
            deliver(record, listeners);
            took = took.saturating_add(1);
        }
        if took >= capacity / 2 {
            audio();
        }
        // The audio thread drops its ends before it sets this thread's
        // event, so a wake that finds the passes' end still there is
        // followed by another.
        if ring.is_abandoned() && ring.is_empty() && passes.as_mut().is_none_or(PassWriter::end) {
            return;
        }
        if let Err(error) = signal.wait() {
            log::defect!(Category::Audio, %error,
                "the audio delivery thread's wait failed; playback events are no longer delivered");
            return;
        }
    }
}

fn deliver(record: Outbound, listeners: &[PlaybackListener]) {
    match record {
        Outbound::Event { source, event, at } => {
            if let Some(listener) = listeners.get(source) {
                listener(event, at);
            }
        }
        Outbound::FormatChanged {
            source,
            utterance,
            trace_id,
            at,
        } => {
            if let Some(listener) = listeners.get(source) {
                let ending = UtteranceEnding::Failed(FORMAT_CHANGED.to_owned());
                let event = PlaybackEvent::Ended {
                    utterance,
                    trace_id,
                    ending,
                };
                listener(event, at);
            }
        }
        Outbound::Underrun(underruns) => log::warning!(
            Category::Audio,
            underruns,
            "the device ran dry in the middle of an utterance: an audible gap"
        ),
        // Freed here, off the audio thread.
        Outbound::Frames(frames) => drop(frames),
        Outbound::Reason(reason) => drop(reason),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use rtrb::RingBuffer;

    use super::*;
    use crate::AudioError;

    /// An event whose wait fails, and fails the test if waited on again.
    #[derive(Default)]
    struct Failing(AtomicU32);

    impl Signal for Failing {
        fn set(&self) {}

        fn wait(&self) -> Result<(), AudioError> {
            let waits = self.0.fetch_add(1, Ordering::Relaxed);
            assert_eq!(
                waits, 0,
                "the delivery thread waited again after a failed wait"
            );
            Err(AudioError::Device("the wait failed".to_owned()))
        }
    }

    /// A failed wait ends delivery, its audio thread still running, rather
    /// than spinning on the wait.
    #[test]
    fn a_failed_wait_ends_delivery() {
        let (_audio, ring) = RingBuffer::<Outbound>::new(4);
        let signal = Failing::default();
        let waker: Waker = Arc::new(|| {});
        run(ring, &[], &signal, &waker, None);
        assert_eq!(signal.0.load(Ordering::Relaxed), 1);
    }
}
