//! Core's shell and the control plane, over a real pipe of each test's own:
//! a request forwarded to Core's thread, taken between two steps, and
//! answered through its token.

use std::thread::JoinHandle;
use std::time::Duration;

use verbatim_recording::recorder::testing::by;
use verbatim_recording::recorder::{Carrier, Stamp, Stamped};
use verbatim_windows_calls::api::{Hands, LiveTurns, MenuAt, MenuEnded, MenuPosted, Turn};

use crate::windows::IgnoredProcesses;
use verbatim_config::ThemeOptions;
use verbatim_control::client::Client;
use verbatim_control::plane::ABANDONED;
use verbatim_control::protocol::{
    Frame, OutpostState, OutpostStatus, ReplyPayload, Request, StatusInfo,
};
use verbatim_core_rewrite::{
    ControlInput, Decision, Effect, HarnessNumber, Idleness, Input, LaunchTicket, Leaving, Reducer,
    ToChild, Wake,
};
use verbatim_input::RaisedGesture;
use verbatim_live::core_shell::door::launch::OutpostOptions;
use verbatim_model::{Earcon, GestureId, Pid, ReaderSettings, TraceId, WindowHandle};
use verbatim_protocol::peer::end::{ChildEnd, ReaderEnd};
use verbatim_protocol::peer::fixtures::request;
use verbatim_protocol::peer::message::{Ask, Handled, HeldView, ListenerAsk, ToListener};
use verbatim_protocol::peer::{PeerGeneration, ProcessRun, Time};
use verbatim_speech::{ActiveTheme, EventSound, Renderer};
use verbatim_test_log::logged;

use crate::control::MENU_ENDED;
use crate::harness::{Fault, ReadyEvent};
use crate::launch::Launcher;
use crate::shell::{
    CoreShell, Detached, Devices, Dumps, Item, Stop, Unstarted, Watched, test_pipe,
};
use crate::windows::Windows;
use crate::{Shell, Taken, Waits};

/// How long a test waits for what it is owed before it fails.
const BOUND: Duration = Duration::from_secs(10);

pub(super) struct NoWindows;

impl Windows for NoWindows {
    type Miss = std::convert::Infallible;

    fn hung(&mut self, _: WindowHandle) -> Result<bool, Self::Miss> {
        Ok(false)
    }

    fn in_use(&mut self) -> Result<Option<verbatim_core_rewrite::InUse>, Self::Miss> {
        Ok(None)
    }

    fn event_window(
        &mut self,
        _: WindowHandle,
        _: &dyn Fn(verbatim_model::Pid) -> bool,
    ) -> Result<verbatim_core_rewrite::WindowRead, Self::Miss> {
        Ok(verbatim_core_rewrite::WindowRead::Gone)
    }

    fn focus_window(
        &mut self,
        _: verbatim_core_rewrite::StartWindow,
    ) -> Result<verbatim_core_rewrite::FocusWindowRead, Self::Miss> {
        Ok(verbatim_core_rewrite::FocusWindowRead::Gone)
    }

    fn foreground_window(&mut self) -> Result<Option<WindowHandle>, Self::Miss> {
        Ok(None)
    }

    /// The test's opening is Windows' own, unrecorded.
    fn open_run(
        &mut self,
        run: verbatim_protocol::peer::ProcessRun,
    ) -> Result<verbatim_core_shell_logic::RunOpened, Self::Miss> {
        crate::windows::system(verbatim_recording::recorder::unrecorded()).open_run(run)
    }

    /// The test's read of an exit is Windows' own, unrecorded.
    fn exit_code(
        &mut self,
        pid: verbatim_model::Pid,
    ) -> Result<verbatim_core_shell_logic::ExitRead, Self::Miss> {
        crate::windows::system(verbatim_recording::recorder::unrecorded()).exit_code(pid)
    }
}

fn start(pipe: &str) -> Result<CoreShell<NoWindows, Detached>, Unstarted> {
    start_with(pipe, Dumps::untraced(), Detached::attach)
}

/// A renderer whose theme finds each of its sound files.
fn sounding() -> Renderer {
    let theme = verbatim_config::Theme::builtin_default();
    let sound = |_: &str| verbatim_audio::Sound::tone(440, 1).ok().map(Ok);
    Renderer::new(
        ActiveTheme::new(theme, sound, ThemeOptions::default()),
        None,
    )
}

/// A shell serving `pipe`, writing `dumps`, with the devices `attach`
/// makes.
fn start_with<D: Devices>(
    pipe: &str,
    dumps: Dumps,
    attach: impl FnOnce(
        &mut verbatim_live::core_shell::door::link::RootPort<crate::shell::ToCore>,
        (
            &crate::shell::CoreInbox,
            &verbatim_control::plane::PlaneInbox,
        ),
    ) -> std::io::Result<D>,
) -> Result<CoreShell<NoWindows, D>, Unstarted> {
    let launcher = Launcher::beside(
        &std::env::temp_dir(),
        (OutpostOptions::default(), false),
        Vec::new(),
        std::num::NonZeroU32::MIN,
    );
    let control = (
        pipe,
        ReadyEvent::Unnamed,
        crate::harness::Keyboard::Unhooked,
    );
    CoreShell::start(
        launcher,
        (IgnoredProcesses::none(), sounding()),
        NoWindows,
        control,
        (Watched::unwatched().0, Fault::None, dumps),
        verbatim_recording::recorder::unrecorded(),
        attach,
    )
}

/// A shell serving a pipe of the test's own, and that pipe's name.
fn shell() -> (CoreShell<NoWindows, Detached>, String) {
    let pipe = test_pipe();
    let shell = start(&pipe).expect("the shell starts");
    (shell, pipe)
}

/// A reducer as Core's thread makes it.
fn reducer() -> Reducer {
    let own = ProcessRun {
        pid: Pid::known(std::process::id()).expect("this process"),
        created: 1,
    };
    Reducer::new(
        crate::tests::now(),
        &ReaderSettings::default(),
        own,
        std::num::NonZeroU32::MIN,
        verbatim_core_rewrite::Integrity::Level(0x2000),
    )
}

/// The one item a wait brought.
fn the_item(woken: verbatim_windows_calls::api::Untaken<super::Woken>) -> super::Woken {
    let opened = crate::tests::opened(verbatim_recording::recorder::unrecorded(), woken);
    match <[_; 1]>::try_from(opened) {
        Ok([crate::tests::Brought::Item(item)]) => item,
        other => panic!("one item: {other:?}"),
    }
}

/// What Core's thread takes from its next wake, which must come by the
/// bound.
fn taken<D: Devices>(shell: &mut CoreShell<NoWindows, D>, reducer: &Reducer) -> Vec<Input> {
    let due = Time(crate::tests::now().0 + u64::try_from(BOUND.as_micros()).expect("fits"));
    let woken = shell.wait(Some(Wake::Timer(due))).expect("the wait");
    let woken = the_item(woken);
    match shell.take(woken, reducer, &by()) {
        Ok(Taken::Inputs(inputs)) => inputs,
        Ok(Taken::Release(lost)) => panic!("no thread is lost: {lost:?}"),
        Err(asked) => panic!("no exit is asked: {asked:?}"),
    }
}

/// A client on `pipe` that sends `request` and reads its answer.
fn ask(pipe: &str, request: Request) -> JoinHandle<Frame> {
    let pipe = pipe.to_owned();
    std::thread::spawn(move || {
        let mut client = Client::connect_pipe_named(&pipe).expect("the client connects");
        client.request(request).expect("an answer")
    })
}

/// A second Verbatim's Core fails its start, naming the control pipe.
#[test]
fn a_held_control_pipe_fails_the_start() {
    let (_held, pipe) = shell();
    let refused = start(&pipe).expect_err("the pipe is held");
    assert!(
        matches!(&refused, Unstarted::ControlPipe(error) if error.kind() == std::io::ErrorKind::PermissionDenied),
        "{refused:?}"
    );
}

/// The plane knows the shell's Core has no keyboard hook, as the shell told
/// it at its start: the hook's fault is answered an error, within a bound,
/// with no key sent.
#[test]
fn the_hooks_fault_of_a_core_with_no_hook_is_answered_an_error() {
    let (_shell, pipe) = shell();
    let fault = verbatim_control::protocol::InjectedFault::PanicHook;
    let (answer, answered) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut client = Client::connect_pipe_named(&pipe).expect("the client connects");
        let _ = answer.send(client.request(Request::InjectFault { fault }));
    });
    let answer = answered.recv_timeout(Duration::from_secs(10));
    let refused = matches!(&answer, Ok(Ok(Frame::Error { message, .. }))
        if message == verbatim_control::plane::NO_HOOK);
    assert!(refused, "{answer:?}");
}

/// `Status` is read from the reducer's records between two steps, with no
/// input stepped.
#[test]
fn a_status_is_answered_from_the_reducers_records() {
    let (mut shell, pipe) = shell();
    let reducer = reducer();
    let client = ask(&pipe, Request::Status);
    assert!(taken(&mut shell, &reducer).is_empty());
    let Frame::Reply { payload, .. } = client.join().expect("the client") else {
        panic!("a reply");
    };
    assert_eq!(
        payload,
        ReplyPayload::Status(StatusInfo {
            pid: Pid::known(std::process::id()).expect("this process"),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            active_synth: None,
            // Core's own program's outpost, wanted from the start.
            outposts: vec![OutpostStatus {
                program: ProcessRun {
                    pid: Pid::known(std::process::id()).expect("this process"),
                    created: 1,
                },
                state: OutpostState::Starting { outpost: None },
            }],
            ready: false,
        })
    );
}

/// `AwaitIdle` is stepped with a token whose answer is the client's reply,
/// and whose drop answers it abandoned.
#[test]
fn an_idle_wait_is_stepped_and_its_token_answers_the_client() {
    let (mut shell, pipe) = shell();
    let reducer = reducer();
    for answered in [true, false] {
        let client = ask(
            &pipe,
            Request::AwaitIdle {
                after_input: Some(4),
                timeout_us: 250_000,
            },
        );
        let mut inputs = taken(&mut shell, &reducer);
        let Some(Input::Control(ControlInput::AwaitIdle {
            after,
            within,
            reply,
        })) = inputs.pop()
        else {
            panic!("an idle wait");
        };
        assert_eq!(
            (after, within),
            (Some(HarnessNumber::new(4)), Duration::from_millis(250))
        );
        if answered {
            reply.answer(Idleness::Idle);
        } else {
            drop(reply);
        }
        let frame = client.join().expect("the client");
        match (answered, frame) {
            (true, Frame::Reply { payload, .. }) => assert_eq!(payload, ReplyPayload::Idle),
            (false, Frame::Error { message, .. }) => assert_eq!(message, ABANDONED),
            (_, frame) => panic!("{frame:?}"),
        }
    }
}

/// A tree dump is stepped with whether locations are read, and a token
/// whose answer is the client's reply.
#[test]
fn a_tree_dump_is_stepped_and_its_token_answers_the_client() {
    let (mut shell, pipe) = shell();
    let reducer = reducer();
    let client = ask(&pipe, Request::DumpTree { locations: true });
    let mut inputs = taken(&mut shell, &reducer);
    let Some(Input::Control(ControlInput::DumpTree { locations, reply })) = inputs.pop() else {
        panic!("a tree dump");
    };
    assert!(inputs.is_empty(), "{inputs:?}");
    assert!(locations);
    reply.answer(Err(verbatim_core_rewrite::DumpFailed::NoFocus));
    let Frame::Reply { payload, .. } = client.join().expect("the client") else {
        panic!("a reply");
    };
    assert_eq!(
        payload,
        ReplyPayload::TreeNotDumped(verbatim_control::protocol::TreeNotDumped::NoFocus)
    );
}

/// Each of the four quit sources stops the keyboard hook and steps its
/// way of leaving: the control plane's `Quit`, the menu's Exit and the
/// guardian's `stop_quit` quit, and its `stop_replaced` is a replacement.
/// The control plane's client is sent nothing.
#[test]
fn each_quit_source_stops_the_hook_and_steps_how_core_leaves() {
    let (mut shell, pipe, noted) = noted_shell();
    let reducer = reducer();
    let mut client = Client::connect_pipe_named(&pipe).expect("the client connects");
    client.send(Request::Quit).expect("sent");
    let mut taken_by = vec![taken(&mut shell, &reducer)];
    for item in [
        Item::Quit,
        Item::Stop(Stop::Quit),
        Item::Stop(Stop::Replaced),
    ] {
        shell
            .inbox
            .outside()
            .send(item)
            .expect("Core's inbox takes it");
        taken_by.push(taken(&mut shell, &reducer));
    }
    let leaving = |inputs: &[Input]| match inputs {
        [Input::Quit(leaving)] => *leaving,
        other => panic!("one quit: {other:?}"),
    };
    let leaving: Vec<Leaving> = taken_by.iter().map(|inputs| leaving(inputs)).collect();
    assert_eq!(
        leaving,
        [
            Leaving::Quit,
            Leaving::Quit,
            Leaving::Quit,
            Leaving::Replaced
        ]
    );
    assert_eq!(*noted.lock().expect("noted"), ["stop keys"; 4]);
}

/// An outpost's end is posted once to the plane, which writes it to an
/// event subscriber.
#[test]
fn an_outposts_end_reaches_an_event_subscriber() {
    let (mut shell, pipe) = shell();
    let mut client = Client::connect_pipe_named(&pipe).expect("the client connects");
    let subscribed = client
        .request(Request::SubscribeEvents)
        .expect("subscribed");
    assert!(
        matches!(
            subscribed,
            Frame::Reply {
                payload: ReplyPayload::Ok,
                ..
            }
        ),
        "{subscribed:?}"
    );
    let program = ProcessRun {
        pid: Pid::of::<40>(),
        created: 30_000,
    };
    let end = ChildEnd::Deliberate(ReaderEnd::ProgramGone);
    let mut inline = Vec::new();
    shell
        .apply(
            Effect::OutpostEnded(program, end),
            crate::tests::now(),
            &by(),
            &mut inline,
        )
        .expect("Core goes on");
    assert!(inline.is_empty());
    assert_eq!(
        client.next_frame().expect("a frame"),
        Frame::OutpostEnded { program, end }
    );
}

/// An entry's start is posted once to the plane, which writes it to an event
/// subscriber with every field.
#[test]
fn an_entrys_start_reaches_an_event_subscriber() {
    use verbatim_control::protocol::JobPlace;
    use verbatim_core_rewrite::{Started, StartedPlace};
    use verbatim_model::WindowHandle;
    use verbatim_protocol::peer::{EventKind, NoAnswer, ProcessKey, ServedBy, Time};

    let (mut shell, pipe) = shell();
    let mut client = Client::connect_pipe_named(&pipe).expect("the client connects");
    client
        .request(Request::SubscribeEvents)
        .expect("subscribed");
    let program = ProcessKey::Unopenable(Pid::of::<40>());
    let served = ServedBy::Process(program);
    let window = WindowHandle::of::<9>();
    let why = NoAnswer::Gone;
    let trace: TraceId = "listener-1.1:7".parse().expect("a trace id");
    let kind = EventKind::UiaFocus;
    let rows = [
        (
            Some(kind),
            StartedPlace::Window {
                program: served,
                window,
            },
            JobPlace::Window {
                served_by: served,
                window,
            },
        ),
        (
            None,
            StartedPlace::Program(program),
            JobPlace::Program(program),
        ),
        (
            Some(kind),
            StartedPlace::WindowUnread { program, why },
            JobPlace::WindowUnread { program, why },
        ),
        (None, StartedPlace::Nowhere, JobPlace::Nowhere),
    ];
    for (event, place, written) in rows {
        let started = Started::fixture((trace, Time(5)), "a job", event, place);
        let effect = Effect::Started(started);
        assert_eq!(
            verbatim_core_shell_logic::effects::trace_of(&effect),
            Some(trace)
        );
        let mut inline = Vec::new();
        shell
            .apply(effect, crate::tests::now(), &by(), &mut inline)
            .expect("Core goes on");
        assert!(inline.is_empty());
        assert_eq!(
            client.next_frame().expect("a frame"),
            Frame::JobStarted {
                trace_id: trace,
                at: Time(5),
                job: "a job".to_owned(),
                event: event.map(|_| "UI Automation focus".to_owned()),
                place: written,
            }
        );
    }
}

/// What Core's shell asked of the devices, in order.
type Noted = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

/// Devices that note what Core's shell asks of them, whose menu takes every
/// post, and that do nothing else; with a channel a dump's answer is told
/// on, their drain of the hook's ring waits a second for it, and notes
/// whether it came; with a ring's taker, they take each of its wakes; and
/// whose exit sound does what [`ExitSound`] says.
pub(super) struct Noting(
    Noted,
    Option<std::sync::mpsc::Receiver<()>>,
    Option<HookRing>,
    ExitSound,
);

/// What the exit sound of [`Noting`] does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExitSound {
    Heard,
    /// It is waited for until its bound, as on a device that plays slowly.
    NotHeard,
    Panics,
}

/// The taker of a ring of the hook's posts.
type HookRing = verbatim_live::core_shell::door::link::RingTaker<
    verbatim_recording::recorder::Stamped<verbatim_input::FromHook>,
>;

impl Noting {
    fn note(&self, what: String) {
        self.0.lock().expect("noted").push(what);
    }
}

impl Devices for Noting {
    type MenuEnding = ();

    fn speak(&mut self, _: crate::speech::SpeechEffect, _: &impl Hands) {}

    fn drain_keys(&mut self) {
        let answered = self
            .1
            .as_ref()
            .map(|told| told.recv_timeout(Duration::from_secs(1)).is_ok());
        self.note(format!("drain keys; a dump answered first: {answered:?}"));
    }

    fn keys(
        &mut self,
        completion: &verbatim_live::core_shell::door::link::Completion,
    ) -> Option<Vec<verbatim_recording::recorder::Stamped<verbatim_input::FromHook>>> {
        let ring = self.2.as_mut().filter(|ring| ring.woke(completion))?;
        let taken = ring.take();
        self.note(format!("keys taken: {}", taken.len()));
        Some(taken)
    }

    fn after_speech(&self, answer: verbatim_core_rewrite::IdleAnswer, _: &impl Hands) {
        answer.give();
    }

    /// Always another view than Core's before its first foreground, so that
    /// each step's is published and noted.
    fn published(&self) -> Option<verbatim_model::HookForeground> {
        Some(verbatim_model::HookForeground {
            window: verbatim_model::WindowHandle::of::<1>(),
            holds_keys: false,
            focus_text: verbatim_model::FocusTextKind::None,
            keyboard_thread: None,
            desktop_switches: 0,
        })
    }

    fn publish(&self, view: Option<verbatim_model::HookForeground>) {
        self.note(format!("publish {view:?}"));
    }

    fn stop_keys(&mut self) {
        self.note("stop keys".to_owned());
    }

    fn play(&mut self, sound: EventSound) {
        self.note(format!("play {:?} {}", sound.indication(), sound.trace()));
        let exits = sound.indication() == verbatim_config::Indication::Exit;
        let panics = exits && self.3 == ExitSound::Panics;
        assert!(!panics, "the test's panic as Core leaves");
    }

    fn await_events(&mut self) {
        self.note("await events".to_owned());
    }

    fn heard(&mut self, until: std::time::Instant) -> crate::shell::Heard {
        match self.3 {
            ExitSound::Heard | ExitSound::Panics => crate::shell::Heard::Heard,
            ExitSound::NotHeard => {
                // The answer of a sound whose end does not come.
                let (_unanswered, answer) = std::sync::mpsc::channel::<()>();
                let left = until.saturating_duration_since(crate::tests::instant());
                let heard = answer.recv_timeout(left);
                assert_eq!(heard, Err(std::sync::mpsc::RecvTimeoutError::Timeout));
                crate::shell::Heard::NotHeard
            }
        }
    }

    fn record_sound(&self, path: std::path::PathBuf) {
        self.note(format!("record sound to {}", path.display()));
    }

    fn close_sound(&self, closed: verbatim_audio::SoundClosed) {
        closed(Ok(()));
    }

    fn show_menu(&mut self, at: MenuAt) -> MenuPosted {
        self.note(format!("show menu {at:?}"));
        MenuPosted::Taken
    }

    fn end_menu(&mut self, _: std::time::Duration) {
        self.note("end menu".to_owned());
    }

    fn menu_ended(&mut self, (): ()) -> MenuEnded {
        MenuEnded::Gone
    }
}

/// A shell with devices that note what they are asked, serving a pipe of
/// the test's own, that pipe's name and what the devices noted.
fn noted_shell() -> (CoreShell<NoWindows, Noting>, String, Noted) {
    sounding_shell(ExitSound::Heard)
}

/// A shell whose exit sound is not heard by its bound.
pub(super) fn unheard_shell() -> CoreShell<NoWindows, Noting> {
    let (shell, _, _) = sounding_shell(ExitSound::NotHeard);
    shell
}

/// [`noted_shell`], its exit sound as `sound` says.
fn sounding_shell(sound: ExitSound) -> (CoreShell<NoWindows, Noting>, String, Noted) {
    let noted = Noted::default();
    let devices = Noting(std::sync::Arc::clone(&noted), None, None, sound);
    let pipe = test_pipe();
    let shell = start_with(&pipe, Dumps::untraced(), |_, _| Ok(devices)).expect("the shell starts");
    (shell, pipe, noted)
}

/// `DumpRecorder` drains the keyboard hook's ring before its dump
/// starts, so that Core's ring holds every key decided before the copy:
/// the drain, which waits a second for the dump's answer, finds none, and
/// the dump is answered after it.
#[test]
fn a_dump_asked_drains_the_hooks_ring_before_its_thread_starts() {
    let folder = verbatim_test_temp::TempFolder::new("control-dump-drain");
    let traced = verbatim_live::core_shell::door::dump::Traced::new(
        verbatim_recording::ids::LogId::Core {
            pid: std::num::NonZeroU32::new(std::process::id()).expect("a process id"),
            generation: std::num::NonZeroU32::MIN,
        },
        verbatim_win32::section::Section::new(64 * 1024).expect("a section"),
    );
    let own = verbatim_live::core_shell::door::launch::Own {
        traced,
        copier: None,
    };
    let (tell, told) = std::sync::mpsc::channel();
    let noted = Noted::default();
    let devices = Noting(
        std::sync::Arc::clone(&noted),
        Some(told),
        None,
        ExitSound::Heard,
    );
    let pipe = test_pipe();
    let dumps = Dumps::of(folder.to_path_buf(), None, Some(own));
    let mut shell = start_with(&pipe, dumps, |_, _| Ok(devices)).expect("the shell starts");
    let reducer = reducer();
    let client = std::thread::spawn(move || {
        let mut client = Client::connect_pipe_named(&pipe).expect("the client connects");
        let frame = client.request(Request::DumpRecorder).expect("an answer");
        let _ = tell.send(());
        frame
    });
    let inputs = taken(&mut shell, &reducer);
    assert!(inputs.is_empty(), "{inputs:?}");
    let frame = client.join().expect("the client");
    let Frame::Reply {
        payload: ReplyPayload::DumpRecorder { path },
        ..
    } = frame
    else {
        panic!("a dump's folder: {frame:?}");
    };
    assert_eq!(
        std::path::Path::new(&path).parent(),
        Some(folder.path()),
        "{path}"
    );
    assert_eq!(
        *noted.lock().expect("noted"),
        ["drain keys; a dump answered first: Some(false)"]
    );
}

/// An error logged in Core's process, posted to Core's thread as the log's
/// hook posts it, is an input of its line's trace, and the reducer's one
/// effect for it plays the error sound there on that trace.
#[test]
fn an_error_logged_plays_the_error_sound_on_cores_thread() {
    let (mut shell, _pipe, noted) = noted_shell();
    let mut reducer = reducer();
    let line = Some("listener-1.1:7".parse().expect("a trace id"));
    shell
        .inbox
        .outside()
        .send(Item::ErrorLogged { line })
        .expect("Core's inbox takes it");
    let mut inputs = taken(&mut shell, &reducer);
    let now = crate::tests::now();
    let effects = reducer.step(inputs.remove(0), now);
    assert!(inputs.is_empty(), "{inputs:?}");
    let plays = |effect: &Effect| matches!(effect, Effect::Play(Earcon::Error, _));
    for effect in effects.into_iter().filter(plays) {
        shell
            .apply(effect, crate::tests::now(), &by(), &mut Vec::new())
            .expect("Core goes on");
    }
    assert_eq!(*noted.lock().expect("noted"), ["play Error listener-1.1:7"]);
}

/// Core's shell publishes the hook's view to its devices after each step
/// and before the step's effects: the reducer's view as it is then, which
/// with no foreground object yet is none. Core's first step also plays the
/// start sound, and the open of its own program, made inline, is stepped
/// second.
#[test]
fn each_steps_view_is_published_to_the_devices_before_its_effects() {
    let (mut shell, _pipe, noted) = noted_shell();
    let mut reducer = reducer();
    let line = Some("listener-1.1:7".parse().expect("a trace id"));
    shell
        .inbox
        .outside()
        .send(Item::ErrorLogged { line })
        .expect("Core's inbox takes it");
    let inputs = taken(&mut shell, &reducer);
    crate::tests::started(verbatim_recording::recorder::unrecorded(), |mut turn| {
        crate::steps(&mut reducer, &mut shell, &mut turn, inputs)
    })
    .expect("Core goes on");
    assert_eq!(reducer.hook_view(), None);
    let noted = noted.lock().expect("noted");
    let noted_steps = [
        "publish None",
        "play Start core-1:1",
        "play Error listener-1.1:7",
        "publish None",
    ];
    assert_eq!(*noted, noted_steps);
}

/// What the shell writes as it makes an effect shows the effect's trace: a
/// decision, a gesture, and an ask to a child with no open pipe.
#[test]
fn a_line_written_making_an_effect_shows_its_trace() {
    let (mut shell, _pipe) = shell();
    let trace: TraceId = "listener-1.1:7".parse().expect("a trace id");
    let generation = PeerGeneration(request(1));
    let open = LaunchTicket::fixture(generation).launched(|_| {});
    let ask = ToChild::Listener(ToListener::Ask(Ask {
        number: request(5),
        held: HeldView {
            handled: Handled::NoneYet,
            ids: std::collections::BTreeSet::new(),
        },
        deadline: None,
        trace,
        ask: ListenerAsk::Ping,
    }));
    let mut effects = vec![
        Effect::Log(Some(trace), Decision::DialogTextTooLong),
        Effect::Gesture(
            Some(trace),
            RaisedGesture {
                gesture: GestureId::parse("kb:leftarrow").expect("a gesture"),
                repeat: 0,
            },
        ),
    ];
    open.send(&mut effects, ask, None);
    for effect in effects {
        let ((), lines) = logged(|| {
            shell
                .apply(effect, crate::tests::now(), &by(), &mut Vec::new())
                .expect("Core goes on");
        });
        let traces: Vec<_> = lines.iter().map(|line| line.trace).collect();
        assert_eq!(traces, [Some(trace)], "{lines:?}");
    }
    let _ = open.close();
}

/// `OpenMenu` is taken between turns, stepping nothing: the menu is asked
/// to pop at the pointer, as a tray click pops it, and the client is
/// answered `Ok` once the GUI takes the post.
#[test]
fn open_menu_pops_the_menu_at_the_pointer_and_is_answered_ok() {
    let (mut shell, pipe, noted) = noted_shell();
    let reducer = reducer();
    let client = ask(&pipe, Request::OpenMenu);
    assert!(taken(&mut shell, &reducer).is_empty());
    let Frame::Reply { payload, .. } = client.join().expect("the client") else {
        panic!("a reply");
    };
    assert_eq!(payload, ReplyPayload::Ok);
    assert_eq!(*noted.lock().expect("noted"), ["show menu Pointer"]);
}

/// `OpenMenu` once the GUI's loop has ended is answered with the error
/// saying so.
#[test]
fn open_menu_after_the_gui_has_ended_is_answered_with_an_error() {
    let (mut shell, pipe) = shell();
    let reducer = reducer();
    let client = ask(&pipe, Request::OpenMenu);
    assert!(taken(&mut shell, &reducer).is_empty());
    let Frame::Error { message, .. } = client.join().expect("the client") else {
        panic!("an error");
    };
    assert_eq!(message, MENU_ENDED);
}

/// A lost GUI loop's `ReleaseHeldKeys`, posted as the main thread posts it,
/// ends Core's loop with the GUI's own reason, logged as the GUI's and not
/// as a panic's, on Core's restart path.
#[test]
fn a_lost_gui_loop_ends_core_with_its_own_reason() {
    let (mut shell, _pipe) = shell();
    let reducer = reducer();
    shell
        .inbox
        .outside()
        .send(Item::ReleaseHeldKeys(crate::Lost::GuiLoopEnded))
        .expect("Core's inbox takes it");
    let due = Time(crate::tests::now().0 + u64::try_from(BOUND.as_micros()).expect("fits"));
    let woken = shell.wait(Some(Wake::Timer(due))).expect("the wait");
    let woken = the_item(woken);
    let Ok(Taken::Release(lost)) = shell.take(woken, &reducer, &by()) else {
        panic!("the loop's loss is taken between turns");
    };
    assert_eq!(lost, crate::Lost::GuiLoopEnded);
    let ended = crate::Ended::Released(lost);
    let lines = crate::tests::defect_lines(|| {
        assert_eq!(
            crate::shell::why_ended(ended),
            verbatim_protocol::peer::end::CoreEnd::Panicked
        );
    });
    assert_eq!(
        lines,
        ["the GUI's loop ended without being asked; the process ends"]
    );
}

/// The failures Core's thread posts to itself reach the reducer as their
/// items are taken, stamped, as the replay takes them: a closing child
/// whose exit could not be waited for is ended by Core, and a launched
/// child whose pipe could not join Core's port has its pipe ended.
#[test]
fn a_self_posted_failure_is_stepped_as_it_is_taken() {
    let (mut shell, _pipe) = shell();
    let reducer = reducer();
    let generation =
        verbatim_protocol::peer::PeerGeneration(verbatim_protocol::peer::fixtures::request(3));
    let mut inputs = Vec::new();
    for item in [Item::Unwaited(generation), Item::Unjoined(generation)] {
        shell
            .inbox
            .outside()
            .send(item)
            .expect("Core's inbox takes it");
        inputs.push(format!("{:?}", taken(&mut shell, &reducer)));
    }
    assert_eq!(
        inputs,
        [
            format!("[Exited({generation:?}, EndedByCore)]"),
            format!("[PipeEnded({generation:?})]"),
        ]
    );
}

/// What the replay reads of an item's live parts, as its own `Parts` says
/// (`verbatim-scenario-replay`'s `core/read_back.rs`).
#[derive(Debug)]
enum Line {}

impl verbatim_core_shell_logic::inbox::Parts for Line {
    type Ticket = verbatim_protocol::peer::PeerGeneration;
    type Launched = verbatim_core_shell_logic::inbox::LaunchedChild;
    type Exit = verbatim_protocol::peer::PeerGeneration;
    type Lost = verbatim_core_shell_logic::serve::Lost;
    type Reply = ();
}

/// Whether `item` is one no test makes by itself, since its live parts come
/// from a real child, thread or speech: a new kind is asked for here.
const fn in_a_run(item: &Item) -> bool {
    match item {
        Item::Launched(..)
        | Item::LaunchFailed(_)
        | Item::Exited(_)
        | Item::Spoke(_)
        | Item::ReleaseHeldKeys(_) => true,
        Item::Ended(_)
        | Item::Strayed(_)
        | Item::ProgramExited(_)
        | Item::Unwaited(_)
        | Item::Unjoined(_)
        | Item::Hooked
        | Item::Control(_)
        | Item::Stop(_)
        | Item::Quit
        | Item::Guardian(_)
        | Item::RestsSaved(_)
        | Item::RecordingBegun
        | Item::CopyingEnded
        | Item::ErrorLogged { .. } => false,
    }
}

/// Each item Core writes reads back as the replay's item of the same form:
/// Core's and the replay's are one type, differing only in the parts a
/// line does not hold. [`in_a_run`] names the items this leaves to the runs
/// whose recordings the replay reads.
#[test]
fn an_item_core_writes_is_read_back_in_the_same_form() {
    let generation = verbatim_protocol::peer::PeerGeneration(
        verbatim_protocol::peer::RequestNumber(std::num::NonZeroU64::new(5).unwrap()),
    );
    let items = [
        Item::Ended(generation),
        Item::Strayed(generation),
        Item::ProgramExited(verbatim_protocol::peer::ProcessRun {
            pid: verbatim_model::Pid::of::<40>(),
            created: 7,
        }),
        Item::Unwaited(generation),
        Item::Unjoined(generation),
        Item::Hooked,
        Item::Stop(Stop::Replaced),
        Item::Control(crate::control::Control::Quit),
        Item::Quit,
        Item::Guardian(
            verbatim_protocol::peer::recording::Started::Refused("why".to_owned()).into(),
        ),
        Item::RestsSaved(None),
        Item::RestsSaved(Some(verbatim_protocol::peer::recording::ShortLog {
            log: "speech-core-1-1.wav".to_owned(),
            why: "why".to_owned(),
        })),
        Item::RecordingBegun,
        Item::CopyingEnded,
        Item::ErrorLogged {
            line: Some("listener-1.1:7".parse().expect("a trace id")),
        },
    ];
    for item in items {
        assert!(!in_a_run(&item), "{item:?}");
        let written = serde_json::to_string(&item).unwrap();
        let read: verbatim_core_shell_logic::inbox::Item<Line> =
            serde_json::from_str(&written).unwrap();
        assert_eq!(format!("{read:?}"), format!("{item:?}"), "{written}");
    }
}

/// The hook's empty wake of its ring, which it posts when its key records'
/// ring is half full, has the devices take the ring and write the records,
/// and brings Core's thread no turn: its wait goes on to its timer.
#[test]
fn an_empty_wake_of_the_hooks_ring_is_taken_and_brings_no_turn() {
    let noted = Noted::default();
    let (give, given) = std::sync::mpsc::channel();
    let devices = std::sync::Arc::clone(&noted);
    let pipe = test_pipe();
    let mut shell = start_with(&pipe, Dumps::untraced(), move |port, _| {
        let (poster, taker) = port.ring(4)?;
        give.send(poster).expect("the test takes the poster");
        Ok(Noting(devices, None, Some(taker), ExitSound::Heard))
    })
    .expect("the shell starts");
    let poster: verbatim_live::core_shell::door::link::RingPoster<
        verbatim_recording::recorder::Stamped<verbatim_input::FromHook>,
    > = given.recv().expect("the poster");
    poster.waker().wake().expect("the wake is posted");
    let woken = shell.wait(Some(Wake::Timer(Time(0)))).expect("the wait");
    let opened = crate::tests::opened(verbatim_recording::recorder::unrecorded(), woken);
    assert!(
        matches!(opened.as_slice(), [crate::tests::Brought::Timer]),
        "{opened:?}"
    );
    assert_eq!(*noted.lock().expect("noted"), ["keys taken: 0"]);
}

/// A panic as Core leaves, here as its exit sound plays, ends Core as a panic
/// in its loop does, caught, with the reducer handed to Core's end, so that no
/// live child's open pipe is dropped on the way.
#[test]
fn a_panic_as_core_leaves_ends_it_as_one_in_its_loop_does() {
    let noted = Noted::default();
    let devices = Noting(std::sync::Arc::clone(&noted), None, None, ExitSound::Panics);
    let pipe = test_pipe();
    let mut shell =
        start_with(&pipe, Dumps::untraced(), |_, _| Ok(devices)).expect("the shell starts");
    shell
        .inbox
        .outside()
        .send(Item::Stop(Stop::Quit))
        .expect("Core's inbox takes it");
    let before = Carrier::of(verbatim_recording::recorder::unrecorded());
    let mut turns = LiveTurns::of_thread(verbatim_live::System, before).expect("the one");
    let Ok(((), start)) = Turn::start(&mut turns, Stamped::made(Stamp::Off, ()));
    let (ended, _held) = crate::serve_to_end(reducer(), &mut shell, start);
    let ended = ended.leaving(turns, |asked, after| shell.leave(asked, &after));
    assert!(matches!(ended, crate::Ended::Panicked(_)), "{ended:?}");
    let noted = noted.lock().expect("noted");
    let asked = noted.iter().filter(|what| !what.starts_with("publish"));
    let asked: Vec<&str> = asked.map(String::as_str).collect();
    assert_eq!(
        asked,
        [
            "play Start core-1:1",
            "stop keys",
            "end menu",
            "await events",
            "play Exit core-1:4"
        ]
    );
}
