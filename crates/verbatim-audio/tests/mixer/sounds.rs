//! Sounds: their place in a part, over speech, rewound and reopened, and the end
//! of each outside a part told once.

use verbatim_audio::Sound;
use verbatim_model::UtteranceEnding::Completed;

use crate::rig::{PCM, SPOKEN, finished, frames, harness, part, samples, started};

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

#[test]
fn a_sound_played_at_once_is_mixed_over_speech_from_another_source() {
    let mut harness = harness();
    harness.say(1, 30);
    harness.play(5);
    assert_eq!(harness.next(), started(1));

    harness.play_sound(100, &sound(3, 2_000), 1.0);
    harness.play(25);
    assert_eq!(harness.next(), finished(1));
    harness.sound_ends(100, Completed);

    let written = harness.device.written();
    let both = level(1_000) + level(2_000);
    let mixed: Vec<usize> = written
        .iter()
        .enumerate()
        .filter(|(_, frame)| (*frame - both).abs() < 1e-6)
        .map(|(index, _)| index)
        .collect();
    assert_eq!(mixed.len(), 3, "the sound is mixed in once: {written:?}");
    assert_eq!(mixed[2] - mixed[0], 2, "over three frames in a row");
    assert_eq!(written.len(), 30);
}

/// The mixer waits with no time limit while idle, so only the push itself
/// can wake it: a sound played at once into an idle mixer is mixed at
/// once, alone.
#[test]
fn a_sound_played_into_an_idle_mixer_is_mixed_at_once() {
    let mut harness = harness();
    harness.device.settle();
    harness.play_sound(100, &sound(4, 2_000), 2.0);
    harness
        .device
        .wait_written(4, "the sound is written at once");
    harness.play(4);
    harness.sound_ends(100, Completed);
    assert_frames(&harness.device.written(), &[level(2_000) * 2.0; 4]);
}

#[test]
fn a_partly_heard_sound_goes_on_where_it_was_after_the_device_reopens() {
    let mut harness = harness();
    // Ten frames, the device's whole queue, each a different level.
    let ramp: Vec<i16> = (1..=10).map(|frame| frame * 100).collect();
    let ramp_sound = Sound::from_pcm(PCM, ramp.clone()).expect("a usable sound");
    harness.play_sound(100, &ramp_sound, 1.0);
    harness.play(4);
    // The mixer has seen the four frames play: one it had not would be written
    // again.
    harness.device.settle();

    // Six frames were queued when the device asked to be reopened; the
    // sound goes on from its fifth frame, so all of it is heard once.
    harness.device.change_default();
    harness
        .device
        .wait_written(16, "the unplayed frames are written again");
    harness.play(6);
    harness.sound_ends(100, Completed);
    let expected: Vec<f32> = ramp.iter().map(|value| level(*value)).collect();
    let written = harness.device.written();
    assert_frames(&written[..10], &expected);
    assert_frames(&written[10..], &expected[4..]);
}

/// The pass that finds a sound's last frame played also takes the device's queue
/// back for a pause of speech: the sound's end is told all the same.
#[test]
fn a_sound_whose_last_frame_played_as_speech_was_paused_has_its_end_told() {
    let mut harness = harness();
    harness.hold();
    harness.say(1, 30);
    harness.play_sound(100, &sound(5, 2_000), 1.0);
    harness.device.release();
    harness.device.wait_written(10, "both are with the device");
    harness.hold();
    harness.device.play(5);
    harness.control.pause(true);
    harness.device.release();
    harness.sound_ends(100, Completed);
}
