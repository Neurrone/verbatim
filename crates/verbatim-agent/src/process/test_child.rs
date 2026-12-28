//! What a test launches when it waits for the program it launched to act:
//! this test binary again, running the one test that does as its role says.
//! It starts at once, where PowerShell's first start took over 8 seconds
//! on a fresh GitHub runner.

use std::io::{self, Write as _};
use std::os::windows::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::PoisonError;

use verbatim_model::pids::IGNORE_PIDS_ENV;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, EVENT_MODIFY_STATE, OpenEventW, SetEvent,
};
use windows::core::HSTRING;

use super::launching::launch;
use crate::protocol::EventOutcome;

/// Names the child's [`Role`]; unset in the test run.
const ROLE: &str = "VERBATIM_AGENT_TEST_CHILD";

/// Names the event the child sets once it has started what it starts, if a
/// test waits for it.
const READY: &str = "VERBATIM_AGENT_TEST_CHILD_READY";

/// What the child does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// Waits until it is ended.
    Waits,
    /// Reads a line of its standard input and exits.
    ReadsLine,
    /// Starts ping, in a hidden console of its own, and waits.
    StartsPing,
    /// Starts another child, which waits, and waits itself.
    StartsAnother,
    /// Writes the pids it is told to ignore to its standard error, as
    /// [`pids_written`] gives them, and exits.
    WritesIgnoredPids,
}

/// This test binary.
pub(crate) fn exe() -> PathBuf {
    std::env::current_exe().expect("this test binary's path")
}

/// This test binary's file name, a job's name for it.
pub(crate) fn image() -> String {
    let exe = exe();
    let name = exe.file_name().expect("a file's name");
    name.to_str().expect("a UTF-8 name").to_owned()
}

/// The arguments that run the child's test alone.
pub(crate) fn arguments() -> Vec<String> {
    ["--exact", "process::test_child::child", "--nocapture"]
        .map(str::to_owned)
        .to_vec()
}

/// The variable that gives a child `role`.
pub(crate) fn environment(role: Role) -> Vec<(String, String)> {
    vec![(ROLE.to_owned(), format!("{role:?}"))]
}

/// Begins the line [`Role::WritesIgnoredPids`] writes.
const IGNORES: &str = "ignores ";

/// The line [`Role::WritesIgnoredPids`] writes where [`IGNORE_PIDS_ENV`] is
/// `value`: a variable not set, one set to nothing and one naming pids each
/// read differently, where cmd's `echo` takes the first two for the same.
pub(crate) fn pids_written(value: Option<&str>) -> String {
    format!("{IGNORES}{value:?}")
}

/// Each such line of `output`, a child's, whose test harness writes lines of
/// its own there.
pub(crate) fn pids_lines(output: &str) -> Vec<&str> {
    let lines = output.lines();
    lines.filter(|line| line.starts_with(IGNORES)).collect()
}

/// Launches a child in `role`, which sets the event `ready` names once it
/// waits, having started what it starts, and with a piped standard input
/// when `stdin_piped`.
pub(crate) fn start(role: Role, ready: Option<&str>, stdin_piped: bool) -> u32 {
    let mut variables = environment(role);
    variables.extend(ready.map(|name| (READY.to_owned(), name.to_owned())));
    launch(
        exe().to_str().expect("a UTF-8 path"),
        &arguments(),
        None,
        &variables,
        None,
        None,
        (false, false, stdin_piped),
    )
    .expect("the child is launched")
    .0
}

/// Writes `text` to the pipe the agent holds for `pid`, launched with a piped
/// standard input.
pub(crate) fn write_stdin(pid: u32, text: &str) -> io::Result<()> {
    let launched = super::LAUNCHED
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let held = launched.get(&pid).and_then(|entry| entry.held.first());
    let pipe = held.expect("a held stdin pipe").try_clone()?;
    drop(launched);
    io::PipeWriter::from(pipe).write_all(text.as_bytes())
}

/// Sets the test's event, if it waits for one: this child's processes are
/// started and it waits next.
fn tell_ready() {
    if let Ok(ready) = std::env::var(READY) {
        // SAFETY: opens the test's event by name; closed below.
        let event = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(ready)) }
            .expect("the test's event");
        // SAFETY: the event just opened.
        unsafe { SetEvent(event) }.expect("the event is set");
        // SAFETY: the event opened above, closed once.
        unsafe { CloseHandle(event) }.expect("the event closes");
    }
}

/// Waits until the process is ended.
fn wait_for_good() -> ! {
    loop {
        std::thread::park();
    }
}

/// Waits until the process is ended, however `started`, which it has
/// started, ends.
fn outlive(mut started: Child) -> ! {
    tell_ready();
    let _ = started.wait();
    wait_for_good()
}

/// Launches a child in `role` and waits until it waits, having started what
/// it starts. A job names a process while the call that creates it still
/// runs, and one whose parent was killed in that call ended too.
pub(crate) fn started(role: Role) -> u32 {
    let ready = format!("Local\\verbatim-agent-test-{role:?}-{}", std::process::id());
    crate::events::create(&ready).expect("creates the event");
    let pid = start(role, Some(&ready), false);
    assert_eq!(
        crate::events::wait(&ready, pid, super::tests::WAIT).expect("waits"),
        EventOutcome::Signalled
    );
    pid
}

/// The child's side, which does nothing in the test run.
#[test]
fn child() {
    let Some(named) = std::env::var_os(ROLE) else {
        return;
    };
    let role = [
        Role::Waits,
        Role::ReadsLine,
        Role::StartsPing,
        Role::StartsAnother,
        Role::WritesIgnoredPids,
    ]
    .into_iter()
    .find(|role| named == format!("{role:?}").as_str())
    .expect("a known role");
    match role {
        Role::Waits => {
            tell_ready();
            wait_for_good()
        }
        Role::ReadsLine => {
            tell_ready();
            io::stdin()
                .read_line(&mut String::new())
                .expect("a line of standard input");
        }
        Role::StartsPing => {
            let ping = Command::new("ping")
                .args(["-n", "60", "127.0.0.1"])
                .creation_flags(CREATE_NO_WINDOW.0)
                .spawn()
                .expect("ping starts");
            outlive(ping)
        }
        Role::StartsAnother => {
            let another = Command::new(exe())
                .args(arguments())
                .envs(environment(Role::Waits))
                .env_remove(READY)
                .spawn()
                .expect("another child starts");
            outlive(another)
        }
        Role::WritesIgnoredPids => {
            let value = std::env::var_os(IGNORE_PIDS_ENV);
            let value = value.map(|value| value.into_string().expect("pids are ASCII"));
            // The harness may have begun a line and not ended it.
            eprintln!("\n{}", pids_written(value.as_deref()));
        }
    }
}
