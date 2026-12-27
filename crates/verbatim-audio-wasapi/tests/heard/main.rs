//! What Windows plays of what this process gives it, captured from Windows
//! twice at once: from this process alone, so that no other program's sound is in
//! it, and from the device, with every program's.
//!
//! The capture of one process at times loses a packet of 10 ms and does not say
//! so: Windows gives no flag or position with its packets. Seen on 2026-12-25 in
//! one of about 1,000 sounds, which the device's capture held whole, and whose
//! frames had all been given to the device in one write. So a sound is heard wrongly
//! when neither capture holds it whole; a fault of Verbatim's stream is in both.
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
    clippy::unwrap_used,
    clippy::wildcard_enum_match_arm
)]

use std::fmt::Write as _;
use std::mem::ManuallyDrop;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use evidence::{Calls, Logged, busy, difference, now};
use verbatim_audio::{
    DeviceAnswer, DeviceOpened, MIX, MixerBuilder, OutputGeneration, Sound, white_noise,
};
use verbatim_audio_wasapi::{WasapiDevice, WasapiEvents};
use verbatim_model::{OutputDevice, UtteranceId};
use verbatim_settings::{AwakeSeconds, PlayerConfig, WhiteNoiseVolume};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync, DEVICE_STATE_ACTIVE,
    IActivateAudioInterfaceCompletionHandler, IAudioCaptureClient, IAudioClient, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{HRESULT, Interface as _};

/// How many frames each sound lasts: 40 ms.
const SOUND: usize = 1_920;

/// How many frames of silence stand between two sounds: 100 ms, by which the
/// mixer has stopped its stream.
const PAUSE: usize = 4_800;

/// The volume of a sound that only tells which device plays, about 52 dB below the
/// loudest there is.
const QUIET: f32 = 0.1;

/// An ID of the form Windows gives an output device, which none has.
const NO_DEVICE: &str = "{0.0.0.00000000}.{00000000-0000-0000-0000-000000000000}";

/// Less than this is silence, and as good as no difference: a thirtieth of the
/// sound's level, which is far above what Windows' conversions add.
const SILENT: f32 = 800.0 / 32_768.0 / 30.0;

/// `WAVE_FORMAT_IEEE_FLOAT`: samples of 32-bit float.
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;

mod evidence;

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
    /// Each packet of `left`: where it begins there, and what Windows says of it.
    told: Vec<Packet>,
}

/// What Windows says of a packet of a capture.
struct Packet {
    begins: usize,
    frames: u32,
    flags: u32,
    /// The stream's position of its first frame, and when that was captured.
    position: u64,
    at: u64,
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
            Self::of(client.unwrap().cast().unwrap(), 0)
        }
    }

    /// A capture of all that `device` plays, every program's sound.
    fn of_all_on(device: &IMMDevice) -> Self {
        // SAFETY: a plain COM call on this thread, which has joined COM.
        let client = unsafe { device.Activate(CLSCTX_ALL, None) }.unwrap();
        let convert = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        Self::of(client, convert)
    }

    /// The capture that `client` makes, begun with `flags` too.
    fn of(client: IAudioClient, flags: u32) -> Self {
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
    fn clear(&mut self) {
        self.left.clear();
        self.told.clear();
    }

    /// Reads what Windows has captured by now.
    fn drain(&mut self) {
        while self.read() {}
    }

    /// Reads one packet, if there is one.
    fn read(&mut self) -> bool {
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
            let samples = data.cast::<[f32; 2]>();
            for index in 0..usize::try_from(frames).unwrap() {
                self.left.push(samples.add(index).read_unaligned()[0]);
            }
            self.packets.ReleaseBuffer(frames).unwrap();
        }
        true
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
            if !self.read() {
                // SAFETY: an event that is never closed.
                unsafe { WaitForSingleObject(self.arrived, 1_000) };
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

/// The frames of `capture` from the first that sounds, as many as a sound has.
fn heard(capture: &mut Capture) -> Vec<f32> {
    capture.until("a sound", |left| {
        let first = left.iter().position(|sample| sample.abs() >= SILENT)?;
        left.get(first..first + SOUND).map(<[f32]>::to_vec)
    })
}

/// How `capture` differs from what was given, and each of its packets that holds
/// sound or that Windows marks.
fn told(name: &str, capture: &mut Capture, given: &[f32], start: u64) -> String {
    let differs = difference(&heard(capture), given, SILENT);
    let mut told = format!("\n{name}: {differs:?}");
    for packet in &capture.told {
        let end = packet.begins + usize::try_from(packet.frames).unwrap();
        let sounds = capture.left[packet.begins..end]
            .iter()
            .filter(|sample| sample.abs() >= SILENT)
            .count();
        if sounds > 0 || packet.flags != 0 {
            let _ = write!(
                told,
                "\n  {} us: packet at {}, {} frames, {sounds} sounding, position {}, flags {:#x}",
                (i128::from(packet.at) - i128::from(start)) / 10,
                packet.begins,
                packet.frames,
                packet.position,
                packet.flags,
            );
        }
    }
    told
}

/// What is played after a pause is heard whole, as it was given from its first
/// frame, though Windows fades in a stream that starts on a frame that is not
/// silent.
#[test]
#[ignore = "needs a sound device (Claude, 2026-12-25): cargo nextest run -p verbatim-audio-wasapi --run-ignored only"]
fn a_sound_after_a_pause_is_heard_from_its_first_frame() {
    sounds_after_pauses_are_heard_whole(0);
}

/// The same with the device kept awake through each pause, before which speech was
/// paused as it played: the stream, stopped for that and started again with nothing
/// to play, plays what comes next whole.
#[test]
#[ignore = "needs a sound device (Claude, 2026-12-27): cargo nextest run -p verbatim-audio-wasapi --run-ignored only"]
fn a_sound_on_a_device_kept_awake_is_heard_from_its_first_frame() {
    sounds_after_pauses_are_heard_whole(30);
}

/// The default device, kept awake for `awake` seconds.
fn kept_awake(awake: i64) -> PlayerConfig {
    PlayerConfig {
        awake_seconds: AwakeSeconds::new(awake),
        ..PlayerConfig::default()
    }
}

/// A mixer made from `player`, and what it calls in `calls`.
fn mixer(player: &PlayerConfig, calls: &Calls) -> MixerBuilder {
    let events = WasapiEvents::new().unwrap();
    let (made_with, log) = (events.clone(), calls.clone());
    MixerBuilder::new(Box::new(events), MIX, player, move |player| {
        let recorder = verbatim_recording::recorder::unrecorded();
        let device = WasapiDevice::new(&made_with, player, recorder);
        Box::new(Logged::new(device, log))
    })
}

/// The devices sound can be played on now, and the default one of them.
fn outputs() -> (Vec<IMMDevice>, IMMDevice) {
    // SAFETY: plain COM calls on this thread, which joins COM.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
        let active = devices
            .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            .unwrap();
        let active = (0..active.GetCount().unwrap())
            .map(|index| active.Item(index).unwrap())
            .collect();
        (
            active,
            devices.GetDefaultAudioEndpoint(eRender, eConsole).unwrap(),
        )
    }
}

/// The ID Windows gives `device`.
fn id(device: &IMMDevice) -> String {
    // SAFETY: Windows allocates the text, which is freed once it is copied.
    unsafe {
        let text = device.GetId().unwrap();
        let id = text.to_string().unwrap();
        CoTaskMemFree(Some(text.as_ptr().cast()));
        id
    }
}

/// One quiet sound is played with `output` chosen, and is captured whole from `on`.
/// `not_on`, when given, plays none of it.
fn a_sound_is_heard_on(output: &str, on: &IMMDevice, not_on: Option<&IMMDevice>) {
    let calls = Calls::default();
    let player = PlayerConfig {
        output_device: OutputDevice::Chosen(output.to_owned()),
        ..kept_awake(0)
    };
    let mut builder = mixer(&player, &calls);
    let source = builder.source(Box::new(|_ended| {}));
    let mut lane = builder.lane(source);
    let _mixer = builder.start().unwrap();
    let mut other = not_on.map(Capture::of_all_on);
    let mut capture = Capture::of_all_on(on);
    let start = now();
    let sound = sound(1);
    let stereo = sound.iter().flat_map(|sample| [*sample; 2]).collect();
    let stereo = Sound::from_pcm(MIX, stereo).unwrap();
    lane.play(UtteranceId(1), &stereo, QUIET).unwrap();
    let given: Vec<f32> = sound
        .iter()
        .map(|sample| f32::from(*sample) / 32_768.0 * QUIET)
        .collect();
    let heard = heard(&mut capture);
    assert_eq!(
        difference(&heard, &given, SILENT),
        None,
        "{}",
        calls.told(start)
    );
    if let Some(other) = &mut other {
        other.drain();
        let some = &given[..64];
        let there = other.left.windows(some.len()).any(|heard| {
            let same = |(heard, given): (&f32, &f32)| (heard - given).abs() < SILENT;
            heard.iter().zip(some).all(same)
        });
        assert!(!there, "the other device played it too");
    }
}

/// With a device other than the default one chosen, sound is played on it and not on
/// the default one.
#[test]
#[ignore = "needs two sound devices (Claude, 2026-12-27): cargo nextest run -p verbatim-audio-wasapi --run-ignored only"]
fn a_chosen_device_is_the_one_played_on() {
    let (outputs, default) = outputs();
    let chosen = outputs.iter().find(|device| id(device) != id(&default));
    let chosen = chosen.expect("a second sound device");
    a_sound_is_heard_on(&id(chosen), chosen, Some(&default));
}

/// An ID that no device has: the default device is played on in its place.
#[test]
#[ignore = "needs a sound device (Claude, 2026-12-27): cargo nextest run -p verbatim-audio-wasapi --run-ignored only"]
fn with_the_chosen_device_not_there_the_default_one_is_played_on() {
    let (_, default) = outputs();
    a_sound_is_heard_on(NO_DEVICE, &default, None);
}

/// A sound goes on, as it plays, from the default device to the same one chosen by its
/// ID and back: each of its frames is heard once and in order, with silence only where
/// it changes over. How long that is, and how long each change took, it prints.
#[test]
#[ignore = "needs a sound device (Claude, 2026-12-28): cargo nextest run -p verbatim-audio-wasapi --run-ignored only"]
fn a_sound_goes_on_in_a_device_chosen_as_it_plays() {
    let calls = Calls::default();
    let mut builder = mixer(&kept_awake(0), &calls);
    let source = builder.source(Box::new(|_ended| {}));
    let mut lane = builder.lane(source);
    let _mixer = builder.start().unwrap();
    let mut capture = Capture::start();
    // The capture joins a process's first stream as that opens, so one is open first.
    let opened = sound(100).iter().flat_map(|sample| [*sample; 2]).collect();
    let opened = Sound::from_pcm(MIX, opened).unwrap();
    lane.play(UtteranceId(1), &opened, 1.0).unwrap();
    heard(&mut capture);
    capture.until("a pause", |left| {
        let end = left.len().checked_sub(PAUSE)?;
        let silent = left[end..].iter().all(|sample| sample.abs() < SILENT);
        silent.then_some(())
    });
    capture.clear();

    let start = now();
    let given: Vec<i16> = (1..=25).flat_map(sound).collect();
    let stereo = given.iter().flat_map(|sample| [*sample; 2]).collect();
    let stereo = Sound::from_pcm(MIX, stereo).unwrap();
    lane.play(UtteranceId(2), &stereo, QUIET).unwrap();
    let same = OutputDevice::Chosen(id(&outputs().1));
    for (output, once_heard) in [(same, 12_000), (OutputDevice::Default, 28_000)] {
        capture.until("some of the sound", |left| {
            let heard = left.iter().filter(|sample| sample.abs() >= SILENT);
            (heard.count() >= once_heard).then_some(())
        });
        let (tell, told) = mpsc::channel();
        let answer = DeviceAnswer::new(move |opened| tell.send(opened).unwrap());
        lane.change_device(output, answer).unwrap();
        let opened = told.recv_timeout(Duration::from_secs(3));
        assert_eq!(opened, Ok(DeviceOpened::Opened));
    }
    let heard = capture.until("all of the sound", |left| {
        let heard = left.iter().filter(|sample| sample.abs() >= SILENT);
        (heard.count() >= given.len()).then(|| left.to_vec())
    });
    let first = heard.iter().position(|sample| sample.abs() >= SILENT);
    let mut given = given
        .iter()
        .map(|sample| f32::from(*sample) / 32_768.0 * QUIET);
    let mut silences = Vec::new();
    let mut silent = 0;
    let quiet = 400.0 / 32_768.0 * QUIET;
    for (frame, sample) in heard.iter().enumerate().skip(first.unwrap()) {
        if sample.abs() < quiet {
            silent += 1;
            continue;
        }
        if silent > 0 {
            silences.push(silent);
            silent = 0;
        }
        let Some(expected) = given.next() else {
            panic!("more was heard than given: {}", calls.told(start));
        };
        assert!(
            (sample - expected).abs() < quiet,
            "frame {frame} is {sample}, not {expected}: {}",
            calls.told(start)
        );
    }
    let ms = |frames: &u32| f64::from(*frames) / 48.0;
    let silent: Vec<f64> = silences.iter().map(ms).collect();
    // Windows may capture nothing while no stream plays: then a packet comes later
    // than the frames of the one before it last.
    let late: Vec<f64> = capture
        .told
        .windows(2)
        .map(|two| {
            let units = i32::try_from(two[1].at - two[0].at).unwrap();
            f64::from(units) / 10_000.0 - ms(&two[0].frames)
        })
        .filter(|late| *late >= 1.0)
        .collect();
    let calls_told = calls.told(start);
    let changes: Vec<_> = calls_told
        .lines()
        .filter(|line| line.contains("change over"))
        .collect();
    println!("silent for {silent:.2?} ms, packets late by {late:.2?} ms, the calls: {changes:?}");
    assert!(silences.len() <= 2, "{silences:?}: {}", calls.told(start));
}

/// Four sounds with a pause before each, on a device kept awake for `awake` seconds.
fn sounds_after_pauses_are_heard_whole(awake: i64) {
    let calls = Calls::default();
    let mut builder = mixer(&kept_awake(awake), &calls);
    let (mut speech, control) = builder.parts(Box::new(|_played| {}));
    let source = builder.source(Box::new(|_ended| {}));
    let mut lane = builder.lane(source);
    let _mixer = builder.start().unwrap();
    let mut capture = Capture::start();
    let mut whole = Capture::of_all_on(&outputs().1);
    for number in 0..=3 {
        // Nothing is captured before the first stream is open.
        if number > 0 {
            capture.clear();
            if awake > 0 {
                let part = OutputGeneration(number);
                control.lowest(part);
                control.pause(false);
                speech.register(part).unwrap();
                speech.frames(part, MIX, &vec![800; PAUSE * 2]).unwrap();
                heard(&mut capture);
                control.pause(true);
            }
            capture.until("a pause", |left| {
                let silent = left
                    .iter()
                    .rev()
                    .take_while(|sample| sample.abs() < SILENT)
                    .count();
                (silent >= PAUSE).then_some(())
            });
        }
        whole.drain();
        whole.clear();
        capture.clear();
        calls.clear();
        let load = busy();
        let start = now();
        let given = sound(number + 1);
        let stereo = given.iter().flat_map(|sample| [*sample; 2]).collect();
        let stereo = Sound::from_pcm(MIX, stereo).unwrap();
        lane.play(UtteranceId(u64::from(number)), &stereo, 1.0)
            .unwrap();
        let given: Vec<f32> = given.iter().map(|s| f32::from(*s) / 32_768.0).collect();
        let heard = heard(&mut capture);
        if number == 0 {
            // The capture joins a process's first stream as that opens, and may
            // miss how it begins.
            continue;
        }
        if let Some(differs) = difference(&heard, &given, SILENT)
            && difference(&crate::heard(&mut whole), &given, SILENT).is_some()
        {
            panic!(
                "sound {number} was not heard as it was given: {differs:?}\nprocessors {}\ncalls into the device:{}{}{}",
                load.since(),
                calls.told(start),
                told("captured from this process", &mut capture, &given, start),
                told(
                    "captured from the device, with every program",
                    &mut whole,
                    &given,
                    start
                ),
            );
        }
    }
}

/// What this process plays while the device is kept awake after a quiet sound: white
/// noise at a tenth of the loudest, at the level the samples have, which are NVDA's
/// format and level, through a cut too, and silence once the awake time is over; and
/// silence all along with none set.
#[test]
#[ignore = "needs a sound device (Claude, 2026-12-27): cargo nextest run -p verbatim-audio-wasapi --run-ignored only"]
fn white_noise_is_heard_while_the_device_is_kept_awake() {
    /// Half a second.
    const LOOKED_AT: usize = 24_000;
    let level = |samples: &[f32]| {
        let square: f32 = samples.iter().map(|sample| sample * sample).sum();
        (square / f32::from(u16::try_from(samples.len()).unwrap())).sqrt()
    };
    for volume in [0, 10] {
        let calls = Calls::default();
        let player = PlayerConfig {
            white_noise_volume: WhiteNoiseVolume::new(volume),
            ..kept_awake(2)
        };
        let mut builder = mixer(&player, &calls);
        let (mut speech, control) = builder.parts(Box::new(|_played| {}));
        let _mixer = builder.start().unwrap();
        let mut capture = Capture::start();
        // Longer than is looked at: the cut takes back the most of it.
        speech.register(OutputGeneration(1)).unwrap();
        speech
            .frames(OutputGeneration(1), MIX, &vec![800; PAUSE * 2])
            .unwrap();
        heard(&mut capture);
        control.lowest(OutputGeneration(2));
        // The cut and what was captured before it are over.
        let after = capture.left.len() + PAUSE * 2;
        let stretch = capture.until("the time awake", |left| {
            left.get(after..after + LOOKED_AT).map(<[f32]>::to_vec)
        });
        let heard = level(&stretch);
        if volume > 0 {
            let given = white_noise(player.white_noise_volume).unwrap();
            let given: Vec<f32> = given.iter().map(|s| f32::from(*s) / 32_768.0).collect();
            let off = heard / level(&given);
            assert!((0.95..1.05).contains(&off), "{off} of what was given");
        } else {
            assert!(heard < 1.0 / 32_768.0, "{heard}");
        }
        capture.clear();
        capture.until("silence once the time is over", |left| {
            let end = left.len().checked_sub(PAUSE)?;
            left[end..]
                .iter()
                .all(|sample| *sample == 0.0)
                .then_some(())
        });
    }
}
