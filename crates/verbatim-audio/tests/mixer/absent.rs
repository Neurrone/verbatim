//! A device that goes, comes back, changes or cannot be opened: the sequences of
//! `docs/design/speech-reducer.md`, "The device's sequences", each with its opens
//! counted, and again paused. What wakes a stream that is to be opened again is in
//! `mixer/recover.rs`.

use std::ops::ControlFlow;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver};

use verbatim_audio::{PlaybackEvent, SpeechLane};
use verbatim_model::{SpeechMark, TraceId, UtteranceEnding};
use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;

use crate::rig::{
    Harness, ManualDevice, PCM, SPOKEN, WAIT, ended, harness, harness_on, harness_recorded,
    no_device, samples, started, trace, utterance,
};
use crate::sounds::{assert_frames, level, sound};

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

/// A harness on a device that cannot be opened `opens` times.
fn refusing(opens: usize) -> Harness {
    let device = ManualDevice::default();
    device.refuse_opens(opens);
    harness_on(device, None)
}

/// Twenty frames of utterance 1, a mark at their end, of which four have played.
fn four_of_twenty_played() -> (Harness, TraceId) {
    let mut harness = harness();
    let trace = harness.register(1);
    assert!(harness.write(1, 20).is_continue());
    harness.lane.mark(utterance(1), SpeechMark(1));
    harness.lane.finish(utterance(1));
    harness.play(4);
    assert_eq!(harness.next(), started(1, trace));
    harness.device.settle();
    (harness, trace)
}

/// The rest of [`four_of_twenty_played`] is heard, its mark once it has been, on
/// the stream that `opens` opens came to.
fn goes_on_where_it_stopped(harness: &mut Harness, trace: TraceId, before: usize, opens: u32) {
    harness.play(15);
    harness.nothing_more();
    harness.play(1);
    let mark = PlaybackEvent::Mark {
        utterance: utterance(1),
        trace_id: trace,
        mark: SpeechMark(1),
    };
    assert_eq!(harness.next(), mark);
    assert_eq!(harness.next(), ended(1, trace, UtteranceEnding::Completed));
    harness.nothing_more();
    assert_eq!(harness.device.written().len(), before + 16);
    assert_eq!(harness.device.opens(), opens);
}

/// `id` is said and heard whole.
fn is_heard(harness: &mut Harness, id: u64) {
    let before = harness.device.written().len();
    let trace = harness.speak_at(id, 10, 2_000);
    harness.play(10);
    assert_eq!(harness.next(), started(id, trace));
    assert_eq!(harness.next(), ended(id, trace, UtteranceEnding::Completed));
    harness.nothing_more();
    assert_frames(&harness.device.written()[before..], &[level(2_000); 10]);
}

/// Headphones unplugged as a line is read, Windows having named the speakers by the
/// time the mixer finds the failure: it goes on in them from where it stopped. A
/// default named later, while the mixer waits, is `mixer/recover.rs`'s, since here
/// the wait could end first.
#[test]
fn speech_goes_on_where_it_stopped_once_the_next_default_is_named() {
    let (mut harness, trace) = four_of_twenty_played();
    let before = harness.device.written().len();
    let device = harness.device.clone();
    device.between_passes(|_| {
        device.fail.store(true, Ordering::SeqCst);
        device.changed.store(true, Ordering::SeqCst);
    });
    device.wait_opened(2, "it is opened on the change");
    goes_on_where_it_stopped(&mut harness, trace, before, 2);
}

/// The format changed in place: Windows names no other default, and the device is
/// opened again once it is due.
#[test]
fn speech_goes_on_where_it_stopped_once_the_reopen_is_due() {
    let (mut harness, trace) = four_of_twenty_played();
    let before = harness.device.written().len();
    harness.device.unplug();
    harness.device.wait_opened(2, "it is opened once it is due");
    goes_on_where_it_stopped(&mut harness, trace, before, 2);
}

/// The default changed while the old device is still there: it goes on in the new.
#[test]
fn speech_goes_on_in_a_new_default_at_once() {
    let (mut harness, trace) = four_of_twenty_played();
    let before = harness.device.written().len();
    harness.device.change_default();
    harness.device.wait_opened(2, "it is opened on the change");
    goes_on_where_it_stopped(&mut harness, trace, before, 2);
}

/// Idle, neither a new default nor a stream that failed is answered until
/// something is said, which is heard whole after one open.
#[test]
fn nothing_is_opened_while_idle() {
    let mut harness = harness();
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 0, "nothing has been said");
    is_heard(&mut harness, 1);
    assert_eq!(harness.device.opens(), 1);
    harness.device.change_default();
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 1, "the default changed");
    is_heard(&mut harness, 2);
    assert_eq!(harness.device.opens(), 2);
    harness.device.unplug();
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 2, "the stream failed");
    is_heard(&mut harness, 3);
    assert_eq!(harness.device.opens(), 3);
}

/// The only device goes in say-all, and one comes back later: what was held is
/// lost, its mark not told, though its writer goes on; what is said with none is
/// lost too, after one open; and what is said once one is back is heard, with
/// nothing of what was lost.
#[test]
fn a_device_lost_for_good_fails_what_was_playing_and_none_of_it_is_heard_later() {
    let mut harness = harness();
    let trace = harness.register(1);
    assert!(harness.write(1, 7).is_continue());
    harness.lane.mark(utterance(1), SpeechMark(1));
    assert!(harness.write(1, 13).is_continue());
    harness.play(4);
    assert_eq!(harness.next(), started(1, trace));
    harness.device.settle();
    harness.device.refuse_opens(2);
    harness.device.unplug();
    assert_eq!(harness.next(), ended(1, trace, no_device()));
    assert_eq!(harness.device.opens(), 2);

    // Its writer never sees the device away, and nothing of it is an open's reason.
    assert!(harness.write(1, 200).is_continue());
    harness.lane.mark(utterance(1), SpeechMark(2));
    harness.lane.finish(utterance(1));
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 2);

    let trace = harness.speak(2, 10);
    assert_eq!(harness.next(), ended(2, trace, no_device()));
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 3);
    is_heard(&mut harness, 3);
    assert_eq!(harness.device.opens(), 4);
}

/// What a lost device held ends though the default changed while the open that
/// fails ran, and none of it is heard on the stream the next words open.
#[test]
fn what_a_lost_device_held_is_not_heard_on_one_opened_after() {
    let (mut harness, trace) = four_of_twenty_played();
    harness.device.hold_open();
    harness.device.refuse_opens(1);
    harness.device.unplug();
    harness.device.wait_opened(2, "it is opened again");
    harness.device.change_default();
    harness.device.let_open();
    assert_eq!(harness.next(), ended(1, trace, no_device()));
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 2);
    is_heard(&mut harness, 2);
    assert_eq!(harness.device.opens(), 3);
}

/// With no device at the start each thing said is lost, after one open: an
/// utterance, one with nothing to write, and a sound, which is told as ended. What
/// is said once a device can be opened is heard.
#[test]
fn with_no_device_at_the_start_everything_fails_until_one_arrives() {
    let mut harness = refusing(3);
    let trace = harness.speak(1, 10);
    assert_eq!(harness.next(), ended(1, trace, no_device()));
    harness.nothing_more();
    let trace = harness.register(2);
    harness.lane.mark(utterance(2), SpeechMark(1));
    harness.lane.finish(utterance(2));
    assert_eq!(harness.next(), ended(2, trace, no_device()));
    harness.nothing_more();
    let start = self::trace(100);
    harness
        .earcons
        .play_to_end(utterance(100), start, &sound(4, 2_000), 1.0)
        .expect("the lane takes it");
    assert_eq!(
        harness.earcon_events.recv_timeout(WAIT),
        Ok(ended(100, start, no_device()))
    );
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 3);
    is_heard(&mut harness, 3);
    assert_eq!(harness.device.opens(), 4);
}

/// A writer waiting for room is let go on by a loss, to its end, unheard.
#[test]
fn a_loss_releases_a_write_that_waits_for_room() {
    let device = ManualDevice::held_opening();
    device.refuse_opens(1);
    let mut harness = harness_on(device, None);
    let trace = harness.register(1);
    // More than a source holds.
    let writer = written(harness.lane, 1, 400);
    harness.device.wait_opened(1, "the open begins");
    harness.device.let_open();
    let (lane, flow) = writer.recv_timeout(WAIT).expect("the write returns");
    harness.lane = lane;
    assert_eq!(flow, ControlFlow::Continue(()));
    assert_eq!(harness.next(), ended(1, trace, no_device()));
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 1);
    assert_eq!(harness.device.written(), [0.0_f32; 0]);
}

/// More utterances than a source tracks, said at once with no device, are all lost
/// after one open: what stands in the lanes goes with what is held.
#[test]
fn many_utterances_taken_at_once_with_no_device_all_fail() {
    let device = ManualDevice::held_opening();
    device.refuse_opens(1);
    let mut harness = harness_on(device, None);
    let traces: Vec<_> = (1..=100)
        .map(|id| {
            let trace = harness.register(id);
            harness.lane.finish(utterance(id));
            trace
        })
        .collect();
    harness.device.wait_opened(1, "the open begins");
    harness.device.let_open();
    let mut ends: Vec<_> = traces.iter().map(|_| harness.next()).collect();
    harness.nothing_more();
    for (id, trace) in (1..=100).zip(traces) {
        let end = ended(id, trace, no_device());
        let at = ends.iter().position(|told| *told == end);
        ends.swap_remove(at.expect("each ends as lost, once"));
    }
    assert_eq!(harness.device.opens(), 1);
}

/// A device that opens and fails its first write, each time: each thing said is
/// lost after one open.
#[test]
fn a_device_that_fails_before_it_has_played_is_opened_once_for_each_thing_said() {
    let mut harness = harness();
    for id in 1..=3 {
        harness.device.fail_write.store(true, Ordering::SeqCst);
        let trace = harness.speak(id, 10);
        assert_eq!(
            harness.next(),
            ended(id, trace, no_device()),
            "{id} is lost"
        );
        harness.nothing_more();
        assert_eq!(u64::from(harness.device.opens()), id);
    }
    is_heard(&mut harness, 4);
}

/// Paused, a stream that fails, or a new default, opens nothing and loses nothing;
/// at the resume one stream is opened, and speech goes on where it stopped.
#[test]
fn a_pause_keeps_its_speech_through_a_loss_and_a_change() {
    for change in [false, true] {
        let (mut harness, trace) = four_of_twenty_played();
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
        goes_on_where_it_stopped(&mut harness, trace, before, 2);
    }
}

/// A sound during a pause opens a stream for itself, whose failure loses the sound
/// and leaves the paused speech, still paused. The resume tries once, and loses the
/// speech if that open fails; a cut after it ends nothing twice.
#[test]
fn a_loss_during_a_pause_leaves_the_paused_speech_to_its_resume() {
    let (mut harness, trace) = four_of_twenty_played();
    let before = harness.device.written().len();
    harness.control.pause(true);
    harness.device.settle();
    harness.device.unplug();
    harness.device.refuse_opens(2);
    let earcon = self::trace(100);
    harness
        .earcons
        .play_to_end(utterance(100), earcon, &sound(4, 2_000), 1.0)
        .expect("the lane takes it");
    assert_eq!(
        harness.earcon_events.recv_timeout(WAIT),
        Ok(ended(100, earcon, no_device()))
    );
    harness.nothing_more();
    assert_eq!(harness.device.opens(), 2);
    harness.control.pause(false);
    assert_eq!(harness.next(), ended(1, trace, no_device()));
    harness.control.cancel();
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
    let mut harness = harness_recorded(ManualDevice::default(), None, Some(memory.recorder));
    is_heard(&mut harness, 1);
    harness.device.change_default();
    harness.device.refuse_opens(1);
    let trace = harness.speak(2, 10);
    assert_eq!(harness.next(), ended(2, trace, no_device()));
    harness.device.fail_write.store(true, Ordering::SeqCst);
    let trace = harness.speak(3, 10);
    assert_eq!(harness.next(), ended(3, trace, no_device()));
    drop(harness);
    let lines: Vec<String> = memory
        .written()
        .unwrap()
        .into_iter()
        .filter(|(kind, _)| *kind == "device")
        .map(|(_, content)| content)
        .collect();
    let opened = r#"{"what":"opened","item":{"at":7,"state":{"buffer":10}}}"#;
    assert_eq!(
        lines,
        [
            opened,
            r#"{"what":"closed","item":{"at":7,"state":{"why":"the default output device changed"}}}"#,
            r#"{"what":"open failed","item":{"at":7,"state":{"why":"audio device error: no render device"}}}"#,
            opened,
            r#"{"what":"closed unplayed","item":{"at":7,"state":{"why":"audio device error: the device was invalidated"}}}"#,
        ]
    );
}
