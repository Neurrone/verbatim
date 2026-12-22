//! A device that fails, waits, reopens, or comes back in another format.

use std::ops::ControlFlow;
use std::sync::atomic::Ordering;
use std::time::Duration;

use verbatim_audio::{DeviceFormat, DeviceNotice, MixerBuilder, PlaybackEvent, Sound};
use verbatim_model::UtteranceEnding;

use crate::rig::{
    FORMAT, ManualDevice, PCM, SPOKEN, ended, harness, harness_on, listener, opened, samples,
    started, utterance,
};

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
    harness.device.reopen.store(true, Ordering::SeqCst);
    harness.device.play(0);
    harness
        .device
        .wait_written(16, "the unplayed frames are written again");
    harness.nothing_more();
    harness.play(6);
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Completed));
    assert_eq!(harness.device.written()[10..], [1_000.0 / 32_768.0; 6]);
}

/// A failed wait on the device, a defect, stops the mixer as at shutdown
/// rather than spinning: the utterance not yet heard ends cancelled, a
/// producer's next write finds the mixer stopped, and the audio thread
/// waits no more.
/// What the application runs on the audio thread runs there once, before the
/// device is made, whatever device that is: a thread scheduled ahead of
/// ordinary work is so from its first use of the device.
#[test]
fn the_audio_threads_start_runs_on_it_before_its_device_is_made() {
    let (told, heard) = std::sync::mpsc::channel();
    let made = told.clone();
    let here = || std::thread::current().id();
    let device = ManualDevice::default();
    let mut builder = MixerBuilder::new(Box::new(device.clone()), move || {
        made.send(("made", here())).expect("the test waits");
        Box::new(device)
    });
    builder.on_audio_thread(Box::new(move || {
        told.send(("started", here())).expect("the test waits");
    }));
    drop(builder.start().expect("the mixer starts"));
    let order: Vec<_> = heard.iter().collect();
    let [("started", started), ("made", made)] = order.as_slice() else {
        panic!("the start, then the device: {order:?}");
    };
    assert_eq!(started, made);
    assert_ne!(*started, here());
}

#[test]
fn a_failed_device_wait_stops_the_mixer() {
    let mut harness = harness();
    let trace = harness.speak(1, 10);
    harness.device.settle();
    harness.device.fail_wait.store(true, Ordering::SeqCst);
    harness.device.play(0);
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Cancelled));
    harness.register(2);
    assert_eq!(harness.write(2, 10), ControlFlow::Break(()));
    let waits = harness.device.waits();
    drop(harness.mixer);
    assert_eq!(
        harness.device.waits(),
        waits,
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

    harness.device.fail.store(true, Ordering::SeqCst);
    harness.device.play(0);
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

#[test]
fn a_device_that_comes_back_in_another_format_fails_the_unheard_utterance() {
    let mut harness = harness();
    let trace = harness.speak(1, 10);
    harness.play(4);
    assert_eq!(harness.next(), started(1, trace));

    *harness.device.reopened_format.lock().unwrap() = Some(DeviceFormat {
        sample_rate: std::num::NonZeroU32::new(2_000).unwrap(),
        ..FORMAT
    });
    harness.device.reopen.store(true, Ordering::SeqCst);
    harness.device.play(0);
    assert_eq!(
        harness.next(),
        ended(
            1,
            trace,
            UtteranceEnding::Failed("the audio device changed format".to_owned())
        )
    );
    harness.nothing_more();
}

/// An utterance whose registration and frames are still in the lane when
/// the device comes back in another format is registered after the
/// reopen, and its frames, converted for the old format, cannot play: it
/// fails, rather than completing with nothing heard.
#[test]
fn an_utterance_whose_frames_were_converted_for_a_format_the_device_left_fails() {
    let mut harness = harness();
    harness.device.settle();
    harness.device.hold();
    let trace = harness.register(1);
    assert!(harness.write(1, 10).is_continue());
    harness.lane.finish(utterance(1));
    *harness.device.reopened_format.lock().unwrap() = Some(DeviceFormat {
        sample_rate: std::num::NonZeroU32::new(2_000).unwrap(),
        ..FORMAT
    });
    harness.device.reopen.store(true, Ordering::SeqCst);
    harness.device.release();
    assert_eq!(
        harness.next(),
        ended(
            1,
            trace,
            UtteranceEnding::Failed("the audio device changed format".to_owned())
        )
    );
    harness.nothing_more();
    assert_eq!(harness.device.written(), [0.0_f32; 0]);
}

#[test]
fn a_device_that_fails_to_open_is_replaced_by_silence_until_a_notice_and_then_opened() {
    let device = ManualDevice::default();
    device.open_failures.store(1, Ordering::SeqCst);
    let mut harness = harness_on(device, None);

    // Real-time silence plays in the device's place, in its own format, so
    // an utterance still takes its time and completes.
    assert_eq!(
        opened(harness.mixer.format()),
        DeviceFormat {
            sample_rate: std::num::NonZeroU32::new(48_000).unwrap(),
            channels: std::num::NonZeroU16::new(2).unwrap(),
            buffer_frames: std::num::NonZeroU32::new(1_920).unwrap(),
        }
    );
    // A whole idle pass first, so the waits below begin with an idle one.
    harness.device.settle();
    let trace = harness.speak(1, 20);
    // The silence has no clock to report the start.
    assert_eq!(
        harness.next(),
        PlaybackEvent::Started {
            utterance: utterance(1),
            trace_id: trace,
            clocked: false,
        }
    );
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Completed));
    harness.nothing_more();

    // While the silence played, the mixer's waits on the device were
    // capped at the silent device's 10 ms period, so it kept time; idle,
    // before and after, it waits with no time limit and has not tried the
    // device again: only a notice ends that wait.
    {
        let state = harness.device.state.0.lock().unwrap();
        assert_eq!(state.opens, 1);
        let mut limits = state.wait_limits.clone();
        limits.dedup();
        assert_eq!(
            limits,
            [Duration::MAX, Duration::from_millis(10), Duration::MAX]
        );
        assert_eq!(state.written, [0.0_f32; 0]);
    }

    // A device became available: the mixer opens the device again, in its
    // format, and plays through it.
    harness.device.notices.notify(DeviceNotice::Available);
    harness
        .device
        .wait_opened(2, "the device is opened again on the notice");
    harness.device.settle();
    assert_eq!(opened(harness.mixer.format()), FORMAT);
    let trace = harness.speak(2, 10);
    harness.play(1);
    assert_eq!(harness.next(), started(2, trace));
    harness.play(9);
    assert_eq!(harness.next(), ended(2, trace, UtteranceEnding::Completed));
    harness.nothing_more();
    assert_eq!(harness.device.written(), [SPOKEN; 10]);
    assert_eq!(harness.device.state.0.lock().unwrap().opens, 2);
}

/// A device that opens in a format larger than the mixer reserves for is
/// refused and silence plays in its place, until a device's properties
/// change, as changing its format in place raises: the device is opened
/// again and speech plays through it.
#[test]
fn a_device_refused_for_its_format_is_opened_again_when_its_properties_change() {
    let device = ManualDevice::default();
    *device.reopened_format.lock().unwrap() = Some(DeviceFormat {
        sample_rate: std::num::NonZeroU32::new(768_000).unwrap(),
        channels: std::num::NonZeroU16::new(32).unwrap(),
        buffer_frames: std::num::NonZeroU32::new(76_800).unwrap(),
    });
    let mut harness = harness_on(device, None);
    assert_eq!(
        opened(harness.mixer.format()),
        DeviceFormat {
            sample_rate: std::num::NonZeroU32::new(48_000).unwrap(),
            channels: std::num::NonZeroU16::new(2).unwrap(),
            buffer_frames: std::num::NonZeroU32::new(1_920).unwrap(),
        },
        "silence plays in the refused device's place"
    );
    *harness.device.reopened_format.lock().unwrap() = None;
    harness.device.settle();
    harness.device.notices.notify(DeviceNotice::PropertyChanged);
    harness
        .device
        .wait_opened(2, "the refused device is opened again on the notice");
    harness.device.settle();
    assert_eq!(opened(harness.mixer.format()), FORMAT);
    let trace = harness.speak(1, 10);
    harness.play(1);
    assert_eq!(harness.next(), started(1, trace));
    harness.play(9);
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Completed));
    harness.nothing_more();
    assert_eq!(harness.device.written(), [SPOKEN; 10]);
    assert_eq!(harness.device.state.0.lock().unwrap().opens, 2);
}

/// A device that played some frames and then asked to be reopened, before
/// the mixer polled it again, is given again only what it had not played:
/// how far it got is read before it is reopened.
#[test]
fn a_device_reopened_between_polls_is_not_given_again_what_it_played() {
    let mut harness = harness();
    harness.speak(1, 10);
    harness.device.wait_written(10, "the frames are written");
    {
        // Four frames play and the device asks to be reopened, with no
        // wake-up between, so the mixer sees both at its next poll.
        let mut state = harness.device.state.0.lock().unwrap();
        state.queued -= 4;
        harness.device.reopen.store(true, Ordering::SeqCst);
    }
    harness.device.play(0);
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

/// A sound played on a lane before any device has opened says so, rather
/// than failing as a conversion to a format of no rate.
#[test]
fn a_sound_played_before_any_device_opens_says_none_has() {
    let device = ManualDevice::default();
    let made = device.clone();
    let mut builder = MixerBuilder::new(Box::new(device), move || Box::new(made));
    let (listener, _events) = listener();
    let source = builder.source(listener).expect("a source");
    let mut lane = builder.lane(source);
    let sound = Sound::from_pcm(PCM, samples(16, 1)).expect("a usable sound");
    let error = lane.play(&sound, 1.0).expect_err("no device has opened");
    assert_eq!(
        error.to_string(),
        "audio device error: no audio device has opened yet"
    );
}
