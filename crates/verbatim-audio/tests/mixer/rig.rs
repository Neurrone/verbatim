//! The rig: a device the test plays by hand, the mixer on it, and what the
//! mixer told.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use verbatim_audio::{
    AudioDevice, AudioError, AudioTap, ClockReading, DeviceAnswer, DeviceEvents, DeviceOpened,
    Lane, LastOpen, LastTry, Mixer, MixerBuilder, NoisePlayed, OpenedOn, OutputGeneration,
    OutputNotices, PartControl, PartLane, PassRecorder, PcmFormat, Played, RoomNumber, SoundDevice,
    SoundEnded, SoundListener, SoundRecorder, Until, Waker,
};
use verbatim_model::{OutputChoice, OutputDevice, SpeechMark, UtteranceEnding, UtteranceId};
use verbatim_settings::{AudioConfig, AwakeSeconds, PlayerConfig};

use crate::sounds::{assert_frames, level};

/// One frame per millisecond, mono: small numbers that make positions easy to
/// follow. A source may then hold 80 frames unplayed.
pub(super) const PCM: PcmFormat = PcmFormat::mono(NonZeroU32::new(1_000).unwrap());

/// The device's queue, in frames.
const BUFFER: NonZeroU32 = NonZeroU32::new(10).unwrap();

pub(super) const WAIT: Duration = Duration::from_secs(5);

/// The ID of the device that is chosen.
const CHOSEN: &str = "headphones";

/// The one device a test chooses.
pub(super) fn chosen() -> OutputChoice {
    OutputChoice {
        device: OutputDevice::Chosen(CHOSEN.to_owned()),
        ..OutputChoice::default()
    }
}

/// What an open that has begun does.
#[derive(Default)]
enum Opening {
    /// Returns at once.
    #[default]
    Free,
    /// Returns once the test lets it.
    Held,
}

/// Whether the device's stream is started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Stream {
    #[default]
    Stopped,
    Started,
}

/// Whether the device plays white noise.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Noise {
    #[default]
    Off,
    On,
}

#[derive(Default)]
pub(super) struct DeviceState {
    pub(super) queued: u32,
    /// Every frame the mixer has written, in order.
    pub(super) written: Vec<f32>,
    pub(super) stops: u32,
    pub(super) stream: Stream,
    woken: bool,
    /// The mixer's wait ignores wakes until released.
    held: bool,
    /// How many times the mixer has begun to wait for the device: once at
    /// the end of every pass, when it has done all it could.
    waits: u64,
    /// Whether the mixer is in a wait now, between beginning it and
    /// returning from it.
    in_wait: bool,
    /// What every wait the mixer has begun is ended by, and its time limit, in
    /// order.
    pub(super) wait_limits: Vec<(Until, Duration)>,
    /// How many times the mixer has opened the device.
    pub(super) opens: u32,
    /// Whether an open that has begun returns.
    opening: Opening,
    /// Whether it plays white noise, as the mixer last said.
    pub(super) noise: Noise,
    /// How many frames of white noise it was given.
    pub(super) noised: u32,
    /// How many times the mixer's lanes and controls have woken the audio thread.
    pub(super) wakes: u32,
}

impl DeviceState {
    /// What a failed wait reports of the device: everything but the
    /// written samples themselves, which are counted.
    fn describe(&self) -> String {
        format!(
            "queued {}, written {} frames, stops {}, stream {:?}, waits {}, in a wait {}, woken {}, held {}, opens {}",
            self.queued,
            self.written.len(),
            self.stops,
            self.stream,
            self.waits,
            self.in_wait,
            self.woken,
            self.held,
            self.opens
        )
    }
}

/// A device that plays only when the test says so.
#[derive(Clone, Default)]
pub(super) struct ManualDevice {
    pub(super) state: Arc<(Mutex<DeviceState>, Condvar)>,
    /// The output chosen.
    pub(super) output: OutputChoice,
    /// What the system has told of the output device in use.
    pub(super) notices: Arc<Mutex<Arc<OutputNotices>>>,
    /// Whether the [`chosen`] device is there, beside the default one.
    pub(super) there: Arc<AtomicBool>,
    pub(super) last_open: Arc<Mutex<LastOpen>>,
    /// The next poll fails, as a device that was unplugged does.
    pub(super) fail: Arc<AtomicBool>,
    /// The next write fails, as a device invalidated under it does.
    pub(super) fail_write: Arc<AtomicBool>,
    /// How many of the next starts fail.
    pub(super) fail_starts: Arc<AtomicU64>,
    /// Every wait fails at once, as one on a handle that is no live event
    /// does.
    pub(super) fail_wait: Arc<AtomicBool>,
    /// The device's clock, if it can be read ([`set_clock`](Self::set_clock)).
    pub(super) clock: Arc<Mutex<Option<ClockReading>>>,
    /// How soon more white noise is due while it plays, where the settings have it.
    pub(super) noise_again: Option<Duration>,
    /// The device has no clock, as the silent device has none.
    pub(super) clockless: bool,
    /// Why the next opens fail, in order.
    pub(super) open_failures: Arc<Mutex<VecDeque<&'static str>>>,
    /// The audio thread's allocations and frees, as counted at its last
    /// write or wait.
    pub(super) allocations: Arc<(AtomicU64, AtomicU64)>,
}

impl ManualDevice {
    /// A device whose records of what it was given have room for `frames`
    /// frames and as many waits, so recording them allocates nothing.
    pub(super) fn reserved(frames: usize) -> Self {
        let device = Self::default();
        {
            let mut state = device.state.0.lock().unwrap();
            state.written.reserve(frames);
            state.wait_limits.reserve(frames);
        }
        device
    }

    /// Has the next `opens` opens find no device.
    pub(super) fn refuse_opens(&self, opens: usize) {
        let refused = std::iter::repeat_n("no render device", opens);
        self.open_failures.lock().unwrap().extend(refused);
    }

    /// The device's clock counted `frames` at `at`.
    pub(super) fn set_clock(&self, frames: u64, at: Instant) {
        *self.clock.lock().unwrap() = Some(ClockReading { frames, at });
    }

    /// The default device changes, and the mixer is woken, as Windows' callback
    /// wakes it.
    pub(super) fn change_default(&self) {
        self.in_use().default_changed();
        self.play(0);
    }

    /// A device for the [`chosen`] one, which is there or not.
    pub(super) fn choosing(there: bool) -> Self {
        Self {
            notices: Arc::new(Mutex::new(Arc::new(OutputNotices::new(chosen())))),
            output: chosen(),
            there: Arc::new(AtomicBool::new(there)),
            clockless: true,
            ..Self::default()
        }
    }

    /// The chosen device is unplugged, and Windows' callback tells of it, waking the
    /// mixer: a stream on it has failed.
    pub(super) fn take_chosen(&self) {
        self.there.store(false, Ordering::SeqCst);
        assert!(self.in_use().unavailable(CHOSEN));
        self.play(0);
    }

    /// The chosen device is plugged in, and Windows' callback tells of it, waking
    /// the mixer.
    pub(super) fn return_chosen(&self) {
        self.there.store(true, Ordering::SeqCst);
        assert!(self.in_use().available(CHOSEN));
        self.play(0);
    }

    /// The notices of the output device in use.
    pub(super) fn in_use(&self) -> Arc<OutputNotices> {
        Arc::clone(&self.notices.lock().unwrap())
    }

    /// Which device `of` has opened now.
    fn look(&self, of: &OutputNotices) -> LastOpen {
        of.choose(|_| self.there.load(Ordering::SeqCst).then_some(()))
            .0
    }

    /// Counts an open that begins as `count` does, and stands until it may return.
    fn begin_open(&self, count: impl FnOnce(&mut DeviceState)) -> Result<(), AudioError> {
        {
            let (state, condvar) = &*self.state;
            let mut state = state.lock().unwrap();
            count(&mut state);
            // For `wait_opened`, which waits on the same condition variable.
            condvar.notify_all();
            let (_state, wait) = condvar
                .wait_timeout_while(state, WAIT, |state| matches!(state.opening, Opening::Held))
                .unwrap();
            assert!(!wait.timed_out(), "the test lets the open return");
        }
        match self.open_failures.lock().unwrap().pop_front() {
            Some(why) => Err(AudioError::Device(why.to_owned())),
            None => Ok(()),
        }
    }

    /// The device is unplugged: the mixer's next look at it fails.
    pub(super) fn unplug(&self) {
        self.fail.store(true, Ordering::SeqCst);
        self.play(0);
    }

    /// Makes `change` while the mixer is in its wait, then wakes it, so that its
    /// next pass sees the whole of the change at once.
    pub(super) fn between_passes(&self, change: impl FnOnce(&mut DeviceState)) {
        let (state, condvar) = &*self.state;
        let (mut state, wait) = condvar
            .wait_timeout_while(state.lock().unwrap(), WAIT, |state| !state.in_wait)
            .unwrap();
        assert!(!wait.timed_out(), "the mixer waits: {}", state.describe());
        change(&mut state);
        state.woken = true;
        condvar.notify_all();
    }

    /// How many times the mixer has opened the device.
    /// The output chosen now.
    pub(super) fn output(&self) -> OutputChoice {
        self.notices.lock().unwrap().output().clone()
    }

    pub(super) fn opens(&self) -> u32 {
        self.state.0.lock().unwrap().opens
    }

    /// A device whose opens each stand, once begun, until
    /// [`let_open`](Self::let_open).
    pub(super) fn held_opening() -> Self {
        let device = Self::default();
        device.hold_open();
        device
    }

    /// Has each open stand, once begun, until [`let_open`](Self::let_open).
    pub(super) fn hold_open(&self) {
        self.state.0.lock().unwrap().opening = Opening::Held;
    }

    /// Lets every open return from now on.
    pub(super) fn let_open(&self) {
        let (state, condvar) = &*self.state;
        state.lock().unwrap().opening = Opening::Free;
        condvar.notify_all();
    }

    /// Plays `frames` of what is queued and wakes the mixer.
    pub(super) fn play(&self, frames: u32) {
        let (state, condvar) = &*self.state;
        let mut state = state.lock().unwrap();
        state.queued = state.queued.saturating_sub(frames);
        state.woken = true;
        condvar.notify_all();
    }

    pub(super) fn written(&self) -> Vec<f32> {
        self.state.0.lock().unwrap().written.clone()
    }

    pub(super) fn waits(&self) -> u64 {
        self.state.0.lock().unwrap().waits
    }

    /// Waits until the mixer has made `waits` waits, the last a failed one.
    pub(super) fn wait_failed(&self, waits: u64) {
        let (state, condvar) = &*self.state;
        let (state, wait) = condvar
            .wait_timeout_while(state.lock().unwrap(), WAIT, |state| state.waits < waits)
            .unwrap();
        assert!(!wait.timed_out(), "the mixer waits: {}", state.describe());
    }

    /// Holds the mixer in its wait, whatever wakes it, until released.
    pub(super) fn hold(&self) {
        self.state.0.lock().unwrap().held = true;
    }

    pub(super) fn release(&self) {
        let (state, condvar) = &*self.state;
        let mut state = state.lock().unwrap();
        state.held = false;
        state.woken = true;
        condvar.notify_all();
    }

    /// Records the calling thread's allocations and frees, on the audio
    /// thread.
    fn count_allocations(&self) {
        let (allocations, frees) = crate::allocations::made();
        self.allocations.0.store(allocations, Ordering::SeqCst);
        self.allocations.1.store(frees, Ordering::SeqCst);
    }

    pub(super) fn allocations(&self) -> (u64, u64) {
        (
            self.allocations.0.load(Ordering::SeqCst),
            self.allocations.1.load(Ordering::SeqCst),
        )
    }

    /// Returns once the mixer has written at least `frames` frames in all,
    /// woken by each write. Fails at [`WAIT`], saying `what` did not happen.
    pub(super) fn wait_written(&self, frames: usize, what: &str) {
        let (state, condvar) = &*self.state;
        let state = state.lock().unwrap();
        let (_state, wait) = condvar
            .wait_timeout_while(state, WAIT, |state| state.written.len() < frames)
            .unwrap();
        assert!(!wait.timed_out(), "{what} within {WAIT:?}");
    }

    /// Returns once `reached` says so of the device, asked at each change of it.
    /// Fails at [`WAIT`], saying `what` did not happen.
    pub(super) fn wait_until(&self, what: &str, reached: impl Fn(&DeviceState) -> bool) {
        let (state, condvar) = &*self.state;
        let (state, wait) = condvar
            .wait_timeout_while(state.lock().unwrap(), WAIT, |state| !reached(state))
            .unwrap();
        assert!(!wait.timed_out(), "{what}: {}", state.describe());
    }

    /// Returns once the mixer has opened the device `opens` times in all.
    /// Fails at [`WAIT`], saying `what` did not happen.
    pub(super) fn wait_opened(&self, opens: u32, what: &str) {
        let (state, condvar) = &*self.state;
        let state = state.lock().unwrap();
        let (_state, wait) = condvar
            .wait_timeout_while(state, WAIT, |state| state.opens < opens)
            .unwrap();
        assert!(!wait.timed_out(), "{what} within {WAIT:?}");
    }

    /// Returns once the mixer has made a whole pass that began after this
    /// call, so everything the test did before it is reflected in what the
    /// mixer has written and sent to its delivery thread (it sends during
    /// the pass, before it waits), and is in its wait with no wake pending,
    /// so that its next pass begins only after what the test does next,
    /// such as [`hold`](Self::hold). The mixer is woken only while it is in
    /// a wait: if it was in the middle of a pass, that pass ends in a wait,
    /// which is woken, and the pass after it is a whole one. Fails at
    /// [`WAIT`].
    pub(super) fn settle(&self) {
        let (state, condvar) = &*self.state;
        let mut state = state.lock().unwrap();
        let target = state.waits + 2;
        let deadline = Instant::now() + WAIT;
        loop {
            let waiting = state.in_wait && !state.woken;
            if waiting && state.waits >= target {
                return;
            }
            if waiting {
                state.woken = true;
                condvar.notify_all();
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(
                !remaining.is_zero(),
                "the mixer made no whole pass within {WAIT:?}"
            );
            state = condvar.wait_timeout(state, remaining).unwrap().0;
        }
    }
}

/// The manual device's waker is its own: a wake ends its wait as a play
/// of nothing does.
impl DeviceEvents for ManualDevice {
    fn waker(&self) -> Waker {
        let device = self.clone();
        Arc::new(move || {
            device.state.0.lock().unwrap().wakes += 1;
            device.play(0);
        })
    }
}

impl AudioDevice for ManualDevice {
    fn open(&mut self) -> Result<NonZeroU32, AudioError> {
        *self.last_open.lock().unwrap() = self.look(&self.in_use());
        self.begin_open(|state| {
            state.queued = 0;
            state.stream = Stream::Stopped;
            state.opens += 1;
        })?;
        Ok(BUFFER)
    }

    fn choose(&mut self, output: OutputChoice) -> OutputChoice {
        let new = Arc::new(OutputNotices::new(output));
        let before = std::mem::replace(&mut *self.notices.lock().unwrap(), new);
        *self.last_open.lock().unwrap() = LastOpen::default();
        before.output().clone()
    }

    fn queued_frames(&mut self) -> Result<u32, AudioError> {
        let lost = self.in_use().lost(*self.last_open.lock().unwrap());
        if self.fail.swap(false, Ordering::SeqCst) || lost {
            return Err(AudioError::Device("the device was unplugged".to_owned()));
        }
        Ok(self.state.0.lock().unwrap().queued)
    }

    /// Refuses more than the buffer has room for, as Windows does.
    fn write(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        self.count_allocations();
        if self.fail_write.swap(false, Ordering::SeqCst) {
            return Err(AudioError::Device("the device was invalidated".to_owned()));
        }
        let (state, condvar) = &*self.state;
        let mut state = state.lock().unwrap();
        let queued = state.queued + u32::try_from(samples.len()).unwrap();
        if queued > BUFFER.get() {
            return Err(AudioError::Device("the buffer is too small".to_owned()));
        }
        state.queued = queued;
        state.written.extend_from_slice(samples);
        // For `wait_written`, which waits on the same condition variable.
        condvar.notify_all();
        Ok(())
    }

    fn start(&mut self) -> Result<(), AudioError> {
        let failing = self.fail_starts.load(Ordering::SeqCst);
        if let Some(left) = failing.checked_sub(1) {
            self.fail_starts.store(left, Ordering::SeqCst);
            return Err(AudioError::Device("the device was invalidated".to_owned()));
        }
        self.state.0.lock().unwrap().stream = Stream::Started;
        Ok(())
    }

    fn stop(&mut self) {
        let (state, condvar) = &*self.state;
        let mut state = state.lock().unwrap();
        state.queued = 0;
        state.stream = Stream::Stopped;
        state.stops += 1;
        // For `wait_until`, which waits on the same condition variable.
        condvar.notify_all();
    }

    fn noise(&mut self, on: bool) -> Option<NoisePlayed> {
        let mut state = self.state.0.lock().unwrap();
        state.noise = if on { Noise::On } else { Noise::Off };
        let again = self.noise_again.filter(|_| on)?;
        let written = 48;
        state.noised += written;
        Some(NoisePlayed { written, again })
    }

    fn wait(&mut self, until: Until, timeout: Duration) -> Result<(), AudioError> {
        self.count_allocations();
        let (state, condvar) = &*self.state;
        let mut state = state.lock().unwrap();
        state.waits += 1;
        if self.fail_wait.load(Ordering::SeqCst) {
            // For `wait_failed`, which waits on the same condition variable.
            condvar.notify_all();
            return Err(AudioError::Device("the wait failed".to_owned()));
        }
        state.in_wait = true;
        state.wait_limits.push((until, timeout));
        // For `settle`, which waits on the same condition variable.
        condvar.notify_all();
        let (mut state, _) = condvar
            .wait_timeout_while(state, timeout, |state| !state.woken || state.held)
            .unwrap();
        state.woken = false;
        state.in_wait = false;
        Ok(())
    }

    fn needs_reopen(&self, went: LastTry) -> bool {
        self.in_use()
            .asks_for_another(*self.last_open.lock().unwrap(), went)
    }

    fn opened_on(&self) -> OpenedOn {
        self.last_open.lock().unwrap().on()
    }

    fn clock_position(&mut self) -> Option<ClockReading> {
        *self.clock.lock().unwrap()
    }

    fn has_clock(&self) -> bool {
        !self.clockless
    }
}

/// What was told of the parts, its times left out: they are the passes' own.
pub(super) type Told = Played<()>;

/// A source of parts: its lane, its controls and what is told of it.
pub(super) struct Source {
    pub(super) lane: PartLane,
    pub(super) control: PartControl,
    pub(super) told: Receiver<Told>,
}

/// A mixer on a manual device with the source of parts, and a lane of sounds outside
/// them on another. A probe is a second source of parts, behind them. A last one, on which
/// no part is registered, tells when the delivery thread has delivered everything
/// sent before: a room asked back on it is given back at once, whatever the device
/// does.
pub(super) struct Harness {
    pub(super) device: ManualDevice,
    pub(super) lane: PartLane,
    pub(super) control: PartControl,
    told: Receiver<Told>,
    /// Everything told of the parts, with its times.
    pub(super) timed: Arc<Mutex<Vec<Played>>>,
    /// Everything taken from `told`, for the failure messages.
    taken: RefCell<Vec<Told>>,
    pub(super) sounds: Lane,
    /// What `sounds` plays on, beside `device`.
    pub(super) beside: ManualDevice,
    pub(super) sounds_ended: Receiver<SoundEnded>,
    pub(super) probe: Source,
    fence: Source,
    /// What records the played sound to a file: the mixer's tap, unless the test
    /// gave one of its own.
    pub(super) sound: SoundRecorder,
    /// Has the passes so far written, where the mixer records.
    pub(super) passes: Option<PassRecorder>,
    pub(super) mixer: Bounded,
}

/// A running mixer whose drop, which joins its threads, fails at [`WAIT`] rather
/// than wait for ever for an audio thread that does not end.
pub(super) struct Bounded(Option<Mixer>);

impl Bounded {
    pub(super) fn of(
        builder: MixerBuilder,
        device: SoundDevice,
        ended: SoundListener,
    ) -> (Self, Lane) {
        let started = builder.start_with_sounds(device, ended);
        let (mixer, lane) = started.expect("the mixer starts");
        (Self(Some(mixer)), lane)
    }

    pub(super) fn underruns(&self) -> u64 {
        self.0.as_ref().expect("it runs until its drop").underruns()
    }
}

impl Drop for Bounded {
    fn drop(&mut self) {
        let mixer = self.0.take();
        let (done, ended) = mpsc::channel();
        std::thread::spawn(move || {
            drop(mixer);
            let _ = done.send(());
        });
        let ended = ended.recv_timeout(WAIT);
        // A test that has failed already says why.
        if !std::thread::panicking() {
            assert_eq!(ended, Ok(()), "the mixer ends within {WAIT:?}");
        }
    }
}

fn untimed(played: Played) -> Told {
    match played {
        Played::Started {
            generation,
            at: _,
            clocked,
        } => Played::Started {
            generation,
            at: (),
            clocked,
        },
        Played::Heard { generation, at } => Played::Heard {
            generation,
            at: at.map(|_| ()),
        },
        Played::Mark {
            generation,
            mark,
            at: _,
        } => Played::Mark {
            generation,
            mark,
            at: (),
        },
        Played::Finished { generation, at: _ } => Played::Finished { generation, at: () },
        Played::Room(room) => Played::Room(room),
        Played::SoundEnded(sound) => Played::SoundEnded(sound),
        Played::Lost { through } => Played::Lost { through },
    }
}

fn source(builder: &mut MixerBuilder, timed: Arc<Mutex<Vec<Played>>>) -> Source {
    let (tell, told) = mpsc::channel();
    let (lane, control) = builder.parts(Box::new(move |played| {
        timed.lock().unwrap().push(played);
        let _ = tell.send(untimed(played));
    }));
    Source {
        lane,
        control,
        told,
    }
}

/// A device without a clock, as the silent device is.
pub(super) fn clockless() -> ManualDevice {
    ManualDevice {
        clockless: true,
        ..ManualDevice::default()
    }
}

pub(super) fn harness() -> Harness {
    harness_on(clockless(), None)
}

pub(super) fn harness_on(device: ManualDevice, tap: Option<Box<dyn AudioTap>>) -> Harness {
    harness_recorded(device, tap, None)
}

/// A harness whose device is kept awake for `awake`.
pub(super) fn harness_awake(device: ManualDevice, awake: Duration) -> Harness {
    harness_of(device, None, None, awake)
}

/// The device stops once it has nothing to play.
pub(super) fn never_awake() -> PlayerConfig {
    PlayerConfig {
        awake_seconds: AwakeSeconds::new(0),
        ..PlayerConfig::default()
    }
}

/// A harness whose mixer records through `recorder`, when given.
pub(super) fn harness_recorded(
    device: ManualDevice,
    tap: Option<Box<dyn AudioTap>>,
    recorder: Option<&'static verbatim_recording::recorder::Recorder>,
) -> Harness {
    harness_of(device, tap, recorder, Duration::ZERO)
}

/// A harness whose mixer has `device` as the one chosen, and keeps it awake for
/// `awake`.
pub(super) fn harness_of(
    device: ManualDevice,
    tap: Option<Box<dyn AudioTap>>,
    recorder: Option<&'static verbatim_recording::recorder::Recorder>,
    awake: Duration,
) -> Harness {
    let made = device.clone();
    // As from a settings file, so that its device is seen to reach the one made.
    let settings = AudioConfig {
        output_device: device.output.device.clone(),
        skip_audio_effects: device.output.skip_effects,
        ..AudioConfig::default()
    };
    let chosen = settings.player();
    let mut builder = MixerBuilder::new(Box::new(device.clone()), PCM, &chosen, move |player| {
        assert_eq!(
            player.output, made.output,
            "it is made for the settings' output"
        );
        Box::new(made)
    });
    builder.keep_awake_for(awake);
    let passes = recorder.and_then(|recorder| {
        builder
            .record(recorder, |_| 7)
            .expect("the delivery thread's event")
    });
    let timed = Arc::default();
    let Source {
        lane,
        control,
        told,
    } = source(&mut builder, Arc::clone(&timed));
    let (ended, sounds_ended): (Sender<SoundEnded>, _) = mpsc::channel();
    let beside = clockless();
    let made = beside.clone();
    let probe = source(&mut builder, Arc::default());
    let fence = source(&mut builder, Arc::default());
    let sound = builder
        .record_sound(|_| 7)
        .expect("the sound file's thread");
    if let Some(tap) = tap {
        builder.tap(tap);
    }
    let (mixer, sounds) = Bounded::of(
        builder,
        SoundDevice::new(&beside, move || Box::new(made)),
        Box::new(move |sound| {
            let _ = ended.send(sound);
        }),
    );
    Harness {
        device,
        lane,
        control,
        told,
        timed,
        taken: RefCell::default(),
        sounds,
        beside,
        sounds_ended,
        probe,
        fence,
        sound,
        passes,
        mixer,
    }
}

pub(super) fn part(number: u32) -> OutputGeneration {
    OutputGeneration(number)
}

/// Samples whose value tells which frame of the test they are.
pub(super) fn samples(count: usize, value: i16) -> Vec<i16> {
    vec![value; count]
}

/// `count` frames of `value` as the device is given them.
pub(super) fn frames(count: usize, value: i16) -> Vec<f32> {
    vec![level(value); count]
}

/// The device sample [`Harness::say`] writes: 1,000 as 16-bit audio.
pub(super) const SPOKEN: f32 = 1_000.0 / 32_768.0;

pub(super) fn started(number: u32) -> Told {
    Played::Started {
        generation: part(number),
        at: (),
        clocked: false,
    }
}

pub(super) fn marked(number: u32, mark: u32) -> Told {
    Played::Mark {
        generation: part(number),
        mark: SpeechMark(mark),
        at: (),
    }
}

pub(super) fn finished(number: u32) -> Told {
    Played::Finished {
        generation: part(number),
        at: (),
    }
}

pub(super) fn room(number: u32) -> Told {
    Played::Room(RoomNumber(u64::from(number)))
}

pub(super) fn lost(through: u32) -> Told {
    Played::Lost {
        through: part(through),
    }
}

impl Harness {
    pub(super) fn register(&mut self, number: u32) {
        self.lane.register(part(number)).unwrap();
    }

    pub(super) fn audio(&mut self, number: u32, frames: usize, value: i16) {
        let samples = samples(frames, value);
        self.lane.frames(part(number), PCM, &samples).unwrap();
    }

    pub(super) fn mark(&mut self, number: u32, mark: u32) {
        self.lane.mark(part(number), SpeechMark(mark)).unwrap();
    }

    pub(super) fn finish(&mut self, number: u32) {
        self.lane.finish(part(number)).unwrap();
    }

    /// Finishes the part, and asks the room of its number back.
    pub(super) fn end(&mut self, number: u32) {
        self.finish(number);
        self.lane.room(RoomNumber(u64::from(number))).unwrap();
    }

    /// Gives the part `number` whole.
    pub(super) fn say(&mut self, number: u32, frames: usize) {
        self.register(number);
        self.audio(number, frames, 1_000);
        self.finish(number);
    }

    /// Gives the part `number` whole, and asks the room of its number back.
    pub(super) fn speak(&mut self, number: u32, frames: usize, value: i16) {
        self.register(number);
        self.audio(number, frames, value);
        self.end(number);
    }

    /// The part `number` is given, and heard whole.
    pub(super) fn is_heard(&mut self, number: u32) {
        let before = self.device.written().len();
        self.speak(number, 10, 2_000);
        self.play(10);
        let told = [self.next(), self.next(), self.next()];
        assert_eq!(told, [started(number), finished(number), room(number)]);
        self.nothing_more();
        assert_frames(&self.device.written()[before..], &frames(10, 2_000));
    }

    /// Plays `sound` outside every part as the sound `id`.
    pub(super) fn play_sound(&mut self, id: u64, sound: &verbatim_audio::Sound, gain: f32) {
        let played = self.sounds.play(UtteranceId(id), sound, gain);
        played.expect("the lane takes it");
    }

    /// Chooses `output`. What it gives is told what became of it.
    pub(super) fn choose(&mut self, output: OutputChoice) -> Receiver<DeviceOpened> {
        let (answer, answered) = answer();
        let taken = self.sounds.change_device(output, answer);
        taken.expect("the lane takes it");
        answered
    }

    /// The next sound's end is `id`'s, as `ending`.
    pub(super) fn sound_ends(&self, id: u64, ending: UtteranceEnding) {
        let sound = UtteranceId(id);
        let told = self.sounds_ended.recv_timeout(WAIT);
        assert_eq!(told, Ok(SoundEnded { sound, ending }));
    }

    /// Keeps the mixer from its next pass until the device is released, so
    /// that one pass takes all that is given meanwhile. Returns its waits so far.
    pub(super) fn hold(&self) -> u64 {
        self.device.settle();
        self.device.hold();
        self.device.waits()
    }

    /// What is told next of the parts. Fails at [`WAIT`] with the device's state
    /// and all told before, so the failure says how far playback got.
    pub(super) fn next(&self) -> Told {
        let told = self.told.recv_timeout(WAIT).unwrap_or_else(|error| {
            let device = self.device.state.0.lock().unwrap().describe();
            panic!(
                "something is told of the parts: {error:?}; device: {device}; so far: {:?}",
                self.taken.borrow()
            )
        });
        self.taken.borrow_mut().push(told);
        told
    }

    /// Plays all that is given until `last` is told: everything told till then.
    pub(super) fn play_until(&self, last: Told) -> Vec<Told> {
        let deadline = Instant::now() + WAIT;
        let mut told = Vec::new();
        loop {
            assert!(
                Instant::now() < deadline,
                "{last:?} is told; so far {told:?}"
            );
            self.device.play(10);
            while let Ok(next) = self.told.recv_timeout(Duration::from_millis(1)) {
                told.push(next);
                if next == last {
                    return told;
                }
            }
        }
    }

    /// Returns once the delivery thread has delivered everything the mixer
    /// sent before now.
    pub(super) fn delivered(&mut self) {
        self.fence.lane.room(RoomNumber(0)).unwrap();
        let back = self.fence.told.recv_timeout(WAIT);
        assert_eq!(back, Ok(room(0)), "the fence's room is given back");
    }

    /// Takes the next `count` told of the parts, and asserts that nothing follows.
    pub(super) fn nothing_after(&mut self, count: usize) {
        for _ in 0..count {
            self.next();
        }
        self.nothing_more();
    }

    /// Asserts that the mixer, having done everything the test asked of it
    /// so far, told nothing more of the parts.
    pub(super) fn nothing_more(&mut self) {
        self.device.settle();
        self.delivered();
        assert_eq!(self.told.try_recv(), Err(mpsc::TryRecvError::Empty));
    }

    /// How many times `push` wakes the audio thread.
    pub(super) fn wakes(&mut self, push: impl FnOnce(&mut Self)) -> u32 {
        let before = self.device.state.0.lock().unwrap().wakes;
        push(self);
        self.device.state.0.lock().unwrap().wakes - before
    }

    pub(super) fn stops(&self) -> u32 {
        self.device.state.0.lock().unwrap().stops
    }

    pub(super) fn play(&self, frames: u32) {
        play(&self.device, frames);
    }
}

/// Plays `frames` one at a time, each only once the mixer has written it
/// (a device cannot play what it has not been given), woken by each
/// write. Fails at [`WAIT`] for a frame the mixer never wrote, with the
/// device's state.
pub(super) fn play(device: &ManualDevice, frames: u32) {
    for frame in 1..=frames {
        let (state, condvar) = &*device.state;
        let state = state.lock().unwrap();
        let (mut state, wait) = condvar
            .wait_timeout_while(state, WAIT, |state| state.queued == 0)
            .unwrap();
        if wait.timed_out() {
            // Described, then let go, so the harness's drop finds the lock
            // unpoisoned.
            let device = state.describe();
            drop(state);
            panic!(
                "the mixer writes frame {frame} of {frames} to play within {WAIT:?}; device: {device}"
            );
        }
        state.queued -= 1;
        state.woken = true;
        condvar.notify_all();
    }
}

/// An answer to a chosen device, and where it is told.
pub(super) fn answer() -> (DeviceAnswer, Receiver<DeviceOpened>) {
    let (tell, answered) = mpsc::channel();
    let answer = DeviceAnswer::new(move |opened| {
        // The audio thread may answer none: the test then finds no answer.
        if std::thread::current().name() != Some("verbatim-audio") {
            let _ = tell.send(opened);
        }
    });
    (answer, answered)
}

/// The ending of a sound whose open was refused ([`ManualDevice::refuse_opens`]).
pub(super) fn no_device() -> UtteranceEnding {
    UtteranceEnding::Failed("audio device error: no render device".to_owned())
}
