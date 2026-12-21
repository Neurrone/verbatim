//! The call stacks Core's shell saves of real readers that crash, panic, fail
//! fast or are ended hung (`docs/design/crash-dumps.md`). A test whose readers
//! take a start fault runs its body in a process of its own given that fault,
//! since readers inherit it from Core's environment.

use std::time::{Duration, Instant};

use verbatim_core_rewrite::{ChildKind, Effect, Input, LaunchTicket, Open};
use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_process::start_fault::VARIABLE;
use verbatim_protocol::peer::PeerGeneration;
use verbatim_protocol::peer::end::EndWhy;
use verbatim_test_temp::TempFolder;

use super::dumping::tests::{dumping, entries};
use super::tests::{NoWindows, detached, launcher, pinging, readers, until};
use super::{CoreShell, Detached, Writer, WritingEnd};

/// How long a test waits for what must come.
const BOUND: Duration = Duration::from_secs(20);

type TestShell = CoreShell<NoWindows, Detached>;

/// Runs `body` in a process of its own that runs the test `name` alone, its
/// readers given `fault`.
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
    let mut shell = detached(crate::harness::ReadyEvent::Unnamed);
    shell.launcher = launcher(&readers());
    shell.dumps = dumping(folder);
    shell
}

fn apply(shell: &mut TestShell, effect: Effect) {
    let mut inline = Vec::new();
    let Ok(()) = crate::Shell::apply(shell, effect, crate::tests::now(), &mut inline);
    assert!(inline.is_empty(), "{inline:?}");
}

fn generation(number: u64) -> PeerGeneration {
    PeerGeneration(verbatim_protocol::peer::fixtures::request(number))
}

/// Launches a listener as `child`.
fn launched(shell: &mut TestShell, child: PeerGeneration) -> (Open, ProcessHandle) {
    apply(
        shell,
        Effect::Launch(LaunchTicket::fixture(child), ChildKind::Listener),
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
fn dumped(shell: TestShell, folder: &TempFolder) -> Vec<(String, bool)> {
    let _ = shell.dumps.finish(Instant::now() + BOUND);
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

/// A crash leaves its minidump beside its trace, though Core's thread was
/// held until the child had ended.
#[test]
fn a_crash_leaves_its_stacks_while_cores_thread_is_held() {
    let name = "a_crash_leaves_its_stacks_while_cores_thread_is_held";
    given("listener:crash", name, || {
        assert_eq!(ended_by_their_fault(1), [("crashed".to_owned(), true)]);
    });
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
    let (open, _process) = launched(&mut shell, generation(1));
    apply(&mut shell, Effect::EndChild(generation(1), EndWhy::Hung));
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
    apply(&mut shell, Effect::EndChild(generation(1), EndWhy::Hung));
    assert!(process.wait_exit(BOUND).expect("the wait"), "it is ended");
    shell.close_pipe(generation(1));
    until(&mut shell, |input| {
        matches!(input, Input::Exited(..)).then_some(())
    });
    assert_eq!(
        dumped(shell, &folder),
        [("ended-by-core".to_owned(), false)]
    );
}
