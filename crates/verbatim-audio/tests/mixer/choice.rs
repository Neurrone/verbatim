//! Another output device chosen while the mixer runs, and its one answer, whether it
//! opens or not, with the device before in each of its states: running, awake, asleep,
//! paused, lost, and never opened.

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use verbatim_audio::{
    AudioDevice as _, ClockReading, DeviceOpened, NotPushed, OpenedOn, Played, Until,
};
use verbatim_model::{OutputDevice, UtteranceEnding};
use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;
use verbatim_settings::AwakeSeconds;

use crate::awake::{LONG, asleep_on, awake_on, running_on, the_rest_is_heard};
use crate::rig::{
    CHOSEN, Harness, ManualDevice, Noise, WAIT, answer, chosen, clockless, finished, frames,
    harness_awake, harness_of, harness_recorded, lost, no_device, part, started,
};
use crate::sounds::{assert_frames, sound};

/// Another device than [`CHOSEN`].
const OTHER: &str = "speakers";

/// How many sounds a source holds at once.
const VOICES: u64 = 64;

/// A default device, beside which the two others are there.
fn beside() -> ManualDevice {
    let there = BTreeSet::from([CHOSEN, OTHER]);
    ManualDevice {
        there: Arc::new(Mutex::new(there)),
        ..clockless()
    }
}

/// What the choice was answered, once.
fn told(answered: &Receiver<DeviceOpened>) -> DeviceOpened {
    let told = answered.recv_timeout(WAIT).expect("it is answered");
    assert!(answered.recv_timeout(WAIT).is_err(), "answered once");
    told
}

/// [`CHOSEN`] is chosen on `harness`, and opens or not. Returns the opens and the
/// changes so far, and which device is in use.
fn choose(harness: &mut Harness, opens: bool) -> (u32, u32, OpenedOn) {
    if !opens {
        harness.device.refuse_opens(1);
    }
    let answered = harness.choose(chosen(CHOSEN));
    is_answered(&answered, opens);
    so_far(harness)
}

fn is_answered(answered: &Receiver<DeviceOpened>, opens: bool) {
    let expected = if opens {
        DeviceOpened::Opened
    } else {
        DeviceOpened::NotOpened
    };
    assert_eq!(told(answered), expected);
}

fn so_far(harness: &Harness) -> (u32, u32, OpenedOn) {
    let changes = harness.device.state.0.lock().unwrap().changes;
    (harness.device.opens(), changes, harness.device.opened_on())
}

/// The device a choice that `opens` or not leaves in use.
fn stays(opens: bool) -> OpenedOn {
    if opens {
        OpenedOn::Chosen
    } else {
        OpenedOn::Default
    }
}

/// A part that plays goes on where it was heard, and a device that does not open
/// leaves the one before as it is, which is given nothing twice.
#[test]
fn a_choice_as_a_part_plays() {
    for opens in [true, false] {
        let mut harness = running_on(beside());
        assert_eq!(harness.device.written().len(), 14);
        assert_eq!(choose(&mut harness, opens), (1, 1, stays(opens)));
        the_rest_is_heard(&mut harness);
        let again = if opens { 10 } else { 0 };
        assert_eq!(harness.device.written().len(), 20 + again);
        harness.is_heard(2);
        assert_eq!(so_far(&harness), (1, 1, stays(opens)));
    }
}

/// A device kept awake is so for what is left of the time, on whichever it is then.
#[test]
fn a_choice_while_the_device_is_awake() {
    for opens in [true, false] {
        let mut harness = awake_on(beside());
        let (_, first) = harness.last_wait();
        assert_eq!(choose(&mut harness, opens), (1, 1, stays(opens)));
        harness.nothing_more();
        assert!(harness.playing());
        let (until, left) = harness.last_wait();
        assert_eq!(until, Until::Woken);
        assert!(left < first && left > LONG / 2, "{left:?} after {first:?}");
        assert_eq!(harness.device.written().len(), 10, "only part 1's");
        harness.is_heard(2);
        assert_eq!(so_far(&harness), (1, 1, stays(opens)));
    }
}

/// A device that sleeps, or was never opened, is tried and not woken.
#[test]
fn a_choice_while_the_device_sleeps() {
    for opens in [true, false] {
        for (mut harness, opened) in [(asleep_on(beside()), 1), (harness_on(beside()), 0)] {
            assert_eq!(choose(&mut harness, opens), (opened, 1, stays(opens)));
            harness.nothing_more();
            assert!(!harness.playing());
            assert_eq!(harness.last_wait(), (Until::Woken, Duration::MAX));
            harness.is_heard(2);
            let more = u32::from(opened == 0 && !opens);
            assert_eq!(so_far(&harness), (opened + more, 1, stays(opens)));
        }
    }
}

fn harness_on(device: ManualDevice) -> Harness {
    crate::rig::harness_on(device, None)
}

/// Paused speech stays paused, on a device kept awake, and its resume goes on from what
/// was heard.
#[test]
fn a_choice_while_speech_is_paused() {
    for opens in [true, false] {
        let mut harness = running_on(beside());
        harness.control.pause(true);
        harness.nothing_more();
        assert_eq!(choose(&mut harness, opens), (1, 1, stays(opens)));
        harness.nothing_more();
        assert!(harness.playing());
        assert_eq!(harness.device.written().len(), 14);
        harness.control.pause(false);
        the_rest_is_heard(&mut harness);
        assert_eq!(so_far(&harness), (1, 1, stays(opens)));
    }
}

/// The device is lost as a part plays, and another chosen before the lost one is to be
/// opened again: the part goes on in the chosen one at once, or in the old one once it
/// is due.
#[test]
fn a_choice_while_a_lost_device_is_waited_for() {
    for opens in [true, false] {
        let mut harness = running_on(beside());
        harness.hold();
        harness.device.fail.store(true, Ordering::SeqCst);
        if !opens {
            harness.device.refuse_opens(1);
        }
        let answered = harness.choose(chosen(CHOSEN));
        harness.device.release();
        is_answered(&answered, opens);
        the_rest_is_heard(&mut harness);
        let again = u32::from(!opens);
        assert_eq!(so_far(&harness), (1 + again, 1, stays(opens)));
    }
}

/// The same with what it played cut before the choice is taken: the device in use then
/// is kept awake from there.
#[test]
fn a_choice_once_what_a_lost_device_played_is_cut() {
    for opens in [true, false] {
        let mut harness = running_on(beside());
        harness.hold();
        harness.device.fail.store(true, Ordering::SeqCst);
        harness.control.lowest(part(2));
        if !opens {
            harness.device.refuse_opens(1);
        }
        let answered = harness.choose(chosen(CHOSEN));
        harness.device.release();
        is_answered(&answered, opens);
        harness.nothing_more();
        assert!(harness.playing(), "awake: {opens}");
        harness.is_heard(2);
        let again = u32::from(!opens);
        assert_eq!(so_far(&harness), (1 + again, 1, stays(opens)));
    }
}

/// The key that makes the choice cuts what plays, or pauses it, and one pass takes
/// both: the whole awake time runs from then, on whichever device is in use.
#[test]
fn a_cut_or_a_pause_in_the_pass_that_takes_the_choice() {
    for opens in [true, false] {
        for pause in [true, false] {
            let mut harness = running_on(beside());
            harness.hold();
            if pause {
                harness.control.pause(true);
            } else {
                harness.control.lowest(part(2));
            }
            if !opens {
                harness.device.refuse_opens(1);
            }
            let answered = harness.choose(chosen(CHOSEN));
            harness.device.release();
            is_answered(&answered, opens);
            harness.nothing_more();
            assert!(harness.playing(), "awake: {opens} {pause}");
            let (_, left) = harness.last_wait();
            assert!(left <= LONG && left > LONG / 2, "{left:?}");
            if pause {
                harness.control.pause(false);
                the_rest_is_heard(&mut harness);
            } else {
                harness.is_heard(2);
            }
            assert_eq!(so_far(&harness), (1, 1, stays(opens)));
        }
    }
}

/// Collects what was heard.
struct Heard(Arc<Mutex<Vec<f32>>>);

impl verbatim_audio::AudioTap for Heard {
    fn played(&mut self, samples: &[f32]) {
        self.0.lock().unwrap().extend_from_slice(samples);
    }
}

/// A device that has played two of its part 1's ten frames, and holds the rest, as the
/// choice of another stands in its open; and what the tap was given.
fn held_in_its_open(opens: bool) -> (Harness, Receiver<DeviceOpened>, Arc<Mutex<Vec<f32>>>) {
    let heard = Arc::<Mutex<Vec<f32>>>::default();
    let tap = Box::new(Heard(Arc::clone(&heard)));
    let mut harness = harness_of(beside(), Some(tap), None, LONG);
    harness.say(1, 10);
    harness.play(2);
    assert_eq!(harness.next(), started(1));
    let answered = choice_in_its_open(&mut harness, opens);
    (harness, answered, heard)
}

/// [`CHOSEN`] is chosen on `harness`, and its open, which succeeds if it `opens`,
/// has begun and stands.
fn choice_in_its_open(harness: &mut Harness, opens: bool) -> Receiver<DeviceOpened> {
    harness.device.settle();
    harness.device.hold_open();
    if !opens {
        harness.device.refuse_opens(1);
    }
    let answered = harness.choose(chosen(CHOSEN));
    let begun = |state: &crate::rig::DeviceState| state.changes == 1;
    harness.device.wait_until("the open begins", begun);
    answered
}

/// What the old device plays as the new one opens is heard once, and is on the tap
/// once; a part it plays to the end has ended, and the new one is then kept awake for
/// the whole time.
#[test]
fn what_plays_as_the_device_opens_is_heard_once() {
    for (opens, during) in [(true, 3), (true, 8), (false, 3), (false, 8)] {
        let (mut harness, answered, heard) = held_in_its_open(opens);
        harness.device.play(during);
        harness.device.let_open();
        is_answered(&answered, opens);
        let left = 8 - during;
        harness.play(left);
        assert_eq!(harness.next(), finished(1));
        harness.nothing_more();
        let again = if opens { left } else { 0 };
        let written = usize::try_from(10 + again).unwrap();
        assert_eq!(harness.device.written().len(), written);
        assert_frames(&heard.lock().unwrap(), &frames(10, 1_000));
        assert!(harness.playing(), "awake");
        let (_, awake) = harness.last_wait();
        assert!(awake <= LONG && awake > LONG / 2, "{awake:?}");
    }
}

/// A part whose first frame the old device plays as the new one opens has started, and
/// the new one's clock, which says nothing of that frame, is not asked when. Where the
/// new one does not open, the old one's clock tells.
#[test]
fn a_part_first_heard_as_the_device_opens_is_not_timed_by_the_new_ones_clock() {
    for opens in [true, false] {
        let device = ManualDevice {
            clockless: false,
            ..beside()
        };
        let mut harness = harness_awake(device, LONG);
        harness.say(1, 10);
        harness.device.wait_written(10, "part 1");
        let answered = choice_in_its_open(&mut harness, opens);
        harness.device.play(3);
        *harness.device.clock.lock().unwrap() = Some(ClockReading {
            frames: 3,
            age: Duration::ZERO,
        });
        harness.device.let_open();
        is_answered(&answered, opens);
        let clocked = Played::Started {
            generation: part(1),
            at: (),
            clocked: true,
        };
        let heard = Played::Heard {
            generation: part(1),
            at: Some(()),
        };
        let expected = if opens {
            vec![started(1), finished(1)]
        } else {
            vec![clocked, heard, finished(1)]
        };
        harness.play(7);
        let told: Vec<_> = expected.iter().map(|_| harness.next()).collect();
        assert_eq!(told, expected);
        harness.nothing_more();
    }
}

/// The new device's buffer is smaller than the old one's, and is given no more than it
/// has room for.
#[test]
fn the_new_device_is_written_to_by_its_own_buffer() {
    let device = ManualDevice {
        changed_buffer: NonZeroU32::new(4),
        ..beside()
    };
    let mut harness = running_on(device);
    assert_eq!(choose(&mut harness, true), (1, 1, OpenedOn::Chosen));
    harness.device.settle();
    assert_eq!(harness.device.written().len(), 14 + 4);
    the_rest_is_heard(&mut harness);
    assert_eq!(so_far(&harness), (1, 1, OpenedOn::Chosen));
}

/// The old device is lost as the new one opens, and cannot say what it still held:
/// what it was last seen to have played counts. Where the new one does not open, the
/// loss is found after.
#[test]
fn the_old_device_lost_as_the_new_one_opens() {
    for opens in [true, false] {
        let (harness, answered, _) = held_in_its_open(opens);
        harness.device.play(3);
        harness.device.fail.store(true, Ordering::SeqCst);
        harness.device.let_open();
        is_answered(&answered, opens);
        harness.play_until(finished(1));
        assert_eq!(harness.device.written().len(), 18);
        let again = u32::from(!opens);
        assert_eq!(so_far(&harness), (1 + again, 1, stays(opens)));
    }
}

/// The new device is lost once it has opened: the choice stands, and a loss is a loss.
#[test]
fn the_new_device_lost_once_it_has_opened() {
    let mut harness = running_on(beside());
    assert_eq!(choose(&mut harness, true), (1, 1, OpenedOn::Chosen));
    harness.play(1);
    harness.device.settle();
    harness.device.take_chosen();
    harness.device.wait_opened(2, "it is opened once it is due");
    harness.play(15);
    let marked = crate::rig::marked(1, 1);
    assert_eq!([harness.next(), harness.next()], [marked, finished(1)]);
    assert_eq!(so_far(&harness), (2, 1, OpenedOn::InPlaceOfChosen));
}

/// Another choice before the first was tried: each is tried and answered in turn, and
/// the last is in use.
#[test]
fn two_choices_at_once_are_each_answered() {
    let mut harness = running_on(beside());
    harness.hold();
    let first = harness.choose(chosen(CHOSEN));
    let second = harness.choose(OutputDevice::Default);
    harness.device.release();
    assert_eq!(told(&first), DeviceOpened::Opened);
    assert_eq!(told(&second), DeviceOpened::Opened);
    the_rest_is_heard(&mut harness);
    assert_eq!(so_far(&harness), (1, 2, OpenedOn::Default));
}

/// The notices of the device in use are followed, and no other's: once the new one has
/// opened its loss and return are, and where it has not the old one's still are.
#[test]
fn the_notices_of_the_device_in_use_are_followed() {
    for opens in [true, false] {
        let device = ManualDevice::choosing(true);
        device.there.lock().unwrap().insert(OTHER);
        let mut harness = awake_on(device);
        if !opens {
            harness.device.refuse_opens(1);
        }
        let answered = harness.choose(chosen(OTHER));
        is_answered(&answered, opens);
        let (used, unused) = if opens {
            (OTHER, CHOSEN)
        } else {
            (CHOSEN, OTHER)
        };
        assert!(!harness.device.take(unused));
        assert!(!harness.device.plug_in(unused));
        harness.nothing_more();
        assert_eq!(so_far(&harness), (1, 1, OpenedOn::Chosen));
        assert!(harness.device.take(used));
        harness.device.wait_opened(2, "its loss is found");
        harness.nothing_more();
        assert_eq!(so_far(&harness), (2, 1, OpenedOn::InPlaceOfChosen));
        assert!(harness.device.plug_in(used));
        harness.device.wait_opened(3, "its return is followed");
        harness.nothing_more();
        assert_eq!(so_far(&harness), (3, 1, OpenedOn::Chosen));
    }
}

/// A choice that fails is judged by the notices of its own, and one that the device in
/// use was opened for already asks for no other.
#[test]
fn a_failed_choice_after_a_notice_asks_for_no_other_open() {
    let mut harness = awake_on(beside());
    harness.device.change_default();
    harness.device.wait_opened(2, "the default's change");
    harness.nothing_more();
    assert_eq!(choose(&mut harness, false), (2, 1, OpenedOn::Default));
    harness.nothing_more();
    harness.is_heard(2);
    assert_eq!(so_far(&harness), (2, 1, OpenedOn::Default));
}

/// An open for a part fails with a choice in the lane: nothing is lost, and what is
/// held has its try on the chosen device, or on the old one if that does not open.
#[test]
fn a_choice_that_stands_as_an_open_fails() {
    for opens in [true, false] {
        let device = beside();
        device.hold_open();
        let mut harness = harness_awake(device, LONG);
        harness.say(1, 10);
        harness.device.wait_opened(1, "an open for the part");
        harness.device.refuse_opens(if opens { 1 } else { 2 });
        let answered = harness.choose(chosen(CHOSEN));
        harness.device.let_open();
        is_answered(&answered, opens);
        harness.play(10);
        assert_eq!([harness.next(), harness.next()], [started(1), finished(1)]);
        harness.nothing_more();
        let again = u32::from(!opens);
        assert_eq!(so_far(&harness), (1 + again, 1, stays(opens)));
    }
}

/// The same behind more sounds than a source holds: what was lost before the choice was
/// come to is told as lost, once, and what is taken with it is heard.
#[test]
fn a_choice_ends_a_loss_that_goes_on() {
    let device = beside();
    device.hold_open();
    let mut harness = harness_awake(device, LONG);
    harness.say(1, 10);
    harness.device.wait_opened(1, "an open for the part");
    harness.device.refuse_opens(1);
    let blip = sound(5, 300);
    for id in 1..=VOICES + 1 {
        harness.play_sound(id, &blip, 1.0);
    }
    let answered = harness.choose(chosen(CHOSEN));
    harness.device.let_open();
    is_answered(&answered, true);
    for id in 1..=VOICES {
        harness.sound_ends(id, no_device());
    }
    harness.play(5);
    harness.sound_ends(VOICES + 1, UtteranceEnding::Completed);
    assert_eq!(harness.next(), lost(1));
    harness.is_heard(2);
    assert_eq!(so_far(&harness), (1, 1, OpenedOn::Chosen));
}

/// A choice that finds its lane full is answered at once, as one that did not open.
#[test]
fn a_choice_that_finds_its_lane_full_is_answered_at_once() {
    let mut harness = harness_on(beside());
    harness.hold();
    let seconds = AwakeSeconds::new(1);
    let refused = std::iter::repeat_with(|| harness.sounds.keep_awake(seconds))
        .take(100_000)
        .find_map(Result::err);
    assert_eq!(refused, Some(NotPushed::Full));
    let (answer, answered) = answer();
    let pushed = harness.sounds.change_device(chosen(CHOSEN), answer);
    assert_eq!(pushed, Err(NotPushed::Full));
    assert_eq!(answered.try_recv(), Ok(DeviceOpened::NotOpened));
    harness.device.release();
    harness.device.settle();
    assert_eq!(harness.device.state.0.lock().unwrap().changes, 0);
}

/// The mixer ends while one choice is tried and another stands in the lane: the first
/// has opened, and neither the second nor one made after is tried, which each is told.
#[test]
fn the_mixer_ends_with_choices_out() {
    let (harness, first, _) = held_in_its_open(true);
    let Harness {
        device,
        mut sounds,
        mixer,
        ..
    } = harness;
    let (second, not_tried) = answer();
    sounds.change_device(OutputDevice::Default, second).unwrap();
    let ends = std::thread::spawn(move || drop(mixer));
    let deadline = Instant::now() + WAIT;
    let (late, refused) = answer();
    while sounds.keep_awake(AwakeSeconds::new(1)) != Err(NotPushed::Stopped) {
        assert!(Instant::now() < deadline, "the mixer is told to stop");
        std::thread::yield_now();
    }
    let pushed = sounds.change_device(OutputDevice::Default, late);
    assert_eq!(pushed, Err(NotPushed::Stopped));
    assert_eq!(told(&refused), DeviceOpened::NotOpened);
    device.let_open();
    assert_eq!(told(&first), DeviceOpened::Opened);
    assert_eq!(told(&not_tried), DeviceOpened::NotOpened);
    ends.join().expect("the mixer ends");
    assert_eq!(device.state.0.lock().unwrap().changes, 1);
}

/// The recording has the old stream's end and the new one's opening, or that none
/// opened, by lines as of any other.
#[test]
fn the_recording_says_what_became_of_a_choice() {
    let memory = Memory::start(LogId::Core {
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
    })
    .unwrap();
    let mut harness = harness_recorded(beside(), None, Some(memory.recorder));
    harness.is_heard(1);
    choose(&mut harness, false);
    choose(&mut harness, true);
    drop(harness);
    let lines = memory.written().unwrap();
    let lines: Vec<_> = lines
        .iter()
        .filter(|(kind, _)| *kind == "device")
        .map(|(_, content)| content.as_str())
        .collect();
    let expected = [
        "the default device",
        "no render device",
        "another output device was chosen",
        "the chosen device",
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

/// A pass that takes either record allocates and frees nothing: what it takes of a
/// choice goes on to the open.
#[test]
fn a_pass_that_takes_a_choice_or_an_awake_time_allocates_nothing() {
    let device = ManualDevice {
        there: Arc::new(Mutex::new(BTreeSet::from([CHOSEN]))),
        clockless: true,
        ..ManualDevice::reserved(1 << 12)
    };
    let mut harness = awake_on(device);
    let before = harness.device.allocations();
    harness.sounds.keep_awake(AwakeSeconds::new(3_600)).unwrap();
    harness.device.settle();
    assert_eq!(harness.device.allocations(), before);
    harness.device.hold_open();
    let answered = harness.choose(chosen(CHOSEN));
    let begun = |state: &crate::rig::DeviceState| state.changes == 1;
    harness.device.wait_until("the open begins", begun);
    assert_eq!(harness.device.allocations(), before);
    harness.device.let_open();
    is_answered(&answered, true);
}
