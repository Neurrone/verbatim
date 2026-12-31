//! Core's loop over a real reducer and a stand-in shell, which records what
//! it is given: the first step's effects applied before the first wait,
//! inline results stepped after their list, and what ends the loop.

mod sounds;
mod turns;

use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use verbatim_control_protocol::{CommittedFocus, QueueReport};
use verbatim_core::{
    ChildKind, Effect, Exit, Input, Integrity, Leaving, Posted, Reducer, ReducerStart, ShellAct,
    Status, Tell, Wake, probe, sim,
};
use verbatim_input::HookedKey;
use verbatim_model::{FocusTextKind, HookForeground, Pid, WindowHandle};
use verbatim_protocol::peer::batch::Vitals;
use verbatim_protocol::peer::message::OutpostResult;
use verbatim_protocol::peer::step::Activate;
use verbatim_protocol::peer::{Plan, Time, fixtures};

use verbatim_recording::recorder::{Carrier, unrecorded};
use verbatim_windows_calls::api::{
    ClockApi, Hands, LiveTurns, Sends, Stamp, Stamped, Turn, Turns, Untaken,
};

use super::{
    After, Ended, Lost, Shell, Steps, Taken, ThreadName, Waits, serve, serve_to_end, steps,
};

/// What the stand-in shell saw, in order.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Applied(String),
    Waited,
}

/// An input a wait brought, written by its shape.
#[derive(Debug)]
struct Woke(Input);

impl serde::Serialize for Woke {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!("{:?}", self.0))
    }
}

/// `input`, as a wait brings it from a sender that does not record.
fn came(input: Input) -> Untaken<Woke> {
    Untaken::items([Stamped::made(Stamp::Off, Woke(input))])
}

/// A clock that stands still.
pub(crate) struct Still;

impl ClockApi for Still {
    type Unread = Infallible;

    fn now(&mut self) -> Result<u64, Infallible> {
        Ok(1_000)
    }
}

/// Runs `body` in the turn of this thread's start, with nothing recorded.
pub(crate) fn started<R>(body: impl FnOnce(Turn<'_, LiveTurns<Still>>) -> R) -> R {
    let mut turns =
        LiveTurns::of_thread(Still, Carrier::of(unrecorded())).expect("the thread's one");
    let Ok(((), turn)) = Turn::start(&mut turns, Stamped::made(Stamp::Off, ()));
    body(turn)
}

/// The kind of `effect`, as it is shown; of what is asked of speech, done or told, its
/// own.
fn kind(effect: &Effect) -> String {
    let shown = match effect {
        Effect::Speech(ask) => format!("{ask:?}"),
        Effect::Act(act) => format!("{act:?}"),
        Effect::Tell(told) => format!("{told:?}"),
        effect => format!("{effect:?}"),
    };
    let kind = shown.chars().take_while(|c| c.is_alphanumeric());
    kind.collect()
}

/// A shell that refuses every request with a window as hung, applies
/// everything else by noting it, and ends the loop at its first wait.
#[derive(Default)]
struct Recording {
    seen: Vec<Seen>,
    /// When each wait was to end by itself, the first first.
    dues: Vec<Option<Wake>>,
    /// Each view published, with how many effects were applied before it.
    views: Vec<(Option<HookForeground>, usize)>,
}

impl super::sealed::Sealed for Recording {}

impl Shell for Recording {
    type Woken = Woke;
    type Exited = Exit;

    fn publish(&mut self, view: Option<HookForeground>, _: &impl Hands) {
        self.views.push((view, self.seen.len()));
    }

    fn apply(
        &mut self,
        effect: Effect,
        _: Time,
        _: &impl Sends,
        inline: &mut Vec<Input>,
    ) -> Result<(), Exit> {
        if let Effect::Send(sending) = &effect
            && sending.window().is_some()
            && let Some(number) = sending.message().asks()
        {
            inline.push(Input::RefusedHung(number));
        }
        let name = if let Effect::Act(ShellAct::Launch {
            kind: ChildKind::Listener,
            ..
        }) = &effect
        {
            "Launch(Listener)".to_owned()
        } else if let Effect::Tell(Tell::Decided(_, decision)) = &effect {
            format!("Log({decision:?})")
        } else {
            kind(&effect)
        };
        self.seen.push(Seen::Applied(name));
        Ok(())
    }

    fn take<D: Steps>(
        &mut self,
        Woke(woken): Woke,
        _: &D,
        _: &impl Hands,
    ) -> Result<Taken, Self::Exited> {
        Ok(Taken::Inputs(vec![woken]))
    }
}

impl Waits for Recording {
    fn between<D: Steps>(&mut self, _: &D) {}

    fn wait(&mut self, due: Option<Wake>) -> std::io::Result<Untaken<Woke>> {
        self.seen.push(Seen::Waited);
        self.dues.push(due);
        Err(std::io::Error::other("the test's end"))
    }
}

/// A real reducer, noting each input it steps with the step's time.
struct Noted {
    reducer: Reducer,
    /// The hook's view once a first input is stepped, in place of the reducer's.
    view: Option<HookForeground>,
    steps: Vec<(String, u64)>,
}

impl Noted {
    fn new(reducer: Reducer) -> Self {
        Self {
            reducer,
            view: None,
            steps: Vec::new(),
        }
    }

    /// The inputs stepped, in order.
    fn taken(&self) -> Vec<&str> {
        self.steps.iter().map(|(input, _)| input.as_str()).collect()
    }
}

impl Steps for Noted {
    fn step<T: Turns>(
        &mut self,
        input: Input,
        turn: &mut Turn<'_, T>,
    ) -> Result<(verbatim_core::Stepped, Time), T::Miss> {
        let shown = format!("{input:?}");
        let (effects, now) = Steps::step(&mut self.reducer, input, turn)?;
        self.steps.push((shown, now.0));
        Ok((effects, now))
    }

    fn after(&self) -> After<'_> {
        After {
            hook: self.view.filter(|_| !self.steps.is_empty()),
            ..self.reducer.after()
        }
    }

    fn key(&self, hooked: &HookedKey) -> Vec<Input> {
        Steps::key(&self.reducer, hooked)
    }

    fn status(&self) -> Status {
        self.reducer.status()
    }

    fn focus_report(&self) -> CommittedFocus {
        self.reducer.focus_report()
    }

    fn queue_report(&self) -> QueueReport {
        self.reducer.queue_report()
    }

    fn saved(&self) -> Option<Result<verbatim_core::Saved, verbatim_core::Unsaved>> {
        Steps::saved(&self.reducer)
    }
}

/// A new Core.
fn a_reducer() -> Reducer {
    Reducer::new(Time(1_000), ReducerStart::of_test())
}

/// Core's loop steps `Time` before its first wait, so the listener's
/// launch, which `Reducer::new` queued, is applied before Core waits for
/// anything; without it Core would wait for ever.
#[test]
fn the_listeners_launch_is_applied_before_the_first_wait() {
    let mut reducer = a_reducer();
    let mut shell = Recording::default();
    assert!(matches!(
        started(|turn| serve(&mut reducer, &mut shell, turn)),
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

/// The hook's view that a step leaves is published before the step's effects are
/// applied, so that a key pressed at the sound of one is decided by that view, and
/// not by the one before.
#[test]
fn a_steps_view_is_published_before_its_effects() {
    let view = HookForeground {
        window: WindowHandle::of::<7>(),
        holds_keys: true,
        focus_text: FocusTextKind::None,
        keyboard_thread: None,
        desktop_switches: 0,
    };
    let mut noted = Noted::new(a_reducer());
    noted.view = Some(view);
    let mut shell = Recording::default();
    let inputs = vec![Input::Time];
    started(|mut turn| steps(&mut noted, &mut shell, &mut turn, inputs)).expect("Core goes on");
    assert!(!shell.seen.is_empty(), "the step has effects");
    assert_eq!(shell.views, [(Some(view), 0)]);
}

/// Core's first wait ends by itself when the reducer it started is first due,
/// so that a child that never answers is noticed with nothing else to wake
/// Core.
#[test]
fn the_first_wait_ends_when_the_reducer_is_first_due() {
    let mut reducer = a_reducer();
    let mut shell = Recording::default();
    let ended = started(|turn| serve(&mut reducer, &mut shell, turn));
    assert!(matches!(ended, Ended::WaitFailed(_)), "{ended:?}");
    let due = reducer.next_due();
    assert!(due.is_some());
    assert_eq!(shell.dues, [due]);
}

/// A new Core whose own program is [`fixtures::RUN`], with that program's
/// outpost up, so that a request about its windows is sent as it is asked.
fn with_an_outpost() -> Reducer {
    let now = Time(1_000);
    let start = ReducerStart {
        own: fixtures::RUN,
        ..ReducerStart::of_test()
    };
    let mut reducer = Reducer::new(now, start);
    let mut stepped = |input| reducer.step(input, now).into_effects();
    let opens = stepped(Input::Time).into_iter().find_map(|effect| {
        if let Effect::Open(generation, run) = effect {
            Some(Input::Opened(generation, run, Integrity::Unreadable))
        } else {
            None
        }
    });
    let opened = stepped(opens.expect("its own program's opening"));
    let launch = opened.into_iter().find_map(|effect| {
        if let Effect::Act(ShellAct::Launch { ticket, .. }) = effect {
            Some(ticket)
        } else {
            None
        }
    });
    let open = launch.expect("the outpost's launch").launched(|_| {});
    let outpost = open.generation();
    let sent = stepped(Input::Launched(open, Pid::of::<40>()));
    let ping = sent.iter().find_map(|effect| {
        if let Effect::Send(sending) = effect {
            sending.message().asks()
        } else {
            None
        }
    });
    let pong = OutpostResult::Pong(Vitals { abandoned: 0 });
    let pong = sim::outpost_answer(ping.expect("its first ping"), pong);
    let _ = stepped(Input::Outpost(outpost, pong));
    reducer
}

/// A refusal known at once is stepped after the rest of its list: speech is
/// stopped, by the job that asked, before the refusal's own effect.
#[test]
fn an_inline_result_is_stepped_after_its_list() {
    let mut noted = Noted::new(with_an_outpost());
    let asks = probe::Job::new("asks", |mut cx| async move {
        let mut plan = Plan::new();
        let _ = plan.add(Activate {
            subject: fixtures::focus_subject(),
        });
        cx.call(&fixtures::window(7), plan, probe::answered)
            .keep(|core, ticket| core.features.probe.keep_call(Some(ticket)));
        cx.stop_all_speech();
        Ok(())
    });
    let mut shell = Recording::default();
    started(|mut turn| steps(&mut noted, &mut shell, &mut turn, vec![Input::Probe(asks)])).unwrap();
    // The outcome's own trace joins the asking job's.
    let applied = [
        "Started",
        "Send",
        "StopAllSpeech",
        "Log(Joined([TraceId { origin: Core(1), number: 5 }]))",
    ];
    let applied: Vec<Seen> = applied.map(|name| Seen::Applied(name.to_owned())).into();
    assert_eq!(shell.seen, applied);
    assert_eq!(
        noted.taken(),
        ["Probe(asks)", "RefusedHung(RequestNumber(7))"]
    );
}

/// A shell that launches each child at once, its open pipe's stray hook
/// counting in `strays`, and whose first wait fails, as Core's ends.
struct Launching {
    strays: Arc<AtomicUsize>,
}

impl super::sealed::Sealed for Launching {}

impl Shell for Launching {
    type Woken = Woke;
    type Exited = Exit;

    fn publish(&mut self, _: Option<HookForeground>, _: &impl Hands) {}

    fn apply(
        &mut self,
        effect: Effect,
        _: Time,
        _: &impl Sends,
        inline: &mut Vec<Input>,
    ) -> Result<(), Exit> {
        if let Effect::Act(ShellAct::Launch { ticket, .. }) = effect {
            let strays = Arc::clone(&self.strays);
            let open = ticket.launched(move |_| {
                strays.fetch_add(1, Ordering::Relaxed);
            });
            inline.push(Input::Launched(open, Pid::of::<40>()));
        }
        Ok(())
    }

    fn take<D: Steps>(
        &mut self,
        Woke(woken): Woke,
        _: &D,
        _: &impl Hands,
    ) -> Result<Taken, Self::Exited> {
        Ok(Taken::Inputs(vec![woken]))
    }
}

impl Waits for Launching {
    fn between<D: Steps>(&mut self, _: &D) {}

    fn wait(&mut self, _due: Option<Wake>) -> std::io::Result<Untaken<Woke>> {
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
    let reducer = a_reducer();
    let _held = started(|turn| serve_to_end(reducer, &mut shell, turn));
    assert_eq!(strays.load(Ordering::Relaxed), 0);
}

/// Core's exit, as a test's shell ends its loop with it.
#[derive(Debug, PartialEq, Eq)]
struct Exits;

impl From<Exit> for Exits {
    fn from(_: Exit) -> Self {
        Self
    }
}

impl From<Infallible> for Exits {
    fn from(never: Infallible) -> Self {
        match never {}
    }
}

/// A shell whose every wake is of a quit asked, in whose place the first
/// brings `lost`, if there is one, and that exits when Core does.
struct Releasing {
    lost: Option<Taken>,
    /// The kind of each effect applied.
    applied: Vec<String>,
}

impl super::sealed::Sealed for Releasing {}

impl Shell for Releasing {
    type Woken = Woke;
    type Exited = Exits;

    fn publish(&mut self, _: Option<HookForeground>, _: &impl Hands) {}

    fn apply(
        &mut self,
        effect: Effect,
        _: Time,
        _: &impl Sends,
        _: &mut Vec<Input>,
    ) -> Result<(), Exits> {
        self.applied.push(kind(&effect));
        Ok(())
    }

    fn take<D: Steps>(
        &mut self,
        Woke(woken): Woke,
        _: &D,
        _: &impl Hands,
    ) -> Result<Taken, Self::Exited> {
        Ok(match self.lost.take() {
            Some(taken) => taken,
            None => Taken::Inputs(vec![woken]),
        })
    }
}

impl Waits for Releasing {
    fn between<D: Steps>(&mut self, _: &D) {}

    fn wait(&mut self, _due: Option<Wake>) -> std::io::Result<Untaken<Woke>> {
        Ok(came(Input::Quit(Leaving::Quit)))
    }
}

/// A lost thread's release, taken at a wake, stops Core's loop with the
/// thread it names, before anything else of that wake is stepped.
#[test]
fn a_lost_threads_release_stops_the_loop() {
    let lost = Lost::Panicked {
        thread: ThreadName::Named("speech".to_owned()),
    };
    let mut reducer = Noted::new(a_reducer());
    let mut shell = Releasing {
        lost: Some(Taken::Release(lost.clone())),
        applied: Vec::new(),
    };
    let ended = started(|turn| serve(&mut reducer, &mut shell, turn));
    assert!(
        matches!(&ended, Ended::Released(released) if *released == lost),
        "{ended:?}"
    );
    assert_eq!(reducer.taken(), ["Time"]);
}

/// The word that no synthesizer could be started stops Core's loop with what
/// was tried, before anything else of that wake is stepped.
#[test]
fn no_synthesizer_stops_the_loop_with_what_was_tried() {
    let tried = vec![verbatim_model::synth::Unstarted {
        synthesizer: verbatim_model::synth::SynthId::new("espeak"),
        step: "launching its host".to_owned(),
        why: "no".to_owned(),
    }];
    let mut reducer = Noted::new(a_reducer());
    let mut shell = Releasing {
        lost: Some(Taken::NoSpeech(tried.clone())),
        applied: Vec::new(),
    };
    let ended = started(|turn| serve(&mut reducer, &mut shell, turn));
    assert!(
        matches!(&ended, Ended::NoSpeech(said) if *said == tried),
        "{ended:?}"
    );
    assert_eq!(reducer.taken(), ["Time"]);
}

/// Core's exit stops the loop with it, once every effect of its step is
/// applied, the release of the keys still unsent and the stop of speech last.
#[test]
fn cores_exit_stops_the_loop() {
    let mut reducer = a_reducer();
    for input in std::iter::once(Input::Time).chain(sim::unsent_keys(Time(1_000)).0) {
        let _ = reducer.step(input, Time(1_000));
    }
    let mut reducer = Noted::new(reducer);
    let mut shell = Releasing {
        lost: None,
        applied: Vec::new(),
    };
    let ended = started(|turn| serve(&mut reducer, &mut shell, turn));
    assert!(matches!(ended, Ended::Exited(Exits)), "{ended:?}");
    assert_eq!(reducer.taken(), ["Time", "Quit(Quit)"]);
    assert_eq!(shell.applied, ["Decided", "ReleaseAtExit", "StopAllSpeech"]);
}

/// A thread is shown by its name, or as unnamed with its id, as a
/// hand-off's line writes it.
#[test]
fn a_thread_is_shown_by_its_name() {
    let named = ThreadName::Named("speech".to_owned());
    let unnamed = ThreadName::Unnamed("ThreadId(7)".to_owned());
    assert_eq!(serde_json::to_string(&named).unwrap(), "\"speech\"");
    assert_eq!(unnamed.to_string(), "an unnamed thread, ThreadId(7)");
}

/// A shell whose waits bring `wakes`, the first first, and that panics as
/// it applies the error sound, as a defect in an effect's apply would.
struct PanicsAtTheErrorSound {
    wakes: std::collections::VecDeque<Untaken<Woke>>,
}

impl super::sealed::Sealed for PanicsAtTheErrorSound {}

impl Shell for PanicsAtTheErrorSound {
    type Woken = Woke;
    type Exited = Exit;

    fn publish(&mut self, _: Option<HookForeground>, _: &impl Hands) {}

    #[expect(
        clippy::panic_in_result_fn,
        reason = "the panic in an effect's apply is what the test makes"
    )]
    fn apply(
        &mut self,
        effect: Effect,
        _: Time,
        _: &impl Sends,
        _: &mut Vec<Input>,
    ) -> Result<(), Exit> {
        if let Effect::Play(sounded) = effect
            && sounded.earcon() == verbatim_model::Earcon::Error
        {
            panic!("the test's panic in an effect's apply");
        }
        Ok(())
    }

    fn take<D: Steps>(
        &mut self,
        Woke(woken): Woke,
        _: &D,
        _: &impl Hands,
    ) -> Result<Taken, Self::Exited> {
        Ok(Taken::Inputs(vec![woken]))
    }
}

impl Waits for PanicsAtTheErrorSound {
    fn between<D: Steps>(&mut self, _: &D) {}

    fn wait(&mut self, _due: Option<Wake>) -> std::io::Result<Untaken<Woke>> {
        self.wakes
            .pop_front()
            .ok_or_else(|| std::io::Error::other("the test's end"))
    }
}

/// A panic in an effect's apply, with Down held by a job that waits and
/// Control pressed and released behind it, hands Core's end the reducer
/// with its unsent keys whole: Down's stroke, then Control's press and
/// release, so Control is not left down (ADR 0010, "The guardian").
#[test]
fn a_panic_with_controls_release_deferred_sends_it() {
    let ([down, pressed, released], keys) = sim::unsent_keys(Time(1_000));
    let mut shell = PanicsAtTheErrorSound {
        wakes: [
            down,
            pressed,
            released,
            Input::Posted(Posted::ErrorLogged { line: None }),
        ]
        .map(came)
        .into(),
    };
    let reducer = a_reducer();
    let (ended, reducer) = started(|turn| serve_to_end(reducer, &mut shell, turn));
    assert!(matches!(ended, Ended::Panicked(_)), "{ended:?}");
    assert_eq!(reducer.into_unsent_keys().0, keys);
}
