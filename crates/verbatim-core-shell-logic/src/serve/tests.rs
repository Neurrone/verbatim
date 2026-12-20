//! Core's loop over a stand-in shell, which records what it is given: the
//! first step's effects applied before the first wait, inline results
//! stepped after their list, and `Time` stepped first when due.

use std::collections::BTreeSet;
use std::convert::Infallible;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use verbatim_core_rewrite::{
    ChildKind, Committed, Decision, Effect, Input, Integrity, LaunchTicket, QueueReport, Reducer,
    Status, ToChild, Wake,
};
use verbatim_input::HookedKey;
use verbatim_model::Pid;
use verbatim_model::{FocusTextKind, HookForeground, ReaderSettings, WindowHandle};
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::peer::message::{Ask, Handled, HeldView, ListenerAsk, ToListener};
use verbatim_protocol::peer::{PeerGeneration, ProcessRun, RequestNumber, Time};

use super::{Ended, Lost, Shell, Steps, Taken, ThreadName, Waits, serve, serve_to_end, steps};

/// What the stand-in shell saw, in order.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Applied(String),
    /// The hook's view published, by its count of switches.
    Published(Option<u32>),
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
    /// Whether what it saw includes each view published.
    publishes: bool,
}

impl Shell for Recording {
    type Woken = Input;
    type Exited = Infallible;

    fn now(&mut self) -> Time {
        Time(1_000)
    }

    fn due(&mut self) {}

    fn publish(&mut self, view: Option<HookForeground>) {
        let published = Seen::Published(view.map(|view| view.desktop_switches));
        if self.publishes {
            self.seen.push(published);
        }
    }

    fn apply(&mut self, effect: Effect, inline: &mut Vec<Input>) -> Result<(), Infallible> {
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
            | Effect::Watch(_)
            | Effect::ClosePipe(_)
            | Effect::Launch(..)
            | Effect::Open(..)
            | Effect::EndChild(_)
            | Effect::Say(..)
            | Effect::Profiles(_)
            | Effect::StopAllSpeech
            | Effect::DropStaleSpeech(_)
            | Effect::SendKeys(_)
            | Effect::ReleaseAtExit(_)
            | Effect::Press(_)
            | Effect::Check(_)
            | Effect::Work(..)
            | Effect::AbandonWork(_)
            | Effect::Ready
            | Effect::OutpostEnded(..)
            | Effect::Started(_)
            | Effect::Answer(_)
            | Effect::AnswerAfterSpeech(_)
            | Effect::ShowMenu
            | Effect::Exit(..)
            | Effect::Play(..)
            | Effect::Gesture(..)) => format!("{other:?}")
                .chars()
                .take_while(|c| c.is_alphanumeric())
                .collect(),
        };
        self.seen.push(Seen::Applied(name));
        Ok(())
    }

    fn take<D: Steps>(&mut self, woken: Input, _: &D) -> Taken {
        Taken::Inputs(vec![woken])
    }
}

impl Waits for Recording {
    fn between<D: Steps>(&mut self, _: &D) {}

    fn wait(&mut self, _due: Option<Wake>) -> std::io::Result<Vec<Input>> {
        self.seen.push(Seen::Waited);
        self.wakes
            .pop()
            .ok_or_else(|| std::io::Error::other("the test's end"))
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

    /// A view whose count of switches is the number of steps taken, so
    /// that each step's is told apart.
    fn hook_view(&self) -> Option<HookForeground> {
        let taken = u32::try_from(self.taken.len()).expect("a few steps");
        Some(HookForeground {
            window: WindowHandle::of::<1>(),
            holds_keys: true,
            focus_text: FocusTextKind::Field,
            keyboard_thread: None,
            desktop_switches: taken,
        })
    }

    fn key(&self, hooked: &HookedKey) -> Vec<Input> {
        panic!("a scripted reducer is given no key: {hooked:?}")
    }

    fn status(&self) -> Status {
        panic!("a scripted reducer is asked no status")
    }

    fn focus_report(&self) -> Committed {
        panic!("a scripted reducer is asked no focus")
    }

    fn queue_report(&self) -> QueueReport {
        panic!("a scripted reducer is asked no queue")
    }

    fn saved(
        &self,
    ) -> Option<Result<verbatim_core_rewrite::Saved, verbatim_core_rewrite::Unsaved>> {
        None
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
        trace: TRACE,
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
            pid: Pid::of::<4>(),
            created: 1,
        },
        NonZeroU32::MIN,
        Integrity::Level(0x2000),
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

/// A script whose first step sends a request with a window, which the
/// shell refuses at once as hung, then cuts speech; the refusal is logged.
fn refuses_a_send(input: &Input) -> Vec<Effect> {
    let generation = PeerGeneration(request(1));
    match input {
        Input::Time => {
            let open = LaunchTicket::fixture(generation).launched(|_| {});
            let mut effects = Vec::new();
            open.send(
                &mut effects,
                ping(request(5)),
                Some(WindowHandle::of::<7>()),
            );
            let _ = open.close();
            effects.push(Effect::StopAllSpeech);
            effects
        }
        Input::RefusedHung(refused) => {
            vec![Effect::Log(None, Decision::Late(*refused))]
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
        | Input::ProgramExited(_)
        | Input::Hooked
        | Input::Pressed(..)
        | Input::Deferred { .. }
        | Input::Checked(..)
        | Input::Worked(..)
        | Input::SpeechProgress(_)
        | Input::ErrorLogged(_)
        | Input::HarnessKey(_)
        | Input::Control(_)
        | Input::Quit(_)
        | Input::Probe(_) => Vec::new(),
    }
}

/// A refusal known at once is stepped after the rest of its list: the `StopAllSpeech`
/// after the refused `Send` is applied before the refusal's own effect.
#[test]
fn an_inline_result_is_stepped_after_its_list() {
    let mut reducer = Scripted {
        script: refuses_a_send,
        taken: Vec::new(),
        due: None,
    };
    let mut shell = Recording::default();
    let Ok(()) = steps(&mut reducer, &mut shell, vec![Input::Time]);
    let applied = ["Send", "StopAllSpeech", "Log(Late(RequestNumber(5)))"];
    let applied: Vec<Seen> = applied.map(|name| Seen::Applied(name.to_owned())).into();
    assert_eq!(shell.seen, applied);
    assert_eq!(reducer.taken, ["Time", "RefusedHung(RequestNumber(5))"]);
}

/// Each step's view is published after the step and before its effects,
/// an inline step's too, so the hook holds no key by a view older than
/// the effects it sees applied.
#[test]
fn each_steps_view_is_published_before_its_effects() {
    let mut reducer = Scripted {
        script: refuses_a_send,
        taken: Vec::new(),
        due: None,
    };
    let mut shell = Recording {
        publishes: true,
        ..Recording::default()
    };
    let Ok(()) = steps(&mut reducer, &mut shell, vec![Input::Time]);
    let applied = |name: &str| Seen::Applied(name.to_owned());
    let seen = [
        Seen::Published(Some(1)),
        applied("Send"),
        applied("StopAllSpeech"),
        Seen::Published(Some(2)),
        applied("Log(Late(RequestNumber(5)))"),
    ];
    assert_eq!(shell.seen, seen);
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
    type Exited = Infallible;

    fn now(&mut self) -> Time {
        Time(1_000)
    }

    fn due(&mut self) {}

    fn publish(&mut self, _: Option<HookForeground>) {}

    fn apply(&mut self, effect: Effect, inline: &mut Vec<Input>) -> Result<(), Infallible> {
        if let Effect::Launch(ticket, _) = effect {
            let strays = Arc::clone(&self.strays);
            let open = ticket.launched(move |_| {
                strays.fetch_add(1, Ordering::Relaxed);
            });
            inline.push(Input::Launched(open, Pid::of::<40>()));
        }
        Ok(())
    }

    fn take<D: Steps>(&mut self, woken: Input, _: &D) -> Taken {
        Taken::Inputs(vec![woken])
    }
}

impl Waits for Launching {
    fn between<D: Steps>(&mut self, _: &D) {}

    fn wait(&mut self, _due: Option<Wake>) -> std::io::Result<Vec<Input>> {
        Err(std::io::Error::other("Core's wait failed"))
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
            pid: Pid::of::<4>(),
            created: 1,
        },
        NonZeroU32::MIN,
        Integrity::Level(0x2000),
    );
    let ended = serve_to_end(reducer, &mut shell, |_, reducer| {
        (strays.load(Ordering::Relaxed), reducer)
    });
    assert_eq!(ended.0, 0);
}

/// A shell whose one wake hands back another thread's `ReleaseHeldKeys`,
/// for the thread it names, and that exits when Core does.
struct Releasing {
    lost: Option<Lost>,
}

impl Shell for Releasing {
    type Woken = Input;
    type Exited = &'static str;

    fn now(&mut self) -> Time {
        Time(1_000)
    }

    fn due(&mut self) {}

    fn publish(&mut self, _: Option<HookForeground>) {}

    fn apply(&mut self, effect: Effect, _: &mut Vec<Input>) -> Result<(), &'static str> {
        if let Effect::Exit(..) = effect {
            return Err("exited");
        }
        Ok(())
    }

    fn take<D: Steps>(&mut self, woken: Input, _: &D) -> Taken {
        match self.lost.take() {
            Some(lost) => Taken::Release(lost),
            None => Taken::Inputs(vec![woken]),
        }
    }
}

impl Waits for Releasing {
    fn between<D: Steps>(&mut self, _: &D) {}

    fn wait(&mut self, _due: Option<Wake>) -> std::io::Result<Vec<Input>> {
        Ok(vec![Input::Hooked])
    }
}

/// A lost thread's release, taken at a wake, stops Core's loop with the
/// thread it names, before anything else of that wake is stepped.
#[test]
fn a_lost_threads_release_stops_the_loop() {
    let lost = Lost::Panicked {
        thread: ThreadName::Named("speech".to_owned()),
    };
    let mut reducer = Scripted {
        script: |_: &Input| Vec::new(),
        taken: Vec::new(),
        due: None,
    };
    let mut shell = Releasing {
        lost: Some(lost.clone()),
    };
    let ended = serve(&mut reducer, &mut shell);
    assert!(
        matches!(&ended, Ended::Released(released) if *released == lost),
        "{ended:?}"
    );
    assert_eq!(reducer.taken, ["Time"]);
}

/// Core's exit, in a shell whose exit returns, stops the loop with it.
#[test]
fn cores_exit_stops_the_loop() {
    let mut reducer = Scripted {
        script: |input: &Input| {
            if let Input::Hooked = input {
                vec![Effect::Exit(verbatim_core_rewrite::Leaving::Quit, TRACE)]
            } else {
                Vec::new()
            }
        },
        taken: Vec::new(),
        due: None,
    };
    let mut shell = Releasing { lost: None };
    let ended = serve(&mut reducer, &mut shell);
    assert!(matches!(ended, Ended::Exited("exited")), "{ended:?}");
    assert_eq!(reducer.taken, ["Time", "Hooked"]);
}

/// A thread is shown by its name, or as unnamed with its id, as a
/// hand-off's line writes it.
#[test]
fn a_thread_is_shown_by_its_name() {
    let named = ThreadName::Named("speech".to_owned());
    let unnamed = ThreadName::Unnamed(std::thread::current().id());
    assert_eq!(serde_json::to_string(&named).unwrap(), "\"speech\"");
    assert_eq!(
        unnamed.to_string(),
        format!("an unnamed thread, {:?}", std::thread::current().id())
    );
}

/// A shell whose waits bring `wakes`, the first first, and that panics as
/// it applies the error sound, as a defect in an effect's apply would.
struct PanicsAtTheErrorSound {
    wakes: std::collections::VecDeque<Input>,
}

impl Shell for PanicsAtTheErrorSound {
    type Woken = Input;
    type Exited = Infallible;

    fn now(&mut self) -> Time {
        Time(1_000)
    }

    fn due(&mut self) {}

    fn publish(&mut self, _: Option<HookForeground>) {}

    #[expect(
        clippy::panic_in_result_fn,
        reason = "the panic in an effect's apply is what the test makes"
    )]
    fn apply(&mut self, effect: Effect, _: &mut Vec<Input>) -> Result<(), Infallible> {
        if let Effect::Play(verbatim_model::Earcon::Error, _) = effect {
            panic!("the test's panic in an effect's apply");
        }
        Ok(())
    }

    fn take<D: Steps>(&mut self, woken: Input, _: &D) -> Taken {
        Taken::Inputs(vec![woken])
    }
}

impl Waits for PanicsAtTheErrorSound {
    fn between<D: Steps>(&mut self, _: &D) {}

    fn wait(&mut self, _due: Option<Wake>) -> std::io::Result<Vec<Input>> {
        let woken = self.wakes.pop_front();
        woken
            .map(|woken| vec![woken])
            .ok_or_else(|| std::io::Error::other("the test's end"))
    }
}

/// A panic in an effect's apply, with Down held by a job that waits and
/// Control pressed and released behind it, hands Core's end the reducer
/// with its unsent keys whole: Down's stroke, then Control's press and
/// release, so Control is not left down (ADR 0010, "The guardian").
#[test]
fn a_panic_with_controls_release_deferred_sends_it() {
    use verbatim_core_rewrite::commands::Resolved;
    use verbatim_core_rewrite::{KeySpeech, Press, probe};
    use verbatim_model::KeySeq;
    use verbatim_model::stroke::{HeldStroke, SentTransition, Stroke};
    let stroke = |vk, sequence| Stroke {
        vk,
        scan_code: 0,
        extended: false,
        sequence,
    };
    let down = HeldStroke {
        stroke: stroke(0x28, 1),
        modifiers: Vec::new(),
    };
    let waits = probe::Job::new("waits", |mut cx| async move {
        cx.sleep(std::time::Duration::from_secs(60)).await;
        Ok(())
    });
    let press = Press::new(
        KeySeq::new(1),
        Some(down.clone()),
        Time(1_000),
        KeySpeech::Untouched,
        false,
    );
    let control = |pressed, sequence| Input::Deferred {
        stroke: stroke(0x11, sequence),
        pressed,
    };
    let mut shell = PanicsAtTheErrorSound {
        wakes: [
            Input::Pressed(press, Resolved::Runs(waits.into())),
            control(true, 2),
            control(false, 3),
            Input::ErrorLogged(None),
        ]
        .into(),
    };
    let reducer = Reducer::new(
        Time(1_000),
        &ReaderSettings::default(),
        ProcessRun {
            pid: Pid::of::<4>(),
            created: 1,
        },
        NonZeroU32::MIN,
        Integrity::Level(0x2000),
    );
    let (panicked, unsent) = serve_to_end(reducer, &mut shell, |ended, reducer| {
        (
            matches!(ended, Ended::Panicked(_)),
            reducer.into_unsent_keys().0,
        )
    });
    assert!(panicked, "the loop ended by the panic");
    let control = |pressed, sequence| SentTransition::Deferred {
        stroke: stroke(0x11, sequence),
        pressed,
    };
    assert_eq!(
        unsent,
        [
            SentTransition::Held(down),
            control(true, 2),
            control(false, 3)
        ]
    );
}
