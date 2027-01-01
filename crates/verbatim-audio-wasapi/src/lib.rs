//! The WASAPI output device (decisions D5 and D17).
//!
//! An event-driven shared-mode stream on the output device chosen, or on the
//! system's default one while that is not there, in the mixer's format ([`MIX`]),
//! which Windows converts for the device: it inserts a channel matrixer and a
//! sample rate converter between any uncompressed format and the engine's. The
//! buffer it asks for is `DEVICE_QUEUE_MS` long, whose docs say why; the mixer
//! counts underruns to check that it is not too short.
//!
//! The sounds tied to no utterance play on a second device of the same kind, on a
//! thread of their own ([`mixer`]). The two follow one choice of output device and
//! one set of notices ([`Notices`]).
//!
//! The device that opens first registers, once for both, for
//! Windows' endpoint notifications, and three are kept ([`Notices`]): how often the
//! default render device has changed, and how often the chosen one has returned or
//! been lost, which it compares with the counts its stream was opened at. Which of them ask
//! for another stream is `verbatim-audio`'s rule (`OutputNotices`). Any other
//! device that arrives is found by the next open. When a stream is opened, and what becomes
//! of speech where none can be, is the mixer's (`verbatim-audio`, "The device").
//!
//! Tier: Windows-specific. The WASAPI implementation of `verbatim-audio`'s `AudioDevice` seam (decisions D5 and D17), a separate crate so the mixer and everything coded against it carries no Windows dependency. Start reading at `mixer(recorder)` and `WasapiDevice`.
//!
//! - The thread that plays through a device, the mixer's audio thread or the sounds' own, makes it and calls `open`, so COM (MTA) and the stream live on that thread, which its owner registers with MMCSS (`MixerBuilder::on_audio_thread`), and the device is dropped there. The device is not `Send`.
//! - What a stream plays after a stop begins with one silent frame, which the mixer never hears of (`Playback`): Windows fades in a stream that starts on a frame that is not silent, over 10 ms, and an utterance's first consonant with it.
//! - Windows is told, as each stream opens, not to lower Verbatim during a call in another program (`never_lowered`).
//! - The stream's own running state and the mixer's `Device` record of what it asked are two facts, and neither judges the other's.
//! - `WasapiEvents::signal` makes auto-reset events, whose set stays until the next wait takes it, so no wake is lost; a wait Windows answers `WAIT_FAILED` is an `AudioError::Device`, never taken for a wake; when Windows cannot make an event the mixer does not build, so no thread waits on a lock in its place.
//! - The sounds' device is told nothing of a choice: it opens on the one `Notices` follows, and asks for another stream once that is no longer the one its own was opened by. Notices wake the audio thread alone, since the sounds' thread looks as each sound begins and at each period of one.
//! - The default device's change and the chosen one's return or loss wake the audio thread, which may be waiting for one with no stream open (`Stream::Reopening`), or to keep the device awake.
//! - White noise is a second stream on the same device, written by the audio thread too (`noise`), so it goes on through a cut and no speech is queued behind it; its failures are its own.
//! - [`list_outputs`] is apart from the device: whichever thread asks makes and releases all of it within the call.
//! - The mixer reopens with its shared state unlocked, so speech is never held up behind the device.

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
// A wrapper crate: it wraps a Windows or C interface behind a safe API, so
// its unsafe code is allowed here and denied in every crate that uses it.
#![allow(unsafe_code)]

mod listing;
mod noise;
mod notices;
mod watcher;

use std::marker::PhantomData;
use std::num::NonZeroU32;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::time::{Duration, Instant};

use verbatim_log::{self as log, Category};
use verbatim_recording::recorder::Recorder;

pub use listing::list_outputs;
use noise::{Noise, NoiseStream};
use notices::Notices;
use verbatim_audio::{
    AudioDevice, AudioError, ClockReading, DEVICE_QUEUE_MS, DeviceEvents, LastOpen, LastTry,
    ListedOutput, ListedOutputs, MIX, MixerBuilder, NoisePlayed, OpenedOn, OutputNotices, Signal,
    SoundDevice, Until, Waker, white_noise,
};
use verbatim_model::OutputChoice;
use verbatim_settings::PlayerConfig;
use verbatim_windows_calls::api::passed::DeviceApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded, Told};
use windows::Win32::Foundation::{
    ERROR_NOT_FOUND, HANDLE, RPC_E_CHANGED_MODE, WAIT_EVENT, WAIT_FAILED,
};
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    AUDCLNT_STREAMOPTIONS_RAW, AudioCategory_Other, AudioClientProperties, DEVICE_STATE_ACTIVE,
    IAudioClient, IAudioClient2, IAudioClock, IAudioRenderClient, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, IMMEndpoint, IMMNotificationClient,
    MMDeviceEnumerator, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0, eConsole,
    eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::{GUID, HRESULT, HSTRING, Interface as _, PCWSTR};

use watcher::DeviceWatcher;

/// WASAPI's units of time, of 100 nanoseconds, in a millisecond.
const UNITS_PER_MS: i64 = 10_000;

/// The silent frame a stopped stream's audio begins with ([`Playback`]).
const LEAD_FRAMES: u32 = 1;

/// That frame's length in WASAPI's units, rounded up.
const LEAD_UNITS: i64 = 209;

/// `WAVE_FORMAT_EXTENSIBLE`, the format tag of a [`WAVEFORMATEXTENSIBLE`].
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

/// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`: 32-bit float samples.
const SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x0000_0003_0000_0010_8000_00aa_0038_9b71);

/// `SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT`: the mixer's two channels.
const FRONT_LEFT_AND_RIGHT: u32 = 0x3;

/// A wait's `result`: any but `WAIT_FAILED` is one that ended, by an event
/// or the time; `WAIT_FAILED` is the error Windows gives, which only a
/// handle that is not a live event's causes.
fn waited(context: &str, result: WAIT_EVENT) -> Result<(), AudioError> {
    if result == WAIT_FAILED {
        return Err(device_error(context, &windows::core::Error::from_thread()));
    }
    Ok(())
}

fn device_error(context: &str, error: &windows::core::Error) -> AudioError {
    AudioError::Device(format!("{context}: {error}"))
}

/// An auto-reset event handle, closed on drop. Waiting and signalling are
/// thread-safe, which is what lets the waker run on any thread: the
/// standard library's `OwnedHandle` is `Send` and `Sync` for that reason,
/// so this type is too, with no claim of its own.
struct Event(OwnedHandle);

impl Event {
    fn new() -> Result<Self, AudioError> {
        // SAFETY: an unnamed auto-reset event with default security.
        let event = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }
            .map_err(|error| device_error("create event", &error))?;
        // SAFETY: the handle was just created, and nothing else owns it.
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(event.0) }))
    }

    /// The handle, for a call; it stays owned here.
    fn raw(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }
}

/// A Windows auto-reset event as the mixer's [`Signal`]: setting it is one
/// `SetEvent`, and a set made while nobody waits stays until the next wait.
impl Signal for Event {
    fn set(&self) {
        // SAFETY: signalling an event this object owns.
        unsafe {
            let _ = SetEvent(self.raw());
        }
    }

    fn wait(&self) -> Result<(), AudioError> {
        // SAFETY: waiting on an event this object owns.
        waited("wait for an event", unsafe {
            WaitForSingleObject(self.raw(), INFINITE)
        })
    }
}

/// Where a stream is between its stops.
///
/// Windows fades a stream in when the first frame it is given after a start is
/// not silent: measured on 2026-12-25 by capturing what this process played, at
/// 0.2% of what was given over the first 16 frames, 17% by 5 ms and all of it
/// from 10 ms. The leading silence of speech is trimmed, so that took the
/// first consonant of what is said on a stream that had been stopped. One silent
/// frame before it prevents the fade, as in NVDA
/// (`nvda/nvdaHelper/local/wasapi.cpp` 360 to 365, NVDA discussion 17697). A
/// stream that runs dry and is not stopped does not fade, and is not stopped by
/// Windows: the engine goes on, giving the device silence for it, and the stream's
/// clock stands at what was written until more is (Claude, 2026-12-27).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Playback {
    /// Stopped, with nothing queued: the next write, or a start with nothing
    /// written, puts the silent frame first.
    Stopped,
    /// Stopped, with the silent frame and what followed it queued.
    Queued,
    /// Started, the silent frame first.
    Running,
}

impl Playback {
    /// The silent frames that the next write begins with.
    fn lead(self) -> u32 {
        match self {
            Self::Stopped => LEAD_FRAMES,
            Self::Queued | Self::Running => 0,
        }
    }
}

/// Whether Windows lowers Verbatim's voice during a call in another program, as
/// it does every other program's sound by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lowering {
    /// No stream has opened, so Windows was not asked.
    NotAsked,
    /// Windows was asked not to, for the stream opened last.
    OptedOut,
    /// Windows refused, which was logged.
    Refused,
}

impl Lowering {
    /// After Windows' answer for one more stream. A refusal costs only the
    /// opting out, never the stream, and is logged once until one is accepted.
    fn answered(self, answer: windows::core::Result<()>) -> Self {
        match answer {
            Ok(()) => Self::OptedOut,
            Err(error) => {
                if self != Self::Refused {
                    log::handled!(
                        Category::Audio,
                        %error, "Windows cannot be told to leave Verbatim's volume alone during calls"
                    );
                }
                Self::Refused
            }
        }
    }
}

/// Has Windows not lower this process's sound on `device` while a call is on, as
/// NVDA does for each stream it opens (`nvda/nvdaHelper/local/wasapi.cpp` 309 to
/// 313 and 694 to 715, NVDA issue 17349). Microsoft asks for it as the stream is
/// created, since it takes effect only when a stream next starts; it names no
/// thread, and the audio thread is in COM's multithreaded apartment. The session
/// is the process's default one, which every stream here joins.
fn never_lowered(device: &IMMDevice) -> windows::core::Result<()> {
    // SAFETY: a plain COM call on an object this thread owns.
    let manager: IAudioSessionManager2 = unsafe { device.Activate(CLSCTX_ALL, None) }?;
    // SAFETY: as above; no id and no flags name the process's default session.
    let session = unsafe { manager.GetAudioSessionControl(None, 0) }?;
    let session: IAudioSessionControl2 = session.cast()?;
    // SAFETY: as above.
    unsafe { session.SetDuckingPreference(true) }
}

/// The device of the ID `id`, if sound can be played on it now: it is plugged in
/// and enabled, and is an output device (NVDA's `getPreferredDevice`,
/// `nvda/nvdaHelper/local/wasapi.cpp` 526 to 565).
fn there(enumerator: &IMMDeviceEnumerator, id: &str) -> windows::core::Result<IMMDevice> {
    let none = || Err(ERROR_NOT_FOUND.into());
    // SAFETY: a plain COM call on an object this thread owns; the ID outlives it.
    let device = unsafe { enumerator.GetDevice(&HSTRING::from(id)) }?;
    // SAFETY: as above.
    if unsafe { device.GetState() }? != DEVICE_STATE_ACTIVE {
        return none();
    }
    let endpoint: IMMEndpoint = device.cast()?;
    // SAFETY: as above.
    if unsafe { endpoint.GetDataFlow() }? != eRender {
        return none();
    }
    Ok(device)
}

/// A client for a stream on `device` that is not initialized yet: one that Windows is told
/// plays without effects where it `skips_effects`.
fn client(device: &IMMDevice, skips_effects: bool) -> windows::core::Result<IAudioClient> {
    // SAFETY: a plain COM call on an object this thread owns.
    let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }?;
    if skips_effects {
        let properties = AudioClientProperties {
            cbSize: u32::try_from(size_of::<AudioClientProperties>())?,
            bIsOffload: false.into(),
            eCategory: AudioCategory_Other,
            Options: AUDCLNT_STREAMOPTIONS_RAW,
        };
        let client: IAudioClient2 = client.cast()?;
        // SAFETY: as above; `properties` outlives the call, which copies it.
        unsafe { client.SetClientProperties(&raw const properties) }?;
    }
    Ok(client)
}

/// An open shared-mode stream.
struct Stream {
    client: IAudioClient,
    render: IAudioRenderClient,
    /// The stream's clock, with its frequency in units a second, for the latency
    /// ledger's device clock stage.
    clock: IAudioClock,
    clock_frequency: u64,
    event: Event,
    playback: Playback,
}

/// A mixer made from `player`, playing through the WASAPI device, and a device beside it
/// for the sounds tied to no utterance ([`MixerBuilder::start_with_sounds`]): the events of each made
/// here, the device by the thread that plays through it. Such a
/// thread runs at normal priority unless the caller raises it
/// ([`MixerBuilder::on_audio_thread`]).
///
/// # Errors
///
/// Returns [`AudioError::Device`] when a wake event cannot be created.
pub fn mixer(
    recorder: &'static Recorder,
    player: &PlayerConfig,
) -> Result<(MixerBuilder, SoundDevice), AudioError> {
    let (events, sound_events) = (WasapiEvents::new()?, WasapiEvents::new()?);
    let notices = notices(&events, player, recorder);
    let (device, sound) = (events.clone(), sound_events.clone());
    let followed = Arc::clone(&notices);
    let make = move |player: &PlayerConfig| -> Box<dyn AudioDevice> {
        let noise = white_noise(player.white_noise_volume).map(Noise::new);
        Box::new(WasapiDevice::following(notices, &device, noise, recorder))
    };
    let sounds = SoundDevice::new(&sound_events, move || {
        Box::new(WasapiDevice::following(followed, &sound, None, recorder))
    });
    Ok((
        MixerBuilder::new(Box::new(events), MIX, player, make),
        sounds,
    ))
}

/// The notices of `player`'s output, which wake the waiter on `events`.
fn notices(
    events: &WasapiEvents,
    player: &PlayerConfig,
    recorder: &'static Recorder,
) -> Arc<Notices> {
    let output = Arc::new(OutputNotices::new(player.output.clone()));
    Arc::new(Notices::new(&output, waker(&events.wake), recorder))
}

/// The calls on Windows' audio devices, each written by `recorder`.
const fn calls<'a>(recorder: &'static Recorder) -> Recorded<Raw<'a>> {
    Recorded::new(Raw(PhantomData), recorder)
}

/// The live calls, on what is borrowed for `'a`.
struct Raw<'a>(PhantomData<&'a ()>);

impl Misses for Raw<'_> {
    type Miss = std::convert::Infallible;
}

impl Live for Raw<'_> {}

/// The devices listed.
struct Outputs(ListedOutputs);

impl Told for Outputs {
    fn told(&self) -> serde_json::Value {
        let ListedOutputs {
            devices,
            default_skips_effects,
        } = &self.0;
        let told = |one: &ListedOutput| {
            serde_json::json!({
                "id": one.id,
                "name": one.name,
                "skips_effects": one.skips_effects,
            })
        };
        serde_json::json!({
            "devices": devices.iter().map(told).collect::<Vec<_>>(),
            "default_skips_effects": default_skips_effects,
        })
    }
}

/// A device about to open a stream on the output chosen, `output`, read once, so
/// that its line names the one opened.
struct Opening<'a> {
    device: &'a mut WasapiDevice,
    output: Arc<OutputNotices>,
}

/// The device that its settings name, and that its effects are to be left out if they are.
impl Told for Opening<'_> {
    fn told(&self) -> serde_json::Value {
        let OutputChoice {
            device,
            skip_effects,
        } = self.output.output();
        let effects = if *skip_effects {
            " without effects"
        } else {
            ""
        };
        format!("{device:?}{effects}").told()
    }
}

/// What is let go of.
enum Closing<'a> {
    /// The mixer's stream, or the sounds'.
    Stream(Stream),
    /// The white noise's stream, and why, where it failed.
    Noise(NoiseStream, Option<&'a AudioError>),
    /// Windows' notices of its devices, to the client registered.
    Notices(&'a IMMDeviceEnumerator, &'a IMMNotificationClient),
}

impl Told for Closing<'_> {
    fn told(&self) -> serde_json::Value {
        match self {
            Self::Stream(_) => "stream".to_owned().told(),
            Self::Noise(_, None) => "noise".to_owned().told(),
            Self::Noise(_, Some(why)) => serde_json::json!({ "noise": why.to_string() }),
            Self::Notices(..) => "notices".to_owned().told(),
        }
    }
}

/// The frames that an opened stream's buffer holds.
struct Opened(NonZeroU32);

impl Told for Opened {
    fn told(&self) -> serde_json::Value {
        self.0.get().told()
    }
}

/// A stream, asked to start or to stop.
struct Asked<'a>(&'a IAudioClient);

/// A thread has one of a kind, so its line holds nothing that tells it from another.
impl Told for Asked<'_> {
    fn told(&self) -> serde_json::Value {
        ().told()
    }
}

/// Why a device did not do as asked.
struct Refused(AudioError);

impl Told for Refused {
    fn told(&self) -> serde_json::Value {
        self.0.to_string().told()
    }
}

impl<'a> DeviceApi for Raw<'a> {
    type Outputs = Outputs;
    type Opening = Opening<'a>;
    type Opened = Opened;
    type Stream = Asked<'a>;
    type Closing = Closing<'a>;
    type Refused = Refused;

    fn list(&mut self) -> Result<Outputs, Refused> {
        listing::outputs().map(Outputs).map_err(Refused)
    }

    fn open(&mut self, Opening { device, output }: Opening<'a>) -> Result<Opened, Refused> {
        device.open_now(output).map(Opened).map_err(Refused)
    }

    fn start(&mut self, Asked(client): Asked<'a>) -> Result<(), Refused> {
        // SAFETY: a plain COM call on a stream of the calling thread's.
        unsafe { client.Start() }.map_err(|error| Refused(device_error("start the stream", &error)))
    }

    fn stop(&mut self, Asked(client): Asked<'a>) {
        // A stream that fails these is already broken, and its owner opens another on
        // the next error it sees.
        // SAFETY: as in `start`.
        let _ = unsafe { client.Stop() };
        // SAFETY: as above.
        let _ = unsafe { client.Reset() };
    }

    fn noise(&mut self, stream: Asked<'a>, on: bool) -> Result<(), Refused> {
        if on {
            self.start(stream)
        } else {
            self.stop(stream);
            Ok(())
        }
    }

    fn close(&mut self, closing: Closing<'a>) -> Result<(), Refused> {
        match closing {
            Closing::Stream(stream) => drop(stream),
            Closing::Noise(stream, _) => drop(stream),
            Closing::Notices(enumerator, client) => {
                // SAFETY: the client registered with this enumerator.
                unsafe { enumerator.UnregisterEndpointNotificationCallback(client) }
                    .map_err(|error| Refused(device_error("stop the notices", &error)))?;
            }
        }
        Ok(())
    }
}

/// What the mixer's other threads need of the WASAPI device before it
/// exists ([`DeviceEvents`]): the event that ends its wait.
#[derive(Clone)]
pub struct WasapiEvents {
    wake: Arc<Event>,
}

impl WasapiEvents {
    /// The device's events.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Device`] when the wake event cannot be created.
    pub fn new() -> Result<Self, AudioError> {
        Ok(Self {
            wake: Arc::new(Event::new()?),
        })
    }
}

impl DeviceEvents for WasapiEvents {
    fn waker(&self) -> Waker {
        waker(&self.wake)
    }

    /// A Windows auto-reset event, so that no thread takes a lock to wait.
    fn signal(&self) -> Result<Arc<dyn Signal>, AudioError> {
        Ok(Arc::new(Event::new()?))
    }
}

/// The WASAPI implementation of [`AudioDevice`].
///
/// Constructing it opens nothing; the thread that plays through it calls
/// [`AudioDevice::open`], which initializes COM on that thread. It is not
/// `Send`: it is made on that thread, where it joins COM and is
/// dropped, and one made on another thread cannot be moved there.
pub struct WasapiDevice {
    enumerator: Option<IMMDeviceEnumerator>,
    /// The notification client, once registered with `enumerator`: only of the device
    /// that opened first of those that share `notices`.
    watcher: Option<IMMNotificationClient>,
    stream: Option<Stream>,
    /// What plays the settings' white noise, if they have any.
    noise: Option<Noise>,
    /// The output that the last open was on, or the next is to be, and the notices of
    /// it: the one `notices` followed then.
    output: Arc<OutputNotices>,
    notices: Arc<Notices>,
    last_open: LastOpen,
    events: WasapiEvents,
    lowering: Lowering,
    recorder: &'static Recorder,
    /// Bound to the thread that made it.
    _audio_thread: PhantomData<*const ()>,
}

impl WasapiDevice {
    /// A device that opens the output device of `player`, or the default one while
    /// that is not there, when the mixer asks, woken by `events`' waker, and plays
    /// the [`white_noise`] of `player`, the notices it counts and what it asks of
    /// Windows written to `recorder`.
    #[must_use]
    pub fn new(events: &WasapiEvents, player: &PlayerConfig, recorder: &'static Recorder) -> Self {
        let noise = white_noise(player.white_noise_volume).map(Noise::new);
        Self::following(notices(events, player, recorder), events, noise, recorder)
    }

    /// One on the output device that `notices` follows, which others may share.
    fn following(
        notices: Arc<Notices>,
        events: &WasapiEvents,
        noise: Option<Noise>,
        recorder: &'static Recorder,
    ) -> Self {
        Self {
            enumerator: None,
            watcher: None,
            stream: None,
            noise,
            output: notices.followed(),
            notices,
            last_open: LastOpen::default(),
            events: events.clone(),
            lowering: Lowering::NotAsked,
            recorder,
            _audio_thread: PhantomData,
        }
    }

    /// The device enumerator, created on first use, with the watcher for
    /// endpoint notifications registered on it if none was for these notices: a second
    /// would count each change twice.
    fn enumerator(&mut self) -> Result<IMMDeviceEnumerator, AudioError> {
        if let Some(enumerator) = &self.enumerator {
            return Ok(enumerator.clone());
        }
        // SAFETY: no reserved parameter. WASAPI works from either apartment,
        // and COM is never uninitialized on this thread.
        let hr: HRESULT = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            return Err(AudioError::Device(format!(
                "CoInitializeEx failed: {:#010x}",
                hr.0
            )));
        }
        // SAFETY: standard activation of the system device enumerator.
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                .map_err(|error| device_error("create device enumerator", &error))?;
        let notices = Arc::clone(&self.notices);
        notices.registered.call_once(|| {
            let watcher: IMMNotificationClient = DeviceWatcher {
                notices: Arc::clone(&self.notices),
            }
            .into();
            // SAFETY: the watcher is kept alive in `self` for as long as the
            // enumerator it is registered with.
            match unsafe { enumerator.RegisterEndpointNotificationCallback(&watcher) } {
                Ok(()) => self.watcher = Some(watcher),
                Err(error) => {
                    log::warning!(
                        Category::Audio,
                        %error, "changes of the audio devices will not be followed; another is opened only when this one fails"
                    );
                }
            }
        });
        self.enumerator = Some(enumerator.clone());
        Ok(enumerator)
    }

    /// Opens a stream on `output` in place of the one closed.
    fn open_now(&mut self, output: Arc<OutputNotices>) -> Result<NonZeroU32, AudioError> {
        let enumerator = self.enumerator()?;
        self.output = output;
        let (last_open, chosen) = self.output.choose(|id| there(&enumerator, id).ok());
        // Whether or not it opens, or a notice from before a failure would ask for
        // another at every pass.
        self.last_open = last_open;
        let (stream, buffer) = self.open_stream(&enumerator, chosen)?;
        self.stream = Some(stream);
        Ok(buffer)
    }

    /// Opens a shared-mode stream on `chosen`, the chosen render device if it is there,
    /// else on the current default one, with the frames its buffer holds beside the
    /// silent one ([`Playback`]). A chosen one that is there and refuses is not
    /// replaced by the default one, as in NVDA. Its effects are left out where the choice
    /// says so and the device can; one that can and then refuses is an open that failed,
    /// with no second try (Dickson, 2026-12-28).
    ///
    /// A failure may clear with no notification from Windows, so none is waited
    /// for: an active device refuses a stream while another program holds it in
    /// exclusive mode (`AUDCLNT_E_DEVICE_IN_USE`), and one reconfigured in place
    /// refuses with `AUDCLNT_E_DEVICE_INVALIDATED` while the engine is still at
    /// it. Checked on 2026-10-21 by changing the default device's format: every
    /// open stream failed with that, so did an open made at once, and one about
    /// 60 ms later succeeded.
    fn open_stream(
        &mut self,
        enumerator: &IMMDeviceEnumerator,
        chosen: Option<IMMDevice>,
    ) -> Result<(Stream, NonZeroU32), AudioError> {
        // The COM calls below are plain calls on objects this thread owns.
        let device = match chosen {
            Some(device) => device,
            // SAFETY: a plain COM call on an object this thread owns.
            None => unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
                .map_err(|error| device_error("find the default render device", &error))?,
        };
        let skips_effects = self.output.output().skip_effects && listing::skips_effects(&device);
        let client = client(&device, skips_effects)
            .map_err(|error| device_error("activate audio client", &error))?;
        let (sample_rate, channels) = (MIX.sample_rate.get(), MIX.channels.get());
        // Four bytes a sample; neither product comes near its type's end.
        let block_align = channels.saturating_mul(4);
        let bytes_per_second = sample_rate.saturating_mul(u32::from(block_align));
        let format = WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_EXTENSIBLE,
                nChannels: channels,
                nSamplesPerSec: sample_rate,
                nAvgBytesPerSec: bytes_per_second,
                nBlockAlign: block_align,
                wBitsPerSample: 32,
                cbSize: 22,
            },
            Samples: WAVEFORMATEXTENSIBLE_0 {
                wValidBitsPerSample: 32,
            },
            dwChannelMask: FRONT_LEFT_AND_RIGHT,
            SubFormat: SUBTYPE_IEEE_FLOAT,
        };
        // SAFETY: as for the calls above; `format` outlives the call, which
        // copies it.
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                i64::from(DEVICE_QUEUE_MS)
                    .saturating_mul(UNITS_PER_MS)
                    .saturating_add(LEAD_UNITS),
                0,
                (&raw const format).cast(),
                None,
            )
        }
        .map_err(|error| device_error("initialize the stream", &error))?;
        let event = Event::new()?;
        // SAFETY: as above; the event outlives the client, as `Stream`'s
        // field order ensures.
        unsafe { client.SetEventHandle(event.raw()) }
            .map_err(|error| device_error("set the render event", &error))?;
        // SAFETY: as above.
        let buffer_frames = unsafe { client.GetBufferSize() }
            .map_err(|error| device_error("read the buffer size", &error))?;
        let buffer_frames = NonZeroU32::new(buffer_frames.saturating_sub(LEAD_FRAMES))
            .ok_or_else(|| AudioError::Device("the stream's buffer holds no frames".to_owned()))?;
        // SAFETY: as above.
        let render: IAudioRenderClient = unsafe { client.GetService() }
            .map_err(|error| device_error("get the render client", &error))?;
        // SAFETY: as above.
        let clock: IAudioClock = unsafe { client.GetService() }
            .map_err(|error| device_error("get the stream's clock", &error))?;
        // SAFETY: a plain COM call on the clock just obtained.
        let clock_frequency = unsafe { clock.GetFrequency() }
            .map_err(|error| device_error("read the clock's frequency", &error))?;
        self.lowering = self.lowering.answered(never_lowered(&device));
        if let Some(noise) = &mut self.noise {
            noise.open(&device, skips_effects);
        }
        Ok((
            Stream {
                client,
                render,
                clock,
                clock_frequency,
                event,
                playback: Playback::Stopped,
            },
            buffer_frames,
        ))
    }
}

impl WasapiDevice {
    /// Closes the stream that is open, if one is, and the noise's.
    fn close(&mut self) {
        if let Some(stream) = self.stream.take() {
            let _ = calls(self.recorder).close(Closing::Stream(stream));
        }
        if let Some(noise) = &mut self.noise {
            noise.close(self.recorder);
        }
    }
}

impl Drop for WasapiDevice {
    fn drop(&mut self) {
        if let (Some(enumerator), Some(watcher)) = (&self.enumerator, &self.watcher) {
            let _ = calls(self.recorder).close(Closing::Notices(enumerator, watcher));
        }
        self.close();
    }
}

/// A waker that signals `wake`.
fn waker(wake: &Arc<Event>) -> Waker {
    let wake = Arc::clone(wake);
    Arc::new(move || {
        // SAFETY: signalling an event this closure keeps alive.
        unsafe {
            let _ = SetEvent(wake.raw());
        }
    })
}

impl Stream {
    /// Queues `samples`, whole frames, after the silent frame a stopped stream
    /// begins with.
    fn put(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        let channels = std::num::NonZeroUsize::from(MIX.channels);
        let frames = samples.len() / channels;
        let lead = self.playback.lead();
        let frame_count = u32::try_from(frames)
            .map_err(|error| AudioError::Stream(format!("write larger than the buffer: {error}")))?
            .saturating_add(lead);
        if frame_count == 0 {
            // Less than a frame is nothing to play, and GetBuffer(0) need
            // not return a pointer to copy into.
            return Ok(());
        }
        // At most `samples.len()` floats, which already fit in memory.
        let bytes = frames
            .saturating_mul(channels.get())
            .saturating_mul(std::mem::size_of::<f32>());
        let lead_bytes = usize::from(lead > 0)
            .saturating_mul(channels.get())
            .saturating_mul(std::mem::size_of::<f32>());
        // SAFETY: GetBuffer returns room for `frames` frames of the stream's
        // float format, `bytes` bytes, after the silent one's `lead_bytes`,
        // which is exactly what is zeroed and copied, byte
        // by byte, so the buffer's alignment, which WASAPI does not
        // document, does not matter; `frame_count` is not zero, so the pointer is
        // valid. The buffer is released with the same frame count.
        let buffer = unsafe { self.render.GetBuffer(frame_count) }
            .map_err(|error| device_error("get the render buffer", &error))?;
        // SAFETY: as above: `buffer` has room for `lead_bytes` and `bytes`
        // bytes, and `samples` holds at least the latter. Zero bytes are
        // silence in a float format.
        unsafe { std::ptr::write_bytes(buffer, 0, lead_bytes) };
        // SAFETY: as above, and `lead_bytes` is within the buffer.
        let after_lead = unsafe { buffer.add(lead_bytes) };
        // SAFETY: as above.
        unsafe {
            std::ptr::copy_nonoverlapping(samples.as_ptr().cast::<u8>(), after_lead, bytes);
        }
        // SAFETY: as above.
        unsafe { self.render.ReleaseBuffer(frame_count, 0) }
            .map_err(|error| device_error("release the render buffer", &error))?;
        if self.playback == Playback::Stopped {
            self.playback = Playback::Queued;
        }
        Ok(())
    }
}

impl WasapiDevice {
    /// The open stream, or the error for a device that is not open.
    fn stream(&mut self) -> Result<&mut Stream, AudioError> {
        self.stream
            .as_mut()
            .ok_or_else(|| AudioError::Device("the device is not open".to_owned()))
    }
}

/// `timeout` in milliseconds, rounded up, so that a wait for a time does not end just
/// before it; one that Windows cannot count waits for ever, as an idle device's does.
fn timeout_ms(timeout: Duration) -> u32 {
    u32::try_from(timeout.as_micros().div_ceil(1_000)).unwrap_or(INFINITE)
}

impl AudioDevice for WasapiDevice {
    fn open(&mut self) -> Result<NonZeroU32, AudioError> {
        self.stop();
        self.close();
        let output = self.notices.followed();
        let opened = calls(self.recorder).open(Opening {
            device: self,
            output,
        });
        opened.map(|frames| frames.0).map_err(|refused| refused.0)
    }

    fn choose(&mut self, output: OutputChoice) -> OutputChoice {
        let output = Arc::new(OutputNotices::new(output));
        self.notices.follow(&output);
        self.last_open = LastOpen::default();
        let before = std::mem::replace(&mut self.output, output);
        before.output().clone()
    }

    /// Counts the silent frame too until the device takes its first period, which
    /// the mixer, knowing how much it wrote, leaves out.
    fn queued_frames(&mut self) -> Result<u32, AudioError> {
        if self.output.lost(self.last_open) {
            return Err(AudioError::Device("the chosen device is gone".to_owned()));
        }
        let stream = self.stream()?;
        // SAFETY: a plain COM call on the stream this device owns.
        unsafe { stream.client.GetCurrentPadding() }
            .map_err(|error| device_error("read the queue length", &error))
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        if samples.len() < usize::from(MIX.channels.get()) {
            // No whole frame, which needs no silent one before it.
            return Ok(());
        }
        self.stream()?.put(samples)
    }

    fn start(&mut self) -> Result<(), AudioError> {
        let recorder = self.recorder;
        let stream = self.stream()?;
        if stream.playback == Playback::Stopped {
            // Nothing is written yet. The silent frame is, so that every start
            // begins with it, which `clock_position` takes off. What comes later
            // was not faded in without it either (15 of 15, 2026-12-27).
            stream.put(&[])?;
        }
        if stream.playback != Playback::Running {
            let started = calls(recorder).start(Asked(&stream.client));
            started.map_err(|refused| refused.0)?;
            stream.playback = Playback::Running;
        }
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(stream) = &mut self.stream {
            calls(self.recorder).stop(Asked(&stream.client));
            stream.playback = Playback::Stopped;
        }
    }

    fn has_clock(&self) -> bool {
        // An open stream always has its clock: opening fails without it.
        self.stream.is_some()
    }

    fn clock_position(&mut self) -> Option<ClockReading> {
        let stream = self.stream.as_ref()?;
        let mut position = 0u64;
        // The performance counter's value when the position was taken, in
        // 100-nanosecond units.
        let mut taken = 0u64;
        // SAFETY: a plain COM call on the stream's clock, writing two locals.
        unsafe {
            stream
                .clock
                .GetPosition(&raw mut position, Some(&raw mut taken))
        }
        .ok()?;
        let mut counter = 0i64;
        let mut frequency = 0i64;
        // SAFETY: each writes one local; neither fails on Windows XP or later.
        unsafe { QueryPerformanceCounter(&raw mut counter) }.ok()?;
        // SAFETY: as above.
        unsafe { QueryPerformanceFrequency(&raw mut frequency) }.ok()?;
        let read = Instant::now();
        // In 100-nanosecond units, as `taken` is.
        let now = u128::try_from(counter)
            .ok()?
            .checked_mul(10_000_000)?
            .checked_div(u128::try_from(frequency).ok()?)?;
        let age_units = now.saturating_sub(u128::from(taken));
        let age = Duration::from_nanos(u64::try_from(age_units.checked_mul(100)?).ok()?);
        let frames = u128::from(position)
            .checked_mul(u128::from(MIX.sample_rate.get()))?
            .checked_div(u128::from(stream.clock_frequency))?;
        // What the clock has counted since the start begins with the silent frame.
        let frames = frames.saturating_sub(u128::from(LEAD_FRAMES));
        Some(ClockReading {
            frames: u64::try_from(frames).ok()?,
            at: read.checked_sub(age)?,
        })
    }

    fn noise(&mut self, on: bool) -> Option<NoisePlayed> {
        self.noise.as_mut()?.play(on, self.recorder)
    }

    fn wait(&mut self, until: Until, timeout: Duration) -> Result<(), AudioError> {
        let timeout_ms = timeout_ms(timeout);
        // Each wait is on event handles this device owns.
        let result = match (until, &self.stream) {
            (Until::Played, Some(stream)) => {
                // SAFETY: as above.
                unsafe {
                    WaitForMultipleObjects(
                        &[stream.event.raw(), self.events.wake.raw()],
                        false,
                        timeout_ms,
                    )
                }
            }
            (Until::Woken, _) | (Until::Played, None) => {
                // SAFETY: as above.
                unsafe { WaitForSingleObject(self.events.wake.raw(), timeout_ms) }
            }
        };
        waited("wait on the device", result)
    }

    fn needs_reopen(&self, went: LastTry) -> bool {
        !self.notices.follows(&self.output) || self.output.asks_for_another(self.last_open, went)
    }

    fn opened_on(&self) -> OpenedOn {
        self.last_open.on()
    }
}

#[cfg(test)]
mod tests;
