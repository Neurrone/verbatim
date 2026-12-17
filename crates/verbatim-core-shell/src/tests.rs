//! Helpers for the shell's tests, which count what is logged as a
//! defect, and the keyboard hook's wiring as Core's shell runs it.

use verbatim_core_rewrite::commands::{Refused, Resolved};
use verbatim_core_rewrite::{Effect, Input, KeySpeech, Press, Reducer};
use verbatim_input::{
    DecisionConfig, DecisionMachine, HookedKey, KeyEvent, KeyInput, KeySource, KeyboardLayout,
    RaisedGesture, Tables,
};
use verbatim_log::LineKind;
use verbatim_model::Pid;
use verbatim_model::ReaderSettings;
use verbatim_model::{GestureId, KeySeq};
use verbatim_protocol::peer::{ProcessRun, Time};
use verbatim_test_log::{Line, logged};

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
/// over the gesture table the hook is started with, each key it decides
/// told to Core as the hook tells it ([`HookedKey::for_core`]) and turned
/// into Core's inputs by the reducer's own records ([`Steps::key`]).
struct Wiring {
    machine: DecisionMachine,
    reducer: Reducer,
    last_key: KeySeq,
}

/// The time every key of these tests is decided at.
const KEY_AT_US: u64 = 5_000;

impl Wiring {
    /// The hook as the default settings start it, on the desktop layout,
    /// and a new reducer.
    fn new() -> Self {
        let menu = GestureId::parse("kb:verbatim+v").expect("a gesture");
        let tables = Tables::for_layout(KeyboardLayout::Desktop, menu);
        let own = ProcessRun {
            pid: Pid::of::<4>(),
            created: 1,
        };
        Self {
            machine: DecisionMachine::new(DecisionConfig::default(), tables.gesture_map()),
            reducer: Reducer::new(
                Time(1_000),
                &ReaderSettings::default(),
                own,
                std::num::NonZeroU32::MIN,
            ),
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

/// The Verbatim modifier, Insert, pressed and released alone reaches Core
/// as one press that cuts speech, is a modifier, as NVDA's modifier key
/// is (`nvda/source/keyboardHandler.py` 553 to 554, `_get_isModifier`),
/// and runs nothing; its release is told nothing.
#[test]
fn the_verbatim_modifier_alone_reaches_core_as_a_press_that_cuts_speech_and_runs_nothing() {
    let mut wiring = Wiring::new();
    let inputs = wiring.key(0x2D, true, true);
    let expected = Press::new(
        KeySeq::new(1),
        None,
        Time(KEY_AT_US),
        KeySpeech::Cancels,
        true,
    );
    assert_eq!(
        pressed(&inputs),
        Some((&expected, Refused::Passes)),
        "{inputs:?}"
    );
    let released = wiring.key(0x2D, true, false);
    assert!(released.is_empty(), "{released:?}");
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
        let effects = steps.flat_map(|input| wiring.reducer.step(input, Time(KEY_AT_US)));
        let raised: Vec<RaisedGesture> = effects
            .filter_map(|effect| {
                if let Effect::Gesture(_, raised) = effect {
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
            fields: vec![("repeat", "0".to_owned())],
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
