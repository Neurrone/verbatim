//! Proving a scenario left no window open, whatever its title has become:
//! [`Request::RecordWindows`](crate::protocol::Request::RecordWindows),
//! [`Request::NameWindow`](crate::protocol::Request::NameWindow),
//! [`Request::WaitForNewWindowsGone`](crate::protocol::Request::WaitForNewWindowsGone),
//! and
//! [`Request::CloseAbandonedWindows`](crate::protocol::Request::CloseAbandonedWindows).
//!
//! The harness closes the windows a scenario opened by their processes or
//! handles, but a program can open a window the harness never found, and a
//! window can lose the title it was found by: a File Explorer window whose
//! folder is deleted is retitled with the parent folder. So when a scenario
//! starts, the agent records every top-level window there is, its
//! baseline, and at the scenario's cleanup every window the scenario opened
//! must be gone.
//!
//! A window that is not in the baseline is the scenario's only when its
//! process is in the job of a program the agent launched
//! ([`process::in_launched_job`]), or when the harness named it, by its
//! handle, as one that it opened in a process it shares with the machine's
//! user, such as a File Explorer window. Any other is somebody else's: the
//! user may open a terminal or a mail draft while a scenario runs. It is
//! reported, never closed, and no scenario fails for it.
//!
//! The baseline holds every top-level window, shown, hidden, or cloaked,
//! titled or not: a window that existed before the scenario started is
//! never the scenario's, whatever state it was in, so a window of the
//! owner's that was hidden or cloaked then (an application kept in the
//! notification area, a window on another virtual desktop) and is shown
//! later is neither reported nor closed. The windows checked against it
//! are the shown ones: visible, titled, and not cloaked, owned ones
//! included, the windows every condition and close request of the agent
//! judges by
//! (`desktop::shown_top_level_windows`), so a window that is cloaked when
//! it closes, as the Settings app keeps its closed window, has gone, as it
//! has for [`desktop::close_window`]. A popup of Windows' shell is not
//! checked ([`desktop::is_shell_popup`]): the shell makes it when it first
//! needs one, which can be during a scenario that never opened it. A window is identified by its
//! handle with its process and class ([`WindowIdentity`]), never by its
//! title.
//!
//! The baseline lives in the agent, which outlives each test process, and
//! belongs to the connection that recorded it. A connection that ends
//! while its baseline is still held, because its test process was killed
//! before its cleanup or its cleanup found windows left open, has
//! abandoned its scenario: the agent notes, then, the shown windows that
//! are not in the baseline, and the next scenario's start closes, by handle,
//! those that are the scenario's, and reports the others.

use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use std::{fmt, io};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, PostMessageW, WM_CLOSE};

use crate::protocol::{AbandonedWindows, WindowInfo};
use crate::{desktop, process, wait};

/// What identifies a top-level window for as long as it exists: its
/// handle, with the process that owns it and its class, neither of which
/// changes while it lives, so a handle Windows gives another window once
/// this one is destroyed is not taken for it. Its title is no part of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct WindowIdentity {
    /// The window's handle.
    window: u64,
    /// The OS process id of the process that owns it.
    pid: u32,
    /// Its class name.
    class: String,
}

impl WindowIdentity {
    /// The identity `window` has now.
    fn of(window: HWND) -> Self {
        let mut pid = 0u32;
        // SAFETY: tolerates any handle, writing 0 for an invalid one.
        unsafe {
            GetWindowThreadProcessId(window, Some(&raw mut pid));
        }
        Self {
            window: window.0 as u64,
            pid,
            class: desktop::class_name(window),
        }
    }

    /// The window's handle.
    fn handle(&self) -> HWND {
        HWND(usize::try_from(self.window).unwrap_or(0) as *mut c_void)
    }
}

impl fmt::Display for WindowIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { window, pid, class } = self;
        write!(f, "window {window:#x} (process {pid}, class {class})")
    }
}

/// What the agent knows of the scenario being run.
#[derive(Debug, Default)]
enum State {
    /// No scenario is being watched.
    #[default]
    Idle,
    /// A scenario is running: its baseline, recorded on `connection`.
    Watching {
        /// The connection that recorded it.
        connection: u64,
        /// When it was recorded.
        since: Instant,
        /// Every top-level window there was when the scenario started.
        baseline: HashSet<WindowIdentity>,
        /// The windows, none of them in the baseline, that the harness opened
        /// in a process it did not launch, as it named them.
        named: HashSet<WindowIdentity>,
    },
    /// The shown windows not in its baseline that there were when a
    /// scenario's connection ended with the baseline still held.
    Abandoned(NewWindows),
}

/// The shown windows that were not there when a scenario started, by whose
/// they are. [`NewWindows::of`] puts each in one of the two.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct NewWindows {
    /// The scenario's, which may be closed.
    own: Vec<WindowIdentity>,
    /// Somebody else's, which are only reported.
    others: Vec<WindowIdentity>,
}

impl NewWindows {
    /// Those of `shown` that are not in `baseline`: the scenario's where
    /// `launched` says so of their process, or they are `named`.
    fn of(
        baseline: &HashSet<WindowIdentity>,
        named: &HashSet<WindowIdentity>,
        shown: Vec<WindowIdentity>,
        launched: impl Fn(u32) -> bool,
    ) -> Self {
        let new = shown
            .into_iter()
            .filter(|window| !baseline.contains(window));
        let (own, others) = new.partition(|window| named.contains(window) || launched(window.pid));
        Self { own, others }
    }

    /// Those of them still in `shown`.
    fn still_open(&self, shown: &[WindowIdentity]) -> Self {
        let open = |windows: &[WindowIdentity]| {
            let open = windows.iter().filter(|window| shown.contains(*window));
            open.cloned().collect()
        };
        Self {
            own: open(&self.own),
            others: open(&self.others),
        }
    }
}

/// The watch's state and its transitions, apart from the desktop, so they
/// can be tested with windows of a test's own making.
#[derive(Debug, Default)]
struct Watch {
    state: State,
}

impl Watch {
    /// Records `baseline` as the baseline of the scenario `connection`
    /// starts.
    fn record(&mut self, connection: u64, baseline: HashSet<WindowIdentity>) -> io::Result<()> {
        match &self.state {
            State::Idle => {
                self.state = State::Watching {
                    connection,
                    since: Instant::now(),
                    baseline,
                    named: HashSet::new(),
                };
                Ok(())
            }
            State::Watching { .. } => Err(io::Error::other(format!(
                "this connection ({connection}) cannot record its scenario's windows: {}",
                self.describe_watch()
            ))),
            State::Abandoned(_) => Err(io::Error::other(
                "the windows a scenario abandoned have not been closed yet (CloseAbandonedWindows)",
            )),
        }
    }

    /// Those of `shown` that were not there when the scenario `connection` is
    /// running started, `launched` saying which processes the agent launched.
    fn new_windows(
        &self,
        connection: u64,
        shown: Vec<WindowIdentity>,
        launched: impl Fn(u32) -> bool,
    ) -> io::Result<NewWindows> {
        match &self.state {
            State::Watching {
                connection: watched,
                baseline,
                named,
                ..
            } if *watched == connection => Ok(NewWindows::of(baseline, named, shown, launched)),
            State::Idle | State::Watching { .. } | State::Abandoned(_) => Err(nothing_recorded()),
        }
    }

    /// Takes `window` for one that the scenario `connection` is running opened,
    /// in a process the agent did not launch. One in the baseline is refused.
    fn name(&mut self, connection: u64, window: WindowIdentity) -> io::Result<()> {
        match &mut self.state {
            State::Watching {
                connection: watched,
                baseline,
                named,
                ..
            } if *watched == connection => {
                if baseline.contains(&window) {
                    return Err(io::Error::other(format!(
                        "{window} was open before the scenario started, so it is not the scenario's"
                    )));
                }
                named.insert(window);
                Ok(())
            }
            State::Idle | State::Watching { .. } | State::Abandoned(_) => Err(nothing_recorded()),
        }
    }

    /// Refuses `connection` the close of `window`, unless its process is one the
    /// agent launched, as `launched` says, or the harness named it on this
    /// connection ([`Self::name`]).
    fn may_close(
        &self,
        connection: u64,
        window: &WindowIdentity,
        launched: bool,
    ) -> io::Result<()> {
        let named = matches!(
            &self.state,
            State::Watching { connection: watched, named, .. }
                if *watched == connection && named.contains(window)
        );
        if launched || named {
            return Ok(());
        }
        Err(io::Error::other(format!(
            "{window} is not the scenario's: the agent did not launch its process, and the \
             harness did not name it as one it opened, so it was not closed"
        )))
    }

    /// Ends the watch of the scenario `connection` is running, every window
    /// it opened having gone.
    fn finish(&mut self, connection: u64) {
        if self.watched_by(connection) {
            self.state = State::Idle;
        }
    }

    /// The scenario being watched, as an error names it: the connection
    /// that recorded its baseline, still open, and how long ago it did.
    /// Which process holds that connection, and what it is doing, the
    /// agent does not know: it may be another run using this agent, or an
    /// earlier connection of the same run whose request the agent is still
    /// answering.
    fn describe_watch(&self) -> String {
        match &self.state {
            State::Watching {
                connection, since, ..
            } => format!(
                "connection {connection}, still open, recorded the windows of the scenario it \
                 runs {:?} ago, and its watch ends when that connection closes or its cleanup \
                 finds no window left",
                since.elapsed()
            ),
            State::Idle => "no scenario is being watched".to_owned(),
            State::Abandoned(left) => format!(
                "a scenario was abandoned with {} window(s) not yet closed",
                left.own.len()
            ),
        }
    }

    /// Whether `connection` is running the scenario being watched.
    fn watched_by(&self, connection: u64) -> bool {
        matches!(self.state, State::Watching { connection: watched, .. } if watched == connection)
    }

    /// `connection` has ended: when it still held its scenario's baseline,
    /// the scenario is abandoned with the windows of `shown` not in it,
    /// `launched` saying which processes the agent launched. Returns whether
    /// it was.
    fn connection_ended(
        &mut self,
        connection: u64,
        shown: impl FnOnce() -> Vec<WindowIdentity>,
        launched: impl Fn(u32) -> bool,
    ) -> bool {
        if !self.watched_by(connection) {
            return false;
        }
        let Ok(left) = self.new_windows(connection, shown(), launched) else {
            return false;
        };
        self.state = if left == NewWindows::default() {
            State::Idle
        } else {
            State::Abandoned(left)
        };
        true
    }

    /// The windows there were as a scenario was abandoned, none when none
    /// was, or `None` while a scenario is being watched for a connection
    /// still open.
    fn abandoned(&self) -> Option<NewWindows> {
        match &self.state {
            State::Idle => Some(NewWindows::default()),
            State::Watching { .. } => None,
            State::Abandoned(left) => Some(left.clone()),
        }
    }

    /// Forgets the abandoned scenario, every window it opened having gone.
    fn forget_abandoned(&mut self) {
        if matches!(self.state, State::Abandoned(_)) {
            self.state = State::Idle;
        }
    }
}

/// The error for a connection with no scenario's windows recorded.
fn nothing_recorded() -> io::Error {
    io::Error::other("this connection has recorded no windows (RecordWindows) to check against")
}

/// The agent's watch, shared by every connection.
static WATCH: Mutex<Watch> = Mutex::new(Watch { state: State::Idle });

/// Signalled whenever a watch ends, for [`close_abandoned`] waiting on a
/// connection that has not yet seen its test process go.
static WATCH_ENDED: Condvar = Condvar::new();

fn lock() -> MutexGuard<'static, Watch> {
    WATCH.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The identities of the shown top-level windows that may be new since a
/// scenario started.
fn shown() -> Vec<WindowIdentity> {
    openable(desktop::shown_top_level_windows(), desktop::shell_pid())
}

/// The identities of `windows` without the popups of the shell, whose process
/// is `shell`.
fn openable(windows: Vec<HWND>, shell: Option<u32>) -> Vec<WindowIdentity> {
    windows
        .into_iter()
        .filter(|&window| !desktop::is_shell_popup(window, shell))
        .map(WindowIdentity::of)
        .collect()
}

/// What a test is told of each of `windows`.
fn report(windows: &[WindowIdentity]) -> Vec<WindowInfo> {
    windows
        .iter()
        .map(|window| desktop::window_info(window.handle()))
        .collect()
}

/// Records every top-level window there is as the baseline of the scenario
/// `connection` starts, and returns how many there are.
///
/// # Errors
///
/// Returns an error while a scenario is being watched, or one abandoned
/// has not had its windows closed ([`close_abandoned`]).
pub(crate) fn record(connection: u64) -> io::Result<u32> {
    let baseline: HashSet<WindowIdentity> = desktop::all_top_level_windows()
        .into_iter()
        .map(WindowIdentity::of)
        .collect();
    let count = u32::try_from(baseline.len()).unwrap_or(u32::MAX);
    lock().record(connection, baseline)?;
    Ok(count)
}

/// Takes `window`, while it is still owned by process `pid` with class
/// `class`, for one the harness opened in a process it shares with the
/// machine's user, so that it is closed as the scenario's own, for the scenario
/// `connection` is running.
///
/// # Errors
///
/// Returns an error when `connection` recorded no baseline, or `window` is in
/// it or is no longer that window.
pub(crate) fn name(connection: u64, window: u64, pid: u32, class: &str) -> io::Result<()> {
    let identity = WindowIdentity {
        window,
        pid,
        class: class.to_owned(),
    };
    if WindowIdentity::of(identity.handle()) != identity {
        return Err(io::Error::other(format!("{identity} has gone")));
    }
    lock().name(connection, identity)
}

/// Closes `window`, owned by process `pid` with class `class`, as
/// [`desktop::close_window`] does, when it is the run's: its process is in the
/// job of a program the agent launched, or the harness named it on
/// `connection` ([`name`]). Every File Explorer folder window has the same
/// process and class, so nothing less tells the scenario's from the user's.
/// Returns the window, as it is then, when it has not gone.
///
/// # Errors
///
/// Returns an error when the window is not the run's.
pub(crate) fn close_window(
    connection: u64,
    window: u64,
    pid: u32,
    class: &str,
    timeout: Duration,
) -> io::Result<Option<WindowInfo>> {
    let identity = WindowIdentity {
        window,
        pid,
        class: class.to_owned(),
    };
    lock().may_close(connection, &identity, process::in_launched_job(pid))?;
    Ok(desktop::close_window(window, pid, class, timeout))
}

/// Waits up to `timeout`, on window events, for every shown window the
/// scenario `connection` is running has opened to be gone, and returns those
/// still shown, closing none, and then the new ones that are not the
/// scenario's, which are not waited for. The watch ends when none of the
/// scenario's is left; when some are, it is kept, so the scenario is abandoned
/// with them once its connection ends, and the next scenario's start closes
/// them.
///
/// # Errors
///
/// Returns an error when `connection` recorded no baseline.
pub(crate) fn wait_for_new_gone(
    connection: u64,
    timeout: Duration,
) -> io::Result<(Vec<WindowInfo>, Vec<WindowInfo>)> {
    let mut watch = lock();
    let new = || watch.new_windows(connection, shown(), process::in_launched_job);
    new()?;
    wait::until(|| new().is_ok_and(|new| new.own.is_empty()), timeout);
    let NewWindows { own, others } = new()?;
    if own.is_empty() {
        watch.finish(connection);
        WATCH_ENDED.notify_all();
    }
    Ok((report(&own), report(&others)))
}

/// The shown top-level windows that the scenario `connection` is running has
/// opened, which its cleanup requires gone.
///
/// # Errors
///
/// Returns an error when `connection` recorded no baseline.
pub(crate) fn opened(connection: u64) -> io::Result<Vec<HWND>> {
    let new = lock().new_windows(connection, shown(), process::in_launched_job)?;
    Ok(new.own.iter().map(WindowIdentity::handle).collect())
}

/// Called as `connection` ends: when it still holds its scenario's
/// baseline, the scenario is abandoned with the shown windows not in it.
pub(crate) fn connection_ended(connection: u64) {
    let mut watch = lock();
    if watch.connection_ended(connection, shown, process::in_launched_job) {
        tracing::warn!(
            connection,
            "a connection ended with its scenario's windows still watched; the next scenario's start closes what it left"
        );
        WATCH_ENDED.notify_all();
    }
}

/// Closes, by handle, the windows an abandoned scenario opened that are
/// still shown, and waits up to `timeout`, on window events, for them to
/// go. A scenario still being watched for another connection is first
/// waited for, up to `timeout`, to end: a test process killed while the
/// agent was answering one of its requests is seen to have gone only once
/// that answer is written. The abandoned scenario is forgotten once none of
/// its windows is shown.
///
/// # Errors
///
/// Returns an error when another connection's scenario is still being
/// watched after `timeout`, naming that connection and how long ago it
/// recorded its windows ([`Watch::describe_watch`]).
pub(crate) fn close_abandoned(connection: u64, timeout: Duration) -> io::Result<AbandonedWindows> {
    let (mut watch, _) = WATCH_ENDED
        .wait_timeout_while(lock(), timeout, |watch| watch.abandoned().is_none())
        .unwrap_or_else(PoisonError::into_inner);
    let left = watch.abandoned().ok_or_else(|| {
        io::Error::other(format!(
            "a scenario was still being watched {timeout:?} after this connection \
                 ({connection}) asked to close what an abandoned one left: {}",
            watch.describe_watch()
        ))
    })?;
    if left == NewWindows::default() {
        return Ok(AbandonedWindows::default());
    }
    // Closing by handle is safe here, unlike closing by title or image:
    // every window closed was, when the scenario's connection ended, either of
    // a process the agent launched or named by the harness as one it opened.
    // The owner's own windows, such as the Windows Terminal running the suite,
    // are neither, whenever they were opened. Each window's identity is
    // checked again just before its close, so a handle Windows has since given
    // another window is left alone.
    let open = left.still_open(&shown());
    let found = report(&open.own);
    let others = report(&open.others);
    for window in &open.own {
        if WindowIdentity::of(window.handle()) != *window {
            continue;
        }
        // SAFETY: PostMessageW carries no pointer and tolerates a window
        // that has since gone; its identity was checked just above.
        unsafe {
            let _ = PostMessageW(Some(window.handle()), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    let open = || left.still_open(&shown()).own;
    wait::until(|| open().is_empty(), timeout);
    let remaining = open();
    if remaining.is_empty() {
        watch.forget_abandoned();
    }
    Ok(AbandonedWindows {
        found,
        remaining: report(&remaining),
        others,
    })
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{WINDOW_EX_STYLE, WS_EX_NOACTIVATE};

    use super::*;
    use crate::test_window::TestWindow;

    /// A window of the test's own making, identified by `window` alone.
    fn window(window: u64) -> WindowIdentity {
        WindowIdentity {
            window,
            pid: 100,
            class: "Test".to_owned(),
        }
    }

    /// Which processes the agent launched: none, in a test that says no other.
    fn none(_: u32) -> bool {
        false
    }

    /// `watch`'s windows, of `shown`, new since `connection`'s scenario started.
    fn new(watch: &Watch, connection: u64, shown: &[WindowIdentity]) -> NewWindows {
        let new = watch.new_windows(connection, shown.to_vec(), none);
        new.expect("the connection's baseline")
    }

    /// A popup of the shell is not reported, though it is new since the
    /// baseline; a folder window, of the same process, is, and so is a popup of
    /// any other program. The windows are never shown.
    #[test]
    fn a_popup_of_the_shell_is_not_reported() {
        let popup = TestWindow::new(WS_EX_NOACTIVATE);
        let folder = TestWindow::new(WINDOW_EX_STYLE::default());
        let both = [popup.0, folder.0];
        let of_shell = openable(both.to_vec(), Some(std::process::id()));
        let of_another = openable(both.to_vec(), Some(0));
        let without_a_shell = openable(both.to_vec(), None);
        let both = both.map(WindowIdentity::of);
        assert_eq!(of_shell, both[1..]);
        assert_eq!(of_another, both);
        assert_eq!(without_a_shell, both);
    }

    /// Of the windows opened while a scenario runs, only those of a launched
    /// process and those the harness named are the scenario's, to be waited for,
    /// closed, and left to the next start. The user's own, such as a terminal, are
    /// reported and refused a close.
    #[test]
    fn a_window_the_user_opens_during_a_scenario_is_reported_and_never_closed() {
        let launched = WindowIdentity {
            pid: 200,
            ..window(2)
        };
        let (folder, terminal) = (window(3), window(4));
        let shown = vec![
            window(1),
            launched.clone(),
            folder.clone(),
            terminal.clone(),
        ];
        let is_launched = |pid| pid == 200;
        let mut watch = Watch::default();
        watch
            .record(1, std::iter::once(window(1)).collect())
            .expect("records");
        watch.name(1, folder.clone()).expect("opened since");
        let sorted = NewWindows {
            own: vec![launched.clone(), folder.clone()],
            others: vec![terminal.clone()],
        };
        let new = watch.new_windows(1, shown.clone(), is_launched);
        assert_eq!(new.expect("connection 1's"), sorted);
        assert!(watch.may_close(1, &launched, true).is_ok());
        assert!(watch.may_close(1, &folder, false).is_ok());
        assert!(watch.may_close(1, &terminal, false).is_err());
        assert!(
            watch.may_close(2, &folder, false).is_err(),
            "only connection 1's"
        );
        assert!(watch.connection_ended(1, || shown, is_launched));
        assert_eq!(watch.abandoned(), Some(sorted));
    }

    /// The harness cannot take a window that was open before for its own, nor
    /// name one before it has recorded those.
    #[test]
    fn a_window_open_before_the_scenario_cannot_be_named() {
        let mut watch = Watch::default();
        assert!(watch.name(1, window(2)).is_err(), "nothing recorded");
        watch
            .record(1, std::iter::once(window(1)).collect())
            .expect("records");
        assert!(watch.name(1, window(1)).is_err(), "open before");
        assert!(watch.name(2, window(2)).is_err(), "another's scenario");
        assert!(watch.may_close(1, &window(1), false).is_err());
    }

    #[test]
    fn a_window_opened_since_the_baseline_is_new_until_it_goes() {
        let mut watch = Watch::default();
        watch
            .record(1, [window(1), window(2)].into_iter().collect())
            .expect("records");
        let others = |shown: &[WindowIdentity]| new(&watch, 1, shown).others;
        assert_eq!(others(&[window(1), window(3), window(2)]), [window(3)]);
        // The same handle in another process is another window.
        let reused = WindowIdentity {
            pid: 200,
            ..window(2)
        };
        assert_eq!(others(&[window(1), reused.clone()]), [reused]);
        // A baseline window that has closed since is not asked about.
        assert_eq!(others(&[window(2)]), []);
        assert!(
            watch.new_windows(2, Vec::new(), none).is_err(),
            "only connection 1's"
        );
    }

    #[test]
    fn a_finished_watch_leaves_nothing_to_the_next_scenario() {
        let mut watch = Watch::default();
        watch.record(1, HashSet::new()).expect("records");
        watch.finish(1);
        assert!(
            !watch.connection_ended(1, Vec::new, none),
            "nothing to abandon"
        );
        assert_eq!(watch.abandoned(), Some(NewWindows::default()));
        watch
            .record(2, std::iter::once(window(1)).collect())
            .expect("the next scenario records");
    }

    #[test]
    fn an_abandoned_scenario_leaves_only_the_windows_it_opened() {
        let mut watch = Watch::default();
        watch
            .record(1, [window(1), window(2)].into_iter().collect())
            .expect("records");
        watch.name(1, window(3)).expect("opened since");
        assert_eq!(watch.abandoned(), None, "connection 1 is still running");
        assert!(watch.connection_ended(1, || vec![window(1), window(3)], none));
        assert!(
            watch.record(2, HashSet::new()).is_err(),
            "nothing is recorded before the abandoned windows are closed"
        );
        let left = watch.abandoned().expect("abandoned");
        assert_eq!(left.own, [window(3)]);
        // Window 4 opened after connection 1 ended, as the owner's own
        // would: it is never among the windows closed.
        let open = left.still_open(&[window(1), window(4), window(3)]);
        assert_eq!(open, left);
        watch.forget_abandoned();
        watch
            .record(2, std::iter::once(window(1)).collect())
            .expect("the next scenario records");
    }
}
