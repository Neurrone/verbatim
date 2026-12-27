//! A chosen output device: played on wherever it is there, with the default one in
//! its place while it is not. What it does at each notice is tried on a stream in
//! each of its states: running, awake, and stopped once the awake time is over.
//! The rule by itself is `output.rs`'s; here a device goes by it under the mixer.

use std::time::{Duration, Instant};

use verbatim_audio::{AudioDevice as _, OpenedOn};
use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;

use crate::awake::{
    asleep_on, awake_on, is_awake_on_another, is_heard_with_no_wait_to_open, running_on,
    the_rest_is_heard,
};
use crate::rig::{Harness, ManualDevice, harness_on, harness_recorded, lost, part};

/// How often a stream was opened, and which device the last was on.
fn opened(harness: &Harness) -> (u32, OpenedOn) {
    (harness.device.opens(), harness.device.opened_on())
}

/// The chosen device is played on where it is there as the first thing is said, and
/// the default one where it is not.
#[test]
fn the_first_thing_said_is_heard_on_the_chosen_device_or_in_its_place() {
    for (there, on) in [(true, OpenedOn::Chosen), (false, OpenedOn::InPlaceOfChosen)] {
        let mut harness = harness_on(ManualDevice::choosing(there), None);
        harness.is_heard(1);
        assert_eq!(opened(&harness), (1, on));
    }
}

/// The chosen device unplugged as a line is read: the line goes on in the default
/// one from where it stopped, once the wait is over. Unplugged while it is awake,
/// the default one is opened at once and kept awake; and while it is asleep, for what
/// is said next, with no wait.
#[test]
fn the_chosen_devices_loss_in_each_state() {
    let mut harness = running_on(ManualDevice::choosing(true));
    let unplugged = Instant::now();
    harness.device.take_chosen();
    // The default's change, which often comes with it, does not end the wait: the
    // chosen one may only be changing its format.
    harness.device.change_default();
    harness.device.wait_opened(2, "it is opened once it is due");
    assert!(unplugged.elapsed() >= Duration::from_millis(200));
    the_rest_is_heard(&mut harness);
    assert_eq!(opened(&harness), (2, OpenedOn::InPlaceOfChosen));

    let mut harness = awake_on(ManualDevice::choosing(true));
    harness.device.take_chosen();
    is_awake_on_another(&mut harness, 2);
    harness.is_heard(2);
    assert_eq!(opened(&harness), (2, OpenedOn::InPlaceOfChosen));

    let mut harness = asleep_on(ManualDevice::choosing(true));
    harness.device.take_chosen();
    harness.nothing_more();
    assert_eq!(opened(&harness), (1, OpenedOn::Chosen));
    is_heard_with_no_wait_to_open(&mut harness);
    assert_eq!(opened(&harness), (2, OpenedOn::InPlaceOfChosen));
}

/// The chosen device is plugged in while the default one plays in its place: the
/// line goes on in it at once, and so does the awake time. Once that is over no
/// stream is opened for it until something is said, which is heard in it.
#[test]
fn the_chosen_devices_return_in_each_state() {
    let mut harness = running_on(ManualDevice::choosing(false));
    harness.device.return_chosen();
    harness
        .device
        .wait_opened(2, "it is opened as the notice comes");
    the_rest_is_heard(&mut harness);
    assert_eq!(opened(&harness), (2, OpenedOn::Chosen));

    let mut harness = awake_on(ManualDevice::choosing(false));
    harness.device.return_chosen();
    is_awake_on_another(&mut harness, 2);
    harness.is_heard(2);
    assert_eq!(opened(&harness), (2, OpenedOn::Chosen));

    let mut harness = asleep_on(ManualDevice::choosing(false));
    harness.device.return_chosen();
    harness.nothing_more();
    assert!(!harness.playing());
    assert_eq!(opened(&harness), (1, OpenedOn::InPlaceOfChosen));
    harness.is_heard(2);
    assert_eq!(opened(&harness), (2, OpenedOn::Chosen));
}

/// A new default device moves nothing off the chosen one, whatever it does.
#[test]
fn a_new_default_leaves_the_chosen_device_in_each_state() {
    let mut harness = running_on(ManualDevice::choosing(true));
    harness.device.change_default();
    harness.device.settle();
    assert_eq!(harness.stops(), 0, "it goes on as it was");
    the_rest_is_heard(&mut harness);
    assert_eq!(opened(&harness), (1, OpenedOn::Chosen));

    for start in [awake_on, asleep_on] {
        let mut harness = start(ManualDevice::choosing(true));
        harness.device.change_default();
        harness.is_heard(2);
        assert_eq!(opened(&harness), (1, OpenedOn::Chosen));
    }
}

/// While the default device plays in the chosen one's place, a new default takes
/// over as it does with none chosen.
#[test]
fn a_new_default_in_place_of_the_chosen_device_in_each_state() {
    let mut harness = running_on(ManualDevice::choosing(false));
    harness.device.change_default();
    harness.device.wait_opened(2, "it is opened on the change");
    the_rest_is_heard(&mut harness);
    assert_eq!(opened(&harness), (2, OpenedOn::InPlaceOfChosen));

    for start in [awake_on, asleep_on] {
        let mut harness = start(ManualDevice::choosing(false));
        harness.device.change_default();
        harness.is_heard(2);
        assert_eq!(opened(&harness), (2, OpenedOn::InPlaceOfChosen));
    }
}

/// The chosen device comes back during a pause, in which the device is kept awake:
/// it is opened and given nothing until the resume, which goes on in it from where
/// speech stopped.
#[test]
fn the_chosen_devices_return_during_a_pause_keeps_what_is_paused() {
    let mut harness = running_on(ManualDevice::choosing(false));
    harness.control.pause(true);
    harness.device.return_chosen();
    harness.nothing_more();
    assert_eq!(opened(&harness), (2, OpenedOn::Chosen));
    assert!(harness.playing());
    harness.control.pause(false);
    the_rest_is_heard(&mut harness);
    assert_eq!(opened(&harness), (2, OpenedOn::Chosen));
}

/// The chosen device is there and refuses a stream, as while another program holds
/// it alone: what was to play is lost, as in NVDA, and the next thing said tries it
/// again.
#[test]
fn a_chosen_device_that_refuses_is_tried_again_by_the_next_thing_said() {
    let mut harness = harness_on(ManualDevice::choosing(true), None);
    harness.device.refuse_opens(1);
    harness.say(1, 10);
    assert_eq!(harness.next(), lost(1));
    harness.control.lowest(part(2));
    harness.is_heard(2);
    assert_eq!(opened(&harness), (2, OpenedOn::Chosen));
    assert_eq!(harness.device.written().len(), 10, "only part 2's");
}

/// The chosen device returns while the default one is kept awake in its place, and
/// refuses both tries. Gone again, the default one is opened and kept awake; gone and
/// back, it is opened itself. A new default device opens nothing: the chosen one is
/// still there and would be tried again, and that it refused is not changed by it.
#[test]
fn a_chosen_device_that_refused_is_tried_again_at_its_own_notices() {
    let refused = || {
        let mut harness = awake_on(ManualDevice::choosing(false));
        harness.device.refuse_opens(2);
        harness.device.return_chosen();
        harness.device.wait_opened(3, "it is tried twice");
        harness.nothing_more();
        assert!(!harness.playing());
        assert_eq!(opened(&harness), (3, OpenedOn::Chosen));
        harness
    };
    let mut harness = refused();
    harness.device.take_chosen();
    is_awake_on_another(&mut harness, 4);
    assert_eq!(opened(&harness), (4, OpenedOn::InPlaceOfChosen));

    let mut harness = refused();
    harness.hold();
    harness.device.take_chosen();
    harness.device.return_chosen();
    harness.device.release();
    is_awake_on_another(&mut harness, 4);
    assert_eq!(opened(&harness), (4, OpenedOn::Chosen));

    let mut harness = refused();
    harness.device.change_default();
    harness.nothing_more();
    assert!(!harness.playing());
    assert_eq!(opened(&harness), (3, OpenedOn::Chosen));
}

/// The recording says which device each stream was opened on.
#[test]
fn the_recording_says_which_device_a_stream_was_opened_on() {
    let memory = Memory::start(LogId::Core {
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
    })
    .unwrap();
    let device = ManualDevice::choosing(true);
    let mut harness = harness_recorded(device, None, Some(memory.recorder));
    harness.is_heard(1);
    harness.device.take_chosen();
    harness.is_heard(2);
    drop(harness);
    let lines = memory.written().unwrap();
    let opened = |on: &str| {
        let line = format!(r#""state":{{"buffer":10,"on":"{on}"}}"#);
        lines
            .iter()
            .filter(|(kind, content)| *kind == "device" && content.contains(&line))
            .count()
    };
    assert_eq!(opened("the chosen device"), 1);
    assert_eq!(opened("the default device in place of the chosen one"), 1);
}
