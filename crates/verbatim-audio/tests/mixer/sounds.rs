//! The sounds of parts: their place, over speech, rewound and reopened. Those tied to
//! no utterance are in `lone.rs`.

use verbatim_audio::{Played, Sound};
use verbatim_model::UtteranceEnding::Completed;

use crate::rig::{
    Harness, ManualDevice, PCM, SPOKEN, finished, frames, harness, harness_on, lost, marked, part,
    room, samples, started,
};

/// A sound of `frames` frames, every sample `value`, in the test's PCM
/// format.
pub(super) fn sound(frames: usize, value: i16) -> Sound {
    Sound::from_pcm(PCM, samples(frames, value)).expect("a usable sound")
}

/// A sample of `value` as the mixer writes it.
pub(super) fn level(value: i16) -> f32 {
    f32::from(value) / 32_768.0
}

pub(super) fn assert_frames(actual: &[f32], expected: &[f32]) {
    assert_eq!(actual.len(), expected.len(), "{actual:?}");
    for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        assert!(
            (actual - expected).abs() < 1e-6,
            "frame {index}: {actual} where {expected} was expected"
        );
    }
}

#[test]
fn a_sound_in_a_part_starts_at_its_place_and_plays_over_what_follows() {
    let mut harness = harness();
    harness.register(1);
    harness.audio(1, 3, 1_000);
    let placed = harness.lane.sound(part(1), &sound(5, 2_000), 1.0);
    placed.expect("the sound converts");
    harness.audio(1, 4, 1_000);
    harness.finish(1);

    harness.play(1);
    assert_eq!(harness.next(), started(1));
    harness.play(6);
    // The part's own audio has played; the sound plays on past it,
    // without holding back the end.
    assert_eq!(harness.next(), finished(1));
    harness.play(1);
    let both = vec![level(1_000) + level(2_000); 4];
    let expected = [frames(3, 1_000), both, frames(1, 2_000)].concat();
    assert_frames(&harness.device.written(), &expected);
}

#[test]
fn a_sound_is_mixed_only_with_its_parts_audio_until_the_part_is_finished() {
    let mut harness = harness();
    harness.register(1);
    // Ten frames, enough to start the device while the part is still
    // being written.
    harness.audio(1, 10, 1_000);
    let placed = harness.lane.sound(part(1), &sound(25, 2_000), 1.0);
    placed.expect("the sound converts");
    harness.play(10);
    assert_eq!(harness.next(), started(1));
    // Playback has reached the sound's place, and the next word has not
    // been written: nothing more is mixed, the sound alone included.
    harness.device.settle();
    let both = level(1_000) + level(2_000);
    assert_frames(&harness.device.written(), &[SPOKEN; 10]);

    // Part of the next word, enough to start the device again: the sound
    // starts with it, and goes no further than it while the rest has not
    // been written.
    harness.audio(1, 10, 1_000);
    harness.play(10);
    harness.device.settle();
    let mut expected = vec![SPOKEN; 10];
    expected.extend([both; 10]);
    assert_frames(&harness.device.written(), &expected);

    // The rest of the word is heard under the sound too, and once the
    // part is finished the sound plays on past it.
    harness.audio(1, 10, 1_000);
    harness.finish(1);
    harness.play(10);
    assert_eq!(harness.next(), finished(1));
    harness.play(5);
    expected.extend([both; 10]);
    expected.extend([level(2_000); 5]);
    assert_frames(&harness.device.written(), &expected);
    harness.nothing_more();
}

/// Gives the part `number` that has only a sound of `frames` frames, between the
/// marks 1 and 2, and asks the room of its number back.
fn sound_alone(harness: &mut Harness, number: u32, frames: usize) {
    harness.register(number);
    harness.mark(number, 1);
    let placed = harness.lane.sound(part(number), &sound(frames, 2_000), 1.0);
    placed.expect("the sound converts");
    harness.mark(number, 2);
    harness.end(number);
}

/// A part with only a sound starts, reaches the mark behind the sound and ends as
/// one with words does: each with the frame of it that is played.
#[test]
fn a_part_with_only_a_sound_starts_and_ends_as_its_sound_is_heard() {
    let mut harness = harness();
    sound_alone(&mut harness, 1, 5);
    assert_eq!(harness.next(), marked(1, 1), "nothing stands before it");
    harness.device.wait_written(5, "the sound is written");
    harness.nothing_more();
    harness.play(1);
    assert_eq!(harness.next(), started(1));
    harness.play(3);
    harness.nothing_more();
    harness.play(1);
    let told = [harness.next(), harness.next(), harness.next()];
    assert_eq!(told, [marked(1, 2), finished(1), room(1)]);
    harness.nothing_more();
    assert_frames(&harness.device.written(), &frames(5, 2_000));
}

/// What follows is mixed over the sound, as before a sound in a part with words, so
/// its start is told at once, and the part with the sound has ended by then,
/// whatever stands between them.
#[test]
fn a_part_with_only_a_sound_ends_by_the_time_a_later_one_begins_over_it() {
    let mut harness = harness();
    harness.hold();
    sound_alone(&mut harness, 1, 8);
    harness.register(2);
    harness.mark(2, 1);
    harness.finish(2);
    harness.speak(3, 4, 1_000);
    harness.device.release();
    assert_eq!(harness.next(), marked(1, 1));
    harness.nothing_more();
    harness.play(1);
    let expected = [
        started(1),
        marked(1, 2),
        finished(1),
        room(1),
        marked(2, 1),
        finished(2),
        started(3),
    ];
    assert_eq!(expected.map(|_| harness.next()), expected);
    harness.play(3);
    assert_eq!([harness.next(), harness.next()], [finished(3), room(3)]);
    harness.play(4);
    let both = vec![level(1_000) + level(2_000); 4];
    let written = [both, frames(4, 2_000)].concat();
    assert_frames(&harness.device.written(), &written);
    harness.nothing_more();
}

/// A sound before a part's words is mixed with the first of them: the part starts
/// there, and the sound does not hold back its marks or its end.
#[test]
fn a_part_whose_sound_comes_before_its_words_ends_with_its_words() {
    let mut harness = harness();
    harness.register(1);
    let placed = harness.lane.sound(part(1), &sound(9, 2_000), 1.0);
    placed.expect("the sound converts");
    harness.mark(1, 1);
    harness.nothing_more();
    harness.audio(1, 6, 1_000);
    harness.finish(1);
    harness.play(1);
    assert_eq!([harness.next(), harness.next()], [started(1), marked(1, 1)]);
    harness.play(4);
    harness.nothing_more();
    harness.play(1);
    assert_eq!(harness.next(), finished(1));
    harness.play(3);
}

/// Cut, a part with only a sound is no longer heard and has no end; and its sound
/// goes on where it was once a stream that failed is followed by another.
#[test]
fn a_part_with_only_a_sound_is_cut_and_goes_on_as_one_with_words() {
    let mut harness = harness();
    sound_alone(&mut harness, 1, 30);
    assert_eq!(harness.next(), marked(1, 1));
    harness.play(4);
    assert_eq!(harness.next(), started(1));
    harness.device.settle();
    let cut = harness.device.written().len();
    harness.control.lowest(part(2));
    assert_eq!(harness.next(), room(1));
    harness.nothing_more();
    assert_eq!(harness.device.written().len(), cut);

    sound_alone(&mut harness, 2, 10);
    assert_eq!(harness.next(), marked(2, 1));
    harness.play(4);
    assert_eq!(harness.next(), started(2));
    harness.device.settle();
    harness.device.change_default();
    harness
        .device
        .wait_written(cut + 16, "the unplayed frames are written again");
    harness.play(5);
    harness.nothing_more();
    harness.play(1);
    assert_eq!(
        [harness.next(), harness.next()],
        [marked(2, 2), finished(2)]
    );
}

/// With a device that has a clock, its start waits for the clock as speech's does.
/// With no device that opens, it is lost as speech is.
#[test]
fn a_part_with_only_a_sound_is_measured_and_lost_as_one_with_words() {
    let mut harness = harness_on(ManualDevice::default(), None);
    sound_alone(&mut harness, 1, 5);
    assert_eq!(harness.next(), marked(1, 1));
    harness.play(1);
    let clocked = Played::Started {
        generation: part(1),
        at: (),
        clocked: true,
    };
    assert_eq!(harness.next(), clocked);

    // So does that of one heard whole by the time its start is told.
    let mut harness = harness_on(ManualDevice::default(), None);
    sound_alone(&mut harness, 1, 5);
    assert_eq!(harness.next(), marked(1, 1));
    harness.device.wait_written(5, "the sound is written");
    harness.play(5);
    assert_eq!(harness.next(), clocked);

    let device = ManualDevice {
        clockless: true,
        ..ManualDevice::held_opening()
    };
    device.refuse_opens(1);
    let mut harness = harness_on(device, None);
    sound_alone(&mut harness, 1, 5);
    harness.device.let_open();
    assert_eq!([harness.next(), harness.next()], [room(1), lost(1)]);
    harness.nothing_more();
}

/// A sound with no frames is over at once, in a part and out of one.
#[test]
fn a_sound_with_nothing_to_play_holds_nothing_up() {
    let mut harness = harness();
    sound_alone(&mut harness, 1, 0);
    let told = [(); 5].map(|()| harness.next());
    let expected = [marked(1, 1), started(1), marked(1, 2), finished(1), room(1)];
    assert_eq!(told, expected);
    harness.play_sound(100, &sound(0, 0), 1.0);
    harness.sound_ends(100, Completed);
}
