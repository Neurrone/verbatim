//! The shell's tests: its ends, its pipes' failures, and the programs it opens.

use verbatim_core_rewrite::{InUse, Input};
use verbatim_live::core_shell::door::launch::OutpostOptions;
use verbatim_live::core_shell::door::link::{PipeWriter, RootPort};
use verbatim_model::{Pid, WindowHandle};
use verbatim_protocol::peer::{PeerGeneration, ProcessRun, RequestNumber};

use super::to_core::Writer;
use super::{CoreShell, Detached, ToCore};
use crate::launch::Launcher;
use crate::table::Settles;
use crate::windows::{IgnoredProcesses, Windows};

/// An exit whose code cannot be read is stepped at once as an end that
/// names the miss, not left to the reducer's bound.
#[test]
fn an_unreadable_exit_code_is_an_end_naming_the_miss() {
    let generation = PeerGeneration(verbatim_protocol::peer::fixtures::request(1));
    let read = Some((
        Pid::of::<4>(),
        verbatim_core_shell_logic::ExitRead::Unopened(5),
    ));
    let inputs = super::children::exit_input(generation, read);
    assert_eq!(
        format!("{inputs:?}"),
        format!("[Exited({generation:?}, Unread)]")
    );
}

/// A child's pipe that breaks: the first write fails, and every later
/// one is dropped with no defect, since the child's end reaches the
/// reducer by its pipe's read end (`Unsent::Ended` is a defect only
/// after Core closed the pipe, which the table refuses).
#[test]
fn a_broken_pipe_takes_later_writes_with_no_defect() {
    use verbatim_live::core_shell::door::launch::{End, Flow, pipe};
    let mut port = RootPort::<()>::new().expect("a port");
    let (ours, theirs) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let mut writer = Writer::Pipe(PipeWriter::new(port.associate(ours).expect("joined")), None);
    drop(theirs);
    let generation = PeerGeneration(verbatim_protocol::peer::fixtures::request(1));
    let defects = crate::tests::defects_logged(|| {
        for _ in 0..2 {
            super::to_core::write(
                verbatim_recording::recorder::unrecorded(),
                &mut writer,
                generation,
                vec![0; 8],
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
fn detached(ready: crate::harness::ReadyEvent) -> CoreShell<NoWindows, Detached> {
    detached_into(ready, verbatim_recording::recorder::unrecorded())
}

/// A detached shell whose lines are written through `recorder`.
pub(super) fn detached_into(
    ready: crate::harness::ReadyEvent,
    recorder: &'static verbatim_recording::recorder::Recorder,
) -> CoreShell<NoWindows, Detached> {
    let launcher = Launcher::beside(
        &std::env::temp_dir(),
        OutpostOptions::default(),
        Vec::new(),
        std::num::NonZeroU32::MIN,
        verbatim_live::core_shell::door::launch::GenerationRecording::DoesNotRecord,
    );
    let pipe = super::test_pipe();
    CoreShell::start(
        launcher,
        IgnoredProcesses::none(),
        NoWindows,
        (&pipe, ready, crate::harness::Keyboard::Unhooked),
        (
            super::Watched::unwatched().0,
            crate::harness::Fault::None,
            super::Dumps::untraced(),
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
            .inbox()
            .send(failure(std::io::Error::other(message)))
            .expect("Core's inbox takes it");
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
    let Ok(()) = crate::Shell::apply(
        &mut shell,
        verbatim_core_rewrite::Effect::Ready,
        &mut inline,
    );
    assert!(inline.is_empty(), "{inline:?}");
    assert!(event.is_set());
}

/// A child pinging for a second, launched in a job of its own as a
/// reader is, over pipes whose ends Core keeps: its commands' end, its
/// messages' end and the child.
fn pinging() -> (
    std::os::windows::io::OwnedHandle,
    std::os::windows::io::OwnedHandle,
    verbatim_live::core_shell::door::launch::Kept,
) {
    use verbatim_live::core_shell::door::launch::{
        ChildEnds, ChildSpec, EVENT_PIPE_BUFFER, End, Flow, launch_kept, pipe,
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
    let child = launch_kept(&spec, ends, None).expect("ping starts");
    (commands, messages, child)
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
    let launched = shell.launched(
        verbatim_core_rewrite::LaunchTicket::fixture(GENERATION),
        resources,
    );
    let [Input::Launched(open, _)] = <[Input; 1]>::try_from(launched).expect("one input") else {
        panic!("the child is told launched");
    };
    // The post is made before `launched` returns, so the wait's bound
    // passes only when none was made.
    let bound = verbatim_protocol::peer::Time(crate::Shell::now(&mut shell).0 + 20_000_000);
    let woken = crate::Waits::wait(&mut shell, Some(verbatim_core_rewrite::Wake::Timer(bound)))
        .expect("Core's wait");
    let inputs: Vec<Input> = woken
        .into_iter()
        .flat_map(
            |woken| match crate::Shell::take(&mut shell, woken, &NoSteps) {
                verbatim_core_shell_logic::serve::Taken::Inputs(inputs) => inputs,
                taken @ verbatim_core_shell_logic::serve::Taken::Release(_) => {
                    panic!("{taken:?}")
                }
            },
        )
        .collect();
    assert!(
        matches!(inputs.as_slice(), [Input::PipeEnded(generation)] if *generation == GENERATION),
        "{inputs:?}"
    );
    let mut inline = Vec::new();
    let Ok(()) = crate::Shell::apply(
        &mut shell,
        verbatim_core_rewrite::Effect::EndChild(GENERATION),
        &mut inline,
    );
    let Ok(()) = crate::Shell::apply(
        &mut shell,
        verbatim_core_rewrite::Effect::ClosePipe(open),
        &mut inline,
    );
}

/// The reducer the shell's takes are given in a test that steps none.
struct NoSteps;

impl crate::Steps for NoSteps {
    fn step(
        &mut self,
        input: Input,
        _: verbatim_protocol::peer::Time,
    ) -> Vec<verbatim_core_rewrite::Effect> {
        panic!("this test steps no reducer: {input:?}")
    }

    fn next_due(&self) -> Option<verbatim_core_rewrite::Wake> {
        None
    }

    fn hook_view(&self) -> Option<verbatim_model::HookForeground> {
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

/// The generation the tests open for.
const GENERATION: PeerGeneration = PeerGeneration(RequestNumber(std::num::NonZeroU64::MIN));

/// What the shell's `Open` of this test's own process steps, with it
/// ignored or not.
fn opened(ignored: IgnoredProcesses) -> verbatim_core_rewrite::Input {
    let launcher = Launcher::beside(
        &std::env::temp_dir(),
        OutpostOptions::default(),
        Vec::new(),
        std::num::NonZeroU32::MIN,
        verbatim_live::core_shell::door::launch::GenerationRecording::DoesNotRecord,
    );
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
    );
    let mut shell = CoreShell::start(
        launcher,
        ignored,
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
    shell.open(GENERATION, run)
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

/// Core's wait, with what it brought and whether the time given had come.
fn waited(
    shell: &mut CoreShell<NoWindows, Detached>,
    after: u64,
) -> (Vec<super::to_core::Waking>, bool) {
    let due = verbatim_live::core_shell::door::run::now_us() + after;
    let wake = verbatim_core_rewrite::Wake::Timer(verbatim_protocol::peer::Time(due));
    let woken = crate::Waits::wait(shell, Some(wake)).expect("Core's wait");
    let come = verbatim_live::core_shell::door::run::now_us() >= due;
    (woken.into_iter().map(|woken| woken.0).collect(), come)
}

/// A write's completion ends no wait: it is settled inside it, and the
/// wait goes on to its time. A wake that steps nothing would read the
/// clock for its check, a line no replayed turn makes
/// (`docs/design/trace.md`, "Start points and the one rule").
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
    let file = shell.port.associate(ours).expect("the pipe joins");
    let writer = Writer::Pipe(PipeWriter::new(file), None);
    shell.table.insert(GENERATION, writer, child);
    super::to_core::write(
        verbatim_recording::recorder::unrecorded(),
        shell.table.writer(GENERATION).expect("its writer"),
        GENERATION,
        vec![0; FRAME],
    );
    let read = std::thread::spawn(move || {
        let mut frame = vec![0; FRAME];
        std::fs::File::from(theirs).read_exact(&mut frame)
    });
    let (woken, come) = waited(&mut shell, 300_000);
    assert!(
        matches!(woken.as_slice(), [super::to_core::Waking::Due]),
        "{woken:?}"
    );
    assert!(come, "the wait ended before its time");
    read.join().expect("the reader").expect("the frame");
}

/// A wait for a time ends only once the time has come, though Windows may
/// end one a tick early.
#[test]
fn a_wait_for_a_time_ends_no_earlier() {
    let mut shell = detached(crate::harness::ReadyEvent::Unnamed);
    let early = (1..60)
        .filter(|after| !waited(&mut shell, after * 700).1)
        .count();
    assert_eq!(early, 0, "waits that ended before their time");
}

/// Two things in the inbox at once, a pipe's end and then an item, are
/// taken in the order they came, and so are their `take` lines, by which
/// the replay takes them.
#[test]
fn what_the_inbox_holds_is_taken_in_the_order_its_lines_say() {
    use verbatim_live::core_shell::door::link::Arrived;
    use verbatim_recording::line::{Kind, Take};
    let memory = verbatim_recording::memory::Memory::start(verbatim_recording::ids::LogId::Core {
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
    })
    .expect("a memory recorder");
    let mut shell = detached_into(crate::harness::ReadyEvent::Unnamed, memory.recorder);
    let ended = Arrived::Ended(memory.recorder.send(GENERATION));
    let inbox = shell.inbox.clone();
    for item in [super::Item::Arrived(ended), super::Item::Hooked] {
        inbox.send(item).expect("Core's inbox takes it");
    }
    let mut inputs = Vec::new();
    while inputs.len() < 2 {
        for woken in crate::Waits::wait(&mut shell, None).expect("Core's wait") {
            let verbatim_core_shell_logic::serve::Taken::Inputs(taken) =
                crate::Shell::take(&mut shell, woken, &NoSteps)
            else {
                panic!("no thread is lost");
            };
            inputs.extend(taken);
        }
    }
    assert!(
        matches!(inputs.as_slice(), [Input::PipeEnded(_), Input::Hooked]),
        "{inputs:?}"
    );
    let lines = memory.log().expect("the log loads").lines;
    let takes: Vec<_> = lines
        .iter()
        .filter_map(|line| {
            if let Kind::Take(Take::Line(sent)) = &line.line.kind {
                Some(*sent)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(takes.len(), 2);
    assert!(takes.is_sorted(), "{takes:?}");
}
