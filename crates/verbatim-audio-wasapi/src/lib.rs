//! The WASAPI output device (decisions D5 and D17).
//!
//! An event-driven shared-mode stream on the output device chosen, or on the
//! system's default one while that is not there, in the mixer's format ([`MIX`]),
//! which Windows converts for the device: it inserts a channel matrixer and a
//! sample rate converter between any uncompressed format and the engine's. The
//! buffer it asks for is `DEVICE_QUEUE_MS` long, whose docs say why; the mixer
//! counts underruns to check that it is not too short.
//!
//! The device registers once, on the audio thread at its first open, for
//! Windows' endpoint notifications, and keeps three ([`Notices`]): how often the
//! default render device has changed, and how often the chosen one has returned or
//! been lost, which it compares with the counts its stream was opened at. Which of them ask
//! for another stream is `verbatim-audio`'s rule (`OutputNotices`). While another device
//! chosen is opened, each is counted for that one and the one in use, so that whichever
//! stays has missed none. Any other
//! device that arrives is found by the next open. When a stream is opened, and what becomes
//! of speech where none can be, is the mixer's (`verbatim-audio`, "The device").
//!
//! Tier: Windows-specific. The WASAPI implementation of `verbatim-audio`'s `AudioDevice` seam (decisions D5 and D17), a separate crate so the mixer and everything coded against it carries no Windows dependency. Start reading at `mixer(recorder)` and `WasapiDevice`.
//!
//! - The mixer's audio thread makes the device and calls `open`, so COM (MTA) and the stream live on that thread, which its owner registers with MMCSS (`MixerBuilder::on_audio_thread`), and the device is dropped there. The device is not `Send`.
//! - What a stream plays after a stop begins with one silent frame, which the mixer never hears of (`Playback`): Windows fades in a stream that starts on a frame that is not silent, over 10 ms, and an utterance's first consonant with it.
//! - Windows is told, as each stream opens, not to lower Verbatim during a call in another program (`never_lowered`).
//! - The stream's own running state and the mixer's `Device` record of what it asked are two facts, and neither judges the other's.
//! - `WasapiEvents::signal` makes auto-reset events, whose set stays until the next wait takes it, so no wake is lost; a wait Windows answers `WAIT_FAILED` is an `AudioError::Device`, never taken for a wake; when Windows cannot make an event the mixer does not build, so no thread waits on a lock in its place.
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
use std::time::Duration;

use verbatim_log::{self as log, Category};
use verbatim_recording::recorder::Recorder;

pub use listing::list_outputs;
use noise::Noise;
use notices::Notices;
use verbatim_audio::{
    AudioDevice, AudioError, ChangedOver, ClockReading, DEVICE_QUEUE_MS, DeviceEvents, LastOpen,
    LastTry, MIX, MixerBuilder, OpenedOn, OutputNotices, Signal, Until, Waker, white_noise,
};
use verbatim_model::OutputDevice;
use verbatim_settings::PlayerConfig;
use windows::Win32::Foundation::{
    ERROR_NOT_FOUND, HANDLE, RPC_E_CHANGED_MODE, WAIT_EVENT, WAIT_FAILED,
};
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    DEVICE_STATE_ACTIVE, IAudioClient, IAudioClock, IAudioRenderClient, IAudioSessionControl2,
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

/// A mixer made from `player`, playing through the WASAPI device: its events made here, the
/// device made by the mixer on its audio thread ([`MixerBuilder::new`]). That
/// thread runs at normal priority unless the caller raises it
/// ([`MixerBuilder::on_audio_thread`]).
///
/// # Errors
///
/// Returns [`AudioError::Device`] when the wake event cannot be created.
pub fn mixer(
    recorder: &'static Recorder,
    player: &PlayerConfig,
) -> Result<MixerBuilder, AudioError> {
    let events = WasapiEvents::new()?;
    let device = events.clone();
    let make = move |player: &PlayerConfig| -> Box<dyn AudioDevice> {
        Box::new(WasapiDevice::new(&device, player, recorder))
    };
    Ok(MixerBuilder::new(Box::new(events), MIX, player, make))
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
/// Constructing it opens nothing; the mixer's audio thread calls
/// [`AudioDevice::open`], which initializes COM on that thread. It is not
/// `Send`: the mixer makes it on its audio thread, where it joins COM and is
/// dropped, and one made on another thread cannot be moved there.
pub struct WasapiDevice {
    enumerator: Option<IMMDeviceEnumerator>,
    /// The notification client, once registered with `enumerator`.
    watcher: Option<IMMNotificationClient>,
    stream: Option<Stream>,
    /// What plays the settings' white noise, if they have any.
    noise: Option<Noise>,
    /// The device to play on, and the notices of it.
    output: Arc<OutputNotices>,
    notices: Arc<Notices>,
    last_open: LastOpen,
    events: WasapiEvents,
    lowering: Lowering,
    /// Bound to the thread that made it, the mixer's audio thread.
    _audio_thread: PhantomData<*const ()>,
}

impl WasapiDevice {
    /// A device that opens the output device of `player`, or the default one while
    /// that is not there, when the mixer asks, woken by `events`' waker, and plays
    /// the [`white_noise`] of `player`, the notices it counts written to `recorder`.
    #[must_use]
    pub fn new(events: &WasapiEvents, player: &PlayerConfig, recorder: &'static Recorder) -> Self {
        let output = Arc::new(OutputNotices::new(player.output_device.clone()));
        Self {
            enumerator: None,
            watcher: None,
            stream: None,
            noise: white_noise(player.white_noise_volume).map(Noise::new),
            notices: Arc::new(Notices::new(&output, waker(&events.wake), recorder)),
            output,
            last_open: LastOpen::default(),
            events: events.clone(),
            lowering: Lowering::NotAsked,
            _audio_thread: PhantomData,
        }
    }

    /// The device enumerator, created on first use with the watcher for
    /// endpoint notifications registered on it.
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
        self.enumerator = Some(enumerator.clone());
        Ok(enumerator)
    }

    /// Opens a shared-mode stream on `chosen`, the chosen render device if it is there,
    /// else on the current default one, with the frames its buffer holds beside the
    /// silent one ([`Playback`]). A chosen one that is there and refuses is not
    /// replaced by the default one, as in NVDA.
    ///
    /// A failure may clear with no notification from Windows, so none is waited
    /// for: an active device refuses a stream while another program holds it in
    /// exclusive mode (`AUDCLNT_E_DEVICE_IN_USE`), and one reconfigured in place
    /// refuses with `AUDCLNT_E_DEVICE_INVALIDATED` while the engine is still at
    /// it. The stream in use is not touched, nor is the white noise's until every step
    /// that can fail is done. Checked on 2026-10-21 by changing the default device's format: every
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
        // SAFETY: as above.
        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }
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
            noise.open(&device);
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

impl Drop for WasapiDevice {
    fn drop(&mut self) {
        if let (Some(enumerator), Some(watcher)) = (&self.enumerator, &self.watcher) {
            // SAFETY: unregistering the callback registered in `enumerator`.
            unsafe {
                let _ = enumerator.UnregisterEndpointNotificationCallback(watcher);
            }
        }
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
    /// Stops it for good. Returns how many frames it had not played, the silent one
    /// among them until the device takes its first period; `None` where a stream that
    /// failed can no longer say.
    fn end(&self) -> Option<u32> {
        // SAFETY: a plain COM call on the stream this device owns.
        unsafe { self.client.Stop() }.ok()?;
        // SAFETY: as above.
        unsafe { self.client.GetCurrentPadding() }.ok()
    }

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

impl AudioDevice for WasapiDevice {
    fn open(&mut self) -> Result<NonZeroU32, AudioError> {
        self.stop();
        self.stream = None;
        if let Some(noise) = &mut self.noise {
            noise.close();
        }
        let enumerator = self.enumerator()?;
        let (last_open, chosen) = self.output.choose(|id| there(&enumerator, id).ok());
        // Whether or not it opens, or a notice from before a failure would ask for
        // another at every pass.
        self.last_open = last_open;
        let (stream, buffer) = self.open_stream(&enumerator, chosen)?;
        self.stream = Some(stream);
        Ok(buffer)
    }

    fn change_to(&mut self, output: OutputDevice) -> Result<ChangedOver, AudioError> {
        let enumerator = self.enumerator()?;
        let output = Arc::new(OutputNotices::new(output));
        self.notices.follow(&self.output, Some(&output));
        let (last_open, chosen) = output.choose(|id| there(&enumerator, id).ok());
        let opened = self.open_stream(&enumerator, chosen);
        let changed = opened.map(|(stream, buffer)| {
            let old = self.stream.replace(stream);
            self.output = output;
            self.last_open = last_open;
            let unplayed = old.and_then(|old| old.end());
            ChangedOver { buffer, unplayed }
        });
        self.notices.follow(&self.output, None);
        changed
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
        let stream = self.stream()?;
        if stream.playback == Playback::Stopped {
            // Nothing is written yet. The silent frame is, so that every start
            // begins with it, which `clock_position` takes off. What comes later
            // was not faded in without it either (15 of 15, 2026-12-27).
            stream.put(&[])?;
        }
        if stream.playback != Playback::Running {
            // SAFETY: a plain COM call on the stream this device owns.
            unsafe { stream.client.Start() }
                .map_err(|error| device_error("start the stream", &error))?;
            stream.playback = Playback::Running;
        }
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(stream) = &mut self.stream {
            // A stream that fails these is already broken, and the mixer
            // reopens it on the next error it sees.
            // SAFETY: a plain COM call on the stream this device owns.
            let _ = unsafe { stream.client.Stop() };
            // SAFETY: as above.
            let _ = unsafe { stream.client.Reset() };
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
        // In 100-nanosecond units, as `taken` is.
        let now = u128::try_from(counter)
            .ok()?
            .checked_mul(10_000_000)?
            .checked_div(u128::try_from(frequency).ok()?)?;
        let age_units = now.saturating_sub(u128::from(taken));
        let frames = u128::from(position)
            .checked_mul(u128::from(MIX.sample_rate.get()))?
            .checked_div(u128::from(stream.clock_frequency))?;
        // What the clock has counted since the start begins with the silent frame.
        let frames = frames.saturating_sub(u128::from(LEAD_FRAMES));
        Some(ClockReading {
            frames: u64::try_from(frames).ok()?,
            age: Duration::from_nanos(u64::try_from(age_units.checked_mul(100)?).ok()?),
        })
    }

    fn noise(&mut self, on: bool) -> Option<Duration> {
        self.noise.as_mut()?.play(on)
    }

    fn wait(&mut self, until: Until, timeout: Duration) -> Result<(), AudioError> {
        // Rounded up, so that a wait for a time does not end just before it.
        let timeout_ms = u32::try_from(timeout.as_micros().div_ceil(1_000)).unwrap_or(INFINITE);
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
        self.output.asks_for_another(self.last_open, went)
    }

    fn opened_on(&self) -> OpenedOn {
        self.last_open.on()
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Media::Audio::{
        DEVICE_STATE_DISABLED, DEVICE_STATE_NOTPRESENT, DEVICE_STATE_UNPLUGGED, eCapture,
    };

    use super::*;
    use verbatim_settings::WhiteNoiseVolume;

    /// The device has white noise to play where the settings have a volume of it, and
    /// none by default.
    #[test]
    fn the_device_has_the_settings_white_noise() {
        let events = WasapiEvents::new().expect("an event");
        let recorder = verbatim_recording::recorder::unrecorded();
        let has_noise = |player| {
            WasapiDevice::new(&events, &player, recorder)
                .noise
                .is_some()
        };
        assert!(!has_noise(PlayerConfig::default()));
        assert!(has_noise(PlayerConfig {
            white_noise_volume: WhiteNoiseVolume::new(10),
            ..PlayerConfig::default()
        }));
    }

    /// The default device's change asks for one more open, until that begins, and
    /// ends the audio thread's wait. The open here is only counted, as `open`
    /// counts it: whether this machine has a device does not matter.
    #[test]
    fn a_change_of_the_default_device_asks_for_one_open_and_wakes() {
        let events = WasapiEvents::new().expect("an event");
        let recorder = verbatim_recording::recorder::unrecorded();
        let mut device = WasapiDevice::new(&events, &PlayerConfig::default(), recorder);
        assert!(!device.needs_reopen(LastTry::Opened));
        device.notices.default_changed();
        device.notices.default_changed();
        assert!(device.needs_reopen(LastTry::Opened));
        // SAFETY: waiting on an event this test owns.
        let woken = unsafe { WaitForSingleObject(events.wake.raw(), 0) };
        assert_eq!(woken, windows::Win32::Foundation::WAIT_OBJECT_0);
        let _ = device.open();
        assert!(
            !device.needs_reopen(LastTry::Opened),
            "answered, whether or not it opened"
        );
        device.notices.default_changed();
        assert!(device.needs_reopen(LastTry::Opened));
    }

    /// Windows' notice that a device can be played on asks for another stream, and
    /// ends the audio thread's wait, only if it is the chosen one, in whose place the
    /// default one was opened. A notice that it is gone wakes the thread alone, which
    /// may have a stream on it to find failed.
    #[test]
    fn only_the_chosen_devices_return_asks_for_one_open_and_wakes() {
        const CHOSEN: &str = "{0.0.0.00000000}.{00000000-0000-0000-0000-000000000000}";
        const OTHER: &str = "{0.0.0.00000000}.{11111111-1111-1111-1111-111111111111}";
        let events = WasapiEvents::new().expect("an event");
        let recorder = verbatim_recording::recorder::unrecorded();
        let chosen = PlayerConfig {
            output_device: OutputDevice::Chosen(CHOSEN.to_owned()),
            ..PlayerConfig::default()
        };
        let mut device = WasapiDevice::new(&events, &chosen, recorder);
        // Whether it opened does not matter.
        let _ = device.open();
        assert_eq!(device.opened_on(), OpenedOn::InPlaceOfChosen);
        let watcher: IMMNotificationClient = DeviceWatcher {
            notices: Arc::clone(&device.notices),
        }
        .into();
        let woken = |id: &str, state| {
            // SAFETY: a call on the test's own object, whose text outlives it.
            unsafe { watcher.OnDeviceStateChanged(&HSTRING::from(id), state) }.expect("told");
            // SAFETY: waiting on an event this test owns.
            let result = unsafe { WaitForSingleObject(events.wake.raw(), 0) };
            result == windows::Win32::Foundation::WAIT_OBJECT_0
        };
        for (id, state, wakes) in [
            (OTHER, DEVICE_STATE_ACTIVE, false),
            (OTHER, DEVICE_STATE_UNPLUGGED, false),
            (CHOSEN, DEVICE_STATE_UNPLUGGED, true),
            (CHOSEN, DEVICE_STATE_NOTPRESENT, true),
            (CHOSEN, DEVICE_STATE_DISABLED, true),
        ] {
            assert_eq!(woken(id, state), wakes, "{id} {state:?}");
            assert!(!device.needs_reopen(LastTry::Opened), "{id} {state:?}");
        }
        assert!(woken(CHOSEN, DEVICE_STATE_ACTIVE));
        assert!(device.needs_reopen(LastTry::Opened));
        let _ = device.open();
        assert!(
            !device.needs_reopen(LastTry::Opened),
            "answered, whether or not it opened"
        );
    }

    /// Windows finds a device by its ID in any letter case; a recording device, and
    /// one this machine has had and has no more, is not one to play on. Nothing is
    /// played.
    #[test]
    #[ignore = "needs a sound device (Claude, 2026-12-27): cargo nextest run -p verbatim-audio-wasapi --run-ignored only"]
    fn only_an_output_device_that_is_there_is_found_by_its_id() {
        let events = WasapiEvents::new().expect("an event");
        let recorder = verbatim_recording::recorder::unrecorded();
        let mut device = WasapiDevice::new(&events, &PlayerConfig::default(), recorder);
        let devices = device.enumerator().expect("an enumerator");
        let id = |endpoint: &IMMDevice| {
            // SAFETY: a plain COM call on this thread, which has joined COM.
            let id = unsafe { endpoint.GetId() }.expect("an ID");
            // SAFETY: Windows' own text, left to the process's end.
            unsafe { id.to_string() }.expect("a text")
        };
        let found = |flow| {
            // SAFETY: as above.
            let endpoint = unsafe { devices.GetDefaultAudioEndpoint(flow, eConsole) }.ok()?;
            let id = id(&endpoint);
            let cases = [id.clone(), id.to_uppercase(), id.to_lowercase()];
            Some(cases.map(|id| there(&devices, &id).is_ok()))
        };
        assert_eq!(found(eRender), Some([true; 3]));
        assert_ne!(found(eCapture), Some([true; 3]));
        // SAFETY: as above.
        let gone = unsafe { devices.EnumAudioEndpoints(eRender, DEVICE_STATE_NOTPRESENT) };
        let gone = gone.expect("the devices");
        // SAFETY: as above.
        for index in 0..unsafe { gone.GetCount() }.expect("a count") {
            // SAFETY: as above.
            let id = id(&unsafe { gone.Item(index) }.expect("a device"));
            assert!(there(&devices, &id).is_err(), "{id}");
        }
    }

    /// A refusal by Windows is logged, and no other until Windows has accepted.
    #[test]
    fn refusals_to_leave_the_volume_alone_are_logged_once() {
        let refusal = || Err(windows::core::Error::from_hresult(HRESULT(-1)));
        let after = |before: Lowering, answer| {
            let (after, lines) = verbatim_test_log::logged(|| before.answered(answer));
            (after, lines.len())
        };
        assert_eq!(after(Lowering::NotAsked, refusal()), (Lowering::Refused, 1));
        assert_eq!(after(Lowering::Refused, refusal()), (Lowering::Refused, 0));
        assert_eq!(after(Lowering::Refused, Ok(())), (Lowering::OptedOut, 0));
        assert_eq!(after(Lowering::OptedOut, refusal()), (Lowering::Refused, 1));
    }

    /// Only what a stopped stream is given first begins with a silent frame. What
    /// that changes in what is heard, `tests/heard/main.rs` shows on a sound device.
    #[test]
    fn only_the_first_write_after_a_stop_begins_with_silence() {
        assert_eq!(Playback::Stopped.lead(), 1);
        assert_eq!(Playback::Queued.lead(), 0);
        assert_eq!(Playback::Running.lead(), 0);
    }

    /// Opening a stream has Windows leave Verbatim's volume alone during a call,
    /// which Windows accepts, and the mixer is told of the queue it asked for.
    /// Windows gives no way to read the preference back.
    #[test]
    #[ignore = "needs a sound device (Claude, 2026-12-25): cargo nextest run -p verbatim-audio-wasapi --run-ignored only"]
    fn opening_a_stream_opts_out_of_being_lowered_in_a_call() {
        let events = WasapiEvents::new().expect("an event");
        let recorder = verbatim_recording::recorder::unrecorded();
        let mut device = WasapiDevice::new(&events, &PlayerConfig::default(), recorder);
        assert_eq!(device.lowering, Lowering::NotAsked);
        let buffer = device.open().expect("a sound device");
        assert_eq!(device.lowering, Lowering::OptedOut);
        assert_eq!(
            buffer.get(),
            DEVICE_QUEUE_MS * MIX.sample_rate.get() / 1_000
        );
    }

    /// A wait on a handle that is no event fails, and is an error; a wait
    /// on a live event that times out is not.
    #[test]
    fn a_failed_wait_is_an_error_and_a_timed_out_one_is_not() {
        // SAFETY: a null handle is never waitable; Windows answers
        // `WAIT_FAILED` and touches nothing.
        let failed = unsafe { WaitForSingleObject(HANDLE::default(), 0) };
        assert!(matches!(
            waited("wait on no handle", failed),
            Err(AudioError::Device(_))
        ));
        let event = Event::new().expect("an event");
        // SAFETY: waiting on an event this test owns.
        let timed_out = unsafe { WaitForSingleObject(event.raw(), 0) };
        assert!(waited("wait on an unset event", timed_out).is_ok());
    }
}
