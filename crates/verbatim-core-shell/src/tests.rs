//! Core's loop over a stand-in shell, which records what it is given: the
//! first step's effects applied before the first wait, inline results
//! stepped after their list, and `Time` stepped first when due.

use std::collections::BTreeSet;
use std::num::NonZeroU64;

use verbatim_core_rewrite::{ChildKind, Decision, Driver, Effect, Input, ToChild};
use verbatim_model::Pid;
use verbatim_model::peer::message::{Ask, Handled, HeldView, ListenerAsk, ToListener};
use verbatim_model::peer::{PeerGeneration, ProcessRun, RequestNumber, Time};
use verbatim_model::{ReaderSettings, WindowHandle};

use crate::{Shell, Steps, serve, steps};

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
    /// What the next wait brings, and whether the wake asked for is due by
    /// then.
    wakes: Vec<(Vec<Input>, bool)>,
    due: bool,
}

impl Shell for Recording {
    type Woken = Input;

    fn now(&self) -> Time {
        Time(1_000)
    }

    fn apply(&mut self, effect: Effect, inline: &mut Vec<Input>) {
        let name = match &effect {
            Effect::Send(_, message, Some(_)) if message.asks().is_some() => {
                let number = message.asks().expect("an ask");
                inline.push(Input::RefusedHung(number));
                "Send".to_owned()
            }
            Effect::Launch(_, ChildKind::Listener) => "Launch(Listener)".to_owned(),
            Effect::Log(decision) => format!("Log({decision:?})"),
            other => format!("{other:?}")
                .chars()
                .take_while(|c| c.is_alphanumeric())
                .collect(),
        };
        self.seen.push(Seen::Applied(name));
    }

    fn wait(&mut self) -> std::io::Result<Vec<Input>> {
        self.seen.push(Seen::Waited);
        let Some((inputs, due)) = self.wakes.pop() else {
            return Err(std::io::Error::other("the test's end"));
        };
        self.due = due;
        Ok(inputs)
    }

    fn take(&mut self, woken: Input) -> Vec<Input> {
        vec![woken]
    }

    fn time(&mut self) -> Option<Input> {
        std::mem::take(&mut self.due).then_some(Input::Time)
    }
}

/// A driver that answers each input with what the test scripts, and notes
/// what it took.
struct Scripted<F> {
    script: F,
    taken: Vec<String>,
}

impl<F: FnMut(&Input) -> Vec<Effect>> Steps for Scripted<F> {
    fn step(&mut self, input: Input, _now: Time) -> Vec<Effect> {
        let effects = (self.script)(&input);
        self.taken.push(format!("{input:?}"));
        effects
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
/// launch, which `Driver::new` queued, is applied before Core waits for
/// anything; without it Core would wait for ever.
#[test]
fn the_listeners_launch_is_applied_before_the_first_wait() {
    let mut driver = Driver::new(
        Time(1_000),
        &ReaderSettings::default(),
        ProcessRun {
            pid: Pid(4),
            created: 1,
        },
    );
    let mut shell = Recording::default();
    assert!(serve(&mut driver, &mut shell).is_err());
    let launch = Seen::Applied("Launch(Listener)".to_owned());
    let launched = shell.seen.iter().position(|seen| *seen == launch);
    let waited = shell.seen.iter().position(|seen| *seen == Seen::Waited);
    assert!(
        launched.is_some_and(|launched| Some(launched) < waited),
        "{:?}",
        shell.seen
    );
}

/// A refusal known at once is stepped after the rest of its list: the `Cut`
/// after the refused `Send` is applied before the refusal's own effect.
#[test]
fn an_inline_result_is_stepped_after_its_list() {
    let generation = PeerGeneration(number(1));
    let mut driver = Scripted {
        script: |input: &Input| match input {
            Input::Time => vec![
                Effect::Send(generation, ping(number(5)), Some(WindowHandle(7))),
                Effect::Cut,
            ],
            Input::RefusedHung(refused) => vec![Effect::Log(Decision::Late(*refused))],
            _ => Vec::new(),
        },
        taken: Vec::new(),
    };
    let mut shell = Recording::default();
    steps(&mut driver, &mut shell, vec![Input::Time]);
    let applied = ["Send", "Cut", "Log(Late(RequestNumber(5)))"];
    let applied: Vec<Seen> = applied.map(|name| Seen::Applied(name.to_owned())).into();
    assert_eq!(shell.seen, applied);
    assert_eq!(driver.taken, ["Time", "RefusedHung(RequestNumber(5))"]);
}

/// When the wake asked for is due as a wait brings something else, `Time`
/// is stepped first.
#[test]
fn time_is_stepped_first_when_due() {
    let generation = PeerGeneration(number(1));
    let mut driver = Scripted {
        script: |_: &Input| Vec::new(),
        taken: Vec::new(),
    };
    let mut shell = Recording {
        wakes: vec![(vec![Input::PipeEnded(generation)], true)],
        ..Recording::default()
    };
    assert!(serve(&mut driver, &mut shell).is_err());
    let ended = format!("{:?}", Input::PipeEnded(generation));
    assert_eq!(driver.taken, ["Time".to_owned(), "Time".to_owned(), ended]);
}
