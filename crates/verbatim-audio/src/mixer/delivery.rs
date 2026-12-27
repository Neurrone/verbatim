//! The delivery thread: it takes the audio thread's records from the outbound ring,
//! runs each source's listener, answers each choice of an output device, logs the underrun
//! warning and what became of the device, and frees
//! what the audio thread is done with, so that none of this runs on the audio thread.

use std::sync::mpsc::Receiver;

use rtrb::Consumer;
use verbatim_log::{self as log, Category};

use verbatim_model::UtteranceEnding;

use super::builder::Listener;
use super::choice::Tried;
use super::passes::PassWriter;
use super::records::{Outbound, SoundEnd};
use super::state::DeviceReport;
use crate::{Signal, SoundEnded, Waker};

/// Runs the delivery thread until the audio thread has stopped and every
/// record has been taken, the passes' and the device's reports included.
/// After a drain that took at
/// least half the ring it wakes the audio thread, so events held back for
/// room go out without waiting for its next period: the audio thread
/// holds events back only when it finds the ring full, and the drain that
/// empties a full ring takes all of it. A failed wait, which only an event
/// handle that is not live causes, is a defect that would leave every
/// part without its end, so it panics: Core ends, and is started again.
#[expect(
    clippy::panic,
    reason = "a panic on the delivery thread is what has Core started again"
)]
pub(crate) fn run(
    (mut ring, mut device, choices): (Consumer<Outbound>, Consumer<DeviceReport>, &Receiver<Tried>),
    listeners: &mut [Listener],
    signal: &dyn Signal,
    audio: &Waker,
    mut passes: Option<PassWriter>,
) {
    let capacity = ring.buffer().capacity();
    loop {
        // Read first: whatever the audio thread sent before it ended is taken
        // below. The mixer sets this thread's event once that thread has gone.
        let over = ring.is_abandoned();
        // Taken first and answered last, so that what became of the device is
        // logged and recorded before anyone is told of it.
        let tried: Vec<Tried> = choices.try_iter().collect();
        while let Ok(report) = device.pop() {
            report.log();
        }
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
        tried.into_iter().for_each(Tried::answer);
        // The mixer sets the event after all the audio thread's ends have gone,
        // so a wake that finds the passes' end still there is followed by
        // another.
        if over && passes.as_mut().is_none_or(PassWriter::end) {
            return;
        }
        if let Err(error) = signal.wait() {
            panic!("the audio delivery thread's wait failed: {error}");
        }
    }
}

fn deliver(record: Outbound, listeners: &mut [Listener]) {
    match record {
        Outbound::Ended { source, sound, how } => {
            if let Some(Listener::Sounds(listener)) = listeners.get_mut(source) {
                let ending = match how {
                    SoundEnd::Completed => UtteranceEnding::Completed,
                    SoundEnd::Cancelled => UtteranceEnding::Cancelled,
                    SoundEnd::Unplayable => {
                        UtteranceEnding::Failed("no audio device can play".to_owned())
                    }
                };
                listener(SoundEnded { sound, ending });
            }
        }
        Outbound::Played { source, played } => {
            if let Some(Listener::Parts(listener)) = listeners.get_mut(source) {
                listener(played);
            }
        }
        Outbound::Underrun(underruns) => log::warning!(
            Category::Audio,
            underruns,
            "the device ran dry in the middle of an utterance: an audible gap"
        ),
        // Freed here, off the audio thread.
        Outbound::Sound(sound) => drop(sound),
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::sync::Arc;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use rtrb::RingBuffer;
    use verbatim_log::LineKind;
    use verbatim_test_log::{kinds, logged};

    use super::*;
    use crate::mixer::state::Change;
    use crate::{AudioError, OpenedOn};

    /// An event whose wait fails.
    struct Failing;

    impl Signal for Failing {
        fn set(&self) {}

        fn wait(&self) -> Result<(), AudioError> {
            Err(AudioError::Device("no live event".to_owned()))
        }
    }

    /// A failed wait panics, its audio thread still running, so that Core is
    /// started again.
    #[test]
    #[should_panic(expected = "the audio delivery thread's wait failed")]
    fn a_failed_delivery_wait_panics() {
        let (_audio, ring) = RingBuffer::<Outbound>::new(4);
        let (_reports, device) = RingBuffer::new(4);
        let waker: Waker = Arc::new(|| {});
        let (_tried, choices) = channel();
        run((ring, device, &choices), &mut [], &Failing, &waker, None);
    }

    /// The device's lines, each logged once, the last sent before the audio
    /// thread ended among them.
    #[test]
    fn what_became_of_the_device_is_logged_once_each() {
        let (audio, ring) = RingBuffer::<Outbound>::new(4);
        let (mut reports, device) = RingBuffer::new(8);
        for report in [
            DeviceReport::Changed(Change::Opened(NonZeroU32::MIN, OpenedOn::Default)),
            DeviceReport::Changed(Change::Closed("unplugged".to_owned())),
            DeviceReport::Changed(Change::Unplayed("invalidated".to_owned())),
            DeviceReport::Stalled {
                call: "open",
                took: Duration::from_millis(51),
            },
            DeviceReport::Lost(2),
            DeviceReport::Changed(Change::NotOpened("in use".to_owned())),
        ] {
            reports.push(report).unwrap();
        }
        drop((reports, audio));
        let waker: Waker = Arc::new(|| {});
        let (_, choices) = channel();
        let taken = (ring, device, &choices);
        let ((), lines) = logged(|| run(taken, &mut [], &Failing, &waker, None));
        assert_eq!(
            kinds(&lines),
            [
                LineKind::Info,
                LineKind::Info,
                LineKind::Warning,
                LineKind::Warning,
                LineKind::Warning,
                LineKind::Warning,
            ]
        );
    }
}
