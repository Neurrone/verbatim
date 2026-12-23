//! A device that runs dry, fails, waits or is opened again.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use verbatim_audio::MixerBuilder;
use verbatim_model::UtteranceEnding;

use crate::rig::{Bounded, ManualDevice, PCM, SPOKEN, WAIT, ended, harness, started};

/// The device running dry in the middle of an utterance stops it, and once
/// more of that utterance plays, the gap is counted as an underrun.
#[test]
fn a_device_stopped_dry_mid_utterance_counts_an_underrun_when_more_plays() {
    let mut harness = harness();
    harness.register(1);
    assert!(harness.write(1, 10).is_continue());
    harness
        .device
        .wait_written(10, "the mixer fills the device's queue");
    harness.play(10);
    harness.device.settle();
    assert_eq!(
        harness.device.state.0.lock().unwrap().stops,
        1,
        "the device stopped, dry"
    );
    assert_eq!(harness.mixer.underruns(), 0);

    assert!(harness.write(1, 20).is_continue());
    harness
        .device
        .wait_written(20, "the rest of the utterance is written");
    harness.device.settle();
    assert_eq!(harness.mixer.underruns(), 1);
}

/// A gap is counted once, when more of the utterance is about to play,
/// even when that write fails and the device is reopened to write it again.
#[test]
fn a_write_that_fails_after_a_dry_stop_counts_the_underrun_once() {
    let mut harness = harness();
    harness.register(1);
    assert!(harness.write(1, 10).is_continue());
    harness
        .device
        .wait_written(10, "the mixer fills the device's queue");
    harness.play(10);
    harness.device.settle();
    assert_eq!(harness.mixer.underruns(), 0);

    harness.device.fail_write.store(true, Ordering::SeqCst);
    assert!(harness.write(1, 20).is_continue());
    harness
        .device
        .wait_opened(2, "the device is reopened after its write failed");
    harness
        .device
        .wait_written(20, "the rest of the utterance is written after the reopen");
    harness.device.settle();
    assert_eq!(harness.mixer.underruns(), 1);
}

#[test]
fn a_reopened_device_is_given_again_what_had_not_played() {
    let mut harness = harness();
    let trace = harness.speak(1, 10);
    harness.play(4);
    assert_eq!(harness.next(), started(1, trace));

    // Six frames were queued when the device asked to be reopened; they
    // must be written again, so the utterance is still heard in full.
    harness.device.change_default();
    harness
        .device
        .wait_written(16, "the unplayed frames are written again");
    harness.nothing_more();
    harness.play(6);
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Completed));
    assert_eq!(harness.device.written()[10..], [1_000.0 / 32_768.0; 6]);
}

/// What the application runs on the audio thread runs there once, before the
/// device is made, whatever device that is: a thread scheduled ahead of
/// ordinary work is so from its first use of the device.
#[test]
fn the_audio_threads_start_runs_on_it_before_its_device_is_made() {
    let (told, heard) = std::sync::mpsc::channel();
    let made = told.clone();
    let here = || std::thread::current().id();
    let device = ManualDevice::default();
    let mut builder = MixerBuilder::new(Box::new(device.clone()), PCM, move || {
        made.send(("made", here())).expect("the test waits");
        Box::new(device)
    });
    builder.on_audio_thread(Box::new(move || {
        told.send(("started", here())).expect("the test waits");
    }));
    drop(Bounded::of(builder));
    let order: Vec<_> = heard.iter().collect();
    let [("started", started), ("made", made)] = order.as_slice() else {
        panic!("the start, then the device: {order:?}");
    };
    assert_eq!(started, made);
    assert_ne!(*started, here());
}

/// A failed wait on the device, a defect, ends the audio thread by a panic,
/// which in Core has it started again: it waits no more, and the mixer's drop
/// still ends, the delivery thread with it.
#[test]
fn a_mixer_whose_device_wait_failed_still_ends() {
    let mut harness = harness();
    harness.speak(1, 10);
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

#[test]
fn a_failed_device_is_reopened_and_the_utterance_completes_only_once_heard() {
    let mut harness = harness();
    let trace = harness.speak(1, 10);
    harness.play(4);
    assert_eq!(harness.next(), started(1, trace));
    // The mixer has seen the four frames play.
    harness.device.settle();

    let unplugged = Instant::now();
    harness.device.unplug();
    harness.device.wait_opened(2, "it is opened again");
    // Only ever later on a slow machine.
    let waited = unplugged.elapsed();
    assert!(waited >= Duration::from_millis(200), "it waits: {waited:?}");
    // The reopened device is given exactly the six frames not yet played,
    // and nothing is reported until it has played them.
    harness.nothing_more();
    assert_eq!(harness.device.written(), [SPOKEN; 16]);
    harness.play(5);
    harness.nothing_more();
    harness.play(1);
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Completed));
    harness.nothing_more();
    assert_eq!(harness.device.written(), [SPOKEN; 16]);
}

/// A device that played some frames and then asked to be reopened, before
/// the mixer polled it again, is given again only what it had not played:
/// how far it got is read before it is reopened.
#[test]
fn a_device_reopened_between_polls_is_not_given_again_what_it_played() {
    let mut harness = harness();
    harness.speak(1, 10);
    harness.device.wait_written(10, "the frames are written");
    // Four frames play and the device asks to be reopened, so the mixer sees
    // both at its next poll.
    harness.device.between_passes(|state| {
        state.queued -= 4;
        harness.device.changed.store(true, Ordering::SeqCst);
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
