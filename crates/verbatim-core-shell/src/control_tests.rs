//! Core's shell and the control plane, over a real pipe of each test's own:
//! a request forwarded to Core's thread, taken between two steps, and
//! answered through its token.

use std::thread::{JoinHandle, ThreadId};
use std::time::Duration;

use verbatim_config::gui::{MenuAt, MenuEnded, MenuPosted, ToGui};
use verbatim_recording::ids::LogId;
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::{Carrier, Stamp, Stamped, carrier, testing::by};
use verbatim_windows_calls::api::{Hands, Turn};

use verbatim_control::client::Client;
use verbatim_control::plane::{ABANDONED, Broadcast, PlaneInbox};
use verbatim_control::protocol::{
    Frame, OutpostState, OutpostStatus, ReplyPayload, Request, StatusInfo,
};
use verbatim_core::{
    ControlInput, Decision, Effect, HarnessNumber, Idleness, Input, LaunchTicket, NotReloaded,
    Posted, Reducer, ReducerStart, ReloadOf, ShellAct, Tell, ToAudio, ToChild, Wake,
};
use verbatim_faults::{Fault, Guard, arm};
use verbatim_input::{RaisedGesture, ToHook};
use verbatim_model::{FocusTextKind, GestureId, HookForeground, Pid, TraceId, WindowHandle};
use verbatim_protocol::peer::fixtures::{self, request};
use verbatim_protocol::peer::message::{Ask, ListenerAsk, RequestHead, ToListener};
use verbatim_protocol::peer::{PeerGeneration, ProcessRun, Time};
use verbatim_protocol::speech::FromSpeech;
use verbatim_speech::EventSound;
use verbatim_speech::reducer::FromCore;
use verbatim_test_log::logged;

use crate::control::MENU_ENDED;
use crate::harness::Audio;
use crate::shell::{
    Attached, AttachedStart, CoreShell, Detached, Devices, Dumps, Inboxes, Item, ShellStart, Stop,
    Unstarted, Watched, test_pipe,
};
use crate::speech::SpeechStart;
use crate::windows::{System, system};
use crate::{Shell, Taken, Waits};

/// The exit sound's name.
const EXIT: &str = "exit";

/// How long a test waits for what it is owed before it fails.
const BOUND: Duration = Duration::from_secs(10);

/// A shell of `start` with the devices `attach` makes, which reads Windows' own
/// windows and processes, unrecorded, and whose sounds are found.
fn start_with<D: Devices>(
    start: ShellStart,
    attach: impl FnOnce(Inboxes<'_>) -> std::io::Result<D>,
) -> Result<CoreShell<System, D>, Unstarted> {
    let start = ShellStart {
        renderer: super::tests::sounding(),
        ..start
    };
    let windows = system(verbatim_recording::recorder::unrecorded());
    CoreShell::start(start, Watched::unwatched().0, windows, attach)
}

/// A shell serving a pipe of the test's own, and that pipe's name.
pub(super) fn shell() -> (CoreShell<System, Detached>, String) {
    let pipe = test_pipe();
    let shell = super::tests::detached(ShellStart::of_test());
    (shell, pipe)
}

/// A new reducer whose own process is this one, so that the shell opens a
/// program that runs.
pub(super) fn reducer() -> Reducer {
    let own = ProcessRun {
        pid: Pid::known(std::process::id()).expect("this process"),
        created: 1,
    };
    let start = ReducerStart {
        own,
        ..ReducerStart::of_test()
    };
    Reducer::new(crate::tests::now(), start)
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
pub(super) fn taken<D: Devices>(shell: &mut CoreShell<System, D>, reducer: &Reducer) -> Vec<Input> {
    let due = Time(crate::tests::now().0 + u64::try_from(BOUND.as_micros()).expect("fits"));
    let woken = shell.wait(Some(Wake::Timer(due))).expect("the wait");
    let woken = the_item(woken);
    match shell.take(woken, reducer, &by()) {
        Ok(Taken::Inputs(inputs)) => inputs,
        Ok(other) => panic!("no end of Core's: {other:?}"),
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
    let second = ShellStart {
        pipe,
        ..ShellStart::of_test()
    };
    let refused = start_with(second, Detached::attach).expect_err("the pipe is held");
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
    reply.answer(Err(verbatim_control::protocol::TreeNotDumped::NoFocus));
    let Frame::Reply { payload, .. } = client.join().expect("the client") else {
        panic!("a reply");
    };
    assert_eq!(
        payload,
        ReplyPayload::TreeNotDumped(verbatim_control::protocol::TreeNotDumped::NoFocus)
    );
}

/// A reload is stepped with its module, and a token whose refusal, or whose
/// drop as Core quits, is the client's error.
#[test]
fn a_reload_is_stepped_and_its_token_answers_the_client() {
    let (mut shell, pipe) = shell();
    let reducer = reducer();
    for refused in [true, false] {
        let of = verbatim_control::protocol::ReloadOf::Module("Excel".to_owned());
        let client = ask(&pipe, Request::ReloadRules { of });
        let mut inputs = taken(&mut shell, &reducer);
        let Some(Input::Control(ControlInput::ReloadRules { of, reply })) = inputs.pop() else {
            panic!("a reload");
        };
        assert!(inputs.is_empty(), "{inputs:?}");
        assert!(matches!(of, ReloadOf::Module(name) if name.as_str() == "Excel"));
        let expected = if refused {
            reply.answer(Err(NotReloaded::UnderWay));
            "A reload is under way"
        } else {
            drop(reply);
            ABANDONED
        };
        let Frame::Error { message, .. } = client.join().expect("the client") else {
            panic!("an error");
        };
        assert_eq!(message, expected);
    }
}

/// What Core's shell asked of the devices, in order.
pub(super) type Noted = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

/// The keyboard hook and speech, of which the hook's key records, its stop, the
/// start of an utterance and what the audio thread and the GUI are told alone are told; anything else asked of them panics, but for a
/// recording's passes, of which there are none. With a channel a dump's answer is
/// told on, the drain of the key records waits a second for it, and notes whether
/// it came; with the plane's inbox, each utterance starts as they are handed it.
///
/// It is a stand-in for these tests alone. The real records are those of an
/// installed keyboard hook, which takes the desktop's keys, and only an installed
/// one has anything to stop:
///
/// - `a_dump_asked_drains_the_hooks_ring_before_its_thread_starts`,
/// - `a_lost_gui_loop_has_the_key_records_written`,
/// - `the_key_records_are_written_before_a_keys_take`,
/// - `half_full_key_records_are_written_and_bring_no_turn`,
/// - `a_recordings_stop_asks_for_the_keys_and_the_passes_so_far`,
/// - `a_quit_stops_the_keyboard_hook`.
///
/// An utterance really starts in a synthesizer's host, a process of its own, and
/// never as it is handed on, which is the case of
/// `an_utterances_frame_comes_before_its_start_with_its_keys_time`. What the audio
/// thread is told is
/// `what_core_has_the_audio_thread_do_reaches_its_devices`', and the GUI
/// `open_menu_pops_the_menu_at_the_pointer_and_is_answered_ok`'s: a real one gives
/// what it was told to its own loop alone, which shows windows.
pub(super) struct Noting {
    noted: Noted,
    dumped: Option<std::sync::mpsc::Receiver<()>>,
    plane: Option<PlaneInbox>,
}

impl Noting {
    fn note(&self, what: String) {
        self.noted.lock().expect("noted").push(what);
    }
}

impl Devices for Noting {
    type MenuEnding = ();

    fn speak(&mut self, item: FromCore, _: &impl Hands) {
        let (Some(plane), FromCore::Say(said)) = (&self.plane, &item) else {
            panic!("no test has it do this: {item:?}");
        };
        let _ = plane.post(Broadcast::speech_started(said.handed.id(), Time(0)));
    }

    fn host(&mut self, item: crate::speech::children::HostItem) {
        panic!("no test has a host: {item:?}");
    }

    fn drain_keys(&mut self) {
        let answered = self
            .dumped
            .as_ref()
            .map(|told| told.recv_timeout(Duration::from_secs(1)).is_ok());
        self.note(format!("drain keys; a dump answered first: {answered:?}"));
    }

    fn published(&self) -> Option<verbatim_model::HookForeground> {
        panic!("no test publishes a view");
    }

    fn table_generation(&self) -> verbatim_input::TableGeneration {
        panic!("no test asks for the table");
    }

    fn hook(&mut self, told: ToHook) {
        match told {
            ToHook::StopKeys => self.note("stop keys".to_owned()),
            ToHook::HookView(_) | ToHook::HookTable(_) => {
                panic!("no test has it do this: {told:?}")
            }
        }
    }

    fn play(&mut self, sound: EventSound) {
        panic!("no test plays a sound: {sound:?}");
    }

    fn audio(&mut self, told: ToAudio) {
        self.note(format!("{told:?}"));
    }

    fn parts(&self) -> Vec<verbatim_recording::line::PartName> {
        panic!("no test writes a checkpoint");
    }

    fn checkpoint(&self, _: std::num::NonZeroU64) {
        panic!("no test writes a checkpoint");
    }

    fn await_events(&mut self) {
        panic!("no test leaves");
    }

    fn awaits_events(&self) -> bool {
        panic!("no test leaves");
    }

    fn event_ended(&mut self, ended: verbatim_model::UtteranceId) {
        panic!("no test leaves: {ended:?}");
    }

    fn end_speech(&mut self, _: std::time::Instant) {
        panic!("no test leaves");
    }

    fn record_sound(&self, path: std::path::PathBuf) {
        panic!("no test records sound: {}", path.display());
    }

    fn close_sound(&self, closed: verbatim_audio::SoundClosed) {
        closed(Ok(()));
    }

    fn passes(&self) -> Option<verbatim_audio::PassRecorder> {
        self.note("passes".to_owned());
        None
    }

    fn tell_gui(&mut self, told: ToGui) -> MenuPosted {
        self.note(format!("{told:?}"));
        MenuPosted::Taken
    }

    fn end_menu(&mut self, _: std::time::Duration) {
        panic!("no test leaves");
    }

    fn menu_ended(&mut self, (): ()) -> MenuEnded {
        panic!("no test leaves");
    }
}

/// A shell with devices that note what they are asked, and what they noted.
pub(super) fn noted_shell() -> (CoreShell<System, Noting>, Noted) {
    let noted = Noted::default();
    let devices = Noting {
        noted: std::sync::Arc::clone(&noted),
        dumped: None,
        plane: None,
    };
    let shell = start_with(ShellStart::of_test(), |_| Ok(devices)).expect("the shell starts");
    (shell, noted)
}

/// A shell whose devices start each utterance as they are handed it, and its
/// pipe's name.
pub(super) fn starting_shell() -> (CoreShell<System, Noting>, String) {
    let shell = start_with(ShellStart::of_test(), |inboxes| {
        Ok(Noting {
            noted: Noted::default(),
            dumped: None,
            plane: Some(inboxes.plane.clone()),
        })
    });
    (shell.expect("the shell starts"), test_pipe())
}

/// A shell of `start` with the devices of Verbatim, its audio silent and its
/// keyboard hook not installed, and the GUI's loop, not run: what is posted to it
/// is taken while the loop is held.
pub(super) fn attached(start: ShellStart) -> (CoreShell<System, Attached>, verbatim_gui::MenuLoop) {
    let settings = verbatim_config::Settings::default();
    let (menu, menu_loop) = verbatim_gui::menu();
    let folder = super::tests::readers();
    let devices = AttachedStart {
        keys: crate::keys::KeysStart::new(&settings),
        keyboard: start.keyboard,
        core_thread: Watched::unwatched().1,
        speech: SpeechStart::new(&folder, &settings.audio.player(), (Audio::Silent, None)),
        menu,
    };
    let before = Carrier::of(start.recorder);
    let shell = start_with(start, |inboxes| Attached::start(devices, inboxes, &before));
    (shell.expect("the shell starts"), menu_loop)
}

/// [`attached`], its GUI's loop ended and its exit sound never to end, for as long
/// as the guard is held.
pub(super) fn unheard_shell() -> (CoreShell<System, Attached>, Guard) {
    let (shell, menu_loop) = attached(ShellStart::of_test());
    drop(menu_loop);
    (shell, armed_at_exit(Fault::SoundNeverEnds))
}

/// Has the exit sound that this thread's Core plays meet `fault`, once.
fn armed_at_exit(fault: Fault) -> Guard {
    let thread = std::thread::current().id();
    let exits = move |(on, indication): &(ThreadId, String)| *on == thread && indication == EXIT;
    arm(fault, exits, 1)
}

/// `DumpRecorder` drains the keyboard hook's key records before its dump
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
    let devices = Noting {
        noted: std::sync::Arc::clone(&noted),
        dumped: Some(told),
        plane: None,
    };
    let pipe = test_pipe();
    let start = ShellStart {
        dumps: Dumps::of(folder.to_path_buf(), None, Some(own)),
        ..ShellStart::of_test()
    };
    let mut shell = start_with(start, |_| Ok(devices)).expect("the shell starts");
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

/// The lines of a Core that says what its devices do.
fn memory() -> Memory {
    let one = std::num::NonZeroU32::MIN;
    let core = LogId::Core {
        pid: one,
        generation: one,
    };
    Memory::start(core).expect("a memory recorder")
}

/// What the lines of `memory` say Core's thread did of the hook, speech, the sounds
/// and the menu, in order.
fn did(memory: &Memory) -> Vec<String> {
    let mut did = Vec::new();
    for (kind, text) in memory.written().expect("the lines") {
        let line: serde_json::Value = serde_json::from_str(&text).expect("JSON");
        let hand = &line["hand"];
        let sound = &hand["item"]["Sound"];
        match (kind, hand["route"].as_str()) {
            // What no replayed code makes only times what the lines around it say, and a
            // process's calls are of a program that Core opens to watch.
            ("typed", _)
                if line[0].as_str().is_some_and(|call| {
                    call.starts_with("outside ") || call.starts_with("process ")
                }) => {}
            ("typed", _) => did.push(text),
            ("send", Some("core_sound")) => {
                let (earcon, trace) = (&sound["earcon"], &sound["trace"]);
                did.push(format!("play {earcon} {trace}"));
            }
            ("send", Some("core_to_hook" | "to_speech")) => did.push(match &hand["item"] {
                serde_json::Value::String(act) => act.clone(),
                act => act.as_object().expect("an act").keys().cloned().collect(),
            }),
            _ => {}
        }
    }
    did
}

/// [`attached`], its lines written to the log given with it.
pub(super) fn recorded() -> (CoreShell<System, Attached>, verbatim_gui::MenuLoop, Memory) {
    let memory = memory();
    let (shell, menu_loop) = attached(ShellStart {
        recorder: memory.recorder,
        ..ShellStart::of_test()
    });
    (shell, menu_loop, memory)
}

/// A window in front whose field's caret keys the hook may hold.
const fn in_front() -> HookForeground {
    HookForeground {
        window: WindowHandle::of::<1>(),
        holds_keys: true,
        focus_text: FocusTextKind::Field,
        keyboard_thread: None,
        desktop_switches: 0,
    }
}

/// Core's shell gives its devices a view that changed, one of no window among
/// them, and writes a line of each.
#[test]
fn a_view_that_changed_is_published_to_the_devices() {
    let (mut shell, _menu_loop, memory) = recorded();
    for view in [Some(in_front()), None] {
        shell.publish(view, &Carrier::<carrier::Start>::of(memory.recorder));
        assert_eq!(shell.devices.published(), view);
    }
    assert_eq!(did(&memory), ["HookTable", "HookView", "HookView"]);
}

/// A view that the devices have already is neither given to them nor written.
#[test]
fn a_view_the_devices_have_is_not_published_again() {
    let (mut shell, _menu_loop, memory) = recorded();
    for _ in 0..2 {
        shell.publish(
            Some(in_front()),
            &Carrier::<carrier::Start>::of(memory.recorder),
        );
    }
    assert_eq!(did(&memory), ["HookTable", "HookView"]);
}

/// A step's view is published before the step's effects: here that no window is
/// in front, by the records of a new reducer, and the error sound.
#[test]
fn a_steps_view_is_published_before_its_effects() {
    let (mut shell, _menu_loop, memory) = recorded();
    shell.publish(Some(in_front()), &by());
    let mut reducer = reducer();
    // What a new reducer starts with, its readers' launches, is not made.
    drop(reducer.step(Input::Time, crate::tests::now()));
    let line = Some("listener-1.1:7".parse().expect("a trace id"));
    let inputs = vec![Input::Posted(Posted::ErrorLogged { line })];
    crate::tests::started(memory.recorder, |mut turn| {
        crate::steps(&mut reducer, &mut shell, &mut turn, inputs)
    })
    .expect("Core goes on");
    assert_eq!(shell.devices.published(), None);
    assert_eq!(
        did(&memory),
        ["HookTable", "HookView", r#"play "Error" "listener-1.1:7""#]
    );
}

/// What the shell writes as it makes an effect shows the effect's trace: a
/// decision, a gesture, and an ask to a child with no open pipe.
#[test]
fn a_line_written_making_an_effect_shows_its_trace() {
    let (mut shell, _pipe) = shell();
    let trace: TraceId = "listener-1.1:7".parse().expect("a trace id");
    let generation = PeerGeneration(request(1));
    let open = LaunchTicket::fixture(generation).launched(|_| {});
    let ask = ToChild::Listener(ToListener::Ask(Ask::new(
        RequestHead {
            trace,
            ..fixtures::head(5)
        },
        fixtures::nothing_held(),
        ListenerAsk::Ping,
    )));
    let mut effects = vec![
        Effect::Tell(Tell::Decided(Some(trace), Decision::DialogTextTooLong)),
        Effect::Tell(Tell::Gesture(
            Some(trace),
            RaisedGesture {
                gesture: GestureId::parse("kb:leftarrow").expect("a gesture"),
            },
        )),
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
    let (mut shell, noted) = noted_shell();
    let reducer = reducer();
    let client = ask(&test_pipe(), Request::OpenMenu);
    assert!(taken(&mut shell, &reducer).is_empty());
    let Frame::Reply { payload, .. } = client.join().expect("the client") else {
        panic!("a reply");
    };
    assert_eq!(payload, ReplyPayload::Ok);
    let at_the_pointer = ToGui::Menu(MenuAt::Pointer);
    assert_eq!(
        *noted.lock().expect("noted"),
        [format!("{at_the_pointer:?}")]
    );
}

/// `OpenMenu` once the GUI's loop has ended is answered with the error
/// saying so, and the log says so too.
#[test]
fn open_menu_after_the_gui_has_ended_is_answered_with_an_error() {
    let (mut shell, pipe) = shell();
    let reducer = reducer();
    let client = ask(&pipe, Request::OpenMenu);
    let (effects, lines) = logged(|| taken(&mut shell, &reducer));
    assert!(effects.is_empty());
    let too_late = crate::menu::told_too_late(&ToGui::Menu(MenuAt::Pointer));
    let said = lines.iter().filter(|line| line.message == too_late);
    assert_eq!(said.count(), 1, "{lines:?}");
    let Frame::Error { message, .. } = client.join().expect("the client") else {
        panic!("an error");
    };
    assert_eq!(message, MENU_ENDED);
}

/// What Core tells the GUI once its loop has ended goes nowhere, and the log says so.
#[test]
fn what_the_gui_is_told_too_late_is_logged() {
    let (mut shell, _pipe) = shell();
    let told = ToGui::Menu(MenuAt::CentreOfDesktop);
    let too_late = crate::menu::told_too_late(&told);
    let effect = Effect::Act(ShellAct::Gui(told));
    let ((), lines) = logged(|| {
        shell
            .apply(effect, crate::tests::now(), &by(), &mut Vec::new())
            .expect("Core goes on");
    });
    let said = lines.iter().filter(|line| line.message == too_late);
    assert_eq!(said.count(), 1, "{lines:?}");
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
        .send(Item::ReleaseHeldKeys(crate::Lost::GuiLoopEnded));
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

/// What the keyboard hook recorded is written as Core learns that the GUI's loop
/// is lost, while Core still can.
#[test]
fn a_lost_gui_loop_has_the_key_records_written() {
    let (mut shell, noted) = noted_shell();
    let lost = super::Woken::Item(Item::ReleaseHeldKeys(crate::Lost::GuiLoopEnded));
    let taken = shell.take(lost, &reducer(), &by());
    assert!(matches!(taken, Ok(Taken::Release(_))), "{taken:?}");
    assert_eq!(
        *noted.lock().expect("noted"),
        ["drain keys; a dump answered first: None"]
    );
}

/// A synthesizer that did not start.
pub(super) fn unstarted() -> verbatim_model::synth::Unstarted {
    verbatim_model::synth::Unstarted {
        synthesizer: verbatim_model::synth::SynthId::new("espeak"),
        step: "launching its host".to_owned(),
        why: "no".to_owned(),
    }
}

/// The word that no synthesizer could be started, posted as speech posts it,
/// ends Core with the end the guardian knows it by.
#[test]
fn no_synthesizer_ends_core_with_its_own_end() {
    let (mut shell, _pipe) = shell();
    let reducer = reducer();
    shell
        .inbox
        .outside()
        .send(Item::Speech(FromSpeech::NoSpeech(vec![unstarted()])));
    let due = Time(crate::tests::now().0 + u64::try_from(BOUND.as_micros()).expect("fits"));
    let woken = shell.wait(Some(Wake::Timer(due))).expect("the wait");
    let woken = the_item(woken);
    let Ok(Taken::NoSpeech(tried)) = shell.take(woken, &reducer, &by()) else {
        panic!("it is taken between turns");
    };
    assert_eq!(tried, [unstarted()]);
    assert_eq!(
        crate::shell::why_ended(crate::Ended::NoSpeech(tried)),
        verbatim_protocol::peer::end::CoreEnd::NoSpeech
    );
}

/// A quit has the devices stop the keyboard hook before it is stepped. The act's
/// line is written ahead of the act, and so shows nothing of it. That the real
/// devices then unhook needs an installed hook, which no test here has.
#[test]
fn a_quit_stops_the_keyboard_hook() {
    let (mut shell, noted) = noted_shell();
    let quit = super::Woken::Item(Item::Stop(Stop::Quit));
    let taken = shell.take(quit, &reducer(), &by());
    assert!(
        matches!(&taken, Ok(Taken::Inputs(inputs)) if matches!(inputs.as_slice(), [Input::Quit(_)])),
        "{taken:?}"
    );
    assert_eq!(*noted.lock().expect("noted"), ["stop keys"]);
}

/// The hook's key records are written before a key it posted is given to its
/// turn, so that the key's `key` line comes before its `take`.
#[test]
fn the_key_records_are_written_before_a_keys_take() {
    let (mut shell, noted) = noted_shell();
    let key = verbatim_input::FromHook::Handled(1);
    let told = verbatim_recording::recorder::carrier::HookStamp.stamp(7, 0, key);
    shell
        .inbox
        .outside()
        .post(crate::shell::ToCore::Hooked(told));
    let woken = shell.wait(Some(Wake::Timer(Time(0)))).expect("the wait");
    assert_eq!(
        *noted.lock().expect("noted"),
        ["drain keys; a dump answered first: None"]
    );
    let opened = crate::tests::opened(verbatim_recording::recorder::unrecorded(), woken);
    assert!(
        matches!(opened.as_slice(), [crate::tests::Brought::Item(_)]),
        "{opened:?}"
    );
}

/// The hook's word that its key records' ring is half full has the devices
/// write them, and brings Core's thread no turn: its wait goes on to its timer.
#[test]
fn half_full_key_records_are_written_and_bring_no_turn() {
    let (mut shell, noted) = noted_shell();
    shell.inbox.outside().post(crate::shell::ToCore::KeyRecords);
    let woken = shell.wait(Some(Wake::Timer(Time(0)))).expect("the wait");
    let opened = crate::tests::opened(verbatim_recording::recorder::unrecorded(), woken);
    assert!(
        matches!(opened.as_slice(), [crate::tests::Brought::Timer]),
        "{opened:?}"
    );
    assert_eq!(
        *noted.lock().expect("noted"),
        ["drain keys; a dump answered first: None"]
    );
}

/// A panic as Core leaves, here as its exit sound plays, ends Core as a panic
/// in its loop does, caught, with the reducer handed to Core's end, so that no
/// live child's open pipe is dropped on the way.
#[test]
fn a_panic_as_core_leaves_ends_it_as_one_in_its_loop_does() {
    let (mut shell, menu_loop, memory) = recorded();
    drop(menu_loop);
    let _fault = armed_at_exit(Fault::SoundPanics);
    shell.inbox.outside().send(Item::Stop(Stop::Quit));
    let before = Carrier::of(memory.recorder);
    let mut turns = verbatim_live::system_turns(before).expect("the one");
    let Ok(((), start)) = Turn::start(&mut turns, Stamped::made(Stamp::Off, ()));
    let (ended, _held) = crate::serve_to_end(reducer(), &mut shell, start);
    let ended = ended.leaving(turns, |asked, after| {
        // What of `CoreShell::leave` plays the exit sound: the rest ends the
        // process, which would end this test's as passed.
        shell.wind_down(asked, crate::tests::instant() + BOUND, &after);
        panic!("the exit sound's panic point ends it first")
    });
    assert!(matches!(ended, crate::Ended::Panicked(_)), "{ended:?}");
    assert_eq!(
        did(&memory),
        [
            "HookTable",
            "ApplySpeech",
            r#"play "Start" "core-1:1""#,
            "StopKeys",
            "StopAllSpeech",
            r#"["menu end",{"secs":2,"nanos":0}]"#,
            r#"play "Exit" "core-1:4""#
        ]
    );
}
