//! The unsent keys: held strokes, what is deferred behind them, and the
//! release.

use crate::Drain;
use crate::commands::{Chord, Emulated, Pressed, Refused, Resolved};
use std::time::Duration;

use verbatim_input::HoldPermit;
use verbatim_model::stroke::{HeldStroke, Stroke};
use verbatim_model::{GestureId, KeySeq};
use verbatim_protocol::cause::SeenKey;
use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::{ListenerTell, WinEvent};
use verbatim_protocol::peer::{Time, fixtures, step};

use super::effects::at;
use super::inputs::{activated, ask, says};
use super::rig::Did;
use super::rig::Rig;
use super::{APP, OTHER};
use crate::probe::{self, Job};
use crate::{Cx, Defect, Input, KeySpeech, KeyState, Peer, Press};

fn stroke(vk: u16) -> Stroke {
    Stroke {
        vk,
        scan_code: 0,
        extended: false,
        sequence: 0,
    }
}

/// The press of key `key` at `at`, which the hook held.
pub(super) fn held(key: u16, at: Time) -> Press {
    let held = HeldStroke {
        stroke: stroke(key),
        modifiers: Vec::new(),
    };
    Press::new(
        KeySeq::new(u64::from(key)),
        crate::Goes::held(held),
        at,
        KeySpeech::Untouched,
        false,
    )
}

pub(super) fn deferred(vk: u16, pressed: bool) -> Input {
    Input::Deferred {
        stroke: stroke(vk),
        pressed,
        key: pressed.then(|| KeySeq::new(u64::from(vk))),
    }
}

/// Down's virtual-key code.
const VK_DOWN: u16 = 0x28;

/// The press of caret key `key` now, held as the keyboard hook holds it:
/// decided against the view Core's shell publishes after the last step,
/// through the hook's own permit, with the view's window in front. It
/// fails where the hook would hold nothing, so a test of a held caret key
/// cannot hold one the hook never would.
#[track_caller]
pub(super) fn held_by_the_hook(rig: &Rig, key: u16) -> Press {
    let view = HoldPermit::gate(rig.reducer.hook_view(), false);
    let view = view.unwrap_or_else(|| panic!("Core's view holds no key: {view:?}"));
    let composes = || Ok::<_, std::convert::Infallible>(false);
    let permit = HoldPermit::for_window(view, view.window, VK_DOWN, composes);
    assert_eq!(
        permit,
        Ok(HoldPermit::HoldAndDefer),
        "Core's view holds no caret key: {view:?}"
    );
    held(key, rig.now)
}

/// The listener tells of a switch away from the user's input desktop,
/// which drops every key not yet sent: the one way Core's unsent keys are
/// dropped while it runs.
#[track_caller]
pub(super) fn switch_away(rig: &mut Rig) -> Did {
    rig.heard(super::drain::switch())
}

/// Key `key` is pressed now, which the hook holds for `job`.
#[track_caller]
pub(super) fn press(rig: &mut Rig, key: u16, job: Job) -> Did {
    let press = held(key, rig.now);
    rig.step(Input::Pressed(press, Resolved::Runs(job.into())))
}

/// Passes its key after a read, as a caret key does, and then asks for the
/// watch.
fn caret() -> Job {
    Job::new("caret", |mut cx: Cx| async move {
        let _ = cx.ask(&at(APP, 1), super::effects::plan().0).await;
        let state = cx.key_state();
        let state = state.expect("it is held");
        let _ = cx.send_key();
        cx.call(&at(OTHER, 1), super::effects::plan().0, probe::answered)
            .keep(|core, call| core.features.probe.keep_call(Some(call)));
        cx.say(format!("{state:?}"));
        Ok(())
    })
}

/// A rig whose front job waits for an answer of the application's, with both
/// applications served.
fn busy() -> Rig {
    let mut rig = Rig::with(&[APP, OTHER]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    rig
}

fn state(rig: &Rig, key: u64) -> KeyState {
    rig.reducer.core().keys().state(KeySeq::new(key))
}

#[test]
fn a_passed_key_goes_with_what_is_deferred_behind_it_up_to_the_next() {
    let mut rig = busy();
    press(&mut rig, 1, caret()).nothing();
    rig.step(deferred(1, false)).nothing();
    rig.step(deferred(65, true)).nothing();
    press(&mut rig, 2, caret()).nothing();
    rig.step(deferred(2, false)).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "ask 40 Activate"]
    );
    let sent = [
        "keys held 1, up 1, down 65",
        "ask 50 Activate",
        "say Held",
        "ask 40 Activate",
    ];
    assert_eq!(
        rig.answer(APP, activated()),
        sent,
        "the key goes before the watch"
    );
    let did = [
        "keys held 2, up 2",
        "ask 50 Activate",
        "say Held",
        "cancel 50 Withdrawn",
    ];
    assert_eq!(rig.answer(APP, activated()), did);
}

/// A key pressed while it waits silences what it says then.
#[test]
fn speech_is_fenced_by_the_last_key_before_its_job_arrived() {
    let mut rig = Rig::with(&[APP]);
    let press = |key| {
        Input::Pressed(
            Press::new(
                KeySeq::new(key),
                crate::Goes::NOT_NOW,
                Time(key),
                KeySpeech::Untouched,
                false,
            ),
            Resolved::Refused(Refused::Unbound),
        )
    };
    rig.step(press(1)).nothing();
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    rig.step(press(2)).nothing();
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    assert_eq!(rig.latest_key, KeySeq::new(1));
    // The latency line's is the last Core took, as it is said.
    assert_eq!(rig.last_key, SeenKey::Pressed(Time(2)));
}

/// What is said before any press has no last key.
#[test]
fn speech_before_any_key_has_no_last_key() {
    let mut rig = Rig::with(&[APP]);
    assert_eq!(
        rig.does(|cx| {
            cx.say("first");
        }),
        ["say first"]
    );
    assert_eq!(rig.last_key, SeenKey::NoneYet);
}

#[test]
fn a_press_no_job_handles_is_sent_at_once() {
    let mut rig = Rig::new();
    assert_eq!(
        rig.step(Input::Pressed(
            held(1, Time(0)),
            Resolved::Refused(Refused::Unbound),
        )),
        ["keys held 1"]
    );
}

/// The first key's job runs what is pending before it passes its key, and the
/// second's ends meanwhile.
#[test]
fn a_key_let_go_behind_an_unsent_one_goes_with_it_in_press_order() {
    let mut rig = busy();
    press(&mut rig, 1, pumps()).nothing();
    press(&mut rig, 2, says("second")).nothing();
    let did = [
        "say Ok(None)",
        "say second",
        "keys held 1, held 2",
        "say resumed",
    ];
    assert_eq!(rig.answer(APP, activated()), did);
}

/// The first key's job still has its key to send after the second's has ended.
#[test]
fn a_job_that_ends_sends_no_key_held_before_its_own() {
    let mut rig = busy();
    let pumps = Job::new("pumps", |mut cx: Cx| async move {
        cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
        let state = cx.key_state();
        cx.say(format!("{state:?}"));
        Ok(())
    });
    press(&mut rig, 1, pumps).nothing();
    press(&mut rig, 2, says("second")).nothing();
    let did = [
        "say Ok(None)",
        "say second",
        "say Some(Held)",
        "keys held 1, held 2",
    ];
    assert_eq!(rig.answer(APP, activated()), did);
}

#[test]
fn a_deferred_key_with_none_held_ahead_of_it_goes_at_once() {
    let mut rig = Rig::new();
    assert_eq!(rig.step(deferred(65, true)), ["keys down 65"]);
}

/// As NVDA's pass-through script does, runs what is pending before it passes
/// its key.
fn pumps() -> Job {
    Job::new("pumps", |mut cx: Cx| async move {
        cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
        cx.send_key()?;
        cx.say("resumed");
        Ok(())
    })
}

/// Ends without passing its key.
fn returns() -> Job {
    Job::new("returns", |mut cx: Cx| async move {
        let _ = cx.ask(&at(APP, 1), super::effects::plan().0).await;
        Ok(())
    })
}

#[test]
fn a_key_is_sent_in_the_step_that_ends_its_job() {
    let mut rig = busy();
    press(&mut rig, 1, returns()).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "ask 40 Activate"]
    );
    assert_eq!(rig.answer(APP, activated()), ["keys held 1"]);
}

#[test]
fn a_key_let_go_is_sent_before_the_request_asked_next() {
    let mut rig = busy();
    press(&mut rig, 1, returns()).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "ask 40 Activate"]
    );
    rig.probe(|cx| ask(cx, APP, 1)).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        ["keys held 1", "ask 40 Activate"]
    );
    let passes = Job::new("passes", |mut cx: Cx| async move {
        cx.send_key()?;
        ask(cx, APP, 1).await
    });
    assert_eq!(rig.answer(APP, activated()), ["say Ok(None)"]);
    assert_eq!(
        press(&mut rig, 2, passes),
        ["keys held 2", "ask 40 Activate"]
    );
}

/// Has the press's job, waiting in the queue, end one way, with the listener's
/// follow given.
type End = fn(&mut Rig) -> Did;

/// Each way its job can end sends the key once, and the next job runs: what
/// each did, from its press to the other application's answer.
#[test]
fn a_key_goes_once_however_its_job_ends() {
    // What each pass logs, in order.
    let mut each_logged = [
        &[],
        &[],
        &[],
        &[],
        &[],
        &["ended 40 4", "exited 4 Deliberate(PipeClosed)"] as &[&str],
    ]
    .into_iter();
    let mut each_ended = [
        &[],
        &[],
        &[],
        &[],
        &[],
        &["40 Deliberate(PipeClosed)"] as &[&str],
    ]
    .into_iter();
    let ok = "say Ok(None)";
    let held = "keys held 1";
    let next = "say next";
    let said: [&[&str]; 6] = [
        &[ok, "say ends", held, next],
        &[
            ok,
            "ask 40 Activate",
            held,
            "ask 50 Activate",
            "say Held",
            next,
        ],
        &[ok, held, next],
        &[ok, held, next],
        &[
            held,
            ok,
            "ask 40 Activate",
            "ask 50 Activate",
            "say Sent",
            next,
        ],
        &["close gone", ok, held, "ask 50 Activate", "say Held", next],
    ];
    let endings: [(&str, End); 6] = [
        ("ends", |rig| press(rig, 1, says("ends"))),
        ("passes and ends", |rig| press(rig, 1, caret())),
        ("passes twice", |rig| {
            let twice = Job::new("twice", |mut cx: Cx| async move {
                cx.send_key()?;
                cx.send_key()?;
                Ok(())
            });
            press(rig, 1, twice)
        }),
        ("waits for nothing", |rig| {
            rig.defects.push(Defect::StrayWait);
            let stray = Job::new("stray", |_cx| async {
                std::future::pending::<()>().await;
                Ok(())
            });
            press(rig, 1, stray)
        }),
        ("outlasts its key", |rig| {
            press(rig, 1, caret()).and(rig.pass(Duration::from_millis(150)))
        }),
        ("loses its reader", |rig| {
            press(rig, 1, caret()).and(rig.step(Input::PipeEnded(rig.generation(APP))))
        }),
    ];
    for ((name, end), said) in endings.into_iter().zip(said) {
        let mut rig = Rig::with(&[APP, OTHER]);
        assert_eq!(rig.probe(|cx| ask(cx, OTHER, 1)), ["ask 50 Activate"]);
        let mut did = end(&mut rig);
        did.push(rig.step(Input::Probe(says("next"))));
        did.push(rig.answer(OTHER, activated()));
        if !rig.idle() {
            did.push(rig.answer(APP, activated()));
        }
        assert_eq!(did, said, "{name}");
        // Nor does its time running out send it again; a reader that ended
        // is run again.
        let again: &[&str] = if name == "loses its reader" {
            &["open 40", "launch Outpost"]
        } else {
            &[]
        };
        assert_eq!(rig.pass(Duration::from_secs(1)), again, "{name}");
        assert!(rig.idle(), "{name}");
        assert_eq!(rig.decided(), each_logged.next().expect("a pass"));
        assert_eq!(rig.ended(), each_ended.next().expect("a pass"));
    }
}

/// The element it names is gone, so its question is not sent, and its key
/// goes as it gives up.
#[test]
fn an_unsent_caret_key_as_its_reader_ends_goes_once() {
    let mut rig = Rig::listening_with(&[APP, OTHER]);
    rig.tell(EventKind::UiaElementSelected, 7).nothing();
    assert_eq!(rig.probe(|cx| ask(cx, OTHER, 1)), ["ask 50 Activate"]);
    let named = Job::new("caret", |mut cx: Cx| async move {
        let token = cx.read(|core| core.features.probe.elements().to_vec());
        let activate =
            step::Activate {
                subject: Subject::<
                    verbatim_protocol::peer::CoreRef<verbatim_protocol::peer::UiaNode>,
                >::token(
                    &token[0].0, verbatim_protocol::peer::SubjectSeal::fixture()
                )
                .into(),
            };
        let got = cx.ask(&token[0].0, activate).await;
        if got.is_ok() {
            cx.send_key()?;
        }
        Ok(())
    });
    press(&mut rig, 1, named).nothing();
    assert_eq!(
        rig.step(Input::PipeEnded(rig.generation(Peer::Listener))),
        ["close gone"]
    );
    assert_eq!(
        rig.answer(OTHER, activated()),
        ["say Ok(None)", "keys held 1"]
    );
    assert_eq!(rig.pass(Duration::from_secs(1)), ["launch Listener"]);
    assert_eq!(
        rig.decided(),
        ["ended Listener 2", "exited 2 Deliberate(PipeClosed)"]
    );
}

#[test]
fn a_passed_key_takes_a_paused_jobs_key_along() {
    let mut rig = busy();
    press(&mut rig, 1, pumps()).nothing();
    press(&mut rig, 2, caret()).nothing();
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "ask 40 Activate"]
    );
    let did = [
        "keys held 1, held 2",
        "ask 50 Activate",
        "say Held",
        "say resumed",
    ];
    assert_eq!(rig.answer(APP, activated()), did);
}

/// The release acts whatever job is the front, and the job then finds its
/// key sent.
#[test]
fn a_held_key_is_released_150_ms_after_its_press() {
    let mut rig = busy();
    press(&mut rig, 1, caret()).nothing();
    rig.step(deferred(65, true)).nothing();
    rig.pass(Duration::from_millis(149)).nothing();
    assert_eq!(rig.pass(Duration::from_millis(1)), ["keys held 1, down 65"]);
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", "ask 40 Activate"]
    );
    assert_eq!(
        rig.answer(APP, activated()),
        ["ask 50 Activate", "say Sent"]
    );
}

/// The time is the press's own, however late Core takes it.
#[test]
fn a_held_key_taken_late_is_released_150_ms_after_its_press() {
    let mut rig = busy();
    let pressed = held(1, rig.now);
    rig.pass(Duration::from_millis(100)).nothing();
    rig.step(Input::Pressed(pressed, Resolved::Runs(caret().into())))
        .nothing();
    rig.pass(Duration::from_millis(49)).nothing();
    assert_eq!(rig.pass(Duration::from_millis(1)), ["keys held 1"]);
}

/// A switch away drops the held keys and those behind them: its job then
/// finds it dropped, and the keys after it are not held up.
#[test]
fn a_switch_away_drops_the_held_keys_and_those_behind_them() {
    let mut rig = Rig::listening_with(&[APP, OTHER]);
    assert_eq!(rig.probe(|cx| ask(cx, APP, 1)), ["ask 40 Activate"]);
    press(&mut rig, 1, caret()).nothing();
    rig.step(deferred(65, true)).nothing();
    switch_away(&mut rig).nothing();
    assert_eq!(rig.step(deferred(66, true)), ["keys down 66"]);
    press(&mut rig, 2, says("second")).nothing();
    assert_eq!(rig.pass(Duration::from_millis(150)), ["keys held 2"]);
    assert_eq!(
        rig.answer(APP, activated()),
        ["say Ok(None)", &super::drain::reads(&[9])]
    );
    let switched = super::drain::accepts(&mut rig, &[9]);
    let then = [super::drain::SWITCHED.as_slice(), &["ask 40 Activate"]].concat();
    assert_eq!(switched, then);
    assert_eq!(state(&rig, 1), KeyState::Dropped);
    assert_eq!(
        rig.answer(APP, activated()),
        ["ask 50 Activate", "say Dropped", "say second"]
    );
    assert_eq!(state(&rig, 1), KeyState::Sent, "its place is gone");
}

/// Verbatim can open the user's desktop, and no other.
#[test]
fn a_switch_away_from_the_users_desktop_drops_the_held_keys() {
    for open in [true, false] {
        let mut rig = Rig::listening_with(&[APP]);
        assert_eq!(press(&mut rig, 1, caret()), ["ask 40 Activate"]);
        let switch = WinEvent::DesktopSwitch {
            input_desktop_open: open,
        };
        let switch = fixtures::win(switch, fixtures::client(1));
        rig.heard(ListenerTell::WinEvent(switch)).nothing();
        let dropped = if open {
            KeyState::Held
        } else {
            KeyState::Dropped
        };
        assert_eq!(state(&rig, 1), dropped);
    }
}

/// An emulated key run inside a paused job's pump sends its chord among the
/// unsent keys: every held key ahead of it, a paused job's, goes first, as a
/// job that sends its own key sends them (`UnsentKeys::pass`).
#[test]
fn an_emulated_chord_never_overtakes_a_key_held_ahead_of_it() {
    let mut rig = busy();
    let pumps = Job::new("pumps", |mut cx: Cx| async move {
        cx.drain(Drain::Flush(Pressed::fixture().may_flush())).await;
        let state = cx.key_state();
        cx.say(format!("{state:?}"));
        Ok(())
    });
    press(&mut rig, 1, pumps).nothing();
    let chord = Chord::new(Vec::new(), 0x46, 0x21, false);
    let gesture = GestureId::parse("kb:control+f").expect("a gesture");
    let emulated = Emulated::new(gesture, chord.clone());
    let key = held(2, rig.now);
    let job = crate::machinery::commands::Job::Emulate(emulated);
    rig.step(Input::Pressed(key, Resolved::Runs(job.into())))
        .nothing();
    let did = [
        "say Ok(None)".to_owned(),
        "keys held 1".to_owned(),
        format!("press {chord:?}"),
        "say Some(Sent)".to_owned(),
    ];
    assert_eq!(rig.answer(APP, activated()), did);
}
