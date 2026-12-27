//! The shell's tests: its ends, its pipes' failures, and the programs it opens.

use verbatim_core_rewrite::{InUse, Input, commands::hook_gestures};
use verbatim_live::core_shell::door::launch::OutpostOptions;
use verbatim_live::core_shell::door::link::{PipeWriter, RootPort};
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::{PeerGeneration, ProcessRun, RequestNumber};
use verbatim_recording::recorder::route::Route;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::testing::by;
use verbatim_recording::recorder::{Carrier, carrier};
use verbatim_windows_calls::json::Body;

use super::to_core::{Writer, WritingEnd};
use super::{CoreShell, Detached, ToCore};
use crate::launch::Launcher;
use crate::tests::Brought;
use crate::windows::{IgnoredProcesses, Windows};
use verbatim_core_shell_logic::table::Settles;

/// A child's pipe that breaks: the first write fails, and every later
/// one is dropped with no defect, since the child's end reaches the
/// reducer by its pipe's read end (`Unsent::Ended` is a defect only
/// after Core closed the pipe, which the table refuses).
#[test]
fn a_broken_pipe_takes_later_writes_with_no_defect() {
    use verbatim_live::core_shell::door::launch::{End, Flow, pipe};
    let mut port = RootPort::<()>::new().expect("a port");
    let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let mut writer = Writer {
        places: None,
        end: WritingEnd::Pipe(PipeWriter::new(port.associate(ours).expect("joined"))),
    };
    drop(theirs);
    let generation = PeerGeneration(verbatim_protocol::peer::fixtures::request(1));
    let defects = crate::tests::defects_logged(|| {
        for _ in 0..2 {
            super::to_core::write(
                &mut writer,
                generation,
                &Body::of(&0).expect("it is JSON"),
                &by(),
            );
        }
    });
    assert_eq!(defects, 0);
    assert!(writer.settled(), "a failed writer holds no write");
}

pub(super) struct NoWindows;

impl Windows for NoWindows {
    type Miss = std::convert::Infallible;

    fn hung(&mut self, _: WindowHandle) -> Result<bool, Self::Miss> {
        Ok(false)
    }

    fn in_use(&mut self) -> Result<Option<InUse>, Self::Miss> {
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

/// A detached shell on a pipe of the test's own, which sets `ready` at
/// readiness.
pub(super) fn detached(ready: crate::harness::ReadyEvent) -> CoreShell<NoWindows, Detached> {
    detached_into(ready, verbatim_recording::recorder::unrecorded())
}

/// A launcher of the readers' executables in `folder`.
pub(super) fn launcher(folder: &std::path::Path) -> Launcher {
    Launcher::beside(
        folder,
        (OutpostOptions::default(), false),
        Vec::new(),
        std::num::NonZeroU32::MIN,
    )
}

/// A detached shell whose lines are written through `recorder`.
pub(super) fn detached_into(
    ready: crate::harness::ReadyEvent,
    recorder: &'static verbatim_recording::recorder::Recorder,
) -> CoreShell<NoWindows, Detached> {
    detached_on(&super::test_pipe(), ready, recorder)
}

/// [`detached_into`], its control pipe named `pipe`.
fn detached_on(
    pipe: &str,
    ready: crate::harness::ReadyEvent,
    recorder: &'static verbatim_recording::recorder::Recorder,
) -> CoreShell<NoWindows, Detached> {
    let launcher = launcher(&std::env::temp_dir());
    CoreShell::start(
        launcher,
        (
            IgnoredProcesses::none(),
            verbatim_speech::Renderer::builtin(),
        ),
        NoWindows,
        (pipe, ready, crate::harness::Keyboard::Unhooked),
        (
            super::Watched::unwatched().0,
            crate::harness::Fault::None,
            super::Dumps::untraced(),
            crate::saver::tests::in_memory(),
        ),
        recorder,
        Detached::attach,
    )
    .expect("the shell starts")
}

/// The shell I/O thread's failed wait, and the control plane's failure,
/// each posted to Core's inbox, fail Core's wait with its error, so the
/// process ends as at Core's own.
#[test]
fn the_io_threads_or_the_planes_failure_fails_cores_wait() {
    /// How a failure is posted to Core.
    type Failure = fn(std::io::Error) -> ToCore;
    let failures: [(Failure, &str); 2] = [
        (ToCore::IoFailed, "the I/O thread's wait failed"),
        (ToCore::PlaneFailed, "the control plane failed"),
    ];
    for (failure, message) in failures {
        let mut shell = detached(crate::harness::ReadyEvent::Unnamed);
        shell
            .inbox
            .outside()
            .inbox()
            .send(failure(std::io::Error::other(message)))
            .expect("Core's port takes it");
        let error = crate::Waits::wait(&mut shell, None).expect_err("Core's wait fails");
        assert_eq!(error.to_string(), message);
    }
}

/// Core's readiness sets the harness's named event.
#[test]
fn readiness_sets_the_named_event() {
    let name = format!(
        "Local\\verbatim-core-shell-ready-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    );
    let event = verbatim_process::event::Event::named(&name).expect("the event");
    let mut shell = detached(crate::harness::ReadyEvent::Named(name));
    assert!(!event.is_set());
    let mut inline = Vec::new();
    crate::Shell::apply(
        &mut shell,
        verbatim_core_rewrite::Effect::Ready,
        crate::tests::now(),
        None,
        &by(),
        &mut inline,
    )
    .expect("Core goes on");
    assert!(inline.is_empty(), "{inline:?}");
    assert!(event.is_set());
}

/// A child pinging for a second, launched in a job of its own as a
/// reader is, over pipes whose ends Core keeps: its commands' end, its
/// messages' end and the child.
pub(super) fn pinging() -> (
    std::os::windows::io::OwnedHandle,
    std::os::windows::io::OwnedHandle,
    verbatim_live::core_shell::door::launch::Kept,
) {
    use verbatim_live::core_shell::door::launch::{
        ChildEnds, ChildSpec, EVENT_PIPE_BUFFER, End, Flow, ReaderGiven, launch_kept, pipe,
    };
    let (commands, theirs_in) =
        pipe(Flow::Outbound, EVENT_PIPE_BUFFER, End::Overlapped).expect("a pipe");
    let (messages, theirs_out) =
        pipe(Flow::Inbound, EVENT_PIPE_BUFFER, End::Overlapped).expect("a pipe");
    let arguments = |_: usize, _: usize| std::ffi::OsString::from("-n 2 127.0.0.1");
    let spec = ChildSpec {
        exe: std::path::Path::new(r"C:\Windows\System32\ping.exe"),
        arguments: &arguments,
        log_name: &verbatim_process::log::ProcessName::outpost(std::num::NonZeroU64::MIN),
    };
    let ends = ChildEnds {
        commands: theirs_in,
        messages: theirs_out,
    };
    let given = ReaderGiven {
        role: verbatim_recording::ids::ReaderRole::Outpost,
        generation: verbatim_model::ReaderGeneration {
            core: std::num::NonZeroU32::MIN,
            peer: std::num::NonZeroU64::MIN,
        },
        section: None,
        crash: None,
        refused: std::sync::Arc::new(|_, _| {}),
    };
    let child = launch_kept(&spec, ends, given).expect("ping starts");
    (commands, messages, child)
}

/// A client's request to start a recording is in Core's log with its folder and
/// whether it has a video, and one to stop with no more, so that the trace a dump
/// holds says who began or ended it.
#[test]
fn a_request_for_a_recording_is_written() {
    use verbatim_control::client::Client;
    use verbatim_control::protocol::Request;
    let core = verbatim_recording::ids::LogId::Core {
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
    };
    let memory = verbatim_recording::memory::Memory::start(core).expect("a log");
    let pipe = super::test_pipe();
    let mut shell = detached_on(&pipe, crate::harness::ReadyEvent::Unnamed, memory.recorder);
    let start = Request::StartRecording {
        folder: r"C:\r".into(),
        video: true,
    };
    let mut client = Client::connect_pipe_named(&pipe).expect("the client connects");
    let bound = verbatim_protocol::peer::Time(crate::tests::now().0 + 20_000_000);
    for request in [start, Request::StopRecording] {
        client.send(request).expect("sent");
        let timer = verbatim_core_rewrite::Wake::Timer(bound);
        drop(crate::Waits::wait(&mut shell, Some(timer)).expect("Core's wait"));
    }
    let asked = |line: &(&str, String)| line.1.contains("Recording");
    let written = memory.written().expect("its lines");
    let written: Vec<_> = written.into_iter().filter(asked).collect();
    let start = r#"{"hand":{"route":"core_inbox","item":{"Control":{"StartRecording":{"folder":"C:\\r","video":true}}}}}"#;
    let stop = r#"{"hand":{"route":"core_inbox","item":{"Control":"StopRecording"}}}"#;
    assert_eq!(
        written,
        [("send", start.to_owned()), ("send", stop.to_owned())]
    );
}

/// A launched child whose commands' end cannot join Core's port, here
/// because it is already joined to another, is told launched and then
/// that its pipe ended, posted by Core's thread to itself as
/// `Item::Unjoined`, so the end reaches the reducer stamped.
#[test]
fn a_pipe_that_cannot_join_cores_port_ends() {
    let mut shell = detached(crate::harness::ReadyEvent::Unnamed);
    let (commands, messages, child) = pinging();
    let mut other = RootPort::<ToCore>::new().expect("another port");
    let _joined = other
        .associate(commands.try_clone().expect("a second handle"))
        .expect("the pipe joins the other port");
    let resources = crate::launch::Resources::of_parts(
        commands,
        messages,
        child,
        verbatim_core_rewrite::ChildKind::Listener,
    );
    let ticket = verbatim_core_rewrite::LaunchTicket::fixture(GENERATION);
    let launched = super::Woken::Item(super::Item::Launched(ticket, resources));
    let Ok(crate::Taken::Inputs(launched)) =
        crate::Shell::take(&mut shell, launched, &NoSteps, &by())
    else {
        panic!("a launch is an input");
    };
    let [Input::Launched(open, _)] = <[Input; 1]>::try_from(launched).expect("one input") else {
        panic!("the child is told launched");
    };
    // The post is made before `launched` returns, so the wait's bound
    // passes only when none was made.
    let bound = verbatim_protocol::peer::Time(crate::tests::now().0 + 20_000_000);
    let woken = crate::Waits::wait(&mut shell, Some(verbatim_core_rewrite::Wake::Timer(bound)))
        .expect("Core's wait");
    let inputs = inputs_of(
        &mut shell,
        verbatim_recording::recorder::unrecorded(),
        woken,
    );
    assert!(
        matches!(inputs.as_slice(), [Input::PipeEnded(generation)] if *generation == GENERATION),
        "{inputs:?}"
    );
    let mut inline = Vec::new();
    crate::Shell::apply(
        &mut shell,
        verbatim_core_rewrite::Effect::EndChild(
            GENERATION,
            verbatim_protocol::peer::end::EndWhy::Hung,
        ),
        crate::tests::now(),
        None,
        &by(),
        &mut inline,
    )
    .expect("Core goes on");
    crate::Shell::apply(
        &mut shell,
        verbatim_core_rewrite::Effect::ClosePipe(open),
        crate::tests::now(),
        None,
        &by(),
        &mut inline,
    )
    .expect("Core goes on");
}

/// The inputs the shell takes from the items of what a wait brought.
fn inputs_of(
    shell: &mut CoreShell<NoWindows, Detached>,
    recorder: &'static verbatim_recording::recorder::Recorder,
    woken: verbatim_windows_calls::api::Untaken<super::Woken>,
) -> Vec<Input> {
    let mut inputs = Vec::new();
    for brought in crate::tests::opened(recorder, woken) {
        let Brought::Item(item) = brought else {
            panic!("no timer is due");
        };
        match crate::Shell::take(shell, item, &NoSteps, &by()) {
            Ok(crate::Taken::Inputs(taken)) => inputs.extend(taken),
            Ok(other) => panic!("no end of Core's: {other:?}"),
            Err(asked) => panic!("no exit is asked: {asked:?}"),
        }
    }
    inputs
}

/// The exit of a program's run that Core's shell does not watch is a defect
/// of the shell's, logged, and is stepped all the same: the run exited.
#[test]
fn an_exit_of_a_run_not_watched_is_stepped_and_logged() {
    let memory = verbatim_recording::memory::Memory::start(verbatim_recording::ids::LogId::Core {
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
    })
    .expect("a recorder");
    let mut shell = detached_into(crate::harness::ReadyEvent::Unnamed, memory.recorder);
    let run = ProcessRun {
        pid: Pid::of::<4>(),
        created: 1,
    };
    shell.inbox.outside().send(super::Item::ProgramExited(run));
    let bound = verbatim_protocol::peer::Time(crate::tests::now().0 + 20_000_000);
    let woken = crate::Waits::wait(&mut shell, Some(verbatim_core_rewrite::Wake::Timer(bound)))
        .expect("Core's wait");
    let mut inputs = Vec::new();
    let defects = crate::tests::defects_logged(|| {
        inputs = inputs_of(&mut shell, memory.recorder, woken);
    });
    assert_eq!(defects, 1);
    assert!(
        matches!(inputs.as_slice(), [Input::ProgramExited(exited)] if *exited == run),
        "{inputs:?}"
    );
}

/// The reducer the shell's takes are given in a test that steps none.
struct NoSteps;

impl crate::Steps for NoSteps {
    fn step<T: verbatim_windows_calls::api::Turns>(
        &mut self,
        input: Input,
        _: &mut verbatim_windows_calls::api::Turn<'_, T>,
    ) -> Result<
        (
            verbatim_core_rewrite::Stepped,
            verbatim_protocol::peer::Time,
        ),
        T::Miss,
    > {
        panic!("this test steps no reducer: {input:?}")
    }

    fn next_due(&self) -> Option<verbatim_core_rewrite::Wake> {
        None
    }

    fn hook_view(&self) -> Option<verbatim_model::HookForeground> {
        None
    }

    fn voice_volume(&self) -> Option<verbatim_config::SoundVolume> {
        None
    }

    fn key(&self, hooked: &verbatim_input::HookedKey) -> Vec<Input> {
        panic!("a detached shell takes no key: {hooked:?}")
    }

    fn status(&self) -> verbatim_core_rewrite::Status {
        panic!("this test forwards no request")
    }

    fn focus_report(&self) -> verbatim_core_rewrite::Committed {
        panic!("this test forwards no request")
    }

    fn queue_report(&self) -> verbatim_core_rewrite::QueueReport {
        panic!("this test forwards no request")
    }

    fn saved(
        &self,
    ) -> Option<Result<verbatim_core_rewrite::Saved, verbatim_core_rewrite::Unsaved>> {
        None
    }
}

/// A watched program's process is held until its exit is stepped, so that
/// its id names no other, and let go before the next wait.
#[test]
fn an_exited_programs_process_is_let_go_between_turns() {
    let mut shell = detached(crate::harness::ReadyEvent::Unnamed);
    let (_commands, _messages, child) = pinging();
    let verbatim_live::core_shell::door::process::ProcessRead::Running { created, .. } =
        verbatim_live::core_shell::door::process::read_process(child.pid)
    else {
        panic!("the child runs");
    };
    let run = ProcessRun {
        pid: child.pid,
        created,
    };
    shell.watch_run(run, &by());
    child.terminate(1).expect("the child ends");
    let bound = verbatim_protocol::peer::Time(crate::tests::now().0 + 20_000_000);
    let woken = crate::Waits::wait(&mut shell, Some(verbatim_core_rewrite::Wake::Timer(bound)))
        .expect("Core's wait");
    let inputs = inputs_of(
        &mut shell,
        verbatim_recording::recorder::unrecorded(),
        woken,
    );
    assert!(
        matches!(inputs.as_slice(), [Input::ProgramExited(exited)] if *exited == run),
        "{inputs:?}"
    );
    assert_eq!(shell.stepped_exits.len(), 1, "held until it is stepped");
    crate::Waits::between(&mut shell, &NoSteps);
    assert!(shell.stepped_exits.is_empty(), "let go");
}

/// The generation the tests open for.
const GENERATION: PeerGeneration = PeerGeneration(RequestNumber(std::num::NonZeroU64::MIN));

/// What the shell's `Open` of this test's own process steps, with it
/// ignored or not.
fn opened(ignored: IgnoredProcesses) -> verbatim_core_rewrite::Input {
    let launcher = launcher(&std::env::temp_dir());
    let pipe = super::test_pipe();
    let control = (
        pipe.as_str(),
        crate::harness::ReadyEvent::Unnamed,
        crate::harness::Keyboard::Unhooked,
    );
    let watched = (
        super::Watched::unwatched().0,
        crate::harness::Fault::None,
        super::Dumps::untraced(),
        crate::saver::tests::in_memory(),
    );
    let mut shell = CoreShell::start(
        launcher,
        (ignored, verbatim_speech::Renderer::builtin()),
        NoWindows,
        control,
        watched,
        verbatim_recording::recorder::unrecorded(),
        Detached::attach,
    )
    .expect("the shell starts");
    let pid = Pid::known(std::process::id()).expect("this process");
    let read = verbatim_live::core_shell::door::process::read_process(pid);
    let verbatim_live::core_shell::door::process::ProcessRead::Running { created, .. } = read
    else {
        panic!("this process reads as {read:?}");
    };
    let run = ProcessRun { pid, created };
    let mut inline = Vec::new();
    crate::Shell::apply(
        &mut shell,
        verbatim_core_rewrite::Effect::Open(GENERATION, run),
        crate::tests::now(),
        None,
        &by(),
        &mut inline,
    )
    .expect("Core goes on");
    let [stepped] = <[Input; 1]>::try_from(inline).expect("one input");
    stepped
}

/// A process the harness names to ignore is never opened: its `Open`
/// steps `Unopened` as ignored, while the same process not
/// ignored is opened with its integrity level.
#[test]
fn an_ignored_programs_open_is_unopened() {
    let ignored = crate::windows::hold_ignored(
        &[Pid::known(std::process::id()).expect("this process")],
        verbatim_recording::recorder::unrecorded(),
    );
    let unopened = opened(ignored);
    assert!(
        matches!(
            unopened,
            Input::Unopened(GENERATION, verbatim_core_rewrite::Unopened::Ignored)
        ),
        "{unopened:?}"
    );
    let open = opened(IgnoredProcesses::none());
    assert!(
        matches!(open, Input::Opened(GENERATION, run, _) if run.pid == Pid::known(std::process::id()).expect("this process")),
        "{open:?}"
    );
}

/// A write's completion ends no wait: it is settled inside it, and the
/// wait goes on to its time.
#[test]
fn a_writes_completion_ends_no_wait() {
    use std::io::Read as _;

    use verbatim_live::core_shell::door::launch::{End, Flow, pipe};
    /// A frame no pipe's buffer takes whole, so that its write waits for
    /// its reader.
    const FRAME: usize = 1 << 20;
    let mut shell = detached(crate::harness::ReadyEvent::Unnamed);
    let (_commands, _messages, child) = pinging();
    let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let file = shell.port.port().associate(ours).expect("the pipe joins");
    let writer = Writer {
        places: None,
        end: WritingEnd::Pipe(PipeWriter::new(file)),
    };
    shell.table.insert(GENERATION, writer, child);
    super::to_core::write(
        shell.table.writer(GENERATION).expect("its writer"),
        GENERATION,
        // The frame's length, and the text's quotes, are the rest of it.
        &Body::of(&"0".repeat(FRAME - 6)).expect("it is JSON"),
        &by(),
    );
    let read = std::thread::spawn(move || {
        let mut frame = vec![0; FRAME];
        std::fs::File::from(theirs).read_exact(&mut frame)
    });
    let due = verbatim_protocol::peer::Time(crate::tests::now().0 + 300_000);
    // Windows may end a wait a tick before its time, which opens nothing.
    let brought = loop {
        let wake = verbatim_core_rewrite::Wake::Timer(due);
        let woken = crate::Waits::wait(&mut shell, Some(wake)).expect("Core's wait");
        let by_the_timer = format!("Untaken {{ items: [], due: Some({}) }}", due.0);
        assert_eq!(format!("{woken:?}"), by_the_timer);
        let brought = crate::tests::opened(verbatim_recording::recorder::unrecorded(), woken);
        if !brought.is_empty() {
            break brought;
        }
    };
    assert!(
        matches!(brought.as_slice(), [Brought::Timer]),
        "{brought:?}"
    );
    assert!(crate::tests::now() >= due, "the wait ended before its time");
    read.join().expect("the reader").expect("the frame");
}

/// What waits on Core's port as it wakes, a pipe's end, a key and then an item,
/// is taken in the order it came, one turn each, and so are the `take` lines,
/// by which the replay takes them: what a key caused is stepped behind it.
#[test]
fn what_waits_on_cores_port_is_taken_in_the_order_it_came() {
    use verbatim_live::core_shell::door::link::Arrived;
    use verbatim_recording::line::{Kind, Take};
    use verbatim_recording::recorder::carrier::HookStamp;
    let memory = verbatim_recording::memory::Memory::start(verbatim_recording::ids::LogId::Core {
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
    })
    .expect("a memory recorder");
    let mut shell = detached_into(crate::harness::ReadyEvent::Unnamed, memory.recorder);
    let ended = Arrived::Ended(
        memory
            .recorder
            .send(Route::CoreInbox, super::Item::Ended(GENERATION)),
    );
    let inbox = shell.inbox.outside().inbox().clone();
    for item in [
        ToCore::from(ended),
        ToCore::Hooked(HookStamp.stamp(7, 0, verbatim_input::FromHook::Handled(1))),
        ToCore::Item(memory.recorder.send(Route::CoreInbox, super::Item::Hooked)),
    ] {
        inbox.send(item).expect("Core's inbox takes it");
    }
    let mut inputs = Vec::new();
    while inputs.len() < 3 {
        let woken = crate::Waits::wait(&mut shell, None).expect("Core's wait");
        let taken = inputs_of(&mut shell, memory.recorder, woken);
        assert_eq!(taken.len(), 1, "one turn each: {taken:?}");
        inputs.extend(taken);
    }
    assert!(
        matches!(
            inputs.as_slice(),
            [Input::PipeEnded(_), Input::HarnessKey(_), Input::Hooked]
        ),
        "{inputs:?}"
    );
    let lines = memory.log().expect("the log loads").lines;
    let takes: Vec<_> = lines
        .iter()
        .filter_map(|line| {
            let Kind::Take(take) = &line.line.kind else {
                return None;
            };
            Some(matches!(take, Take::Key { .. }))
        })
        .collect();
    assert_eq!(takes, [false, true, false], "the key's take is second");
}

/// A message for a child whose pipe is broken has its `send` line, at the
/// pipe's next place, as one the pipe takes does, so that no line and no
/// saved fact tells the two apart.
#[test]
fn a_message_to_a_broken_pipe_has_its_send_line() {
    use verbatim_live::core_shell::door::launch::{End, Flow, pipe};
    use verbatim_recording::ids::{Dir, LogId, PipeId, Places};
    use verbatim_recording::line::{Kind, Sent};
    let one = std::num::NonZeroU32::MIN;
    let memory = verbatim_recording::memory::Memory::start(LogId::Core {
        pid: one,
        generation: one,
    })
    .expect("a memory recorder");
    let mut port = RootPort::<()>::new().expect("a port");
    let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let child = LogId::Reader {
        role: verbatim_recording::ids::ReaderRole::Outpost,
        pid: one,
        generation: one,
        peer: std::num::NonZeroU64::MIN,
    };
    let mut writer = Writer {
        places: Some(Places::new(PipeId {
            child,
            dir: Dir::ToChild,
        })),
        end: WritingEnd::Pipe(PipeWriter::new(port.associate(ours).expect("joined"))),
    };
    drop(theirs);
    for _ in 0..3 {
        let by = Carrier::<carrier::Start>::of(memory.recorder);
        super::to_core::write(
            &mut writer,
            GENERATION,
            &Body::of(&0).expect("it is JSON"),
            &by,
        );
    }
    assert!(matches!(writer.end, WritingEnd::Broken));
    let lines = memory.log().expect("the log loads").lines;
    let sent: Vec<u32> = lines
        .iter()
        .filter_map(|line| {
            if let Kind::Send(Sent::Pipe(at)) = &line.line.kind {
                Some(at.place.get())
            } else {
                None
            }
        })
        .collect();
    assert_eq!(sent, [1, 2, 3]);
}

/// A message to a child whose pipe Core closed is refused and has no `send`
/// line, so it takes no place on the pipe, as in the replay.
#[test]
fn a_message_after_its_pipes_close_has_no_send_line() {
    use verbatim_core_rewrite::ToChild;
    use verbatim_core_shell_logic::outside::{NotOpen, Outside as _};
    use verbatim_protocol::peer::message::{Handled, ToUnassignedOutpost};
    use verbatim_recording::ids::{Dir, LogId, PipeId, Places, ReaderRole};
    use verbatim_recording::line::{Kind, Sent};
    use verbatim_windows_calls::json::Body;
    let one = std::num::NonZeroU32::MIN;
    let memory = verbatim_recording::memory::Memory::start(LogId::Core {
        pid: one,
        generation: one,
    })
    .expect("a memory recorder");
    let mut shell = detached_into(crate::harness::ReadyEvent::Unnamed, memory.recorder);
    let (_commands, _messages, child) = pinging();
    let pipe = PipeId {
        child: LogId::Reader {
            role: ReaderRole::Outpost,
            pid: one,
            generation: one,
            peer: std::num::NonZeroU64::MIN,
        },
        dir: Dir::ToChild,
    };
    let writer = Writer {
        places: Some(Places::new(pipe)),
        end: WritingEnd::Broken,
    };
    shell.table.insert(GENERATION, writer, child);
    let ping = || {
        ToChild::Unassigned(ToUnassignedOutpost::Ping {
            number: GENERATION.0,
            deadline: None,
            handled: Handled::NoneYet,
            trace: verbatim_protocol::peer::fixtures::TRACE,
        })
    };
    let by = Carrier::<carrier::Start>::of(memory.recorder);
    let body = Body::of(&()).expect("a body");
    assert_eq!(shell.write(GENERATION, ping(), &body, &by), Ok(()));
    assert_eq!(shell.close_pipe(GENERATION, &by), Ok(()));
    let refused = shell.write(GENERATION, ping(), &body, &by);
    assert_eq!(refused, Err(NotOpen));
    assert_eq!(shell.close_pipe(GENERATION, &by), Err(NotOpen));
    let lines = memory.log().expect("the log loads").lines;
    let sent = lines
        .iter()
        .filter(|line| matches!(line.line.kind, Kind::Send(Sent::Pipe(_))));
    assert_eq!(sent.count(), 1);
}

/// An exit the inbox gave before the quit's turn, held as Core leaves, is
/// taken and settles its child, whose exit Core's end awaits; the items
/// beside it are taken and dropped.
#[test]
fn an_exit_held_before_the_quit_is_kept() {
    use verbatim_recording::line::{Kind, Take};
    let one = std::num::NonZeroU32::MIN;
    let memory = verbatim_recording::memory::Memory::start(verbatim_recording::ids::LogId::Core {
        pid: one,
        generation: one,
    })
    .expect("a memory recorder");
    let mut shell = detached_into(crate::harness::ReadyEvent::Unnamed, memory.recorder);
    let (_commands, _messages, child) = pinging();
    child.terminate(1).expect("the child ends");
    let writer = Writer {
        places: None,
        end: WritingEnd::Broken,
    };
    shell.table.insert(GENERATION, writer, child);
    // Closed as its pipe's close is, its exit awaited by this test's post.
    let _closed = shell.table.close(GENERATION, |child| {
        let process = child.process.try_clone().expect("a second handle");
        Some(
            verbatim_live::core_shell::door::process::ExitWait::start(process.into(), || {})
                .expect("a wait"),
        )
    });
    assert!(shell.table.awaiting());
    for item in [
        super::Item::Hooked,
        super::Item::Exited(super::Exit(GENERATION)),
        super::Item::Quit,
    ] {
        shell.inbox.outside().send(item);
    }
    // The first is the last turn's; the rest are held.
    let woken = crate::Waits::wait(&mut shell, None).expect("Core's wait");
    assert_eq!(inputs_of(&mut shell, memory.recorder, woken).len(), 1);
    shell.await_exits(
        crate::tests::instant(),
        &crate::tests::after_turns(shell.recorder),
    );
    assert!(!shell.table.awaiting(), "the held exit settled its child");
    let lines = memory.log().expect("the log loads").lines;
    let takes = lines
        .iter()
        .filter(|line| matches!(line.line.kind, Kind::Take(Take::Line(_))));
    assert_eq!(takes.count(), 3, "every item is taken");
}

/// A reader's exit that comes while the exit sound plays is taken, though the
/// sound is not heard before Core's bound has passed: its code is read, and what
/// the recording lacks of its log can be saved.
#[test]
fn an_exit_is_taken_though_the_exit_sound_outlasts_the_bound() {
    let mut shell = super::control_tests::unheard_shell();
    let _pipes = exited(&mut shell);
    let bound = crate::tests::instant() + std::time::Duration::from_millis(100);
    let quit = verbatim_core_rewrite::Leaving::Quit;
    let trace = verbatim_protocol::peer::fixtures::TRACE;
    let after = crate::tests::after_turns(shell.recorder);
    let asked = verbatim_core_rewrite::Exit::asked(quit, trace);
    shell.wind_down(asked, bound, &after);
    assert!(!shell.table.awaiting(), "the exit settled its child");
}

/// A table of keys a step gives the hook is published as the generation after
/// the one in force.
#[test]
fn a_steps_table_of_keys_is_put_in_force() {
    use super::devices::Devices as _;

    let mut shell = super::control_tests::start(&super::start::test_pipe()).unwrap();
    let mut expected = verbatim_input::TableGeneration::FIRST;
    for _ in 0..2 {
        assert_eq!(shell.devices.table_generation(), expected);
        expected = expected.next();
        let gestures = hook_gestures(&verbatim_config::Settings::default());
        let table = verbatim_core_rewrite::Effect::KeyTable(gestures);
        let now = verbatim_protocol::peer::Time(0);
        let applied = crate::tests::started(shell.recorder, |turn| {
            let mut inline = Vec::new();
            verbatim_core_shell_logic::effects::apply(
                &mut shell,
                table,
                now,
                None,
                &turn,
                &mut inline,
            )
        });
        assert!(applied.is_ok());
    }
    assert_eq!(shell.devices.table_generation(), expected);
}

/// A save is written by the saver, which Core's exit waits for no longer than
/// its bound, saying so when a slow disk keeps it.
#[test]
fn an_exit_waits_for_the_settings_until_its_bound() {
    const RENAME: &str = "rename settings.toml.tmp settings.toml";
    let mut shell = super::control_tests::unheard_shell();
    let disk = verbatim_config::ScriptedDisk::default();
    let loaded = verbatim_config::Loaded::File(verbatim_config::Settings::default());
    let started = crate::saver::Saver::start(disk.clone(), "root".into(), loaded, shell.recorder);
    shell.saver = started.unwrap();
    disk.hold(RENAME);
    let save = verbatim_core_rewrite::Effect::Save(Box::default());
    let now = verbatim_protocol::peer::Time(0);
    let applied = crate::tests::started(shell.recorder, |turn| {
        verbatim_core_shell_logic::effects::apply(
            &mut shell,
            save,
            now,
            None,
            &turn,
            &mut Vec::new(),
        )
    });
    assert!(applied.is_ok(), "a save ends nothing");
    assert!(disk.came(RENAME, 1), "the save reaches the disk");
    let after = crate::tests::after_turns(shell.recorder);
    let quit = verbatim_core_rewrite::Leaving::Quit;
    let trace = verbatim_protocol::peer::fixtures::TRACE;
    let asked = verbatim_core_rewrite::Exit::asked(quit, trace);
    let bound = crate::tests::instant() + std::time::Duration::from_millis(100);
    let ((), log) = verbatim_test_log::logged(|| shell.wind_down(asked, bound, &after));
    disk.release();
    let late = "the settings were not saved by the exit's bound";
    assert_eq!(log.iter().filter(|line| line.message == late).count(), 1);
}

/// A reader's exit that Core's inbox holds is taken though Core comes to look
/// only once its bound has passed.
#[test]
fn an_exit_that_came_is_taken_past_the_bound() {
    let mut shell = super::control_tests::unheard_shell();
    let _pipes = exited(&mut shell);
    let after = crate::tests::after_turns(shell.recorder);
    shell.await_exits(crate::tests::instant(), &after);
    assert!(!shell.table.awaiting(), "the exit settled its child");
}

/// A recording's stop has the hook's keys and the audio passes so far written.
#[test]
fn a_recordings_stop_asks_for_the_keys_and_the_passes_so_far() {
    let (mut shell, _, noted) = super::control_tests::noted_shell();
    let folder = verbatim_windows_calls::utf16::Utf16::of_path(std::path::Path::new("none"));
    shell.save(&folder.expect("a path"), None);
    let noted = noted.lock().expect("noted");
    let asked = ["drain keys; a dump answered first: None", "passes"];
    assert_eq!(noted[noted.len() - 2..], asked);
}

/// Gives `shell` a child whose pipe Core has closed and whose exit its inbox
/// holds, and gives the child's pipes.
fn exited<W: Windows<Miss = std::convert::Infallible>, D: super::Devices>(
    shell: &mut CoreShell<W, D>,
) -> [std::os::windows::io::OwnedHandle; 2] {
    let (commands, messages, child) = pinging();
    child.terminate(1).expect("the child ends");
    let writer = Writer {
        places: None,
        end: WritingEnd::Broken,
    };
    shell.table.insert(GENERATION, writer, child);
    let _closed = shell.table.close(GENERATION, |child| {
        let process = child.process.try_clone().expect("a second handle");
        Some(
            verbatim_live::core_shell::door::process::ExitWait::start(process.into(), || {})
                .expect("a wait"),
        )
    });
    let exit = super::Item::Exited(super::Exit(GENERATION));
    shell.inbox.outside().send(exit);
    [commands, messages]
}

/// The folder above this test that holds the readers' executables, built
/// first with `cargo build -p verbatim-reader-windows --bins`.
pub(super) fn readers() -> std::path::PathBuf {
    let test = std::env::current_exe().expect("the test's own path");
    let folder = test
        .ancestors()
        .find(|folder| folder.join("verbatim-outpost-rewrite.exe").is_file())
        .expect("the readers are built: `cargo build -p verbatim-reader-windows --bins`");
    folder.to_path_buf()
}

/// The inputs the shell gives until one is wanted, which `wanted` takes.
pub(super) fn until<T>(
    shell: &mut CoreShell<NoWindows, Detached>,
    mut wanted: impl FnMut(Input) -> Option<T>,
) -> T {
    let bound = verbatim_protocol::peer::Time(crate::tests::now().0 + 20_000_000);
    loop {
        let woken = crate::Waits::wait(shell, Some(verbatim_core_rewrite::Wake::Timer(bound)))
            .expect("Core's wait");
        let recorder = verbatim_recording::recorder::unrecorded();
        if let Some(found) = inputs_of(shell, recorder, woken)
            .into_iter()
            .find_map(&mut wanted)
        {
            return found;
        }
    }
}

/// A real outpost Core has no more use for as its launch answers, because
/// its program exited meanwhile, is ended and leaves no dump, since nothing
/// is wrong with it.
#[test]
fn an_unwanted_outpost_is_ended_and_leaves_no_dump() {
    use verbatim_core_rewrite::{ChildKind, Effect, LaunchTicket};
    use verbatim_protocol::peer::end::{ChildEnd, EndWhy};
    let folder = verbatim_test_temp::TempFolder::new("core-shell-unwanted");
    let mut shell = detached(crate::harness::ReadyEvent::Unnamed);
    shell.launcher = launcher(&readers());
    shell.dumps = super::dumping::tests::dumping(&folder);
    let apply = |shell: &mut CoreShell<NoWindows, Detached>, effect| {
        let mut inline = Vec::new();
        crate::Shell::apply(shell, effect, crate::tests::now(), None, &by(), &mut inline)
            .expect("Core goes on");
        assert!(inline.is_empty(), "{inline:?}");
    };
    let ticket = LaunchTicket::fixture(GENERATION);
    apply(&mut shell, Effect::Launch(ticket, ChildKind::Outpost));
    let open = until(&mut shell, |input| {
        if let Input::Launched(open, _) = input {
            Some(open)
        } else {
            None
        }
    });
    apply(&mut shell, Effect::ClosePipe(open));
    apply(&mut shell, Effect::EndChild(GENERATION, EndWhy::Unwanted));
    let end = until(&mut shell, |input| {
        if let Input::Exited(GENERATION, end) = input {
            Some(end)
        } else {
            None
        }
    });
    assert_eq!(end, ChildEnd::EndedByCore);
    let _ = shell
        .dumps
        .finish(crate::tests::instant() + std::time::Duration::from_secs(10));
    let dumps = super::dumping::tests::entries(&folder);
    assert!(dumps.is_empty(), "{dumps:?}");
}

/// A renderer whose theme finds each of its sound files.
pub(super) fn sounding() -> verbatim_speech::Renderer {
    let theme = verbatim_config::Theme::builtin_default();
    let sound = |_: &str| verbatim_audio::Sound::tone(440, 1).ok().map(Ok);
    let options = verbatim_config::ThemeOptions::default();
    let volume = verbatim_config::SoundSettings::default();
    let theme = verbatim_speech::ActiveTheme::new(theme, sound, options, volume);
    verbatim_speech::Renderer::new(theme, None)
}
