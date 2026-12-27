//! The audio thread's recovery path, kept out of the loop's module: a stream
//! opened, lost, or not opened with what was held lost for it, another output device
//! chosen, and stopping at shutdown. Here the audio thread may allocate, since it runs
//! only when a stream opens or fails or a device is chosen.

use std::num::NonZeroU32;
use std::time::{Duration, Instant};

use super::choice::Tried;
use super::records::{DeviceChoice, Record, SoundEnd};
use super::run::AudioLoop;
use super::state::{Change, DeviceReport, Stream, Try};
use super::timed::Timed;
use crate::{AudioDevice, AudioError, ChangedOver, Until};

/// How long after a stream failed while it played another is opened, and after a
/// first try failed the second is made, unless the device asks for another first
/// ([`AudioDevice::needs_reopen`]): NVDA's longest look, half its 400 ms buffer
/// waited for before it asks the device again (`nvda/nvdaHelper/local/wasapi.cpp`,
/// 409 to 415). Windows may tell of a lost device before it has named the next
/// default, and a device reconfigured in place refuses a stream for some 60 ms.
pub(crate) const REOPEN_WAIT: Duration = Duration::from_millis(200);

/// Opens a stream, letting go of an open one first, since the device asks for
/// another. While the awake time runs it is started at once, for what is left of
/// that. If none opens, all that wants to play is lost ([`none_open`]).
pub(crate) fn open(audio: &mut AudioLoop, device: &mut Timed) {
    let wants = audio.wants_to_play();
    let awake = audio.awake_until();
    let this = match audio.stream {
        Stream::Retrying { .. } if !wants => Try::Second,
        Stream::Closed
        | Stream::Fresh(..)
        | Stream::Rested(..)
        | Stream::Used(_)
        | Stream::Reopening { .. }
        | Stream::Retrying { .. }
        | Stream::Missing { .. } => Try::First,
    };
    if audio.stream.buffer().is_some() {
        close(audio, device);
        let why = "another output device is to be played on".to_owned();
        changed(audio, device, Change::Closed(why));
    }
    match device.open() {
        Ok(buffer) => {
            opened(audio, device, buffer, this);
            // The open may have taken longer than was left.
            if let Some(until) = awake.filter(|until| Instant::now() < *until)
                && let Err(error) = audio.start_awake(device, until)
            {
                failed(audio, device, &error);
            }
        }
        Err(error) => {
            audio.stream = none_open(audio, this, wants, awake);
            changed(audio, device, Change::NotOpened(error.to_string()));
            // What came while the open ran has a try of its own.
            if wants {
                lose(audio, device);
            }
        }
    }
    audio.end_pass();
}

/// Changes over to the output device of `choice`, and answers it. One that opens takes
/// over what the stream in use, if one is, had not played, kept awake for what is left
/// of the awake time, or for the whole of it where that one played and nothing wants to
/// any more. One that does not leaves everything as it was. `ran` is whether the device
/// ran until the pass that took the choice.
pub(crate) fn change_over(
    audio: &mut AudioLoop,
    device: &mut Timed,
    choice: DeviceChoice,
    ran: bool,
) {
    let DeviceChoice { output, answer } = choice;
    let clocked = device.has_clock();
    let kept_awake = match device.change_to(output) {
        Ok(ChangedOver { buffer, unplayed }) => {
            let now = Instant::now();
            // What a stream that failed was playing may have been cut or paused since.
            let played = ran || matches!(audio.stream, Stream::Reopening { .. });
            let awake = audio.awake_until();
            if audio.stream.buffer().is_some() {
                if let Some(unplayed) = unplayed {
                    audio.has_played(unplayed.into());
                }
                audio.feed_tap();
                take_back(audio, clocked);
                let why = "another output device was chosen".to_owned();
                changed(audio, device, Change::Closed(why));
            }
            opened(audio, device, buffer, Try::First);
            device.answer(Tried::Opened(answer));
            let whole = || {
                audio
                    .awake_from(now)
                    .filter(|_| played && !audio.wants_to_play())
            };
            let until = awake.or_else(whole);
            until.map_or(Ok(()), |until| audio.start_awake(device, until))
        }
        Err(error) => {
            changed(audio, device, Change::NotOpened(error.to_string()));
            device.answer(Tried::NotOpened(answer));
            // Where that pass took back what the device held, it left the rest of
            // itself undone.
            if audio.queue.device.running() {
                Ok(())
            } else {
                audio.rest(device, ran, Instant::now())
            }
        }
    };
    if let Err(error) = kept_awake {
        failed(audio, device, &error);
    }
    audio.end_pass();
}

/// What follows a failed try, `this`, in which what wanted to play is lost, if
/// anything `wants`. The device is to be awake for the next words: for what is left
/// of the time that ran until `awake`, or for the whole of it from a loss where none
/// ran. A second try is waited for only where it comes within that.
fn none_open(audio: &AudioLoop, this: Try, wants: bool, awake: Option<Instant>) -> Stream {
    let now = Instant::now();
    let left = awake.filter(|until| now < *until);
    let from_loss = || audio.awake_from(now).filter(|_| wants);
    let Some(until) = left.or_else(from_loss) else {
        return Stream::Closed;
    };
    match (this, now.checked_add(REOPEN_WAIT)) {
        (Try::First, Some(due)) if due < until => Stream::Retrying { due, until },
        (Try::First | Try::Second, _) => Stream::Missing { until },
    }
}

/// The open stream failed with `error`. One that had not played fails its try, but
/// where it had rested what wants to play now was not given to it, and has a first
/// try of its own. After one that was playing, another is opened once its wait is
/// over ([`Stream::Reopening`]); after one kept awake, at once; and after one that
/// was neither, which may have failed long before, as soon as something wants to
/// play.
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
        Stream::Closed
        | Stream::Reopening { .. }
        | Stream::Retrying { .. }
        | Stream::Missing { .. } => {}
        Stream::Fresh(_, this) => {
            // What wants to play has made the stream its own first try.
            let this = if wants { Try::First } else { this };
            audio.stream = none_open(audio, this, wants, awake);
            changed(audio, device, Change::Unplayed(why));
            if wants {
                lose(audio, device);
            }
        }
        Stream::Rested(_, this) if !wants => {
            audio.stream = none_open(audio, this, wants, awake);
            changed(audio, device, Change::Unplayed(why));
        }
        Stream::Rested(..) | Stream::Used(_) => {
            if playing && let Some(due) = Instant::now().checked_add(REOPEN_WAIT) {
                audio.stream = Stream::Reopening { due };
            }
            changed(audio, device, Change::Closed(why));
            if let Some(until) = awake {
                audio.stream = Stream::Missing { until };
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
    take_back(audio, clocked);
}

/// The stream that was open is stopped, and holds nothing any more: every source goes
/// back to what had played, and what is due is told, on a device with a clock if
/// `clocked`.
fn take_back(audio: &mut AudioLoop, clocked: bool) {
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

/// A stream opened by `this` with a buffer of `buffer` frames: the mix and the tap's
/// pending frames have their room.
fn opened(audio: &mut AudioLoop, device: &mut Timed, buffer: NonZeroU32, this: Try) {
    let samples = usize::try_from(buffer.get())
        .unwrap_or(usize::MAX)
        .saturating_mul(usize::from(audio.shared.format.channels.get()));
    audio.mix.clear();
    audio.mix.reserve(samples);
    audio.queue.keep_nothing_for_the_tap();
    audio.queue.tap_pending.reserve(samples);
    audio.stream = Stream::Fresh(buffer, this);
    changed(audio, device, Change::Opened(buffer, device.opened_on()));
}

/// All that the sources not paused hold is lost, and what stands in their lanes
/// with it, or each would try an open of its own. The cuts and pauses made while
/// the open ran are carried out first, as a pass does, so what a key has cut ends
/// by the key and what is paused is kept.
///
/// The loss is told once, when the lanes hold no more of it: speech says more as soon
/// as it knows, and that is to have a try of its own. The rooms are given back in
/// each round, since the ring may need the space. With the outbound ring full the
/// rounds end early: what still stands in the lanes has its own try, and if that fails
/// before this loss was told, one telling is for both.
///
/// Limit: a loss the full ring kept untold until an open for a sound alone fails is told
/// in that open's first round, and what is said on it before the last round is lost with
/// no try of its own. It takes a delivery thread that stalled until then (Claude,
/// 2026-12-27).
///
/// An output device chosen meanwhile ends the loss: it is tried, and what is held then
/// has a try there, or on the device before if it does not open.
fn lose(audio: &mut AudioLoop, device: &mut Timed) {
    let mut queued = 0;
    let choice = loop {
        audio.read_part_controls(device, &mut queued);
        let choice = audio.drain();
        if choice.is_some() {
            break choice;
        }
        for run in &mut audio.sources {
            if !run.store.paused {
                run.store.lose_parts();
                run.store.end_all(SoundEnd::Unplayable);
            }
        }
        audio.fire(false, Instant::now());
        // What there was no room for until all before it was lost.
        if !audio.more_to_take() {
            break None;
        }
    };
    for run in &mut audio.sources {
        run.store.loss_over();
    }
    audio.fire(false, Instant::now());
    if let Some(choice) = choice {
        change_over(audio, device, choice, false);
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
/// ends cancelled, an output device chosen too late is not tried, and every ending and
/// every voice leaves through the outbound ring, waiting on the device between tries while the delivery
/// thread makes room.
pub(crate) fn shut_down(audio: &mut AudioLoop, device: &mut Timed) {
    device.stop();
    device.noise(false);
    audio.queue.device = audio.queue.device.stopped();
    for run in &mut audio.sources {
        run.store.end_all(SoundEnd::Cancelled);
        for lane in &mut run.lanes {
            while let Ok(record) = lane.records.pop() {
                if let Record::Device(choice) = record {
                    device.answer(Tried::NotOpened(choice.answer));
                }
            }
        }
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
    use std::sync::mpsc::channel;

    use super::super::builder::audio_loop;
    use super::super::records::Outbound;
    use super::super::run::{Device, Pass};
    use super::super::store::TRACKED;
    use super::super::timed::REPORTS;
    use super::super::{
        MixerBuilder, OUTBOUND, OutputGeneration, PartControl, PartLane, Played, RoomNumber,
    };
    use super::*;
    use crate::{DeviceEvents, LastTry, MIX, SilentDevice, SilentWake};
    use rtrb::{Consumer, RingBuffer};
    use verbatim_model::OutputDevice;
    use verbatim_settings::{AwakeSeconds, PlayerConfig};

    /// What a test sees and says of its device.
    #[derive(Default)]
    struct Told {
        opens: AtomicU32,
        starts: AtomicU32,
        /// The default device has changed since the last open.
        changed: AtomicBool,
        /// The chosen device was told lost or back since the last open, which asks
        /// for another only where that failed.
        chosen_told: AtomicBool,
        /// The next open fails.
        refuses: AtomicBool,
        /// The default device changes while each open runs.
        changes_in_open: AtomicBool,
        /// An open returns once the clock has reached this.
        opens_by: std::sync::Mutex<Option<Instant>>,
    }

    /// A silent device that counts its opens.
    struct Counted(SilentDevice, Arc<Told>);

    impl AudioDevice for Counted {
        fn open(&mut self) -> Result<NonZeroU32, AudioError> {
            self.1.opens.fetch_add(1, Ordering::SeqCst);
            self.1.changed.store(false, Ordering::SeqCst);
            self.1.chosen_told.store(false, Ordering::SeqCst);
            let by = *self.1.opens_by.lock().unwrap();
            while by.is_some_and(|by| Instant::now() < by) {
                std::hint::spin_loop();
            }
            if self.1.changes_in_open.load(Ordering::SeqCst) {
                self.1.changed.store(true, Ordering::SeqCst);
            }
            if self.1.refuses.load(Ordering::SeqCst) {
                return Err(AudioError::Device("none".to_owned()));
            }
            self.0.open()
        }
        fn change_to(&mut self, output: OutputDevice) -> Result<ChangedOver, AudioError> {
            self.0.change_to(output)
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
        fn needs_reopen(&self, went: LastTry) -> bool {
            let told = &self.1.chosen_told;
            self.1.changed.load(Ordering::SeqCst)
                || went == LastTry::Failed && told.load(Ordering::SeqCst)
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

    impl Bench {
        /// One whose stream has been used, and whose device stops once it has nothing
        /// to play.
        fn new() -> Self {
            let events = SilentWake::default();
            let make = |_: &PlayerConfig| -> Box<dyn AudioDevice> { Box::new(SilentDevice::new()) };
            let player = PlayerConfig {
                awake_seconds: AwakeSeconds::new(0),
                ..PlayerConfig::default()
            };
            let mut builder = MixerBuilder::new(Box::new(events.clone()), MIX, &player, make);
            let (mut lane, control) = builder.parts(Box::new(|_| {}));
            let (out, ring) = RingBuffer::new(OUTBOUND);
            let (reports, _) = RingBuffer::new(REPORTS);
            let delivery = events.signal().unwrap();
            let MixerBuilder {
                shared,
                awake,
                sources,
                ..
            } = builder;
            let (audio, _listeners) = audio_loop(&shared, awake, sources, out, &delivery, None);
            let told = Arc::new(Told::default());
            let counted = Box::new(Counted(SilentDevice::new(), Arc::clone(&told)));
            lane.register(SPOKEN).unwrap();
            lane.frames(SPOKEN, MIX, &[1_000; 1_920]).unwrap();
            Self {
                audio,
                device: Timed::new(counted, (reports, channel().0), delivery),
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
                Pass::Failed(_) | Pass::Device { .. } | Pass::Shutdown => {
                    panic!("nothing fails here")
                }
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

    impl Bench {
        /// One kept awake for `awake`, whose first try, for the part, has failed.
        fn first_try_failed(awake: Duration) -> Self {
            let mut bench = Self::new();
            bench.audio.awake = awake;
            bench.told.refuses.store(true, Ordering::SeqCst);
            assert!(bench.pass());
            assert_eq!(bench.opens(), 1);
            assert!(!bench.audio.wants_to_play(), "the part is lost");
            bench
        }

        /// When the second try is due, and the awake time's end.
        fn retrying(&self) -> (Instant, Instant) {
            let Stream::Retrying { due, until } = self.audio.stream else {
                panic!("no second try is to come: {:?}", self.audio.stream);
            };
            (due, until)
        }

        /// Has the second try due at `due`. Returns the awake time's end.
        fn second_due(&mut self, due: Instant) -> Instant {
            let (_, until) = self.retrying();
            self.audio.stream = Stream::Retrying { due, until };
            until
        }

        /// Has the open stream fail.
        fn lose_stream(&mut self) {
            let error = AudioError::Device("unplugged".to_owned());
            failed(&mut self.audio, &mut self.device, &error);
        }

        /// What was told of parts and rooms since the last call.
        fn played(&mut self) -> Vec<Played> {
            let mut told = Vec::new();
            while let Ok(sent) = self.out.pop() {
                if let Outbound::Played { played, .. } = sent {
                    told.push(played);
                }
            }
            told
        }

        /// The next wait's limit, in a pass that opens nothing.
        fn limit(&mut self) -> Duration {
            let Pass::Wait(Until::Woken, limit) = self.audio.pass(&mut self.device) else {
                panic!("a pass that waits for a wake");
            };
            limit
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
        assert!(matches!(bench.audio.stream, Stream::Fresh(..)));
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
            assert!(matches!(bench.audio.stream, Stream::Rested(..)));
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
            bench.audio.stream = bench.audio.stream.used();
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

    /// Once the first try failed, the second is waited for once, for
    /// [`REOPEN_WAIT`], and has the device awake to the end of the time that ran from
    /// the loss. After it fails no time is waited for.
    #[test]
    fn the_second_try_comes_once_and_is_the_last() {
        for refuses in [false, true] {
            let mut bench = Bench::first_try_failed(FAR);
            let (due, until) = bench.retrying();
            assert_eq!(until.duration_since(due) + REOPEN_WAIT, FAR);
            assert!(bench.limit() <= REOPEN_WAIT);
            bench.second_due(Instant::now());
            bench.told.refuses.store(refuses, Ordering::SeqCst);
            assert!(bench.pass());
            let limit = bench.limit();
            assert!(limit > FAR / 2);
            assert_eq!(limit == Duration::MAX, refuses, "{limit:?}");
            assert_eq!(bench.audio.awake_until(), Some(until));
            let missing = bench.audio.stream == Stream::Missing { until };
            assert_eq!(missing, refuses, "{:?}", bench.audio.stream);
            assert_eq!(bench.opens(), 2);
        }
    }

    /// A stream the second try opened, and lost before it played, whether it had
    /// rested or not, was the last, and the awake time keeps its end.
    #[test]
    fn a_stream_lost_unplayed_leaves_the_awake_time_its_end() {
        for rested in [false, true] {
            let mut bench = Bench::first_try_failed(FAR);
            let until = bench.second_due(Instant::now());
            bench.told.refuses.store(false, Ordering::SeqCst);
            assert!(bench.pass());
            if rested {
                assert!(!bench.pass());
            }
            let stream = bench.audio.stream;
            assert_eq!(matches!(stream, Stream::Rested(..)), rested, "{stream:?}");
            bench.lose_stream();
            let missing = Stream::Missing { until };
            assert_eq!(bench.audio.stream, missing, "rested: {rested}");
        }
    }

    /// What was given to a stream the second try opened makes it as any other, though
    /// it was cut before any of it played: lost then, another is opened at once.
    #[test]
    fn words_given_to_the_second_trys_stream_end_that_try() {
        let mut bench = Bench::first_try_failed(FAR);
        bench.second_due(Instant::now());
        bench.told.refuses.store(false, Ordering::SeqCst);
        assert!(bench.pass() && !bench.pass());
        assert!(matches!(bench.audio.stream, Stream::Rested(_, Try::Second)));
        let words = SPOKEN.next();
        bench.lane.register(words).unwrap();
        bench.lane.frames(words, MIX, &[1_000; 1_920]).unwrap();
        assert!(!bench.pass());
        assert!(bench.audio.queue.device.running());
        bench.control.lowest(words.next());
        assert!(!bench.pass());
        bench.lose_stream();
        assert_eq!(bench.opens(), 3);
        assert!(matches!(bench.audio.stream, Stream::Fresh(_, Try::First)));
    }

    /// The chosen device's loss or return makes the second try before it is due, and
    /// begins two more once both failed; it asks nothing of an open stream.
    #[test]
    fn the_chosen_devices_notices_count_only_after_a_failed_try() {
        let mut bench = Bench::first_try_failed(FAR);
        let until = bench.second_due(Instant::now() + FAR / 2);
        bench.told.chosen_told.store(true, Ordering::SeqCst);
        assert!(bench.pass());
        assert_eq!(bench.audio.stream, Stream::Missing { until });
        bench.told.refuses.store(false, Ordering::SeqCst);
        bench.told.chosen_told.store(true, Ordering::SeqCst);
        assert!(bench.pass());
        bench.told.chosen_told.store(true, Ordering::SeqCst);
        assert!(!bench.pass() && !bench.pass());
        assert_eq!(bench.opens(), 3);
    }

    /// A notice makes the second try before it is due. One after that failed begins
    /// two more.
    #[test]
    fn a_notice_makes_the_second_try_and_then_a_first() {
        let mut bench = Bench::first_try_failed(FAR);
        let until = bench.second_due(Instant::now() + FAR / 2);
        assert!(!bench.pass());
        bench.told.changed.store(true, Ordering::SeqCst);
        assert!(bench.pass());
        assert_eq!(bench.audio.stream, Stream::Missing { until });
        assert!(!bench.pass());
        bench.told.changed.store(true, Ordering::SeqCst);
        assert!(bench.pass());
        assert_eq!(bench.retrying().1, until);
        assert_eq!(bench.opens(), 3);
    }

    /// A notice that comes while the first try fails makes the second at once.
    #[test]
    fn a_notice_during_a_failing_open_is_not_lost() {
        let mut bench = Bench::new();
        bench.audio.awake = FAR;
        bench.told.refuses.store(true, Ordering::SeqCst);
        bench.told.changes_in_open.store(true, Ordering::SeqCst);
        assert!(bench.pass());
        bench.second_due(Instant::now() + FAR / 2);
        assert!(bench.pass());
        assert_eq!(bench.opens(), 2);
    }

    /// Words that come before the second try is due open the device at once, by a
    /// first try of their own.
    #[test]
    fn words_before_the_second_try_have_two_of_their_own() {
        let mut bench = Bench::first_try_failed(FAR);
        let until = bench.second_due(Instant::now() + FAR / 2);
        bench.lane.register(SPOKEN.next()).unwrap();
        let frames = [1_000; 1_920];
        bench.lane.frames(SPOKEN.next(), MIX, &frames).unwrap();
        assert!(bench.pass());
        assert!(!bench.audio.wants_to_play(), "they are lost");
        assert!(bench.limit() <= REOPEN_WAIT);
        assert_eq!(bench.second_due(Instant::now()), until);
        assert!(bench.pass());
        assert_eq!(bench.audio.stream, Stream::Missing { until });
        assert_eq!(bench.opens(), 3);
    }

    /// A cut or a pause leaves the second try as it is.
    #[test]
    fn a_cut_or_a_pause_leaves_the_second_try_to_come() {
        let mut bench = Bench::first_try_failed(FAR);
        bench.second_due(Instant::now() + FAR / 2);
        let retrying = bench.retrying();
        bench.control.lowest(SPOKEN.next());
        assert!(!bench.pass());
        bench.control.pause(true);
        assert!(!bench.pass());
        assert_eq!((bench.retrying(), bench.opens()), (retrying, 1));
    }

    /// The mixer's end does not wait for the second try.
    #[test]
    fn a_quit_ends_the_wait_for_the_second_try() {
        let mut bench = Bench::first_try_failed(FAR);
        bench.second_due(Instant::now() + FAR / 2);
        assert!(!bench.pass());
        bench.audio.shared.shutdown.store(true, Ordering::SeqCst);
        let pass = bench.audio.pass(&mut bench.device);
        assert!(matches!(pass, Pass::Shutdown));
        assert_eq!(bench.opens(), 1);
    }

    /// No second try is made once the awake time is over, nor waited for where it
    /// would come after that, or where the device is never kept awake.
    #[test]
    fn no_second_try_comes_once_the_awake_time_is_over() {
        let mut bench = Bench::first_try_failed(FAR);
        let now = Instant::now();
        bench.audio.stream = Stream::Retrying {
            due: now,
            until: now,
        };
        assert_eq!(bench.limit(), Duration::MAX);
        assert_eq!((bench.audio.stream, bench.opens()), (Stream::Closed, 1));

        let bench = Bench::first_try_failed(REOPEN_WAIT);
        assert!(matches!(bench.audio.stream, Stream::Missing { .. }));

        let mut bench = Bench::first_try_failed(Duration::ZERO);
        assert_eq!(bench.audio.stream, Stream::Closed);
        assert_eq!(bench.limit(), Duration::MAX);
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
        let told = bench.played();
        assert_eq!(told, [Played::Room(RoomNumber(1))], "and no loss");
        assert!(!bench.pass());
        assert_eq!(bench.opens(), 1);
    }

    /// A loss that takes more than the store holds is told once, after every room of
    /// it and with nothing of it left in the lane. What is said next has a try of its
    /// own.
    #[test]
    fn a_loss_is_told_once_when_nothing_more_of_it_is_in_the_lane() {
        let mut bench = Bench::new();
        bench.told.refuses.store(true, Ordering::SeqCst);
        let mut newest = SPOKEN;
        let mut told = Vec::new();
        for room in (0..).map(RoomNumber).take(TRACKED + 1) {
            newest = newest.next();
            bench.lane.register(newest).unwrap();
            bench.lane.room(room).unwrap();
            told.push(Played::Room(room));
        }
        assert!(bench.pass());
        told.push(Played::Lost { through: newest });
        assert_eq!(bench.played(), told);
        assert!(!bench.pass(), "nothing of it is left to open for");

        bench.told.refuses.store(false, Ordering::SeqCst);
        bench.lane.register(newest.next()).unwrap();
        assert!(bench.pass());
        assert_eq!(bench.played(), [], "it is not lost");
        assert_eq!(bench.opens(), 2);
    }

    /// A loss there is no room to tell of is told with the next one, as one through
    /// the newest part of both.
    #[test]
    fn a_loss_not_yet_told_is_told_with_the_next() {
        let mut bench = Bench::new();
        bench.told.refuses.store(true, Ordering::SeqCst);
        while bench.audio.out.push(Outbound::Underrun(0)).is_ok() {}
        assert!(bench.pass());
        bench.lane.register(SPOKEN.next()).unwrap();
        assert!(bench.pass());
        assert_eq!(bench.opens(), 2);
        assert_eq!(bench.played(), [], "the ring was full");
        assert!(!bench.pass());
        let through = SPOKEN.next();
        assert_eq!(bench.played(), [Played::Lost { through }]);
        assert!(!bench.pass());
        assert_eq!(bench.played(), [], "it is told once");
    }
}
