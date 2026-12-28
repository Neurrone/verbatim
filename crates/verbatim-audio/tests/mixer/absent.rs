//! A device that goes, comes back, changes or cannot be opened: the sequences of
//! `books/dev/src/explanation/design/audio-device.md`, "Sequences a change must
//! not break", with its opens counted, and again paused. What wakes a stream that is to be opened again is in
//! `mixer/recover.rs`.

use std::sync::atomic::Ordering;

use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;

use crate::rig::{
    Harness, ManualDevice, SPOKEN, clockless, finished, harness, harness_on, harness_recorded,
    lost, marked, no_device, part, room, started,
};
use crate::sounds::sound;

/// Twenty frames of part 1, a mark at their end, of which four have played.
fn four_of_twenty_played() -> Harness {
    let mut harness = harness();
    harness.register(1);
    harness.audio(1, 20, 1_000);
    harness.mark(1, 1);
    harness.finish(1);
    harness.play(4);
    assert_eq!(harness.next(), started(1));
    harness.device.settle();
    harness
}

/// The rest of [`four_of_twenty_played`] is heard, its mark once it has been, on
/// the stream that `opens` opens came to.
fn goes_on_where_it_stopped(harness: &mut Harness, before: usize, opens: u32) {
    harness.play(15);
    harness.nothing_more();
    harness.play(1);
    assert_eq!(
        [harness.next(), harness.next()],
        [marked(1, 1), finished(1)]
    );
    harness.nothing_more();
    assert_eq!(harness.device.written().len(), before + 16);
    assert_eq!(harness.device.opens(), opens);
}

/// Headphones unplugged as a line is read, Windows having named the speakers by the
/// time the mixer finds the failure: it goes on in them from where it stopped. A
/// default named later, while the mixer waits, is `mixer/recover.rs`'s, since here
/// the wait could end first.
#[test]
fn speech_goes_on_where_it_stopped_once_the_next_default_is_named() {
    let mut harness = four_of_twenty_played();
    let before = harness.device.written().len();
    let device = harness.device.clone();
    device.between_passes(|_| {
        device.fail.store(true, Ordering::SeqCst);
        device.in_use().default_changed();
    });
    device.wait_opened(2, "it is opened on the change");
    goes_on_where_it_stopped(&mut harness, before, 2);
}

/// The format changed in place: Windows names no other default, and the device is
/// opened again once it is due.
#[test]
fn speech_goes_on_where_it_stopped_once_the_reopen_is_due() {
    let mut harness = four_of_twenty_played();
    let before = harness.device.written().len();
    harness.device.unplug();
    harness.device.wait_opened(2, "it is opened once it is due");
    goes_on_where_it_stopped(&mut harness, before, 2);
}

/// The default changed while the old device is still there: it goes on in the new.
#[test]
fn speech_goes_on_in_a_new_default_at_once() {
    let mut harness = four_of_twenty_played();
    let before = harness.device.written().len();
    harness.device.change_default();
    harness.device.wait_opened(2, "it is opened on the change");
    goes_on_where_it_stopped(&mut harness, before, 2);
}

/// Idle, neither a new default nor a stream that failed is answered until
/// something is said, which is heard whole after one open.
#[test]
fn nothing_is_opened_while_idle() {
    let mut harness = harness();
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 0, "nothing has been said");
    harness.is_heard(1);
    assert_eq!(harness.device.opens(), 1);
    harness.device.change_default();
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 1, "the default changed");
    harness.is_heard(2);
    assert_eq!(harness.device.opens(), 2);
    harness.device.unplug();
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 2, "the stream failed");
    harness.is_heard(3);
    assert_eq!(harness.device.opens(), 3);
}

/// The only device goes in say-all, and one comes back later: what was held is
/// lost, its mark not told, though the rest of it comes; what is said with none is
/// lost too, after one open; and what is said once one is back is heard, with
/// nothing of what was lost.
#[test]
fn a_device_lost_for_good_fails_what_was_playing_and_none_of_it_is_heard_later() {
    let mut harness = harness();
    harness.register(1);
    harness.audio(1, 7, 1_000);
    harness.mark(1, 1);
    harness.audio(1, 13, 1_000);
    harness.play(4);
    assert_eq!(harness.next(), started(1));
    harness.device.settle();
    harness.device.refuse_opens(2);
    harness.device.unplug();
    assert_eq!(harness.next(), lost(1));
    assert_eq!(harness.device.opens(), 2);

    // Nothing more of it is an open's reason.
    harness.audio(1, 200, 1_000);
    harness.mark(1, 2);
    harness.finish(1);
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 2);

    harness.say(2, 10);
    assert_eq!(harness.next(), lost(2));
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 3);
    harness.is_heard(3);
    assert_eq!(harness.device.opens(), 4);
}

/// What a lost device held ends though the default changed while the open that
/// fails ran, and none of it is heard on the stream the next words open.
#[test]
fn what_a_lost_device_held_is_not_heard_on_one_opened_after() {
    let mut harness = four_of_twenty_played();
    harness.device.hold_open();
    harness.device.refuse_opens(1);
    harness.device.unplug();
    harness.device.wait_opened(2, "it is opened again");
    harness.device.change_default();
    harness.device.let_open();
    assert_eq!(harness.next(), lost(1));
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 2);
    harness.is_heard(2);
    assert_eq!(harness.device.opens(), 3);
}

/// With no device at the start each thing said is lost, after one open: a
/// part, one with nothing to write, and a sound, which is told as ended. What
/// is said once a device can be opened is heard.
#[test]
fn with_no_device_at_the_start_everything_fails_until_one_arrives() {
    let mut harness = harness();
    harness.device.refuse_opens(3);
    harness.say(1, 10);
    assert_eq!(harness.next(), lost(1));
    harness.nothing_more();
    harness.register(2);
    harness.mark(2, 1);
    harness.finish(2);
    assert_eq!(harness.next(), lost(2));
    harness.nothing_more();
    harness.play_sound(100, &sound(4, 2_000), 1.0);
    harness.sound_ends(100, no_device());
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 3);
    harness.is_heard(3);
    assert_eq!(harness.device.opens(), 4);
}

/// More parts than a source tracks, given at once with no device, are all lost
/// after one open, each room given back once: what stands in the lane goes with
/// what is held.
#[test]
fn many_parts_taken_at_once_with_no_device_are_all_lost() {
    let device = ManualDevice {
        clockless: true,
        ..ManualDevice::held_opening()
    };
    device.refuse_opens(1);
    let mut harness = harness_on(device, None);
    for number in 1..=100 {
        harness.register(number);
        harness.end(number);
    }
    harness.device.wait_opened(1, "the open begins");
    harness.device.let_open();
    let mut rooms = Vec::new();
    loop {
        let told = harness.next();
        if told == lost(100) {
            break;
        }
        if matches!(told, verbatim_audio::Played::Room(_)) {
            rooms.push(told);
        }
    }
    harness.nothing_more();
    assert_eq!(rooms, (1..=100).map(room).collect::<Vec<_>>());
    assert_eq!(harness.device.opens(), 1);
}

/// Paused, a stream that fails, or a new default, opens nothing and loses nothing;
/// at the resume one stream is opened, and speech goes on where it stopped.
#[test]
fn a_pause_keeps_its_speech_through_a_loss_and_a_change() {
    for change in [false, true] {
        let mut harness = four_of_twenty_played();
        let before = harness.device.written().len();
        harness.control.pause(true);
        harness.device.settle();
        harness.device.unplug();
        if change {
            harness.device.change_default();
        }
        harness.nothing_more();
        assert_eq!(harness.device.opens(), 1, "paused");
        harness.control.pause(false);
        goes_on_where_it_stopped(&mut harness, before, 2);
    }
}

/// A sound during a pause opens a stream for itself, whose failure loses the sound
/// and leaves the paused speech, still paused. The resume tries once, and loses the
/// speech if that open fails; a cut after it tells nothing twice.
#[test]
fn a_loss_during_a_pause_leaves_the_paused_speech_to_its_resume() {
    let mut harness = four_of_twenty_played();
    let before = harness.device.written().len();
    harness.control.pause(true);
    harness.device.settle();
    harness.device.unplug();
    harness.device.refuse_opens(2);
    harness.play_sound(100, &sound(4, 2_000), 1.0);
    harness.sound_ends(100, no_device());
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 2);
    harness.control.pause(false);
    assert_eq!(harness.next(), lost(1));
    harness.control.lowest(part(2));
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 3);
    assert_eq!(harness.device.written(), vec![SPOKEN; before]);
}

/// Each stream opened, closed or not opened is a `device` line, once, with its
/// reason.
#[test]
fn each_change_of_the_devices_state_is_recorded_once_with_its_reason() {
    let memory = Memory::start(LogId::Core {
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
    })
    .unwrap();
    let mut harness = harness_recorded(clockless(), None, Some(memory.recorder));
    harness.is_heard(1);
    harness.device.change_default();
    harness.device.refuse_opens(1);
    harness.say(2, 10);
    assert_eq!(harness.next(), lost(2));
    harness.device.fail_write.store(true, Ordering::SeqCst);
    harness.say(3, 10);
    assert_eq!(harness.next(), lost(3));
    drop(harness);
    let lines: Vec<String> = memory
        .written()
        .unwrap()
        .into_iter()
        .filter(|(kind, _)| *kind == "device")
        .map(|(_, content)| content)
        .collect();
    let opened =
        r#"{"what":"opened","item":{"at":7,"state":{"buffer":10,"on":"the default device"}}}"#;
    assert_eq!(
        lines,
        [
            opened,
            r#"{"what":"closed","item":{"at":7,"state":{"why":"another output device is to be played on"}}}"#,
            r#"{"what":"open failed","item":{"at":7,"state":{"why":"audio device error: no render device"}}}"#,
            opened,
            r#"{"what":"closed unplayed","item":{"at":7,"state":{"why":"audio device error: the device was invalidated"}}}"#,
        ]
    );
}
