//! Core's shell with real children over real pipes, as Core's thread runs
//! it, the reducer's part played by each test: the rewrite's listener and an
//! outpost launched, a ping answered, a pipe closed and the child's exit
//! told with its end; a launch that fails; a child ended; a program
//! opened, or not, inline; a program's run watched for its exit; and a
//! request whose window is hung refused unwritten.
//! The readers' executables must be built first:
//! `cargo build -p verbatim-reader-windows --bins`.

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};

use verbatim_core_rewrite::ToChild;
use verbatim_core_rewrite::{
    ChildKind, Effect, InUse, Input, Integrity, LaunchTicket, Open, Unopened, Wake,
};
use verbatim_core_shell::harness::{Fault, Keyboard, ReadyEvent};
use verbatim_core_shell::launch::Launcher;
use verbatim_core_shell::shell::{CoreShell, Detached, Dumps, Watched};
use verbatim_core_shell::windows::Windows;
use verbatim_core_shell::windows::{IgnoredProcesses, hold_ignored};
use verbatim_core_shell::{Shell, Taken, Waits};
use verbatim_model::{Pid, WindowHandle};
use verbatim_process::arguments::OutpostOptions;
use verbatim_process::run::{ProcessRead, read_process};
use verbatim_protocol::peer::end::{ChildEnd, EndWhy, ReaderEnd};
use verbatim_protocol::peer::message::{
    Ask, FromListener, FromOutpost, Handled, HeldView, ListenerAsk, ListenerResult, OutpostResult,
    ToListener, ToUnassignedOutpost,
};
use verbatim_protocol::peer::{
    Answer, Outcome, PeerGeneration, ProcessRun, RequestNumber, Time, fixtures,
};
use verbatim_recording::recorder::Carrier;
use verbatim_recording::recorder::testing::by;
use verbatim_windows_calls::api::{LiveTurns, Opened, Turn, Turns};

/// How long a test waits for what it is owed before it fails.
const BOUND_US: u64 = 10_000_000;

/// The windows the test's shell reads: every window hung, or none.
struct Hung(bool);

impl Windows for Hung {
    type Miss = std::convert::Infallible;

    fn hung(&mut self, _: WindowHandle) -> Result<bool, Self::Miss> {
        Ok(self.0)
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
        verbatim_core_shell::windows::system(verbatim_recording::recorder::unrecorded())
            .open_run(run)
    }

    /// The test's read of an exit is Windows' own, unrecorded.
    fn exit_code(
        &mut self,
        pid: verbatim_model::Pid,
    ) -> Result<verbatim_core_shell_logic::ExitRead, Self::Miss> {
        verbatim_core_shell::windows::system(verbatim_recording::recorder::unrecorded())
            .exit_code(pid)
    }
}

/// The folder above this test that holds the readers' executables.
fn readers() -> PathBuf {
    let test = std::env::current_exe().expect("the test's own path");
    let Some(folder) = test
        .ancestors()
        .find(|folder| folder.join("verbatim-listener-rewrite.exe").is_file())
    else {
        panic!(
            "no verbatim-listener-rewrite.exe above {}: run `cargo build -p verbatim-reader-windows --bins` first",
            test.display()
        )
    };
    folder.to_path_buf()
}

fn generation(number: u64) -> PeerGeneration {
    PeerGeneration(request(number))
}

fn request(number: u64) -> RequestNumber {
    RequestNumber(NonZeroU64::new(number).expect("not zero"))
}

/// A ping, as a child of `kind` is first asked one: the listener's, or an
/// outpost's with no program.
fn ping(kind: ChildKind, number: u64) -> ToChild {
    let number = request(number);
    match kind {
        ChildKind::Listener => ToChild::Listener(ToListener::Ask(Ask {
            trace: fixtures::TRACE,
            number,
            deadline: None,
            held: HeldView {
                handled: Handled::NoneYet,
                ids: BTreeSet::new(),
            },
            ask: ListenerAsk::Ping,
        })),
        ChildKind::Outpost => ToChild::Unassigned(ToUnassignedOutpost::Ping {
            trace: fixtures::TRACE,
            number,
            deadline: None,
            handled: Handled::NoneYet,
        }),
    }
}

/// The shell, serving a control pipe of this test's own: named by this
/// process and the thread the test harness runs the test on.
fn shell(launcher: Launcher, ignored: IgnoredProcesses, hung: bool) -> CoreShell<Hung, Detached> {
    let pipe = format!(
        r"\\.\pipe\verbatim-core-shell-children-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    );
    let control = (pipe.as_str(), ReadyEvent::Unnamed, Keyboard::Unhooked);
    let saver = verbatim_core_shell::saver::Saver::start(
        verbatim_config::ScriptedDisk::default(),
        std::path::PathBuf::new(),
        verbatim_config::Loaded::File(verbatim_config::Settings::default().into()),
        verbatim_recording::recorder::unrecorded(),
    )
    .unwrap();
    let watched = (
        Watched::unwatched().0,
        Fault::None,
        Dumps::untraced(),
        saver,
    );
    CoreShell::start(
        launcher,
        (ignored, verbatim_speech::Renderer::builtin()),
        Hung(hung),
        control,
        watched,
        verbatim_recording::recorder::unrecorded(),
        Detached::attach,
    )
    .expect("the shell starts")
}

fn launcher(folder: &Path) -> Launcher {
    Launcher::beside(
        folder,
        (OutpostOptions::default(), false),
        Vec::new(),
        std::num::NonZeroU32::MIN,
    )
}

/// The time now, on the run's clock.
fn now() -> Time {
    Time(verbatim_process::clock::now_us())
}

/// Applies `effect`, and returns what it gave at once.
fn apply(shell: &mut CoreShell<Hung, Detached>, effect: Effect) -> Vec<Input> {
    let mut inline = Vec::new();
    shell
        .apply(effect, now(), None, &by(), &mut inline)
        .expect("Core goes on");
    inline
}

/// The reducer a detached shell's takes are given: it is asked for no key,
/// since the shell has no keyboard hook, and steps nothing.
struct NoKeys;

impl verbatim_core_shell::Steps for NoKeys {
    fn step<T: Turns>(
        &mut self,
        input: Input,
        _: &mut Turn<'_, T>,
    ) -> Result<(verbatim_core_rewrite::Stepped, Time), T::Miss> {
        panic!("these tests step no reducer: {input:?}")
    }

    fn next_due(&self) -> Option<Wake> {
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
        panic!("these tests forward no request")
    }

    fn focus_report(&self) -> verbatim_core_rewrite::Committed {
        panic!("these tests forward no request")
    }

    fn queue_report(&self) -> verbatim_core_rewrite::QueueReport {
        panic!("these tests forward no request")
    }

    fn saved(
        &self,
    ) -> Option<Result<verbatim_core_rewrite::Saved, verbatim_core_rewrite::Unsaved>> {
        None
    }
}

/// Takes what the shell's waits bring until an input `wanted` picks, each
/// wait woken at the test's bound as the reducer's next wake.
fn until<T>(
    shell: &mut CoreShell<Hung, Detached>,
    mut wanted: impl FnMut(Input) -> Option<T>,
) -> T {
    let bound = Time(now().0 + BOUND_US);
    let mut passed = Vec::new();
    let recorder = verbatim_recording::recorder::unrecorded();
    let mut turns =
        LiveTurns::of_thread(verbatim_live::System, Carrier::of(recorder)).expect("the one");
    loop {
        let mut brought = shell.wait(Some(Wake::Timer(bound))).expect("the wait");
        loop {
            let Ok(opened) = brought.open(&mut turns);
            assert!(
                now() < bound,
                "the bound passed; inputs taken meanwhile: {passed:?}"
            );
            let Some(Opened::Item(woken, _)) = opened else {
                break;
            };
            let Ok(Taken::Inputs(inputs)) = shell.take(woken, &NoKeys, &by()) else {
                panic!("no thread of the test panicked");
            };
            for input in inputs {
                let taken = format!("{input:?}");
                if let Some(found) = wanted(input) {
                    return found;
                }
                passed.push(taken);
            }
        }
    }
}

/// Whether `answer` is the healthy answer of ping `number`, its result a
/// `Pong` as `pong` judges.
fn pinged<R>(answer: &Answer<R>, number: u64, pong: impl Fn(&R) -> bool) -> bool {
    answer.number == request(number)
        && matches!(&answer.outcome, Outcome::Result(result) if pong(result))
}

/// Launches a child of `kind` as `generation`, and waits for its
/// `Launched`, which gives its open pipe and names its process.
fn launch(
    shell: &mut CoreShell<Hung, Detached>,
    generation: PeerGeneration,
    kind: ChildKind,
) -> (Open, Pid) {
    let ticket = LaunchTicket::fixture(generation);
    assert!(apply(shell, Effect::Launch(ticket, kind)).is_empty());
    until(shell, |input| match input {
        Input::Launched(open, pid) if open.generation() == generation => Some((open, pid)),
        Input::LaunchFailed(failed) if failed.generation() == generation => {
            panic!("the launch failed")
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
        | Input::RefusedHung(_)
        | Input::Checked(..)
        | Input::Worked(..)
        | Input::Time
        | Input::SpeechProgress(_)
        | Input::SpeechApplied { .. }
        | Input::ErrorLogged(_)
        | Input::Say(_)
        | Input::Remind(_)
        | Input::HarnessKey(_)
        | Input::Control(_)
        | Input::Quit(_)
        | Input::Probe(_) => None,
    })
}

/// The effect that sends `message` through `open`.
fn sent(open: &Open, message: ToChild, window: Option<WindowHandle>) -> Effect {
    let mut effects = Vec::new();
    open.send(&mut effects, message, window);
    let [sent] = <[Effect; 1]>::try_from(effects).expect("one effect");
    sent
}

/// Pings a child, and waits for the answer.
fn ping_answered(shell: &mut CoreShell<Hung, Detached>, open: &Open, kind: ChildKind, number: u64) {
    let generation = open.generation();
    assert!(apply(shell, sent(open, ping(kind, number), None)).is_empty());
    until(shell, |input| match (kind, input) {
        (ChildKind::Listener, Input::Listener(from, FromListener::Answer(answer)))
            if from == generation =>
        {
            let is_pong = |result: &ListenerResult| matches!(result, ListenerResult::Pong(_));
            assert!(pinged(&answer, number, is_pong), "{answer:?}");
            Some(())
        }
        (ChildKind::Outpost, Input::Outpost(from, FromOutpost::Answer(answer)))
            if from == generation =>
        {
            let is_pong = |result: &OutpostResult| matches!(result, OutpostResult::Pong(_));
            assert!(pinged(&answer, number, is_pong), "{answer:?}");
            Some(())
        }
        (_, Input::Undecoded(from)) if from == generation => {
            panic!("{kind:?}'s message did not decode as its pair's")
        }
        _ => None,
    });
}

/// Waits for a closing child's exit, and returns its end.
fn exited(shell: &mut CoreShell<Hung, Detached>, generation: PeerGeneration) -> ChildEnd {
    until(shell, |input| match input {
        Input::Exited(ended, end) if ended == generation => Some(end),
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
        | Input::RefusedHung(_)
        | Input::Checked(..)
        | Input::Worked(..)
        | Input::Time
        | Input::SpeechProgress(_)
        | Input::SpeechApplied { .. }
        | Input::ErrorLogged(_)
        | Input::Say(_)
        | Input::Remind(_)
        | Input::HarnessKey(_)
        | Input::Control(_)
        | Input::Quit(_)
        | Input::Probe(_) => None,
    })
}

/// The listener and an outpost each start, are told `Launched` with their
/// process, answer their first ping, and at the close of their pipe exit
/// cleanly, told `Exited` with that end, their resources then released.
#[test]
fn a_launched_child_answers_its_ping_and_exits_at_its_pipes_close() {
    let mut shell = shell(launcher(&readers()), IgnoredProcesses::none(), false);
    for (number, kind) in [(1, ChildKind::Listener), (2, ChildKind::Outpost)] {
        let child = generation(number);
        let (open, pid) = launch(&mut shell, child, kind);
        assert!(
            matches!(read_process(pid), ProcessRead::Running { .. }),
            "{kind:?} runs as {pid:?}"
        );
        ping_answered(&mut shell, &open, kind, number);
        assert!(apply(&mut shell, Effect::ClosePipe(open)).is_empty());
        assert_eq!(
            exited(&mut shell, child),
            ChildEnd::Deliberate(ReaderEnd::PipeClosed),
            "{kind:?}"
        );
        assert!(!shell.holds(child), "{kind:?}'s resources are released");
    }
}

/// A child that cannot be started is told `LaunchFailed`, once. The
/// missing folder is under the target directory, beside this test, since
/// the launch makes the child's log beside its executable first.
#[test]
fn a_launch_of_a_missing_executable_fails() {
    let test = std::env::current_exe().expect("the test's own path");
    let missing = test
        .parent()
        .expect("the test's folder")
        .join("no-such-folder");
    let mut shell = shell(launcher(&missing), IgnoredProcesses::none(), false);
    let child = generation(1);
    let ticket = LaunchTicket::fixture(child);
    assert!(apply(&mut shell, Effect::Launch(ticket, ChildKind::Listener)).is_empty());
    until(&mut shell, |input| match input {
        Input::LaunchFailed(failed) if failed.generation() == child => Some(()),
        Input::Launched(..) => panic!("a missing executable launched"),
        Input::Listener(..)
        | Input::Outpost(..)
        | Input::Undecoded(_)
        | Input::PipeEnded(_)
        | Input::LaunchFailed(_)
        | Input::Opened(..)
        | Input::Unopened(..)
        | Input::Exited(..)
        | Input::ProgramExited(_)
        | Input::Hooked
        | Input::Pressed(..)
        | Input::Deferred { .. }
        | Input::RefusedHung(_)
        | Input::Checked(..)
        | Input::Worked(..)
        | Input::Time
        | Input::SpeechProgress(_)
        | Input::SpeechApplied { .. }
        | Input::ErrorLogged(_)
        | Input::Say(_)
        | Input::Remind(_)
        | Input::HarnessKey(_)
        | Input::Control(_)
        | Input::Quit(_)
        | Input::Probe(_) => None,
    });
    assert!(!shell.holds(child));
}

/// A child Core's shell ends exits with Core's code, told when its pipe is
/// closed and its exit awaited.
#[test]
fn an_ended_child_exits_as_ended_by_core() {
    let mut shell = shell(launcher(&readers()), IgnoredProcesses::none(), false);
    let child = generation(1);
    let (open, _) = launch(&mut shell, child, ChildKind::Listener);
    assert!(apply(&mut shell, Effect::EndChild(child, EndWhy::Hung)).is_empty());
    assert!(apply(&mut shell, Effect::ClosePipe(open)).is_empty());
    assert_eq!(exited(&mut shell, child), ChildEnd::EndedByCore);
    assert!(!shell.holds(child));
}

/// A launched child's open pipe dropped undischarged, which only a defect
/// of Core's does, logs the defect and ends the child as Core's shell ends
/// one, its resources then released, rather than leaving it running.
#[test]
fn an_open_pipe_dropped_undischarged_ends_its_child_as_a_defect() {
    let mut shell = shell(launcher(&readers()), IgnoredProcesses::none(), false);
    let child = generation(1);
    let (open, pid) = launch(&mut shell, child, ChildKind::Listener);
    let ((), lines) = verbatim_test_log::logged(|| drop(open));
    assert_eq!(
        verbatim_test_log::kinds(&lines),
        [verbatim_log::LineKind::Defect],
        "the drop is logged as a defect"
    );
    assert_eq!(exited(&mut shell, child), ChildEnd::EndedByCore);
    assert!(
        !matches!(read_process(pid), ProcessRead::Running { .. }),
        "{pid:?} is ended"
    );
    assert!(!shell.holds(child), "its resources are released");
}

/// A request whose window is hung is refused at once and never written:
/// the listener's first answer is the next request's.
#[test]
fn a_request_to_a_hung_window_is_refused_unwritten() {
    let mut shell = shell(launcher(&readers()), IgnoredProcesses::none(), true);
    let child = generation(1);
    let (open, _) = launch(&mut shell, child, ChildKind::Listener);
    let ping = ping(ChildKind::Listener, 5);
    let refused = apply(&mut shell, sent(&open, ping, Some(WindowHandle::of::<7>())));
    assert!(
        matches!(refused.as_slice(), [Input::RefusedHung(number)] if *number == request(5)),
        "{refused:?}"
    );
    ping_answered(&mut shell, &open, ChildKind::Listener, 6);
    assert!(apply(&mut shell, Effect::ClosePipe(open)).is_empty());
    assert_eq!(
        exited(&mut shell, child),
        ChildEnd::Deliberate(ReaderEnd::PipeClosed)
    );
}

/// Windows' `sort`, which runs until its input is closed, and its run.
fn sort() -> (std::process::Child, ProcessRun) {
    let child = std::process::Command::new("sort.exe")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("a child");
    let pid = Pid::known(child.id()).expect("a child");
    let ProcessRead::Running { created, .. } = read_process(pid) else {
        panic!("the child does not run");
    };
    let run = ProcessRun { pid, created };
    (child, run)
}

/// A running program opens with its integrity level, inline; one of
/// another creation time, one ignored, and one that has exited though a
/// handle to it is held, each do not.
#[test]
fn a_program_is_opened_inline_only_while_its_run_runs() {
    let (mut running, run) = sort();
    let (mut ignored_child, ignored) = sort();
    let mut shell = shell(
        launcher(&readers()),
        hold_ignored(&[ignored.pid], verbatim_recording::recorder::unrecorded()),
        false,
    );
    let outpost = generation(1);
    let open =
        |shell: &mut CoreShell<Hung, Detached>, run| apply(shell, Effect::Open(outpost, run));
    let level = verbatim_win32::integrity::process_integrity(run.pid.get()).expect("a level");
    let opened = open(&mut shell, run);
    assert!(
        matches!(opened.as_slice(), [Input::Opened(g, read, Integrity::Level(read_level))]
            if *g == outpost && *read == run && *read_level == level),
        "{opened:?}"
    );
    let later = ProcessRun {
        created: run.created + 1,
        ..run
    };
    for (unopened, why) in [(later, Unopened::Gone), (ignored, Unopened::Ignored)] {
        let read = open(&mut shell, unopened);
        assert!(
            matches!(read.as_slice(), [Input::Unopened(g, read_why)] if *g == outpost && *read_why == why),
            "{unopened:?}: {read:?}"
        );
    }
    drop(running.stdin.take());
    running.wait().expect("the child ends");
    let read = open(&mut shell, run);
    assert!(
        matches!(read.as_slice(), [Input::Unopened(g, Unopened::Gone)] if *g == outpost),
        "an exited run whose handle is held: {read:?}"
    );
    drop(ignored_child.stdin.take());
    ignored_child.wait().expect("the child ends");
}

/// A watched run is told exited once its process exits, through the
/// shell's wait on it: the child, Windows' `sort`, runs until the test
/// closes its input.
#[test]
fn a_watched_programs_exit_is_told_once_it_exits() {
    let (mut running, run) = sort();
    let mut shell = shell(launcher(&readers()), IgnoredProcesses::none(), false);
    let runs = verbatim_protocol::peer::NonEmpty::new(vec![run]).expect("one run");
    assert!(apply(&mut shell, Effect::Watch(runs)).is_empty());
    drop(running.stdin.take());
    running.wait().expect("the child ends");
    let ended = until(&mut shell, |input| {
        if let Input::ProgramExited(exited) = input {
            Some(exited)
        } else {
            None
        }
    });
    assert_eq!(ended, run);
}

/// A run gone as its watch opens, or whose id names a later process, is
/// told exited at once, through Core's inbox.
#[test]
fn a_run_gone_at_its_watch_is_told_exited_at_once() {
    let (mut running, run) = sort();
    drop(running.stdin.take());
    running.wait().expect("the child ends");
    let (mut alive, later) = sort();
    let earlier = ProcessRun {
        created: later.created - 1,
        ..later
    };
    let mut shell = shell(launcher(&readers()), IgnoredProcesses::none(), false);
    for gone in [run, earlier] {
        let runs = verbatim_protocol::peer::NonEmpty::new(vec![gone]).expect("one run");
        assert!(apply(&mut shell, Effect::Watch(runs)).is_empty());
        let ended = until(&mut shell, |input| {
            if let Input::ProgramExited(exited) = input {
                Some(exited)
            } else {
                None
            }
        });
        assert_eq!(ended, gone);
    }
    drop(alive.stdin.take());
    alive.wait().expect("the child ends");
}
