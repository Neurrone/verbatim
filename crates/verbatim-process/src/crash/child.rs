//! The child's side of the crash link (ADR 0010, "The guardian"): the thread
//! that claims the record writes it, sets `asked` and waits for `taken`, its
//! parent's end or 2 seconds, whichever is first.

use std::io;
use std::os::windows::io::OwnedHandle;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, WAIT_EVENT, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::WaitForMultipleObjects;

use verbatim_win32::inheriting::{LinkMiss, take_listed};
use verbatim_win32::section::{Section, Typed};
use verbatim_win32::signal::Signal;
use verbatim_win32::values::raw;

use super::link::CRASH;
use super::record::{CrashPage, CrashReason};
use crate::inherited::InheritedLink;

/// How long a crashing thread waits for the parent's snapshot.
const SNAPSHOT_WAIT: Duration = Duration::from_secs(2);

/// What the wait gives when the parent, its second handle, ended first.
const PARENT_ENDED: WAIT_EVENT = WAIT_EVENT(WAIT_OBJECT_0.0 + 1);

/// This process's side of the link, installed once and kept for its life.
#[derive(Debug)]
struct Linked {
    page: &'static CrashPage,
    asked: Signal,
    taken: Signal,
    /// The parent, which can only be waited on.
    parent: OwnedHandle,
}

static LINK: OnceLock<Linked> = OnceLock::new();

/// The claim: taken by the first crashing thread alone.
static CLAIMED: OnceLock<()> = OnceLock::new();

/// Takes the crash link `argument`, the value of [`CRASH`], maps its page
/// for the process's life and installs it for the panic hook and the
/// exception filter. Each handle is made non-inheritable, so no process this
/// one creates holds one.
///
/// # Errors
///
/// Why the argument could not be taken.
///
/// # Safety
///
/// Each value must be a handle this process inherited for the link and that
/// nothing else owns. Called at most once.
pub unsafe fn take(argument: Option<&str>) -> Result<(), LinkMiss> {
    // SAFETY: the caller's promise.
    let [section, asked, taken, parent] = unsafe { take_listed(CRASH, argument) }?;
    let page = Typed::<CrashPage>::map(&Section::of(section)).map_err(LinkMiss::Unmapped)?;
    let linked = Linked {
        // The page lives as long as the process.
        page: Box::leak(Box::new(page)),
        // SAFETY: the link's two events, as `CrashLink` lists them.
        asked: unsafe { Signal::owned(asked) },
        // SAFETY: as above.
        taken: unsafe { Signal::owned(taken) },
        parent,
    };
    if LINK.set(linked).is_err() {
        verbatim_log::report_error!("the crash link was taken twice; the first is kept");
    }
    Ok(())
}

/// Takes and installs the crash link a reader's launch line named, as
/// [`take`] does. It is safe because `link` is consumed: its value comes only
/// from the parse of the reader's own launch line, which names handles its
/// launcher made for it alone, and no copy of it exists to take them again.
///
/// # Errors
///
/// Why the link could not be taken; the process then runs unlinked.
pub fn take_inherited(link: InheritedLink) -> Result<(), LinkMiss> {
    // SAFETY: the values the reader's launch line names, made for this
    // process alone; `link` held them and is consumed here, so this is their
    // one take, and each is checked to name an open handle not taken yet.
    unsafe { take(Some(&link.into_value())) }
}

/// Installs the process's unhandled-exception filter: a native
/// exception runs the handshake, then ends the process with the
/// exception's code, so its parent reads it as a crash; a second
/// crashing thread parks (ADR 0010, "The guardian"). An end that runs
/// no filter, a fast fail, is kept from Windows Error Reporting by the
/// process's error mode, set here too ([`verbatim_win32::error_reporting`]).
pub fn install_exception_filter() {
    use windows::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter;
    verbatim_win32::error_reporting::keep_away();
    // SAFETY: a filter of the right signature that lives for the
    // process; the previous filter is not chained, since this one ends
    // the process.
    let _ = unsafe { SetUnhandledExceptionFilter(Some(on_exception)) };
}

/// The unhandled-exception filter.
unsafe extern "system" fn on_exception(
    info: *const windows::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
) -> i32 {
    // SAFETY: the system passes the exception's valid pointers to the
    // filter, read by value here.
    let code = unsafe { info.as_ref() }
        .and_then(|pointers| {
            // SAFETY: as above: its record is valid during the call.
            unsafe { pointers.ExceptionRecord.as_ref() }
        })
        .map_or(0xC000_0001, |record| record.ExceptionCode.0.cast_unsigned());
    match claim() {
        Claim::Claimed(claimed) => {
            // A 64-bit address: Verbatim builds only for 64-bit Windows,
            // and the conversion compiles only there.
            let address = u64::from_ne_bytes(info.expose_provenance().to_ne_bytes());
            let reason = CrashReason::Exception {
                pointers: std::num::NonZeroU64::new(address),
            };
            if let Ok(asked) = claimed.ask(reason) {
                let _ = asked.wait();
            }
            verbatim_win32::ending::end_without_detach(code)
        }
        Claim::Second => park_forever(),
        Claim::Unlinked => verbatim_win32::ending::end_without_detach(code),
    }
}

/// Raises an access violation on the calling thread, for the
/// guardian's tests of a crash: the exception a stray write gives,
/// which no handler of Rust's catches.
pub fn raise_access_violation() -> ! {
    use windows::Win32::System::Diagnostics::Debug::RaiseException;
    // SAFETY: raises a non-continuable exception with no arguments;
    // the unhandled-exception filter ends the process.
    unsafe { RaiseException(0xC000_0005, 1, None) };
    park_forever()
}

/// What a crashing thread's claim gives.
#[derive(Debug)]
enum Claim {
    /// This thread claimed the record.
    Claimed(Claimed),
    /// Another thread claimed it first: this one parks.
    Second,
    /// No link is installed.
    Unlinked,
}

/// The claim of the crash record, written once by [`Claimed::ask`].
#[derive(Debug)]
struct Claimed {
    link: &'static Linked,
}

/// Claims the crash record for this thread.
#[must_use]
fn claim() -> Claim {
    let Some(link) = LINK.get() else {
        return Claim::Unlinked;
    };
    if CLAIMED.set(()).is_err() {
        return Claim::Second;
    }
    Claim::Claimed(Claimed { link })
}

/// The record written and `asked` set.
#[derive(Debug)]
struct Asked {
    link: &'static Linked,
}

/// Why the snapshot's answer did not come.
#[derive(Debug)]
enum WaitMiss {
    /// Not within [`SNAPSHOT_WAIT`].
    TimedOut,
    /// The parent ended first, so none will come.
    ParentEnded,
    /// The wait or the set failed.
    Failed(io::Error),
}

impl std::fmt::Display for WaitMiss {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TimedOut => write!(formatter, "not within {SNAPSHOT_WAIT:?}"),
            Self::ParentEnded => formatter.write_str("the parent ended"),
            Self::Failed(error) => write!(formatter, "{error}"),
        }
    }
}

/// What the wait for the snapshot came to.
#[derive(Debug)]
enum Answer {
    /// The parent answered.
    Taken,
    /// It did not.
    NotTaken(WaitMiss),
}

/// The thread id of the calling thread.
fn thread_id() -> u32 {
    // SAFETY: no arguments; reads the calling thread's id.
    unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }
}

impl Claimed {
    /// Writes the record and sets `asked`.
    ///
    /// # Errors
    ///
    /// The set's error.
    fn ask(self, reason: CrashReason) -> Result<Asked, WaitMiss> {
        self.link.page.write(thread_id(), reason);
        self.link.asked.set().map_err(WaitMiss::Failed)?;
        Ok(Asked { link: self.link })
    }
}

impl Asked {
    /// Waits up to [`SNAPSHOT_WAIT`] for the parent's snapshot, or until
    /// the parent ends, which leaves nothing to wait for. A parent that
    /// cannot be waited on ends no wait: its snapshot may still be under
    /// way, so the rest of the time is waited on `taken` alone.
    #[must_use]
    fn wait(self) -> Answer {
        let started = Instant::now();
        let taken = raw(self.link.taken.handle());
        match wait_first(&[taken, raw(&self.link.parent)], SNAPSHOT_WAIT) {
            Answer::NotTaken(WaitMiss::Failed(_)) => {
                wait_first(&[taken], SNAPSHOT_WAIT.saturating_sub(started.elapsed()))
            }
            answer @ (Answer::Taken
            | Answer::NotTaken(WaitMiss::TimedOut | WaitMiss::ParentEnded)) => answer,
        }
    }
}

/// Waits up to `limit` for the first of `handles`, the link's `taken` and,
/// after it, the parent when it is waited on too.
fn wait_first(handles: &[HANDLE], limit: Duration) -> Answer {
    let limit = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: the handles the link owns, open for the process's life.
    let waited = unsafe { WaitForMultipleObjects(handles, false, limit) };
    if waited == WAIT_OBJECT_0 {
        Answer::Taken
    } else if waited == PARENT_ENDED {
        Answer::NotTaken(WaitMiss::ParentEnded)
    } else if waited == WAIT_TIMEOUT {
        Answer::NotTaken(WaitMiss::TimedOut)
    } else {
        Answer::NotTaken(WaitMiss::Failed(io::Error::last_os_error()))
    }
}

/// Runs the crash handshake at a panic (`crate::panics`): the
/// first crashing thread writes the record and waits up to
/// [`SNAPSHOT_WAIT`] for the parent's snapshot, a second parks for
/// good, and a process with no link goes on.
pub fn handshake(reason: CrashReason) {
    match claim() {
        Claim::Claimed(claimed) => match claimed.ask(reason) {
            Ok(asked) => match asked.wait() {
                Answer::Taken => {}
                Answer::NotTaken(miss) => {
                    verbatim_log::report_error!("the parent's snapshot did not come: {miss}");
                }
            },
            Err(miss) => {
                verbatim_log::report_error!("the parent could not be asked for a snapshot: {miss}");
            }
        },
        Claim::Second => park_forever(),
        Claim::Unlinked => {}
    }
}

/// Parks the calling thread for good: a second crashing thread, which
/// leaves the first's handshake to end the process.
pub fn park_forever() -> ! {
    loop {
        std::thread::park();
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::os::windows::io::{FromRawHandle as _, OwnedHandle};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use verbatim_win32::section::{Section, Typed};

    use super::super::CrashLink;
    use super::super::record::CrashPage;
    use super::{
        Answer, Asked, Claim, CrashReason, LINK, Linked, SNAPSHOT_WAIT, WaitMiss, claim, take,
    };
    use crate::ExitRead;
    use crate::guardian::job::{Access, ProcessHandle, start_outside_jobs};
    use verbatim_win32::signal::Signal;

    /// Which process of the test this one is.
    const ROLE: &str = "VERBATIM_TEST_CRASH_ROLE";
    /// The child's link, its `--crash` value.
    const LINK_VALUE: &str = "VERBATIM_TEST_CRASH_LINK";

    /// The code of a child whose wait its parent's end ended.
    const BY_PARENTS_END: u32 = 40;
    /// The code of one whose wait ended otherwise.
    const OTHERWISE: u32 = 41;

    /// This test, run again by itself.
    const THIS: &str = "crash::child::tests::a_child_whose_parent_is_gone_waits_for_no_snapshot";

    /// The parent: starts the child with its link and ends without answering
    /// it, once the test holds the child.
    fn parent() -> ! {
        let link = CrashLink::new().expect("a link");
        let argument = link.argument();
        let value = argument.split(' ').nth(1).expect("a value");
        // SAFETY: the test harness's one other thread, which waits for this
        // one, reads no variable.
        unsafe { std::env::set_var(ROLE, "child") };
        // SAFETY: as above.
        unsafe { std::env::set_var(LINK_VALUE, value) };
        let exe = std::env::current_exe().expect("this test");
        let arguments = format!("--exact {THIS} --nocapture");
        let (_child, pid) =
            start_outside_jobs(&exe, arguments.as_ref(), &link.inherited()).expect("started");
        println!("child={pid}");
        let mut held = String::new();
        std::io::stdin().read_line(&mut held).expect("a line");
        verbatim_win32::ending::end_without_detach(0)
    }

    /// The child: once its parent has ended, asks for its snapshot, as its
    /// filter does, and ends with the code of what ended the wait.
    fn child() -> ! {
        let value = std::env::var(LINK_VALUE).expect("the link");
        // SAFETY: the values its parent made inheritable for it, taken once.
        unsafe { take(Some(&value)) }.expect("the link is taken");
        let parent = &LINK.get().expect("the link").parent;
        // SAFETY: the parent's handle, which the link keeps open.
        unsafe {
            windows::Win32::System::Threading::WaitForSingleObject(
                verbatim_win32::values::raw(parent),
                20_000,
            )
        };
        let Claim::Claimed(claimed) = claim() else {
            panic!("the first claim");
        };
        let asked = claimed.ask(CrashReason::Panicked).expect("asked");
        verbatim_win32::ending::end_without_detach(match asked.wait() {
            Answer::NotTaken(WaitMiss::ParentEnded) => BY_PARENTS_END,
            Answer::Taken | Answer::NotTaken(_) => OTHERWISE,
        })
    }

    /// A handle to `event` with the right to set it alone, on which a wait
    /// fails.
    fn unwaitable(event: &Signal) -> OwnedHandle {
        use windows::Win32::Foundation::{DUPLICATE_HANDLE_OPTIONS, DuplicateHandle, HANDLE};
        use windows::Win32::System::Threading::{EVENT_MODIFY_STATE, GetCurrentProcess};
        let mut copy = HANDLE::default();
        // SAFETY: no arguments; gives this process's pseudo-handle.
        let own = unsafe { GetCurrentProcess() };
        // SAFETY: this process's pseudo-handle, an event open for the call
        // and a local it writes.
        unsafe {
            DuplicateHandle(
                own,
                verbatim_win32::values::raw(event.handle()),
                own,
                &raw mut copy,
                EVENT_MODIFY_STATE.0,
                false,
                DUPLICATE_HANDLE_OPTIONS(0),
            )
        }
        .expect("a copy");
        // SAFETY: the handle just made, owned by nothing else.
        unsafe { OwnedHandle::from_raw_handle(copy.0) }
    }

    /// A parent's handle that cannot be waited on does not end the wait: an
    /// answer is still waited for, up to the wait's whole bound.
    #[test]
    fn a_parent_that_cannot_be_waited_on_leaves_the_wait_for_the_snapshot() {
        let section = Section::new(size_of::<CrashPage>()).expect("a section");
        let taken = Signal::new().expect("an event");
        let link: &'static Linked = Box::leak(Box::new(Linked {
            page: Box::leak(Box::new(Typed::map(&section).expect("a page"))),
            asked: Signal::new().expect("an event"),
            parent: unwaitable(&taken),
            taken,
        }));
        let started = Instant::now();
        let unanswered = Asked { link }.wait();
        assert!(
            matches!(unanswered, Answer::NotTaken(WaitMiss::TimedOut)),
            "{unanswered:?}"
        );
        // A wait may end up to a clock tick, about 16 ms, early.
        let waited = started.elapsed() + Duration::from_millis(20);
        assert!(waited >= SNAPSHOT_WAIT, "{waited:?}");
        link.taken.set().expect("the answer");
        let answered = Asked { link }.wait();
        assert!(matches!(answered, Answer::Taken), "{answered:?}");
    }

    /// A child that crashes once its parent is gone ends at once: its wait is
    /// ended by its parent's end, not by its bound.
    #[test]
    fn a_child_whose_parent_is_gone_waits_for_no_snapshot() {
        match std::env::var(ROLE).as_deref() {
            Ok("parent") => parent(),
            Ok("child") => child(),
            _ => {}
        }
        let mut parent = Command::new(std::env::current_exe().expect("this test"))
            .args(["--exact", THIS, "--nocapture"])
            .env(ROLE, "parent")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the parent runs");
        // Held to the end, since the child writes there too.
        let mut output = BufReader::new(parent.stdout.take().expect("its output")).lines();
        let pid = output
            .by_ref()
            .map_while(Result::ok)
            .find_map(|line| line.split_once("child=").map(|(_, pid)| pid.to_owned()))
            .expect("the child's pid")
            .parse()
            .expect("a pid");
        let child = ProcessHandle::open(pid, Access::Watch).expect("the child runs");
        let mut input = parent.stdin.take().expect("its input");
        writeln!(input, "held").expect("the parent is told");
        parent.wait().expect("the parent ends");
        let bound = Duration::from_secs(10);
        assert!(child.wait_exit(bound).expect("the wait"), "the child ends");
        let exit = child.exit();
        assert!(matches!(exit, ExitRead::Exited(BY_PARENTS_END)), "{exit:?}");
    }
}
