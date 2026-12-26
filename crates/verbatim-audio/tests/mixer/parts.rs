//! The speech reducer's parts: played in order, dropped from the middle, cut,
//! held and lost, each room asked back given back once.

use std::sync::atomic::Ordering;
use std::time::Duration;

use verbatim_audio::{ClockReading, NotPushed, Played, RING, RoomNumber};
use verbatim_model::SpeechMark;

use crate::rig::{
    ManualDevice, PCM, SPOKEN, Told, WAIT, finished, frames, harness, harness_on, lost, marked,
    no_device, part, room, samples, started,
};
use crate::sounds::{assert_frames, level, sound};

/// A part's start, mark, end and rooms are told in the order they play, and a
/// room asked amid its audio comes back before its end.
#[test]
fn parts_play_in_order_and_each_room_comes_back_once_all_before_it_has_played() {
    let mut parts = harness();
    parts.lane.register(part(1)).unwrap();
    parts.audio(1, 15, 1_000);
    parts.lane.mark(part(1), SpeechMark(4)).unwrap();
    parts.lane.room(RoomNumber(9)).unwrap();
    parts.audio(1, 15, 1_000);
    parts.end(1);
    parts.speak(2, 12, 2_000);

    let told = parts.play_until(room(2));
    let expected = [
        started(1),
        marked(1, 4),
        room(9),
        finished(1),
        room(1),
        started(2),
        finished(2),
        room(2),
    ];
    assert_eq!(told, expected);
    let written = [frames(30, 1_000), frames(12, 2_000)].concat();
    assert_frames(&parts.device.written(), &written);
    parts.nothing_more();
}

/// A device with a clock tells when it passed a part's first frame.
#[test]
fn a_part_is_heard_once_the_devices_clock_has_passed_its_start() {
    let device = ManualDevice::default();
    *device.clock.lock().unwrap() = Some(ClockReading {
        frames: 5,
        age: Duration::ZERO,
    });
    let mut parts = harness_on(device, None);
    parts.speak(1, 30, 1_000);
    parts.device.wait_written(10, "the part starts");
    parts.device.play(5);
    let generation = part(1);
    let (at, clocked) = ((), true);
    assert_eq!(
        parts.next(),
        Played::Started {
            generation,
            at,
            clocked
        }
    );
    let at = Some(());
    assert_eq!(parts.next(), Played::Heard { generation, at });
}

/// What is dropped from the middle, not yet given to the device, goes with its
/// room given back at once; what plays in front is not touched, and what comes
/// after it follows that.
#[test]
fn a_range_dropped_from_the_middle_leaves_what_plays_in_front_untouched() {
    let mut parts = harness();
    parts.speak(1, 30, 1_000);
    parts.device.wait_written(10, "the first part starts");
    parts.speak(2, 20, 2_000);
    parts.lane.register(part(3)).unwrap();
    parts.audio(3, 20, 3_000);
    parts.lane.mark(part(3), SpeechMark(1)).unwrap();
    parts.device.settle();

    parts.control.dropped(&(part(2)..part(4)));
    parts.lane.room(RoomNumber(3)).unwrap();
    parts.speak(4, 10, 4_000);
    assert_eq!((parts.next(), parts.next()), (room(2), room(3)));

    let told = parts.play_until(room(4));
    let expected = [
        started(1),
        finished(1),
        room(1),
        started(4),
        finished(4),
        room(4),
    ];
    assert_eq!(told, expected);
    let written = [frames(30, 1_000), frames(10, 4_000)].concat();
    assert_frames(&parts.device.written(), &written);
}

/// The device's queue is taken back where it holds some of what is dropped,
/// and the part in front is given to it again from where it had played.
#[test]
fn a_dropped_part_the_device_holds_is_taken_back_from_it() {
    let mut parts = harness();
    let before = parts.hold();
    parts.speak(1, 5, 1_000);
    parts.speak(2, 20, 2_000);
    parts.device.release();
    parts
        .device
        .wait_written(10, "both parts are with the device");
    parts.device.settle();
    assert!(parts.device.waits() > before);
    let stops = parts.stops();

    parts.control.dropped(&(part(2)..part(3)));
    assert_eq!(parts.next(), room(2));
    parts.device.settle();
    assert_eq!(parts.stops(), stops + 1);
    let written = [frames(5, 1_000), frames(5, 2_000), frames(5, 1_000)].concat();
    assert_frames(&parts.device.written(), &written);
    assert_eq!(
        parts.play_until(room(1)),
        [started(1), finished(1), room(1)]
    );
}

/// A cut empties a full ring in one pass, whatever the source has room for,
/// gives each room back once, and neither allocates nor frees, the last of a
/// dropped sound's memory included; what is said next plays.
#[test]
fn a_full_ring_that_is_cut_is_emptied_in_one_pass() {
    let device = ManualDevice {
        clockless: true,
        ..ManualDevice::reserved(1 << 10)
    };
    let mut parts = harness_on(device, None);
    let waits = parts.hold();
    let allocations = parts.device.allocations();
    parts.lane.register(part(1)).unwrap();
    // With the sound, less than the half of the outbound ring that has the
    // delivery thread wake this one.
    let pairs = RING / 2 - 2;
    for number in 0..pairs {
        parts.audio(1, 10, 1_000);
        parts.lane.room(RoomNumber(u64::from(number))).unwrap();
    }
    parts.lane.sound(part(1), &sound(3, 3_000), 1.0).unwrap();
    parts.lane.mark(part(1), SpeechMark(1)).unwrap();
    parts.lane.mark(part(1), SpeechMark(2)).unwrap();
    parts.control.lowest(part(2));
    parts.device.release();
    let back: Vec<Told> = (0..pairs).map(|_| parts.next()).collect();
    assert_eq!(back, (0..pairs).map(room).collect::<Vec<_>>());
    parts.device.wait_failed(waits + 1);
    assert_eq!(parts.device.waits(), waits + 1, "one pass took it all");
    assert_eq!(parts.device.allocations(), allocations);

    parts.speak(2, 10, 2_000);
    assert!(parts.play_until(finished(2)).contains(&started(2)));
    assert_frames(&parts.device.written(), &frames(10, 2_000));
}

/// A pause holds what plays, and one ended together with a stop lets nothing
/// of what was stopped be heard.
#[test]
fn a_pause_ended_with_a_stop_plays_nothing_of_what_it_held() {
    let mut parts = harness();
    parts.speak(1, 40, 1_000);
    parts.device.wait_written(10, "the part starts");
    parts.control.pause(true);
    parts.device.settle();
    let held = parts.device.written().len();
    parts.device.play(10);
    parts.device.settle();
    assert_eq!(parts.device.written().len(), held, "held where it is");

    parts.hold();
    parts.control.lowest(part(2));
    parts.control.pause(false);
    parts.speak(2, 10, 2_000);
    parts.device.release();
    parts.play_until(room(2));
    assert_frames(&parts.device.written()[held..], &frames(10, 2_000));
}

/// An open that fails loses every part given till then, and what comes later of
/// them, at one open; each room comes back, and the next part tries again.
#[test]
fn an_open_that_fails_loses_all_given_and_the_next_part_tries_again() {
    let device = ManualDevice {
        clockless: true,
        ..ManualDevice::held_opening()
    };
    device.refuse_opens(1);
    let mut parts = harness_on(device, None);
    parts.speak(1, 10, 1_000);
    parts
        .device
        .wait_opened(1, "a stream is opened for the part");
    // Given while the open runs, the last not whole.
    parts.speak(2, 10, 1_000);
    parts.lane.register(part(3)).unwrap();
    parts.audio(3, 10, 1_000);
    parts.device.let_open();
    let told = [parts.next(), parts.next(), parts.next()];
    assert_eq!(told, [room(1), room(2), lost(3)]);

    parts.audio(3, 10, 1_000);
    parts.end(3);
    assert_eq!(parts.next(), room(3));
    parts.nothing_more();
    assert_eq!(parts.device.opens(), 1);

    parts.speak(4, 10, 4_000);
    assert_eq!(
        parts.play_until(room(4)),
        [started(4), finished(4), room(4)]
    );
    assert_eq!(parts.device.opens(), 2);
    assert_frames(&parts.device.written(), &frames(10, 4_000));
}

/// A stream that fails before it has played any of a part was that part's one
/// try: the part is lost, and the next opens once for itself.
#[test]
fn a_stream_that_fails_before_it_has_played_is_opened_once_for_each_part() {
    let mut parts = harness();
    for id in 1..=3 {
        parts.device.fail_write.store(true, Ordering::SeqCst);
        // Held, since a stream that failed before the room was asked back
        // would have the loss told first.
        parts.device.hold_open();
        parts.speak(id, 10, 1_000);
        parts.device.let_open();
        assert_eq!([parts.next(), parts.next()], [room(id), lost(id)]);
        parts.nothing_more();
        assert_eq!(parts.device.opens(), id);
    }
    parts.speak(4, 10, 4_000);
    let told = parts.play_until(room(4));
    assert_eq!(told, [started(4), finished(4), room(4)]);
}

/// What is paused is kept through an open that fails for a sound, and plays
/// once resumed.
#[test]
fn paused_parts_are_kept_through_a_failed_open() {
    let mut parts = harness();
    parts.device.refuse_opens(1);
    parts.control.pause(true);
    parts.speak(1, 10, 1_000);
    parts.nothing_more();
    assert_eq!(parts.device.opens(), 0);
    parts.play_sound(7, &sound(5, 3_000), 1.0);
    parts.sound_ends(7, no_device());
    parts.nothing_more();

    parts.control.pause(false);
    assert_eq!(
        parts.play_until(room(1)),
        [started(1), finished(1), room(1)]
    );
    assert_eq!(parts.device.opens(), 2);
}

/// A stream that fails as it plays is followed by one more, on which the parts
/// go on from where they stopped, with nothing lost.
#[test]
fn parts_go_on_where_they_stopped_on_the_stream_after_one_that_failed() {
    let mut parts = harness();
    parts.speak(1, 30, 1_000);
    parts.device.wait_written(10, "the part starts");
    parts.device.play(4);
    assert_eq!(parts.next(), started(1));
    parts.device.settle();
    parts.device.between_passes(|_| {
        parts.device.fail.store(true, Ordering::SeqCst);
        parts.device.changed.store(true, Ordering::SeqCst);
    });
    let told = parts.play_until(room(1));
    assert_eq!(told, [finished(1), room(1)]);
    assert_eq!(parts.device.opens(), 2);
}

/// A sound that plays, and one still to come, go with their part.
#[test]
fn a_dropped_parts_sounds_are_not_heard() {
    let mut parts = harness();
    parts.lane.register(part(1)).unwrap();
    for _ in 0..2 {
        let sound = sound(40, 1_000);
        parts.lane.sound(part(1), &sound, 1.0).unwrap();
        parts.audio(1, 20, 1_000);
    }
    parts.end(1);
    parts.device.wait_written(10, "the part starts");
    parts.device.settle();
    let cut = parts.device.written().len();
    parts.control.lowest(part(2));
    assert_eq!(parts.next(), room(1));
    parts.speak(2, 10, 2_000);
    parts.play_until(room(2));
    parts.device.play(10);
    parts.device.settle();
    assert_frames(&parts.device.written()[cut..], &frames(10, 2_000));
}

/// A room is not given back before all in front of it has played.
#[test]
fn a_room_waits_for_the_audio_before_it() {
    let mut parts = harness();
    parts.lane.register(part(1)).unwrap();
    parts.audio(1, 15, 1_000);
    parts.lane.room(RoomNumber(9)).unwrap();
    parts.end(1);
    parts.device.wait_written(10, "the part starts");
    parts.device.settle();
    parts.device.play(10);
    assert_eq!(parts.next(), started(1));
    parts.nothing_more();
    assert_eq!(parts.play_until(room(1)), [room(9), finished(1), room(1)]);
}

/// What stands live behind a dropped part moves up, its mark and its sound with
/// it: the audio thread may have taken it before it saw the range.
#[test]
fn what_stands_behind_a_dropped_part_moves_up_with_its_mark_and_sound() {
    let mut parts = harness();
    parts.speak(1, 20, 1_000);
    parts.device.wait_written(10, "the first part starts");
    parts.speak(2, 20, 2_000);
    parts.lane.register(part(3)).unwrap();
    parts.audio(3, 10, 3_000);
    parts.lane.mark(part(3), SpeechMark(1)).unwrap();
    parts.lane.sound(part(3), &sound(5, 500), 1.0).unwrap();
    parts.audio(3, 10, 3_000);
    parts.end(3);
    parts.device.settle();
    parts.control.dropped(&(part(2)..part(3)));
    assert_eq!(parts.next(), room(2));
    let expected = [
        started(1),
        finished(1),
        room(1),
        started(3),
        marked(3, 1),
        finished(3),
        room(3),
    ];
    assert_eq!(parts.play_until(room(3)), expected);
    let both = vec![level(3_000) + level(500); 5];
    let written = [frames(20, 1_000), frames(10, 3_000), both, frames(5, 3_000)].concat();
    assert_frames(&parts.device.written(), &written);
}

/// While paused, no pass follows by itself, so the one that sees a drop gives
/// back every room of it, though the part held fills the source and the
/// dropped one still stands in the ring.
#[test]
fn a_drop_while_paused_gives_every_room_back_at_once() {
    let mut parts = harness();
    parts.control.pause(true);
    parts.speak(1, 90, 1_000);
    parts.lane.register(part(2)).unwrap();
    parts.audio(2, 40, 2_000);
    parts.hold();
    parts.control.dropped(&(part(2)..part(3)));
    parts.lane.room(RoomNumber(2)).unwrap();
    parts.device.release();
    assert_eq!(parts.next(), room(2));
    parts.nothing_more();
}

/// The ring holds as many records as it says, and refuses the next without
/// waiting.
#[test]
fn a_full_ring_refuses_the_next_record() {
    let mut parts = harness();
    parts.hold();
    parts.lane.register(part(1)).unwrap();
    for _ in 1..RING {
        parts.lane.mark(part(1), SpeechMark(1)).unwrap();
    }
    let refused = parts.lane.mark(part(1), SpeechMark(1));
    assert_eq!(refused, Err(NotPushed::Full));
    parts.device.release();
}

/// A part is told as finished with its last frame, and its mark as reached with
/// the frame before it, neither a frame sooner.
#[test]
fn a_mark_and_the_end_are_told_only_once_the_frame_before_them_has_played() {
    let mut parts = harness();
    parts.register(1);
    parts.audio(1, 7, 1_000);
    parts.mark(1, 42);
    parts.audio(1, 13, 1_000);
    parts.finish(1);
    parts.nothing_more();

    parts.play(1);
    assert_eq!(parts.next(), started(1));
    parts.play(5);
    parts.nothing_more();
    parts.play(1);
    assert_eq!(parts.next(), marked(1, 42));
    parts.play(12);
    parts.nothing_more();
    parts.play(1);
    assert_eq!(parts.next(), finished(1));
}

#[test]
fn a_part_without_audio_finishes_once_the_audio_before_it_has_played() {
    let mut parts = harness();
    parts.say(1, 10);
    parts.register(2);
    parts.finish(2);

    parts.play(1);
    assert_eq!(parts.next(), started(1));
    parts.play(8);
    parts.nothing_more();
    parts.play(1);
    assert_eq!([parts.next(), parts.next()], [finished(1), finished(2)]);
}

/// A cut drops all that is unheard, what the device holds and what is still to
/// come of it among them, and spares what follows.
#[test]
fn a_cut_drops_all_that_is_unheard_and_spares_what_follows() {
    let mut parts = harness();
    parts.say(1, 20);
    parts.register(2);
    parts.play(5);
    assert_eq!(parts.next(), started(1));
    // Five frames played, and the mixer filled the device's queue again.
    parts.device.settle();
    assert_eq!(parts.device.written(), [SPOKEN; 15]);

    parts.control.lowest(part(3));
    parts.audio(2, 5, 1_000);
    parts.finish(2);
    parts.speak(3, 4, 2_000);
    parts.device.settle();
    parts.play(4);
    let told = [parts.next(), parts.next(), parts.next()];
    assert_eq!(told, [started(3), finished(3), room(3)]);
    parts.nothing_more();
    let written = [frames(15, 1_000), frames(4, 2_000)].concat();
    assert_frames(&parts.device.written(), &written);
}

/// The controls are read before the lane, so a part cut and then finished, both
/// taken by one pass, is not told as finished.
#[test]
fn an_empty_part_finished_after_a_cut_in_one_pass_is_not_told_as_finished() {
    let mut parts = harness();
    parts.hold();
    parts.register(1);
    parts.control.lowest(part(2));
    parts.end(1);
    parts.device.release();
    assert_eq!(parts.next(), room(1));
    parts.nothing_more();
}

/// A finished part shorter than the start's 10 ms starts the device
/// though the next is still being written, taken in the same pass: the
/// hold waits only on audio whose part is unfinished.
#[test]
fn a_short_finished_part_starts_the_device_though_the_next_is_still_written() {
    let mut parts = harness();
    parts.hold();
    parts.say(1, 3);
    parts.register(2);
    parts.audio(2, 2, 1_000);
    parts.device.release();
    parts.play(1);
    assert_eq!(parts.next(), started(1));
    parts.play(2);
    assert_eq!(parts.next(), finished(1));
}

/// A drop that takes the device's queue back rewinds every source to what
/// played: parts on the first source, queued and not played, are written again
/// after a drop on a later one.
#[test]
fn a_drop_on_a_later_source_rewinds_an_earlier_one() {
    let mut parts = harness();
    parts.hold();
    parts.say(1, 10);
    parts.probe.lane.register(part(1)).unwrap();
    let probed = parts.probe.lane.frames(part(1), PCM, &samples(10, 2_000));
    probed.unwrap();
    parts.device.release();
    parts.play(4);
    assert_eq!(parts.next(), started(1));
    parts.device.settle();
    let both = vec![level(1_000) + level(2_000); 10];
    assert_frames(&parts.device.written(), &both);

    parts.probe.control.lowest(part(2));
    parts.device.wait_written(16, "the parts are written again");
    parts.play(6);
    assert_eq!(parts.next(), finished(1));
    parts.nothing_more();
    assert_frames(&parts.device.written()[10..], &frames(6, 1_000));
}

/// As above, the other way round.
#[test]
fn a_drop_on_an_earlier_source_rewinds_a_later_one() {
    let mut parts = harness();
    parts.hold();
    parts.say(1, 10);
    parts.probe.lane.register(part(1)).unwrap();
    let probed = parts.probe.lane.frames(part(1), PCM, &samples(10, 2_000));
    probed.unwrap();
    parts.probe.lane.finish(part(1)).unwrap();
    parts.device.release();
    parts.play(4);
    assert_eq!(parts.next(), started(1));
    parts.device.settle();

    parts.control.lowest(part(2));
    parts
        .device
        .wait_written(16, "the probe's is written again");
    parts.play(6);
    let probe = [
        parts.probe.told.recv_timeout(WAIT),
        parts.probe.told.recv_timeout(WAIT),
    ];
    assert_eq!(probe, [Ok(started(1)), Ok(finished(1))]);
    parts.nothing_more();
    assert_frames(&parts.device.written()[10..], &frames(6, 2_000));
}
