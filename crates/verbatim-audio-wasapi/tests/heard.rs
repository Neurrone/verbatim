//! What Windows plays of what this process gives it, captured from Windows by
//! the process loopback of its audio engine, so that no other program's sound is
//! in it.
//!
//! It needs a sound device and is ignored for that (Claude, 2026-12-25); the
//! crate's unit tests cover the rule itself everywhere. Run it with
//! `cargo nextest run -p verbatim-audio-wasapi --run-ignored only`.

// It calls the interfaces the crate wraps, and a test may panic and compute
// freely.
#![allow(
    unsafe_code,
    clippy::arithmetic_side_effects,
    clippy::cast_ptr_alignment,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::multiple_unsafe_ops_per_block,
    clippy::panic,
    clippy::unwrap_used
)]

use std::mem::ManuallyDrop;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use verbatim_audio::{MIX, Sound};
use verbatim_model::UtteranceId;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
    AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
    ActivateAudioInterfaceAsync, IActivateAudioInterfaceCompletionHandler, IAudioCaptureClient,
    IAudioClient, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{BLOB, COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{HRESULT, Interface as _};

/// How many frames each sound lasts: 40 ms.
const SOUND: usize = 1_920;

/// How many frames Windows' fade lasts: 10 ms. Only these are judged, since a
/// busy machine may lose a packet of the capture later in the sound.
const FADE: usize = 480;

/// How many frames of silence stand between two sounds: 100 ms, by which the
/// mixer has stopped its stream.
const PAUSE: usize = 4_800;

/// Less than this is silence, and as good as no difference: a thirtieth of the
/// sound's level, which is far above what Windows' conversions add.
const SILENT: f32 = 800.0 / 32_768.0 / 30.0;

/// `WAVE_FORMAT_IEEE_FLOAT`: samples of 32-bit float.
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;

mod activated {
    #![allow(clippy::inline_always, clippy::ref_as_ptr)]

    use std::sync::mpsc::Sender;

    use windows::Win32::Media::Audio::{
        IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
        IActivateAudioInterfaceCompletionHandler_Impl,
    };
    use windows::Win32::System::Com::{IAgileObject, IAgileObject_Impl};
    use windows_core::{Ref, implement};

    /// Tells the test that Windows has activated the capture.
    #[implement(IActivateAudioInterfaceCompletionHandler, IAgileObject)]
    pub(super) struct Activated(pub(super) Sender<()>);

    impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
        fn ActivateCompleted(
            &self,
            _operation: Ref<IActivateAudioInterfaceAsyncOperation>,
        ) -> windows::core::Result<()> {
            let _ = self.0.send(());
            Ok(())
        }
    }

    impl IAgileObject_Impl for Activated_Impl {}
}

/// A running capture of this process's sound, in the mixer's
/// format, and the left samples not yet looked at.
struct Capture {
    _client: IAudioClient,
    packets: IAudioCaptureClient,
    /// Set by Windows as each packet arrives; the process's end closes it.
    arrived: HANDLE,
    left: Vec<f32>,
}

impl Capture {
    fn start() -> Self {
        // SAFETY: plain COM calls on this thread; the parameters and the format
        // outlive the calls that read them.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
            let mut parameters = AUDIOCLIENT_ACTIVATION_PARAMS {
                ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
                Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                    ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                        TargetProcessId: std::process::id(),
                        ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                    },
                },
            };
            // Never dropped, since that would free the blob, which is `parameters`.
            let mut wrapped = ManuallyDrop::new(PROPVARIANT::default());
            let inner = &mut *wrapped.Anonymous.Anonymous;
            inner.vt = VT_BLOB;
            inner.Anonymous.blob = BLOB {
                cbSize: u32::try_from(size_of_val(&parameters)).unwrap(),
                pBlobData: (&raw mut parameters).cast(),
            };
            let (done, activated) = mpsc::channel();
            let handler: IActivateAudioInterfaceCompletionHandler =
                activated::Activated(done).into();
            let operation = ActivateAudioInterfaceAsync(
                VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
                &IAudioClient::IID,
                Some(&raw const *wrapped),
                &handler,
            )
            .unwrap();
            activated.recv_timeout(Duration::from_secs(3)).unwrap();
            let (mut result, mut client) = (HRESULT(0), None);
            operation
                .GetActivateResult(&raw mut result, &raw mut client)
                .unwrap();
            result.unwrap();
            let client: IAudioClient = client.unwrap().cast().unwrap();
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
                    AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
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
            }
        }
    }

    /// Reads until `found` answers for what has been captured, at most three
    /// seconds.
    fn until<T>(&mut self, what: &str, found: impl Fn(&[f32]) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(answer) = found(&self.left) {
                return answer;
            }
            assert!(Instant::now() < end, "not captured in time: {what}");
            // SAFETY: a packet is read within the frames Windows says it holds,
            // of two float samples each, before it is released.
            unsafe {
                if self.packets.GetNextPacketSize().unwrap() == 0 {
                    WaitForSingleObject(self.arrived, 1_000);
                    continue;
                }
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.packets
                    .GetBuffer(&raw mut data, &raw mut frames, &raw mut flags, None, None)
                    .unwrap();
                let samples = data.cast::<[f32; 2]>();
                for index in 0..usize::try_from(frames).unwrap() {
                    self.left.push(samples.add(index).read_unaligned()[0]);
                }
                self.packets.ReleaseBuffer(frames).unwrap();
            }
        }
    }
}

/// A quiet sound that is as loud in its first frame as in its last, its sign
/// changing with no pattern.
fn sound(seed: u32) -> Vec<i16> {
    let mut bits = seed;
    (0..SOUND)
        .map(|_| {
            bits ^= bits << 13;
            bits ^= bits >> 17;
            bits ^= bits << 5;
            if bits & 0x1_0000 == 0 { 800 } else { -800 }
        })
        .collect()
}

/// What is played after a pause is heard from its first frame as it was given,
/// though Windows fades in a stream that starts on a frame that is not silent.
#[test]
#[ignore = "needs a sound device (Claude, 2026-12-25): cargo nextest run -p verbatim-audio-wasapi --run-ignored only"]
fn a_sound_after_a_pause_is_heard_from_its_first_frame() {
    let mut builder =
        verbatim_audio_wasapi::mixer(verbatim_recording::recorder::unrecorded()).unwrap();
    let source = builder.source(Box::new(|_ended| {}));
    let mut lane = builder.lane(source);
    let _mixer = builder.start().unwrap();
    let mut capture = Capture::start();
    for number in 0..=3 {
        // Nothing is captured before the first stream is open.
        if number > 0 {
            capture.left.clear();
            capture.until("a pause", |left| {
                let silent = left
                    .iter()
                    .rev()
                    .take_while(|sample| sample.abs() < SILENT)
                    .count();
                (silent >= PAUSE).then_some(())
            });
        }
        capture.left.clear();
        let given = sound(number + 1);
        let stereo = given.iter().flat_map(|sample| [*sample; 2]).collect();
        let stereo = Sound::from_pcm(MIX, stereo).unwrap();
        lane.play(UtteranceId(u64::from(number)), &stereo, 1.0)
            .unwrap();
        let heard = capture.until("a sound", |left| {
            let first = left.iter().position(|sample| sample.abs() >= SILENT)?;
            left.get(first..first + SOUND).map(<[f32]>::to_vec)
        });
        if number == 0 {
            // The capture joins a process's first stream as that opens, and may
            // miss how it begins.
            continue;
        }
        let wrong = heard
            .iter()
            .zip(&given)
            .take(FADE)
            .position(|(heard, given)| (heard - f32::from(*given) / 32_768.0).abs() >= SILENT);
        assert_eq!(
            wrong,
            None,
            "sound {number}: the first frame not heard as it was given, of the first 10 ms; it began {:?}",
            &heard[..8]
        );
    }
}
