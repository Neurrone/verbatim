//! Speech dropped or held: a cancel, stale speech Core names, and a pause.

use std::time::Duration;
use verbatim_recording::recorder::testing::by;

use verbatim_model::{CallerUtteranceId, KeySeq, UtteranceEnding, UtteranceId};

use crate::rig::{STEP_TIMEOUT, Speaks as _, control_manager, queued, recv_started, said};
use crate::{TRACE, play_to_the_end};

/// A cancel wakes a driver waiting for its synthesizer, which has pushed no
/// audio yet, through the waker it registered, so the utterance ends
/// cancelled with nothing woken at intervals to look.
#[test]
fn a_cancel_wakes_a_driver_waiting_for_its_synthesizer() {
    let harness = control_manager();
    let waiting = harness.manager.utter(&harness.token, queued("wait"));
    assert_eq!(recv_started(&harness.started), "wait");

    harness.manager.control().cancel(&by());

    assert_eq!(
        harness
            .returned
            .recv_timeout(STEP_TIMEOUT)
            .expect("the driver returned"),
        "wait"
    );
    assert_eq!(
        harness.endings_before_a_marker(),
        vec![(waiting, UtteranceEnding::Cancelled)]
    );
}

/// A key press's cancel fences off speech an earlier key press caused
/// that reaches the manager after it: key 2's cancel is posted to the
/// queue's inbox before key 1's speech, as when key 1's speech is still on
/// its way from the reducer, and key 1's speech ends cancelled without
/// being spoken, as if it had come first, while key 2's own speech and
/// speech no key caused are spoken.
#[test]
fn speech_an_earlier_key_caused_is_dropped_after_a_later_keys_cancel() {
    let harness = control_manager();
    assert!(
        harness.manager.control().cancel_through(KeySeq::new(2)),
        "the queue took the cancel"
    );
    let earlier =
        harness
            .manager
            .utter_for_key(&harness.token, queued("key one"), Some(KeySeq::new(1)));
    let later =
        harness
            .manager
            .utter_for_key(&harness.token, queued("key two"), Some(KeySeq::new(2)));
    let unkeyed = harness
        .manager
        .utter_for_key(&harness.token, queued("a focus"), None);
    assert_eq!(recv_started(&harness.started), "key two");
    harness.finish.send(()).unwrap();
    assert_eq!(recv_started(&harness.started), "a focus");
    harness.finish.send(()).unwrap();

    assert_eq!(
        harness.endings_before_a_marker(),
        vec![
            (earlier, UtteranceEnding::Cancelled),
            (later, UtteranceEnding::Completed),
            (unkeyed, UtteranceEnding::Completed),
        ]
    );
}

/// Utterances Core names stale are dropped where the queue holds them: a
/// waiting one ends cancelled, unspoken, while the one being spoken and
/// one not named are heard; then a named one being spoken is stopped. An
/// id the queue no longer holds is ignored. Core names its own ids, which
/// never meet the manager's.
#[test]
fn named_stale_utterances_are_dropped_where_the_queue_holds_them() {
    let harness = control_manager();
    let playing = CallerUtteranceId::FIRST;
    let (stale, kept) = (playing.next(), playing.next().next());
    let key = KeySeq::new(1);
    harness.manager.utter_as(
        &harness.token,
        playing,
        said("playing"),
        (key, TRACE),
        &by(),
    );
    assert_eq!(recv_started(&harness.started), "playing");
    harness
        .manager
        .utter_as(&harness.token, stale, said("stale"), (key, TRACE), &by());
    harness
        .manager
        .utter_as(&harness.token, kept, said("kept"), (key, TRACE), &by());

    harness
        .manager
        .control()
        .drop_utterances(vec![stale.id(), UtteranceId(99)], &by());
    harness.finish.send(()).unwrap();
    assert_eq!(recv_started(&harness.started), "kept");
    // Its ending first, so that nothing but the named one is handed on.
    harness.recorder.endings_through(playing.id());
    harness
        .manager
        .control()
        .drop_utterances(vec![kept.id()], &by());

    let own = harness.manager.utter(&harness.token, queued("own"));
    assert_eq!(
        own.caller(),
        None,
        "the manager's own ids are apart: {own:?}"
    );
    assert_eq!(recv_started(&harness.started), "own");
    harness.finish.send(()).unwrap();
    assert_eq!(
        harness.endings_before_a_marker(),
        vec![
            (playing.id(), UtteranceEnding::Completed),
            (stale.id(), UtteranceEnding::Cancelled),
            (kept.id(), UtteranceEnding::Cancelled),
            (own, UtteranceEnding::Completed),
        ]
    );
}

/// Shift pauses speech where it is: its ending waits until it is resumed.
/// Speech arriving while paused cancels what was paused, which ends the
/// pause. Each pause and resume is reported once applied.
#[test]
fn a_pause_holds_speech_until_resumed_and_new_speech_cancels_it() {
    let mut harness = control_manager();
    let held = harness.manager.utter(&harness.token, queued("held"));
    assert_eq!(recv_started(&harness.started), "held");
    // Queued behind it before the pause, so its synthesis starting shows
    // the synth thread has finished with "held"; it fails at once, so the
    // queue thread, which waits for a synthesis in progress, is free again.
    let after = harness.manager.utter(&harness.token, queued("fail"));
    assert!(
        harness.manager.control().toggle_pause(),
        "the queue took the toggle"
    );
    // The pause reaches the mixer through the queue thread, the audio
    // through the synth thread; once the pause is reported applied, audio
    // sent after it is ordered after it at the mixer.
    assert_eq!(harness.recorder.pauses(1), [true]);
    harness.finish.send(()).unwrap();
    assert_eq!(
        harness
            .returned
            .recv_timeout(STEP_TIMEOUT)
            .expect("synth returned"),
        "held"
    );
    // The synth thread hands an utterance's last audio and its end to the
    // mixer after the driver returns, and only then takes the next, whose
    // failure the mixer reports at once, paused or not, so once it is
    // reported the mixer holds "held"'s end.
    assert_eq!(recv_started(&harness.started), "fail");
    let failed = (
        after,
        UtteranceEnding::Failed("synthesis failed: asked to fail".to_owned()),
    );
    assert_eq!(
        harness.recorder.endings_through(after),
        std::slice::from_ref(&failed)
    );
    // The evidence that "held" would have ended by now were it not paused:
    // its end is at the mixer, and 100 ms of audio on another source of the
    // same mixer, given after it, has played to the end, and the mixer
    // mixes every source into the same frames.
    play_to_the_end(
        &mut harness.probe,
        &harness.probe_ended,
        Duration::from_millis(100),
    );
    assert_eq!(
        harness.recorder.ended_so_far(),
        std::slice::from_ref(&failed),
        "held while paused"
    );
    assert!(
        harness.manager.control().toggle_pause(),
        "the queue took the toggle"
    );
    assert_eq!(
        harness.recorder.endings_through(held),
        [failed, (held, UtteranceEnding::Completed)]
    );

    let paused = harness.manager.utter(&harness.token, queued("paused"));
    assert_eq!(recv_started(&harness.started), "paused");
    assert!(
        harness.manager.control().toggle_pause(),
        "the queue took the toggle"
    );
    let next = harness.manager.utter(&harness.token, queued("next"));
    assert_eq!(recv_started(&harness.started), "next");
    harness.finish.send(()).unwrap();
    assert_eq!(
        harness.endings_before_a_marker(),
        vec![
            (held, UtteranceEnding::Completed),
            (
                after,
                UtteranceEnding::Failed("synthesis failed: asked to fail".to_owned())
            ),
            (paused, UtteranceEnding::Cancelled),
            (next, UtteranceEnding::Completed),
        ]
    );
    // The marker was spoken after every toggle, so every toggle's report
    // came before its end.
    assert_eq!(harness.recorder.pauses_so_far(), [true, false, true, false]);
}
