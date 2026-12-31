//! A chosen output device: played on wherever it is there, with the default one in
//! its place while it is not. The rule of which notice asks for another device is
//! `output.rs`'s. The mixer finds a lost device by its failed stream, whichever it was, so
//! a loss in each of a stream's states is `awake.rs`'s; here a device goes as it plays.

use std::time::{Duration, Instant};

use verbatim_audio::{AudioDevice as _, OpenedOn};
use verbatim_recording::memory::Memory;

use crate::awake::{running_on, the_rest_is_heard};
use crate::rig::{Harness, ManualDevice, harness_recorded};

/// How often a stream was opened, and which device the last was on.
fn opened(harness: &Harness) -> (u32, OpenedOn) {
    (harness.device.opens(), harness.device.opened_on())
}

/// The chosen device unplugged as a line is read: the line goes on in the default
/// one from where it stopped, once the wait is over, though another default is named
/// before then, since the chosen one may only be changing its format.
#[test]
fn the_chosen_devices_loss_as_it_plays_is_waited_out() {
    let mut harness = running_on(ManualDevice::choosing(true));
    let unplugged = Instant::now();
    harness.device.take_chosen();
    harness.device.change_default();
    harness.device.wait_opened(2, "it is opened once it is due");
    assert!(unplugged.elapsed() >= Duration::from_millis(200));
    the_rest_is_heard(&mut harness);
    assert_eq!(opened(&harness), (2, OpenedOn::InPlaceOfChosen));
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

/// The recording says which device each stream was opened on.
#[test]
fn the_recording_says_which_device_a_stream_was_opened_on() {
    let memory = Memory::of_core().unwrap();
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
