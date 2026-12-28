//! A device that runs dry, fails, waits or is opened again.

use std::sync::atomic::Ordering;

use verbatim_audio::{MixerBuilder, SoundDevice};

use crate::rig::{Bounded, ManualDevice, PCM, WAIT, harness, never_awake};

/// The device running dry in the middle of a part stops it, and once
/// more of that part plays, the gap is counted as an underrun.
#[test]
fn a_device_stopped_dry_in_mid_part_counts_an_underrun_when_more_plays() {
    let mut harness = harness();
    harness.register(1);
    harness.audio(1, 10, 1_000);
    harness
        .device
        .wait_written(10, "the mixer fills the device's queue");
    harness.play(10);
    harness.device.settle();
    assert_eq!(harness.stops(), 1, "the device stopped, dry");
    assert_eq!(harness.mixer.underruns(), 0);

    harness.audio(1, 20, 1_000);
    harness
        .device
        .wait_written(20, "the rest of the part is written");
    harness.device.settle();
    assert_eq!(harness.mixer.underruns(), 1);
}

/// Speech paused once the device had run dry in the middle of a part, and let go on,
/// was silent for the pause: that is no underrun.
#[test]
fn a_dry_stop_that_a_pause_follows_counts_no_underrun() {
    let mut harness = harness();
    harness.register(1);
    harness.audio(1, 10, 1_000);
    harness.device.wait_written(10, "the part starts");
    harness.play(10);
    harness.device.settle();
    assert_eq!(harness.stops(), 1, "the device stopped, dry");
    for paused in [true, false] {
        harness.control.pause(paused);
        harness.device.settle();
    }
    harness.audio(1, 20, 1_000);
    harness.device.wait_written(20, "the part goes on");
    harness.device.settle();
    assert_eq!(harness.mixer.underruns(), 0);
}

/// A gap is counted once, when more of the part is about to play,
/// even when that write fails and the device is reopened to write it again.
#[test]
fn a_write_that_fails_after_a_dry_stop_counts_the_underrun_once() {
    let mut harness = harness();
    harness.register(1);
    harness.audio(1, 10, 1_000);
    harness
        .device
        .wait_written(10, "the mixer fills the device's queue");
    harness.play(10);
    harness.device.settle();
    assert_eq!(harness.mixer.underruns(), 0);

    harness.device.fail_write.store(true, Ordering::SeqCst);
    harness.audio(1, 20, 1_000);
    harness
        .device
        .wait_opened(2, "the device is reopened after its write failed");
    harness
        .device
        .wait_written(20, "the rest of the part is written after the reopen");
    harness.device.settle();
    assert_eq!(harness.mixer.underruns(), 1);
}

/// What the application runs on the audio thread runs there once, and once on that of
/// the lane of sounds, before the device of each is made, whatever device that is: a
/// thread scheduled ahead of ordinary work is so from its first use of the device.
#[test]
fn the_audio_threads_start_runs_on_it_before_its_device_is_made() {
    let (told, heard) = std::sync::mpsc::channel();
    let made = told.clone();
    let here = || std::thread::current().id();
    let made_beside = told.clone();
    let (device, beside) = (ManualDevice::default(), ManualDevice::default());
    let mut builder = MixerBuilder::new(Box::new(device.clone()), PCM, &never_awake(), move |_| {
        made.send(("made", here())).expect("the test waits");
        Box::new(device)
    });
    builder.on_audio_thread(std::sync::Arc::new(move || {
        told.send(("started", here())).expect("the test waits");
    }));
    let sounds = SoundDevice::new(&beside.clone(), move || {
        made_beside.send(("made", here())).expect("the test waits");
        Box::new(beside)
    });
    drop(Bounded::of(builder, sounds, Box::new(|_ended| {})));
    let order: Vec<_> = heard.iter().collect();
    let made = order.iter().filter(|(what, _)| *what == "made");
    let made: Vec<_> = made.map(|(_, thread)| *thread).collect();
    assert!(made.len() == 2 && made[0] != made[1], "{order:?}");
    for thread in made {
        let on_it = order.iter().filter(|(_, on)| *on == thread);
        let did: Vec<_> = on_it.map(|(what, _)| *what).collect();
        assert_eq!(did, ["started", "made"]);
        assert_ne!(thread, here());
    }
}

/// A failed wait on the device, a defect, ends the audio thread by a panic,
/// which in Core has it started again: it waits no more, and the mixer's drop
/// still ends, the delivery thread with it.
#[test]
fn a_mixer_whose_device_wait_failed_still_ends() {
    let mut harness = harness();
    harness.say(1, 10);
    harness.device.settle();
    harness.device.fail_wait.store(true, Ordering::SeqCst);
    let waits = harness.device.waits();
    harness.device.play(0);
    harness.device.wait_failed(waits + 1);
    let mixer = harness.mixer;
    let (done, dropped) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        drop(mixer);
        done.send(()).unwrap();
    });
    dropped.recv_timeout(WAIT).expect("the mixer's drop ends");
    assert_eq!(
        harness.device.waits(),
        waits + 1,
        "no wait after the failed one"
    );
}

/// A device that played some frames and then asked to be reopened, before
/// the mixer polled it again, is given again only what it had not played:
/// how far it got is read before it is reopened.
#[test]
fn a_device_reopened_between_polls_is_not_given_again_what_it_played() {
    let mut harness = harness();
    harness.say(1, 10);
    harness.device.wait_written(10, "the frames are written");
    // Four frames play and the device asks to be reopened, so the mixer sees
    // both at its next poll.
    harness.device.between_passes(|state| {
        state.queued -= 4;
        harness.device.in_use().default_changed();
    });
    harness
        .device
        .wait_written(16, "the unplayed frames are written again");
    harness.device.settle();
    assert_eq!(
        harness.device.written().len(),
        16,
        "only the six frames not played are written again"
    );
}
