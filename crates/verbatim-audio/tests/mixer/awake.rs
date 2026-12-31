//! A device kept awake once nothing is left to play: its stream stays started,
//! with nothing given to it. What ends or changes what plays is tried on a device
//! in each of its states: running, awake, and stopped once the awake time is over.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use verbatim_audio::{Played, Until};
use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;

use crate::rig::{
    Harness, ManualDevice, Noise, SPOKEN, Stream, clockless, finished, harness_awake, harness_of,
    lost, marked, part, started,
};
use crate::sounds::sound;

/// Longer than any test runs.
pub(super) const LONG: Duration = Duration::from_hours(1);

/// Over before a test has done anything else.
const SHORT: Duration = Duration::from_millis(1);

/// `device`, whose part 1 was heard whole, and which has nothing to play since.
fn quiet(device: ManualDevice, awake: Duration) -> Harness {
    let mut harness = harness_awake(device, awake);
    harness.say(1, 10);
    harness.play(10);
    assert_eq!([harness.next(), harness.next()], [started(1), finished(1)]);
    harness.device.settle();
    harness
}

/// A device kept awake.
fn awake() -> Harness {
    awake_on(clockless())
}

/// `device` kept awake.
pub(super) fn awake_on(device: ManualDevice) -> Harness {
    let harness = quiet(device, LONG);
    assert_eq!((harness.playing(), harness.stops()), (true, 0));
    harness
}

/// A device that has fallen asleep.
fn asleep() -> Harness {
    asleep_on(clockless())
}

/// `device` once it has fallen asleep.
pub(super) fn asleep_on(device: ManualDevice) -> Harness {
    let harness = quiet(device, SHORT);
    harness
        .device
        .wait_until("it stops once its time is over", |state| {
            state.stops == 1 && state.stream == Stream::Stopped
        });
    harness.device.settle();
    harness
}

/// Four frames of part 1's twenty have played, a mark at their end, on a device
/// that is kept awake once they all have.
fn running() -> Harness {
    running_on(clockless())
}

/// The same on `device`.
pub(super) fn running_on(device: ManualDevice) -> Harness {
    let mut harness = harness_awake(device, LONG);
    harness.register(1);
    harness.audio(1, 20, 1_000);
    harness.mark(1, 1);
    harness.finish(1);
    harness.play(4);
    assert_eq!(harness.next(), started(1));
    harness.device.settle();
    harness
}

/// The rest of [`running`]'s part is heard, and the device is awake after it.
pub(super) fn the_rest_is_heard(harness: &mut Harness) {
    harness.play(16);
    assert_eq!(
        [harness.next(), harness.next()],
        [marked(1, 1), finished(1)]
    );
    harness.nothing_more();
    assert!(harness.playing(), "awake");
}

impl Harness {
    pub(super) fn playing(&self) -> bool {
        self.device.state.0.lock().unwrap().stream == Stream::Started
    }

    /// The last wait begun: what ends it, and its limit.
    pub(super) fn last_wait(&self) -> (Until, Duration) {
        *self
            .device
            .state
            .0
            .lock()
            .unwrap()
            .wait_limits
            .last()
            .unwrap()
    }
}

/// Awake, the audio thread is woken by its waker and by the time's end alone, and
/// writes nothing. No wake but for something to play puts the end off.
#[test]
fn an_awake_device_is_given_nothing_and_waits_for_a_wake_alone() {
    let harness = awake();
    let written = harness.device.written();
    let (until, first) = harness.last_wait();
    assert_eq!(until, Until::Woken);
    assert!(first <= LONG && first > LONG / 2, "{first:?}");
    harness.control.lowest(part(2));
    harness.device.settle();
    harness.control.pause(true);
    harness.device.settle();
    harness.control.pause(false);
    harness.device.settle();
    let (until, last) = harness.last_wait();
    assert_eq!(until, Until::Woken);
    assert!(last < first && last > LONG / 2, "{last:?} after {first:?}");
    assert_eq!(harness.device.written(), written);
    assert_eq!((harness.playing(), harness.stops()), (true, 0));
}

/// Its time over, the device is stopped, once, which the recording says, and the
/// audio thread then waits with no limit. What is said next is heard whole. One
/// that is never kept awake is stopped with no such line.
#[test]
fn a_device_falls_asleep_once_when_its_time_is_over() {
    for (awake, slept) in [(SHORT, 1), (Duration::ZERO, 0)] {
        let memory = Memory::start(LogId::Core {
            pid: std::num::NonZeroU32::MIN,
            generation: std::num::NonZeroU32::MIN,
        })
        .unwrap();
        let mut harness = harness_of(clockless(), None, Some(memory.recorder), awake);
        harness.say(1, 10);
        harness.play(10);
        assert_eq!([harness.next(), harness.next()], [started(1), finished(1)]);
        harness
            .device
            .wait_until("it is stopped", |state| state.stops == 1);
        harness.nothing_more();
        assert_eq!((harness.playing(), harness.stops()), (false, 1));
        assert_eq!(harness.last_wait(), (Until::Woken, Duration::MAX));
        assert!(harness.passes.as_ref().unwrap().written(crate::rig::WAIT));
        let asleep = r#"{"what":"asleep","item":{"at":7}}"#;
        let lines = memory.written().unwrap();
        let lines = lines.iter().filter(|(_, content)| content == asleep);
        assert_eq!(lines.count(), slept, "{awake:?}");
        harness.is_heard(2);
        assert_eq!(harness.device.opens(), 1);
    }
}

/// What is said to an awake device is played by the stream as it is, neither
/// stopped nor started again.
#[test]
fn what_is_said_to_an_awake_device_is_heard_whole() {
    let mut harness = awake();
    harness.is_heard(2);
    harness.is_heard(3);
    assert_eq!((harness.playing(), harness.stops()), (true, 0));
    assert_eq!(harness.device.opens(), 1);
}

/// An awake device is given the first frame there is, as a stopped one is, however
/// much of its part is still to be written.
#[test]
fn an_awake_device_is_given_the_first_frame() {
    let mut harness = awake();
    harness.register(2);
    harness.device.settle();
    assert_eq!(harness.device.written().len(), 10, "only part 1's");
    harness.audio(2, 1, 1_000);
    harness.device.wait_written(11, "one frame is enough");
}

/// The device running dry within a part is an underrun once more of it plays,
/// though the stream was not stopped.
#[test]
fn an_awake_device_that_ran_dry_within_a_part_counts_an_underrun() {
    let mut harness = harness_awake(clockless(), LONG);
    harness.register(1);
    harness.audio(1, 10, 1_000);
    harness.play(10);
    harness.device.settle();
    assert_eq!((harness.playing(), harness.stops()), (true, 0));
    assert_eq!(harness.mixer.underruns(), 0);
    harness.audio(1, 20, 1_000);
    harness.device.wait_written(20, "the rest is written");
    harness.device.settle();
    assert_eq!(harness.mixer.underruns(), 1);
}

/// The stream's clock counts what was written since it was started, not the time
/// it had nothing to play: a part is heard once the clock has passed its first
/// frame, after a pause on an awake device and after a cut that started it again.
#[test]
fn an_awake_devices_clock_does_not_count_its_silence() {
    let clock_at = |device: &ManualDevice, frames| {
        device.set_clock(frames, Instant::now());
    };
    let clocked = |number| Played::Started {
        generation: part(number),
        at: (),
        clocked: true,
    };
    let heard = |number| Played::Heard {
        generation: part(number),
        at: Some(()),
    };
    let device = ManualDevice::default();
    clock_at(&device, 1);
    let mut harness = harness_awake(device, LONG);
    harness.say(1, 10);
    harness.play(5);
    assert_eq!([harness.next(), harness.next()], [clocked(1), heard(1)]);
    harness.play(5);
    assert_eq!(harness.next(), finished(1));
    harness.device.settle();

    clock_at(&harness.device, 10);
    harness.say(2, 20);
    harness.play(1);
    assert_eq!(harness.next(), clocked(2));
    harness.nothing_more();
    clock_at(&harness.device, 11);
    harness.play(1);
    assert_eq!(harness.next(), heard(2));

    // Cut, the device starts again from zero with nothing to play.
    clock_at(&harness.device, 0);
    harness.control.lowest(part(3));
    harness.device.settle();
    assert_eq!((harness.playing(), harness.stops()), (true, 1));
    harness.say(3, 10);
    harness.play(1);
    assert_eq!(harness.next(), clocked(3));
    harness.nothing_more();
    clock_at(&harness.device, 1);
    harness.play(1);
    assert_eq!(harness.next(), heard(3));
}

/// A pass that comes once the device has run dry finds the whole of what it was given
/// played, and its clock standing at the end of it. The part's start is told at the time
/// the clock passed it, that of its last frame's end less what was given.
#[test]
fn a_start_learned_after_a_gap_is_no_later_than_it_was_heard() {
    let device = ManualDevice::default();
    device.set_clock(0, Instant::now());
    let mut harness = harness_awake(device, LONG);
    harness.register(1);
    harness.audio(1, 10, 1_000);
    harness
        .device
        .wait_written(10, "the part's first frames are written");
    harness.hold();
    harness.play(10);
    let late = Instant::now();
    harness.device.set_clock(10, late);
    harness.device.release();
    harness.nothing_after(2);
    let told = harness.timed.lock().unwrap().clone();
    let [
        Played::Started { at: started, .. },
        Played::Heard {
            at: Some(heard), ..
        },
    ] = told[..]
    else {
        panic!("a start, and when it was heard: {told:?}");
    };
    let passed = late.checked_sub(Duration::from_millis(10)).unwrap();
    assert_eq!((started, heard), (passed, passed));
}

/// A cut takes back what a running device holds, which is then awake; one that is
/// awake stays so and one that sleeps is not woken. What is said next is heard.
#[test]
fn a_cut_in_each_state() {
    for (mut harness, playing, stops) in [
        (running(), true, 1),
        (awake(), true, 0),
        (asleep(), false, 1),
    ] {
        let state = (harness.device.written().len(), playing);
        harness.control.lowest(part(2));
        harness.device.settle();
        assert_eq!((harness.playing(), harness.stops()), (playing, stops));
        let queued = harness.device.state.0.lock().unwrap().queued;
        assert_eq!(queued, 0, "{state:?}");
        harness.is_heard(2);
        assert_eq!(harness.device.opens(), 1, "{state:?}");
    }
}

/// A pause takes back what a running device holds, which is then awake; one that
/// is awake stays so and one that sleeps is not woken. The resume goes on from
/// what was heard.
#[test]
fn a_pause_and_its_resume_in_each_state() {
    let mut harness = running();
    let written = harness.device.written().len();
    harness.control.pause(true);
    harness.nothing_more();
    assert_eq!((harness.playing(), harness.stops()), (true, 1));
    harness.control.pause(false);
    the_rest_is_heard(&mut harness);
    assert_eq!(harness.device.written().len(), written + 16);

    for (mut harness, playing, stops) in [(awake(), true, 0), (asleep(), false, 1)] {
        let written = harness.device.written();
        harness.control.pause(true);
        harness.say(2, 10);
        harness.nothing_more();
        assert_eq!((harness.playing(), harness.stops()), (playing, stops));
        assert_eq!(harness.device.written(), written);
        harness.control.pause(false);
        harness.play(10);
        assert_eq!([harness.next(), harness.next()], [started(2), finished(2)]);
        assert_eq!(harness.device.written()[10..], [SPOKEN; 10]);
        assert_eq!(harness.device.opens(), 1);
    }
}

/// A device lost as it plays is opened again once its wait is over, and goes on.
/// Lost while it is only kept awake, another is opened as that is found, and kept
/// awake; and lost awake or asleep with nothing to wake the mixer, it is found as
/// something is said, which waits for nothing.
#[test]
fn a_loss_in_each_state() {
    let mut harness = running();
    harness.device.unplug();
    harness.device.wait_opened(2, "it is opened once it is due");
    the_rest_is_heard(&mut harness);
    assert_eq!(harness.device.opens(), 2);

    let mut harness = awake();
    harness.device.unplug();
    is_awake_on_another(&mut harness, 2);
    harness.is_heard(2);
    assert_eq!(harness.device.opens(), 2);

    for mut harness in [awake(), asleep()] {
        harness.device.fail.store(true, Ordering::SeqCst);
        is_heard_with_no_wait_to_open(&mut harness);
        assert_eq!(harness.device.opens(), 2);
    }
}

/// The device was opened for the `opens`th time to be kept awake: it is started with
/// nothing written since part 1 and nothing told, and waits for the time's end.
pub(super) fn is_awake_on_another(harness: &mut Harness, opens: u32) {
    harness.nothing_more();
    assert_eq!((harness.playing(), harness.device.opens()), (true, opens));
    assert_eq!(harness.device.written().len(), 10, "only part 1's");
    let (until, left) = harness.last_wait();
    assert_eq!(until, Until::Woken);
    assert!(left < LONG && left > LONG / 2, "{left:?}");
}

/// Part 2 is heard whole, and the audio thread has not waited for a time to open a
/// stream for it.
pub(super) fn is_heard_with_no_wait_to_open(harness: &mut Harness) {
    let waits = harness.device.waits();
    harness.is_heard(2);
    no_wait_to_open(&harness.device, waits);
}

/// Since its wait `from`, the audio thread has not waited for a time to open a stream.
pub(super) fn no_wait_to_open(device: &ManualDevice, from: u64) {
    let state = device.state.0.lock().unwrap();
    let reopening = |(until, limit): &&(Until, Duration)| {
        *until == Until::Woken && !limit.is_zero() && *limit <= Duration::from_millis(200)
    };
    // One that sleeps again at once has waits as short as its time.
    let since = &state.wait_limits[usize::try_from(from).unwrap()..];
    let waited = since.iter().filter(reopening);
    let waited: Vec<_> = waited.filter(|(_, limit)| *limit > SHORT).collect();
    assert_eq!(waited, Vec::<&(Until, Duration)>::new());
}

/// A new default takes over from a device that plays, and from one that is awake,
/// whose time goes on in it. One asleep is left until something is said, which opens
/// the new one.
#[test]
fn a_new_default_in_each_state() {
    let mut harness = running();
    harness.device.change_default();
    harness.device.wait_opened(2, "it is opened on the change");
    the_rest_is_heard(&mut harness);
    assert_eq!(harness.device.opens(), 2);

    let mut harness = awake();
    harness.device.change_default();
    is_awake_on_another(&mut harness, 2);
    harness.is_heard(2);
    assert_eq!(harness.device.opens(), 2);

    let mut harness = asleep();
    harness.device.change_default();
    harness.nothing_more();
    assert_eq!((harness.playing(), harness.device.opens()), (false, 1));
    harness.is_heard(2);
    assert_eq!(harness.device.opens(), 2);
}

/// Awake, with the default device changed to one that does not open, or does not
/// start, at the next `tries`.
fn refusing(tries: u8) -> [Harness; 2] {
    let refused = awake();
    refused.device.refuse_opens(tries.into());
    let unstarted = awake();
    let starts = &unstarted.device.fail_starts;
    starts.store(tries.into(), Ordering::SeqCst);
    [refused, unstarted].map(|harness| {
        harness.device.change_default();
        harness
    })
}

/// Awake, with both tries at the new default device failed: nothing is told lost, and
/// no time is waited for, so no third try comes by itself.
fn missing() -> [Harness; 2] {
    refusing(2).map(|mut harness| {
        harness.device.wait_opened(3, "it is tried twice");
        harness.nothing_more();
        assert_eq!((harness.playing(), harness.device.opens()), (false, 3));
        assert_eq!(harness.last_wait(), (Until::Woken, Duration::MAX));
        harness
    })
}

/// A device that cannot be opened to be kept awake at first is tried once more by
/// itself, and kept awake.
#[test]
fn a_device_that_does_not_open_while_awake_is_tried_once_more() {
    for mut harness in refusing(1) {
        harness.device.wait_opened(3, "it is tried again");
        is_awake_on_another(&mut harness, 3);
        harness.is_heard(2);
        assert_eq!(harness.device.opens(), 3);
    }
}

/// A device opened to be kept awake, and lost before anything played on it, was one
/// of the two tries: the next is the last. What is said then is heard, as it is where
/// the loss is found only as it is said or given.
#[test]
fn a_device_that_opens_awake_and_is_lost_each_time_is_opened_twice() {
    let moved = || {
        let mut harness = awake();
        harness.device.change_default();
        is_awake_on_another(&mut harness, 2);
        harness
    };
    let mut harness = moved();
    harness.device.unplug();
    harness.device.wait_opened(3, "it is tried again");
    is_awake_on_another(&mut harness, 3);
    harness.device.unplug();
    harness.nothing_more();
    assert_eq!((harness.playing(), harness.device.opens()), (false, 3));
    assert_eq!(harness.last_wait(), (Until::Woken, Duration::MAX));
    harness.is_heard(2);
    assert_eq!(harness.device.opens(), 4);

    let polled = moved();
    polled.device.fail.store(true, Ordering::SeqCst);
    let given = moved();
    given.device.fail_write.store(true, Ordering::SeqCst);
    for mut harness in [polled, given] {
        is_heard_with_no_wait_to_open(&mut harness);
        assert_eq!(harness.device.opens(), 3);
    }
}

/// Awake, with both tries used up at the third open: by a device that did not open or
/// did not start, and by one that opened and was lost each time.
fn used_up() -> [Harness; 3] {
    let [refused, unstarted] = missing();
    let mut lost = awake();
    lost.device.change_default();
    is_awake_on_another(&mut lost, 2);
    lost.device.unplug();
    lost.device.wait_opened(3, "it is tried again");
    is_awake_on_another(&mut lost, 3);
    lost.device.unplug();
    lost.nothing_more();
    assert_eq!((lost.playing(), lost.device.opens()), (false, 3));
    [refused, unstarted, lost]
}

/// However often a device failed, each thing said tries it, twice, and the first said
/// once it works is heard.
#[test]
fn a_device_that_works_again_is_heard_at_the_next_words() {
    for mut harness in used_up() {
        for number in 2..=4 {
            let opens = harness.device.opens();
            harness.device.refuse_opens(2);
            harness.say(number, 10);
            assert_eq!(harness.next(), lost(number));
            harness.device.wait_opened(opens + 2, "each has two tries");
            harness.nothing_more();
            assert_eq!(harness.device.opens(), opens + 2);
        }
        harness.is_heard(5);
        assert_eq!((harness.playing(), harness.device.opens()), (true, 10));
    }
}

/// However often a device failed, each notice tries it, twice, and the first once it
/// works has it awake with nothing said.
#[test]
fn a_device_that_works_again_is_awake_at_the_next_notice() {
    for mut harness in used_up() {
        for opens in [5, 7] {
            harness.device.refuse_opens(2);
            harness.device.change_default();
            harness.device.wait_opened(opens, "each has two tries");
            harness.nothing_more();
            assert_eq!((harness.playing(), harness.device.opens()), (false, opens));
        }
        harness.device.change_default();
        is_awake_on_another(&mut harness, 8);
    }
}

/// Once a device that had failed has played, its next losses are as any other's:
/// awake, another is opened at once and once more if that fails; as it plays, the
/// line goes on where it stopped.
#[test]
fn a_device_that_has_played_again_is_not_held_to_what_failed_before() {
    for mut harness in used_up() {
        harness.is_heard(2);
        assert_eq!(harness.device.opens(), 4);
        harness.device.refuse_opens(1);
        harness.device.unplug();
        harness.device.wait_opened(6, "it is tried twice");
        harness.nothing_more();
        assert_eq!((harness.playing(), harness.device.opens()), (true, 6));

        harness.say(3, 20);
        harness.play(4);
        assert_eq!(harness.next(), started(3));
        harness.device.settle();
        harness.device.unplug();
        harness.device.wait_opened(7, "it is opened once it is due");
        harness.play(16);
        assert_eq!(harness.next(), finished(3));
        harness.nothing_more();
        assert_eq!((harness.playing(), harness.device.opens()), (true, 7));
    }
}

/// What is lost as a device does not open, the first thing said or what a lost device
/// was playing, is not played by the second try, which has the device awake for what
/// is said next.
#[test]
fn what_the_first_try_lost_is_not_played_by_the_second() {
    for playing in [false, true] {
        let mut harness = if playing {
            running()
        } else {
            harness_awake(clockless(), LONG)
        };
        let before = harness.device.written();
        let opens = harness.device.opens();
        harness.device.refuse_opens(1);
        if playing {
            harness.device.unplug();
        } else {
            harness.say(1, 10);
        }
        assert_eq!(harness.next(), lost(1));
        harness.device.wait_opened(opens + 2, "it is tried again");
        harness.nothing_more();
        assert_eq!(harness.device.written(), before);
        assert!(harness.playing(), "awake");
        let (until, left) = harness.last_wait();
        assert_eq!(until, Until::Woken);
        assert!(left < LONG && left > LONG / 2, "{left:?}");
        harness.is_heard(2);
        assert_eq!(harness.device.opens(), opens + 2);
    }
}

/// What is said while a device opens to be kept awake is heard in it. If that does
/// not open, it is not lost with it: one is opened for it.
#[test]
fn what_is_said_as_a_device_opens_to_be_kept_awake_is_heard() {
    for (refused, opens) in [(0, 2), (1, 3)] {
        let mut harness = awake();
        harness.device.refuse_opens(refused);
        harness.device.hold_open();
        harness.device.change_default();
        harness.device.wait_opened(2, "it is opened on the change");
        harness.say(2, 10);
        harness.device.let_open();
        harness.device.wait_written(20, "part 2 is written");
        harness.play(10);
        assert_eq!([harness.next(), harness.next()], [started(2), finished(2)]);
        assert_eq!(harness.device.opens(), opens);
    }
}

/// White noise is on from the first frame written to the awake time's end, through a
/// cut and a move to another device, and the audio thread wakes for it. The noise
/// brings it no frame to write.
#[test]
fn white_noise_is_on_until_the_awake_time_is_over() {
    const AGAIN: Duration = Duration::from_millis(1);
    let noisy = || ManualDevice {
        noise_again: Some(AGAIN),
        ..clockless()
    };
    let on = |harness: &Harness| harness.device.state.0.lock().unwrap().noise == Noise::On;
    let harness = harness_awake(noisy(), LONG);
    harness.device.settle();
    assert!(!on(&harness), "nothing has played");
    let harness = running_on(noisy());
    assert!(on(&harness));
    assert_eq!(harness.last_wait(), (Until::Played, AGAIN));
    let written = harness.device.written().len();
    harness.control.lowest(part(2));
    harness.device.settle();
    assert_eq!((harness.playing(), harness.stops()), (true, 1));
    assert!(on(&harness));
    assert_eq!(harness.last_wait(), (Until::Woken, AGAIN));
    harness.device.change_default();
    harness.device.wait_opened(2, "it is opened on the change");
    harness.device.settle();
    assert!(on(&harness));
    assert_eq!(harness.device.written().len(), written);

    let harness = asleep_on(noisy());
    assert!(!on(&harness));
    assert_eq!(harness.last_wait(), (Until::Woken, Duration::MAX));
}

/// All the white noise is in the recording, and what the device's clock answered last
/// for each part, once the passes are asked for: with the next pass that wrote, and after
/// the last of those in a line of its own.
#[test]
fn the_noise_and_the_clock_are_recorded_to_the_last() {
    let memory = Memory::start(LogId::Core {
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
    })
    .unwrap();
    let device = ManualDevice {
        noise_again: Some(LONG),
        ..ManualDevice::default()
    };
    let mut harness = harness_of(device, None, Some(memory.recorder), LONG);
    for (number, frames) in [(1, 1), (2, 12)] {
        harness.device.set_clock(frames, Instant::now());
        // Given whole: a part played out before its end is given is an underrun, which has a
        // line of its own.
        harness.hold();
        harness.say(number, 10);
        harness.device.release();
        harness.play(10);
        harness.nothing_after(3);
    }
    assert!(harness.passes.as_ref().unwrap().written(crate::rig::WAIT));
    let lines = memory.written().unwrap();
    let asked: Vec<_> = lines
        .iter()
        .filter_map(|(_, line)| {
            let line: serde_json::Value = serde_json::from_str(line).unwrap();
            let of_pass = line.get("inputs").map(|inputs| ("pass", inputs.clone()));
            of_pass.or_else(|| {
                let after = line["what"] == "after the last pass";
                after.then(|| ("after", line["item"].clone()))
            })
        })
        .collect();
    let clocks: Vec<_> = (asked.iter())
        .filter_map(|(place, asked)| Some((*place, asked["clock"]["frames"].as_u64()?)))
        .collect();
    assert_eq!(clocks, [("pass", 1), ("after", 12)]);
    let noise = asked.iter().map(|(_, asked)| asked["noise"].as_u64());
    let noised = harness.device.state.0.lock().unwrap().noised;
    assert!(noised > 0);
    assert_eq!(noise.sum::<Option<u64>>(), Some(u64::from(noised)));
}

/// The mixer's end stops the device, whatever it does, and waits for no time of
/// its own, a second try's among them: the harness bounds it.
#[test]
fn the_mixers_end_in_each_state() {
    let [refused, unstarted] = missing();
    let [retrying, restarting] = refusing(1);
    for harness in [
        running(),
        awake(),
        asleep(),
        refused,
        unstarted,
        retrying,
        restarting,
    ] {
        let device = harness.device.clone();
        drop(harness);
        let state = device.state.0.lock().unwrap();
        assert_eq!((state.stream, state.queued), (Stream::Stopped, 0));
    }
}

/// A device lost as a cut starts it again is followed by another, kept awake, in
/// which what is said next is heard.
#[test]
fn a_device_that_does_not_start_again_after_a_cut_is_opened_again() {
    let mut harness = running();
    harness.device.fail_starts.store(1, Ordering::SeqCst);
    harness.control.lowest(part(2));
    harness.nothing_more();
    assert_eq!((harness.playing(), harness.device.opens()), (true, 2));
    harness.is_heard(2);
    assert_eq!(harness.device.opens(), 2);
}

/// Half of what [`Harness::play_long_sound`]'s lasts, which no test takes.
pub(super) const HALF: Duration = Duration::from_secs(25);

impl Harness {
    /// Plays a sound that ends after all else a test plays, on the stream beside.
    pub(super) fn play_long_sound(&mut self) {
        self.play_sound(1, &sound(50_000, 1_000), 1.0);
        self.nothing_more();
    }

    /// Whether the device is awake until `longer` or more from now, by its last wait.
    pub(super) fn awake_for(&self, longer: Duration) -> bool {
        let (until, limit) = self.last_wait();
        self.playing() && until == Until::Woken && limit >= longer && limit != Duration::MAX
    }
}

/// The device is kept awake until its time after a sound that another plays has passed:
/// one that runs once it rests, though speech ends first; one that is awake from then;
/// one that sleeps, and one not open, at once, after a second try where the first
/// does not open, or in place of one that speech's loss left to come. It is given none
/// of the sound.
#[test]
fn a_sound_on_another_device_keeps_it_awake_in_each_state() {
    let after = LONG + HALF;
    let mut harness = running();
    harness.play_long_sound();
    the_rest_is_heard(&mut harness);
    assert!(harness.awake_for(after), "{:?}", harness.last_wait());

    let refused = harness_awake(clockless(), LONG);
    refused.device.refuse_opens(1);
    let closed = [
        (awake(), after, 1),
        (asleep(), HALF, 1),
        (harness_awake(clockless(), LONG), after, 1),
        (refused, after, 2),
    ];
    let used_up = used_up().map(|harness| (harness, after, 4));
    // Made last and tried first, before its second try is due.
    let mut retrying = harness_awake(clockless(), LONG);
    retrying.device.refuse_opens(1);
    retrying.say(1, 10);
    assert_eq!(retrying.next(), lost(1));
    let retrying = [(retrying, after, 2)];
    for (mut harness, longer, opens) in retrying.into_iter().chain(closed).chain(used_up) {
        let written = harness.device.written();
        harness.play_long_sound();
        harness.device.wait_opened(opens, "it is opened");
        harness.nothing_more();
        assert!(harness.awake_for(longer), "{:?}", harness.last_wait());
        assert_eq!(harness.device.opens(), opens);
        assert_eq!(harness.device.written(), written);
    }
}

/// With an awake time of 0 a sound neither opens nor starts the device, nor does it
/// put off the end of a time that still runs.
#[test]
fn a_sound_with_no_awake_time_leaves_the_device_as_it_is() {
    let never = quiet(clockless(), Duration::ZERO);
    let closed = harness_awake(clockless(), Duration::ZERO);
    for (mut harness, opens) in [(never, 1), (closed, 0)] {
        harness.play_long_sound();
        assert_eq!((harness.playing(), harness.device.opens()), (false, opens));
        assert_eq!(harness.last_wait(), (Until::Woken, Duration::MAX));
    }
    let mut harness = awake();
    let seconds = verbatim_settings::AwakeSeconds::new(0);
    harness.sounds.keep_awake(seconds).unwrap();
    harness.play_long_sound();
    assert!(harness.awake_for(LONG / 2) && !harness.awake_for(LONG));
}
