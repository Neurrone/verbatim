//! Core's loop over a stand-in shell, which records what it is given: the
//! first step's effects applied before the first wait, inline results
//! stepped after their list, and `Time` stepped first when due.

mod sounds;
mod turns;

use std::collections::BTreeSet;
use std::convert::Infallible;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use verbatim_config::SoundVolume;
use verbatim_core_rewrite::{
    ChildKind, Committed, Decision, Effect, Exit, Input, Integrity, LaunchTicket, Leaving,
    QueueReport, Reducer, Status, Stepped, ToChild, Wake,
};
use verbatim_input::HookedKey;
use verbatim_model::Pid;
use verbatim_model::{FocusTextKind, HookForeground, WindowHandle};
use verbatim_protocol::peer::fixtures::{TRACE, request};
use verbatim_protocol::peer::message::{Ask, Handled, HeldView, ListenerAsk, ToListener};
use verbatim_protocol::peer::{PeerGeneration, ProcessRun, RequestNumber, Time};

use verbatim_recording::recorder::{Carrier, Recorder};
use verbatim_windows_calls::api::{
    ClockApi, Hands, LiveTurns, Sends, Stamp, Stamped, Turn, Turns, Untaken,
};

use super::{Ended, Lost, Shell, Steps, Taken, ThreadName, Waits, serve, serve_to_end, steps};

/// What the stand-in shell saw, in order.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Applied(String),
    /// The hook's view published, by its count of switches.
    Published(Option<u32>),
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
        LiveTurns::of_thread(Still, Carrier::of(&Recorder::Off)).expect("the thread's one");
    let Ok(((), turn)) = Turn::start(&mut turns, Stamped::made(Stamp::Off, ()));
    body(turn)
}

/// A shell that refuses every request with a window as hung, applies
/// everything else by noting it, and ends the loop at its first wait,
/// unless it has a wake to hand out.
#[derive(Default)]
struct Recording {
    seen: Vec<Seen>,
    /// What each wait brings, the last first.
    wakes: Vec<Input>,
    /// Whether what it saw includes each view published.
    publishes: bool,
    /// When each wait was to end by itself, the first first.
    dues: Vec<Option<Wake>>,
}

impl super::sealed::Sealed for Recording {}

impl Shell for Recording {
    type Woken = Woke;
    type Exited = Exit;

    fn publish(&mut self, view: Option<HookForeground>, _: &impl Hands) {
        let published = Seen::Published(view.map(|view| view.desktop_switches));
        if self.publishes {
            self.seen.push(published);
        }
    }

    fn apply(
        &mut self,
        effect: Effect,
        _: Time,
        _: Option<SoundVolume>,
        _: &impl Sends,
        inline: &mut Vec<Input>,
    ) -> Result<(), Exit> {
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
            | Effect::EndChild(..)
            | Effect::Say(..)
            | Effect::ApplySpeech { .. }
            | Effect::StopAllSpeech
            | Effect::DropStaleSpeech(_)
            | Effect::SendKeys(_)
            | Effect::Reminded
            | Effect::ReleaseAtExit(_)
            | Effect::Press(_)
            | Effect::Check(_)
            | Effect::Work(..)
            | Effect::AbandonWork(_)
            | Effect::Ready
            | Effect::OutpostEnded(..)
            | Effect::Started(_)
            | Effect::Answer(_)
            | Effect::ShowMenu
            | Effect::KeyTable(_)
            | Effect::Save(_)
            | Effect::Play(..)
            | Effect::Gesture(..)) => format!("{other:?}")
                .chars()
                .take_while(|c| c.is_alphanumeric())
                .collect(),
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
        self.wakes
            .pop()
            .map(came)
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

/// What a script gives for an input: its effects, or a whole step.
trait Comes {
    fn stepped(self) -> Stepped;
}

impl Comes for Vec<Effect> {
    fn stepped(self) -> Stepped {
        Stepped::made(self, None)
    }
}

impl Comes for Stepped {
    fn stepped(self) -> Stepped {
        self
    }
}

impl<R: Comes, F: FnMut(&Input) -> R> Steps for Scripted<F> {
    fn step<T: Turns>(
        &mut self,
        input: Input,
        turn: &mut Turn<'_, T>,
    ) -> Result<(Stepped, Time), T::Miss> {
        let now = Time(turn.next_time()?);
        let stepped = (self.script)(&input).stepped();
        self.taken.push(format!("{input:?}"));
        Ok((stepped, now))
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

    fn voice_volume(&self) -> Option<verbatim_config::SoundVolume> {
        None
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
        verbatim_config::Settings::default(),
        ProcessRun {
            pid: Pid::of::<4>(),
            created: 1,
        },
        NonZeroU32::MIN,
        Integrity::Level(0x2000),
        None,
    );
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

/// Core's first wait ends by itself when the reducer it started is first due,
/// so that a child that never answers is noticed with nothing else to wake
/// Core.
#[test]
fn the_first_wait_ends_when_the_reducer_is_first_due() {
    let mut reducer = turns::a_reducer();
    let mut shell = Recording::default();
    let ended = started(|turn| serve(&mut reducer, &mut shell, turn));
    assert!(matches!(ended, Ended::WaitFailed(_)), "{ended:?}");
    let due = reducer.next_due();
    assert!(due.is_some());
    assert_eq!(shell.dues, [due]);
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
        | Input::SpeechApplied { .. }
        | Input::ErrorLogged(_)
        | Input::Say(_)
        | Input::Remind(_)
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
    started(|mut turn| steps(&mut reducer, &mut shell, &mut turn, vec![Input::Time])).unwrap();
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
    started(|mut turn| steps(&mut reducer, &mut shell, &mut turn, vec![Input::Time])).unwrap();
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
        wakes: vec![Input::PipeEnded(generation)],
        ..Recording::default()
    };
    assert!(matches!(
        started(|turn| serve(&mut reducer, &mut shell, turn)),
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

impl super::sealed::Sealed for Launching {}

impl Shell for Launching {
    type Woken = Woke;
    type Exited = Exit;

    fn publish(&mut self, _: Option<HookForeground>, _: &impl Hands) {}

    fn apply(
        &mut self,
        effect: Effect,
        _: Time,
        _: Option<SoundVolume>,
        _: &impl Sends,
        inline: &mut Vec<Input>,
    ) -> Result<(), Exit> {
        if let Effect::Launch(ticket, _) = effect {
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
    let reducer = Reducer::new(
        Time(1_000),
        verbatim_config::Settings::default(),
        ProcessRun {
            pid: Pid::of::<4>(),
            created: 1,
        },
        NonZeroU32::MIN,
        Integrity::Level(0x2000),
        None,
    );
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

/// A shell whose one wake hands back another thread's `ReleaseHeldKeys`,
/// for the thread it names, and that exits when Core does.
struct Releasing {
    lost: Option<Taken>,
    /// Each effect applied, as shown.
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
        _: Option<SoundVolume>,
        _: &impl Sends,
        _: &mut Vec<Input>,
    ) -> Result<(), Exits> {
        self.applied.push(format!("{effect:?}"));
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
        Ok(came(Input::Hooked))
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
        lost: Some(Taken::Release(lost.clone())),
        applied: Vec::new(),
    };
    let ended = started(|turn| serve(&mut reducer, &mut shell, turn));
    assert!(
        matches!(&ended, Ended::Released(released) if *released == lost),
        "{ended:?}"
    );
    assert_eq!(reducer.taken, ["Time"]);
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
    let mut reducer = Scripted {
        script: |_: &Input| Vec::new(),
        taken: Vec::new(),
        due: None,
    };
    let mut shell = Releasing {
        lost: Some(Taken::NoSpeech(tried.clone())),
        applied: Vec::new(),
    };
    let ended = started(|turn| serve(&mut reducer, &mut shell, turn));
    assert!(
        matches!(&ended, Ended::NoSpeech(said) if *said == tried),
        "{ended:?}"
    );
    assert_eq!(reducer.taken, ["Time"]);
}

/// Core's exit stops the loop with it.
#[test]
fn cores_exit_stops_the_loop() {
    let mut reducer = Scripted {
        script: |input: &Input| {
            if let Input::Hooked = input {
                let effects = vec![Effect::Save(Box::default()), Effect::StopAllSpeech];
                Stepped::made(effects, Some(Exit::asked(Leaving::Quit, TRACE)))
            } else {
                Vec::new().stepped()
            }
        },
        taken: Vec::new(),
        due: None,
    };
    let mut shell = Releasing {
        lost: None,
        applied: Vec::new(),
    };
    let ended = started(|turn| serve(&mut reducer, &mut shell, turn));
    assert!(matches!(ended, Ended::Exited(Exits)), "{ended:?}");
    assert_eq!(reducer.taken, ["Time", "Hooked"]);
    let save = format!("{:?}", Effect::Save(Box::default()));
    assert_eq!(shell.applied, [save.as_str(), "StopAllSpeech"]);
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
        _: Option<SoundVolume>,
        _: &impl Sends,
        _: &mut Vec<Input>,
    ) -> Result<(), Exit> {
        if let Effect::Play(verbatim_model::Earcon::Error, _) = effect {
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
        verbatim_core_rewrite::Goes::held(down.clone()),
        Time(1_000),
        KeySpeech::Untouched,
        false,
    );
    let control = |pressed, sequence| Input::Deferred {
        stroke: stroke(0x11, sequence),
        pressed,
        key: None,
    };
    let mut shell = PanicsAtTheErrorSound {
        wakes: [
            Input::Pressed(press, Resolved::Runs(waits.into())),
            control(true, 2),
            control(false, 3),
            Input::ErrorLogged(None),
        ]
        .map(came)
        .into(),
    };
    let reducer = Reducer::new(
        Time(1_000),
        verbatim_config::Settings::default(),
        ProcessRun {
            pid: Pid::of::<4>(),
            created: 1,
        },
        NonZeroU32::MIN,
        Integrity::Level(0x2000),
        None,
    );
    let (ended, reducer) = started(|turn| serve_to_end(reducer, &mut shell, turn));
    assert!(matches!(ended, Ended::Panicked(_)), "{ended:?}");
    let unsent = reducer.into_unsent_keys().0;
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
