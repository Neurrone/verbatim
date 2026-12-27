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
    clippy::unwrap_used,
    clippy::wildcard_enum_match_arm
)]

mod absent;
mod allocations;
mod awake;
mod choice;
mod chosen;
mod devices;
mod followed;
mod parts;
mod rig;
mod sounds;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use verbatim_audio::AudioTap;

use rig::{
    Harness, ManualDevice, WAIT, clockless, finished, harness_awake, harness_on, harness_recorded,
    marked, part, started,
};
use sounds::{assert_frames, level, sound};

/// Collects what the tap is given, and wakes whoever waits on the
/// condition variable each time it is given more, while its flag is on.
struct Collected(Arc<(Mutex<Vec<f32>>, Condvar)>, Arc<AtomicBool>);

impl AudioTap for Collected {
    fn on(&self) -> bool {
        self.1.load(Ordering::SeqCst)
    }

    fn played(&mut self, samples: &[f32]) {
        let (frames, fed) = &*self.0;
        frames.lock().unwrap().extend_from_slice(samples);
        fed.notify_all();
    }
}

#[test]
fn the_tap_gets_exactly_what_played_and_never_what_was_cut_off() {
    let tapped = Arc::new((Mutex::new(Vec::new()), Condvar::new()));
    let mut harness = harness_on(
        clockless(),
        Some(Box::new(Collected(
            Arc::clone(&tapped),
            Arc::new(AtomicBool::new(true)),
        ))),
    );
    harness.say(1, 20);
    harness.play(5);
    assert_eq!(harness.next(), started(1));
    harness.control.lowest(part(2));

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
/// it was off, which a cut may take back from the device before it plays.
#[test]
fn a_tap_turned_on_gets_what_is_written_from_then_on() {
    let tapped = Arc::new((Mutex::new(Vec::new()), Condvar::new()));
    let on = Arc::new(AtomicBool::new(false));
    let tap = Collected(Arc::clone(&tapped), Arc::clone(&on));
    let mut harness = harness_on(clockless(), Some(Box::new(tap)));
    let speak = |harness: &mut Harness, id: u32, levels: &[i16], written: usize| {
        harness.register(id);
        for &value in levels {
            harness.audio(id, 10, value);
        }
        harness.finish(id);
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
    harness.control.lowest(part(3));
    harness.device.settle();
    on.store(true, Ordering::SeqCst);
    // The one cut had five more written, as five played.
    speak(&mut harness, 3, &[4_000], 45);
    harness.play(10);
    harness.device.settle();
    let expected = [[level(2_000); 10], [level(4_000); 10]].concat();
    assert_frames(&tapped.0.lock().unwrap(), &expected);
}

/// Plays speech with a mark and a sound in it while an earcon plays, then
/// speech cut, then speech paused and resumed, parts
/// numbered from `first`.
fn exercise(harness: &mut Harness, first: u32) {
    harness.register(first);
    harness.audio(first, 10, 1_000);
    harness.mark(first, 1);
    let placed = harness.lane.sound(part(first), &sound(5, 2_000), 1.0);
    placed.expect("the sound converts");
    harness.audio(first, 10, 1_000);
    harness.finish(first);
    harness.play_sound(1, &sound(3, 3_000), 1.0);
    harness.play(20);
    let told = [harness.next(), harness.next(), harness.next()];
    assert_eq!(told, [started(first), marked(first, 1), finished(first)]);

    harness.speak(first + 1, 30, 1_000);
    harness.play(5);
    assert_eq!(harness.next(), started(first + 1));
    harness.control.lowest(part(first + 2));
    assert_eq!(harness.next(), rig::room(first + 1));

    harness.say(first + 2, 20);
    harness.play(3);
    assert_eq!(harness.next(), started(first + 2));
    harness.control.pause(true);
    harness.device.settle();
    harness.control.pause(false);
    harness.play(17);
    assert_eq!(harness.next(), finished(first + 2));
}

/// The audio thread allocates and frees nothing once the device is open:
/// after a warm-up
/// that plays everything once, 200 more passes that play speech with marks,
/// a sound in a part, an earcon, a cut, a pause and a resume, first
/// with no sound file and then recorded to one that starts and stops meanwhile,
/// add no allocation and no free on it.
#[test]
fn the_audio_thread_allocates_and_frees_nothing_while_it_plays() {
    for awake in [Duration::ZERO, Duration::from_hours(1)] {
        plays_with_no_allocation(awake);
    }
}

/// A device kept awake for `awake` is played with no allocation or free on the
/// audio thread.
fn plays_with_no_allocation(awake: Duration) {
    let scratch = verbatim_test_temp::TempFolder::new("audio-mixer-allocates-nothing");
    let device = ManualDevice {
        clockless: true,
        ..ManualDevice::reserved(1 << 16)
    };
    let mut harness = harness_awake(device, awake);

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
    let mut harness = harness_recorded(clockless(), None, Some(memory.recorder));
    harness.say(1, 20);
    harness.play(20);
    assert_eq!(harness.next(), started(1));
    assert_eq!(harness.next(), finished(1));
    let written = harness.device.written().len();
    drop(harness);
    let lines = memory.written().unwrap();
    let (first, passes) = lines.split_first().expect("a line");
    assert_eq!(
        first,
        &(
            "device",
            r#"{"what":"opened","item":{"at":7,"state":{"buffer":10,"on":"the default device"}}}"#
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
        assert_eq!(pass["loudest"], 1_000, "as the part's samples: {content}");
        frames += pass["frames"].as_u64().unwrap();
    }
    assert_eq!(frames, u64::try_from(written).unwrap());
}

/// Passes that report nothing, as in the midst of a part, wake no one,
/// and are in the log once they are asked for.
#[test]
fn the_passes_so_far_are_written_when_asked_for() {
    let memory = verbatim_recording::memory::Memory::start(verbatim_recording::ids::LogId::Core {
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
    })
    .unwrap();
    let mut harness = harness_recorded(clockless(), None, Some(memory.recorder));
    harness.say(1, 20);
    harness.play(1);
    assert_eq!(harness.next(), started(1));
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
