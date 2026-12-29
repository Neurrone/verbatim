//! Making a mixer: its sources, its lanes, and the threads it starts.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::channel;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rtrb::{Consumer, Producer, RingBuffer};
use verbatim_recording::recorder::Recorder;
use verbatim_settings::{AwakeSeconds, PlayerConfig};

use super::lane::{Lane, Ring};
use super::part_lane::{Controls, PartControl, PartLane, PlayedListener, RING};
use super::run::{AudioLoop, Device, Pass, Queue, SourceRun};
use super::sounds::{self, Lines, Recording, SoundDevice, SoundListener};
use super::state::Stream;
use super::store::SourceState;
use super::timed::{REPORTS, Timed};
use super::{
    AudioTap, Mixer, OUTBOUND, PassRecorder, SOUND_RECORDS, Shared, delivery, passes, records,
    recover,
};
use crate::{
    AudioDevice, AudioError, DeviceEvents, MIX, PcmFormat, Signal, SilentDevice, SilentWake,
    SoundRecorder, wav,
};

/// Builds the mixer: its sources, each thread's lane and the controls of the
/// parts, all made before the audio thread starts.
pub struct MixerBuilder {
    events: Box<dyn DeviceEvents>,
    player: PlayerConfig,
    /// How long the device is kept awake, as `player` says.
    pub(super) awake: Duration,
    make: MakeDevice,
    pub(super) shared: Arc<Shared>,
    pub(super) sources: Vec<BuiltSource>,
    pub(super) tap: Option<Box<dyn AudioTap>>,
    /// What writes the sound file, which the lane of sounds is given too.
    sound_file: Option<SoundRecorder>,
    /// For the lane of sounds, while the run is recorded.
    lines: Option<Lines>,
    on_audio_thread: Arc<dyn Fn() + Send + Sync>,
    on_delivery_thread: Option<Box<dyn FnOnce() + Send>>,
    /// The ring of the audio thread's records, while the run is recorded, and
    /// the delivery thread's event.
    recording: Option<(passes::Passes, passes::PassWriter, Arc<dyn Signal>)>,
}

/// How long a device is kept awake by `seconds` of the settings.
pub(super) fn awake_time(seconds: AwakeSeconds) -> Duration {
    Duration::from_secs(seconds.get().unsigned_abs().into())
}

/// Makes the mixer's device, as the settings say, on the audio thread, first.
type MakeDevice = Box<dyn FnOnce(&PlayerConfig) -> Box<dyn AudioDevice> + Send>;

pub(super) struct BuiltSource {
    listener: PlayedListener,
    lane: Consumer<records::Record>,
    controls: Arc<Controls>,
}

impl MixerBuilder {
    /// A mixer to play through the device `make` makes, which it runs
    /// first on the audio thread, so the device is made, used and dropped
    /// there, and opens a stream when something wants to play. `format` is what the
    /// mixer renders for its whole run, [`MIX`] but in a test. `events` are what
    /// its other threads need of the device before it exists: its waker and its
    /// kind of event. The audio thread is made from `player`, and `make` is given
    /// the same.
    ///
    /// A device made on another thread and moved in does not compile for a
    /// device bound to the audio thread, such as the WASAPI one, which is
    /// not `Send`.
    #[must_use]
    pub fn new(
        events: Box<dyn DeviceEvents>,
        format: PcmFormat,
        player: &PlayerConfig,
        make: impl FnOnce(&PlayerConfig) -> Box<dyn AudioDevice> + Send + 'static,
    ) -> Self {
        let shared = Arc::new(Shared {
            waker: events.waker(),
            shutdown: AtomicBool::new(false),
            format,
            underruns: AtomicU64::new(0),
        });
        Self {
            events,
            player: player.clone(),
            awake: awake_time(player.awake_seconds),
            make: Box::new(make),
            shared,
            sources: Vec::new(),
            tap: None,
            sound_file: None,
            lines: None,
            on_audio_thread: Arc::new(|| {}),
            on_delivery_thread: None,
            recording: None,
        }
    }

    /// Records each pass that writes frames or finds an underrun, and what
    /// became of each stream, through `recorder`, placing each pass's time
    /// on the run's clock with `clock`. What it gives has the passes so far
    /// written. A recorder that is off records nothing, and no ring is made.
    ///
    /// # Errors
    ///
    /// The delivery thread's event cannot be made.
    pub fn record(
        &mut self,
        recorder: &'static Recorder,
        clock: fn(Instant) -> u64,
    ) -> Result<Option<PassRecorder>, AudioError> {
        let wake = self.events.signal()?;
        let made = passes::ends(recorder, clock, Arc::clone(&wake));
        Ok(made.map(|(passes, writer, asks)| {
            self.lines = Some(Lines { recorder, clock });
            self.recording = Some((passes, writer, wake));
            asks
        }))
    }

    /// A mixer that plays real-time silence ([`SilentDevice`]), for a test that
    /// chooses it: no other mixer ever plays it.
    #[must_use]
    pub fn silent(player: &PlayerConfig) -> Self {
        let wake = SilentWake::default();
        Self::new(Box::new(wake.clone()), MIX, player, move |_| {
            Box::new(SilentDevice::waking(wake))
        })
    }

    /// Has the device kept awake for `awake` in place of the settings' whole
    /// seconds.
    #[cfg(feature = "test-support")]
    pub fn keep_awake_for(&mut self, awake: Duration) {
        self.awake = awake;
    }

    /// Adds the source of the speech reducer's parts, whose playback `listener`
    /// is told: its lane and its controls.
    pub fn parts(&mut self, listener: PlayedListener) -> (PartLane, PartControl) {
        let ring = usize::try_from(RING).unwrap_or(usize::MAX);
        let (records, taken) = RingBuffer::new(ring);
        let controls = Arc::new(Controls::default());
        self.sources.push(BuiltSource {
            listener,
            lane: taken,
            controls: Arc::clone(&controls),
        });
        let shared = Arc::clone(&self.shared);
        let lane = PartLane {
            lane: Ring {
                shared: Arc::clone(&shared),
                waker: Arc::clone(&shared.waker),
                records,
            },
            converter: None,
            converted: Vec::new(),
        };
        (lane, PartControl { shared, controls })
    }

    /// Gives `tap` every frame once it has played (decision D16): a copy of
    /// exactly what was heard, in order, for recording. Frames written to
    /// the device and then discarded (an interrupt, a reopen) never reach
    /// it.
    pub fn tap(&mut self, tap: Box<dyn AudioTap>) {
        self.tap = Some(tap);
    }

    /// Makes the tap that records what is played to a file while what this gives
    /// turns it on, its times placed on the run's clock with `clock`, in
    /// microseconds, with the thread that writes the file; without that thread the
    /// mixer plays all the same, and each stop of a file says that none was written.
    ///
    /// # Errors
    ///
    /// Its event cannot be made; the mixer needs one of its own.
    pub fn record_sound(&mut self, clock: fn(Instant) -> u64) -> Result<SoundRecorder, AudioError> {
        let wake = self.events.signal()?;
        let format = self.shared.format;
        let (tap, recorder) = wav::sound(wake, format, clock, std::thread::Builder::new());
        self.tap(Box::new(tap));
        self.sound_file = Some(recorder.clone());
        Ok(recorder)
    }

    /// Runs `start` on the audio thread, and on that of the lane of sounds, before
    /// its device is made: for the application to have it scheduled ahead of ordinary
    /// work, whichever device plays. At normal priority on a busy machine it waits its turn
    /// for longer than the device's queue lasts, so everything heard has gaps
    /// and every ending is late.
    pub fn on_audio_thread(&mut self, start: Arc<dyn Fn() + Send + Sync>) {
        self.on_audio_thread = start;
    }

    /// Runs `start` on the delivery thread before it delivers anything:
    /// for the application to raise its priority, since it only moves
    /// messages.
    pub fn on_delivery_thread(&mut self, start: Box<dyn FnOnce() + Send>) {
        self.on_delivery_thread = Some(start);
    }

    /// Starts the audio thread and the delivery thread, and returns. No stream is opened
    /// until something wants to play. Where one cannot start, those that have are stopped,
    /// as the mixer's drop stops them.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Device`] when a thread cannot start.
    pub fn start(self) -> Result<Mixer, AudioError> {
        self.start_asked(RingBuffer::new(0).1)
    }

    /// Starts the mixer as [`start`](Self::start) does, with its one lane of sounds tied
    /// to no utterance, for one thread, played on `device` by a thread of its own, which
    /// tells `ended` each one's end. It holds a fixed number of sounds, and one that finds
    /// it full is not played.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Device`] when a thread cannot start.
    pub fn start_with_sounds(
        self,
        device: SoundDevice,
        ended: SoundListener,
    ) -> Result<(Mixer, Lane), AudioError> {
        let (sounds, taken) = RingBuffer::new(SOUND_RECORDS);
        let (audio, asked) = RingBuffer::new(SOUND_RECORDS);
        let shared = Arc::clone(&self.shared);
        let waker = Arc::clone(&device.waker);
        let lane = Lane {
            sounds: Ring {
                shared: Arc::clone(&shared),
                waker: Arc::clone(&waker),
                records: sounds,
            },
            audio: Ring {
                shared: Arc::clone(&shared),
                waker: Arc::clone(&shared.waker),
                records: audio,
            },
        };
        let recording = Recording {
            lines: self.lines,
            file: self.sound_file.clone(),
        };
        let start = Arc::clone(&self.on_audio_thread);
        let mut mixer = self.start_asked(asked)?;
        let thread = spawn("verbatim-sounds", move || {
            start();
            sounds::run(device, taken, ended, shared, recording);
        })?;
        mixer.sounds = Some((waker, thread));
        Ok((mixer, lane))
    }

    /// Starts the mixer, whose device is asked what `asked` holds.
    fn start_asked(self, asked: Consumer<records::Asked>) -> Result<Mixer, AudioError> {
        let Self {
            events,
            player,
            awake,
            make,
            shared,
            sources,
            tap,
            on_audio_thread,
            on_delivery_thread,
            recording,
            ..
        } = self;
        let (passes, writer, delivery) = match recording {
            Some((passes, writer, delivery)) => (Some(passes), Some(writer), delivery),
            None => (None, None, events.signal()?),
        };
        let (out, ring) = RingBuffer::new(OUTBOUND);
        let (reports, reported) = RingBuffer::new(REPORTS);
        let (tried, choices) = channel();
        let (mut audio, mut listeners) = audio_loop(&shared, awake, sources, out, &delivery, tap);
        audio.passes = passes;
        audio.asked = asked;
        let mut mixer = Mixer {
            shared: Arc::clone(&shared),
            delivery_wake: Arc::clone(&delivery),
            sounds: None,
            audio: None,
            delivery: None,
        };
        let waker = Arc::clone(&shared.waker);
        let signal = Arc::clone(&delivery);
        mixer.delivery = Some(spawn("verbatim-audio-events", move || {
            if let Some(start) = on_delivery_thread {
                start();
            }
            delivery::run(
                (ring, reported, &choices),
                &mut listeners,
                signal.as_ref(),
                &waker,
                writer,
            );
        })?);
        mixer.audio = Some(spawn("verbatim-audio", move || {
            on_audio_thread();
            audio_thread(
                audio,
                &mut Timed::new(make(&player), (reports, tried), delivery),
            );
        })?);
        Ok(mixer)
    }
}

/// Starts the thread `name`, which runs `run`.
fn spawn(name: &str, run: impl FnOnce() + Send + 'static) -> Result<JoinHandle<()>, AudioError> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(run)
        .map_err(|error| AudioError::Device(format!("start the thread {name}: {error}")))
}

/// The audio thread's state, before any stream opens: built from how long it keeps
/// the device awake and the builder's sources, each with its lane, with the outbound ring's
/// producer and the delivery thread's event; and each source's listener, in
/// order, for the delivery thread.
pub(super) fn audio_loop(
    shared: &Arc<Shared>,
    awake: Duration,
    sources: Vec<BuiltSource>,
    out: Producer<records::Outbound>,
    delivery: &Arc<dyn Signal>,
    tap: Option<Box<dyn AudioTap>>,
) -> (AudioLoop, Vec<PlayedListener>) {
    let (sources, listeners) = sources
        .into_iter()
        .map(|source| {
            let run = SourceRun {
                store: SourceState::new(shared.format),
                controls: source.controls,
                lane: source.lane,
            };
            (run, source.listener)
        })
        .unzip();
    let audio = AudioLoop {
        shared: Arc::clone(shared),
        awake,
        sources,
        out,
        delivery: Arc::clone(delivery),
        stream: Stream::Closed,
        asked: RingBuffer::new(0).1,
        sounding: Instant::now(),
        queue: Queue {
            device: Device::Stopped { ran_dry: false },
            written: 0,
            played: 0,
            tap_pending: std::collections::VecDeque::new(),
            tapped: 0,
        },
        clock_base: 0,
        mix: Vec::new(),
        tap,
        underruns_sent: 0,
        sent: false,
        passes: None,
    };
    (audio, listeners)
}

/// The audio thread: passes, each followed by a wait on the device or a step of
/// the recovery path, and shutdown.
fn audio_thread(mut audio: AudioLoop, device: &mut Timed) {
    loop {
        match audio.pass(device) {
            Pass::Wait(until, timeout) => recover::wait(device, until, timeout),
            Pass::Failed(error) => recover::failed(&mut audio, device, &error),
            Pass::Open => recover::open(&mut audio, device),
            Pass::Device(choice) => recover::change_over(&mut audio, device, choice),
            Pass::Shutdown => {
                recover::shut_down(&mut audio, device);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClockReading, SilentDevice, SilentWake, Until};
    use std::num::NonZeroU32;
    use std::sync::mpsc::Sender;
    use verbatim_model::OutputDevice;
    use verbatim_settings::Settings;

    /// Settings by which the device stops once it has nothing to play.
    fn never_awake() -> PlayerConfig {
        PlayerConfig {
            awake_seconds: AwakeSeconds::new(0),
            ..PlayerConfig::default()
        }
    }

    /// The device is kept awake for the settings file's own time, NVDA's by
    /// default, and not at all for 0.
    #[test]
    fn the_device_is_kept_awake_for_the_settings_seconds() {
        let mut settings = Settings::default();
        let awake = |settings: &Settings| MixerBuilder::silent(&settings.audio.player()).awake;
        assert_eq!(awake(&settings), Duration::from_secs(30));
        settings.audio.awake_seconds = AwakeSeconds::new(0);
        assert_eq!(awake(&settings), Duration::ZERO);
    }

    /// The device is made for the settings file's own output device, the default one
    /// unless another is chosen, and the mixer's drop ends its wait.
    #[test]
    fn the_device_played_on_is_the_settings_own() {
        let made_for = |settings: &Settings| {
            let (tell, told) = channel();
            let events = SilentWake::default();
            let silent = SilentDevice::waking(events.clone());
            let make = move |player: &PlayerConfig| -> Box<dyn AudioDevice> {
                let output = player.output_device.clone();
                Box::new(Watched(silent, OnWait::Tells(output, tell)))
            };
            let builder = MixerBuilder::new(Box::new(events), MIX, &settings.audio.player(), make);
            let mixer = builder.start().expect("a mixer");
            // Dropped once the audio thread is past its look for a stop, so that
            // only the wake ends its wait.
            let made_for = told.recv_timeout(WAIT).expect("the device is waited on");
            let (done, dropped) = channel();
            std::thread::spawn(move || {
                drop(mixer);
                done.send(()).expect("the test waits");
            });
            dropped
                .recv_timeout(WAIT)
                .expect("the mixer's drop ends the device's wait");
            made_for
        };
        let mut settings = Settings::default();
        assert_eq!(made_for(&settings), OutputDevice::Default);
        let chosen = OutputDevice::Chosen("{0.0.0.00000000}.{none}".to_owned());
        settings.audio.output_device = chosen.clone();
        assert_eq!(made_for(&settings), chosen);
    }

    /// The longest a test waits for a thread of the mixer's, so that a broken one fails.
    const WAIT: Duration = Duration::from_secs(5);

    /// A silent device that does something of its own as it is waited on.
    struct Watched(SilentDevice, OnWait);

    enum OnWait {
        /// Tells the output device it was made for, then waits.
        Tells(OutputDevice, Sender<OutputDevice>),
        Fails,
    }

    impl AudioDevice for Watched {
        fn open(&mut self) -> Result<NonZeroU32, AudioError> {
            self.0.open()
        }
        fn choose(&mut self, output: OutputDevice) -> OutputDevice {
            self.0.choose(output)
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
        fn wait(&mut self, until: Until, timeout: Duration) -> Result<(), AudioError> {
            match &self.1 {
                OnWait::Tells(output, tell) => {
                    // Only the first wait's is taken, and the test may be over.
                    let _ = tell.send(output.clone());
                    self.0.wait(until, timeout)
                }
                OnWait::Fails => Err(AudioError::Device("no live event".to_owned())),
            }
        }
        fn clock_position(&mut self) -> Option<ClockReading> {
            None
        }
    }

    /// A failed wait on the device panics on the audio thread, so that Core is
    /// started again.
    #[test]
    #[should_panic(expected = "the audio device's wait failed")]
    fn a_failed_audio_wait_panics() {
        let events = SilentWake::default();
        let dead = Watched(SilentDevice::waking(events.clone()), OnWait::Fails);
        let make = |_: &PlayerConfig| -> Box<dyn AudioDevice> {
            unreachable!("no audio thread is started")
        };
        let mut builder = MixerBuilder::new(Box::new(events.clone()), MIX, &never_awake(), make);
        let _parts = builder.parts(Box::new(|_| {}));
        let (out, _ring) = RingBuffer::new(OUTBOUND);
        let (reports, _reported) = RingBuffer::new(REPORTS);
        let delivery = events.signal().expect("an event");
        let MixerBuilder {
            shared,
            awake,
            sources,
            tap,
            ..
        } = builder;
        let (audio, _) = audio_loop(&shared, awake, sources, out, &delivery, tap);
        audio_thread(
            audio,
            &mut Timed::new(Box::new(dead), (reports, channel().0), delivery),
        );
    }
}
