//! Another output device chosen while the mixer runs: what is held is cut, the device is
//! opened as at a start, and the choice has one answer, whether it opens or not.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use verbatim_audio::{AudioDevice as _, DeviceOpened, Lane, NotPushed, OpenedOn, Until};
use verbatim_model::{OutputChoice, UtteranceEnding};
use verbatim_recording::memory::Memory;
use verbatim_settings::AwakeSeconds;

use crate::awake::{HALF, LONG, awake_on, running_on, the_rest_is_heard};
use crate::rig::{
    Bounded, Harness, ManualDevice, Noise, WAIT, answer, chosen, clockless, finished, harness_on,
    harness_recorded, lost, play, room, started,
};
use crate::sounds::sound;

/// A default device, beside which [`chosen`] is there.
fn beside() -> ManualDevice {
    ManualDevice {
        there: Arc::new(AtomicBool::new(true)),
        ..clockless()
    }
}

/// What the choice was answered, once.
fn told(answered: &Receiver<DeviceOpened>) -> DeviceOpened {
    let told = answered.recv_timeout(WAIT).expect("it is answered");
    let again = answered.recv_timeout(WAIT);
    assert!(again.is_err(), "answered once");
    told
}

/// [`chosen`] is chosen on `harness`, and opens or not, as it is answered.
fn choose(harness: &mut Harness, opens: bool) {
    if !opens {
        harness.device.refuse_opens(1);
    }
    let answered = harness.choose(chosen());
    is_answered(&answered, opens);
}

fn is_answered(answered: &Receiver<DeviceOpened>, opens: bool) {
    let expected = if opens {
        DeviceOpened::Opened
    } else {
        DeviceOpened::NotOpened
    };
    assert_eq!(told(answered), expected);
}

/// The device a choice that `opens` or not leaves in use.
fn stays(opens: bool) -> OpenedOn {
    if opens {
        OpenedOn::Chosen
    } else {
        OpenedOn::Default
    }
}

/// [`chosen`] is chosen on `harness`, and its open, which succeeds if it `opens`, has
/// begun and stands.
fn held_in_its_open(harness: &mut Harness, opens: bool) -> Receiver<DeviceOpened> {
    let before = harness.device.opens();
    harness.device.hold_open();
    if !opens {
        harness.device.refuse_opens(1);
    }
    let answered = harness.choose(chosen());
    harness.device.wait_opened(before + 1, "the open begins");
    answered
}

/// What plays and what waits is lost, and told before the device has opened, so that
/// nothing waits for it. What is said while it opens is heard, on it or, where it does
/// not open, on the device before. A sound tied to no utterance is not cut.
#[test]
fn what_is_held_is_cut_and_what_is_said_next_is_heard() {
    // With no stream to close, whose report would have the loss told too.
    let mut harness = harness_on(beside(), None);
    harness.nothing_more();
    harness.hold();
    harness.say(1, 10);
    harness.device.hold_open();
    let answered = harness.choose(chosen());
    harness.device.release();
    harness.device.wait_opened(1, "the open begins");
    assert_eq!(harness.next(), lost(1));
    harness.device.let_open();
    is_answered(&answered, true);

    for opens in [true, false] {
        let mut harness = running_on(beside());
        harness.say(2, 200);
        harness.play_sound(1, &sound(5, 300), 1.0);
        harness.device.settle();
        let answered = held_in_its_open(&mut harness, opens);
        assert_eq!(harness.next(), lost(2));
        let written = harness.device.written().len();
        harness.speak(3, 10, 2_000);
        harness.device.let_open();
        is_answered(&answered, opens);
        harness.play(10);
        let heard = [harness.next(), harness.next(), harness.next()];
        assert_eq!(heard, [started(3), finished(3), room(3)]);
        assert_eq!(harness.device.written().len(), written + 10);
        harness.is_heard(4);
        assert_eq!(harness.device.opened_on(), stays(opens));
        play(&harness.beside, 5);
        harness.sound_ends(1, UtteranceEnding::Completed);
    }
}

/// A device that was kept awake, and none could be opened since its loss: the awake time
/// still runs.
fn missing() -> Harness {
    let harness = awake_on(beside());
    harness.device.refuse_opens(2);
    harness.device.unplug();
    harness.device.wait_opened(2, "the first try");
    harness.device.change_default();
    harness.device.wait_opened(3, "the second");
    harness
}

/// With nothing to play it is opened all the same, so that one that cannot open is told
/// of, and left stopped, whatever was left of an awake time.
#[test]
fn it_is_tried_with_nothing_to_play() {
    for opens in [true, false] {
        for mut harness in [awake_on(beside()), harness_on(beside(), None), missing()] {
            choose(&mut harness, opens);
            harness.nothing_more();
            assert!(!harness.playing());
            assert_eq!(harness.last_wait(), (Until::Woken, Duration::MAX));
            harness.is_heard(2);
            assert_eq!(harness.device.opened_on(), stays(opens));
        }
    }
}

/// A sound that goes on has the device chosen kept awake until its time after it, as the
/// one before was.
#[test]
fn a_sound_that_goes_on_keeps_the_device_chosen_awake() {
    let mut harness = awake_on(beside());
    harness.play_long_sound();
    choose(&mut harness, true);
    harness.nothing_more();
    assert!(harness.awake_for(LONG + HALF), "{:?}", harness.last_wait());
    assert_eq!(harness.device.opened_on(), OpenedOn::Chosen);
    assert_eq!(harness.device.opens(), 2);
}

/// Paused speech is kept, as through a loss, and its resume goes on from what was heard.
#[test]
fn paused_speech_is_kept() {
    for opens in [true, false] {
        let mut harness = running_on(beside());
        harness.control.pause(true);
        harness.nothing_more();
        choose(&mut harness, opens);
        harness.nothing_more();
        harness.control.pause(false);
        the_rest_is_heard(&mut harness);
        assert_eq!(harness.device.opened_on(), stays(opens));
    }
}

/// A device lost as it played is waited for no more once another is chosen.
#[test]
fn a_choice_ends_the_wait_for_a_lost_device() {
    for opens in [true, false] {
        let mut harness = running_on(beside());
        harness.hold();
        harness.device.fail.store(true, Ordering::SeqCst);
        if !opens {
            harness.device.refuse_opens(1);
        }
        let answered = harness.choose(chosen());
        harness.device.release();
        is_answered(&answered, opens);
        assert_eq!(harness.next(), lost(1));
        harness.nothing_more();
        assert_eq!(harness.device.opens(), 2);
        harness.is_heard(2);
        assert_eq!(harness.device.opened_on(), stays(opens));
    }
}

/// An open for part 1, which is to fail, stands with a choice in the lane.
fn chosen_in_an_open_that_fails() -> (Harness, Receiver<DeviceOpened>) {
    let device = beside();
    device.hold_open();
    let mut harness = harness_on(device, None);
    harness.say(1, 10);
    harness.device.wait_opened(1, "an open for the part");
    harness.device.refuse_opens(1);
    let answered = harness.choose(chosen());
    (harness, answered)
}

/// The part is lost as ever, and the device is still tried and answered.
#[test]
fn a_choice_that_stands_as_an_open_fails_is_tried() {
    let (mut harness, answered) = chosen_in_an_open_that_fails();
    harness.device.let_open();
    is_answered(&answered, true);
    assert_eq!(harness.next(), lost(1));
    harness.is_heard(2);
    assert_eq!(harness.device.opened_on(), OpenedOn::Chosen);
}

/// What the device of `harness` is made for now.
fn output(harness: &Harness) -> OutputChoice {
    harness.device.notices.lock().unwrap().output().clone()
}

/// The effects alone are a choice as the device is: what plays is cut, and another stream
/// opened by it, or the one before, whole, is chosen again.
#[test]
fn the_effects_alone_are_another_choice() {
    for opens in [true, false] {
        let mut harness = running_on(beside());
        harness.hold();
        let before = output(&harness);
        let without = OutputChoice {
            skip_effects: true,
            ..before.clone()
        };
        if !opens {
            harness.device.refuse_opens(1);
        }
        let answered = harness.choose(without.clone());
        harness.device.release();
        is_answered(&answered, opens);
        assert_eq!(harness.next(), lost(1));
        harness.is_heard(2);
        let now = if opens { without } else { before };
        assert_eq!(output(&harness), now);
    }
}

/// A choice that finds its lane full is answered at once, as one that did not open.
#[test]
fn a_choice_that_finds_its_lane_full_is_answered_at_once() {
    let mut harness = harness_on(beside(), None);
    harness.hold();
    let seconds = AwakeSeconds::new(1);
    let refused = std::iter::repeat_with(|| harness.sounds.keep_awake(seconds))
        .take(100_000)
        .find_map(Result::err);
    assert_eq!(refused, Some(NotPushed::Full));
    let (answer, answered) = answer();
    let pushed = harness.sounds.change_device(chosen(), answer);
    assert_eq!(pushed, Err(NotPushed::Full));
    assert_eq!(answered.try_recv(), Ok(DeviceOpened::NotOpened));
    harness.device.release();
    harness.device.settle();
    assert_eq!(harness.device.opens(), 0);
}

/// Has `mixer` end, and returns once it was told to stop, which `sounds` finds.
pub(super) fn told_to_stop(mixer: Bounded, sounds: &mut Lane) -> JoinHandle<()> {
    let ends = std::thread::spawn(move || drop(mixer));
    let deadline = Instant::now() + WAIT;
    while sounds.keep_awake(AwakeSeconds::new(1)) != Err(NotPushed::Stopped) {
        assert!(Instant::now() < deadline, "the mixer is told to stop");
        std::thread::yield_now();
    }
    ends
}

/// The mixer ends while one choice is tried and another stands in the lane: the first
/// has opened, and neither the second nor one made after is tried, which each is told.
#[test]
fn the_mixer_ends_with_choices_out() {
    let mut harness = running_on(beside());
    let first = held_in_its_open(&mut harness, true);
    let Harness {
        device,
        mut sounds,
        mixer,
        ..
    } = harness;
    let (second, not_tried) = answer();
    sounds
        .change_device(OutputChoice::default(), second)
        .unwrap();
    let ends = told_to_stop(mixer, &mut sounds);
    let (late, refused) = answer();
    let pushed = sounds.change_device(OutputChoice::default(), late);
    assert_eq!(pushed, Err(NotPushed::Stopped));
    assert_eq!(told(&refused), DeviceOpened::NotOpened);
    device.let_open();
    assert_eq!(told(&first), DeviceOpened::Opened);
    assert_eq!(told(&not_tried), DeviceOpened::NotOpened);
    ends.join().expect("the mixer ends");
    assert_eq!(device.opens(), 2);
}

/// The recording has the old stream's end and the new one's opening, or that none
/// opened, by lines as of any other, and the device chosen gone, the default one
/// opened in its place.
#[test]
fn the_recording_says_what_became_of_a_choice() {
    let memory = Memory::of_core().unwrap();
    let mut harness = harness_recorded(beside(), None, Some(memory.recorder));
    harness.is_heard(1);
    choose(&mut harness, false);
    choose(&mut harness, true);
    harness.device.take_chosen();
    harness.is_heard(2);
    drop(harness);
    let lines = memory.written().unwrap();
    let lines: Vec<_> = lines
        .iter()
        .filter(|(kind, _)| *kind == "device")
        .map(|(_, content)| content.as_str())
        .collect();
    let expected = [
        r#""the default device""#,
        "another output device was chosen",
        "no render device",
        r#""the chosen device""#,
        "the device was unplugged",
        r#""the default device in place of the chosen one""#,
    ];
    assert_eq!(lines.len(), expected.len(), "{lines:?}");
    for (line, expected) in lines.iter().zip(expected) {
        assert!(line.contains(expected), "{expected}: {line}");
    }
}

/// The awake time changes at once: one that runs keeps its end, and
/// white noise plays only where a time follows, or runs.
#[test]
fn the_awake_time_changes_alone() {
    let noise = |harness: &Harness| harness.device.state.0.lock().unwrap().noise;
    let mut harness = awake_on(beside());
    let (_, first) = harness.last_wait();
    harness.sounds.keep_awake(AwakeSeconds::new(0)).unwrap();
    harness.nothing_more();
    let (_, left) = harness.last_wait();
    assert!(left < first && left > LONG / 2, "{left:?} after {first:?}");
    assert_eq!((harness.playing(), noise(&harness)), (true, Noise::On));

    harness.speak(2, 10, 1_000);
    harness.device.wait_written(20, "part 2");
    harness.device.settle();
    assert_eq!(noise(&harness), Noise::Off, "no awake time follows");
    harness.play(10);
    harness.play_until(crate::rig::room(2));
    harness.device.settle();
    assert_eq!((harness.playing(), noise(&harness)), (false, Noise::Off));

    harness.sounds.keep_awake(AwakeSeconds::new(3_600)).unwrap();
    harness.device.settle();
    assert!(!harness.playing(), "none runs until something has played");
    harness.is_heard(3);
    assert_eq!((harness.playing(), noise(&harness)), (true, Noise::On));
    let (_, left) = harness.last_wait();
    assert!(left <= LONG && left > LONG / 2, "{left:?}");
    assert_eq!(harness.device.opens(), 1);
}
