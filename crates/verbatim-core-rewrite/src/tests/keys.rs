//! The key line: held strokes, what is deferred behind them, and the
//! release.

use std::time::Duration;

use verbatim_model::KeySeq;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::{Item, RequestNumber, Time, fixtures, step};
use verbatim_model::stroke::{HeldStroke, Stroke};
use verbatim_model::tell::Payload;

use super::{APP, OTHER, Rig, activated, ask, says};
use crate::features::RecordKey;
use crate::probe::{Job, Stage};
use crate::{Arrival, Core, Cx, Defect, Ended, Ends, Input, KeyState, Peer, Press, Tag};

fn stroke(vk: u16) -> Stroke {
    Stroke {
        vk,
        scan_code: 0,
        extended: false,
        sequence: 0,
    }
}

/// The press of key `key` at `at`, which the hook held.
fn held(key: u16, at: Time) -> Press {
    let held = HeldStroke {
        stroke: stroke(key),
        modifiers: Vec::new(),
    };
    Press::new(KeySeq::new(u64::from(key)), Some(held), at)
}

fn deferred(vk: u16, pressed: bool) -> Input {
    Input::Deferred {
        stroke: stroke(vk),
        pressed,
    }
}

/// Key `key` is pressed now, which the hook holds for `job`.
pub(super) fn press(rig: &mut Rig, key: u16, job: Job) {
    let press = held(key, rig.now);
    rig.step(Input::Pressed(press, Some(job)));
}

/// Passes its key after a read, as a caret key does, and then asks for the
/// watch.
fn caret() -> Job {
    Job::new("caret", |mut cx: Cx| async move {
        let _ = cx.ask(Stage::Read, APP, super::plan(1).0).await;
        let state = cx.read(Core::key_state).await;
        let state = state.expect("it is held");
        cx.apply(move |core| {
            core.pass();
            let call = core.call(OTHER, super::plan(1).0, RecordKey::Probe, Ends::Never);
            core.features.probe.keep_call(Some(call));
            core.say(format!("{state:?}"));
        })
        .await;
        Ended::Done
    })
}

/// A rig whose front job waits for an answer of the application's, with both
/// applications served.
fn busy() -> Rig {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.up(OTHER);
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    rig.took();
    rig
}

fn state(rig: &Rig, key: u64) -> KeyState {
    rig.driver.core().keys().state(KeySeq::new(key))
}

#[test]
fn a_passed_key_goes_with_what_is_deferred_behind_it_up_to_the_next() {
    let mut rig = busy();
    press(&mut rig, 1, caret());
    rig.step(deferred(1, false));
    rig.step(deferred(65, true));
    press(&mut rig, 2, caret());
    rig.step(deferred(2, false));
    assert_eq!(rig.took(), [""; 0]);
    rig.answer(APP, activated());
    rig.took();
    rig.answer(APP, activated());
    let sent = ["keys held 1, up 1, down 65", "ask 50 Activate"];
    assert_eq!(rig.took()[..2], sent, "the key goes before the watch");
    rig.answer(APP, activated());
    assert!(rig.took().contains(&"keys held 2, up 2".to_owned()));
}

#[test]
fn a_press_no_job_handles_is_sent_at_once() {
    let mut rig = Rig::new();
    rig.step(Input::Pressed(held(1, Time(0)), None));
    assert_eq!(rig.took(), ["keys held 1"]);
}

/// The two jobs wait behind a third, and the second's is replaced.
#[test]
fn a_key_let_go_behind_an_unsent_one_goes_with_it_in_press_order() {
    let mut rig = busy();
    press(&mut rig, 1, caret());
    press(&mut rig, 2, caret().tagged(Tag::MouseMove));
    let newest = says("newest").tagged(Tag::MouseMove).superseding();
    rig.step(Input::Probe(newest));
    assert_eq!(rig.took(), [""; 0]);
    rig.answer(APP, activated());
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(rig.took()[0], "keys held 1, held 2");
}

#[test]
fn a_deferred_key_with_none_held_ahead_of_it_goes_at_once() {
    let mut rig = Rig::new();
    rig.step(deferred(65, true));
    assert_eq!(rig.took(), ["keys down 65"]);
}

/// Ends without passing its key.
fn returns() -> Job {
    Job::new("returns", |mut cx: Cx| async move {
        let _ = cx.ask(Stage::Read, APP, super::plan(1).0).await;
        Ended::Done
    })
}

/// One job is dropped on arrival, one is replaced, and one returns early.
#[test]
fn a_key_is_sent_in_the_step_that_drops_its_job() {
    let mut rig = busy();
    press(
        &mut rig,
        1,
        says("dropped").arriving(|_| Arrival::Drop("dropped")),
    );
    assert_eq!(rig.took(), ["keys held 1"]);
    press(&mut rig, 2, caret().tagged(Tag::MouseMove));
    assert_eq!(rig.took(), [""; 0]);
    let newest = says("newest").tagged(Tag::MouseMove).superseding();
    rig.step(Input::Probe(newest));
    assert_eq!(rig.took(), ["keys held 2"]);
    press(&mut rig, 3, returns());
    rig.answer(APP, activated());
    assert_eq!(
        rig.took(),
        ["say Ok(None)", "say newest", "ask 40 Activate"]
    );
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["keys held 3"]);
}

#[test]
fn a_key_let_go_is_sent_before_the_request_asked_next() {
    let mut rig = busy();
    press(&mut rig, 1, returns());
    rig.answer(APP, activated());
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["keys held 1", "ask 40 Activate"]);
    let passes = Job::new("passes", |mut cx: Cx| async move {
        cx.apply(|core| {
            core.pass();
        })
        .await;
        ask(cx, Stage::Read, APP, 1).await
    });
    rig.answer(APP, activated());
    rig.took();
    press(&mut rig, 2, passes);
    assert_eq!(rig.took(), ["keys held 2", "ask 40 Activate"]);
}

/// Has the press's job, waiting in line, end one way, with the listener's
/// follow given.
type End = fn(&mut Rig, RequestNumber);

/// Each way its job can end sends the key once, and the next job runs.
#[test]
fn a_key_goes_once_however_its_job_ends() {
    let endings: [(&str, End); 9] = [
        ("ends", |rig, _| press(rig, 1, says("ends"))),
        ("passes and ends", |rig, _| press(rig, 1, caret())),
        ("passes twice", |rig, _| {
            let twice = Job::new("twice", |mut cx: Cx| async move {
                cx.apply(|core| {
                    core.pass();
                })
                .await;
                cx.apply(|core| {
                    core.pass();
                })
                .await;
                Ended::Done
            });
            press(rig, 1, twice);
        }),
        ("dropped as it arrives", |rig, _| {
            press(rig, 1, says("").arriving(|_| Arrival::Drop("dropped")));
        }),
        ("replaced", |rig, _| {
            press(rig, 1, caret().tagged(Tag::MouseMove));
            let newest = says("newest").tagged(Tag::MouseMove).superseding();
            rig.step(Input::Probe(newest));
        }),
        ("ended by a switch", |rig, follow| {
            press(rig, 1, says("").leaving("left"));
            rig.foreground(follow, 2);
        }),
        ("waits for nothing", |rig, _| {
            rig.defects.push(Defect::StrayWait);
            let stray = Job::new("stray", |_cx| async {
                std::future::pending::<()>().await;
                Ended::Done
            });
            press(rig, 1, stray);
        }),
        ("outlasts its key", |rig, _| {
            press(rig, 1, caret());
            rig.pass(Duration::from_millis(150));
        }),
        ("loses its reader", |rig, _| {
            press(rig, 1, caret());
            rig.step(Input::PipeEnded(rig.generation(APP)));
        }),
    ];
    for (name, end) in endings {
        let mut rig = Rig::new();
        let follow = rig.listening();
        rig.up(APP);
        rig.up(OTHER);
        rig.probe(|cx| ask(cx, Stage::Read, OTHER, 1));
        end(&mut rig, follow);
        rig.step(Input::Probe(says("next")));
        rig.answer(OTHER, activated());
        if !rig.idle() {
            rig.answer(APP, activated());
        }
        let keys = |rig: &mut Rig| {
            let mut took = rig.took();
            took.retain(|did| did.contains("held 1") || did == "say next");
            took.sort();
            took
        };
        assert_eq!(keys(&mut rig), ["keys held 1", "say next"], "{name}");
        // Nor does its time running out send it again.
        rig.pass(Duration::from_secs(1));
        assert!(keys(&mut rig).is_empty(), "{name}");
        assert!(rig.idle(), "{name}");
    }
}

/// The element it names is gone, so its question is not sent, and its key
/// goes as it gives up.
#[test]
fn a_caret_key_in_line_as_its_reader_ends_goes_once() {
    let mut rig = Rig::new();
    let follow = rig.listening();
    rig.up(APP);
    rig.up(OTHER);
    rig.tell(follow, EventKind::UiaFocus, 7);
    rig.probe(|cx| ask(cx, Stage::Read, OTHER, 1));
    let named = Job::new("caret", |mut cx: Cx| async move {
        let token = cx
            .read(|core| core.features.probe.elements().to_vec())
            .await;
        let activate = step::Activate {
            subject: (&token[0].0).into(),
        };
        let got = cx.ask(Stage::Read, Peer::Listener, activate).await;
        if got.is_ok() {
            cx.apply(|core| {
                core.pass();
            })
            .await;
        }
        Ended::Done
    });
    press(&mut rig, 1, named);
    rig.step(Input::PipeEnded(rig.generation(Peer::Listener)));
    rig.took();
    rig.answer(OTHER, activated());
    assert_eq!(rig.took(), ["say Ok(None)", "keys held 1"]);
    rig.pass(Duration::from_secs(1));
    assert_eq!(rig.took(), ["ask Supervisor Serve Listener"]);
}

/// As NVDA's pass-through script does, the first job runs what is pending
/// before it sends its key.
#[test]
fn a_passed_key_takes_a_paused_jobs_key_along() {
    let mut rig = busy();
    let pumps = Job::new("pumps", |mut cx: Cx| async move {
        cx.run_pending(Stage::Read).await;
        cx.apply(|core| {
            core.pass();
            core.say("resumed");
        })
        .await;
        Ended::Done
    });
    press(&mut rig, 1, pumps);
    press(&mut rig, 2, caret());
    rig.answer(APP, activated());
    rig.took();
    rig.answer(APP, activated());
    let did = [
        "keys held 1, held 2",
        "ask 50 Activate",
        "say Held",
        "say resumed",
    ];
    assert_eq!(rig.took(), did);
}

/// The release acts whatever job is the front, and the job then finds its
/// key sent.
#[test]
fn a_held_key_is_released_150_ms_after_its_press() {
    let mut rig = busy();
    press(&mut rig, 1, caret());
    rig.step(deferred(65, true));
    rig.pass(Duration::from_millis(149));
    assert_eq!(rig.took(), [""; 0]);
    rig.pass(Duration::from_millis(1));
    assert_eq!(rig.took(), ["keys held 1, down 65"]);
    rig.answer(APP, activated());
    rig.took();
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["ask 50 Activate", "say Sent"]);
}

/// The time is the press's own, however late Core takes it.
#[test]
fn a_held_key_taken_late_is_released_150_ms_after_its_press() {
    let mut rig = busy();
    let pressed = held(1, rig.now);
    rig.pass(Duration::from_millis(100));
    rig.step(Input::Pressed(pressed, Some(caret())));
    rig.pass(Duration::from_millis(49));
    assert_eq!(rig.took(), [""; 0]);
    rig.pass(Duration::from_millis(1));
    assert_eq!(rig.took(), ["keys held 1"]);
}

/// Its job then finds it dropped, and the keys after it are not held up.
#[test]
fn a_reset_drops_the_held_keys_and_those_behind_them() {
    let mut rig = busy();
    press(&mut rig, 1, caret());
    rig.step(deferred(65, true));
    rig.step(Input::KeysReset);
    rig.step(deferred(66, true));
    assert_eq!(rig.took(), ["keys down 66"]);
    press(&mut rig, 2, says("second"));
    rig.pass(Duration::from_millis(150));
    assert_eq!(rig.took(), ["keys held 2"]);
    rig.answer(APP, activated());
    rig.took();
    assert_eq!(state(&rig, 1), KeyState::Dropped);
    rig.answer(APP, activated());
    assert_eq!(rig.took(), ["ask 50 Activate", "say Dropped", "say second"]);
    assert_eq!(state(&rig, 1), KeyState::Sent, "its place is gone");
}

/// Verbatim can open the user's desktop, and no other.
#[test]
fn a_switch_away_from_the_users_desktop_drops_the_held_keys() {
    for open in [true, false] {
        let mut rig = Rig::new();
        let follow = rig.listening();
        rig.up(APP);
        press(&mut rig, 1, caret());
        let mut switch = fixtures::tell(EventKind::DesktopSwitch, 1);
        switch.payload = Payload::DesktopSwitch {
            input_desktop_open: open,
        };
        rig.item(Peer::Listener, follow, Item::Event(Box::new(switch)));
        let dropped = if open {
            KeyState::Held
        } else {
            KeyState::Dropped
        };
        assert_eq!(state(&rig, 1), dropped);
    }
}
