//! Sounds: their place in an utterance, over speech, cut off and reopened.

use std::sync::atomic::Ordering;

use verbatim_audio::{DeviceFormat, Sound};
use verbatim_model::{SpeechMark, UtteranceEnding};

use crate::rig::{FORMAT, PCM, WAIT, ended, harness, samples, started, trace, utterance};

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
fn a_sound_in_an_utterance_starts_at_its_place_and_plays_over_what_follows() {
    let mut harness = harness();
    let trace = harness.register(1);
    let _ = harness.write(1, 3);
    harness
        .lane
        .sound(utterance(1), &sound(5, 2_000), 1.0)
        .expect("the sound converts");
    let _ = harness.write(1, 4);
    harness.lane.finish(utterance(1));

    harness.play(1);
    assert_eq!(harness.next(), started(1, trace));
    harness.play(6);
    // The utterance's own audio has played; the sound plays on past it,
    // without holding back the ending.
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Completed));
    harness.play(1);
    let (speech, both, alone) = (level(1_000), level(1_000) + level(2_000), level(2_000));
    assert_frames(
        &harness.device.written(),
        &[speech, speech, speech, both, both, both, both, alone],
    );
}

#[test]
fn a_sound_is_mixed_only_with_its_utterances_audio_until_the_utterance_is_finished() {
    let mut harness = harness();
    let trace = harness.register(1);
    // Ten frames, enough to start the device while the utterance is still
    // being written.
    let _ = harness.write(1, 10);
    harness
        .lane
        .sound(utterance(1), &sound(25, 2_000), 1.0)
        .expect("the sound converts");
    harness.play(10);
    assert_eq!(harness.next(), started(1, trace));
    // Playback has reached the sound's place, and the next word has not
    // been written: nothing more is mixed, the sound alone included.
    harness.device.settle();
    let speech = level(1_000);
    let (both, alone) = (level(1_000) + level(2_000), level(2_000));
    assert_frames(&harness.device.written(), &[speech; 10]);

    // Part of the next word, enough to start the device again: the sound
    // starts with it, and goes no further than it while the rest has not
    // been written.
    let _ = harness.write(1, 10);
    harness.play(10);
    harness.device.settle();
    let mut expected = vec![speech; 10];
    expected.extend([both; 10]);
    assert_frames(&harness.device.written(), &expected);

    // The rest of the word is heard under the sound too, and once the
    // utterance is finished the sound plays on past it.
    let _ = harness.write(1, 10);
    harness.lane.finish(utterance(1));
    harness.play(10);
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Completed));
    harness.play(5);
    expected.extend([both; 10]);
    expected.extend([alone; 5]);
    assert_frames(&harness.device.written(), &expected);
    harness.nothing_more();
}

#[test]
fn a_sound_is_cancelled_with_its_utterance() {
    let mut harness = harness();
    let trace = harness.register(1);
    let _ = harness.write(1, 3);
    harness
        .lane
        .sound(utterance(1), &sound(40, 2_000), 0.5)
        .expect("the sound converts");
    let _ = harness.write(1, 30);
    harness.lane.finish(utterance(1));
    harness.play(5);
    assert_eq!(harness.next(), started(1, trace));

    harness.control.cancel();
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Cancelled));
    harness.device.settle();
    let cut = harness.device.written().len();

    // What follows the cut is the next utterance alone: the sound went with
    // the utterance it belonged to.
    let next = harness.speak(2, 4);
    harness.play(1);
    assert_eq!(harness.next(), started(2, next));
    harness.play(3);
    assert_eq!(harness.next(), ended(2, next, UtteranceEnding::Completed));
    assert_frames(&harness.device.written()[cut..], &[level(1_000); 4]);
}

#[test]
fn a_sound_not_yet_reached_is_dropped_when_its_utterance_is_cancelled() {
    let mut harness = harness();
    let trace = harness.register(1);
    let _ = harness.write(1, 30);
    harness
        .lane
        .sound(utterance(1), &sound(3, 2_000), 1.0)
        .expect("the sound converts");
    harness.lane.finish(utterance(1));
    harness.play(2);
    assert_eq!(harness.next(), started(1, trace));
    harness.control.cancel();
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Cancelled));
    harness.nothing_more();
    let speech = level(1_000);
    assert!(
        harness
            .device
            .written()
            .iter()
            .all(|frame| (frame - speech).abs() < 1e-6),
        "the sound was never mixed"
    );
}

#[test]
fn a_sound_played_at_once_is_mixed_over_speech_from_another_source() {
    let mut harness = harness();
    let trace = harness.speak(1, 30);
    harness.play(5);
    assert_eq!(harness.next(), started(1, trace));

    harness
        .earcons
        .play(&sound(3, 2_000), 1.0)
        .expect("the sound converts");
    harness.play(25);
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Completed));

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
    harness
        .sounds
        .play(&sound(4, 2_000), 2.0)
        .expect("the sound converts");
    harness
        .device
        .wait_written(4, "the sound is written at once");
    harness.play(4);
    harness.nothing_more();
    assert_frames(&harness.device.written(), &[level(2_000) * 2.0; 4]);
}

/// A sound played to its end, converted for a device format that the
/// device left before the mixer took it, cannot play: it is reported failed
/// at once, and nothing is written, so a wait for it, as for the exit
/// sound, ends. So does an utterance that is such a sound alone.
#[test]
fn a_sound_played_to_its_end_for_an_older_format_ends_at_once_with_nothing_written() {
    let mut harness = harness();
    harness.device.settle();
    *harness.device.reopened_format.lock().unwrap() = Some(DeviceFormat {
        sample_rate: std::num::NonZeroU32::new(2_000).unwrap(),
        ..FORMAT
    });
    // The device asks to be reopened, and the mixer, held in its wait until
    // everything is pushed, sees it before it takes any of it.
    harness.device.hold();
    harness.device.reopen.store(true, Ordering::SeqCst);
    let event = trace(1);
    harness
        .earcons
        .play_to_end(utterance(1), event, &sound(4, 2_000), 1.0)
        .expect("the sound converts");
    let spoken = harness.register(2);
    harness
        .lane
        .sound(utterance(2), &sound(4, 2_000), 1.0)
        .expect("the sound converts");
    harness.lane.mark(utterance(2), SpeechMark(1));
    harness.lane.finish(utterance(2));
    harness.device.release();
    let changed = || UtteranceEnding::Failed("the audio device changed format".to_owned());
    assert_eq!(
        harness.earcon_events.recv_timeout(WAIT),
        Ok(ended(1, event, changed()))
    );
    assert_eq!(harness.next(), ended(2, spoken, changed()));
    harness.nothing_more();
    assert_eq!(harness.device.written(), [0.0_f32; 0]);
}

#[test]
fn a_partly_heard_sound_goes_on_where_it_was_after_the_device_reopens() {
    let mut harness = harness();
    // Ten frames, the device's whole queue, each a different level.
    let ramp: Vec<i16> = (1..=10).map(|frame| frame * 100).collect();
    let ramp_sound = Sound::from_pcm(PCM, ramp.clone()).expect("a usable sound");
    harness
        .sounds
        .play(&ramp_sound, 1.0)
        .expect("the sound converts");
    harness.play(4);

    // Six frames were queued when the device asked to be reopened; the
    // sound goes on from its fifth frame, so all of it is heard once.
    harness.device.reopen.store(true, Ordering::SeqCst);
    harness.device.play(0);
    harness
        .device
        .wait_written(16, "the unplayed frames are written again");
    harness.play(6);
    let expected: Vec<f32> = ramp.iter().map(|value| level(*value)).collect();
    let written = harness.device.written();
    assert_frames(&written[..10], &expected);
    assert_frames(&written[10..], &expected[4..]);
}
