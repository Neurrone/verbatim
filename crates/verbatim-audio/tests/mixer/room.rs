//! A producer waiting for room in its lane, seen at the mixer's observation
//! point: when it is woken, and what its write answers.

use std::ops::ControlFlow;
use std::sync::mpsc;

use crate::rig::{PCM, WAIT, harness, play, samples, utterance};

/// A source may hold 80 frames unplayed. A producer that fills it waits on the source's room event,
/// which the mixer sets once at least half of that, 40 frames, is free, and
/// also when the audio thread empties half the lane's records, so a wake
/// alone does not let it on: it goes on only with room for what it needs.
/// With 120 frames to write it needs 40 more after the first 80, so with 39
/// frames played it still waits, and the 40th lets it on.
/// Only with the `faults` feature (`cargo xtask faults`), whose observation
/// point says when the producer has begun to wait.
#[test]
fn a_producer_waiting_for_room_is_woken_when_half_its_room_is_free() {
    let mut harness = harness();
    harness.register(1);
    let (done_tx, done_rx) = mpsc::channel();
    let mut lane = harness.lane;
    let writer = std::thread::spawn(move || {
        let flow = lane.write(utterance(1), PCM, &samples(120, 1_000));
        done_tx.send(flow).unwrap();
        lane
    });
    harness
        .device
        .wait_written(10, "the mixer writes the first frames");
    assert!(
        harness.control.wait_room_waits(1, WAIT),
        "the producer waits once its first 80 frames fill the source"
    );
    play(&harness.device, 39);
    harness.device.settle();
    assert_eq!(
        done_rx.try_recv(),
        Err(mpsc::TryRecvError::Empty),
        "with 39 frames free the producer still waits"
    );
    play(&harness.device, 1);
    assert_eq!(
        done_rx.recv_timeout(WAIT),
        Ok(ControlFlow::Continue(())),
        "the producer writes the rest once 40 frames are free"
    );
    harness.lane = writer.join().unwrap();
}

/// Only with the `faults` feature (`cargo xtask faults`), whose observation
/// point says when the producer has begun to wait.
#[test]
fn a_producer_waiting_for_room_is_woken_at_shutdown_and_its_write_answers_break() {
    let mut harness = harness();
    harness.register(1);
    let (done_tx, done_rx) = mpsc::channel();
    let mut lane = harness.lane;
    let writer = std::thread::spawn(move || {
        let flow = lane.write(utterance(1), PCM, &samples(100, 1_000));
        done_tx.send(flow).unwrap();
    });
    harness
        .device
        .wait_written(10, "the mixer writes the first frames");
    assert!(
        harness.control.wait_room_waits(1, WAIT),
        "the producer waits once its first 80 frames fill the source"
    );
    harness.device.settle();
    assert_eq!(
        done_rx.try_recv(),
        Err(mpsc::TryRecvError::Empty),
        "the producer waits for room"
    );
    drop(harness.mixer);
    assert_eq!(done_rx.recv_timeout(WAIT), Ok(ControlFlow::Break(())));
    writer.join().unwrap();
}

/// Only with the `faults` feature (`cargo xtask faults`), whose observation
/// point says when the producer has begun to wait.
#[test]
fn a_write_waits_while_the_source_is_too_far_ahead_of_playback() {
    let mut harness = harness();
    harness.register(1);
    let (done_tx, done_rx) = mpsc::channel();
    let mut lane = harness.lane;
    let writer = std::thread::spawn(move || {
        // Eighty frames fit ahead of playback; the next must wait.
        let _ = lane.write(utterance(1), PCM, &samples(100, 1_000));
        done_tx.send(()).unwrap();
        lane
    });
    harness
        .device
        .wait_written(10, "the mixer writes the first frames");
    assert!(
        harness.control.wait_room_waits(1, WAIT),
        "the write waits once its first 80 frames fill the source"
    );
    harness.device.settle();
    assert!(done_rx.try_recv().is_err(), "the write is held back");
    play(&harness.device, 45);
    done_rx
        .recv_timeout(WAIT)
        .expect("the write finishes once audio has played");
    harness.lane = writer.join().unwrap();
}
