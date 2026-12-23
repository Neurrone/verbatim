//! A device that is still opening, or that none can: what waits for it, what
//! fails for want of it, and what is heard once one opens. How a write that
//! waits is released is in `room.rs`, which sees that it waits.

use std::ops::ControlFlow;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver};

use verbatim_audio::{DeviceNotice, OpenError, PlaybackEvent, Published, Refusal, SpeechLane};
use verbatim_model::{SpeechMark, UtteranceEnding};
use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;

use crate::rig::{
    FORMAT, Harness, ManualDevice, PCM, SPOKEN, WAIT, ended, harness, harness_on, harness_recorded,
    no_device, opened, opening, samples, started, trace, utterance,
};
use crate::sounds::{assert_frames, level, sound};

/// An open that fails, and may succeed at its retry.
pub(super) fn failed() -> OpenError {
    OpenError::Failed("in use".to_owned())
}

/// An open that finds no device.
pub(super) fn missing() -> OpenError {
    OpenError::NoDevice("no render device".to_owned())
}

/// Writes `frames` frames of the utterance `id` and finishes it, on a thread of
/// its own, as the write may wait: the lane back, and what the write answered,
/// once it has returned.
fn written(
    mut lane: SpeechLane,
    id: u64,
    frames: usize,
) -> Receiver<(SpeechLane, ControlFlow<()>)> {
    let (done, returned) = mpsc::channel();
    std::thread::spawn(move || {
        let flow = lane.write(utterance(id), PCM, &samples(frames, 1_000));
        lane.finish(utterance(id));
        // A test that has failed takes nothing.
        let _ = done.send((lane, flow));
    });
    returned
}

/// What the harness's earcon source tells next.
#[track_caller]
fn next_earcon(harness: &Harness) -> PlaybackEvent {
    let event = harness.earcon_events.recv_timeout(WAIT);
    event.expect("the sound's event")
}

/// The device becomes available, and is open once this returns.
fn opened_again(harness: &Harness, opens: u32) {
    harness.device.notices.notify(DeviceNotice::Available);
    harness
        .device
        .wait_opened(opens, "the device is opened on the notice");
    harness.device.settle();
    assert_eq!(opened(harness.mixer.format()), FORMAT);
}

/// The mixer starts before its device's first open has returned. What is played
/// and spoken meanwhile waits, though that open fails, and is heard whole once
/// the retry succeeds: the start sound of an ordinary start, and an utterance
/// with a sound at its head.
#[test]
fn a_sound_and_an_utterance_wait_for_a_first_open_that_succeeds_late() {
    let device = ManualDevice::held_opening();
    device.open_failures.lock().unwrap().push_back(failed());
    let mut harness = harness_on(device, None);
    harness.device.wait_opened(1, "the first open begins");
    assert_eq!(harness.mixer.format(), Published::Opening);

    let start = trace(100);
    harness
        .earcons
        .play_to_end(utterance(100), start, &sound(4, 2_000), 1.0)
        .expect("it waits for the device");
    let spoken = harness.register(1);
    harness
        .lane
        .sound(utterance(1), &sound(2, 4_000), 1.0)
        .expect("it waits for the device");
    let writer = written(harness.lane, 1, 10);
    harness.device.let_open();
    harness.device.settle();
    assert_eq!(harness.mixer.format(), Published::Opening);
    assert_eq!(harness.device.written(), [0.0_f32; 0]);

    harness.device.retry();
    let (lane, flow) = writer.recv_timeout(WAIT).expect("the write returns");
    harness.lane = lane;
    assert_eq!(flow, ControlFlow::Continue(()));
    // Whether the sound began before the speech or with it depends on the
    // writer, so all there is to play is played; both are heard whole.
    harness.device.settle();
    loop {
        let queued = harness.device.state.0.lock().unwrap().queued;
        if queued == 0 {
            break;
        }
        harness.play(queued);
        harness.device.settle();
    }
    assert_eq!(
        next_earcon(&harness),
        ended(100, start, UtteranceEnding::Completed)
    );
    assert_eq!(harness.next(), started(1, spoken));
    assert_eq!(harness.next(), ended(1, spoken, UtteranceEnding::Completed));
    harness.nothing_more();
    let total: f32 = harness.device.written().iter().sum();
    let expected = level(1_000) * 10.0 + level(2_000) * 4.0 + level(4_000) * 2.0;
    assert!((total - expected).abs() < 1e-3, "{total}, not {expected}");
}

/// While the device opens nothing is told as reached: neither a mark at an
/// utterance's head, with nothing unplayed before it, nor the end of an
/// utterance that is only a sound. They are told once a device has opened, and
/// never when none can.
#[test]
fn a_mark_and_an_ending_with_nothing_before_them_wait_for_the_device() {
    for opens in [true, false] {
        let mut harness = opening([failed()]);
        let first = harness.register(1);
        harness.lane.mark(utterance(1), SpeechMark(1));
        harness
            .lane
            .sound(utterance(1), &sound(10, 2_000), 1.0)
            .expect("it waits for the device");
        harness.lane.finish(utterance(1));
        let second = harness.register(2);
        harness.lane.mark(utterance(2), SpeechMark(2));
        harness.nothing_more();
        harness.device.settle();
        harness.nothing_more();

        if opens {
            harness.device.retry();
            let mark = |id, trace_id| PlaybackEvent::Mark {
                utterance: utterance(id),
                trace_id,
                mark: SpeechMark(u32::try_from(id).unwrap()),
            };
            assert_eq!(harness.next(), mark(1, first));
            assert_eq!(harness.next(), ended(1, first, UtteranceEnding::Completed));
            assert_eq!(harness.next(), mark(2, second));
            harness.play(10);
            assert_frames(&harness.device.written(), &[level(2_000); 10]);
        } else {
            let missing = Some(missing());
            harness.device.open_failures.lock().unwrap().extend(missing);
            harness.device.retry();
            assert_eq!(harness.next(), ended(1, first, no_device()));
            assert_eq!(harness.next(), ended(2, second, no_device()));
        }
        harness.nothing_more();
    }
}

/// More empty utterances than a source tracks, asked for while the device opens,
/// all end once it has: a pass that had no room for some is followed by another.
#[test]
fn many_utterances_that_waited_for_the_device_all_end_once_it_opens() {
    let mut harness = opening([failed()]);
    let traces: Vec<_> = (1..=300)
        .map(|id| {
            let trace = harness.register(id);
            harness.lane.finish(utterance(id));
            (id, trace)
        })
        .collect();
    harness.nothing_more();
    harness.device.retry();
    for (id, trace) in traces {
        assert_eq!(harness.next(), ended(id, trace, UtteranceEnding::Completed));
    }
    harness.nothing_more();
}

/// With no device at the start everything fails at once: what waited, and what
/// comes after, with a sound outside an utterance refused. A device that arrives
/// is opened, and plays only what is said then.
#[test]
fn with_no_device_at_the_start_everything_fails_until_one_arrives() {
    let device = ManualDevice::held_opening();
    device.open_failures.lock().unwrap().push_back(missing());
    let mut harness = harness_on(device, None);
    let start = trace(100);
    harness
        .earcons
        .play_to_end(utterance(100), start, &sound(4, 2_000), 1.0)
        .expect("it waits for the device");
    let trace = harness.register(1);
    harness.lane.mark(utterance(1), SpeechMark(1));
    let writer = written(harness.lane, 1, 10);
    harness.device.let_open();
    let (lane, flow) = writer.recv_timeout(WAIT).expect("the write returns");
    harness.lane = lane;
    assert_eq!(flow, ControlFlow::Break(()));
    assert_eq!(harness.next(), ended(1, trace, no_device()));
    assert_eq!(next_earcon(&harness), ended(100, start, no_device()));
    assert_eq!(harness.mixer.format(), Published::Absent);

    let refused = harness.earcons.play(&sound(4, 2_000), 1.0);
    assert_eq!(
        refused.expect_err("no device can play it").to_string(),
        "audio device error: no audio device can play"
    );
    let trace = harness.register(2);
    assert_eq!(harness.write(2, 10), ControlFlow::Break(()));
    assert_eq!(harness.next(), ended(2, trace, no_device()));
    // One with nothing to write fails too.
    let trace = harness.register(3);
    harness.lane.mark(utterance(3), SpeechMark(1));
    harness.lane.finish(utterance(3));
    assert_eq!(harness.next(), ended(3, trace, no_device()));
    harness.nothing_more();

    opened_again(&harness, 2);
    let trace = harness.speak(4, 10);
    harness.play(10);
    assert_eq!(harness.next(), started(4, trace));
    assert_eq!(harness.next(), ended(4, trace, UtteranceEnding::Completed));
    harness.nothing_more();
    assert_eq!(harness.device.written(), [SPOKEN; 10]);
}

/// A device lost with no other ends the utterance once, failed, its mark not
/// reached; nothing of it is heard when a device opens later, though its writer
/// goes on.
#[test]
fn a_device_lost_for_good_fails_what_was_playing_and_none_of_it_is_heard_later() {
    let mut harness = harness();
    let trace = harness.register(1);
    assert!(harness.write(1, 7).is_continue());
    harness.lane.mark(utterance(1), SpeechMark(1));
    assert!(harness.write(1, 13).is_continue());
    harness.device.wait_written(10, "the queue is filled");
    harness.play(4);
    assert_eq!(harness.next(), started(1, trace));
    harness.device.settle();
    let before = harness.device.written().len();

    harness
        .device
        .open_failures
        .lock()
        .unwrap()
        .push_back(missing());
    harness.device.fail.store(true, Ordering::SeqCst);
    harness.device.play(0);
    assert_eq!(harness.next(), ended(1, trace, no_device()));
    assert_eq!(harness.write(1, 10), ControlFlow::Break(()));

    opened_again(&harness, 3);
    // The rest of it, from a writer that never saw the device away.
    let _ = harness.write(1, 10);
    harness.lane.finish(utterance(1));
    harness.nothing_more();
    assert_eq!(harness.device.written().len(), before);
    let trace = harness.speak_at(2, 10, 2_000);
    harness.play(10);
    assert_eq!(harness.next(), started(2, trace));
    assert_eq!(harness.next(), ended(2, trace, UtteranceEnding::Completed));
    harness.nothing_more();
    assert_frames(&harness.device.written()[before..], &[level(2_000); 10]);
}

/// What a lost device held ends though a notice came before its open had failed,
/// so that another is opened at once: none of it is heard on that one.
#[test]
fn what_a_lost_device_held_is_not_heard_on_one_opened_at_once_after() {
    let mut harness = harness();
    let trace = harness.speak(1, 10);
    harness.play(4);
    assert_eq!(harness.next(), started(1, trace));
    harness.device.settle();
    harness.device.hold_open();
    let missing = Some(missing());
    harness.device.open_failures.lock().unwrap().extend(missing);
    harness.device.fail.store(true, Ordering::SeqCst);
    harness.device.play(0);
    harness.device.wait_opened(2, "it is opened again");
    harness.device.reopen.store(true, Ordering::SeqCst);
    harness.device.let_open();
    harness.device.wait_opened(3, "it is opened on the notice");
    assert_eq!(harness.next(), ended(1, trace, no_device()));
    harness.nothing_more();
    assert_eq!(harness.device.written().len(), 10);
}

/// A device lost and opened again by the retry, after another notice's open had
/// failed too, goes on where it stopped, and was told lost to nobody.
#[test]
fn a_device_opened_again_by_its_retry_goes_on_where_it_stopped() {
    let mut harness = harness();
    let trace = harness.speak(1, 10);
    harness.play(4);
    assert_eq!(harness.next(), started(1, trace));
    harness.device.settle();
    let failures = [failed(), failed()];
    harness
        .device
        .open_failures
        .lock()
        .unwrap()
        .extend(failures);
    harness.device.fail.store(true, Ordering::SeqCst);
    harness.device.play(0);
    harness.device.wait_opened(2, "it is opened again at once");
    harness.nothing_more();
    harness.device.notices.notify(DeviceNotice::Available);
    harness.device.wait_opened(3, "it is opened on the notice");
    harness.nothing_more();
    // A sound played meanwhile waits too.
    harness
        .earcons
        .play(&sound(2, 2_000), 1.0)
        .expect("it waits for the device");

    harness.device.retry();
    harness
        .device
        .wait_written(16, "the unplayed frames are written again");
    harness.play(6);
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Completed));
    harness.nothing_more();
    let both = level(1_000) + level(2_000);
    let speech = level(1_000);
    assert_frames(
        &harness.device.written()[10..],
        &[both, both, speech, speech, speech, speech],
    );
}

/// The retry of a failed open failing too means that no device can play. The
/// next retry can still open it.
#[test]
fn a_device_whose_retry_fails_too_cannot_play_until_a_later_one_succeeds() {
    let mut harness = opening([failed(), failed()]);
    assert_eq!(harness.mixer.format(), Published::Opening);
    let trace = harness.register(1);
    let writer = written(harness.lane, 1, 10);
    harness.device.retry();
    let (lane, flow) = writer.recv_timeout(WAIT).expect("the write returns");
    harness.lane = lane;
    assert_eq!(flow, ControlFlow::Break(()));
    assert_eq!(harness.next(), ended(1, trace, no_device()));
    harness.nothing_more();
    assert_eq!(harness.mixer.format(), Published::Absent);

    harness.device.retry();
    harness.device.wait_opened(3, "it is tried again");
    harness.device.settle();
    let trace = harness.speak(2, 10);
    harness.play(10);
    assert_eq!(harness.next(), started(2, trace));
    assert_eq!(harness.next(), ended(2, trace, UtteranceEnding::Completed));
}

/// A cut while the device opens ends what waits, a sound of the source included,
/// and nothing of it is heard once the device has opened; a pause then holds what
/// is spoken until it ends.
#[test]
fn a_cut_and_a_pause_act_while_the_device_opens() {
    let mut harness = opening([failed()]);
    let trace = harness.register(1);
    harness
        .sounds
        .play(&sound(4, 2_000), 1.0)
        .expect("it waits for the device");
    let writer = written(harness.lane, 1, 10);
    harness.device.settle();
    harness.control.cancel();
    let (lane, flow) = writer.recv_timeout(WAIT).expect("the write returns");
    harness.lane = lane;
    assert_eq!(flow, ControlFlow::Break(()));
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Cancelled));
    harness.nothing_more();

    let trace = harness.register(2);
    harness.control.pause(true);
    let writer = written(harness.lane, 2, 10);
    harness.device.retry();
    let (lane, flow) = writer.recv_timeout(WAIT).expect("the write returns");
    harness.lane = lane;
    assert_eq!(flow, ControlFlow::Continue(()));
    harness.nothing_more();
    assert_eq!(harness.device.written(), [0.0_f32; 0]);
    harness.control.pause(false);
    harness.play(10);
    assert_eq!(harness.next(), started(2, trace));
    assert_eq!(harness.next(), ended(2, trace, UtteranceEnding::Completed));
    assert_eq!(harness.device.written(), [SPOKEN; 10]);
}

/// Speech a pause holds fails as any other once no device can play, and a cut
/// then ends nothing twice.
#[test]
fn a_pause_holds_nothing_once_no_device_can_play_and_a_cut_ends_nothing_twice() {
    let mut harness = harness();
    let trace = harness.speak(1, 10);
    harness.play(4);
    assert_eq!(harness.next(), started(1, trace));
    harness.control.pause(true);
    harness.device.settle();
    harness
        .device
        .open_failures
        .lock()
        .unwrap()
        .push_back(missing());
    harness.device.fail.store(true, Ordering::SeqCst);
    harness.device.play(0);
    assert_eq!(harness.next(), ended(1, trace, no_device()));
    let trace = harness.register(2);
    assert_eq!(harness.next(), ended(2, trace, no_device()));
    harness.control.cancel();
    harness.nothing_more();

    // As the speech queue ends the pause, whose speech has all failed.
    harness.control.pause(false);
    opened_again(&harness, 3);
    let trace = harness.speak(3, 10);
    harness.play(10);
    assert_eq!(harness.next(), started(3, trace));
    assert_eq!(harness.next(), ended(3, trace, UtteranceEnding::Completed));
}

/// A device that opens and fails its first write is not opened again at once: it
/// counts as an open that failed, whose speech waits for the retry. One that does
/// it again at the retry cannot play. So for one that fails before what it was
/// written has played.
#[test]
fn a_device_that_fails_before_it_has_played_is_opened_again_only_at_its_retry() {
    let write = |device: &ManualDevice| device.fail_write.store(true, Ordering::SeqCst);
    let poll = |device: &ManualDevice| device.fail.store(true, Ordering::SeqCst);
    let fails: [&dyn Fn(&ManualDevice); 2] = [&write, &poll];
    for fail in fails {
        let mut harness = harness();
        harness.device.settle();
        fail(&harness.device);
        let trace = harness.speak(1, 10);
        harness.nothing_more();
        assert_eq!(harness.device.state.0.lock().unwrap().opens, 1);
        assert_eq!(*harness.device.refusals.lock().unwrap(), [Refusal::Stream]);
        assert_eq!(harness.device.written(), [0.0_f32; 0]);

        harness.device.retry();
        harness.device.wait_written(10, "the retry plays it");
        harness.play(10);
        assert_eq!(harness.next(), started(1, trace));
        assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Completed));

        let mut harness = opening([failed()]);
        fail(&harness.device);
        let trace = harness.register(1);
        let writer = written(harness.lane, 1, 10);
        harness.device.retry();
        harness.lane = writer.recv_timeout(WAIT).expect("the write returns").0;
        assert_eq!(harness.next(), ended(1, trace, no_device()));
        harness.nothing_more();
        assert_eq!(harness.device.state.0.lock().unwrap().opens, 2);
        assert_eq!(harness.mixer.format(), Published::Absent);
    }
}

/// More utterances than a source tracks, taken together while no device can
/// play, all end: a pass that had no room for some is followed by another.
#[test]
fn many_utterances_taken_at_once_with_no_device_all_fail() {
    let mut harness = opening([missing()]);
    harness.device.hold();
    let traces: Vec<_> = (1..=200)
        .map(|id| {
            let trace = harness.register(id);
            harness.lane.finish(utterance(id));
            (id, trace)
        })
        .collect();
    harness.device.release();
    for (id, trace) in traces {
        assert_eq!(harness.next(), ended(id, trace, no_device()));
    }
    harness.nothing_more();
}

/// Each change of the device's state is on the recording's `device` lines once,
/// with its reason, however often an open fails for the same one.
#[test]
fn each_change_of_the_devices_state_is_recorded_once_with_its_reason() {
    let memory = Memory::start(LogId::Core {
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
    })
    .unwrap();
    let harness = harness_recorded(ManualDevice::default(), None, Some(memory.recorder));
    harness.device.settle();
    let failures = [missing(), missing(), failed()];
    harness
        .device
        .open_failures
        .lock()
        .unwrap()
        .extend(failures);
    harness.device.reopen.store(true, Ordering::SeqCst);
    harness.device.settle();
    for opens in 3..=5 {
        harness.device.retry();
        harness.device.wait_opened(opens, "the retry");
        harness.device.settle();
    }
    drop(harness);
    let lines: Vec<String> = memory
        .written()
        .unwrap()
        .into_iter()
        .filter(|(kind, _)| *kind == "device")
        .map(|(_, content)| content)
        .collect();
    let playing =
        r#"{"what":"playing","item":{"at":7,"state":{"buffer":10,"channels":1,"rate":1000}}}"#;
    assert_eq!(
        lines,
        [
            playing,
            r#"{"what":"opening","item":{"at":7,"state":{"why":"the device asked to be reopened"}}}"#,
            r#"{"what":"absent","item":{"at":7,"state":{"error":"no render device","why":"no device"}}}"#,
            r#"{"what":"absent","item":{"at":7,"state":{"error":"in use","why":"failed"}}}"#,
            playing,
        ]
    );
}
