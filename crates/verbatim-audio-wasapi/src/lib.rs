//! The WASAPI output device (decisions D5 and D17).
//!
//! An event-driven shared-mode stream on the system's default render device,
//! in the device's own mix rate and channel layout as 32-bit float, so the
//! mixer's output needs no further conversion. The buffer is small (about
//! 40 ms) so a discarded queue is a short one; the mixer measures underruns
//! to check that it is not too small.
//!
//! Recovery. The device registers once, on the audio thread, for Windows'
//! endpoint notifications, and passes them to [`DeviceNotices`]: an open
//! stream is reopened when the default render device changes, and any
//! failure of the stream (a headset unplugged reports
//! `AUDCLNT_E_DEVICE_INVALIDATED`) is an error the mixer answers by
//! reopening. When an open fails, the mixer plays real-time silence in the
//! device's place, and the device asks to be opened again on the evidence
//! for its failure ([`open_failure`]): when there is no render device, at
//! the next notification that a device arrived, became active, or became
//! the default; for any other failure, which Windows need send no such
//! notification for clearing, also a second later.
//!
//! Tier: Windows-specific. The WASAPI implementation of `verbatim-audio`'s `AudioDevice` seam (decisions D5 and D17), a separate crate so the mixer and everything coded against it carries no Windows dependency. Start reading at `mixer(recorder)` and `WasapiDevice`.
//!
//! - The mixer's audio thread makes the device and calls `open`, so COM (MTA), the MMCSS "Pro Audio" registration and the stream live on that thread, and the device is dropped there. The device is not `Send`, which a `compile_fail` doctest on `WasapiDevice` pins.
//! - The stream's own running state and the mixer's `Device` record of what it asked are two facts, and neither judges the other's.
//! - `WasapiEvents::signal` makes auto-reset events, whose set stays until the next wait takes it, so no wake is lost; a wait Windows answers `WAIT_FAILED` is an `AudioError::Device`, never taken for a wake; when Windows cannot make an event the mixer does not build, so no thread waits on a lock in its place.
//! - A reopen is asked only by a notice (default device changed, a device available, a device's property changed), never at a deadline, except after a failure that can come from a device still there, since Windows sends no notification when such a failure clears: `open_failure` decides, and a missing render device waits for a notification with no timer.
//! - The mixer reopens with its shared state unlocked, so speech is never held up behind the device.

// Unit tests may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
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
        clippy::unwrap_used
    )
)]
// A wrapper crate: it wraps a Windows or C interface behind a safe API, so
// its unsafe code is allowed here and denied in every crate that uses it
// (`docs/design/lints-and-unsafe.md`, section 5).
#![allow(unsafe_code)]

use std::marker::PhantomData;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::time::Duration;
use verbatim_log::{self as log, Category};
use verbatim_recording::recorder::Recorder;

use verbatim_audio::{
    AudioDevice, AudioError, ClockReading, DeviceEvents, DeviceFormat, DeviceNotices, MixerBuilder,
    Signal, Waker,
};
use verbatim_process::scheduling::{ThreadPriority, prioritize_role};
use windows::Win32::Foundation::{HANDLE, RPC_E_CHANGED_MODE, WAIT_EVENT, WAIT_FAILED};
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient,
    IAudioClock, IAudioRenderClient, IMMDeviceEnumerator, IMMNotificationClient,
    MMDeviceEnumerator, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0, eConsole,
    eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::{GUID, HRESULT, PCWSTR};

use watcher::DeviceWatcher;

/// Requested render buffer, in 100-nanosecond units: about 40 ms.
const BUFFER_DURATION_HNS: i64 = 400_000;

/// `WAVE_FORMAT_EXTENSIBLE`, the format tag of a [`WAVEFORMATEXTENSIBLE`].
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

/// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`: 32-bit float samples.
const SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x0000_0003_0000_0010_8000_00aa_0038_9b71);

/// `E_NOTFOUND`, what `GetDefaultAudioEndpoint` returns when the system has
/// no render device: `HRESULT_FROM_WIN32(ERROR_NOT_FOUND)`, the bit
/// pattern of a `u32` read as the signed value the type holds.
const E_NOTFOUND: HRESULT = HRESULT(0x8007_0490_u32.cast_signed());

/// How long after a failed open, other than for a missing device, to try
/// it again, since Windows sends no notification when such a failure
/// clears ([`open_failure`]).
const OPEN_RETRY: Duration = Duration::from_secs(1);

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

    use verbatim_audio::{DeviceNotice, DeviceNotices};
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::{
        DEVICE_STATE, DEVICE_STATE_ACTIVE, EDataFlow, ERole, IMMNotificationClient,
        IMMNotificationClient_Impl, eConsole, eRender,
    };
    use windows::core::PCWSTR;
    use windows_core::implement;

    /// Passes Windows' endpoint notifications to the device's notices,
    /// which ask for a reopen and wake the audio thread when one could
    /// help. An arrival or activation is not filtered by data flow, since
    /// telling a capture device from a render one would take a call into
    /// the enumerator from the callback; it costs a reopen only while an
    /// open has failed.
    #[implement(IMMNotificationClient)]
    pub(super) struct DeviceWatcher {
        pub(super) notices: DeviceNotices,
    }

    impl IMMNotificationClient_Impl for DeviceWatcher_Impl {
        fn OnDeviceStateChanged(
            &self,
            _device: &PCWSTR,
            state: DEVICE_STATE,
        ) -> windows::core::Result<()> {
            if state == DEVICE_STATE_ACTIVE {
                self.notices.notify(DeviceNotice::Available);
            }
            Ok(())
        }

        fn OnDeviceAdded(&self, _device: &PCWSTR) -> windows::core::Result<()> {
            self.notices.notify(DeviceNotice::Available);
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
                self.notices.notify(DeviceNotice::DefaultChanged);
            }
            Ok(())
        }

        /// Changing a device's format in place raises only property
        /// changes, which a device refused for its format reopens on.
        fn OnPropertyValueChanged(
            &self,
            _device: &PCWSTR,
            _key: &PROPERTYKEY,
        ) -> windows::core::Result<()> {
            self.notices.notify(DeviceNotice::PropertyChanged);
            Ok(())
        }
    }
}

/// An open shared-mode stream.
struct Stream {
    client: IAudioClient,
    render: IAudioRenderClient,
    /// The stream's clock, with its frequency in units a second and the
    /// stream's sample rate, for the latency ledger's device clock stage.
    clock: IAudioClock,
    clock_frequency: u64,
    sample_rate: u32,
    event: Event,
    channels: usize,
    running: bool,
}

/// What a failed open waits for before it is tried again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Evidence {
    /// A notification: a device arrived, became active, or became the
    /// default.
    Notification,
    /// A deadline as well as a notification, since Windows sends none when
    /// the failure clears.
    Deadline,
}

/// What evidence an open that failed with `error` waits for.
///
/// - No render device (`GetDefaultAudioEndpoint` returns `E_NOTFOUND`):
///   Windows reports the next one as it arrives (`OnDeviceAdded`), becomes
///   active (`OnDeviceStateChanged`) and becomes the default
///   (`OnDefaultDeviceChanged`).
/// - Anything else is tried again at a deadline, [`OPEN_RETRY`], as well,
///   since the endpoint notifications report endpoints arriving, leaving,
///   changing state or becoming the default, and an endpoint's properties
///   changing, never that a failure on a device still there has cleared.
///   An active device refuses the stream when another program holds it in
///   exclusive mode (`AUDCLNT_E_DEVICE_IN_USE`), the audio service is not
///   running, or the engine lacked a resource. Checked on 2026-10-21: with
///   the default device held in exclusive mode, a shared open failed with
///   `AUDCLNT_E_DEVICE_IN_USE`, releasing the device raised no
///   notification in the five seconds after, and a shared open then
///   succeeded.
/// - `AUDCLNT_E_DEVICE_INVALIDATED` is among them: besides a device that
///   went away, it reports a device reconfigured in place, which stays the
///   default and active. Checked on 2026-10-21 by changing the default
///   device's format: every open stream failed with it, and an open made
///   while the engine was still reconfiguring failed with it too. Windows
///   raised only property changes, all before that open returned (in one
///   trial before it began, so even passing them on would not have asked
///   for another open), and nothing in the five seconds after; an open
///   about 60 ms later succeeded.
fn open_failure(error: &windows::core::Error) -> Evidence {
    if error.code() == E_NOTFOUND {
        Evidence::Notification
    } else {
        Evidence::Deadline
    }
}

/// A stream that could not be opened: the error, and what the next open
/// waits for.
struct OpenFailure {
    error: AudioError,
    evidence: Evidence,
}

impl From<AudioError> for OpenFailure {
    fn from(error: AudioError) -> Self {
        Self {
            error,
            evidence: Evidence::Deadline,
        }
    }
}

/// `context` and the Windows `error`, as a failed open, with the evidence
/// its next open waits for.
fn open_error(context: &str, error: &windows::core::Error) -> OpenFailure {
    OpenFailure {
        error: device_error(context, error),
        evidence: open_failure(error),
    }
}

/// A mixer playing through the WASAPI device: its events made here, the
/// device made by the mixer on its audio thread ([`MixerBuilder::new`]).
///
/// # Errors
///
/// Returns [`AudioError::Device`] when the wake event cannot be created.
pub fn mixer(recorder: &'static Recorder) -> Result<MixerBuilder, AudioError> {
    let events = WasapiEvents::new()?;
    let device = events.clone();
    Ok(MixerBuilder::new(Box::new(events), move || {
        Box::new(WasapiDevice::new(&device, recorder))
    }))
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
/// `Send`: the mixer makes it on its audio thread, where it joins COM,
/// registers with MMCSS and is dropped, and one made on another thread
/// cannot be moved there:
///
/// ```compile_fail
/// use verbatim_audio::{AudioDevice, MixerBuilder};
/// use verbatim_audio_wasapi::{WasapiDevice, WasapiEvents};
///
/// let events = WasapiEvents::new().unwrap();
/// let device = WasapiDevice::new(&events, verbatim_recording::recorder::unrecorded());
/// let _mixer = MixerBuilder::new(Box::new(events), move || {
///     Box::new(device) as Box<dyn AudioDevice>
/// });
/// ```
pub struct WasapiDevice {
    enumerator: Option<IMMDeviceEnumerator>,
    /// The notification client, once registered with `enumerator`.
    watcher: Option<IMMNotificationClient>,
    stream: Option<Stream>,
    notices: DeviceNotices,
    events: WasapiEvents,
    /// Bound to the thread that made it, the mixer's audio thread.
    _audio_thread: PhantomData<*const ()>,
}

impl WasapiDevice {
    /// A device that opens the default render endpoint when the mixer asks,
    /// woken by `events`' waker, its notices written to `recorder`.
    #[must_use]
    pub fn new(events: &WasapiEvents, recorder: &'static Recorder) -> Self {
        Self {
            enumerator: None,
            watcher: None,
            stream: None,
            notices: DeviceNotices::new(waker(&events.wake), recorder),
            events: events.clone(),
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
        // This runs once, on the audio thread that drives the device: it
        // renders audio, so it is scheduled ahead of ordinary work and keeps
        // the small buffer fed while Verbatim or the system is busy
        // (decision D15).
        prioritize_role("audio render", ThreadPriority::ProAudio);
        // SAFETY: standard activation of the system device enumerator.
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                .map_err(|error| device_error("create device enumerator", &error))?;
        let watcher: IMMNotificationClient = DeviceWatcher {
            notices: self.notices.clone(),
        }
        .into();
        // SAFETY: the watcher is kept alive in `self` for as long as the
        // enumerator it is registered with.
        match unsafe { enumerator.RegisterEndpointNotificationCallback(&watcher) } {
            Ok(()) => self.watcher = Some(watcher),
            Err(error) => {
                log::warning!(
                    Category::Audio,
                    %error, "device changes will not be followed, and a failed open is tried again each second"
                );
            }
        }
        self.enumerator = Some(enumerator.clone());
        Ok(enumerator)
    }

    /// Opens a shared-mode stream on the current default render device.
    fn open_stream(&mut self) -> Result<(Stream, DeviceFormat), OpenFailure> {
        let enumerator = self.enumerator()?;
        // The COM calls below are plain calls on objects this thread owns.
        // SAFETY: as above.
        let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
            .map_err(|error| open_error("no default render device", &error))?;
        // SAFETY: as above.
        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }
            .map_err(|error| open_error("activate audio client", &error))?;
        // SAFETY: as above; the mix format pointer is read once and freed
        // with CoTaskMemFree below.
        let mix = unsafe { client.GetMixFormat() }
            .map_err(|error| open_error("read the mix format", &error))?;
        // SAFETY: `mix` points to the format the call allocated, at least a
        // WAVEFORMATEX, which is packed, so any alignment will do.
        let header = unsafe { mix.read_unaligned() };
        // Parsed once, where Windows gives it: a format with no rate or no
        // channels is no device's.
        let pcm = verbatim_audio::PcmFormat::parse(header.nSamplesPerSec, header.nChannels)?;
        let (sample_rate, channels) = (pcm.sample_rate.get(), pcm.channels.get());
        let channel_mask = if header.wFormatTag == WAVE_FORMAT_EXTENSIBLE {
            // SAFETY: the tag says the allocation is a WAVEFORMATEXTENSIBLE,
            // also packed.
            unsafe { mix.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned() }.dwChannelMask
        } else {
            0
        };
        // SAFETY: the format was allocated for this caller with the COM task
        // allocator and is not used again.
        unsafe { CoTaskMemFree(Some(mix.cast_const().cast())) };

        // Four bytes a sample, the float format asked for below.
        let block_align = channels.checked_mul(4).ok_or_else(|| {
            AudioError::Device(format!("a mix format of {channels} channels is too wide"))
        })?;
        let bytes_per_second =
            sample_rate
                .checked_mul(u32::from(block_align))
                .ok_or_else(|| {
                    AudioError::Device(format!(
                        "a mix format of {sample_rate} Hz and {channels} channels is too fast"
                    ))
                })?;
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
            dwChannelMask: channel_mask,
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
                BUFFER_DURATION_HNS,
                0,
                (&raw const format).cast(),
                None,
            )
        }
        .map_err(|error| open_error("initialize the stream", &error))?;
        let event = Event::new()?;
        // SAFETY: as above; the event outlives the client, as `Stream`'s
        // field order ensures.
        unsafe { client.SetEventHandle(event.raw()) }
            .map_err(|error| open_error("set the render event", &error))?;
        // SAFETY: as above.
        let buffer_frames = unsafe { client.GetBufferSize() }
            .map_err(|error| open_error("read the buffer size", &error))?;
        let buffer_frames = std::num::NonZeroU32::new(buffer_frames)
            .ok_or_else(|| AudioError::Device("the stream's buffer holds no frames".to_owned()))?;
        // SAFETY: as above.
        let render: IAudioRenderClient = unsafe { client.GetService() }
            .map_err(|error| open_error("get the render client", &error))?;
        // SAFETY: as above.
        let clock: IAudioClock = unsafe { client.GetService() }
            .map_err(|error| open_error("get the stream's clock", &error))?;
        // SAFETY: a plain COM call on the clock just obtained.
        let clock_frequency = unsafe { clock.GetFrequency() }
            .map_err(|error| open_error("read the clock's frequency", &error))?;
        Ok((
            Stream {
                client,
                render,
                clock,
                clock_frequency,
                sample_rate,
                event,
                channels: usize::from(channels),
                running: false,
            },
            DeviceFormat {
                sample_rate: pcm.sample_rate,
                channels: pcm.channels,
                buffer_frames,
            },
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

impl WasapiDevice {
    /// The open stream, or the error for a device that is not open.
    fn stream(&mut self) -> Result<&mut Stream, AudioError> {
        self.stream
            .as_mut()
            .ok_or_else(|| AudioError::Device("the device is not open".to_owned()))
    }
}

impl AudioDevice for WasapiDevice {
    fn open(&mut self) -> Result<DeviceFormat, AudioError> {
        self.stop();
        self.stream = None;
        self.notices.opening();
        match self.open_stream() {
            Ok((stream, format)) => {
                log::info!(
                    Category::Audio,
                    sample_rate = format.sample_rate,
                    channels = format.channels,
                    buffer_frames = format.buffer_frames,
                    "audio device opened"
                );
                self.notices.opened();
                self.stream = Some(stream);
                Ok(format)
            }
            Err(OpenFailure { error, evidence }) => {
                // Without a registered watcher no notification comes, so
                // every failure waits for the deadline.
                if evidence == Evidence::Notification && self.watcher.is_some() {
                    log::info!(
                        Category::Audio,
                        "the audio device will be opened again when Windows reports a device that could open"
                    );
                    self.notices.failed(None);
                } else {
                    log::info!(
                        Category::Audio,
                        "the audio device will be opened again in a second, since Windows reports nothing when this failure clears"
                    );
                    self.notices.failed(Some(OPEN_RETRY));
                }
                Err(error)
            }
        }
    }

    /// The stream is closed, and the device asks for another open when
    /// Windows reports the default device changing, a device arriving, or a
    /// device's properties changing, as changing its format raises
    /// ([`DeviceNotices::refused`]); never at a deadline, so a format that
    /// stays too large is not opened again and again.
    fn refuse(&mut self) {
        self.stop();
        self.stream = None;
        self.notices.refused();
    }

    fn open_failed(&self) -> bool {
        self.notices.open_failed()
    }

    fn queued_frames(&mut self) -> Result<u32, AudioError> {
        let stream = self.stream()?;
        // SAFETY: a plain COM call on the stream this device owns.
        unsafe { stream.client.GetCurrentPadding() }
            .map_err(|error| device_error("read the queue length", &error))
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        let stream = self.stream()?;
        let frames = samples
            .len()
            .checked_div(stream.channels)
            .ok_or_else(|| AudioError::Stream("the stream has no channels".to_owned()))?;
        if frames == 0 {
            // Less than a frame is nothing to play, and GetBuffer(0) need
            // not return a pointer to copy into.
            return Ok(());
        }
        let frame_count = u32::try_from(frames).map_err(|error| {
            AudioError::Stream(format!("write larger than the buffer: {error}"))
        })?;
        // At most `samples.len()` floats, which already fit in memory.
        let bytes = frames
            .saturating_mul(stream.channels)
            .saturating_mul(std::mem::size_of::<f32>());
        // SAFETY: GetBuffer returns room for `frames` frames of the stream's
        // float format, `bytes` bytes, which is exactly what is copied, byte
        // by byte, so the buffer's alignment, which WASAPI does not
        // document, does not matter; `frames` is not zero, so the pointer is
        // valid. The buffer is released with the same frame count.
        let buffer = unsafe { stream.render.GetBuffer(frame_count) }
            .map_err(|error| device_error("get the render buffer", &error))?;
        // SAFETY: as above: `buffer` has room for `bytes` bytes, and
        // `samples` holds at least that many.
        unsafe {
            std::ptr::copy_nonoverlapping(samples.as_ptr().cast::<u8>(), buffer, bytes);
        }
        // SAFETY: as above.
        unsafe { stream.render.ReleaseBuffer(frame_count, 0) }
            .map_err(|error| device_error("release the render buffer", &error))
    }

    fn start(&mut self) -> Result<(), AudioError> {
        let stream = self.stream()?;
        if !stream.running {
            // SAFETY: a plain COM call on the stream this device owns.
            unsafe { stream.client.Start() }
                .map_err(|error| device_error("start the stream", &error))?;
            stream.running = true;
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
            stream.running = false;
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
            .checked_mul(u128::from(stream.sample_rate))?
            .checked_div(u128::from(stream.clock_frequency))?;
        Some(ClockReading {
            frames: u64::try_from(frames).ok()?,
            age: Duration::from_nanos(u64::try_from(age_units.checked_mul(100)?).ok()?),
        })
    }

    fn wait(&mut self, timeout: Duration) -> Result<(), AudioError> {
        // A notification that asks for a reopen signals `wake` from its
        // callback; a failure retried at a deadline ends the wait by then.
        let timeout = self.notices.wait_limit(timeout);
        let timeout_ms = u32::try_from(timeout.as_millis()).unwrap_or(INFINITE);
        // Each wait is on event handles this device owns.
        let result = match &self.stream {
            Some(stream) if stream.running => {
                // SAFETY: as above.
                unsafe {
                    WaitForMultipleObjects(
                        &[stream.event.raw(), self.events.wake.raw()],
                        false,
                        timeout_ms,
                    )
                }
            }
            Some(_) | None => {
                // SAFETY: as above.
                unsafe { WaitForSingleObject(self.events.wake.raw(), timeout_ms) }
            }
        };
        waited("wait on the device", result)
    }

    fn needs_reopen(&self) -> bool {
        self.notices.needs_reopen()
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Media::Audio::AUDCLNT_E_DEVICE_INVALIDATED;

    use super::*;

    #[test]
    fn an_open_that_finds_the_device_invalidated_is_tried_again_at_the_deadline() {
        let error = windows::core::Error::from_hresult(AUDCLNT_E_DEVICE_INVALIDATED);
        assert_eq!(open_failure(&error), Evidence::Deadline);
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
