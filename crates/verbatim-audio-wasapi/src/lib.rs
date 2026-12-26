//! The WASAPI output device (decisions D5 and D17).
//!
//! An event-driven shared-mode stream on the system's default render device, in
//! the mixer's format ([`MIX`]), which Windows converts for the device: it
//! inserts a channel matrixer and a sample rate converter between any
//! uncompressed format and the engine's. The buffer it asks for is
//! `DEVICE_QUEUE_MS` long, whose docs say why; the mixer counts underruns to
//! check that it is not too short.
//!
//! The device registers once, on the audio thread at its first open, for
//! Windows' endpoint notifications, and keeps one: how often the default render
//! device has changed ([`Defaults`]), which it compares with the count its stream
//! was opened at. A device that arrives is found by the next open. When a stream
//! is opened, and what becomes of speech where none can be, is the mixer's
//! (`verbatim-audio`, "The device").
//!
//! Tier: Windows-specific. The WASAPI implementation of `verbatim-audio`'s `AudioDevice` seam (decisions D5 and D17), a separate crate so the mixer and everything coded against it carries no Windows dependency. Start reading at `mixer(recorder)` and `WasapiDevice`.
//!
//! - The mixer's audio thread makes the device and calls `open`, so COM (MTA) and the stream live on that thread, which its owner registers with MMCSS (`MixerBuilder::on_audio_thread`), and the device is dropped there. The device is not `Send`.
//! - What a stream plays after a stop begins with one silent frame, which the mixer never hears of (`Playback`): Windows fades in a stream that starts on a frame that is not silent, over 10 ms, and an utterance's first consonant with it.
//! - Windows is told, as each stream opens, not to lower Verbatim during a call in another program (`never_lowered`).
//! - The stream's own running state and the mixer's `Device` record of what it asked are two facts, and neither judges the other's.
//! - `WasapiEvents::signal` makes auto-reset events, whose set stays until the next wait takes it, so no wake is lost; a wait Windows answers `WAIT_FAILED` is an `AudioError::Device`, never taken for a wake; when Windows cannot make an event the mixer does not build, so no thread waits on a lock in its place.
//! - The default device's change wakes the audio thread, which may be waiting for it with no stream open (`Stream::Reopening`).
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

use std::marker::PhantomData;
use std::num::NonZeroU32;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use verbatim_log::{self as log, Category};
use verbatim_recording::recorder::{Carrier, Observed, Recorder, SpeechLines as _, carrier};

use verbatim_audio::{
    AudioDevice, AudioError, AudioSettings, ClockReading, DEVICE_QUEUE_MS, DeviceEvents, MIX,
    MixerBuilder, Signal, Until, Waker,
};
use windows::Win32::Foundation::{HANDLE, RPC_E_CHANGED_MODE, WAIT_EVENT, WAIT_FAILED};
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient,
    IAudioClock, IAudioRenderClient, IAudioSessionControl2, IAudioSessionManager2, IMMDevice,
    IMMDeviceEnumerator, IMMNotificationClient, MMDeviceEnumerator, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::{GUID, HRESULT, Interface as _, PCWSTR};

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

/// The `#[implement]`-generated COM object lives in its own module so the
/// module-level allow covers the macro's generated glue (which uses
/// `#[inline(always)]` and reference-to-raw-pointer casts the pedantic group
/// flags) without loosening the lint for hand-written code.
mod watcher {
    #![allow(clippy::inline_always, clippy::ref_as_ptr)]

    use std::sync::Arc;

    use super::Defaults;
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::{
        DEVICE_STATE, EDataFlow, ERole, IMMNotificationClient, IMMNotificationClient_Impl,
        eConsole, eRender,
    };
    use windows::core::PCWSTR;
    use windows_core::implement;

    /// Counts the default render device's changes, of all that Windows tells of
    /// its endpoints.
    #[implement(IMMNotificationClient)]
    pub(super) struct DeviceWatcher {
        pub(super) defaults: Arc<Defaults>,
    }

    impl IMMNotificationClient_Impl for DeviceWatcher_Impl {
        fn OnDeviceStateChanged(
            &self,
            _device: &PCWSTR,
            _state: DEVICE_STATE,
        ) -> windows::core::Result<()> {
            Ok(())
        }

        fn OnDeviceAdded(&self, _device: &PCWSTR) -> windows::core::Result<()> {
            Ok(())
        }

        fn OnDeviceRemoved(&self, _device: &PCWSTR) -> windows::core::Result<()> {
            Ok(())
        }

        fn OnDefaultDeviceChanged(
            &self,
            flow: EDataFlow,
            role: ERole,
            _device: &PCWSTR,
        ) -> windows::core::Result<()> {
            if flow == eRender && role == eConsole {
                self.defaults.changed();
            }
            Ok(())
        }

        fn OnPropertyValueChanged(
            &self,
            _device: &PCWSTR,
            _key: &PROPERTYKEY,
        ) -> windows::core::Result<()> {
            Ok(())
        }
    }
}

/// How often the default render device has changed: raised on Windows' thread,
/// read on the audio thread.
struct Defaults {
    changes: AtomicU64,
    waker: Waker,
    /// What writes each change to the process's recording.
    lines: Carrier<carrier::Speech>,
}

impl Defaults {
    /// Counts a change, then wakes the audio thread, whose next pass finds it.
    fn changed(&self) {
        // Written on Windows' thread, which may take the recorder's lock, and
        // says how long after a stream failed the next default was named.
        self.lines.observe(|| {
            verbatim_recording::line::Recorded::of("default changed", &()).map(Observed::Device)
        });
        self.changes.fetch_add(1, Ordering::AcqRel);
        (self.waker)();
    }

    fn count(&self) -> u64 {
        self.changes.load(Ordering::Acquire)
    }
}

/// Where a stream is between its stops.
///
/// Windows fades a stream in when the first frame it is given after a start is
/// not silent: measured on 2026-12-25 by capturing what this process played, at
/// 0.2% of what was given over the first 16 frames, 17% by 5 ms and all of it
/// from 10 ms. The leading silence of speech is trimmed, and the mixer stops the
/// stream whenever it has nothing to play, so that took the first consonant of
/// what is said after a pause. One silent frame before it prevents the fade, as
/// in NVDA (`nvda/nvdaHelper/local/wasapi.cpp` 360 to 365, NVDA discussion 17697). A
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

/// A mixer of `settings` playing through the WASAPI device: its events made here, the
/// device made by the mixer on its audio thread ([`MixerBuilder::new`]). That
/// thread runs at normal priority unless the caller raises it
/// ([`MixerBuilder::on_audio_thread`]).
///
/// # Errors
///
/// Returns [`AudioError::Device`] when the wake event cannot be created.
pub fn mixer(
    recorder: &'static Recorder,
    settings: AudioSettings,
) -> Result<MixerBuilder, AudioError> {
    let events = WasapiEvents::new()?;
    let device = events.clone();
    let make = move || -> Box<dyn AudioDevice> { Box::new(WasapiDevice::new(&device, recorder)) };
    Ok(MixerBuilder::new(Box::new(events), MIX, settings, make))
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
    defaults: Arc<Defaults>,
    /// The default device's changes when the last open began.
    opened_at: u64,
    events: WasapiEvents,
    lowering: Lowering,
    /// Bound to the thread that made it, the mixer's audio thread.
    _audio_thread: PhantomData<*const ()>,
}

impl WasapiDevice {
    /// A device that opens the default render endpoint when the mixer asks,
    /// woken by `events`' waker, the default device's changes written to `recorder`.
    #[must_use]
    pub fn new(events: &WasapiEvents, recorder: &'static Recorder) -> Self {
        Self {
            enumerator: None,
            watcher: None,
            stream: None,
            defaults: Arc::new(Defaults {
                changes: AtomicU64::new(0),
                waker: waker(&events.wake),
                lines: Carrier::of(recorder),
            }),
            opened_at: 0,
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
            defaults: Arc::clone(&self.defaults),
        }
        .into();
        // SAFETY: the watcher is kept alive in `self` for as long as the
        // enumerator it is registered with.
        match unsafe { enumerator.RegisterEndpointNotificationCallback(&watcher) } {
            Ok(()) => self.watcher = Some(watcher),
            Err(error) => {
                log::warning!(
                    Category::Audio,
                    %error, "the default audio device's changes will not be followed; another is opened only when this one fails"
                );
            }
        }
        self.enumerator = Some(enumerator.clone());
        Ok(enumerator)
    }

    /// Opens a shared-mode stream on the current default render device, with the
    /// frames its buffer holds beside the silent one ([`Playback`]).
    ///
    /// A failure may clear with no notification from Windows, so none is waited
    /// for: an active device refuses a stream while another program holds it in
    /// exclusive mode (`AUDCLNT_E_DEVICE_IN_USE`), and one reconfigured in place
    /// refuses with `AUDCLNT_E_DEVICE_INVALIDATED` while the engine is still at
    /// it. Checked on 2026-10-21 by changing the default device's format: every
    /// open stream failed with that, so did an open made at once, and one about
    /// 60 ms later succeeded.
    fn open_stream(&mut self) -> Result<(Stream, NonZeroU32), AudioError> {
        let enumerator = self.enumerator()?;
        // The COM calls below are plain calls on objects this thread owns.
        // SAFETY: as above.
        let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
            .map_err(|error| device_error("find the default render device", &error))?;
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
        // Read first: a change while this runs asks for another.
        self.opened_at = self.defaults.count();
        let (stream, buffer) = self.open_stream()?;
        self.stream = Some(stream);
        Ok(buffer)
    }

    /// Counts the silent frame too until the device takes its first period, which
    /// the mixer, knowing how much it wrote, leaves out.
    fn queued_frames(&mut self) -> Result<u32, AudioError> {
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

    fn needs_reopen(&self) -> bool {
        self.defaults.count() != self.opened_at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default device's change asks for one more open, until that begins, and
    /// ends the audio thread's wait. The open here is only counted, as `open`
    /// counts it: whether this machine has a device does not matter.
    #[test]
    fn a_change_of_the_default_device_asks_for_one_open_and_wakes() {
        let events = WasapiEvents::new().expect("an event");
        let recorder = verbatim_recording::recorder::unrecorded();
        let mut device = WasapiDevice::new(&events, recorder);
        assert!(!device.needs_reopen());
        device.defaults.changed();
        device.defaults.changed();
        assert!(device.needs_reopen());
        // SAFETY: waiting on an event this test owns.
        let woken = unsafe { WaitForSingleObject(events.wake.raw(), 0) };
        assert_eq!(woken, windows::Win32::Foundation::WAIT_OBJECT_0);
        let _ = device.open();
        assert!(!device.needs_reopen(), "answered, whether or not it opened");
        device.defaults.changed();
        assert!(device.needs_reopen());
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
        let mut device = WasapiDevice::new(&events, recorder);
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
