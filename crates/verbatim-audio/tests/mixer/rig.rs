//! The rig: a device the test plays by hand, the mixer on it, and what the
//! mixer told.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::num::{NonZeroU32, NonZeroU64};
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use verbatim_audio::{
    AudioDevice, AudioError, AudioTap, ClockReading, DeviceEvents, DeviceFormat, DeviceNotices,
    Lane, Mixer, MixerBuilder, OpenError, OpenOn, PassRecorder, PcmFormat, PlaybackEvent,
    Published, Refusal, SoundRecorder, SourceControl, SpeechLane, Waker,
};
use verbatim_model::{Origin, TraceId, UtteranceEnding, UtteranceId};

/// Counts every allocation and free made on each thread, so the audio
/// thread's own can be read on it ([`ManualDevice`] copies them at each
/// write and wait).
struct Counting;

thread_local! {
    static ALLOCATIONS: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

fn count(made: u64, released: u64) {
    let _ = ALLOCATIONS.try_with(|counts| {
        let (allocations, frees) = counts.get();
        counts.set((allocations + made, frees + released));
    });
}

// SAFETY: every call is passed on to the system allocator unchanged; the
// counting touches only a constant-initialized thread-local, which never
// allocates.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(1, 0);
        // SAFETY: as the caller's contract for `alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(0, 1);
        // SAFETY: as the caller's contract for `dealloc`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(1, 0);
        // SAFETY: as the caller's contract for `alloc_zeroed`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(1, 1);
        // SAFETY: as the caller's contract for `realloc`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// One frame per millisecond, mono, a ten-frame device queue: small numbers
/// that make positions easy to follow. A source may then run 50 frames
/// ahead of playback (the queue plus the mixer's 40 ms).
pub(super) const FORMAT: DeviceFormat = DeviceFormat {
    sample_rate: std::num::NonZeroU32::new(1_000).unwrap(),
    channels: std::num::NonZeroU16::new(1).unwrap(),
    buffer_frames: std::num::NonZeroU32::new(10).unwrap(),
};

pub(super) const PCM: PcmFormat = PcmFormat::mono(std::num::NonZeroU32::new(1_000).unwrap());

pub(super) const WAIT: Duration = Duration::from_secs(5);

/// What an open that has begun does.
#[derive(Default)]
enum Opening {
    /// Returns at once.
    #[default]
    Free,
    /// Returns once the test lets it.
    Held,
}

#[derive(Default)]
pub(super) struct DeviceState {
    pub(super) queued: u32,
    /// Every frame the mixer has written, in order.
    pub(super) written: Vec<f32>,
    pub(super) stops: u32,
    woken: bool,
    /// The mixer's wait ignores wakes until released.
    held: bool,
    /// How many times the mixer has begun to wait for the device: once at
    /// the end of every pass, when it has done all it could.
    waits: u64,
    /// Whether the mixer is in a wait now, between beginning it and
    /// returning from it.
    in_wait: bool,
    /// The time limit of every wait the mixer has begun, in order.
    pub(super) wait_limits: Vec<Duration>,
    /// How many times the mixer has opened the device.
    pub(super) opens: u32,
    /// Whether an open that has begun returns.
    opening: Opening,
}

impl DeviceState {
    /// What a failed wait reports of the device: everything but the
    /// written samples themselves, which are counted.
    fn describe(&self) -> String {
        format!(
            "queued {}, written {} frames, stops {}, waits {}, in a wait {}, woken {}, held {}, opens {}",
            self.queued,
            self.written.len(),
            self.stops,
            self.waits,
            self.in_wait,
            self.woken,
            self.held,
            self.opens
        )
    }
}

/// A device that plays only when the test says so.
#[derive(Clone)]
pub(super) struct ManualDevice {
    pub(super) state: Arc<(Mutex<DeviceState>, Condvar)>,
    pub(super) reopen: Arc<AtomicBool>,
    /// The next poll fails, as a device that was unplugged does.
    pub(super) fail: Arc<AtomicBool>,
    /// The next write fails, as a device invalidated under it does.
    pub(super) fail_write: Arc<AtomicBool>,
    /// Every wait fails at once, as one on a handle that is no live event
    /// does.
    pub(super) fail_wait: Arc<AtomicBool>,
    /// The format the device comes back in when reopened, if not [`FORMAT`].
    pub(super) reopened_format: Arc<Mutex<Option<DeviceFormat>>>,
    /// What the device's clock reads, if it has one.
    pub(super) clock: Arc<Mutex<Option<ClockReading>>>,
    /// The device has no clock, as the silent device has none.
    pub(super) clockless: bool,
    /// What the next opens come to that do not succeed, in order.
    pub(super) open_failures: Arc<Mutex<VecDeque<OpenError>>>,
    /// The retry of a failed open is due.
    pub(super) retry: Arc<AtomicBool>,
    /// Why the mixer has let go of the device's streams, in order.
    pub(super) refusals: Arc<Mutex<Vec<Refusal>>>,
    /// The audio thread's allocations and frees, as counted at its last
    /// write or wait.
    pub(super) allocations: Arc<(AtomicU64, AtomicU64)>,
    /// The production notices, which the test notifies as Windows would.
    pub(super) notices: DeviceNotices,
}

impl Default for ManualDevice {
    fn default() -> Self {
        let state: Arc<(Mutex<DeviceState>, Condvar)> = Arc::default();
        let woken = Arc::clone(&state);
        Self {
            state,
            reopen: Arc::default(),
            fail: Arc::default(),
            fail_write: Arc::default(),
            fail_wait: Arc::default(),
            reopened_format: Arc::default(),
            clock: Arc::default(),
            clockless: false,
            open_failures: Arc::default(),
            retry: Arc::default(),
            refusals: Arc::default(),
            allocations: Arc::default(),
            notices: DeviceNotices::new(
                Arc::new(move || {
                    let (state, condvar) = &*woken;
                    state.lock().unwrap().woken = true;
                    condvar.notify_all();
                }),
                verbatim_recording::recorder::unrecorded(),
            ),
        }
    }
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

    /// A device whose next opens fail with `failures`, in order.
    pub(super) fn failing(failures: impl IntoIterator<Item = OpenError>) -> Self {
        let device = Self::default();
        device.open_failures.lock().unwrap().extend(failures);
        device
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

    /// Has the retry of the open that failed be due, and wakes the mixer.
    pub(super) fn retry(&self) {
        self.retry.store(true, Ordering::SeqCst);
        self.play(0);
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
        let (allocations, frees) = ALLOCATIONS.with(Cell::get);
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
        let deadline = std::time::Instant::now() + WAIT;
        loop {
            let waiting = state.in_wait && !state.woken;
            if waiting && state.waits >= target {
                return;
            }
            if waiting {
                state.woken = true;
                condvar.notify_all();
            }
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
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
        Arc::new(move || device.play(0))
    }
}

impl AudioDevice for ManualDevice {
    fn open(&mut self, on: OpenOn) -> Result<DeviceFormat, OpenError> {
        self.reopen.store(false, Ordering::SeqCst);
        self.retry.store(false, Ordering::SeqCst);
        self.notices.opening(on);
        {
            let (state, condvar) = &*self.state;
            let mut state = state.lock().unwrap();
            state.queued = 0;
            state.opens += 1;
            // For `wait_opened`, which waits on the same condition variable.
            condvar.notify_all();
            let (_state, wait) = condvar
                .wait_timeout_while(state, WAIT, |state| matches!(state.opening, Opening::Held))
                .unwrap();
            assert!(!wait.timed_out(), "the test lets the open return");
        }
        if let Some(error) = self.open_failures.lock().unwrap().pop_front() {
            // Its retry is due when the test says so, never by time.
            self.notices.failed(None);
            return Err(error);
        }
        self.notices.opened();
        Ok(self.reopened_format.lock().unwrap().unwrap_or(FORMAT))
    }

    fn refuse(&mut self, refusal: Refusal) {
        self.stop();
        self.refusals.lock().unwrap().push(refusal);
        match refusal {
            Refusal::Format => self.notices.refused(),
            Refusal::Stream => self.notices.failed(None),
        }
    }

    fn queued_frames(&mut self) -> Result<u32, AudioError> {
        if self.fail.swap(false, Ordering::SeqCst) {
            return Err(AudioError::Device("the device was unplugged".to_owned()));
        }
        Ok(self.state.0.lock().unwrap().queued)
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        self.count_allocations();
        if self.fail_write.swap(false, Ordering::SeqCst) {
            return Err(AudioError::Device("the device was invalidated".to_owned()));
        }
        let (state, condvar) = &*self.state;
        let mut state = state.lock().unwrap();
        state.queued += u32::try_from(samples.len()).unwrap();
        state.written.extend_from_slice(samples);
        // For `wait_written`, which waits on the same condition variable.
        condvar.notify_all();
        Ok(())
    }

    fn start(&mut self) -> Result<(), AudioError> {
        Ok(())
    }

    fn stop(&mut self) {
        let mut state = self.state.0.lock().unwrap();
        state.queued = 0;
        state.stops += 1;
    }

    fn wait(&mut self, timeout: Duration) -> Result<(), AudioError> {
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
        state.wait_limits.push(timeout);
        // For `settle`, which waits on the same condition variable.
        condvar.notify_all();
        let (mut state, _) = condvar
            .wait_timeout_while(state, timeout, |state| !state.woken || state.held)
            .unwrap();
        state.woken = false;
        state.in_wait = false;
        Ok(())
    }

    fn needs_reopen(&self) -> Option<OpenOn> {
        if self.retry.load(Ordering::SeqCst) {
            return Some(OpenOn::Retry);
        }
        let reopen = self.reopen.load(Ordering::SeqCst);
        reopen
            .then_some(OpenOn::Evidence)
            .or_else(|| self.notices.needs_reopen())
    }

    fn clock_position(&mut self) -> Option<ClockReading> {
        *self.clock.lock().unwrap()
    }

    fn has_clock(&self) -> bool {
        !self.clockless
    }
}

/// A mixer on a manual device with three sources: speech, with the synth
/// thread's lane, a lane of sounds and the queue thread's control; events,
/// with a lane of sounds; and a probe, a second source of speech. A fourth, cut
/// before the mixer starts, tells when the delivery thread has delivered
/// everything sent before: what is registered on it from before the cut ends at
/// once, whatever the device does.
pub(super) struct Harness {
    pub(super) device: ManualDevice,
    pub(super) lane: SpeechLane,
    pub(super) sounds: Lane,
    pub(super) control: SourceControl,
    events: Receiver<PlaybackEvent>,
    /// Every event [`next`](Self::next) has taken, for its failure message.
    received: RefCell<Vec<PlaybackEvent>>,
    pub(super) earcons: Lane,
    pub(super) earcon_events: Receiver<PlaybackEvent>,
    pub(super) probe: SpeechLane,
    pub(super) probed: Receiver<UtteranceId>,
    cut: SpeechLane,
    ended_cut: Receiver<PlaybackEvent>,
    cuts: u64,
    /// What records the played sound to a file: the mixer's tap, unless the test
    /// gave one of its own.
    pub(super) sound: SoundRecorder,
    /// Has the passes so far written, where the mixer records.
    pub(super) passes: Option<PassRecorder>,
    pub(super) mixer: Mixer,
}

/// A listener that sends every event to the receiver returned with it.
pub(super) fn listener() -> (verbatim_audio::PlaybackListener, Receiver<PlaybackEvent>) {
    let (sender, events) = mpsc::channel();
    let sender = Mutex::new(sender);
    (
        Arc::new(move |event, _| {
            let _ = sender.lock().unwrap().send(event);
        }),
        events,
    )
}

pub(super) fn harness() -> Harness {
    harness_on(ManualDevice::default(), None)
}

/// The format of a device that has opened.
#[track_caller]
pub(super) fn opened(published: Published) -> DeviceFormat {
    let Published::Open { format, .. } = published else {
        panic!("no device has opened: {published:?}");
    };
    format
}

pub(super) fn harness_on(device: ManualDevice, tap: Option<Box<dyn AudioTap>>) -> Harness {
    harness_recorded(device, tap, None)
}

/// A harness on a device whose first opens fail with `failures`, in order, once
/// the first has returned and the mixer waits.
pub(super) fn opening(failures: impl IntoIterator<Item = OpenError>) -> Harness {
    let harness = harness_on(ManualDevice::failing(failures), None);
    harness.device.settle();
    harness
}

/// A harness whose mixer records through `recorder`, when given.
pub(super) fn harness_recorded(
    device: ManualDevice,
    tap: Option<Box<dyn AudioTap>>,
    recorder: Option<&'static verbatim_recording::recorder::Recorder>,
) -> Harness {
    let made = device.clone();
    let mut builder = MixerBuilder::new(Box::new(device.clone()), move || Box::new(made));
    let passes = recorder.and_then(|recorder| {
        builder
            .record(recorder, |_| 7)
            .expect("the delivery thread's event")
    });
    let (speech_listener, events) = listener();
    let speech = builder.source(speech_listener).expect("a source");
    let control = builder.control(speech);
    let lane = builder.speech_lane(speech);
    let sounds = builder.lane(speech);
    let (earcon_listener, earcon_events) = listener();
    let earcon_source = builder.source(earcon_listener).expect("a source");
    let earcons = builder.lane(earcon_source);
    let (probe_tx, probed) = mpsc::channel();
    let probe_tx = Mutex::new(probe_tx);
    let probe_source = builder
        .source(Arc::new(move |event, _| {
            if let PlaybackEvent::Ended { utterance, .. } = event {
                let _ = probe_tx.lock().unwrap().send(utterance);
            }
        }))
        .expect("a source");
    let probe = builder.speech_lane(probe_source);
    let (cut_listener, ended_cut) = listener();
    let cut_source = builder.source(cut_listener).expect("a source");
    let cut = builder.speech_lane(cut_source);
    builder.control(cut_source).cancel();
    let sound = builder
        .record_sound(|_| 7)
        .expect("the sound file's thread");
    if let Some(tap) = tap {
        builder.tap(tap);
    }
    let mixer = builder.start().expect("the mixer starts");
    Harness {
        device,
        lane,
        sounds,
        control,
        events,
        received: RefCell::default(),
        earcons,
        earcon_events,
        probe,
        probed,
        cut,
        ended_cut,
        cuts: 0,
        sound,
        passes,
        mixer,
    }
}

pub(super) fn utterance(id: u64) -> UtteranceId {
    UtteranceId(id)
}

/// Samples whose value tells which frame of the test they are.
pub(super) fn samples(count: usize, value: i16) -> Vec<i16> {
    vec![value; count]
}

/// The device sample [`Harness::speak`] writes: 1,000 as 16-bit audio.
pub(super) const SPOKEN: f32 = 1_000.0 / 32_768.0;

/// The trace tests number `number`.
pub(super) fn trace(number: u64) -> TraceId {
    let number = NonZeroU64::new(number).expect("a trace's number is not zero");
    TraceId::new(Origin::Core(NonZeroU32::MIN), number)
}

impl Harness {
    /// Registers utterance `id`, on the trace of its number, under the source's cancel generation now.
    pub(super) fn register(&mut self, id: u64) -> TraceId {
        let trace = trace(id);
        let generation = self.control.generation();
        self.lane.register(utterance(id), trace, generation);
        trace
    }

    pub(super) fn write(&mut self, id: u64, frames: usize) -> ControlFlow<()> {
        self.lane.write(utterance(id), PCM, &samples(frames, 1_000))
    }

    pub(super) fn speak(&mut self, id: u64, frames: usize) -> TraceId {
        self.speak_at(id, frames, 1_000)
    }

    /// Speaks `frames` frames of the 16-bit sample `value`.
    pub(super) fn speak_at(&mut self, id: u64, frames: usize, value: i16) -> TraceId {
        let trace = self.register(id);
        assert!(
            self.lane
                .write(utterance(id), PCM, &samples(frames, value))
                .is_continue()
        );
        self.lane.finish(utterance(id));
        trace
    }

    /// The next speech event. Fails at [`WAIT`] with the device's state
    /// and every event taken before, so the failure says how far playback
    /// got.
    pub(super) fn next(&self) -> PlaybackEvent {
        let event = self.events.recv_timeout(WAIT).unwrap_or_else(|error| {
            let device = self.device.state.0.lock().unwrap().describe();
            panic!(
                "a playback event arrives: {error:?}; device: {device}; events so far: {:?}",
                self.received.borrow()
            )
        });
        self.received.borrow_mut().push(event.clone());
        event
    }

    /// Returns once the delivery thread has delivered everything the mixer
    /// sent before now: the ending of an utterance cut already, told in the pass
    /// that takes it, is delivered after all of it.
    fn delivered(&mut self) {
        self.cuts += 1;
        let trace = trace(self.cuts);
        self.cut.register(utterance(self.cuts), trace, 0);
        assert_eq!(
            self.ended_cut.recv_timeout(WAIT),
            Ok(ended(self.cuts, trace, UtteranceEnding::Cancelled)),
            "the cut utterance's ending is delivered"
        );
    }

    /// Asserts that the mixer, having done everything the test asked of it
    /// so far, reported nothing more.
    pub(super) fn nothing_more(&mut self) {
        self.device.settle();
        self.delivered();
        assert_eq!(
            self.events.try_recv().ok(),
            None,
            "no further playback event"
        );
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

pub(super) fn ended(id: u64, trace: TraceId, ending: UtteranceEnding) -> PlaybackEvent {
    PlaybackEvent::Ended {
        utterance: utterance(id),
        trace_id: trace,
        ending,
    }
}

/// The ending of what no device could play.
pub(super) fn no_device() -> UtteranceEnding {
    UtteranceEnding::Failed("no audio device can play".to_owned())
}

pub(super) fn started(id: u64, trace: TraceId) -> PlaybackEvent {
    PlaybackEvent::Started {
        utterance: utterance(id),
        trace_id: trace,
        clocked: true,
    }
}
