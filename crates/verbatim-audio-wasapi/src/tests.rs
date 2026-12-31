//! The device's own tests, which need no sound to be heard.

use windows::Win32::Media::Audio::{
    DEVICE_STATE_DISABLED, DEVICE_STATE_NOTPRESENT, DEVICE_STATE_UNPLUGGED, eCapture,
    eCommunications, eMultimedia,
};

use super::*;
use verbatim_recording::ids::LogId;
use verbatim_settings::WhiteNoiseVolume;

/// Whether this machine has an output device; a test that needs one says that it did not
/// run where there is none, as on GitHub.
fn has_an_output() -> bool {
    let recorder = verbatim_recording::recorder::unrecorded();
    let has = !list_outputs(recorder).expect("a list").is_empty();
    if !has {
        verbatim_test_temp::not_run::not_run("it needs a sound device");
    }
    has
}

/// What Windows tells of its devices, for `device`.
fn watcher(device: &WasapiDevice) -> IMMNotificationClient {
    let notices = Arc::clone(&device.notices);
    DeviceWatcher { notices }.into()
}

/// Whether the audio thread was woken since it was last asked.
fn woken(events: &WasapiEvents) -> bool {
    // SAFETY: waiting on an event this test owns.
    let result = unsafe { WaitForSingleObject(events.wake.raw(), 0) };
    result == windows::Win32::Foundation::WAIT_OBJECT_0
}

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

/// Each thing a device let go of was closed by a call that has its line, and the line of
/// the open names the output device chosen. This machine may have no device to open.
#[test]
fn what_a_device_opens_it_closes_by_a_recorded_call() {
    let memory = verbatim_recording::memory::Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .expect("a recorder");
    let events = WasapiEvents::new().expect("an event");
    let player = PlayerConfig {
        white_noise_volume: WhiteNoiseVolume::new(10),
        ..PlayerConfig::default()
    };
    let mut device = WasapiDevice::new(&events, &player, memory.recorder);
    let opened = device.open().is_ok();
    drop(device);
    let written = memory.written().expect("the lines");
    let calls: Vec<&str> = (written.iter())
        .filter(|(kind, _)| *kind == "typed")
        .map(|(_, text)| text.as_str())
        .collect();
    let mut expected = vec![
        r#"["outside device open","Default"]"#,
        r#"["outside device close","notices"]"#,
    ];
    if opened {
        expected.push(r#"["outside device close","stream"]"#);
        expected.push(r#"["outside device close","noise"]"#);
    }
    assert_eq!(calls, expected);
}

/// Noise written to a stream that then does not start was given to the device, and is
/// told as such. The noise here is silence, which nobody hears.
#[test]
fn noise_whose_start_fails_is_told_as_written() {
    if !has_an_output() {
        return;
    }
    let events = WasapiEvents::new().expect("an event");
    let recorder = verbatim_recording::recorder::unrecorded();
    let mut device = WasapiDevice::new(&events, &PlayerConfig::default(), recorder);
    device.noise = Some(Noise::new(vec![0; 480]));
    device.open().expect("the output device");
    let noise = device.noise.as_mut().expect("the one given");
    // Windows refuses to start a stream that is started.
    noise.start_unseen();
    let told = noise.play(true, recorder).expect("a stream");
    assert!(told.written > 0, "{told:?}");
    assert_eq!(told.again, Duration::ZERO, "it failed: {told:?}");
}

/// The default output device's change asks for one more open, until that begins, and
/// ends the audio thread's wait. That of the microphone, and of the device for calls or
/// for media, which nothing here plays on, does neither. The open here is only counted, as `open`
/// counts it: whether this machine has a device does not matter.
#[test]
fn a_change_of_the_default_device_asks_for_one_open_and_wakes() {
    let events = WasapiEvents::new().expect("an event");
    let recorder = verbatim_recording::recorder::unrecorded();
    let mut device = WasapiDevice::new(&events, &PlayerConfig::default(), recorder);
    let watcher = watcher(&device);
    let changed = |flow, role| {
        // SAFETY: a call on the test's own object, which reads no device.
        unsafe { watcher.OnDefaultDeviceChanged(flow, role, PCWSTR::null()) }.expect("told");
    };
    for (flow, role) in [
        (eCapture, eConsole),
        (eRender, eCommunications),
        (eRender, eMultimedia),
    ] {
        changed(flow, role);
        assert!(!device.needs_reopen(LastTry::Opened), "{flow:?} {role:?}");
        assert!(!woken(&events), "{flow:?} {role:?}");
    }
    changed(eRender, eConsole);
    changed(eRender, eConsole);
    assert!(device.needs_reopen(LastTry::Opened));
    assert!(woken(&events));
    let _ = device.open();
    assert!(
        !device.needs_reopen(LastTry::Opened),
        "answered, whether or not it opened"
    );
    changed(eRender, eConsole);
    assert!(device.needs_reopen(LastTry::Opened));
}

/// Windows' notice that a device can be played on asks for another stream, and
/// ends the audio thread's wait, only if it is the one chosen last, in whose place the
/// default one was opened. A notice that it is gone wakes the thread alone, which
/// may have a stream on it to find failed.
#[test]
fn only_the_chosen_devices_return_asks_for_one_open_and_wakes() {
    const CHOSEN: &str = "{0.0.0.00000000}.{00000000-0000-0000-0000-000000000000}";
    const OTHER: &str = "{0.0.0.00000000}.{11111111-1111-1111-1111-111111111111}";
    let events = WasapiEvents::new().expect("an event");
    let recorder = verbatim_recording::recorder::unrecorded();
    let chosen = OutputDevice::Chosen(CHOSEN.to_owned());
    let mut device = WasapiDevice::new(&events, &PlayerConfig::default(), recorder);
    // Whether it opened does not matter.
    let _ = device.open();
    assert_eq!(device.choose(chosen), OutputDevice::Default);
    let _ = device.open();
    assert_eq!(device.opened_on(), OpenedOn::InPlaceOfChosen);
    let watcher = watcher(&device);
    let wakes = |id: &str, state| {
        // SAFETY: a call on the test's own object, whose text outlives it.
        unsafe { watcher.OnDeviceStateChanged(&HSTRING::from(id), state) }.expect("told");
        woken(&events)
    };
    for (id, state, expected) in [
        (OTHER, DEVICE_STATE_ACTIVE, false),
        (OTHER, DEVICE_STATE_UNPLUGGED, false),
        (CHOSEN, DEVICE_STATE_UNPLUGGED, true),
        (CHOSEN, DEVICE_STATE_NOTPRESENT, true),
        (CHOSEN, DEVICE_STATE_DISABLED, true),
    ] {
        assert_eq!(wakes(id, state), expected, "{id} {state:?}");
        assert!(!device.needs_reopen(LastTry::Opened), "{id} {state:?}");
    }
    assert!(wakes(CHOSEN, DEVICE_STATE_ACTIVE));
    assert!(device.needs_reopen(LastTry::Opened));
    let _ = device.open();
    assert!(
        !device.needs_reopen(LastTry::Opened),
        "answered, whether or not it opened"
    );
}

/// Two devices that share their notices: a choice made by one has the other open
/// another stream, once, on the device chosen, and Windows is asked for notices by
/// the first to open alone. Whether either opened does not matter.
#[test]
fn a_choice_by_one_device_has_the_other_reopen_once() {
    const CHOSEN: &str = "{0.0.0.00000000}.{00000000-0000-0000-0000-000000000000}";
    let events = WasapiEvents::new().expect("an event");
    let recorder = verbatim_recording::recorder::unrecorded();
    let notices = notices(&events, &PlayerConfig::default(), recorder);
    let device = || WasapiDevice::following(Arc::clone(&notices), &events, None, recorder);
    let (mut speech, mut sounds) = (device(), device());
    let _ = sounds.open();
    let _ = speech.open();
    assert!(sounds.watcher.is_some());
    assert!(speech.watcher.is_none(), "registered once");
    assert!(!sounds.needs_reopen(LastTry::Opened));
    speech.choose(OutputDevice::Chosen(CHOSEN.to_owned()));
    assert!(!speech.needs_reopen(LastTry::Opened), "it knows");
    assert!(sounds.needs_reopen(LastTry::Opened));
    let _ = sounds.open();
    assert!(!sounds.needs_reopen(LastTry::Opened));
    assert_eq!(sounds.opened_on(), OpenedOn::InPlaceOfChosen);
}

/// Windows finds a device by its ID in any letter case; a recording device, and
/// one this machine has had and has no more, is not one to play on. Nothing is
/// played.
#[test]
fn only_an_output_device_that_is_there_is_found_by_its_id() {
    if !has_an_output() {
        return;
    }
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
fn opening_a_stream_opts_out_of_being_lowered_in_a_call() {
    if !has_an_output() {
        return;
    }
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

/// An idle device's wait, past any time Windows counts, has no end: one that
/// ended would keep a processor busy. A shorter one is never cut short.
#[test]
fn a_wait_past_what_windows_counts_has_no_end() {
    let timeouts = [Duration::MAX, Duration::from_micros(1_001), Duration::ZERO];
    assert_eq!(timeouts.map(timeout_ms), [INFINITE, 2, 0]);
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
