//! The keyboard hook's view of the window in front, derived from Core's
//! records after each step ([`crate::Reducer::hook_view`]): its window from the foreground
//! object, whether keys are held there from its program's level against
//! Core's own, its focus text from the committed focus while it is watched,
//! and the switches away Core handled.

use verbatim_model::{FocusTextKind, HookForeground, KeySeq, Pid, Role, WindowHandle};
use verbatim_protocol::peer::batch::{Done, StepOutcome};
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{
    ListenerTell, ProcessKey, PropertyReads, ServedBy, WinEvent, fixtures,
};

use super::behaviours::{commits_ancestry, commits_in, control};
use super::caret::edit_field_in;
use super::effects::at;
use super::inputs::{activated, gains, plain, windowed};
use super::rig::Rig;
use super::{APP, INTEGRITY};
use crate::machinery::jobs::work::FocusWindowRead;
use crate::probe::Job;
use crate::{Cx, Input, Integrity, KeyState, Peer};

/// Core's own level, and a program's, when each is medium.
const MEDIUM: Integrity = Integrity::Level(INTEGRITY);

/// The view of the application's window 1 with its edit field focused,
/// the hook holding keys there or not, after no switch away.
const fn field(holds_keys: bool) -> HookForeground {
    HookForeground {
        window: WindowHandle::of::<1>(),
        holds_keys,
        focus_text: FocusTextKind::Field,
        keyboard_thread: None,
        desktop_switches: 0,
    }
}

/// The view Core's shell would publish now.
fn view(rig: &Rig) -> Option<HookForeground> {
    rig.reducer.hook_view()
}

/// The application's edit field focused, Core's level read as `own` and
/// the application's as `level`.
fn edit_field_at(own: Integrity, level: Integrity) -> Rig {
    edit_field_in(Rig::listening_at(own, APP, level))
}

/// Until the foreground steps write the foreground object, there is no
/// view: none before the first commit, and none while that commit's read
/// of the window in front is out; a plain window in front then holds
/// nothing.
#[test]
fn no_view_until_the_foreground_steps_write_and_a_plain_window_holds_nothing() {
    let mut rig = Rig::listening_with(&[APP]);
    assert_eq!(view(&rig), None);
    rig.in_front = Some(FocusWindowRead::Desktop(WindowHandle::of::<5>()));
    let did = gains(&mut rig, 3, (&[], ReaderCrossingWalkEnd::Exhausted), 3);
    let read = [
        "ask Listener Read Ancestors",
        "ask 40 Read",
        "ask 40 Follow",
        "work FocusWindow(Foreground)",
        "ask Listener Read",
    ];
    assert_eq!(did, read);
    assert_eq!(view(&rig), None, "the read of the window in front is out");
    let desktop = plain(fixtures::node_read(5, 5, PropertyReads::default()));
    let steps = vec![StepOutcome::Done(Done::Read(desktop))];
    let did = rig.answer(Peer::Listener, super::inputs::answered(steps));
    assert_eq!(did, ["stop all speech", "say c3"]);
    let plain = HookForeground {
        window: WindowHandle::of::<5>(),
        holds_keys: false,
        focus_text: FocusTextKind::None,
        keyboard_thread: None,
        desktop_switches: 0,
    };
    assert_eq!(view(&rig), Some(plain));
}

/// Keys are held only where the program's level is no higher than Core's,
/// and neither is unreadable (the old app's
/// `keys_are_held_only_for_a_window_of_no_higher_integrity`).
#[test]
fn keys_are_held_only_for_a_window_of_no_higher_integrity() {
    const LOW: Integrity = Integrity::Level(0x1000);
    const HIGH: Integrity = Integrity::Level(0x3000);
    const UNREADABLE: Integrity = Integrity::Unreadable;
    let cases = [
        (MEDIUM, MEDIUM, true),
        (LOW, MEDIUM, true),
        (HIGH, HIGH, true),
        (HIGH, MEDIUM, false),
        (UNREADABLE, MEDIUM, false),
        (MEDIUM, UNREADABLE, false),
    ];
    for (program, own, holds) in cases {
        let rig = edit_field_at(own, program);
        assert_eq!(view(&rig), Some(field(holds)), "{program:?} under {own:?}");
    }
}

/// Keys are not held either where Windows lets no one open the program of the
/// window in front, or where that program could not be read. The window in front is
/// gone here once it is read, so the focus's outermost ancestor stands for it.
#[test]
fn no_key_is_held_for_a_window_of_a_program_not_opened_or_not_read() {
    let of_app = ServedBy::Process(ProcessKey::Run(APP.run()));
    let unopenable = ServedBy::Process(ProcessKey::Unopenable(Pid::of::<41>()));
    let cases = [
        (of_app, true),
        (unopenable, false),
        (ServedBy::Unreadable, false),
    ];
    for (served, holds) in cases {
        let field_read = control(1, Role::Document, "RichEditD2DPT", Some(true));
        let above = control(2, Role::Pane, "Pane", None);
        let above = windowed(above, |window| window.process = served);
        let rig = Rig::listening_with(&[APP]);
        let (rig, _) = commits_in(rig, field_read, vec![above], "c1 Document alpha");
        assert_eq!(view(&rig), Some(field(holds)), "{served:?}");
    }
}

/// A focused button has no text, so no caret key is held.
#[test]
fn a_focused_button_has_no_text() {
    let read = control(1, Role::Button, "Button", None);
    let (rig, _) = commits_ancestry(read, Vec::new(), "c1 Button");
    let button = HookForeground {
        focus_text: FocusTextKind::None,
        ..field(true)
    };
    assert_eq!(view(&rig), Some(button));
}

/// A job holding Down's key that says what became of it once the
/// application answers.
fn holding() -> Job {
    Job::new("holding", |mut cx: Cx| async move {
        let _ = cx.ask(&at(APP, 1), super::effects::plan().0).await;
        cx.say(format!("{:?}", cx.key_state()));
        Ok(())
    })
}

/// A switch away from the user's desktop raises the count in the same
/// step that drops the held key, which its job then finds dropped; a
/// switch to the user's desktop leaves both (the old app's
/// `input_desktop_tests` of the count).
#[test]
fn a_switch_away_counts_with_the_dropping_of_the_held_keys() {
    for open in [true, false] {
        let mut rig = edit_field_at(MEDIUM, MEDIUM);
        let key = super::keys::held_by_the_hook(&rig, 1);
        let job = crate::commands::Resolved::Runs(holding().into());
        assert_eq!(rig.step(Input::Pressed(key, job)), ["ask 40 Activate"]);
        let switch = WinEvent::DesktopSwitch {
            input_desktop_open: open,
        };
        let switch = fixtures::win(switch, fixtures::client(1));
        rig.heard(ListenerTell::WinEvent(switch)).nothing();
        let state = rig.reducer.core().keys().state(KeySeq::new(1));
        let switches = view(&rig).map(|view| view.desktop_switches);
        if open {
            assert_eq!((state, switches), (KeyState::Held, Some(0)));
            continue;
        }
        assert_eq!((state, switches), (KeyState::Dropped, Some(1)));
        assert_eq!(rig.answer(APP, activated()), ["say Some(Dropped)"]);
        let pumped = rig.pass(crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY);
        assert_eq!(pumped, [super::drain::reads(&[1])]);
        let said = super::drain::accepts(&mut rig, &[1]);
        assert_eq!(said, super::drain::SWITCHED);
        rig.step(super::inputs::utterance_ended(2)).nothing();
    }
}

/// A key held as the focus's outpost ends keeps the view holding keys,
/// since whether Windows drops a key Core sends depends on the program's
/// level, not on its outpost: were the view to stop holding, keys typed
/// next would reach the application before the held one.
/// The program's record keeps the level through the outpost's
/// end and run again; the focus's text goes with its watch until the
/// reattach.
#[test]
fn a_key_held_as_the_focuss_outpost_ends_keeps_keys_held() {
    let mut rig = edit_field_at(MEDIUM, MEDIUM);
    let key = super::keys::held_by_the_hook(&rig, 1);
    let job = crate::commands::Resolved::Runs(holding().into());
    assert_eq!(rig.step(Input::Pressed(key, job)), ["ask 40 Activate"]);
    let ended = rig.step(Input::PipeEnded(rig.generation(APP)));
    assert_eq!(ended, ["close gone", "say Some(Held)", "keys held 1"]);
    let detached = HookForeground {
        focus_text: FocusTextKind::None,
        ..field(true)
    };
    assert_eq!(view(&rig), Some(detached), "its outpost is ending");
    assert_eq!(
        rig.pass(std::time::Duration::ZERO),
        ["open 40", "launch Outpost"]
    );
    assert_eq!(view(&rig), Some(detached), "opened again, still detached");
    assert_eq!(rig.ready(APP), ["assign 40", "ask 40 Read"]);
    assert_eq!(super::inputs::refinds(&mut rig, 1, 1), ["ask 40 Follow"]);
    assert_eq!(view(&rig), Some(field(true)), "reattached");
    assert_eq!(
        rig.decided(),
        [
            "ended 40.1",
            "watch by request 2 of 40.1 ended Unanswered(ReaderEnded)",
            "exited 40.1 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}

/// A key held but still queued behind another job as the focus's outpost
/// ends keeps the view holding keys too: with a key outstanding the hook
/// defers what is typed next behind it, so nothing overtakes it, and its
/// 150 ms release sends it with those keys behind it, in order.
#[test]
fn a_key_queued_as_the_focuss_outpost_ends_goes_by_its_release_with_the_keys_behind_it() {
    let mut rig = edit_field_at(MEDIUM, MEDIUM);
    rig.up(super::OTHER);
    let busy = rig.probe(|cx| super::inputs::ask(cx, super::OTHER, 1));
    assert_eq!(busy, ["ask 50 Activate"]);
    let key = super::keys::held_by_the_hook(&rig, 1);
    let job = crate::commands::Resolved::Runs(holding().into());
    rig.step(Input::Pressed(key, job)).nothing();
    let ended = rig.step(Input::PipeEnded(rig.generation(APP)));
    assert_eq!(ended, ["close gone"]);
    assert_eq!(view(&rig), Some(field(true)), "its outpost is ending");
    let gated = verbatim_input::HoldPermit::gate(view(&rig), true);
    let gated = gated.expect("the view lets keys be deferred behind the held one");
    let composes = || Ok::<_, std::convert::Infallible>(false);
    let permit = verbatim_input::HoldPermit::for_window(gated, gated.window, 0x41, composes);
    assert_eq!(permit, Ok(verbatim_input::HoldPermit::HoldAndDefer));
    rig.step(super::keys::deferred(0x41, true)).nothing();
    rig.step(super::keys::deferred(0x41, false)).nothing();
    rig.pass(std::time::Duration::from_millis(149)).nothing();
    let released = rig.pass(std::time::Duration::from_millis(1));
    assert_eq!(released, ["keys held 1, down 65, up 65"]);
    let did = rig.answer(super::OTHER, super::inputs::activated());
    assert_eq!(did, ["say Ok(None)", "say Some(Sent)"]);
    let relaunched = rig.pass(std::time::Duration::ZERO);
    assert_eq!(relaunched, ["open 40", "launch Outpost"]);
    let detached = HookForeground {
        focus_text: FocusTextKind::None,
        ..field(true)
    };
    assert_eq!(view(&rig), Some(detached), "its end taken in turn");
    assert_eq!(
        rig.decided(),
        [
            "ended 40.1",
            "watch by request 2 of 40.1 ended Unanswered(ReaderEnded)",
            "exited 40.1 Deliberate(PipeClosed)"
        ]
    );
    assert_eq!(rig.ended(), ["40 Deliberate(PipeClosed)"]);
}
