//! White noise beside what the mixer plays: a stream of its own on the same device,
//! as NVDA's `SilencePlayer` has (`nvda/nvdaHelper/local/wasapi.cpp` 716 to 836). So
//! a cut leaves it playing and what is said next does not wait behind it. NVDA
//! writes it on a thread of its own, and here the audio thread does, between its
//! passes. Its failure ends the noise alone.

use std::time::Duration;

use verbatim_audio::{AudioError, MIX, NoisePlayed};
use verbatim_log::{self as log, Category};
use verbatim_recording::recorder::Recorder;
use verbatim_windows_calls::api::passed::DeviceApi as _;
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient, IAudioRenderClient, IMMDevice,
    WAVE_FORMAT_PCM, WAVEFORMATEX,
};

use super::{Asked, Closing, UNITS_PER_MS, calls, client, device_error};

/// How much noise the stream is asked to hold, in milliseconds: NVDA's `BUFFER_MS`.
const HELD_MS: i64 = 400;

/// How soon more is written: once half of that has played, as NVDA waits.
const AGAIN: Duration = Duration::from_millis(200);

/// The noise and the stream that plays it.
pub(crate) struct Noise {
    /// What is played over and over: samples of one channel.
    stretch: Vec<i16>,
    /// `None` before the device opens, and once the noise has failed.
    stream: Option<NoiseStream>,
}

pub(crate) struct NoiseStream {
    client: IAudioClient,
    render: IAudioRenderClient,
    /// The frames its buffer holds.
    buffer: u32,
    playing: Playing,
}

/// What the stream does.
#[derive(Clone, Copy)]
enum Playing {
    /// It is stopped, with nothing queued.
    Stopped,
    /// It is started, and this sample of the stretch is written next.
    From(usize),
}

impl Noise {
    pub(crate) fn new(stretch: Vec<i16>) -> Self {
        Self {
            stretch,
            stream: None,
        }
    }

    /// Opens a stream on `device`, stopped, which plays without the device's effects where
    /// it `skips_effects`.
    pub(crate) fn open(&mut self, device: &IMMDevice, skips_effects: bool) {
        self.stream = NoiseStream::open(device, skips_effects)
            .inspect_err(failed)
            .ok();
    }

    /// Closes the stream, if one is open.
    pub(crate) fn close(&mut self, recorder: &'static Recorder) {
        if let Some(stream) = self.stream.take() {
            let _ = calls(recorder).close(Closing::Noise(stream, None));
        }
    }

    /// Keeps the noise playing, or stops it: what was written of it, and how soon to do
    /// so again. At once where it has just failed, since the device has then most likely
    /// gone, which the mixer finds as it looks. `recorder` writes its start, its stop
    /// and its close.
    pub(crate) fn play(&mut self, on: bool, recorder: &'static Recorder) -> Option<NoisePlayed> {
        let stream = self.stream.as_mut()?;
        if !on {
            stream.stop(recorder);
            return None;
        }
        let (written, filled) = stream.fill(&self.stretch, recorder);
        let again = match filled {
            Ok(()) => AGAIN,
            Err(error) => {
                failed(&error);
                if let Some(stream) = self.stream.take() {
                    let _ = calls(recorder).close(Closing::Noise(stream, Some(&error)));
                }
                Duration::ZERO
            }
        };
        Some(NoisePlayed { written, again })
    }
}

#[cfg(test)]
impl Noise {
    pub(crate) fn is_open(&self) -> bool {
        self.stream.is_some()
    }

    /// Starts the open stream unknown to it, so that its own start fails.
    pub(crate) fn start_unseen(&self) {
        let stream = self.stream.as_ref().expect("it is open");
        // SAFETY: a plain COM call on the stream this owns.
        unsafe { stream.client.Start() }.expect("it starts");
    }
}

fn failed(error: &impl std::fmt::Display) {
    log::warning!(
        Category::Audio,
        %error, "the white noise ended; none is played until an audio device is opened again"
    );
}

impl NoiseStream {
    fn open(device: &IMMDevice, skips_effects: bool) -> windows::core::Result<Self> {
        let client = client(device, skips_effects)?;
        // NVDA's own format, so that Windows makes of it for the device what it
        // makes of NVDA's: one channel of 16 bits.
        let format = WAVEFORMATEX {
            wFormatTag: u16::try_from(WAVE_FORMAT_PCM)?,
            nChannels: 1,
            nSamplesPerSec: MIX.sample_rate.get(),
            nAvgBytesPerSec: MIX.sample_rate.get().saturating_mul(2),
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        // SAFETY: a plain COM call on an object this thread owns; `format` outlives the call, which copies it.
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                HELD_MS.saturating_mul(UNITS_PER_MS),
                0,
                &raw const format,
                None,
            )
        }?;
        // SAFETY: as above.
        let buffer = unsafe { client.GetBufferSize() }?;
        // SAFETY: as above.
        let render = unsafe { client.GetService() }?;
        Ok(Self {
            client,
            render,
            buffer,
            playing: Playing::Stopped,
        })
    }

    /// Writes as much of `stretch`, over and over, as there is room for, and starts
    /// the stream if it is stopped: the frames written, and whether it plays, since a
    /// start may fail once they are.
    fn fill(
        &mut self,
        stretch: &[i16],
        recorder: &'static Recorder,
    ) -> (u32, Result<(), AudioError>) {
        let (written, next) = match self.write(stretch) {
            Ok(done) => done,
            Err(error) => return (0, Err(device_error("write the white noise", &error))),
        };
        if let Playing::Stopped = self.playing
            && let Err(refused) = calls(recorder).noise(Asked(&self.client), true)
        {
            return (written, Err(refused.0));
        }
        self.playing = Playing::From(next);
        (written, Ok(()))
    }

    /// Writes as much of `stretch` as there is room for, and gives the frames written
    /// and the sample of it that comes next.
    fn write(&self, stretch: &[i16]) -> windows::core::Result<(u32, usize)> {
        let mut next = match self.playing {
            Playing::Stopped => 0,
            Playing::From(next) => next,
        };
        // SAFETY: a plain COM call on the stream this owns.
        let queued = unsafe { self.client.GetCurrentPadding() }?;
        let room = self.buffer.saturating_sub(queued);
        if room > 0 {
            // SAFETY: as above; the buffer is released below with the same count.
            let buffer = unsafe { self.render.GetBuffer(room) }?;
            let room_samples = usize::try_from(room)?;
            let mut written = 0_usize;
            while written < room_samples {
                if next >= stretch.len() {
                    next = 0;
                }
                let left = stretch.get(next..).unwrap_or_default();
                let count = left.len().min(room_samples.saturating_sub(written));
                if count == 0 {
                    break;
                }
                let bytes = count.saturating_mul(size_of::<i16>());
                // SAFETY: the buffer has room for `room` frames of one sample, and
                // `written` is less.
                let to = unsafe { buffer.add(written.saturating_mul(size_of::<i16>())) };
                // SAFETY: as above, with `count` more within it; `left` holds as many.
                // Bytes need no alignment.
                unsafe { std::ptr::copy_nonoverlapping(left.as_ptr().cast::<u8>(), to, bytes) };
                written = written.saturating_add(count);
                next = next.saturating_add(count);
            }
            // SAFETY: as above.
            unsafe { self.render.ReleaseBuffer(room, 0) }?;
        }
        Ok((room, next))
    }

    /// Stops the stream, if it is started, and discards what it holds.
    fn stop(&mut self, recorder: &'static Recorder) {
        if let Playing::From(_) = self.playing {
            // One that fails this is broken, and fails when it is next filled.
            let _ = calls(recorder).noise(Asked(&self.client), false);
            self.playing = Playing::Stopped;
        }
    }
}
