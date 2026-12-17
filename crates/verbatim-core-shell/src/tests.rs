//! Helpers for the shell's tests, which count what is logged on the defect
//! target, and the keyboard hook's wiring as Core's shell runs it.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use verbatim_core_rewrite::commands::{Refused, Resolved};
use verbatim_core_rewrite::{Input, KeySpeech, Press, Reducer};
use verbatim_input::{
    DecisionConfig, DecisionMachine, HookedKey, KeyEvent, KeyInput, KeySource, KeyboardLayout,
    Tables,
};
use verbatim_model::Pid;
use verbatim_model::ReaderSettings;
use verbatim_model::{GestureId, KeySeq};
use verbatim_protocol::peer::{ProcessRun, Time};

use crate::Steps;

/// How many events `run` logs as a defect.
pub(crate) fn defects_logged(run: impl FnOnce()) -> usize {
    use tracing_subscriber::layer::SubscriberExt;
    /// Counts the events logged as a defect.
    struct Defects(Arc<AtomicUsize>);
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Defects {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _: tracing_subscriber::layer::Context<'_, S>,
        ) {
            if verbatim_log::LineKind::of(event.metadata()).0 == verbatim_log::LineKind::Defect {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    let count = Arc::new(AtomicUsize::new(0));
    let subscriber = tracing_subscriber::registry().with(Defects(Arc::clone(&count)));
    tracing::subscriber::with_default(subscriber, run);
    count.load(Ordering::Relaxed)
}

/// The messages of the events `run` logs as a defect, in order.
pub(crate) fn defect_lines(run: impl FnOnce()) -> Vec<String> {
    use std::sync::Mutex;
    use tracing_subscriber::layer::SubscriberExt;
    /// Keeps the message of each event logged as a defect.
    struct Lines(Arc<Mutex<Vec<String>>>);
    /// An event's message.
    struct Message(String);
    impl tracing::field::Visit for Message {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            if field.name() == "message" {
                self.0 = format!("{value:?}");
            }
        }
    }
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Lines {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _: tracing_subscriber::layer::Context<'_, S>,
        ) {
            if verbatim_log::LineKind::of(event.metadata()).0 == verbatim_log::LineKind::Defect {
                let mut message = Message(String::new());
                event.record(&mut message);
                self.0.lock().expect("the lines").push(message.0);
            }
        }
    }
    let lines = Arc::new(Mutex::new(Vec::new()));
    let subscriber = tracing_subscriber::registry().with(Lines(Arc::clone(&lines)));
    tracing::subscriber::with_default(subscriber, run);
    lines.lock().expect("the lines").clone()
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
            reducer: Reducer::new(Time(1_000), &ReaderSettings::default(), own),
            last_key: KeySeq::NONE_YET,
        }
    }

    /// What Core is given of the key `vk`, extended or not, pressed or
    /// released, as the hook decides it with no hook view.
    fn key(&mut self, vk: u16, extended: bool, pressed: bool) -> Vec<Input> {
        let event = KeyEvent::new(vk, extended, pressed);
        let decision = self.machine.on_key(KeyInput::user(event, KEY_AT_US));
        if pressed {
            self.last_key = KeySeq::after(self.last_key);
        }
        HookedKey::for_core(self.last_key, KEY_AT_US, event, KeySource::User, decision)
            .map_or_default(|hooked| self.reducer.key(&hooked))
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
