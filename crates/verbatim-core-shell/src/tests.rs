//! Helpers for the shell's tests, which count what is logged as a
//! defect, the keyboard hook's wiring as Core's shell runs it, and the
//! hook's view as Core's loop publishes it.

use std::collections::VecDeque;
use std::convert::Infallible;

use verbatim_core_rewrite::Exit;
use verbatim_core_rewrite::commands::hook_gestures;
use verbatim_core_rewrite::commands::{Refused, Resolved};
use verbatim_core_rewrite::{
    ChildKind, DumpAnswer, Effect, FocusWindowRead, Idleness, InUse, Input, Integrity, KeySpeech,
    LaunchTicket, Peer, Press, Reducer, Reply, StartWindow, ToChild, WindowRead, sim,
};
use verbatim_core_shell_logic::act::Acted;
use verbatim_core_shell_logic::child::FromChild;
use verbatim_core_shell_logic::inbox::{Item, LaunchedChild, Parts, Read, Waking};
use verbatim_core_shell_logic::outside::{Defect, NotOpen, Outside, Told};
use verbatim_core_shell_logic::recording::{Answered, Recording};
use verbatim_core_shell_logic::start::Ignored;
use verbatim_core_shell_logic::{ExitRead, RunOpened};
use verbatim_input::{
    Act, DecisionConfig, HoldPermit, HookTable, HookedKey, KeyEvent, KeyInput, KeySource,
    RaisedGesture, TableGeneration, TestMachine,
};
use verbatim_input_windows::{ForegroundView, ViewPublisher};
use verbatim_log::LineKind;
use verbatim_model::synth::SynthRequest;
use verbatim_model::{HookForeground, KeySeq, Pid, Role, TraceId, UtteranceId, WindowHandle};
use verbatim_protocol::peer::batch::{Done, StepOutcome, Vitals};
use verbatim_protocol::peer::end::EndWhy;
use verbatim_protocol::peer::message::{
    ListenerAsk, ListenerResult, OutpostAsk, OutpostResult, ToAssignedOutpost, ToListener,
    ToUnassignedOutpost,
};
use verbatim_protocol::peer::recording::ToGuardian;
use verbatim_protocol::peer::walk_answers::ReaderCrossingWalkEnd;
use verbatim_protocol::peer::{
    FromListener, ListenerTell, PeerGeneration, ProcessRun, RequestNumber, Time, fixtures,
};
use verbatim_recording::recorder::{Carrier, Recorder, unrecorded};
use verbatim_speech::reducer::Say;
use verbatim_speech::{EventSound, Renderer};
use verbatim_test_log::{Line, logged};
use verbatim_windows_calls::api::carrier::AfterTurns;
use verbatim_windows_calls::api::{
    Hands, LiveTurns, MenuAt, MenuPosted, Opened, Sends, Stamp, Stamped, TestFault, Turn, Untaken,
};
use verbatim_windows_calls::json::Body;
use verbatim_windows_calls::utf16::Utf16;

use crate::harness::Acts;
use crate::{Lost, Steps};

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
        let own = ProcessRun {
            pid: Pid::of::<4>(),
            created: 1,
        };
        Self {
            machine: TestMachine::new(
                DecisionConfig::default(),
                hook_gestures(&verbatim_config::Settings::default()),
            ),
            reducer: Reducer::new(
                Time(1_000),
                verbatim_config::Settings::default(),
                own,
                std::num::NonZeroU32::MIN,
                verbatim_core_rewrite::Integrity::Level(0x2000),
                None,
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
        verbatim_core_rewrite::Goes::NOT_NOW,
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
        let effects =
            steps.flat_map(|input| wiring.reducer.step(input, Time(KEY_AT_US)).into_effects());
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
    body: impl FnOnce(Turn<'_, LiveTurns<verbatim_live::System>>) -> R,
) -> R {
    let mut turns =
        LiveTurns::of_thread(verbatim_live::System, Carrier::of(recorder)).expect("the one");
    let Ok(((), turn)) = Turn::start(&mut turns, Stamped::made(Stamp::Off, ()));
    body(turn)
}

/// What Core's thread writes by once its turns are over, on this thread, whose
/// turns are over from here on.
pub(crate) fn after_turns(recorder: &'static Recorder) -> AfterTurns {
    let turns = LiveTurns::of_thread(verbatim_live::System, Carrier::of(recorder));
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
    let mut turns =
        LiveTurns::of_thread(verbatim_live::System, Carrier::of(recorder)).expect("the one");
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

/// The parts of what the gap test's Core takes, its launches answered with
/// no process behind them.
#[derive(Debug)]
enum Rigged {}

impl Parts for Rigged {
    type Ticket = LaunchTicket;
    type Launched = LaunchedChild;
    type Exit = PeerGeneration;
    type Lost = Lost;
    type Reply = ();
}

/// Core's children and Windows as the gap test meets them: each launch
/// answered as Core next wakes, a ping or a `Barrier` answered by itself so,
/// each other request noted for the test to answer, and each published view
/// stored through the hook's own publisher.
struct Commits {
    publisher: ViewPublisher,
    windows: Unfronted,
    ignored: Ignored<()>,
    acts: Acts,
    renderer: Renderer,
    recording: Recording<(), ()>,
    /// What Core is next woken with, in order.
    woken: VecDeque<Waking<Rigged>>,
    /// Each request sent that no reader answers by itself, with its
    /// child's generation, in order.
    asked: Vec<(PeerGeneration, RequestNumber)>,
}

/// Windows with the window in front gone, so that the foreground object is
/// the focus's outermost entry, with no window hung, and with Core's own
/// program found gone as the Core rig's shell finds it.
struct Unfronted;

impl crate::windows::Windows for Unfronted {
    type Miss = Infallible;

    fn hung(&mut self, _: WindowHandle) -> Result<bool, Infallible> {
        Ok(false)
    }

    fn in_use(&mut self) -> Result<Option<InUse>, Infallible> {
        Ok(None)
    }

    fn event_window(
        &mut self,
        _: WindowHandle,
        _: &dyn Fn(Pid) -> bool,
    ) -> Result<WindowRead, Infallible> {
        panic!("only the window in front is asked for")
    }

    fn focus_window(&mut self, _: StartWindow) -> Result<FocusWindowRead, Infallible> {
        Ok(FocusWindowRead::Gone)
    }

    fn foreground_window(&mut self) -> Result<Option<WindowHandle>, Infallible> {
        panic!("only the focus's window is asked for")
    }

    fn open_run(&mut self, run: ProcessRun) -> Result<RunOpened, Infallible> {
        Ok(if run == OWN {
            RunOpened::Gone
        } else {
            RunOpened::Running(Some(CORES_LEVEL))
        })
    }

    fn exit_code(&mut self, _: Pid) -> Result<ExitRead, Infallible> {
        panic!("no child exits")
    }
}

/// What the test's Core reaches: nothing but its children and the hook's
/// view.
impl Outside for Commits {
    type Parts = Rigged;
    type Miss = Infallible;
    type Windows = Unfronted;
    type Process = ();
    type Acts = Acts;
    type Copying = ();
    type Judged = ();
    type Exited = Exit;

    fn stepped(&mut self) {}

    fn published(&self) -> Option<HookForeground> {
        self.publisher.published()
    }

    fn publish(&mut self, view: Option<HookForeground>, _: Acted) {
        self.publisher.set(view);
    }

    fn table_generation(&self) -> TableGeneration {
        TableGeneration::FIRST
    }

    fn publish_table(&mut self, table: HookTable, _: Acted) {
        panic!("no step of these gives the hook a table: {table:?}")
    }

    fn applying(
        &mut self,
        _: Option<TraceId>,
        apply: impl FnOnce(&mut Self) -> Result<(), Exit>,
    ) -> Result<(), Exit> {
        apply(self)
    }

    fn windows(&mut self) -> (&mut Unfronted, &Ignored<()>) {
        (&mut self.windows, &self.ignored)
    }

    fn acts(&mut self) -> &mut Acts {
        &mut self.acts
    }

    fn ready_event(&self) -> Option<Utf16> {
        None
    }

    fn show_menu(&mut self, at: MenuAt) -> Result<MenuPosted, Infallible> {
        panic!("no menu is asked for: {at:?}")
    }

    fn ticket(&mut self, named: LaunchTicket) -> Result<LaunchTicket, Exit> {
        Ok(named)
    }

    fn stray(&self) -> impl Fn(PeerGeneration) + Send + Sync + 'static {
        |_| {}
    }

    fn adopt(
        &mut self,
        _: PeerGeneration,
        launched: LaunchedChild,
        _: &impl Hands,
    ) -> (Pid, Option<Utf16>) {
        (launched.pid, launched.recording)
    }

    fn exiting(&self, _: PeerGeneration) -> Option<Pid> {
        None
    }

    fn ended(&mut self, _: PeerGeneration, _: Pid, _: ExitRead) {}

    fn watch(&mut self, _: ProcessRun, _: Acted, _: &impl Hands) {}

    fn unwatch(&mut self, _: ProcessRun, _: Acted) {}

    fn close(&mut self, _: PeerGeneration, _: Acted, _: &impl Hands) -> Result<(), NotOpen> {
        Ok(())
    }

    fn launch(&mut self, ticket: LaunchTicket, kind: ChildKind, _: Acted) {
        let pid = Pid::of::<1000>();
        let launched = Item::Launched(
            ticket,
            LaunchedChild {
                pid,
                kind,
                recording: None,
            },
        );
        self.woken.push_back(Waking::Item(launched));
    }

    fn write(
        &mut self,
        to: PeerGeneration,
        message: ToChild,
        _: &Body,
        _: &impl Sends,
    ) -> Result<(), NotOpen> {
        match answered_by_itself(&message) {
            Some(answer) => self.woken.push_back(Waking::Message(to, answer)),
            None => self.asked.extend(message.asks().map(|number| (to, number))),
        }
        Ok(())
    }

    fn end_child(&mut self, _: PeerGeneration, _: EndWhy, _: Acted) {}

    fn renderer(&mut self) -> &mut Renderer {
        &mut self.renderer
    }

    fn say(&mut self, _: Say, _: &impl Hands) {}

    fn save(&mut self, _: verbatim_config::Settings, _: Acted) {}

    fn stop_speech(&mut self, _: &impl Hands) {}

    fn drop_speech(&mut self, _: Vec<UtteranceId>, _: &impl Hands) {}

    fn apply_speech(&mut self, _: RequestNumber, _: SynthRequest, _: &impl Hands) {}

    fn play(&mut self, _: EventSound) {}

    fn stop_keys(&mut self, _: Acted) {}

    fn lost(&mut self, _: Lost) -> Result<Lost, Exit> {
        panic!("no thread is lost")
    }

    fn read(&mut self, _: Read<()>, _: &impl Steps) {}

    fn idle(&mut self, (): ()) -> Reply<Idleness> {
        Reply::new(|_| {})
    }

    fn tree(&mut self, (): ()) -> Reply<DumpAnswer> {
        Reply::new(|_| {})
    }

    fn menu_told(&mut self, (): (), _: MenuPosted) {}

    fn dump(&mut self, (): ()) {}

    fn recording(&mut self) -> &mut Recording<(), ()> {
        &mut self.recording
    }

    fn open_readers(&self) -> Vec<PeerGeneration> {
        Vec::new()
    }

    fn ask_guardian(&mut self, request: ToGuardian) {
        panic!("no recording is asked for: {request:?}")
    }

    fn begin_copying(&mut self, _: &Utf16, _: &impl Hands) -> ((), ()) {
        ((), ())
    }

    fn record_sound(&mut self, _: &Utf16) {}

    fn save_rests(&mut self, _: &Utf16, (): ()) {}

    fn recording_told(&mut self, _: Option<()>, _: Answered) {}

    fn fault(&mut self, fault: &TestFault) -> Result<(), Exit> {
        panic!("no fault is asked for: {fault:?}")
    }

    fn tell(&mut self, _: Told) {}

    fn defect(&mut self, defect: Defect) {
        panic!("a defect of the shell's: {defect:?}")
    }
}

/// What a reader answers `message` with by itself, at once, as the Core
/// rig's readers do: a ping with nothing abandoned, a `Barrier` idle.
fn answered_by_itself(message: &ToChild) -> Option<FromChild> {
    let pong = Vitals { abandoned: 0 };
    let listener = |number, result| FromChild::Listener(sim::listener_answer(number, result));
    let outpost = |number, result| FromChild::Outpost(sim::outpost_answer(number, result));
    match message {
        ToChild::Listener(ToListener::Ask(ask)) => match ask.ask {
            ListenerAsk::Ping => Some(listener(ask.number, ListenerResult::Pong(pong))),
            ListenerAsk::Barrier => Some(listener(ask.number, ListenerResult::Idle)),
            ListenerAsk::Steps(_) => None,
        },
        ToChild::Assigned(ToAssignedOutpost::Ask(ask)) => match ask.ask {
            OutpostAsk::Ping => Some(outpost(ask.number, OutpostResult::Pong(pong))),
            OutpostAsk::Barrier => Some(outpost(ask.number, OutpostResult::Idle)),
            OutpostAsk::Steps(_) | OutpostAsk::Follow(_) => None,
        },
        ToChild::Unassigned(ToUnassignedOutpost::Ping { number, .. }) => {
            Some(outpost(*number, OutpostResult::Pong(pong)))
        }
        ToChild::Listener(_)
        | ToChild::Unassigned(_)
        | ToChild::Assigned(_)
        | ToChild::Recording(_) => None,
    }
}

impl Commits {
    /// The last request sent to `generation`.
    fn last(&self, generation: PeerGeneration) -> RequestNumber {
        let mut asked = self.asked.iter().rev();
        let last = asked.find(|(to, _)| *to == generation);
        last.expect("a request was sent").1
    }

    /// Wakes Core, through its own loop's turn, with what waits for it, and
    /// with what that brings, until nothing does.
    fn wakes(&mut self, reducer: &mut Reducer) {
        let clock = verbatim_live::System;
        let mut turns = LiveTurns::of_thread(clock, Carrier::of(unrecorded())).expect("the one");
        while let Some(woken) = self.woken.pop_front() {
            let woken = Untaken::items([Stamped::made(Stamp::Off, woken)]);
            let turned = verbatim_core_shell_logic::serve::turn(reducer, self, &mut turns, woken);
            turned.expect("no thread is lost");
        }
    }
}

/// Core's own process in the gap test.
const OWN: ProcessRun = ProcessRun {
    pid: Pid::of::<4>(),
    created: 1,
};

/// Core's integrity level, and the application's.
const CORES_LEVEL: u32 = 0x2000;

/// The gap that let every caret key pass unheld: Core's records, stepped
/// through Core's own loop, must reach the hook's view. The real reducer
/// commits a focused edit field whose program opened at Core's level,
/// each input taken and stepped by `serve::turn`, its view stored through the hook's
/// publisher; then the hook's decision machine, deciding Down with the
/// permit the hook makes from that view and the view's window in front,
/// holds it.
#[test]
fn a_caret_key_in_an_edit_field_core_committed_is_held() {
    let (writer, reader) = ForegroundView::new();
    let mut world = Commits {
        publisher: writer,
        windows: Unfronted,
        ignored: Ignored::none(),
        renderer: Renderer::builtin(),
        acts: Acts::new(verbatim_live::core_shell::Shell, unrecorded()),
        recording: Recording::Off,
        woken: VecDeque::new(),
        asked: Vec::new(),
    };
    let mut reducer = Reducer::new(
        Time(1_000),
        verbatim_config::Settings::default(),
        OWN,
        std::num::NonZeroU32::MIN,
        Integrity::Level(CORES_LEVEL),
        None,
    );
    started(unrecorded(), |mut turn| {
        verbatim_core_shell_logic::serve::begin(&mut reducer, &mut world, &mut turn)
    })
    .expect("Core goes on");
    world.wakes(&mut reducer);
    let listener = reducer.serving(Peer::Listener).expect("the listener runs");
    let wake = |reducer: &mut Reducer, world: &mut Commits, from, message| {
        world.woken.push_back(Waking::Message(from, message));
        world.wakes(reducer);
    };
    // The listener tells of the focus, then answers its read: an edit
    // field, with nothing above it.
    let focus = ListenerTell::UiaFocus(sim::focus_of(1, 1, None));
    let told = FromListener::Event(Box::new(focus));
    wake(
        &mut reducer,
        &mut world,
        listener,
        FromChild::Listener(told),
    );
    let field = sim::classed(1, Role::Document, "RichEditD2DPT", Some(true));
    let walked = sim::walk(Vec::new(), ReaderCrossingWalkEnd::Exhausted);
    let read = sim::answered([Done::Read(field), walked].map(StepOutcome::Done));
    let read = fixtures::listener(fixtures::ended(
        world.last(listener),
        fixtures::answered_as_read(read),
    ));
    wake(
        &mut reducer,
        &mut world,
        listener,
        FromChild::Listener(read),
    );
    // The application, its outpost opened at Core's level, finds it.
    let app = reducer
        .serving(Peer::Outpost(fixtures::RUN))
        .expect("the application's outpost runs");
    let found = sim::answered([StepOutcome::Done(Done::Read(sim::found(1, 1)))]);
    let found = fixtures::outpost(fixtures::ended(
        world.last(app),
        fixtures::answered_as_read(found),
    ));
    wake(&mut reducer, &mut world, app, FromChild::Outpost(found));
    let published = reader.get().expect("Core published a view");
    let permit = HoldPermit::gate(Some(published), false).map_or(HoldPermit::None, |view| {
        HoldPermit::for_window(view, published.window, 0x28, || Ok::<_, Infallible>(false)).unwrap()
    });
    let mut machine = TestMachine::new(
        DecisionConfig::default(),
        hook_gestures(&verbatim_config::Settings::default()),
    );
    let down = KeyInput {
        permit,
        may_mask: published.holds_keys,
        ..KeyInput::user(KeyEvent::new(0x28, true, true), KEY_AT_US)
    };
    let decision = machine.on_key(down);
    assert!(
        matches!(decision.act, Act::Held { .. }),
        "{published:?}: {decision:?}"
    );
}
