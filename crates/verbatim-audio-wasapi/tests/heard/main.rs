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
//! `cargo nextest run -p verbatim-audio-wasapi --run-ignored only -j1`: two at once
//! would hear each other on the device.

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

use capture::Capture;
use evidence::{Calls, Logged, busy, difference, now};
use verbatim_audio::{
    AudioDevice, DeviceAnswer, DeviceOpened, MIX, MixerBuilder, OutputGeneration, Sound,
    SoundDevice, white_noise,
};
use verbatim_audio_wasapi::{WasapiDevice, WasapiEvents};
use verbatim_model::{OutputChoice, OutputDevice, UtteranceEnding, UtteranceId};
use verbatim_settings::{AwakeSeconds, PlayerConfig, WhiteNoiseVolume};
use windows::Win32::Media::Audio::{
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
    AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
    ActivateAudioInterfaceAsync, DEVICE_STATE_ACTIVE, IActivateAudioInterfaceCompletionHandler,
    IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
    eConsole, eRender,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::Threading::WaitForSingleObject;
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

mod capture;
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

/// A capture of what this process alone plays.
fn of_this_process() -> Capture {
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
        let handler: IActivateAudioInterfaceCompletionHandler = activated::Activated(done).into();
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
        Capture::of(client.unwrap().cast().unwrap(), 0)
    }
}

/// Reads until `found` answers for what has been captured, at most three
/// seconds.
fn until<T>(capture: &mut Capture, what: &str, found: impl Fn(&[f32]) -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(answer) = found(&capture.left) {
            return answer;
        }
        assert!(Instant::now() < end, "not captured in time: {what}");
        if !capture.read() {
            // SAFETY: an event that is never closed.
            unsafe { WaitForSingleObject(capture.arrived, 1_000) };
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
    until(capture, "a sound", |left| {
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
#[ignore = "needs a sound device (Claude, 2026-12-25): cargo nextest run -p verbatim-audio-wasapi --run-ignored only -j1"]
fn a_sound_after_a_pause_is_heard_from_its_first_frame() {
    sounds_after_pauses_are_heard_whole(0);
}

/// The same with the device kept awake through each pause, before which speech was
/// paused as it played: the stream, stopped for that and started again with nothing
/// to play, plays what comes next whole.
#[test]
#[ignore = "needs a sound device (Claude, 2026-12-27): cargo nextest run -p verbatim-audio-wasapi --run-ignored only -j1"]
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

/// The device of `player` whose wait `events` end, and what is called of it in `calls`.
fn device(events: &WasapiEvents, player: &PlayerConfig, calls: Calls) -> Box<dyn AudioDevice> {
    let recorder = verbatim_recording::recorder::unrecorded();
    Box::new(Logged::new(
        WasapiDevice::new(events, player, recorder),
        calls,
    ))
}

/// A mixer made from `player`, and what it calls in `calls`.
fn mixer(player: &PlayerConfig, calls: &Calls) -> MixerBuilder {
    let events = WasapiEvents::new().unwrap();
    let (made_with, calls) = (events.clone(), calls.clone());
    MixerBuilder::new(Box::new(events), MIX, player, move |player| {
        device(&made_with, player, calls)
    })
}

/// The device of the lane of sounds, made from `player`, and what it calls in `calls`.
fn beside(player: &PlayerConfig, calls: &Calls) -> SoundDevice {
    let events = WasapiEvents::new().unwrap();
    let (player, calls) = (player.clone(), calls.clone());
    SoundDevice::new(&events.clone(), move || device(&events, &player, calls))
}

/// `sound` as the mixer takes it, and as it is heard at `gain`.
fn at_gain(sound: &[i16], gain: f32) -> (Sound, Vec<f32>) {
    let stereo = sound.iter().flat_map(|sample| [*sample; 2]).collect();
    let heard = sound.iter().map(|s| f32::from(*s) / 32_768.0 * gain);
    (Sound::from_pcm(MIX, stereo).unwrap(), heard.collect())
}

/// Where `given` begins in `captured`.
fn begins(captured: &[f32], given: &[f32]) -> Option<usize> {
    let same = |(heard, given): (&f32, &f32)| (heard - given).abs() < SILENT;
    captured
        .windows(64)
        .position(|heard| heard.iter().zip(given).all(same))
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

/// The device of `id` chosen, with its effects.
fn chosen(id: &str) -> OutputChoice {
    OutputChoice {
        device: OutputDevice::Chosen(id.to_owned()),
        ..OutputChoice::default()
    }
}

/// One quiet sound is played with `output` chosen, and is captured whole from `on`.
/// `not_on`, when given, plays none of it.
fn a_sound_is_heard_on(output: &str, on: &IMMDevice, not_on: Option<&IMMDevice>) {
    let calls = Calls::default();
    let player = PlayerConfig {
        output: chosen(output),
        ..kept_awake(0)
    };
    let builder = mixer(&player, &calls);
    let started = builder.start_with_sounds(beside(&player, &calls), Box::new(|_ended| {}));
    let (_mixer, mut lane) = started.unwrap();
    let mut other = not_on.map(Capture::of_all_on);
    let mut capture = Capture::of_all_on(on);
    let start = now();
    let (sound, given) = at_gain(&sound(1), QUIET);
    lane.play(UtteranceId(1), &sound, QUIET).unwrap();
    let heard = heard(&mut capture);
    assert_eq!(
        difference(&heard, &given, SILENT),
        None,
        "{}",
        calls.told(start)
    );
    if let Some(other) = &mut other {
        other.drain();
        let there = begins(&other.left, &given);
        assert_eq!(there, None, "the other device played it too");
    }
}

/// With a device other than the default one chosen, sound is played on it and not on
/// the default one.
#[test]
#[ignore = "needs two sound devices (Claude, 2026-12-27): cargo nextest run -p verbatim-audio-wasapi --run-ignored only -j1"]
fn a_chosen_device_is_the_one_played_on() {
    let (outputs, default) = outputs();
    let chosen = outputs.iter().find(|device| id(device) != id(&default));
    let chosen = chosen.expect("a second sound device");
    a_sound_is_heard_on(&id(chosen), chosen, Some(&default));
}

/// An ID that no device has: the default device is played on in its place.
#[test]
#[ignore = "needs a sound device (Claude, 2026-12-27): cargo nextest run -p verbatim-audio-wasapi --run-ignored only -j1"]
fn with_the_chosen_device_not_there_the_default_one_is_played_on() {
    let (_, default) = outputs();
    a_sound_is_heard_on(NO_DEVICE, &default, None);
}

/// Another device chosen as a sound plays, the default one by its ID, has it go on
/// there until the next cuts it, which is heard whole.
#[test]
#[ignore = "needs a sound device (Claude, 2026-12-28): cargo nextest run -p verbatim-audio-wasapi --run-ignored only -j1"]
fn a_sound_goes_on_on_a_device_chosen_as_it_plays() {
    // The product's own, whose two devices follow one choice.
    let recorder = verbatim_recording::recorder::unrecorded();
    let (builder, device) = verbatim_audio_wasapi::mixer(recorder, &kept_awake(0)).unwrap();
    let (ended, told_ended) = mpsc::channel();
    let ended = Box::new(move |end| ended.send(end).unwrap());
    let (_mixer, mut lane) = builder.start_with_sounds(device, ended).unwrap();
    // A capture of this process alone misses the start of a stream opened after another
    // has gone.
    let (_, default) = outputs();
    let mut capture = Capture::of_all_on(&default);
    let long = Sound::from_pcm(MIX, vec![800; 48_000 * 2 * 2]).unwrap();
    let sounding = |left: &[f32]| left.iter().filter(|sample| sample.abs() >= SILENT).count();
    lane.play(UtteranceId(1), &long, QUIET).unwrap();
    until(&mut capture, "some of the sound", |left| {
        (sounding(left) > 0).then_some(())
    });
    let (tell, told) = mpsc::channel();
    let answer = DeviceAnswer::new(move |opened| tell.send(opened).unwrap());
    let same = chosen(&id(&default));
    lane.change_device(same, answer).unwrap();
    let limit = Duration::from_secs(3);
    assert_eq!(told.recv_timeout(limit), Ok(DeviceOpened::Opened));
    capture.drain();
    capture.clear();
    // Longer than the stream before had queued.
    until(&mut capture, "the rest of the sound", |left| {
        (sounding(left) >= 3 * PAUSE).then_some(())
    });
    assert!(told_ended.try_recv().is_err(), "it goes on");
    let (sound, given) = at_gain(&sound(100), QUIET);
    lane.play(UtteranceId(2), &sound, QUIET).unwrap();
    let cut = told_ended.recv_timeout(limit).unwrap();
    assert_eq!(cut.ending, UtteranceEnding::Cancelled);
    // The end of the first may be captured before it.
    let heard = until(&mut capture, "the next sound", |left| {
        let begins = begins(left, &given)?;
        left.get(begins..begins + SOUND).map(<[f32]>::to_vec)
    });
    assert_eq!(difference(&heard, &given, SILENT), None);
}

/// A sound started as speech plays is heard whole over it, and speech goes on.
#[test]
#[ignore = "needs a sound device (Claude, 2026-12-28): cargo nextest run -p verbatim-audio-wasapi --run-ignored only -j1"]
fn a_sound_started_over_speech_is_heard_whole() {
    let calls = Calls::default();
    let player = kept_awake(0);
    let mut builder = mixer(&player, &calls);
    let (mut speech, _control) = builder.parts(Box::new(|_played| {}));
    let started = builder.start_with_sounds(beside(&player, &calls), Box::new(|_ended| {}));
    let (_mixer, mut lane) = started.unwrap();
    let (_, default) = outputs();
    let mut capture = Capture::of_all_on(&default);
    let part = OutputGeneration(1);
    speech.register(part).unwrap();
    // A second of one level.
    speech.frames(part, MIX, &vec![800; 48_000 * 2]).unwrap();
    speech.finish(part).unwrap();
    let level = 800.0 / 32_768.0;
    let speaks = |sample: &&f32| (**sample - level).abs() < SILENT;
    until(&mut capture, "speech", |left| {
        (left.iter().filter(speaks).count() >= PAUSE).then_some(())
    });
    let (sound, mut given) = at_gain(&sound(50), QUIET);
    for sample in &mut given {
        *sample += level;
    }
    let start = now();
    lane.play(UtteranceId(1), &sound, QUIET).unwrap();
    let heard = until(
        &mut capture,
        "the sound over speech, and speech after it",
        |left| {
            let begins = begins(left, &given)?;
            let after = left.get(begins + SOUND..begins + SOUND + PAUSE)?;
            let goes_on = after.iter().filter(speaks).count() == PAUSE;
            goes_on.then(|| left[begins..begins + SOUND].to_vec())
        },
    );
    let differs = difference(&heard, &given, SILENT);
    assert_eq!(differs, None, "{}", calls.told(start));
}

/// Four sounds with a pause before each: on a device kept awake for `awake` seconds each
/// is of a part, on speech's stream, and with none each is on the sounds' own.
fn sounds_after_pauses_are_heard_whole(awake: i64) {
    let calls = Calls::default();
    let player = kept_awake(awake);
    let mut builder = mixer(&player, &calls);
    let (mut speech, control) = builder.parts(Box::new(|_played| {}));
    let started = builder.start_with_sounds(beside(&player, &calls), Box::new(|_ended| {}));
    let (_mixer, mut lane) = started.unwrap();
    let mut capture = of_this_process();
    let mut whole = Capture::of_all_on(&outputs().1);
    for number in 0..=3 {
        // Nothing is captured before the first stream is open.
        if number > 0 {
            capture.clear();
            if awake > 0 {
                let part = OutputGeneration(2 * number);
                control.lowest(part);
                control.pause(false);
                speech.register(part).unwrap();
                speech.frames(part, MIX, &vec![800; PAUSE * 2]).unwrap();
                heard(&mut capture);
                control.pause(true);
            }
            until(&mut capture, "a pause", |left| {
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
        let (sound, given) = at_gain(&sound(number + 1), 1.0);
        if awake > 0 {
            let part = OutputGeneration(2 * number + 1);
            control.lowest(part);
            control.pause(false);
            speech.register(part).unwrap();
            speech.sound(part, &sound, 1.0).unwrap();
            speech.finish(part).unwrap();
        } else {
            lane.play(UtteranceId(u64::from(number)), &sound, 1.0)
                .unwrap();
        }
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
#[ignore = "needs a sound device (Claude, 2026-12-27): cargo nextest run -p verbatim-audio-wasapi --run-ignored only -j1"]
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
        let mut capture = of_this_process();
        // Longer than is looked at: the cut takes back the most of it.
        speech.register(OutputGeneration(1)).unwrap();
        speech
            .frames(OutputGeneration(1), MIX, &vec![800; PAUSE * 2])
            .unwrap();
        heard(&mut capture);
        control.lowest(OutputGeneration(2));
        // The cut and what was captured before it are over.
        let after = capture.left.len() + PAUSE * 2;
        let stretch = until(&mut capture, "the time awake", |left| {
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
        until(&mut capture, "silence once the time is over", |left| {
            let end = left.len().checked_sub(PAUSE)?;
            left[end..]
                .iter()
                .all(|sample| *sample == 0.0)
                .then_some(())
        });
    }
}
