//! The guardian's steps over the start of a real process, a program of Windows'
//! in Core's place: one Windows holds inside `CreateProcess`, one that has exited by
//! the time its limit is looked at, and one that runs on.

#![expect(
    unsafe_code,
    reason = "Windows is asked to hold a program file and to debug a process"
)]

use std::fs::{File, OpenOptions};
use std::num::NonZeroU32;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use verbatim_guardian_live::before::{self, Created};
use verbatim_guardian_live::instance::InstancePipe;
use verbatim_guardian_live::window::{GuardianWindow, SessionMessage, unbiased_now};
use verbatim_model::{CORE_ACTIVITY_LIMIT, CoreThread};
use verbatim_process::ExitRead;
use verbatim_process::job::{GenerationJob, ProcessHandle};
use verbatim_process_record::crash::DumpWriter;
use verbatim_process_record::recording::args::Record;
use verbatim_protocol::peer::end::ENDED_BY_GUARDIAN;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::StopWhy;
use verbatim_recording::recorder::unrecorded;
use verbatim_test_temp::TempFolder;
use windows::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::FILE_FLAG_OVERLAPPED;
use windows::Win32::System::Diagnostics::Debug::{DebugActiveProcess, DebugActiveProcessStop};
use windows::Win32::System::IO::{CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use super::generations::CoreRun;
use super::{Crash, Guardian, Hung, Leaves, Next, Options, Phase};
use crate::logic::{
    Breaker, EXITING_LIMIT, GenerationGone, GenerationWait, Judging, STARTUP_LIMIT, Session, Then,
};
use crate::recording;

/// How long a wait of these tests may take.
const BOUND: Duration = Duration::from_secs(5);

/// `FSCTL_REQUEST_BATCH_OPLOCK`, which the `windows` crate has under a feature
/// nothing else needs.
const REQUEST_BATCH_OPLOCK: u32 = 0x0009_0008;

/// A guardian that starts `core`, with its dumps in `folder`, and records nothing.
pub(super) fn guardian<'a>(pipe: &'a InstancePipe, folder: &Path, core: &Path) -> Guardian<'a> {
    let recording = recording::start(Record::Off, folder);
    let recorder = recording.log();
    Guardian {
        pipe,
        window: GuardianWindow::create(super::session_ended).expect("a window"),
        options: Options {
            core: core.to_owned(),
            dumps: folder.to_owned(),
            recording,
        },
        session: Session::Going,
        breaker: Breaker::default(),
        dumps: DumpWriter::new(recorder),
        dumping: None,
        generations: 0,
    }
}

/// The instance pipe of a test, by its name.
fn instance_pipe(name: &str) -> InstancePipe {
    let name = format!(r"\\.\pipe\verbatim-{name}-{}", std::process::id());
    match before::create(&name) {
        Created::Instance(pipe) => pipe,
        _ => panic!("no pipe"),
    }
}

/// The program `name` of Windows'.
fn system_program(name: &str) -> PathBuf {
    let windows = std::env::var_os("SystemRoot").expect("Windows' folder");
    Path::new(&windows).join("System32").join(name)
}

/// A program of Windows' that exits at once with 1, whatever it is given.
fn short_program() -> PathBuf {
    system_program("hostname.exe")
}

/// Holds the next open of `program`, which `CreateProcess` makes, until the
/// guardian's clock, which moves in steps, reads later than any time read before
/// the start: Windows lets no other open through until the one who asked for the oplock has
/// closed the file. Gives the guardian's time just before that, or none when no
/// open came within [`BOUND`].
///
/// Any program's open ends the hold. Were a virus scanner to open the file just
/// before the start, the start would not be held, and the test could pass without
/// having tried it.
#[expect(clippy::disallowed_methods, reason = "the test makes its own files")]
fn hold(program: &Path) -> JoinHandle<Option<Duration>> {
    let (held, holds) = channel();
    let bound = u32::try_from(BOUND.as_millis()).expect("a wait of Windows'");
    let program = program.to_owned();
    let holder = std::thread::spawn(move || {
        let mut options = OpenOptions::new();
        let options = options.read(true).custom_flags(FILE_FLAG_OVERLAPPED.0);
        let file: File = options.open(program).expect("the program's file");
        // SAFETY: an event of this thread's own, with no name.
        let opened = unsafe { CreateEventW(None, true, false, None) }.expect("an event");
        let mut asked = OVERLAPPED {
            hEvent: opened,
            ..OVERLAPPED::default()
        };
        let handle = HANDLE(file.as_raw_handle());
        // SAFETY: the file is open for overlapped calls, and `asked` outlives the
        // call, which the event below says has ended.
        let pending = unsafe {
            DeviceIoControl(
                handle,
                REQUEST_BATCH_OPLOCK,
                None,
                0,
                None,
                0,
                None,
                Some(&raw mut asked),
            )
        };
        let pending = pending.expect_err("it ends at the next open");
        assert_eq!(pending.code(), ERROR_IO_PENDING.to_hresult());
        held.send(()).expect("the test waits");
        // SAFETY: the event made above.
        let waited = unsafe { WaitForSingleObject(opened, bound) };
        let released = if waited == WAIT_OBJECT_0 {
            let now = || unbiased_now().expect("the clock");
            let begun = now();
            while now() == begun {
                std::thread::yield_now();
            }
            Some(now())
        } else {
            let mut written = 0;
            // SAFETY: the file and `asked` of the request made above.
            let cancelled = unsafe { CancelIoEx(handle, Some(&raw const asked)) };
            // SAFETY: as above. Windows writes to `asked` until the request has
            // ended, which this waits for.
            let ended =
                unsafe { GetOverlappedResult(handle, &raw const asked, &raw mut written, true) };
            cancelled.expect("the request is cancelled");
            ended.expect_err("it ended with no open");
            None
        };
        drop(file);
        // SAFETY: the event made above, which nothing uses any more.
        unsafe { CloseHandle(opened) }.expect("it closes");
        released
    });
    holds.recv_timeout(BOUND).expect("the file is held");
    holder
}

/// Waits for the end of the program that runs in Core's place, if one does, so that
/// its file can be deleted.
fn ends(next: &Next) {
    if let Next::Go(phase) = next
        && let Some(core) = phase.core()
    {
        assert!(core.process.wait_exit(BOUND).expect("the wait"), "it exits");
    }
}

/// A Core whose start Windows held, as the end of the session was cancelled, has
/// its whole limit from when it exists; and closed by Restart Manager in the same
/// batch of messages, its whole limit to exit from then.
#[test]
#[expect(clippy::disallowed_methods, reason = "the test makes its own files")]
fn a_held_start_takes_nothing_from_the_limits_after_it() {
    let pipe = instance_pipe("held-start");
    for closes in [false, true] {
        let folder = TempFolder::new("held-start");
        // A file of its own to hold.
        let program = folder.path().join("core.exe");
        std::fs::copy(short_program(), &program).expect("a copy");
        let mut guardian = guardian(&pipe, folder.path(), &program);
        guardian.session = Session::MayEnd;
        let gone = GenerationGone::at_start();
        let (instance, phase) = guardian
            .listen(Phase::AwaitingSession { gone })
            .expect("the pipe listens");
        let mut messages = vec![SessionMessage::Cancelled];
        messages.extend(closes.then_some(SessionMessage::CloseApp));
        let holder = hold(&program);
        let next = guardian.session_messages(messages, phase, &instance);
        let released = holder.join().expect("the holder ends");
        let next = next.expect("the messages are taken");
        let Some(released) = released else {
            panic!("no start of Core opened its program within {BOUND:?}: {next:?}");
        };
        ends(&next);
        let (deadline, limit) = match &next {
            Next::Go(Phase::Starting { deadline, .. }) if !closes => (deadline, STARTUP_LIMIT),
            Next::Go(Phase::Stopping { deadline, .. }) if closes => (deadline, EXITING_LIMIT),
            next => panic!("{next:?}"),
        };
        let left = deadline.checked_sub(released);
        assert!(left >= Some(limit), "{left:?} of {limit:?}");
    }
}

/// The guardian clears the screen reader flag as it leaves, before its recorder quits,
/// which would lose the call's line.
#[test]
fn the_flag_is_cleared_while_the_recorder_runs() {
    let pipe = instance_pipe("leaves");
    let folder = TempFolder::new("leaves");
    let guardian = guardian(&pipe, folder.path(), &short_program());
    let recorder = guardian.options.recording.log();
    let mut stopped = None;
    guardian.leave(Leaves::CoreEnded, || stopped = Some(recorder.stopped()));
    assert_eq!(stopped, Some(None), "cleared, with no stop before it");
    assert_eq!(recorder.stopped(), Some(StopWhy::Quit));
}

/// Clearing the screen reader flag runs the window's procedure, where a session's end
/// ends the process: what was sent to the dump thread is written before that.
#[test]
fn the_dumps_are_written_before_the_flag_is_cleared() {
    let pipe = instance_pipe("dumps-first");
    let folder = TempFolder::new("dumps-first");
    let mut guardian = guardian(&pipe, folder.path(), &short_program());
    let written = Arc::new(AtomicBool::new(false));
    let saved = Arc::clone(&written);
    let (_never, slow) = channel::<()>();
    guardian.dumps.save_rest(LogId::Guardian, move || {
        let _ = slow.recv_timeout(Duration::from_millis(100));
        saved.store(true, Ordering::Release);
        Ok(())
    });
    let mut before = None;
    guardian.leave(Leaves::CoreEnded, || {
        before = Some(written.load(Ordering::Acquire));
    });
    assert_eq!(before, Some(true));
}

/// A Core of `guardian`'s that has been started, its program exited by now.
fn exited_core(guardian: &mut Guardian<'_>) -> CoreRun {
    let next = guardian
        .start_core(GenerationGone::at_start())
        .expect("the clock");
    ends(&next);
    match next {
        Next::Go(Phase::Starting { core, .. }) => core,
        next => panic!("it does not start: {next:?}"),
    }
}

/// A Core of `guardian`'s in whose place a program runs on, until the job given
/// with it is dropped. That is started by itself, since Core's arguments are none
/// that a program of Windows' runs on.
fn running_core(guardian: &mut Guardian<'_>) -> (CoreRun, GenerationJob) {
    let mut core = exited_core(guardian);
    let job = GenerationJob::recorded(NonZeroU32::MIN, unrecorded()).expect("a job");
    let runs_on = system_program("PING.EXE");
    let (process, pid) = job
        .start(&runs_on, "-n 30 127.0.0.1".as_ref(), &[])
        .expect("it starts");
    core.process = process;
    core.pid = NonZeroU32::new(pid).expect("a process id");
    (core, job)
}

/// `core`, snapshotted at a crash after which it should have exited long ago.
fn crashed(mut core: CoreRun) -> CoreRun {
    core.crash = Crash::Snapshotted {
        dump: None,
        end_by: Duration::ZERO,
    };
    core
}

/// The process of a Core that `next` waits for the end of, as one ended as hung.
#[track_caller]
fn ended_as_hung(next: &Next) -> &ProcessHandle {
    match next {
        Next::Go(Phase::Ending { generation, .. }) => match &generation.wait {
            GenerationWait::CoreExiting { core, .. } => &core.handle,
            wait => panic!("not ended as hung: {wait:?}"),
        },
        next => panic!("not ended: {next:?}"),
    }
}

/// Holds that `process` exits, ended by the guardian.
#[track_caller]
fn assert_ended(process: &ProcessHandle) {
    assert!(process.wait_exit(BOUND).expect("the wait"), "it exits");
    let exit = process.exit();
    assert!(
        matches!(exit, ExitRead::Exited(ENDED_BY_GUARDIAN)),
        "{exit:?}"
    );
}

/// A Core that has exited by the time its limit to start or to stop is found
/// passed is judged by its exit: it is not ended as hung, whose wait would begin
/// with its own exit.
#[test]
fn a_core_that_has_exited_is_not_judged_hung() {
    let pipe = instance_pipe("exited");
    let folder = TempFolder::new("exited");
    let program = short_program();
    let deadline = Duration::ZERO;
    for (stops, counted) in [(false, 1), (true, 0)] {
        let mut guardian = guardian(&pipe, folder.path(), &program);
        let core = exited_core(&mut guardian);
        let phase = if stops {
            let then = Then::Exit;
            Phase::Stopping {
                core,
                deadline,
                then,
            }
        } else {
            Phase::Starting { core, deadline }
        };
        let (instance, phase) = guardian.listen(phase).expect("the pipe listens");
        let (_, next) = guardian.check_times(instance, phase).expect("its limit");
        ends(&next);
        match &next {
            Next::Go(Phase::Ending { generation, .. }) => {
                let hung = matches!(generation.wait, GenerationWait::CoreExiting { .. });
                assert!(!hung, "ended as hung, asked to stop: {stops}");
            }
            Next::Go(Phase::Stopping { .. }) => panic!("its exit is not seen"),
            _ => {}
        }
        assert_eq!(guardian.breaker.history().len(), counted, "stops: {stops}");
        // The dump of an exit of 1 is written in the folder, which is deleted next.
        if let Some(writing) = guardian.dumping.take() {
            let written = writing.recv_timeout(BOUND);
            assert_eq!(written, Err(RecvTimeoutError::Disconnected));
        }
    }
}

/// A Core that runs on past its limit to start, to exit, or to exit after its
/// crash is ended, whatever phase it is in: the guardian wakes for the limit by
/// itself, and counts an end nobody asked for. Before the limit it is left alone.
#[test]
fn a_core_still_running_past_a_limit_is_ended() {
    let pipe = instance_pipe("runs-on");
    let folder = TempFolder::new("runs-on");
    let program = short_program();
    let passed = Duration::ZERO;
    let ahead = unbiased_now().expect("the clock") + Duration::from_secs(60);
    let starting = |core, deadline| Phase::Starting { core, deadline };
    let stopping = |core, deadline| Phase::Stopping {
        core,
        deadline,
        then: Then::Exit,
    };
    let cases: [(&dyn Fn(CoreRun) -> Phase, usize); 5] = [
        (&|core| starting(core, passed), 1),
        (&|core| stopping(core, passed), 0),
        (&|core| starting(crashed(core), ahead), 1),
        (
            &|core| Phase::Running {
                core: crashed(core),
            },
            1,
        ),
        (&|core| stopping(crashed(core), ahead), 0),
    ];
    for (phase, counted) in cases {
        let mut guardian = guardian(&pipe, folder.path(), &program);
        let (core, _job) = running_core(&mut guardian);
        let (instance, phase) = guardian.listen(phase(core)).expect("the pipe listens");
        let said = format!("{phase:?}");
        assert_eq!(
            guardian.wait_set(&instance, &phase).2,
            Some(passed),
            "{said}"
        );
        let (_, next) = guardian.check_times(instance, phase).expect("its limit");
        assert_ended(ended_as_hung(&next));
        assert_eq!(guardian.breaker.history().len(), counted, "{said}");
    }
    let mut guardian = guardian(&pipe, folder.path(), &program);
    let (core, _job) = running_core(&mut guardian);
    let (instance, phase) = guardian
        .listen(starting(core, ahead))
        .expect("the pipe listens");
    match guardian.check_times(instance, phase).expect("its limit").1 {
        Next::Go(Phase::Starting { core, .. }) => {
            assert!(matches!(core.process.exit(), ExitRead::Running));
        }
        next => panic!("{next:?}"),
    }
}

/// A Core with a debugger attached is not ended at its limit to start, to exit or
/// to leave a turn, but has that limit again; one that crashed is ended all the
/// same.
#[test]
fn a_debugger_puts_off_each_limit_but_a_crashs() {
    let pipe = instance_pipe("debugged");
    let folder = TempFolder::new("debugged");
    let mut guardian = guardian(&pipe, folder.path(), &short_program());
    let (core, _job) = running_core(&mut guardian);
    let pid = core.pid.get();
    // SAFETY: a process this test started. It stands still from here on, since
    // nothing takes its events.
    unsafe { DebugActiveProcess(pid) }.expect("it is debugged");
    let now = unbiased_now().expect("the clock");
    let passed = Duration::ZERO;
    let then = Then::Exit;
    let (instance, phase) = guardian
        .listen(Phase::Starting {
            core,
            deadline: passed,
        })
        .expect("the pipe listens");
    let (instance, next) = guardian.check_times(instance, phase).expect("its limit");
    let core = match next {
        Next::Go(Phase::Starting { core, deadline }) if deadline >= now + STARTUP_LIMIT => core,
        next => panic!("{next:?}"),
    };
    let phase = Phase::Stopping {
        core,
        deadline: passed,
        then,
    };
    let (instance, next) = guardian.check_times(instance, phase).expect("its limit");
    let core = match next {
        Next::Go(Phase::Stopping { core, deadline, .. }) if deadline >= now + EXITING_LIMIT => core,
        next => panic!("{next:?}"),
    };
    let turn = guardian.limit_passed(Phase::Running { core }, Hung::InATurn, &instance);
    let core = match turn.expect("its limit") {
        Next::Go(Phase::Running { core }) => core,
        next => panic!("{next:?}"),
    };
    let phase = Phase::Running {
        core: crashed(core),
    };
    let (_, next) = guardian.check_times(instance, phase).expect("its limit");
    let ended = ended_as_hung(&next);
    // SAFETY: the process debugged above, by this thread. Windows finishes ending
    // it only without its debugger.
    unsafe { DebugActiveProcessStop(pid) }.expect("the debugger leaves");
    assert_ended(ended);
}

/// A resume from sleep has the turn Core is in counted from its next read, so that
/// one read before the sleep is not judged by the time slept.
#[test]
fn a_resume_from_sleep_forgets_the_reads_of_a_turn() {
    let pipe = instance_pipe("resumed");
    let folder = TempFolder::new("resumed");
    let mut guardian = guardian(&pipe, folder.path(), &short_program());
    let mut core = exited_core(&mut guardian);
    core.judging = Judging::starting(Duration::ZERO);
    let read = |core: &mut CoreRun, reads: u32| {
        let now = CORE_ACTIVITY_LIMIT * reads;
        let verdict = core.judging.read_if_due(now, || CoreThread::of_stamp(7));
        verdict.seen_again().map(|(_, seen)| seen)
    };
    assert_eq!([read(&mut core, 1), read(&mut core, 2)], [None, Some(2)]);
    let (instance, phase) = guardian
        .listen(Phase::Running { core })
        .expect("the pipe listens");
    let next = guardian.session_messages(vec![SessionMessage::Resumed], phase, &instance);
    let mut core = match next.expect("the message is taken") {
        Next::Go(Phase::Running { core }) => core,
        next => panic!("{next:?}"),
    };
    assert_eq!([read(&mut core, 3), read(&mut core, 4)], [None, Some(2)]);
}
