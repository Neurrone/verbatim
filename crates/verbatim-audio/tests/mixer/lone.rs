//! Sounds tied to no utterance, each on the lane's own thread and stream, which the
//! harness has beside the mixer's: how one begins, is cut, goes on and ends, and that
//! speech knows nothing of it.

use std::num::NonZeroU32;
use std::sync::atomic::Ordering;
use std::time::Duration;

use verbatim_audio::{Sound, Until};
use verbatim_model::UtteranceEnding::{Cancelled, Completed, Failed};
use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;

use crate::awake::running_on;
use crate::choice::told_to_stop;
use crate::rig::{
    Harness, ManualDevice, PCM, SPOKEN, Stream, WAIT, clockless, finished, frames, harness,
    harness_recorded, lost, no_device, play, started,
};
use crate::sounds::{assert_frames, level, sound};

/// How many streams the sounds had, and how often one was stopped.
fn streams(device: &ManualDevice) -> (u32, u32) {
    let state = device.state.0.lock().unwrap();
    (state.opens, state.stops)
}

/// The sound `id`, of 25 frames, each at its own level, of which four have played and
/// ten more are queued.
fn four_of_25_played(harness: &mut Harness, id: u64) -> Vec<f32> {
    let ramp: Vec<i16> = (1..=25).map(|frame| frame * 100).collect();
    let ramp_sound = Sound::from_pcm(PCM, ramp.clone()).expect("a usable sound");
    let before = harness.beside.written().len();
    harness.play_sound(id, &ramp_sound, 1.0);
    play(&harness.beside, 4);
    harness
        .beside
        .wait_written(before + 14, "its queue is filled again");
    harness.beside.settle();
    ramp.into_iter().map(level).collect()
}

/// The sound `id` is played on the stream that `opens` opens came to, and heard whole.
fn is_heard(harness: &mut Harness, id: u64, opens: u32) {
    let before = harness.beside.written().len();
    harness.play_sound(id, &sound(5, 2_000), 2.0);
    play(&harness.beside, 5);
    harness.sound_ends(id, Completed);
    assert_frames(
        &harness.beside.written()[before..],
        &[level(2_000) * 2.0; 5],
    );
    assert_eq!(harness.beside.opens(), opens);
}

/// The thread waits with no time limit while idle, so only the push itself can wake it.
/// Its stream is opened for the first sound and held stopped for the next.
#[test]
fn a_sound_played_into_an_idle_mixer_is_played_at_once() {
    let mut harness = harness();
    for number in 1..=2 {
        harness.beside.settle();
        let last = harness.beside.state.0.lock().unwrap().wait_limits.pop();
        assert_eq!(last, Some((Until::Woken, Duration::MAX)));
        is_heard(&mut harness, number.into(), 1);
        assert_eq!(streams(&harness.beside), (1, number));
    }
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 0, "nor is speech's needed");
}

/// Speech is given no other frames, and at no other time, than with no sound; the sound
/// starts whatever is queued of it.
#[test]
fn a_sound_over_speech_leaves_it_alone() {
    let mut harness = harness();
    harness.say(1, 30);
    harness.play(5);
    assert_eq!(harness.next(), started(1));
    harness.device.settle();
    is_heard(&mut harness, 100, 1);
    harness.device.settle();
    assert_eq!(harness.device.written(), [SPOKEN; 15]);
    harness.play(25);
    assert_eq!(harness.next(), finished(1));
    assert_eq!(harness.device.written(), [SPOKEN; 30]);
}

/// Another sound stops the one that plays, with what is queued of it, and is heard whole
/// on the same stream.
#[test]
fn a_sound_is_cut_by_the_next() {
    let mut harness = harness();
    four_of_25_played(&mut harness, 1);
    harness.play_sound(2, &sound(5, 2_000), 1.0);
    harness.sound_ends(1, Cancelled);
    play(&harness.beside, 5);
    harness.sound_ends(2, Completed);
    assert_frames(&harness.beside.written()[14..], &frames(5, 2_000));
    assert_eq!(streams(&harness.beside), (1, 2));
}

/// Of several given at once, or as the stream opens, only the last is heard.
#[test]
fn of_several_sounds_only_the_last_is_heard() {
    let mut harness = harness();
    harness.beside.settle();
    harness.beside.hold();
    for id in 1..=2 {
        harness.play_sound(id, &sound(5, 1_000), 1.0);
    }
    harness.play_sound(3, &sound(5, 3_000), 1.0);
    harness.beside.hold_open();
    harness.beside.release();
    harness.beside.wait_opened(1, "the open begins");
    harness.play_sound(4, &sound(5, 2_000), 1.0);
    harness.beside.let_open();
    for id in 1..=3 {
        harness.sound_ends(id, Cancelled);
    }
    play(&harness.beside, 5);
    harness.sound_ends(4, Completed);
    assert_frames(&harness.beside.written(), &frames(5, 2_000));
    assert_eq!(harness.beside.opens(), 1);
}

/// A stream lost, or left for another default, is followed by another: before the next
/// sound, which is whole, or as one plays, which goes on with what was not yet given.
#[test]
fn a_sound_goes_on_or_begins_on_another_stream() {
    for change in [ManualDevice::unplug, ManualDevice::change_default] {
        let mut harness = harness();
        is_heard(&mut harness, 1, 1);
        change(&harness.beside);
        is_heard(&mut harness, 2, 2);

        let mut harness = crate::rig::harness();
        let ramp = four_of_25_played(&mut harness, 1);
        change(&harness.beside);
        harness.beside.wait_opened(2, "another is opened");
        play(&harness.beside, 11);
        harness.sound_ends(1, Completed);
        assert_frames(&harness.beside.written(), &ramp);
        assert_eq!(streams(&harness.beside), (2, 1));
    }
}

/// With none to go on or to begin on, or none that takes it, a sound ends with the
/// device's reason, and the next has an open of its own.
#[test]
fn a_sound_that_no_device_plays_fails_with_the_reason() {
    let invalid = || Failed("audio device error: the device was invalidated".to_owned());

    let mut harness = harness();
    harness.beside.refuse_opens(1);
    harness.play_sound(1, &sound(5, 1_000), 1.0);
    harness.sound_ends(1, no_device());
    harness.beside.fail_starts.store(1, Ordering::SeqCst);
    harness.play_sound(2, &sound(5, 1_000), 1.0);
    harness.sound_ends(2, invalid());
    is_heard(&mut harness, 3, 3);

    // As it plays: by its stream's loss, with no other, and by a write.
    let mut harness = crate::rig::harness();
    four_of_25_played(&mut harness, 1);
    harness.beside.refuse_opens(1);
    harness.beside.unplug();
    harness.sound_ends(1, no_device());
    is_heard(&mut harness, 2, 3);
    four_of_25_played(&mut harness, 3);
    harness.beside.fail_write.store(true, Ordering::SeqCst);
    harness.beside.play(1);
    harness.sound_ends(3, invalid());
    is_heard(&mut harness, 4, 4);
}

/// The loss of speech's stream is not the sound's, which goes on.
#[test]
fn a_sound_goes_on_as_speech_is_lost() {
    let mut harness = running_on(clockless());
    four_of_25_played(&mut harness, 1);
    harness.device.refuse_opens(2);
    harness.device.unplug();
    assert_eq!(harness.next(), lost(1));
    play(&harness.beside, 21);
    harness.sound_ends(1, Completed);
    assert_eq!(harness.beside.opens(), 1);
}

/// What a sound does as the mixer ends.
#[derive(Clone, Copy)]
enum At {
    Waiting,
    Opening,
    Playing,
}

/// The mixer's end stops the sound that plays, and one whose stream is still opening:
/// each sound given has its end told, once, those that wait among them.
#[test]
fn the_mixers_end_ends_each_sound() {
    for at in [At::Waiting, At::Opening, At::Playing] {
        let mut harness = harness();
        match at {
            At::Waiting => {
                harness.beside.settle();
                harness.beside.hold();
                harness.play_sound(1, &sound(5, 1_000), 1.0);
            }
            At::Opening => {
                harness.beside.hold_open();
                harness.play_sound(1, &sound(5, 1_000), 1.0);
                harness.beside.wait_opened(1, "the open begins");
            }
            At::Playing => {
                four_of_25_played(&mut harness, 1);
                harness.beside.hold();
            }
        }
        harness.play_sound(2, &sound(5, 1_000), 1.0);
        let Harness {
            beside,
            mut sounds,
            sounds_ended,
            mixer,
            ..
        } = harness;
        let ends = told_to_stop(mixer, &mut sounds);
        beside.let_open();
        beside.release();
        ends.join().expect("the mixer ends");
        let told: Vec<_> = sounds_ended.iter().collect();
        let told = told.iter().map(|end| (end.sound.0, &end.ending));
        assert_eq!(told.collect::<Vec<_>>(), [(1, &Cancelled), (2, &Cancelled)]);
        let state = beside.state.0.lock().unwrap();
        assert_eq!((state.stream, state.queued), (Stream::Stopped, 0));
    }
}

/// The recording says when a sound began, once, and by what each ended, and its sound file has what was heard of
/// it by the time its end is told: not what was queued as it was cut, which
/// its end's line holds. One whose device opened again ended by that.
#[test]
fn a_sound_is_recorded_as_it_was_heard() {
    let folder = verbatim_test_temp::TempFolder::new("audio-mixer-lone");
    let memory = Memory::start(LogId::Core {
        pid: NonZeroU32::MIN,
        generation: NonZeroU32::MIN,
    })
    .unwrap();
    let mut harness = harness_recorded(clockless(), None, Some(memory.recorder));
    let path = folder.join("speech.wav");
    harness.sound.start(path.clone());
    harness.beside.refuse_opens(1);
    harness.play_sound(2, &sound(5, 1_000), 1.0);
    harness.sound_ends(2, no_device());
    four_of_25_played(&mut harness, 1);
    harness.play_sound(3, &sound(0, 0), 1.0);
    harness.sound_ends(1, Cancelled);
    harness.sound_ends(3, Completed);
    let (closed, told) = std::sync::mpsc::channel();
    let answer = move |why| closed.send(why).expect("the test waits");
    harness.sound.stop(Box::new(answer));
    assert_eq!(told.recv_timeout(WAIT), Ok(Ok(())));
    let file = std::fs::read(path).expect("the sound file");
    let heard = file[60..].as_chunks::<2>().0.iter();
    assert_eq!(heard.filter(|sample| **sample != [0, 0]).count(), 4);
    drop(harness);
    let lines = memory.written().unwrap();
    let told = lines.iter().map(|(_, content)| content.as_str());
    let told: Vec<_> = told.filter(|line| line.contains("sound")).collect();
    assert_eq!(
        told,
        [
            r#"{"what":"sound ended","item":{"at":7,"by":"failed","queued":"unasked","sound":2}}"#,
            r#"{"what":"sound began","item":{"at":7,"sound":1}}"#,
            r#"{"what":"sound ended","item":{"at":7,"by":"cut","queued":10,"sound":1}}"#,
            r#"{"what":"sound ended","item":{"at":7,"by":"empty queue","queued":0,"sound":3}}"#,
        ]
    );
}
