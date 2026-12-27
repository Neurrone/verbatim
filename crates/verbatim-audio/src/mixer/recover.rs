//! The audio thread's recovery path, kept out of the loop's module: a stream
//! opened, lost, or not opened with what was held lost for it, and stopping at
//! shutdown. Here the audio thread may allocate, since it runs only when a
//! stream opens or fails.

use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use super::records::SoundEnd;
use super::run::AudioLoop;
use super::state::{Change, DeviceReport, Stream};
use super::timed::Timed;
use crate::{AudioDevice, AudioError, Until};

/// How long after a stream failed while it played another is opened, unless the
/// device asks for another first ([`AudioDevice::needs_reopen`]): NVDA's longest
/// look, half its 400 ms buffer waited for before it asks the device again
/// (`nvda/nvdaHelper/local/wasapi.cpp`, 409 to 415). Windows may tell of a lost device before it has named the next
/// default, and a device reconfigured in place refuses a stream for some 60 ms.
pub(crate) const REOPEN_WAIT: Duration = Duration::from_millis(200);

/// Opens a stream, letting go of an open one first, since the device asks for
/// another. While the awake time runs it is started at once, for what is left of
/// that. If none opens, all that wants to play is lost, and another is opened
/// once something more is given, or by a notice while the awake time runs.
pub(crate) fn open(audio: &mut AudioLoop, device: &mut Timed) {
    let wants = audio.wants_to_play();
    let awake = audio.awake_until();
    if audio.stream.buffer().is_some() {
        close(audio, device);
        let why = "another output device is to be played on".to_owned();
        changed(audio, device, Change::Closed(why));
    }
    match device.open() {
        Ok(buffer) => {
            opened(audio, device, buffer);
            // The open may have taken longer than was left.
            if let Some(until) = awake.filter(|until| Instant::now() < *until)
                && let Err(error) = audio.start_awake(device, until)
            {
                failed(audio, device, &error);
            }
        }
        Err(error) => {
            audio.stream = none_open(awake);
            changed(audio, device, Change::NotOpened(error.to_string()));
            // What came while the open ran has a try of its own.
            if wants {
                lose(audio, device);
            }
        }
    }
    audio.end_pass();
}

/// With no stream open, and the awake time running until `awake`, if it does.
fn none_open(awake: Option<Instant>) -> Stream {
    awake.map_or(Stream::Closed, |until| Stream::Missing { until })
}

/// The open stream failed with `error`. One that had not played was the one try.
/// After one that was playing, another is opened once its wait is over
/// ([`Stream::Reopening`]); after one kept awake, at once; and after one that was
/// neither, which may have failed long before, as soon as something wants to play.
pub(crate) fn failed(audio: &mut AudioLoop, device: &mut Timed, error: &AudioError) {
    let was = audio.stream;
    // Awake, all it was given has played.
    let playing = audio.queue.device.running();
    let wants = audio.wants_to_play();
    let awake = audio.awake_until();
    close(audio, device);
    let why = error.to_string();
    match was {
        // Only an open stream is asked anything that can fail.
        Stream::Closed | Stream::Reopening { .. } | Stream::Missing { .. } => {}
        Stream::Fresh(_) => {
            audio.stream = none_open(awake);
            changed(audio, device, Change::Unplayed(why));
            // What came since it was opened to be kept awake has a try of its own.
            if wants {
                lose(audio, device);
            }
        }
        Stream::Used(_) => {
            if playing && let Some(due) = Instant::now().checked_add(REOPEN_WAIT) {
                audio.stream = Stream::Reopening { due };
            }
            changed(audio, device, Change::Closed(why));
            if awake.is_some() {
                audio.stream = none_open(awake);
                open(audio, device);
            }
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
    changed(audio, device, Change::Opened(buffer, device.opened_on()));
}

/// All that the sources not paused hold is lost, and what stands in their lanes
/// with it, or each would try an open of its own. The cuts and pauses made while
/// the open ran are carried out first, as a pass does, so what a key has cut ends
/// by the key and what is paused is kept.
fn lose(audio: &mut AudioLoop, device: &mut Timed) {
    let mut queued = 0;
    loop {
        audio.read_part_controls(device, &mut queued);
        audio.drain();
        for run in &mut audio.sources {
            if !run.store.paused {
                run.store.lose_parts();
                run.store.end_all(SoundEnd::Unplayable);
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

/// Waits on the device, for what `until` names and at most `timeout`. A failed
/// wait, which only an event handle that is not live causes, is a defect that
/// would leave Verbatim silent, so it panics: Core ends, and is started again.
#[expect(
    clippy::panic,
    reason = "a panic on the audio thread is what has Core started again"
)]
pub(crate) fn wait(device: &mut Timed, until: Until, timeout: Duration) {
    if let Err(error) = device.wait(until, timeout) {
        panic!("the audio thread's wait failed: {error}");
    }
}

/// Stops at shutdown: the device stops, every sound still playing
/// ends cancelled, and every ending and every voice leaves through the
/// outbound ring, waiting on the device between tries while the delivery
/// thread makes room.
pub(crate) fn shut_down(audio: &mut AudioLoop, device: &mut Timed) {
    device.stop();
    device.noise(false);
    audio.queue.device = audio.queue.device.stopped();
    for run in &mut audio.sources {
        run.store.end_all(SoundEnd::Cancelled);
    }
    loop {
        audio.fire(device.has_clock(), Instant::now());
        audio.end_pass();
        let done = audio
            .sources
            .iter()
            .all(|run| run.store.nothing_left_to_tell());
        if done {
            break;
        }
        // The delivery thread wakes it once it has taken half the ring.
        wait(device, Until::Woken, Duration::MAX);
    }
    audio.delivery.set();
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    use super::super::builder::audio_loop;
    use super::super::records::Outbound;
    use super::super::run::{Device, Pass};
    use super::super::timed::REPORTS;
    use super::super::{
        MixerBuilder, OUTBOUND, OutputGeneration, PartControl, PartLane, Played, RoomNumber,
    };
    use super::*;
    use crate::{AudioSettings, DeviceEvents, MIX, SilentDevice, SilentWake};
    use rtrb::{Consumer, RingBuffer};
    use verbatim_model::OutputDevice;

    /// What a test sees and says of its device.
    #[derive(Default)]
    struct Told {
        opens: AtomicU32,
        starts: AtomicU32,
        /// The default device has changed since the last open.
        changed: AtomicBool,
        /// The next open fails.
        refuses: AtomicBool,
        /// An open returns once the clock has reached this.
        opens_by: std::sync::Mutex<Option<Instant>>,
    }

    /// A silent device that counts its opens.
    struct Counted(SilentDevice, Arc<Told>);

    impl AudioDevice for Counted {
        fn open(&mut self) -> Result<NonZeroU32, AudioError> {
            self.1.opens.fetch_add(1, Ordering::SeqCst);
            self.1.changed.store(false, Ordering::SeqCst);
            let by = *self.1.opens_by.lock().unwrap();
            while by.is_some_and(|by| Instant::now() < by) {
                std::hint::spin_loop();
            }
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
            self.1.starts.fetch_add(1, Ordering::SeqCst);
            self.0.start()
        }
        fn stop(&mut self) {
            self.0.stop();
        }
        fn wait(&mut self, until: Until, timeout: Duration) -> Result<(), AudioError> {
            self.0.wait(until, timeout)
        }
        fn needs_reopen(&self) -> bool {
            self.1.changed.load(Ordering::SeqCst)
        }
    }

    /// An audio thread's state run by hand, with a part half written.
    struct Bench {
        audio: AudioLoop,
        device: Timed,
        told: Arc<Told>,
        lane: PartLane,
        control: PartControl,
        out: Consumer<Outbound>,
    }

    const SPOKEN: OutputGeneration = OutputGeneration(1);

    /// The device stops once it has nothing to play.
    const SETTINGS: AudioSettings = AudioSettings {
        output: OutputDevice::Default,
        awake: Duration::ZERO,
        noise: None,
    };

    impl Bench {
        /// One whose stream has been used.
        fn new() -> Self {
            let events = SilentWake::default();
            let make = |_| -> Box<dyn AudioDevice> { Box::new(SilentDevice::new()) };
            let mut builder = MixerBuilder::new(Box::new(events.clone()), MIX, SETTINGS, make);
            let (mut lane, control) = builder.parts(Box::new(|_| {}));
            let (out, ring) = RingBuffer::new(OUTBOUND);
            let (reports, _) = RingBuffer::new(REPORTS);
            let delivery = events.signal().unwrap();
            let MixerBuilder {
                shared, sources, ..
            } = builder;
            let (audio, _listeners) =
                audio_loop(&shared, SETTINGS.awake, sources, out, &delivery, None);
            let told = Arc::new(Told::default());
            let counted = Box::new(Counted(SilentDevice::new(), Arc::clone(&told)));
            lane.register(SPOKEN).unwrap();
            lane.frames(SPOKEN, MIX, &[1_000; 1_920]).unwrap();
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
                Pass::Wait(..) => false,
                Pass::Failed(_) | Pass::Shutdown => panic!("nothing fails here"),
            }
        }

        /// The stream fails while it plays, with `due` this far off.
        fn fail_as_it_plays(&mut self, due: Duration) {
            assert!(self.pass(), "opened for the part");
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
        bench.lane.frames(SPOKEN, MIX, &[1_000; 96]).unwrap();
        for _ in 0..3 {
            let Pass::Wait(Until::Woken, limit) = bench.audio.pass(&mut bench.device) else {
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
        bench.control.lowest(SPOKEN.next());
        assert!(!bench.pass());
        assert_eq!(bench.audio.stream, Stream::Closed);
        assert_eq!(bench.opens(), 2);
    }

    /// A cut or a pause while it waits has the device kept awake from then, where it
    /// is: another is opened at once and started.
    #[test]
    fn a_cut_or_a_pause_while_it_waits_opens_one_to_be_kept_awake() {
        for pause in [false, true] {
            let mut bench = Bench::new();
            bench.audio.awake = FAR;
            bench.fail_as_it_plays(FAR);
            if pause {
                bench.control.pause(true);
            } else {
                bench.control.lowest(SPOKEN.next());
            }
            assert!(bench.pass());
            assert!(!bench.pass());
            assert!(matches!(bench.audio.queue.device, Device::Awake { .. }));
            assert!(matches!(bench.audio.stream, Stream::Used(_)));
            assert_eq!(bench.opens(), 2);
        }
    }

    /// A device opened to be kept awake is so for what is left of the time, whether
    /// the default device changed or the stream was lost.
    #[test]
    fn a_device_opened_while_awake_is_kept_so_until_the_same_time() {
        for lost in [false, true] {
            let mut bench = Bench::new();
            bench.audio.awake = FAR;
            assert!(bench.pass() && !bench.pass());
            bench.control.lowest(SPOKEN.next());
            assert!(!bench.pass());
            let until = bench.audio.awake_until();
            assert!(until.is_some());
            if lost {
                let error = AudioError::Device("unplugged".to_owned());
                failed(&mut bench.audio, &mut bench.device, &error);
            } else {
                bench.told.changed.store(true, Ordering::SeqCst);
                assert!(bench.pass());
            }
            assert_eq!(bench.opens(), 2);
            assert_eq!(bench.audio.awake_until(), until);
        }
    }

    /// The awake time's end while the open made for it runs leaves the device open and
    /// stopped. Its end while none could be opened leaves none, and nothing to wait
    /// for.
    #[test]
    fn the_awake_time_ends_as_a_device_is_opened_or_missing() {
        for refuses in [false, true] {
            let mut bench = Bench::new();
            assert!(bench.pass() && !bench.pass());
            bench.control.lowest(SPOKEN.next());
            bench.audio.awake = Duration::from_millis(20);
            assert!(!bench.pass());
            let Device::Awake { until, .. } = bench.audio.queue.device else {
                panic!("the cut leaves it awake");
            };
            bench.told.refuses.store(refuses, Ordering::SeqCst);
            bench.told.changed.store(true, Ordering::SeqCst);
            assert!(matches!(bench.audio.pass(&mut bench.device), Pass::Open));
            *bench.told.opens_by.lock().unwrap() = Some(until);
            let starts = bench.told.starts.load(Ordering::SeqCst);
            open(&mut bench.audio, &mut bench.device);
            let pass = bench.audio.pass(&mut bench.device);
            assert!(matches!(pass, Pass::Wait(Until::Woken, Duration::MAX)));
            assert!(matches!(bench.audio.queue.device, Device::Stopped { .. }));
            assert_eq!(bench.told.starts.load(Ordering::SeqCst), starts);
            let stream = bench.audio.stream;
            assert_eq!(stream == Stream::Closed, refuses, "{stream:?}");
            assert_eq!(bench.opens(), 2);
        }
    }

    /// A cut made while an open that fails runs drops the speech, which is then
    /// told as given back and not as lost.
    #[test]
    fn a_cut_made_while_an_open_fails_ends_what_it_cut() {
        let mut bench = Bench::new();
        bench.told.refuses.store(true, Ordering::SeqCst);
        assert!(matches!(bench.audio.pass(&mut bench.device), Pass::Open));
        bench.lane.room(RoomNumber(1)).unwrap();
        bench.control.lowest(SPOKEN.next());
        open(&mut bench.audio, &mut bench.device);
        let mut told = Vec::new();
        while let Ok(sent) = bench.out.pop() {
            if let Outbound::Played { played, .. } = sent {
                told.push(played);
            }
        }
        assert_eq!(told, [Played::Room(RoomNumber(1))], "and no loss");
        assert!(!bench.pass());
        assert_eq!(bench.opens(), 1);
    }
}
