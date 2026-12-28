//! Waits on Windows and on other processes that have no limit of their own, each
//! given one, whose failure says what was waited for.

use std::process::{Child, Command};
use std::sync::mpsc::{RecvTimeoutError, SendError, channel, sync_channel};
use std::time::Duration;

use verbatim_control::client::Client;
use verbatim_process::guardian::job::{Access, ProcessHandle};

use super::{BOUND, bound};

/// What `work` gives, which waits on Windows or another process and has no limit
/// of its own, done on a thread of its own: a failure says that `what` did not
/// come within a wait's bound. A test in a child has the child's limit too, and
/// one on the shown desktop only nextest's, which says nothing of what was waited for.
///
/// # Panics
///
/// At the bound, and as `work` does.
#[track_caller]
pub fn within<T: Send + 'static>(what: &str, work: impl FnOnce() -> T + Send + 'static) -> T {
    within_or(what, bound(), work, drop)
}

/// [`within`] `limit`, which gives what comes after it to `late`.
#[track_caller]
pub fn within_or<T: Send + 'static>(
    what: &str,
    limit: Duration,
    work: impl FnOnce() -> T + Send + 'static,
    late: impl FnOnce(T) + Send + 'static,
) -> T {
    // With no room of its own, it takes only what is received: what comes as the
    // wait gives up is `late`'s too.
    let (send, done) = sync_channel(0);
    let thread = std::thread::spawn(move || {
        if let Err(SendError(made)) = send.send(work()) {
            late(made);
        }
    });
    match done.recv_timeout(limit) {
        Ok(made) => made,
        Err(RecvTimeoutError::Timeout) => panic!("{what} did not come within {limit:.2?}"),
        Err(RecvTimeoutError::Disconnected) => {
            std::panic::resume_unwind(thread.join().expect_err("its work panicked"))
        }
    }
}

/// Starts `command`, `name` in a failure. Windows can hold the first start of a new
/// program file for longer than a whole test inside `CreateProcess`
/// (`docs/flaky-tests.md`); one that comes after the bound is ended.
#[track_caller]
pub fn started(name: &str, mut command: Command) -> Child {
    let what = format!("the start of {name}, held by Windows inside CreateProcess,");
    let start = move || command.spawn();
    let late = |child: std::io::Result<Child>| {
        if let Ok(mut child) = child {
            let _ = child.kill();
        }
    };
    let child = within_or(&what, bound(), start, late);
    child.unwrap_or_else(|error| panic!("{name} starts: {error}"))
}

/// Ends `child` and waits for its end, which Windows can hold: it says so and
/// goes on, since the test's own outcome is known by then.
pub fn end(child: &mut Child) {
    let _ = child.kill();
    let process = ProcessHandle::open(child.id(), Access::Watch);
    if !process.is_ok_and(|process| process.wait_exit(BOUND).unwrap_or(false)) {
        eprintln!("process {} was ended, and has not exited", child.id());
    }
}

/// A connection to Core on its control pipe `pipe`.
#[track_caller]
pub fn connected(pipe: &str) -> Client {
    let pipe = pipe.to_owned();
    let connect = move || Client::connect_pipe_named(&pipe);
    within("Core's answer on its control pipe", connect).expect("Core's control pipe")
}

/// A wait past its limit fails with what it was for, and what comes later is given
/// up to be ended, as a program is that Windows started too late.
#[test]
fn a_wait_past_its_limit_says_what_for_and_what_comes_late_is_ended() {
    let (release, held) = channel::<()>();
    let (end, ended) = channel();
    let waits = std::thread::spawn(move || {
        let work = move || held.recv().map(|()| "made");
        let late = move |made| end.send(made).expect("the test waits");
        within_or("the start of it", Duration::ZERO, work, late)
    });
    let failed = waits.join().expect_err("the wait ends first");
    let said = failed.downcast_ref::<String>().expect("its words");
    assert_eq!(said, "the start of it did not come within 0.00ns");
    release.send(()).expect("it is still waiting");
    assert_eq!(ended.recv_timeout(BOUND), Ok(Ok("made")));
}
