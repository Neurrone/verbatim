//! The audio thread's recovery path, kept out of the loop's module: a stream
//! opened, lost, or not opened with what was held lost for it, and stopping at
//! shutdown. Here the audio thread may allocate, since it runs only when a
//! stream opens or fails.

use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use verbatim_model::UtteranceEnding;

use super::run::AudioLoop;
use super::state::{Change, DeviceReport, Stream};
use super::store::Kind;
use super::timed::Timed;
use crate::{AudioDevice, AudioError};

/// How long after a stream failed while it played another is opened, unless the
/// default device changes first: NVDA's longest look, half its 400 ms buffer
/// waited for before it asks the device again (`nvda/nvdaHelper/local/wasapi.cpp`,
/// 409 to 415). Windows may tell of a lost device before it has named the next
/// default, and a device reconfigured in place refuses a stream for some 60 ms.
pub(crate) const REOPEN_WAIT: Duration = Duration::from_millis(200);

/// Opens a stream, for what is held now, letting go of an open one first, since
/// the default device has changed. If none opens, all that wants to play is lost,
/// and nothing opens another until something more is given.
pub(crate) fn open(audio: &mut AudioLoop, device: &mut Timed) {
    if audio.stream.buffer().is_some() {
        close(audio, device);
        let why = "the default output device changed".to_owned();
        changed(audio, device, Change::Closed(why));
    }
    match device.open() {
        Ok(buffer) => opened(audio, device, buffer),
        Err(error) => {
            audio.stream = Stream::Closed;
            changed(audio, device, Change::NotOpened(error.to_string()));
            lose(audio, device);
        }
    }
    audio.end_pass();
}

/// The open stream failed with `error`. One that had not played was the one try.
/// After one that was playing, another is opened once its wait is over
/// ([`Stream::Reopening`]); after one that was not, which may have failed long
/// before, as soon as something wants to play.
pub(crate) fn failed(audio: &mut AudioLoop, device: &mut Timed, error: &AudioError) {
    let was = audio.stream;
    let playing = audio.queue.device.running();
    close(audio, device);
    let why = error.to_string();
    match was {
        // Only an open stream is asked anything that can fail.
        Stream::Closed | Stream::Reopening { .. } => {}
        Stream::Fresh(_) => {
            changed(audio, device, Change::Unplayed(why));
            lose(audio, device);
        }
        Stream::Used(_) => {
            if playing && let Some(due) = Instant::now().checked_add(REOPEN_WAIT) {
                audio.stream = Stream::Reopening { due };
            }
            changed(audio, device, Change::Closed(why));
        }
    }
    audio.end_pass();
}

/// Lets go of the open stream: what it had queued is discarded, every source
/// rewound to what had played and what is due reported.
fn close(audio: &mut AudioLoop, device: &mut Timed) {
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
    audio.stream = Stream::Closed;
}

/// A stream opened with a buffer of `buffer` frames: the mix and the tap's
/// pending frames have their room.
fn opened(audio: &mut AudioLoop, device: &mut Timed, buffer: NonZeroU32) {
    let samples = usize::try_from(buffer.get())
        .unwrap_or(usize::MAX)
        .saturating_mul(usize::from(audio.shared.format.channels.get()));
    audio.mix.clear();
    audio.mix.reserve(samples);
    audio.queue.keep_nothing_for_the_tap();
    audio.queue.tap_pending.reserve(samples);
    audio.stream = Stream::Fresh(buffer);
    changed(audio, device, Change::Opened(buffer));
}

/// All that the sources not paused hold is lost, and what stands in their lanes
/// with it, or each would try an open of its own. The cuts and pauses made while
/// the open ran are carried out first, as a pass does, so what a key has cut ends
/// by the key and what is paused is kept. The pass that follows at once wakes each
/// producer waiting for room.
fn lose(audio: &mut AudioLoop, device: &mut Timed) {
    let mut queued = 0;
    loop {
        audio.read_part_controls(device, &mut queued);
        audio.drain(device, &mut queued);
        audio.read_controls(device, &mut queued);
        for run in &mut audio.sources {
            if !run.store.paused {
                run.store.lose_parts();
                run.store.end_all(|| Kind::Unplayable);
            }
        }
        audio.fire(false, Instant::now());
        // What there was no room for until all before it was lost.
        if !audio.more_to_take() {
            return;
        }
    }
}

/// Has the delivery thread log `change`, and writes it to the recording.
fn changed(audio: &mut AudioLoop, device: &mut Timed, change: Change) {
    if let Some(passes) = audio.passes.as_mut() {
        passes.device(Instant::now(), change.clone());
    }
    device.report(DeviceReport::Changed(change));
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

#[cfg(test)]
mod tests {
    use std::num::{NonZeroU32, NonZeroU64};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    use rtrb::{Consumer, RingBuffer};
    use verbatim_model::{Origin, TraceId, UtteranceId};

    use super::super::builder::audio_loop;
    use super::super::records::Outbound;
    use super::super::run::Pass;
    use super::super::timed::REPORTS;
    use super::super::{MixerBuilder, OUTBOUND, SourceControl, SpeechLane};
    use super::*;
    use crate::{DeviceEvents, MIX, SilentDevice, SilentWake};

    /// What a test sees and says of its device.
    #[derive(Default)]
    struct Told {
        opens: AtomicU32,
        /// The default device has changed since the last open.
        changed: AtomicBool,
        /// The next open fails.
        refuses: AtomicBool,
    }

    /// A silent device that counts its opens.
    struct Counted(SilentDevice, Arc<Told>);

    impl AudioDevice for Counted {
        fn open(&mut self) -> Result<NonZeroU32, AudioError> {
            self.1.opens.fetch_add(1, Ordering::SeqCst);
            self.1.changed.store(false, Ordering::SeqCst);
            if self.1.refuses.load(Ordering::SeqCst) {
                return Err(AudioError::Device("none".to_owned()));
            }
            self.0.open()
        }
        fn queued_frames(&mut self) -> Result<u32, AudioError> {
            self.0.queued_frames()
        }
        fn write(&mut self, samples: &[f32]) -> Result<(), AudioError> {
            self.0.write(samples)
        }
        fn start(&mut self) -> Result<(), AudioError> {
            self.0.start()
        }
        fn stop(&mut self) {
            self.0.stop();
        }
        fn wait(&mut self, timeout: Duration) -> Result<(), AudioError> {
            self.0.wait(timeout)
        }
        fn needs_reopen(&self) -> bool {
            self.1.changed.load(Ordering::SeqCst)
        }
    }

    /// An audio thread's state run by hand, with an utterance half written.
    struct Bench {
        audio: AudioLoop,
        device: Timed,
        told: Arc<Told>,
        lane: SpeechLane,
        control: SourceControl,
        out: Consumer<Outbound>,
    }

    const SPOKEN: UtteranceId = UtteranceId(1);

    impl Bench {
        /// One whose stream has been used.
        fn new() -> Self {
            let events = SilentWake::default();
            let mut builder = MixerBuilder::new(Box::new(events.clone()), MIX, || {
                Box::new(SilentDevice::new())
            });
            let source = builder.source(Arc::new(|_, _| {})).unwrap();
            let mut lane = builder.speech_lane(source);
            let control = builder.control(source);
            let (out, ring) = RingBuffer::new(OUTBOUND);
            let (reports, _) = RingBuffer::new(REPORTS);
            let delivery = events.signal().unwrap();
            let MixerBuilder {
                shared, sources, ..
            } = builder;
            let (audio, _listeners) = audio_loop(&shared, sources, out, &delivery, None);
            let told = Arc::new(Told::default());
            let counted = Box::new(Counted(SilentDevice::new(), Arc::clone(&told)));
            let trace = TraceId::new(Origin::Core(NonZeroU32::MIN), NonZeroU64::MIN);
            lane.register(SPOKEN, trace, 0);
            let samples = vec![1_000; 1_920];
            assert!(lane.write(SPOKEN, MIX, &samples).is_continue());
            Self {
                audio,
                device: Timed::new(counted, reports, delivery),
                told,
                lane,
                control,
                out: ring,
            }
        }

        fn opens(&self) -> u32 {
            self.told.opens.load(Ordering::SeqCst)
        }

        /// One pass, carried out: whether it opened a stream.
        fn pass(&mut self) -> bool {
            match self.audio.pass(&mut self.device) {
                Pass::Open => {
                    open(&mut self.audio, &mut self.device);
                    true
                }
                Pass::Wait(_) => false,
                Pass::Failed(_) | Pass::Shutdown => panic!("nothing fails here"),
            }
        }

        /// The stream fails while it plays, with `due` this far off.
        fn fail_as_it_plays(&mut self, due: Duration) {
            assert!(self.pass(), "opened for the utterance");
            assert!(!self.pass(), "it plays");
            self.audio.stream = self.audio.stream.used();
            let error = AudioError::Device("unplugged".to_owned());
            failed(&mut self.audio, &mut self.device, &error);
            assert!(matches!(self.audio.stream, Stream::Reopening { .. }));
            let due = Instant::now().checked_add(due).unwrap();
            self.audio.stream = Stream::Reopening { due };
        }
    }

    /// Longer than any test runs.
    const FAR: Duration = Duration::from_hours(1);

    /// Records and a pause wake the thread while it waits to open again, and open
    /// nothing; the wait ends by `due`.
    #[test]
    fn no_other_wake_opens_a_stream_that_is_to_be_opened_again() {
        let mut bench = Bench::new();
        bench.fail_as_it_plays(FAR);
        assert!(bench.lane.write(SPOKEN, MIX, &[1_000; 96]).is_continue());
        for _ in 0..3 {
            let Pass::Wait(limit) = bench.audio.pass(&mut bench.device) else {
                panic!("a wake that is neither opened a stream");
            };
            assert!(
                limit <= FAR && limit > FAR / 2,
                "it waits until due: {limit:?}"
            );
        }
        assert_eq!(bench.opens(), 1);
    }

    /// The default device's change opens it before `due`, once.
    #[test]
    fn the_defaults_change_opens_it_again_before_it_is_due() {
        let mut bench = Bench::new();
        bench.fail_as_it_plays(FAR);
        assert!(!bench.pass());
        bench.told.changed.store(true, Ordering::SeqCst);
        assert!(bench.pass());
        assert!(matches!(bench.audio.stream, Stream::Fresh(_)));
        assert!(!bench.pass());
        assert_eq!(bench.opens(), 2);
    }

    /// It is opened once `due` is reached, though nothing changed.
    #[test]
    fn it_is_opened_again_once_it_is_due_with_no_change() {
        let mut bench = Bench::new();
        bench.fail_as_it_plays(Duration::ZERO);
        assert!(bench.pass());
        assert!(!bench.pass());
        assert_eq!(bench.opens(), 2);
    }

    /// A cut while it waits leaves nothing to open for, and so does a pause, after
    /// which the resume opens at once.
    #[test]
    fn a_cut_or_a_pause_while_it_waits_leaves_nothing_to_open_for() {
        let mut bench = Bench::new();
        bench.fail_as_it_plays(FAR);
        bench.control.pause(true);
        assert!(!bench.pass());
        assert_eq!(bench.audio.stream, Stream::Closed);
        bench.control.pause(false);
        assert!(bench.pass());

        bench.audio.stream = Stream::Reopening {
            due: Instant::now(),
        };
        bench.control.cancel();
        assert!(!bench.pass());
        assert_eq!(bench.audio.stream, Stream::Closed);
        assert_eq!(bench.opens(), 2);
    }

    /// A cut made while an open that fails runs ends the speech, not the failure.
    #[test]
    fn a_cut_made_while_an_open_fails_ends_what_it_cut() {
        let mut bench = Bench::new();
        bench.told.refuses.store(true, Ordering::SeqCst);
        assert!(matches!(bench.audio.pass(&mut bench.device), Pass::Open));
        bench.control.cancel();
        open(&mut bench.audio, &mut bench.device);
        let mut ends = Vec::new();
        while let Ok(sent) = bench.out.pop() {
            match sent {
                Outbound::Event { event, .. } => ends.push(event),
                Outbound::Unplayable { .. } => panic!("the key ended it"),
                Outbound::Played { .. } => panic!("no part was given"),
                Outbound::Underrun(_) | Outbound::Sound(_) | Outbound::Reason(_) => {}
            }
        }
        assert!(
            matches!(
                ends[..],
                [crate::PlaybackEvent::Ended {
                    ending: UtteranceEnding::Cancelled,
                    ..
                }]
            ),
            "{ends:?}"
        );
        assert!(!bench.pass());
        assert_eq!(bench.opens(), 1);
    }
}
