//! Core's loop over a stand-in shell, which records what it is given: the
//! first step's effects applied before the first wait, inline results
//! stepped after their list, and `Time` stepped first when due.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use verbatim_core_rewrite::commands::{Refused, Resolved};
use verbatim_core_rewrite::{
    ChildKind, Decision, Effect, Input, KeySpeech, LaunchTicket, Press, Reducer, ToChild, Traced,
    Wake,
};
use verbatim_input::{
    DecisionConfig, DecisionMachine, HookedKey, KeyEvent, KeyInput, KeySource, KeyboardLayout,
    Tables,
};
use verbatim_model::Pid;
use verbatim_model::peer::fixtures::request;
use verbatim_model::peer::message::{Ask, Handled, HeldView, ListenerAsk, ToListener};
use verbatim_model::peer::{PeerGeneration, ProcessRun, RequestNumber, Time};
use verbatim_model::{GestureId, KeySeq};
use verbatim_model::{ReaderSettings, WindowHandle};

use crate::{Ended, Shell, Steps, Taken, serve, serve_to_end, steps};

/// How many events `run` logs on the defect target.
pub(crate) fn defects_logged(run: impl FnOnce()) -> usize {
    use tracing_subscriber::layer::SubscriberExt;
    /// Counts the events logged on the defect target.
    struct Defects(Arc<AtomicUsize>);
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Defects {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _: tracing_subscriber::layer::Context<'_, S>,
        ) {
            if event.metadata().target() == verbatim_model::DEFECT_TARGET {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    let count = Arc::new(AtomicUsize::new(0));
    let subscriber = tracing_subscriber::registry().with(Defects(Arc::clone(&count)));
    tracing::subscriber::with_default(subscriber, run);
    count.load(Ordering::Relaxed)
}

/// The messages of the events `run` logs on the defect target, in order.
pub(crate) fn defect_lines(run: impl FnOnce()) -> Vec<String> {
    use std::sync::Mutex;
    use tracing_subscriber::layer::SubscriberExt;
    /// Keeps the message of each event logged on the defect target.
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
            if event.metadata().target() == verbatim_model::DEFECT_TARGET {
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

/// What the stand-in shell saw, in order.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Applied(String),
    Waited,
}

/// A shell that refuses every request with a window as hung, applies
/// everything else by noting it, and ends the loop at its first wait,
/// unless it has a wake to hand out.
#[derive(Default)]
struct Recording {
    seen: Vec<Seen>,
    /// What each wait brings, the last first.
    wakes: Vec<Vec<Input>>,
}

impl Shell for Recording {
    type Woken = Input;

    fn now(&self) -> Time {
        Time(1_000)
    }

    fn apply(&mut self, effect: Effect, inline: &mut Vec<Input>) {
        let name = match &effect {
            Effect::Send(sending)
                if sending.window().is_some() && sending.message().asks().is_some() =>
            {
                let number = sending.message().asks().expect("an ask");
                inline.push(Input::RefusedHung(number));
                "Send".to_owned()
            }
            Effect::Launch(_, ChildKind::Listener) => "Launch(Listener)".to_owned(),
            Effect::Log(_, decision) => format!("Log({decision:?})"),
            other @ (Effect::Send(..)
            | Effect::ClosePipe(_)
            | Effect::Launch(..)
            | Effect::Open(..)
            | Effect::EndChild(_)
            | Effect::Say(..)
            | Effect::Profiles(_)
            | Effect::StopAllSpeech
            | Effect::DropStaleSpeech(_)
            | Effect::SendKeys(_)
            | Effect::Press(_)
            | Effect::Check(_)
            | Effect::Work(..)
            | Effect::AbandonWork(_)
            | Effect::Ready
            | Effect::OutpostEnded(..)
            | Effect::Answer(_)
            | Effect::AnswerAfterSpeech(_)
            | Effect::ShowMenu
            | Effect::Exit(_)) => format!("{other:?}")
                .chars()
                .take_while(|c| c.is_alphanumeric())
                .collect(),
        };
        self.seen.push(Seen::Applied(name));
    }

    fn wait(&mut self, _due: Option<Wake>) -> std::io::Result<Vec<Input>> {
        self.seen.push(Seen::Waited);
        self.wakes
            .pop()
            .ok_or_else(|| std::io::Error::other("the test's end"))
    }

    fn take<D: Steps>(&mut self, woken: Input, _: &D) -> Taken {
        Taken::Inputs(vec![woken])
    }
}

/// A reducer that answers each input with what the test scripts, and notes
/// what it took.
struct Scripted<F> {
    script: F,
    taken: Vec<String>,
    /// The reducer's next wake.
    due: Option<Wake>,
}

impl<F: FnMut(&Input) -> Vec<Effect>> Steps for Scripted<F> {
    fn step(&mut self, input: Input, _now: Time) -> Vec<Effect> {
        let effects = (self.script)(&input);
        self.taken.push(format!("{input:?}"));
        effects
    }

    fn next_due(&self) -> Option<Wake> {
        self.due
    }

    fn key(&self, hooked: &HookedKey) -> Vec<Input> {
        panic!("a scripted reducer is given no key: {hooked:?}")
    }

    fn read(&self, read: crate::control::Read) {
        panic!("a scripted reducer is asked no read: {read:?}")
    }
}

fn ping(number: RequestNumber) -> ToChild {
    ToChild::Listener(ToListener::Ask(Ask {
        number,
        deadline: None,
        held: HeldView {
            handled: Handled::NoneYet,
            ids: BTreeSet::new(),
        },
        ask: ListenerAsk::Ping,
    }))
}

/// Core's loop steps `Time` before its first wait, so the listener's
/// launch, which `Reducer::new` queued, is applied before Core waits for
/// anything; without it Core would wait for ever.
#[test]
fn the_listeners_launch_is_applied_before_the_first_wait() {
    let mut reducer = Reducer::new(
        Time(1_000),
        &ReaderSettings::default(),
        ProcessRun {
            pid: Pid(4),
            created: 1,
        },
    );
    let mut shell = Recording::default();
    assert!(matches!(
        serve(&mut reducer, &mut shell),
        Ended::WaitFailed(_)
    ));
    let launch = Seen::Applied("Launch(Listener)".to_owned());
    let launched = shell.seen.iter().position(|seen| *seen == launch);
    let waited = shell.seen.iter().position(|seen| *seen == Seen::Waited);
    assert!(
        launched.is_some_and(|launched| Some(launched) < waited),
        "{:?}",
        shell.seen
    );
}

/// A refusal known at once is stepped after the rest of its list: the `StopAllSpeech`
/// after the refused `Send` is applied before the refusal's own effect.
#[test]
fn an_inline_result_is_stepped_after_its_list() {
    let generation = PeerGeneration(request(1));
    let mut reducer = Scripted {
        script: |input: &Input| match input {
            Input::Time => {
                let open = LaunchTicket::fixture(generation).launched(|_| {});
                let mut effects = Vec::new();
                open.send(&mut effects, ping(request(5)), Some(WindowHandle(7)));
                let _ = open.close();
                effects.push(Effect::StopAllSpeech);
                effects
            }
            Input::RefusedHung(refused) => {
                vec![Effect::Log(Traced::OutOfTurn, Decision::Late(*refused))]
            }
            Input::Listener(..)
            | Input::Outpost(..)
            | Input::Undecoded(_)
            | Input::PipeEnded(_)
            | Input::Launched(..)
            | Input::LaunchFailed(_)
            | Input::Opened(..)
            | Input::Unopened(..)
            | Input::Exited(..)
            | Input::Hooked
            | Input::Pressed(..)
            | Input::Deferred { .. }
            | Input::KeysReset
            | Input::Checked(..)
            | Input::Worked(..)
            | Input::SpeechProgress(_)
            | Input::HarnessKey(_)
            | Input::Control(_)
            | Input::Quit(_)
            | Input::Probe(_) => Vec::new(),
        },
        taken: Vec::new(),
        due: None,
    };
    let mut shell = Recording::default();
    steps(&mut reducer, &mut shell, vec![Input::Time]);
    let applied = ["Send", "StopAllSpeech", "Log(Late(RequestNumber(5)))"];
    let applied: Vec<Seen> = applied.map(|name| Seen::Applied(name.to_owned())).into();
    assert_eq!(shell.seen, applied);
    assert_eq!(reducer.taken, ["Time", "RefusedHung(RequestNumber(5))"]);
}

/// When the wake asked for is due as a wait brings something else, `Time`
/// is stepped first.
#[test]
fn time_is_stepped_first_when_due() {
    let generation = PeerGeneration(request(1));
    let mut reducer = Scripted {
        script: |_: &Input| Vec::new(),
        taken: Vec::new(),
        due: Some(Wake::Timer(Time(1_000))),
    };
    let mut shell = Recording {
        wakes: vec![vec![Input::PipeEnded(generation)]],
        ..Recording::default()
    };
    assert!(matches!(
        serve(&mut reducer, &mut shell),
        Ended::WaitFailed(_)
    ));
    let ended = format!("{:?}", Input::PipeEnded(generation));
    assert_eq!(reducer.taken, ["Time".to_owned(), "Time".to_owned(), ended]);
}

/// A shell that launches each child at once, its open pipe's stray hook
/// counting in `strays`, and whose first wait fails, as Core's ends.
struct Launching {
    strays: Arc<AtomicUsize>,
}

impl Shell for Launching {
    type Woken = Input;

    fn now(&self) -> Time {
        Time(1_000)
    }

    fn apply(&mut self, effect: Effect, inline: &mut Vec<Input>) {
        if let Effect::Launch(ticket, _) = effect {
            let strays = Arc::clone(&self.strays);
            let open = ticket.launched(move |_| {
                strays.fetch_add(1, Ordering::Relaxed);
            });
            inline.push(Input::Launched(open, Pid(40)));
        }
    }

    fn wait(&mut self, _due: Option<Wake>) -> std::io::Result<Vec<Input>> {
        Err(std::io::Error::other("Core's wait failed"))
    }

    fn take<D: Steps>(&mut self, woken: Input, _: &D) -> Taken {
        Taken::Inputs(vec![woken])
    }
}

/// Core's end at a failed wait runs no live child's stray hook: the end is
/// handed the reducer with the children's open pipes still held, and the
/// process ends there, so nothing logs a dropped one as a defect.
#[test]
fn cores_end_at_a_failed_wait_strays_no_live_child() {
    let strays = Arc::new(AtomicUsize::new(0));
    let mut shell = Launching {
        strays: Arc::clone(&strays),
    };
    let reducer = Reducer::new(
        Time(1_000),
        &ReaderSettings::default(),
        ProcessRun {
            pid: Pid(4),
            created: 1,
        },
    );
    let ended = serve_to_end(reducer, &mut shell, |_, reducer| {
        (strays.load(Ordering::Relaxed), reducer)
    });
    assert_eq!(ended.0, 0);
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
            pid: Pid(4),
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
