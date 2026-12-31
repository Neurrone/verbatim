//! The call stacks Core's shell saves of real readers that crash, panic, fail
//! fast or are ended hung (`books/dev/src/explanation/design/dumps.md`). A test
//! whose readers take a start fault runs its body in a process of its own given
//! that fault, since readers inherit it from Core's environment.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;
use verbatim_recording::recorder::testing::by;

use verbatim_core::{ChildKind, Effect, Input, LaunchTicket, Open, Posted, ShellAct};
use verbatim_live::core_shell::door::launch::Kept;
use verbatim_process::crash::{CrashLink, CrashWatch, Snapshot};
use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_process::start_fault::VARIABLE;
use verbatim_protocol::peer::PeerGeneration;
use verbatim_protocol::peer::end::{ChildEnd, ENDED_BY_CORE, EndWhy};
use verbatim_recording::dump::{DUMP_FILE, DumpRecord};
use verbatim_recording::ids::LogId;
use verbatim_recording::recorder::unrecorded;
use verbatim_test_temp::TempFolder;

use super::dumping::tests::{dumping, entries};
use super::tests::{detached, launcher, pinging, readers, until};
use super::{CoreShell, Detached, ShellStart, Writer, WritingEnd};
use crate::windows::System;

/// How long a test waits for what must come.
const BOUND: Duration = Duration::from_secs(10);

type TestShell = CoreShell<System, Detached>;

/// Runs `body` in a process of its own that runs the test `name` alone, its
/// readers given `fault`.
#[expect(
    clippy::disallowed_methods,
    reason = "the test starts a process of its own"
)]
fn given(fault: &str, name: &str, body: impl FnOnce()) {
    if std::env::var_os(VARIABLE).is_some() {
        return body();
    }
    let ran = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args([
            "--exact",
            &format!("shell::crash_tests::{name}"),
            "--nocapture",
        ])
        .env(VARIABLE, fault)
        .output()
        .expect("the test runs");
    let told = String::from_utf8_lossy(&ran.stdout);
    assert!(
        ran.status.success() && told.contains("1 passed"),
        "{told}{}",
        String::from_utf8_lossy(&ran.stderr)
    );
}

fn shell(folder: &TempFolder) -> TestShell {
    let mut shell = detached(ShellStart::of_test());
    shell.launcher = launcher(&readers());
    shell.dumps = dumping(folder);
    shell
}

fn apply(shell: &mut TestShell, effect: Effect) {
    let mut inline = Vec::new();
    crate::Shell::apply(shell, effect, crate::tests::now(), &by(), &mut inline)
        .expect("Core goes on");
    assert!(inline.is_empty(), "{inline:?}");
}

fn generation(number: u64) -> PeerGeneration {
    PeerGeneration(verbatim_protocol::peer::fixtures::request(number))
}

/// Launches a listener as `child`.
fn launched(shell: &mut TestShell, child: PeerGeneration) -> (Open, ProcessHandle) {
    apply(
        shell,
        Effect::Act(ShellAct::Launch {
            ticket: LaunchTicket::fixture(child),
            kind: ChildKind::Listener,
        }),
    );
    let (open, pid) = until(shell, |input| {
        if let Input::Launched(open, pid) = input {
            Some((open, pid))
        } else {
            None
        }
    });
    let process = ProcessHandle::open(pid.get(), Access::Watch).expect("the child is held");
    (open, process)
}

/// Closes `open` and takes its child's exit.
fn exited(shell: &mut TestShell, open: Open) {
    let child = open.generation();
    apply(shell, Effect::ClosePipe(open));
    until(shell, |input| {
        matches!(input, Input::Exited(ended, _) if ended == child).then_some(())
    });
}

/// The dumps in `folder` once `shell`'s are written: each one's reason, and
/// whether it has a minidump, which is a whole one.
#[expect(
    clippy::disallowed_methods,
    reason = "the test reads what the shell wrote"
)]
fn dumped(shell: TestShell, folder: &TempFolder) -> Vec<(String, bool)> {
    let _ = shell.dumps.finish(crate::tests::instant() + BOUND);
    let names = entries(folder);
    let minidumps: Vec<&str> = names
        .iter()
        .filter_map(|name| name.strip_suffix(".dmp"))
        .collect();
    for name in &minidumps {
        let bytes = std::fs::read(folder.join(format!("{name}.dmp"))).expect("the minidump");
        assert!(bytes.starts_with(b"MDMP"), "{name}");
    }
    names
        .iter()
        .filter(|name| name.strip_suffix(".dmp").is_none())
        .map(|name| {
            // `trace-<time>-<pid>-<n>-<reason>`.
            let reason = name.splitn(5, '-').last().expect("a reason").to_owned();
            (reason, minidumps.contains(&name.as_str()))
        })
        .collect()
}

/// Each of `children` ends by its own fault while Core's thread, this test,
/// takes nothing, so its snapshot is another thread's; Core then takes their
/// exits, and gives the dumps.
fn ended_by_their_fault(children: u64) -> Vec<(String, bool)> {
    let folder = TempFolder::new("core-shell-crash");
    let mut shell = shell(&folder);
    let started: Vec<_> = (1..=children)
        .map(|number| launched(&mut shell, generation(number)))
        .collect();
    let opens: Vec<Open> = started
        .into_iter()
        .map(|(open, process)| {
            assert!(process.wait_exit(BOUND).expect("the wait"), "it ends");
            open
        })
        .collect();
    for open in opens {
        exited(&mut shell, open);
    }
    dumped(shell, &folder)
}

/// A panic nothing catches leaves its minidump.
#[test]
fn an_uncaught_panic_leaves_its_stacks() {
    given(
        "listener:panic",
        "an_uncaught_panic_leaves_its_stacks",
        || {
            assert_eq!(ended_by_their_fault(1), [("panicked".to_owned(), true)]);
        },
    );
}

/// A fast fail runs no filter, so it leaves its trace alone.
#[test]
fn a_fast_fail_leaves_its_trace_alone() {
    given(
        "listener:fast-fail",
        "a_fast_fail_leaves_its_trace_alone",
        || {
            assert_eq!(ended_by_their_fault(1), [("fast-fail".to_owned(), false)]);
        },
    );
}

/// A caught panic does not spend the one claim: a crash after it still
/// leaves its minidump.
#[test]
fn a_crash_after_a_caught_panic_leaves_its_stacks() {
    let name = "a_crash_after_a_caught_panic_leaves_its_stacks";
    given("listener:caught-panic-crash", name, || {
        assert_eq!(ended_by_their_fault(1), [("crashed".to_owned(), true)]);
    });
}

/// Two children that crash together each leave their own minidump.
#[test]
fn two_children_that_crash_together_each_leave_their_stacks() {
    let name = "two_children_that_crash_together_each_leave_their_stacks";
    given("listener:crash", name, || {
        let crashed = ("crashed".to_owned(), true);
        assert_eq!(ended_by_their_fault(2), [crashed.clone(), crashed]);
    });
}

/// A child Core ends as hung leaves its minidump.
#[test]
fn a_hung_child_leaves_its_stacks_as_core_ends_it() {
    let folder = TempFolder::new("core-shell-hung");
    let mut shell = shell(&folder);
    let (open, process) = launched(&mut shell, generation(1));
    apply(
        &mut shell,
        Effect::Act(ShellAct::EndChild {
            generation: generation(1),
            why: EndWhy::Hung,
        }),
    );
    // Its pipe still open, so that only Core ends it.
    assert!(process.wait_exit(BOUND).expect("the wait"), "it is ended");
    exited(&mut shell, open);
    assert_eq!(dumped(shell, &folder), [("ended-by-core".to_owned(), true)]);
}

/// A child with no crash link that Core ends as hung is ended, and leaves its
/// trace alone.
#[test]
fn a_hung_child_with_no_link_is_ended_and_leaves_its_trace_alone() {
    let folder = TempFolder::new("core-shell-unlinked");
    let mut shell = shell(&folder);
    let (_commands, _messages, child) = pinging();
    let process = ProcessHandle::open(child.pid.get(), Access::Watch).expect("the child is held");
    let writer = Writer {
        places: None,
        end: WritingEnd::Broken,
    };
    shell.table.insert(generation(1), writer, child);
    apply(
        &mut shell,
        Effect::Act(ShellAct::EndChild {
            generation: generation(1),
            why: EndWhy::Hung,
        }),
    );
    assert!(process.wait_exit(BOUND).expect("the wait"), "it is ended");
    shell
        .close_pipe(generation(1), &by())
        .expect("its pipe is open");
    until(&mut shell, |input| {
        matches!(input, Input::Exited(..)).then_some(())
    });
    assert_eq!(
        dumped(shell, &folder),
        [("ended-by-core".to_owned(), false)]
    );
}

/// Gives `child` a watch it has asked of, whose capture, once it has
/// snapshotted the child where `snapshots`, is held until the sender is
/// dropped. Returns once the capture is held.
fn hold_its_snapshot(child: &mut Kept, snapshots: bool) -> Sender<()> {
    let link = CrashLink::new().expect("a link");
    link.asked().set().expect("asked");
    let handles = (
        child.process.try_clone().expect("a handle").into(),
        child.job.try_clone().expect("a handle"),
        child.pid,
    );
    let (reach, reached) = channel();
    let (go, gone): (Sender<()>, Receiver<()>) = channel();
    let capture = move |process: &ProcessHandle, pid: u32| {
        let snapshot = if snapshots {
            Snapshot::capture(process, pid, unrecorded())
        } else {
            Err(0)
        };
        let _ = reach.send(());
        let _ = gone.recv();
        snapshot
    };
    child.watch = Some(CrashWatch::start(link, handles, capture).expect("a watch"));
    reached.recv_timeout(BOUND).expect("the capture begins");
    go
}

/// A launch that comes as Core exits is dropped on Core's thread, which waits
/// for no snapshot of it: Core's end goes on while the capture is held.
#[test]
fn a_launch_that_comes_as_core_exits_holds_it_for_no_snapshot() {
    let (held, holds) = channel();
    let (left, leaves) = channel();
    let core = std::thread::spawn(move || {
        let mut shell = detached(ShellStart::of_test());
        let (commands, messages, mut child) = pinging();
        held.send(hold_its_snapshot(&mut child, false))
            .expect("the test waits");
        let resources =
            crate::launch::Resources::of_parts(commands, messages, child, ChildKind::Listener);
        let ticket = LaunchTicket::fixture(generation(1));
        for item in [
            super::Item::Posted(Posted::Hooked),
            super::Item::Launched(ticket, resources),
        ] {
            shell.inbox.outside().send(item);
        }
        // The first is the last turn's; the launch is held.
        drop(crate::Waits::wait(&mut shell, None).expect("Core's wait"));
        shell.await_exits(
            crate::tests::instant(),
            &crate::tests::after_turns(shell.recorder),
        );
        left.send(()).expect("the test waits");
    });
    let go = holds.recv_timeout(BOUND).expect("the capture is held");
    leaves
        .recv_timeout(BOUND)
        .expect("Core's end waits for no snapshot");
    drop(go);
    core.join().expect("Core's thread");
}

/// A child that wrote no crash and exits with a clean code while it is
/// snapshotted leaves its minidump, named for both.
#[test]
fn a_child_that_exits_cleanly_during_its_snapshot_leaves_it() {
    let folder = TempFolder::new("core-shell-hung-then-ended");
    let mut shell = shell(&folder);
    let (_commands, _messages, mut child) = pinging();
    let go = hold_its_snapshot(&mut child, true);
    child.terminate(0).expect("it ends");
    let process = ProcessHandle::from(child.process.try_clone().expect("a handle"));
    assert!(process.wait_exit(BOUND).expect("the wait"), "it ends");
    let writer = Writer {
        places: None,
        end: WritingEnd::Broken,
    };
    shell.table.insert(generation(1), writer, child);
    drop(go);
    shell
        .close_pipe(generation(1), &by())
        .expect("its pipe is open");
    until(&mut shell, |input| {
        matches!(input, Input::Exited(..)).then_some(())
    });
    assert_eq!(
        dumped(shell, &folder),
        [("hung-then-ended".to_owned(), true)]
    );
}

/// A reader Windows will not end is told with its generation and Windows' code. A pipe
/// stands for its job, which Windows refuses as no job.
#[test]
fn a_reader_windows_will_not_end_is_told() {
    let core = LogId::Core {
        pid: std::num::NonZeroU32::MIN,
        generation: std::num::NonZeroU32::MIN,
    };
    let memory = verbatim_recording::memory::Memory::start(core).expect("a log");
    let (commands, _messages, mut child) = pinging();
    child.end(EndWhy::Unwanted).expect("its job ends it");
    let refused = crate::launch::refused(std::num::NonZeroU64::MIN, memory.recorder);
    child.job = verbatim_process::ReaderJob::new(commands, child.pid, refused);
    child.end(EndWhy::Unwanted).expect_err("it is no job");
    let told = format!(
        r#"{{"hand":{{"route":"child_not_ended","item":{{"child":{{"reader":1}},"pid":{},"os_error":6}}}}}}"#,
        child.pid.get()
    );
    assert_eq!(memory.written().expect("its lines"), [("send", told)]);
}

/// A child whose exit cannot be waited for is ended as its pipe closes, and
/// dumped there, its trace not said to be over, since its process may still
/// write; its end is then stepped as Core's. The child reads no pipe, so that
/// only Core ends it.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test reads what the shell wrote"
)]
fn a_child_whose_exit_cannot_be_waited_for_is_ended_and_leaves_its_trace() {
    let folder = TempFolder::new("core-shell-unwaited");
    let mut shell = shell(&folder);
    let (_commands, _messages, mut child) = pinging();
    let log = LogId::Reader {
        role: verbatim_recording::ids::ReaderRole::Outpost,
        pid: std::num::NonZeroU32::from(child.pid),
        generation: std::num::NonZeroU32::MIN,
        peer: std::num::NonZeroU64::MIN,
    };
    let section = verbatim_win32::section::Section::new(64 * 1024).expect("a section");
    child.ring = Some(verbatim_live::core_shell::door::dump::Traced::new(
        log, section,
    ));
    let process = ProcessHandle::open(child.pid.get(), Access::Watch).expect("the child is held");
    let writer = Writer {
        places: None,
        end: WritingEnd::Broken,
    };
    shell.table.insert(generation(1), writer, child);
    shell
        .close_pipe_by(
            generation(1),
            |_, _| Err(std::io::Error::other("refused on purpose")),
            &by(),
        )
        .expect("its pipe is open");
    assert!(process.wait_exit(BOUND).expect("the wait"), "it is ended");
    let exit = process.exit();
    assert!(
        matches!(exit, verbatim_process::ExitRead::Exited(ENDED_BY_CORE)),
        "{exit:?}"
    );
    let end = until(&mut shell, |input| {
        if let Input::Exited(ended, end) = input {
            Some((ended, end))
        } else {
            None
        }
    });
    assert_eq!(end, (generation(1), ChildEnd::EndedByCore));
    assert_eq!(
        dumped(shell, &folder),
        [("ended-by-core".to_owned(), false)]
    );
    let names = entries(&folder);
    let [name] = names.as_slice() else {
        panic!("one dump: {names:?}");
    };
    let record = std::fs::read(folder.join(name).join(DUMP_FILE)).expect("the record");
    let record = DumpRecord::parse(&record).expect("a record");
    let readers: Vec<bool> = record
        .sections
        .iter()
        .filter(|section| matches!(section.log, LogId::Reader { .. }))
        .map(|section| section.ended)
        .collect();
    assert_eq!(readers, [false]);
}
