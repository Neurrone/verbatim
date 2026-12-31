//! Helpers for the shell's tests, which count what is logged as a
//! defect, and the keyboard hook's wiring as Core's shell runs it.

use verbatim_core::commands::hook_rules;
use verbatim_core::commands::{Refused, Resolved};
use verbatim_core::{Effect, Input, Press, Reducer, ReducerStart, Tell};
use verbatim_input::{
    DecisionConfig, HookedKey, KeyEvent, KeyInput, KeySource, RaisedGesture, TestMachine,
};
use verbatim_log::LineKind;
use verbatim_model::KeySeq;
use verbatim_protocol::peer::Time;
use verbatim_recording::recorder::{Carrier, Recorder};
use verbatim_test_log::{Line, logged};
use verbatim_windows_calls::api::carrier::AfterTurns;
use verbatim_windows_calls::api::{Opened, Stamp, Stamped, Turn, Untaken};

use crate::Steps;

/// How many events `run` logs as a defect.
pub(crate) fn defects_logged(run: impl FnOnce()) -> usize {
    defect_lines(run).len()
}

/// The messages of the events `run` logs as a defect, in order.
pub(crate) fn defect_lines(run: impl FnOnce()) -> Vec<String> {
    let ((), mut lines) = logged(run);
    lines.retain(|line| line.kind == LineKind::Defect);
    lines.into_iter().map(|line| line.message).collect()
}

/// The keyboard hook's wiring as Core's shell runs it: a decision machine
/// over the table of keys the hook is started with, each key it decides
/// told to Core as the hook tells it ([`HookedKey::for_core`]) and turned
/// into Core's inputs by the reducer's own records ([`Steps::key`]).
struct Wiring {
    machine: TestMachine,
    reducer: Reducer,
    last_key: KeySeq,
}

/// The time every key of these tests is decided at.
const KEY_AT_US: u64 = 5_000;

impl Wiring {
    /// The hook as the default settings start it, on the desktop layout,
    /// and a new reducer.
    fn new() -> Self {
        Self {
            machine: TestMachine::new(
                DecisionConfig::of_test(),
                hook_rules(&verbatim_config::Settings::default()).gestures,
            ),
            reducer: Reducer::new(Time(1_000), ReducerStart::of_test()),
            last_key: KeySeq::NONE_YET,
        }
    }

    /// What Core is given of the key `vk`, extended or not, pressed or
    /// released, as the hook decides it with no hook view.
    fn key(&mut self, vk: u16, extended: bool, pressed: bool) -> Vec<Input> {
        self.hooked(vk, extended, pressed)
            .map_or_default(|hooked| self.reducer.key(&hooked))
    }

    /// What the hook tells Core of the key.
    fn hooked(&mut self, vk: u16, extended: bool, pressed: bool) -> Option<HookedKey> {
        let event = KeyEvent::new(vk, extended, pressed);
        let decision = self.machine.on_key(KeyInput::user(event, KEY_AT_US));
        if pressed {
            self.last_key = KeySeq::after(self.last_key);
        }
        HookedKey::for_core(self.last_key, KEY_AT_US, event, KeySource::User, decision)
    }
}

/// What a press reached Core as, and what it resolved to: `None` for
/// anything but one press.
fn pressed(inputs: &[Input]) -> Option<(&Press, Refused)> {
    match inputs {
        [Input::Pressed(press, Resolved::Refused(refused))] => Some((press, *refused)),
        _ => None,
    }
}

/// A modifier the hook names no gesture for, Shift or Right Control,
/// reaches Core as a press that passes, as NVDA's `isModifier` keys do
/// (`nvda/source/keyboardHandler.py` 553 to 554, `_get_isModifier`), and
/// forgets no command; any other key with no gesture, F, is unbound.
#[test]
fn a_modifier_the_hook_names_nothing_for_passes_and_another_key_is_unbound() {
    let mut wiring = Wiring::new();
    for (vk, extended, refused) in [
        (0x10, false, Refused::Passes),
        (0xA3, true, Refused::Passes),
        (0x46, false, Refused::Unbound),
    ] {
        let inputs = wiring.key(vk, extended, true);
        assert_eq!(
            pressed(&inputs).map(|(_, refused)| refused),
            Some(refused),
            "key {vk:#04x}: {inputs:?}"
        );
        assert!(wiring.key(vk, extended, false).is_empty(), "its release");
    }
}

/// A gesture is one input and output line, so no level below `input_output`
/// holds what the user pressed, written as NVDA writes one
/// (`nvda/source/inputCore.py`, `executeGesture`); a key that is no gesture,
/// and a release, write none.
#[test]
fn a_gesture_is_logged_as_input_and_a_key_that_is_none_is_not() {
    let mut wiring = Wiring::new();
    let mut written = |vk, extended, pressed| {
        let inputs = wiring.key(vk, extended, pressed);
        let steps = inputs.into_iter();
        let effects =
            steps.flat_map(|input| wiring.reducer.step(input, Time(KEY_AT_US)).into_effects());
        let raised: Vec<RaisedGesture> = effects
            .filter_map(|effect| {
                if let Effect::Tell(Tell::Gesture(_, raised)) = effect {
                    Some(raised)
                } else {
                    None
                }
            })
            .collect();
        let ((), lines) = logged(|| raised.iter().for_each(crate::log::gesture));
        lines
    };
    assert_eq!(
        written(0x25, true, true),
        [Line {
            kind: LineKind::InputOutput,
            category: "keyboard".to_owned(),
            message: "input kb:leftarrow".to_owned(),
            fields: Vec::new(),
            trace: None,
        }]
    );
    assert_eq!(written(0x25, true, false), []);
    assert_eq!(written(0x10, false, true), []);
}

/// A call first made on a thread with no subscriber is still taken from the
/// thread that makes it next: `verbatim-test-log`'s own promise, tested here
/// since it may start no thread.
#[test]
fn a_call_another_thread_made_first_is_logged() {
    let call = || verbatim_log::defect!(verbatim_log::Category::General, "a line");
    let logged = defect_lines(|| {
        std::thread::spawn(call).join().expect("the other thread");
        call();
    });
    assert_eq!(logged, ["a line"]);
}

/// The folder above this test that holds `program`, the build's own, one of
/// those `cargo verbatim-build` builds.
#[expect(
    clippy::disallowed_methods,
    reason = "the test reads what the shell wrote"
)]
pub(crate) fn folder_of(program: &str) -> std::path::PathBuf {
    let test = std::env::current_exe().expect("the test's own path");
    let mut folders = test.ancestors();
    let Some(folder) = folders.find(|folder| folder.join(program).is_file()) else {
        panic!(
            "no {program} above {}: run `cargo verbatim-build` first",
            test.display()
        )
    };
    folder.to_path_buf()
}

/// The time now, on the run's clock.
pub(crate) fn now() -> Time {
    Time(verbatim_process::clock::now_us())
}

/// This instant, for a test's bound on a wait and for a speech callback's
/// own time.
#[expect(
    clippy::disallowed_methods,
    reason = "a test's bound, and a callback's time, step no reducer"
)]
pub(crate) fn instant() -> std::time::Instant {
    std::time::Instant::now()
}

/// Runs `body` with a turn of this thread's start, on the run's clock and
/// `recorder`, as Core's thread begins its loop.
pub(crate) fn started<R>(
    recorder: &'static Recorder,
    body: impl FnOnce(Turn<'_, verbatim_live::SystemTurns>) -> R,
) -> R {
    let mut turns = verbatim_live::system_turns(Carrier::of(recorder)).expect("the one");
    let Ok(((), turn)) = Turn::start(&mut turns, Stamped::made(Stamp::Off, ()));
    body(turn)
}

/// What Core's thread writes by once its turns are over, on this thread, whose
/// turns are over from here on.
pub(crate) fn after_turns(recorder: &'static Recorder) -> AfterTurns {
    let turns = verbatim_live::system_turns(Carrier::of(recorder));
    turns
        .expect("the one")
        .over(&verbatim_windows_calls::api::Over::Exit)
}

/// A thing a wait brought, opened.
#[derive(Debug)]
pub(crate) enum Brought<T> {
    Item(T),
    /// The timer, its due come.
    Timer,
}

/// Opens all of what a wait brought, as Core's turn opens it.
pub(crate) fn opened<T: serde::Serialize>(
    recorder: &'static Recorder,
    mut woken: Untaken<T>,
) -> Vec<Brought<T>> {
    let mut turns = verbatim_live::system_turns(Carrier::of(recorder)).expect("the one");
    let mut brought = Vec::new();
    loop {
        let Ok(opened) = woken.open(&mut turns);
        match opened {
            Some(Opened::Item(item, _)) => brought.push(Brought::Item(item)),
            Some(Opened::Timer(_)) => brought.push(Brought::Timer),
            None => return brought,
        }
    }
}
