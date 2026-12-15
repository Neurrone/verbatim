//! Speech dropped, spared or held: a cancel, a stale focus, an expired one and a
//! pause.

use std::time::Duration;

use verbatim_model::{
    CallerUtteranceId, FocusNow, KeySeq, NodeId, ObjectKey, TraceId, UtteranceEnding, UtteranceId,
};

use crate::rig::{STEP_TIMEOUT, control_manager, queued, recv_started, said};
use crate::{about, play_to_the_end};

/// A cancel wakes a driver waiting for its synthesizer, which has pushed no
/// audio yet, through the waker it registered, so the utterance ends
/// cancelled with nothing woken at intervals to look.
#[test]
fn a_cancel_wakes_a_driver_waiting_for_its_synthesizer() {
    let harness = control_manager();
    let waiting = harness.manager.speak(&harness.token, queued("wait"));
    assert_eq!(recv_started(&harness.started), "wait");

    harness.manager.control().cancel();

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
            .speak_for_key(&harness.token, queued("key one"), Some(KeySeq::new(1)));
    let later =
        harness
            .manager
            .speak_for_key(&harness.token, queued("key two"), Some(KeySeq::new(2)));
    let unkeyed = harness
        .manager
        .speak_for_key(&harness.token, queued("a focus"), None);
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

/// Speech for a focus the user has left is dropped, with everything queued
/// before it, as NVDA drops expired focus speech; speech after it stays.
#[test]
fn expired_focus_speech_is_dropped_with_what_came_before_it() {
    let harness = control_manager();
    let first = harness
        .manager
        .speak(&harness.token, about("first control", 1));
    assert_eq!(recv_started(&harness.started), "first control");
    let second = harness
        .manager
        .speak(&harness.token, about("second control", 2));
    let message = harness.manager.speak(&harness.token, queued("a message"));

    // Focus is now on node 3, inside nothing: both controls have expired.
    harness.manager.control().drop_expired(FocusNow {
        focus: ObjectKey::of_id(NodeId::new(3)),
        ancestors: Vec::new(),
        foreground: None,
        menu_item_of_focus: None,
        replaced: Vec::new(),
    });

    assert_eq!(recv_started(&harness.started), "a message");
    harness.finish.send(()).unwrap();
    assert_eq!(
        harness.endings_before_a_marker(),
        vec![
            (first, UtteranceEnding::Cancelled),
            (second, UtteranceEnding::Cancelled),
            (message, UtteranceEnding::Completed),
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
    harness.manager.say_as(
        &harness.token,
        playing,
        said("playing"),
        (key, TraceId::mint()),
    );
    assert_eq!(recv_started(&harness.started), "playing");
    harness
        .manager
        .say_as(&harness.token, stale, said("stale"), (key, TraceId::mint()));
    harness
        .manager
        .say_as(&harness.token, kept, said("kept"), (key, TraceId::mint()));

    harness
        .manager
        .control()
        .drop_utterances(vec![stale.id(), UtteranceId(99)]);
    harness.finish.send(()).unwrap();
    assert_eq!(recv_started(&harness.started), "kept");
    // Its ending first, so that nothing but the named one is handed on.
    harness.recorder.endings_through(playing.id());
    harness.manager.control().drop_utterances(vec![kept.id()]);

    let own = harness.manager.speak(&harness.token, queued("own"));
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

/// The focus taken silently under a new node: the old node's speech,
/// playing, and the new node's, waiting, are both heard, the old node
/// named as replaced by the new, the same object.
#[test]
fn focus_speech_of_a_replaced_node_and_of_its_replacement_is_heard() {
    let harness = control_manager();
    let old = harness.manager.speak(&harness.token, about("old node", 1));
    assert_eq!(recv_started(&harness.started), "old node");
    let new = harness.manager.speak(&harness.token, about("new node", 2));
    harness.manager.control().drop_expired(FocusNow {
        focus: ObjectKey::of_id(NodeId::new(2)),
        ancestors: Vec::new(),
        foreground: None,
        menu_item_of_focus: None,
        replaced: vec![ObjectKey::of_id(NodeId::new(1))],
    });
    harness.finish.send(()).unwrap();
    assert_eq!(recv_started(&harness.started), "new node");
    harness.finish.send(()).unwrap();
    assert_eq!(
        harness.endings_before_a_marker(),
        vec![
            (old, UtteranceEnding::Completed),
            (new, UtteranceEnding::Completed),
        ]
    );
}

/// Shift pauses speech where it is: its ending waits until it is resumed.
/// Speech arriving while paused cancels what was paused, which ends the
/// pause. Each pause and resume is reported once applied.
#[test]
fn a_pause_holds_speech_until_resumed_and_new_speech_cancels_it() {
    let mut harness = control_manager();
    let held = harness.manager.speak(&harness.token, queued("held"));
    assert_eq!(recv_started(&harness.started), "held");
    // Queued behind it before the pause, so its synthesis starting shows
    // the synth thread has finished with "held"; it fails at once, so the
    // queue thread, which waits for a synthesis in progress, is free again.
    let after = harness.manager.speak(&harness.token, queued("fail"));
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

    let paused = harness.manager.speak(&harness.token, queued("paused"));
    assert_eq!(recv_started(&harness.started), "paused");
    assert!(
        harness.manager.control().toggle_pause(),
        "the queue took the toggle"
    );
    let next = harness.manager.speak(&harness.token, queued("next"));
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

/// Waiting focus speech is judged when its turn comes, as NVDA judges it:
/// valid speech queued ahead of expired speech is still spoken.
#[test]
fn waiting_focus_speech_is_judged_when_its_turn_comes() {
    let harness = control_manager();
    let message = harness.manager.speak(&harness.token, queued("a message"));
    assert_eq!(recv_started(&harness.started), "a message");
    let current = harness
        .manager
        .speak(&harness.token, about("the new focus", 3));
    let left = harness
        .manager
        .speak(&harness.token, about("a control left behind", 2));
    harness.manager.control().drop_expired(FocusNow {
        focus: ObjectKey::of_id(NodeId::new(3)),
        ancestors: Vec::new(),
        foreground: None,
        menu_item_of_focus: None,
        replaced: Vec::new(),
    });

    harness.finish.send(()).unwrap();
    assert_eq!(recv_started(&harness.started), "the new focus");
    harness.finish.send(()).unwrap();
    assert_eq!(
        harness.endings_before_a_marker(),
        vec![
            (message, UtteranceEnding::Completed),
            (current, UtteranceEnding::Completed),
            (left, UtteranceEnding::Cancelled),
        ]
    );
}

/// A cancel ends everything handed on at once, though the mixer reports
/// the endings a little later: a focus change in between must not find the
/// cancelled speech expired and stop speech handed on since.
#[test]
fn a_focus_change_just_after_a_cancel_spares_speech_handed_on_since() {
    let harness = control_manager();
    let left = harness
        .manager
        .speak(&harness.token, about("a control left behind", 1));
    assert_eq!(recv_started(&harness.started), "a control left behind");
    let control = harness.manager.control();
    control.cancel();
    let dialog = harness.manager.speak(&harness.token, queued("a dialog"));
    control.drop_expired(FocusNow {
        focus: ObjectKey::of_id(NodeId::new(3)),
        ancestors: vec![ObjectKey::of_id(NodeId::new(2))],
        foreground: None,
        menu_item_of_focus: None,
        replaced: Vec::new(),
    });
    assert_eq!(recv_started(&harness.started), "a dialog");
    harness.finish.send(()).unwrap();
    assert_eq!(
        harness.endings_before_a_marker(),
        vec![
            (left, UtteranceEnding::Cancelled),
            (dialog, UtteranceEnding::Completed),
        ]
    );
}
