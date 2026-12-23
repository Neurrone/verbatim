//! What Core does outside its thread, held against its own lines: a launch, an
//! end of a child, a program watched, and the keyboard hook's view and stop.

use std::num::NonZeroU64;
use std::rc::Rc;

use verbatim_core_rewrite::{ChildKind, Effect, LaunchTicket};
use verbatim_core_shell_logic::act::Act;
use verbatim_core_shell_logic::inbox::{Item, Waking};
use verbatim_core_shell_logic::serve::{Shell, Taken};
use verbatim_model::{FocusTextKind, HookForeground, Pid, WindowHandle};
use verbatim_protocol::peer::end::EndWhy;
use verbatim_protocol::peer::{NonEmpty, PeerGeneration, ProcessRun, RequestNumber, Time};
use verbatim_recording::line::Kind;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_windows_calls::api::HandOff as _;
use verbatim_windows_calls::api::route::Route;

use super::stop_tests::{GENERATION, running_to};
use super::{Core, State};

const OTHER: PeerGeneration = PeerGeneration(RequestNumber(NonZeroU64::MAX));

fn launch(kind: ChildKind) -> Act {
    Act::Launch {
        generation: GENERATION,
        kind,
    }
}

fn end(generation: PeerGeneration, why: EndWhy) -> Act {
    Act::EndChild { generation, why }
}

fn watch(created: u64) -> Act {
    let pid = Pid::of::<4>();
    Act::Watch(ProcessRun { pid, created })
}

fn view(focus_text: FocusTextKind) -> Act {
    Act::HookView(Some(HookForeground {
        window: WindowHandle::of::<1>(),
        holds_keys: true,
        focus_text,
        keyboard_thread: None,
        desktop_switches: 0,
    }))
}

/// Has `core` do `act` by its shell's shared body, as a step of its loop does.
fn does(core: &mut Core, act: Act) {
    let effect = match act {
        Act::Launch { generation, kind } => Effect::Launch(LaunchTicket::fixture(generation), kind),
        Act::EndChild { generation, why } => Effect::EndChild(generation, why),
        Act::Watch(run) => Effect::Watch(NonEmpty::of(run, [])),
        Act::HookView(view) => return Shell::publish(&mut core.shell, view, &core.turns),
        Act::StopKeys => {
            let State::Running(reducer) = &core.state else {
                panic!("it runs: {:?}", core.state);
            };
            let quit = Waking::Item(Item::Quit);
            let taken = core.shell.take(quit, &**reducer, &core.turns);
            assert!(matches!(taken, Ok(Taken::Inputs(_))));
            return;
        }
    };
    let applied = core
        .shell
        .apply(effect, Time(0), &core.turns, &mut Vec::new());
    assert!(applied.is_ok(), "{applied:?}");
}

/// What the replay lists of a turn whose log holds `recorded`, after a send
/// posted there from outside the turn, and in which its Core does `done`: its
/// misses, its departures, and whether its thread's next turn finds a line of the
/// turn left.
fn listed(recorded: &[Act], done: &[Act]) -> (usize, usize, bool) {
    let recorded = recorded.to_vec();
    let (mut core, judge) = running_to(false, move |recorder| {
        recorder.input();
        let posted = serde_json::json!({ "ReleaseHeldKeys": "GuiLoopEnded" });
        let _ = recorder.send(Route::CoreInbox, posted);
        for act in recorded {
            let _ = recorder.send(act.route(), act);
        }
        // The thread goes on to another turn.
        recorder.input();
    });
    let world = Rc::clone(core.world());
    let take = {
        let world = world.borrow();
        let mut lines = world.process().lines.iter();
        lines.position(|line| matches!(line.kind, Kind::Take(_)))
    }
    .unwrap();
    let thread = world.borrow().process().thread_of(take).unwrap();
    world.borrow_mut().enter(thread, take);
    for act in done {
        does(&mut core, *act);
    }
    let next = {
        let world = world.borrow();
        let mut lines = world.process().lines.iter();
        lines.rposition(|line| matches!(line.kind, Kind::Take(_)))
    };
    let misses = judge.borrow().misses.len();
    world.borrow_mut().enter(thread, next.unwrap());
    let unused = judge.borrow().misses.len() > misses;
    let judge = judge.borrow();
    assert!(judge.notes.is_empty(), "{judge:?}");
    (misses, judge.departures.len(), unused)
}

/// Acts done as recorded list nothing, though no thread takes one, and a view
/// that the hook has is no act: it needs no line.
#[test]
fn acts_done_as_recorded_list_nothing() {
    let recorded = [
        view(FocusTextKind::Field),
        launch(ChildKind::Outpost),
        end(GENERATION, EndWhy::Hung),
        view(FocusTextKind::None),
        end(OTHER, EndWhy::Unwanted),
        watch(1),
        Act::StopKeys,
    ];
    assert_eq!(listed(&recorded, &recorded), (0, 0, false));
    let [first, ..] = recorded;
    assert_eq!(listed(&[first], &[first, first]), (0, 0, false));
}

/// An act that differs from its line is a departure: another child ended, or
/// for another reason, another kind launched, another program watched, and another
/// view or a stop.
#[test]
fn an_act_that_differs_departs() {
    for (recorded, done) in [
        (end(GENERATION, EndWhy::Hung), end(OTHER, EndWhy::Hung)),
        (
            end(GENERATION, EndWhy::Hung),
            end(GENERATION, EndWhy::Unwanted),
        ),
        (launch(ChildKind::Listener), launch(ChildKind::Outpost)),
        (view(FocusTextKind::Field), view(FocusTextKind::None)),
        (view(FocusTextKind::Field), Act::StopKeys),
        (watch(1), watch(2)),
    ] {
        let listed = listed(&[recorded], &[done]);
        assert_eq!(listed, (0, 1, false), "{done:?}");
    }
}

/// An act the log lacks is listed, and one that only the log has is left
/// unused.
#[test]
fn an_extra_or_a_missing_act_is_listed() {
    for act in [
        launch(ChildKind::Outpost),
        end(GENERATION, EndWhy::Hung),
        view(FocusTextKind::Field),
        watch(1),
        Act::StopKeys,
    ] {
        let (misses, departures, unused) = listed(&[], &[act]);
        assert_eq!((misses + departures, unused), (1, false), "{act:?}");
        assert_eq!(listed(&[act], &[]), (0, 0, true), "{act:?}");
    }
}
