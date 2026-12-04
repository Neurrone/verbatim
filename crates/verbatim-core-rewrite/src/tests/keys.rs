//! The key line: held strokes, what is deferred behind them, and the
//! release.

use std::time::Duration;

use verbatim_model::KeySeq;
use verbatim_model::peer::Time;
use verbatim_model::stroke::{HeldStroke, Stroke};

use super::{APP, Rig, activated, ask};
use crate::probe::Stage;
use crate::{Ended, Input, Press};

fn stroke(vk: u16) -> Stroke {
    Stroke {
        vk,
        scan_code: 0,
        extended: false,
        sequence: 0,
    }
}

/// The press of key `key` at the start, which the hook held.
pub(super) fn held(key: u16) -> Press {
    let held = HeldStroke {
        stroke: stroke(key),
        modifiers: Vec::new(),
    };
    Press::new(KeySeq::new(u64::from(key)), Some(held), Time(0))
}

fn deferred(vk: u16, pressed: bool) -> Input {
    Input::Deferred {
        stroke: stroke(vk),
        pressed,
    }
}

fn passes(rig: &mut Rig, key: u64) {
    rig.apply(move |core| core.pass(KeySeq::new(key)));
}

#[test]
fn a_passed_key_goes_with_what_is_deferred_behind_it_up_to_the_next() {
    let mut rig = Rig::new();
    rig.step(Input::Pressed(held(1)));
    rig.step(deferred(1, false));
    rig.step(deferred(65, true));
    rig.step(Input::Pressed(held(2)));
    rig.step(deferred(2, false));
    assert_eq!(rig.took(), [""; 0]);
    passes(&mut rig, 1);
    assert_eq!(rig.took(), ["keys held 1, up 1, down 65"]);
    passes(&mut rig, 2);
    assert_eq!(rig.took(), ["keys held 2, up 2"]);
}

#[test]
fn a_key_passed_behind_an_unsent_one_goes_with_it_in_press_order() {
    let mut rig = Rig::new();
    rig.step(Input::Pressed(held(1)));
    rig.step(Input::Pressed(held(2)));
    passes(&mut rig, 2);
    assert_eq!(rig.took(), [""; 0]);
    passes(&mut rig, 1);
    assert_eq!(rig.took(), ["keys held 1, held 2"]);
}

#[test]
fn a_deferred_key_with_none_held_ahead_of_it_goes_at_once() {
    let mut rig = Rig::new();
    rig.step(deferred(65, true));
    assert_eq!(rig.took(), ["keys down 65"]);
}

/// The release acts whatever job is the front, and the job then finds its
/// key sent.
#[test]
fn a_held_key_is_released_150_ms_after_its_press() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.probe(|cx| ask(cx, Stage::Read, APP, 1));
    rig.took();
    rig.step(Input::Pressed(held(1)));
    rig.step(deferred(65, true));
    rig.pass(Duration::from_millis(149));
    assert_eq!(rig.took(), [""; 0]);
    rig.pass(Duration::from_millis(1));
    assert_eq!(rig.took(), ["keys held 1, down 65"]);
    assert!(!rig.driver.core().keys().holds(KeySeq::new(1)));
    rig.answer(APP, activated());
    rig.took();
    passes(&mut rig, 1);
    assert_eq!(rig.took(), [""; 0]);
}

/// The time is the press's own, however late Core takes it.
#[test]
fn a_held_key_taken_late_is_released_150_ms_after_its_press() {
    let mut rig = Rig::new();
    rig.pass(Duration::from_millis(100));
    rig.step(Input::Pressed(held(1)));
    rig.pass(Duration::from_millis(49));
    assert_eq!(rig.took(), [""; 0]);
    rig.pass(Duration::from_millis(1));
    assert_eq!(rig.took(), ["keys held 1"]);
}

#[test]
fn a_reset_drops_the_held_keys_and_those_behind_them() {
    let mut rig = Rig::new();
    rig.step(Input::Pressed(held(1)));
    rig.step(deferred(65, true));
    rig.step(Input::KeysReset);
    rig.pass(Duration::from_secs(1));
    passes(&mut rig, 1);
    assert_eq!(rig.took(), [""; 0]);
    rig.step(deferred(66, true));
    assert_eq!(rig.took(), ["keys down 66"]);
}

/// A key passed in a change is sent ahead of what the change asks after it.
#[test]
fn a_key_is_sent_before_the_request_asked_after_it() {
    let mut rig = Rig::new();
    rig.up(APP);
    rig.step(Input::Pressed(held(1)));
    rig.probe(|mut cx| async move {
        cx.apply(|core| core.pass(KeySeq::new(1))).await;
        ask(cx, Stage::Caret, APP, 1).await;
        Ended::Done
    });
    assert_eq!(rig.took(), ["keys held 1", "ask 40 Activate"]);
}
