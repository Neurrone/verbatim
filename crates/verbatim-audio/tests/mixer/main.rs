//! Mixer tests (decision D17) against a device whose playback the test
//! advances by hand, so every ending and mark can be checked against
//! exactly how much audio has played.

#![expect(unsafe_code, reason = "a counting global allocator wraps the system's")]
// Test code may panic, index, cast and compute freely.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

mod absent;
mod devices;
mod rig;
#[cfg(feature = "faults")]
mod room;
mod sounds;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use verbatim_audio::{AudioTap, ClockReading, DeviceFormat, PlaybackEvent};
use verbatim_model::{SpeechMark, UtteranceEnding};

use rig::{
    Harness, ManualDevice, PCM, SPOKEN, WAIT, ended, harness, harness_on, harness_recorded,
    samples, started, utterance,
};
use sounds::{assert_frames, level, sound};

#[test]
fn an_utterance_completes_only_when_the_device_has_played_its_last_frame() {
    let mut harness = harness();
    let trace = harness.speak(1, 20);
    harness.nothing_more();

    harness.play(1);
    assert_eq!(harness.next(), started(1, trace));
    harness.play(18);
    harness.nothing_more();
    harness.play(1);
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Completed));
}

#[test]
fn a_start_on_a_device_without_a_clock_says_no_clock_will_report_it() {
    let device = ManualDevice {
        clockless: true,
        ..ManualDevice::default()
    };
    let mut harness = harness_on(device, None);
    let trace = harness.speak(1, 20);
    harness.play(1);
    assert_eq!(
        harness.next(),
        PlaybackEvent::Started {
            utterance: utterance(1),
            trace_id: trace,
            clocked: false,
        }
    );
    harness.play(19);
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Completed));
    harness.nothing_more();
}

#[test]
fn a_start_is_heard_when_the_devices_clock_passes_its_first_frame() {
    let mut harness = harness();
    let trace = harness.speak(1, 20);
    harness.play(1);
    assert_eq!(harness.next(), started(1, trace));
    *harness.device.clock.lock().unwrap() = Some(ClockReading {
        frames: 0,
        age: Duration::from_millis(2),
    });
    harness.nothing_more();
    // Three frames past the first, at one frame a millisecond, read two
    // milliseconds ago: the clock passed it five milliseconds ago.
    *harness.device.clock.lock().unwrap() = Some(ClockReading {
        frames: 3,
        age: Duration::from_millis(2),
    });
    harness.device.settle();
    assert_eq!(
        harness.next(),
        PlaybackEvent::Heard {
            utterance: utterance(1),
            trace_id: trace,
            ago: Duration::from_millis(5),
        }
    );
    harness.nothing_more();
}

#[test]
fn marks_are_reported_when_playback_reaches_them() {
    let mut harness = harness();
    let trace = harness.register(1);
    let _ = harness.write(1, 7);
    harness.lane.mark(utterance(1), SpeechMark(42));
    let _ = harness.write(1, 3);
    harness.lane.finish(utterance(1));

    harness.play(6);
    assert_eq!(harness.next(), started(1, trace));
    harness.nothing_more();
    harness.play(1);
    assert_eq!(
        harness.next(),
        PlaybackEvent::Mark {
            utterance: utterance(1),
            trace_id: trace,
            mark: SpeechMark(42)
        }
    );
    harness.play(3);
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Completed));
}

#[test]
fn an_utterance_without_audio_completes_when_the_audio_before_it_has_played() {
    let mut harness = harness();
    let first = harness.speak(1, 10);
    let silent = harness.register(2);
    harness.lane.finish(utterance(2));

    harness.play(1);
    assert_eq!(harness.next(), started(1, first));
    harness.play(8);
    harness.nothing_more();
    harness.play(1);
    assert_eq!(harness.next(), ended(1, first, UtteranceEnding::Completed));
    assert_eq!(harness.next(), ended(2, silent, UtteranceEnding::Completed));
}

#[test]
fn cancelling_ends_every_unheard_utterance_and_spares_later_ones() {
    let mut harness = harness();
    let first = harness.speak(1, 20);
    let second = harness.register(2);
    harness.play(5);
    assert_eq!(harness.next(), started(1, first));
    // Five frames played, and the mixer filled the device's queue again:
    // fifteen frames of the first utterance were written.
    harness.device.settle();
    assert_eq!(harness.device.written(), [SPOKEN; 15]);

    harness.control.cancel();
    assert_eq!(harness.next(), ended(1, first, UtteranceEnding::Cancelled));
    assert_eq!(harness.next(), ended(2, second, UtteranceEnding::Cancelled));
    assert!(
        harness.write(2, 5).is_break(),
        "a cancelled utterance accepts no more audio"
    );

    // The device's queue was discarded: what follows is the next
    // utterance's audio, and nothing of the first is written again.
    let third = harness.speak_at(3, 4, 2_000);
    harness.play(1);
    assert_eq!(harness.next(), started(3, third));
    harness.play(3);
    assert_eq!(harness.next(), ended(3, third, UtteranceEnding::Completed));
    harness.nothing_more();
    let mut expected = vec![SPOKEN; 15];
    expected.extend([2_000.0 / 32_768.0; 4]);
    assert_eq!(harness.device.written(), expected);
}

/// An utterance handed on before a cancel and registered after it, under
/// the generation before the cancel, ends cancelled with nothing of it
/// written; one handed on after the cancel, under its generation, plays in
/// full.
#[test]
fn an_utterance_registered_under_a_generation_before_a_cancel_ends_cancelled_unheard() {
    let mut harness = harness();
    harness.control.cancel();
    harness.control.cancel();
    let late = rig::trace(1);
    harness.lane.register(utterance(1), late, 1);
    let _ = harness.write(1, 20);
    harness.lane.finish(utterance(1));
    assert_eq!(harness.next(), ended(1, late, UtteranceEnding::Cancelled));

    let spared = rig::trace(2);
    harness.lane.register(utterance(2), spared, 2);
    assert!(harness.write(2, 10).is_continue());
    harness.lane.finish(utterance(2));
    harness.play(1);
    assert_eq!(harness.next(), started(2, spared));
    harness.play(9);
    assert_eq!(harness.next(), ended(2, spared, UtteranceEnding::Completed));
    harness.nothing_more();
    assert_eq!(harness.device.written(), [SPOKEN; 10]);
}

/// The sequence of 3ebb7be0: a cancel raises the generation, then the synth
/// thread, woken, finishes the empty utterance it was writing. The mixer
/// takes the finish and the raised generation in one pass, reads the
/// generation after draining the lane and before firing, so the utterance
/// ends cancelled, never completed.
#[test]
fn an_empty_utterance_finished_after_a_cancel_in_one_pass_ends_cancelled() {
    let mut harness = harness();
    harness.device.settle();
    harness.device.hold();
    let trace = harness.register(1);
    harness.control.cancel();
    harness.lane.finish(utterance(1));
    harness.device.release();
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Cancelled));
    harness.nothing_more();
}

/// A finished utterance shorter than the start's 10 ms starts the device
/// though the next is still being written, taken in the same pass: the
/// hold waits only on audio whose utterance is unfinished, so the next
/// utterance's writer, waiting on playback, cannot hold back the one
/// before it.
#[test]
fn a_short_finished_utterance_starts_the_device_though_the_next_is_still_written() {
    let mut harness = harness();
    harness.device.settle();
    harness.device.hold();
    let short = harness.speak(1, 3);
    harness.register(2);
    assert!(harness.write(2, 2).is_continue());
    harness.device.release();
    harness.play(1);
    assert_eq!(harness.next(), started(1, short));
    harness.play(2);
    assert_eq!(harness.next(), ended(1, short, UtteranceEnding::Completed));
}

#[test]
fn a_failed_utterance_is_reported_failed_and_its_unheard_audio_dropped() {
    let mut harness = harness();
    let trace = harness.register(1);
    let _ = harness.write(1, 20);
    // The device's queue holds ten frames of it, none played.
    harness
        .device
        .wait_written(10, "the mixer fills the device's queue");
    harness.device.settle();
    assert_eq!(harness.device.written(), [SPOKEN; 10]);
    harness
        .lane
        .fail(utterance(1), "synthesis failed".to_owned());
    assert_eq!(
        harness.next(),
        ended(
            1,
            trace,
            UtteranceEnding::Failed("synthesis failed".to_owned())
        )
    );
    // What the device had queued was taken back, and nothing more of the
    // utterance is written: there is nothing left to play.
    harness.nothing_more();
    assert_eq!(harness.device.state.0.lock().unwrap().queued, 0);
    assert_eq!(harness.device.written(), [SPOKEN; 10]);
}

/// A failure discards the device's queue, so every source is rewound to
/// what played, not only the failing one: speech on the first source,
/// queued and not played, is written again after a failure on the last
/// source's lane.
#[test]
fn a_failure_on_a_later_source_rewinds_an_earlier_one() {
    let mut harness = harness();
    let trace = harness.speak(1, 10);
    harness.play(4);
    assert_eq!(harness.next(), started(1, trace));
    harness.device.settle();
    assert_eq!(harness.device.written(), [SPOKEN; 10]);

    harness.probe.register(utterance(900), rig::trace(900), 0);
    harness
        .probe
        .fail(utterance(900), "synthesis failed".to_owned());
    assert_eq!(harness.probed.recv_timeout(WAIT), Ok(utterance(900)));
    harness
        .device
        .wait_written(16, "the unplayed speech is written again");
    harness.nothing_more();
    assert_eq!(harness.device.written(), [SPOKEN; 16]);
    harness.play(6);
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Completed));
}

/// As above, the other way round: a failure on the first source's lane
/// rewinds the last source, whose unplayed audio is written again.
#[test]
fn a_failure_on_an_earlier_source_rewinds_a_later_one() {
    let mut harness = harness();
    harness.probe.register(utterance(900), rig::trace(900), 0);
    assert!(
        harness
            .probe
            .write(utterance(900), PCM, &samples(10, 2_000))
            .is_continue()
    );
    harness.probe.finish(utterance(900));
    harness
        .device
        .wait_written(10, "the mixer fills the device's queue");
    harness.play(4);
    harness.device.settle();

    let trace = harness.register(1);
    harness
        .lane
        .fail(utterance(1), "synthesis failed".to_owned());
    assert_eq!(
        harness.next(),
        ended(
            1,
            trace,
            UtteranceEnding::Failed("synthesis failed".to_owned())
        )
    );
    harness
        .device
        .wait_written(16, "the later source's unplayed audio is written again");
    harness.device.settle();
    let written = harness.device.written();
    assert_frames(&written, &[level(2_000); 16]);
    harness.play(6);
    assert_eq!(harness.probed.recv_timeout(WAIT), Ok(utterance(900)));
    harness.nothing_more();
}

/// Collects what the tap is given, and wakes whoever waits on the
/// condition variable each time it is given more, while its flag is on.
struct Collected(Arc<(Mutex<Vec<f32>>, Condvar)>, Arc<AtomicBool>);

impl AudioTap for Collected {
    fn on(&self) -> bool {
        self.1.load(Ordering::SeqCst)
    }

    fn played(&mut self, samples: &[f32], _format: DeviceFormat) {
        let (frames, fed) = &*self.0;
        frames.lock().unwrap().extend_from_slice(samples);
        fed.notify_all();
    }
}

#[test]
fn the_tap_gets_exactly_what_played_and_never_what_was_cut_off() {
    let tapped = Arc::new((Mutex::new(Vec::new()), Condvar::new()));
    let mut harness = harness_on(
        ManualDevice::default(),
        Some(Box::new(Collected(
            Arc::clone(&tapped),
            Arc::new(AtomicBool::new(true)),
        ))),
    );
    let trace = harness.speak(1, 20);
    harness.play(5);
    assert_eq!(harness.next(), started(1, trace));
    harness.control.cancel();
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Cancelled));

    // Ten frames had been written to the device; only the five played are
    // recorded.
    let (frames, fed) = &*tapped;
    let frames = frames.lock().unwrap();
    let (frames, wait) = fed
        .wait_timeout_while(frames, WAIT, |frames| frames.len() < 5)
        .unwrap();
    assert!(!wait.timed_out(), "the tap is given what played");
    drop(frames);
    harness.device.settle();
    assert_eq!(tapped.0.lock().unwrap().len(), 5);
}

/// A tap turned on gets what is written to the device from then on, and all of it
/// as it plays: not what the device was still playing, nor anything written while
/// it was off, which a cancel may take back from the device before it plays.
#[test]
fn a_tap_turned_on_gets_what_is_written_from_then_on() {
    let tapped = Arc::new((Mutex::new(Vec::new()), Condvar::new()));
    let on = Arc::new(AtomicBool::new(false));
    let tap = Collected(Arc::clone(&tapped), Arc::clone(&on));
    let mut harness = harness_on(ManualDevice::default(), Some(Box::new(tap)));
    let speak = |harness: &mut Harness, id: u64, levels: &[i16], written: usize| {
        harness.register(id);
        for &value in levels {
            let _ = harness.lane.write(utterance(id), PCM, &samples(10, value));
        }
        harness.lane.finish(utterance(id));
        harness
            .device
            .wait_written(written, "the device's queue is filled");
        // The pass that wrote is over, so it no longer looks at the tap.
        harness.device.settle();
    };

    speak(&mut harness, 1, &[1_000, 2_000], 10);
    on.store(true, Ordering::SeqCst);
    for _ in 0..2 {
        harness.play(5);
        harness.device.settle();
    }
    let early = tapped.0.lock().unwrap().len();
    assert_eq!(early, 0, "what was written since has yet to play");
    harness.play(10);
    harness.device.settle();
    assert_frames(&tapped.0.lock().unwrap(), &[level(2_000); 10]);

    on.store(false, Ordering::SeqCst);
    speak(&mut harness, 2, &[3_000, 3_000], 30);
    harness.play(5);
    harness.device.settle();
    harness.control.cancel();
    harness.device.settle();
    on.store(true, Ordering::SeqCst);
    // The cancelled one had five more written, as five played.
    speak(&mut harness, 3, &[4_000], 45);
    harness.play(10);
    harness.device.settle();
    let expected = [[level(2_000); 10], [level(4_000); 10]].concat();
    assert_frames(&tapped.0.lock().unwrap(), &expected);
}

/// Plays speech with a mark and a sound in it while an earcon plays, then
/// speech cut by a cancel, then speech paused and resumed, utterances
/// numbered from `first`.
fn exercise(harness: &mut Harness, first: u64) {
    let trace = harness.register(first);
    let _ = harness.write(first, 10);
    harness.lane.mark(utterance(first), SpeechMark(1));
    harness
        .lane
        .sound(utterance(first), &sound(5, 2_000), 1.0)
        .expect("the sound converts");
    let _ = harness.write(first, 10);
    harness.lane.finish(utterance(first));
    harness
        .earcons
        .play(&sound(3, 3_000), 1.0)
        .expect("the earcon converts");
    harness.play(20);
    assert_eq!(harness.next(), started(first, trace));
    assert!(matches!(
        harness.next(),
        PlaybackEvent::Mark {
            mark: SpeechMark(1),
            ..
        }
    ));
    assert_eq!(
        harness.next(),
        ended(first, trace, UtteranceEnding::Completed)
    );

    let cut = harness.speak(first + 1, 30);
    harness.play(5);
    assert_eq!(harness.next(), started(first + 1, cut));
    harness.control.cancel();
    assert_eq!(
        harness.next(),
        ended(first + 1, cut, UtteranceEnding::Cancelled)
    );

    let held = harness.speak(first + 2, 20);
    harness.play(3);
    assert_eq!(harness.next(), started(first + 2, held));
    harness.control.pause(true);
    harness.device.settle();
    harness.control.pause(false);
    harness.play(17);
    assert_eq!(
        harness.next(),
        ended(first + 2, held, UtteranceEnding::Completed)
    );
}

/// The audio thread allocates and frees nothing once the device is open:
/// after a warm-up
/// that plays everything once, 200 more passes that play speech with marks,
/// a sound in an utterance, an earcon, a cancel, a pause and a resume, first
/// with no sound file and then recorded to one that starts and stops meanwhile,
/// add no allocation and no free on it.
#[test]
fn the_audio_thread_allocates_and_frees_nothing_while_it_plays() {
    let scratch = verbatim_test_temp::TempFolder::new("audio-mixer-allocates-nothing");
    let mut harness = harness_on(ManualDevice::reserved(1 << 16), None);

    exercise(&mut harness, 1);
    while harness.device.waits() < 20 {
        harness.device.settle();
    }
    harness.device.settle();
    let before = harness.device.allocations();
    let from = harness.device.waits();

    let path = scratch.join("speech.wav");
    exercise(&mut harness, 10);
    harness.sound.start(path.clone());
    exercise(&mut harness, 20);
    let (closed, told) = std::sync::mpsc::channel();
    let answer = move |why| closed.send(why).expect("the test waits");
    harness.sound.stop(Box::new(answer));
    assert_eq!(told.recv_timeout(WAIT), Ok(Ok(())));
    exercise(&mut harness, 30);
    while harness.device.waits() < from + 200 {
        harness.device.settle();
    }
    assert_eq!(harness.device.allocations(), before);
    let written = std::fs::read(path).expect("the sound file");
    assert!(
        written[60..].iter().any(|byte| *byte != 0),
        "it holds sound"
    );

    drop(harness);
}

/// While the run is recorded, the device's opening is written as a
/// `device` line, and each pass that wrote frames as a `pass` line whose
/// frames add up to what the device was given, numbered in turn.
#[test]
fn the_devices_opening_and_each_pass_that_wrote_are_recorded() {
    let memory = verbatim_recording::memory::Memory::start(verbatim_recording::ids::LogId::Core {
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
    })
    .unwrap();
    let mut harness = harness_recorded(ManualDevice::default(), None, Some(memory.recorder));
    let trace = harness.speak(1, 20);
    harness.play(20);
    assert_eq!(harness.next(), started(1, trace));
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Completed));
    let written = harness.device.written().len();
    drop(harness);
    let lines = memory.written().unwrap();
    let (first, passes) = lines.split_first().expect("a line");
    assert_eq!(
        first,
        &(
            "device",
            r#"{"what":"playing","item":{"at":7,"state":{"buffer":10,"channels":1,"rate":1000}}}"#
                .to_owned()
        )
    );
    let mut frames = 0;
    for (number, (kind, content)) in passes.iter().enumerate() {
        assert_eq!(*kind, "pass", "{content}");
        let pass: serde_json::Value = serde_json::from_str(content).unwrap();
        assert_eq!(pass["n"], number + 1, "{content}");
        assert_eq!(pass["at"], 7, "{content}");
        assert_ne!(pass["frames"], 0, "{content}");
        frames += pass["frames"].as_u64().unwrap();
    }
    assert_eq!(frames, u64::try_from(written).unwrap());
}

/// Passes that report nothing, as in the midst of an utterance, wake no one,
/// and are in the log once they are asked for.
#[test]
fn the_passes_so_far_are_written_when_asked_for() {
    let memory = verbatim_recording::memory::Memory::start(verbatim_recording::ids::LogId::Core {
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
    })
    .unwrap();
    let mut harness = harness_recorded(ManualDevice::default(), None, Some(memory.recorder));
    let trace = harness.speak(1, 20);
    harness.play(1);
    assert_eq!(harness.next(), started(1, trace));
    harness.play(8);
    harness.device.settle();
    let written = harness.device.written().len();
    assert!(harness.passes.as_ref().unwrap().written(WAIT));
    let frames = |content: &String| {
        let pass: serde_json::Value = serde_json::from_str(content).unwrap();
        pass["frames"].as_u64().unwrap_or(0)
    };
    let recorded: u64 = memory
        .written()
        .unwrap()
        .iter()
        .map(|(_, content)| frames(content))
        .sum();
    assert_eq!(recorded, u64::try_from(written).unwrap());

    // One whose mixer has ended is answered at once.
    let passes = harness.passes.take().unwrap();
    drop(harness);
    assert!(passes.written(WAIT));
}
