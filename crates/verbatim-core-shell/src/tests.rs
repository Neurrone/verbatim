//! Core's loop over a stand-in shell, which records what it is given: the
//! first step's effects applied before the first wait, inline results
//! stepped after their list, and `Time` stepped first when due.

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use verbatim_core_rewrite::{ChildKind, Decision, Effect, Input, LaunchTicket, Reducer, ToChild};
use verbatim_model::Pid;
use verbatim_model::peer::message::{Ask, Handled, HeldView, ListenerAsk, ToListener};
use verbatim_model::peer::{PeerGeneration, ProcessRun, RequestNumber, Time};
use verbatim_model::{ReaderSettings, WindowHandle};

use crate::{Shell, Steps, serve, serve_to_end, steps};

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
            Effect::Log(decision) => format!("Log({decision:?})"),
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
            | Effect::OutpostEnded(..)) => format!("{other:?}")
                .chars()
                .take_while(|c| c.is_alphanumeric())
                .collect(),
        };
        self.seen.push(Seen::Applied(name));
    }

    fn wait(&mut self, _due: Option<Time>) -> std::io::Result<Vec<Input>> {
        self.seen.push(Seen::Waited);
        self.wakes
            .pop()
            .ok_or_else(|| std::io::Error::other("the test's end"))
    }

    fn take(&mut self, woken: Input) -> Vec<Input> {
        vec![woken]
    }
}

/// A reducer that answers each input with what the test scripts, and notes
/// what it took.
struct Scripted<F> {
    script: F,
    taken: Vec<String>,
    /// The reducer's next wake.
    due: Option<Time>,
}

impl<F: FnMut(&Input) -> Vec<Effect>> Steps for Scripted<F> {
    fn step(&mut self, input: Input, _now: Time) -> Vec<Effect> {
        let effects = (self.script)(&input);
        self.taken.push(format!("{input:?}"));
        effects
    }

    fn next_due(&self) -> Option<Time> {
        self.due
    }
}

fn number(number: u64) -> RequestNumber {
    RequestNumber(NonZeroU64::new(number).expect("not zero"))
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
    assert!(serve(&mut reducer, &mut shell).is_err());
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
    let generation = PeerGeneration(number(1));
    let mut reducer = Scripted {
        script: |input: &Input| match input {
            Input::Time => {
                let open = LaunchTicket::fixture(generation).launched(|_| {});
                let mut effects = Vec::new();
                open.send(&mut effects, ping(number(5)), Some(WindowHandle(7)));
                let _ = open.close();
                effects.push(Effect::StopAllSpeech);
                effects
            }
            Input::RefusedHung(refused) => vec![Effect::Log(Decision::Late(*refused))],
            Input::Listener(..)
            | Input::Outpost(..)
            | Input::Undecoded(_)
            | Input::PipeEnded(_)
            | Input::Launched(..)
            | Input::LaunchFailed(_)
            | Input::Opened(..)
            | Input::Unopened(_)
            | Input::Exited(..)
            | Input::Hooked
            | Input::Pressed(..)
            | Input::Deferred { .. }
            | Input::KeysReset
            | Input::Checked(..)
            | Input::Worked(..)
            | Input::SpeechProgress(_)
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
    let generation = PeerGeneration(number(1));
    let mut reducer = Scripted {
        script: |_: &Input| Vec::new(),
        taken: Vec::new(),
        due: Some(Time(1_000)),
    };
    let mut shell = Recording {
        wakes: vec![vec![Input::PipeEnded(generation)]],
        ..Recording::default()
    };
    assert!(serve(&mut reducer, &mut shell).is_err());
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

    fn wait(&mut self, _due: Option<Time>) -> std::io::Result<Vec<Input>> {
        Err(std::io::Error::other("Core's wait failed"))
    }

    fn take(&mut self, woken: Input) -> Vec<Input> {
        vec![woken]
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
