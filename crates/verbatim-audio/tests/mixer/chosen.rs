//! A chosen output device: played on wherever it is there, with the default one in
//! its place while it is not. The rule of which notice asks for another device is
//! `output.rs`'s. The mixer finds a lost device by its failed stream, whichever it was, so
//! a loss in each of a stream's states is `awake.rs`'s; here a device goes as it plays.

use std::time::{Duration, Instant};

use verbatim_audio::{AudioDevice as _, OpenedOn};

use crate::awake::{running_on, the_rest_is_heard};
use crate::rig::{Harness, ManualDevice};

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
