//! A capture of what Windows plays (loopback), whose packets carry the time the
//! performance counter had at their first frame. The tests here use it, and the
//! example `key_to_sound`.

use verbatim_audio::MIX;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient, IAudioClient, IMMDevice,
    WAVEFORMATEX,
};
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Threading::CreateEventW;

/// `WAVE_FORMAT_IEEE_FLOAT`: samples of 32-bit float.
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;

/// A running capture, in the mixer's format, and the left samples not yet looked
/// at.
pub(crate) struct Capture {
    _client: IAudioClient,
    packets: IAudioCaptureClient,
    /// Set by Windows as each packet arrives; the process's end closes it.
    pub(crate) arrived: HANDLE,
    pub(crate) left: Vec<f32>,
    /// Each packet of `left`: where it begins there, and what Windows says of it.
    pub(crate) told: Vec<Packet>,
}

/// What Windows says of a packet of a capture.
pub(crate) struct Packet {
    pub(crate) begins: usize,
    pub(crate) frames: u32,
    pub(crate) flags: u32,
    /// The stream's position of its first frame, and the performance counter then, in
    /// 100 ns.
    pub(crate) position: u64,
    pub(crate) at: u64,
}

impl Capture {
    /// A capture of all that `device` plays, every program's sound.
    pub(crate) fn of_all_on(device: &IMMDevice) -> Self {
        // SAFETY: a plain COM call on this thread, which has joined COM.
        let client = unsafe { device.Activate(CLSCTX_ALL, None) }.unwrap();
        let convert = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        Self::of(client, convert)
    }

    /// The capture that `client` makes, begun with `flags` too.
    pub(crate) fn of(client: IAudioClient, flags: u32) -> Self {
        // SAFETY: plain COM calls on this thread; the format outlives the call
        // that reads it.
        unsafe {
            let format = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
                nChannels: 2,
                nSamplesPerSec: MIX.sample_rate.get(),
                nAvgBytesPerSec: MIX.sample_rate.get() * 8,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | flags,
                    10_000_000,
                    0,
                    &raw const format,
                    None,
                )
                .unwrap();
            let arrived = CreateEventW(None, false, false, None).unwrap();
            client.SetEventHandle(arrived).unwrap();
            let packets = client.GetService().unwrap();
            client.Start().unwrap();
            Self {
                _client: client,
                packets,
                arrived,
                left: Vec::new(),
                told: Vec::new(),
            }
        }
    }

    /// Forgets what has been captured.
    pub(crate) fn clear(&mut self) {
        self.left.clear();
        self.told.clear();
    }

    /// Reads what Windows has captured by now.
    pub(crate) fn drain(&mut self) {
        while self.read() {}
    }

    /// Reads one packet, if there is one.
    pub(crate) fn read(&mut self) -> bool {
        // SAFETY: a packet is read within the frames Windows says it holds,
        // of two float samples each, before it is released.
        unsafe {
            if self.packets.GetNextPacketSize().unwrap() == 0 {
                return false;
            }
            let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
            let (mut position, mut at) = (0, 0);
            self.packets
                .GetBuffer(
                    &raw mut data,
                    &raw mut frames,
                    &raw mut flags,
                    Some(&raw mut position),
                    Some(&raw mut at),
                )
                .unwrap();
            self.told.push(Packet {
                begins: self.left.len(),
                frames,
                flags,
                position,
                at,
            });
            #[expect(clippy::cast_ptr_alignment, reason = "it is read unaligned")]
            let samples = data.cast::<[f32; 2]>();
            for index in 0..usize::try_from(frames).unwrap() {
                self.left.push(samples.add(index).read_unaligned()[0]);
            }
            self.packets.ReleaseBuffer(frames).unwrap();
        }
        true
    }
}
