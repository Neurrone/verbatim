//! The end of a scenario: each window and launch it opened closed, and the
//! desktop proved left as it was.

use std::io;
use std::time::Duration;

use verbatim_agent::protocol::{LaunchEnd, LaunchedProcessEnd, ProcessState, WindowInfo};
use verbatim_control::protocol::Request;

use super::documents::close_notepad_tabs;
use super::foreground::{
    describe_foreground, describe_window, describe_windows, foreground_report,
};
use super::starting::settings_prelaunch;
use super::{
    CLOSE_TIMEOUT, DOCUMENT_MARKER, Launched, NOTEPAD_CLASS, QUIT_TIMEOUT, Reader, Scenario,
    VerbatimState,
};
use crate::agent_client::AgentClient;

/// How cleanup closes the windows of one launch ([`Scenario::clean_up`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Closing {
    /// Every window of each process that owned one, by its process
    /// (`Request::CloseProcessWindows`), whatever their titles: the
    /// scenario started the program, which had no window open before, so
    /// every window of it is the scenario's, and its owners must exit.
    ByOwner,
    /// The window it opened, by its handle, whatever its title has become:
    /// a window a process shared with windows that are not the scenario's
    /// owns, such as a File Explorer window, which File Explorer retitles
    /// as it navigates or when its folder is deleted, or a second window of
    /// the harness's running Windows Terminal.
    ByHandle,
    /// The window titled with its title: the Settings app's window, the one
    /// window closed by title. Its process, `ApplicationFrameHost.exe`,
    /// frames every packaged app's windows, so its windows are not all the
    /// scenario's, and the window may be the Settings app's cloaked frame
    /// from before the scenario, which Windows shows again when Settings
    /// opens, so it is in the scenario's starting windows, which the agent
    /// never closes by handle.
    ByTitle,
    /// Windows 11 Notepad's harness tabs, closed as tabs, which only their
    /// titles tell apart, so Notepad does not keep them for its next
    /// session; its owners must exit ([`end_notepad`]).
    NotepadTabs,
}

impl Closing {
    /// Whether the processes that owned the windows must exit once they
    /// close.
    fn owners_exit(self) -> bool {
        matches!(self, Self::ByOwner | Self::NotepadTabs)
    }

    /// How a launch whose owner exits when `owner_exits` closes: by its
    /// owners when the scenario started the program, by its window's
    /// handle when a shared process owns it.
    pub(super) fn launched(owner_exits: bool) -> Self {
        if owner_exits {
            Self::ByOwner
        } else {
            Self::ByHandle
        }
    }
}

impl Scenario {
    /// [`Scenario::foreground_report`] for the record taken after cleanup,
    /// with a suspended Settings app named apart rather than among the
    /// visible windows: a `SystemSettings.exe` whose every window is
    /// cloaked ([`settings_prelaunch`]). The cloaked frame of
    /// `ApplicationFrameHost.exe` that hosts it stays listed.
    pub fn cleanup_report(&mut self) -> String {
        let mut info = match self.agent.foreground_info() {
            Ok(info) => info,
            Err(error) => return format!("the foreground could not be read: {error}"),
        };
        let prelaunch = settings_prelaunch(&info.windows);
        if prelaunch.is_empty() {
            return describe_foreground(&info);
        }
        let (prelaunched, shown): (Vec<WindowInfo>, Vec<WindowInfo>) = info
            .windows
            .into_iter()
            .partition(|window| prelaunch.contains(&window.pid));
        info.windows = shown;
        let named: Vec<String> = prelaunched
            .iter()
            .map(|window| format!("pid {} ({:?}, cloaked)", window.pid, window.title))
            .collect();
        format!(
            "{}; the Settings app suspended with every window cloaked, Windows' prelaunch or a \
             Settings left suspended by this or an earlier scenario, no window a scenario \
             left: {}",
            describe_foreground(&info),
            named.join(", ")
        )
    }

    /// Closes what the scenario opened, last opened first, as each launch's
    /// [`Closing`] says: every window of a program the scenario started by
    /// its owning process, a window a shared process owns by its handle (a
    /// File Explorer window before its folder is deleted), a Notepad
    /// harness tab as a tab, and the Settings app's window by its title;
    /// waiting for them to go and, when the scenario started the program,
    /// for the processes that owned them to exit (a Notepad that holds
    /// other tabs is ended as [`end_notepad`] says); then for the
    /// process it launched to exit, ending it through the agent's own
    /// handle when it still runs ([`end_launch`]); anything
    /// launched without a window of its own with its job, through the
    /// agent's handle; then the harness documents, folders, and files.
    /// Last, it checks that every window shown now that was not open when
    /// the scenario started has gone, whatever its title has become,
    /// waiting for them on window events up to the close timeout, and
    /// closes each still open ([`close_left_window`]). Returns everything
    /// that could not be closed or deleted, and each window left open, each
    /// a failure.
    pub fn clean_up(&mut self) -> Vec<String> {
        self.cleaned_up = true;
        let mut problems = self.release_held_keys();
        self.started
            .extend(self.launched.iter().flat_map(|launched| {
                std::iter::once(launched.pid).chain(launched.owners.iter().copied())
            }));
        for launched in std::mem::take(&mut self.launched).into_iter().rev() {
            problems.extend(close_launch(&mut self.agent, &launched));
        }
        for folder in std::mem::take(&mut self.folders) {
            if let Err(error) = self.agent.delete_folder(&folder) {
                problems.push(format!(
                    "could not delete the harness folder {folder}: {error}"
                ));
            }
        }
        for file in std::mem::take(&mut self.files) {
            if let Err(error) = self.agent.delete_file(&file) {
                problems.push(format!("could not delete the harness file {file}: {error}"));
            }
        }
        // The closing steps close the scenario's own windows; this proves
        // nothing was left. A window left open is reported, and closed.
        match self.agent.wait_for_new_windows_gone(CLOSE_TIMEOUT) {
            Ok(remaining) => {
                for window in &remaining {
                    let closed = close_left_window(&mut self.agent, window);
                    problems.push(format!(
                        "a window that was not open when the scenario started was still open \
                         {CLOSE_TIMEOUT:?} after the scenario's closing steps: {}; {closed}",
                        describe_window(window)
                    ));
                }
                // Once more, so the agent ends its watch when none is left,
                // and what still is is named.
                if !remaining.is_empty() {
                    match self.agent.wait_for_new_windows_gone(Duration::ZERO) {
                        // Notepad's, left open on purpose, were named above.
                        Ok(left) => problems.extend(left.iter().filter(|window| window.class != NOTEPAD_CLASS).map(|window| {
                            format!(
                                "a window the scenario left was still open after it was closed: {}",
                                describe_window(window)
                            )
                        })),
                        Err(error) => problems.push(format!(
                            "could not check that the windows the scenario left have closed: {error}"
                        )),
                    }
                }
            }
            Err(error) => problems.push(format!(
                "could not check that the scenario left no window open: {error}"
            )),
        }
        problems
    }
}

/// Closes `window`, which a scenario left open, by its handle, and when it
/// does not close, ends its process when the run started it, which is in
/// the job of a program the agent launched; a process the run did not
/// start, such as the owner's own Notepad or the desktop's `explorer.exe`,
/// is left running. A Notepad window is left open: closed, Notepad keeps
/// its harness tabs for its next session, so Notepad closes only by its
/// own path ([`close_launch`]). Returns what became of it, for its report.
fn close_left_window(agent: &mut AgentClient, window: &WindowInfo) -> String {
    let pid = window.pid;
    if window.class == NOTEPAD_CLASS {
        return "it was left open, since Notepad closes only by its own path".to_owned();
    }
    match agent.close_window(window, CLOSE_TIMEOUT) {
        Ok(None) => "it was closed".to_owned(),
        Ok(Some(_)) => match agent.end_launched_process(pid, CLOSE_TIMEOUT) {
            Ok(LaunchedProcessEnd::Exited | LaunchedProcessEnd::Ended) => format!(
                "it did not close within {CLOSE_TIMEOUT:?}, so its process {pid}, which the run started, was ended"
            ),
            Ok(LaunchedProcessEnd::StillRunning) => format!(
                "it did not close within {CLOSE_TIMEOUT:?}, and its process {pid}, which the run started, did not exit within {CLOSE_TIMEOUT:?} of being ended"
            ),
            Ok(LaunchedProcessEnd::NotLaunched) => format!(
                "it did not close within {CLOSE_TIMEOUT:?}, and its process {pid} was left running: the run did not start it"
            ),
            Err(error) => format!(
                "it did not close within {CLOSE_TIMEOUT:?}, and its process {pid} could not be ended: {error}"
            ),
        },
        Err(error) => format!("it could not be closed: {error}"),
    }
}

/// Closes one launched application, as [`Scenario::clean_up`] says.
pub(super) fn close_launch(agent: &mut AgentClient, launched: &Launched) -> Vec<String> {
    let mut problems = Vec::new();
    if let Some(title) = &launched.title {
        // Whether every harness tab closed, so that Notepad's remaining
        // windows hold none and may be closed ([`end_notepad`]).
        let mut tabs_closed = false;
        match launched.closing {
            Closing::NotepadTabs => {
                // Every harness tab, the scenario's and any Notepad
                // restored from an earlier run's session, so Notepad can
                // exit. Never its window while a harness tab is open:
                // Notepad keeps the tabs of a window that closes for its
                // next session.
                match close_notepad_tabs(agent, DOCUMENT_MARKER) {
                    Ok(()) => tabs_closed = true,
                    Err(error) => problems.push(error.to_string()),
                }
            }
            Closing::ByOwner => {
                // Each process that owned a window: the owners recorded
                // as the window took the foreground, and the window's
                // own when it opened but did not.
                let mut pids = launched.owners.clone();
                if let Some(window) = &launched.window
                    && !pids.contains(&window.pid)
                {
                    pids.push(window.pid);
                }
                for pid in pids {
                    match agent.close_process_windows(pid, CLOSE_TIMEOUT) {
                        Ok(remaining) => problems.extend(not_closed(
                            &format!("the window(s) of process {pid}, which owned the window titled {title:?},"),
                            &remaining,
                        )),
                        Err(error) => problems.push(format!(
                            "could not close the windows of process {pid}, which owned the window titled {title:?}: {error}"
                        )),
                    }
                }
            }
            Closing::ByHandle => {
                // A window that never opened has nothing to close; its
                // launch is ended below if it still runs.
                if let Some(window) = &launched.window {
                    match agent.close_window(window, CLOSE_TIMEOUT) {
                        Ok(None) => {}
                        Ok(Some(left)) => problems.push(format!(
                            "the window {} did not close within {CLOSE_TIMEOUT:?}",
                            describe_window(&left)
                        )),
                        Err(error) => problems.push(format!(
                            "could not close {}: {error}",
                            describe_window(window)
                        )),
                    }
                }
            }
            Closing::ByTitle => match agent.close_windows(title, CLOSE_TIMEOUT) {
                Ok(remaining) => problems.extend(not_closed(
                    &format!("the window(s) titled {title:?}"),
                    &remaining,
                )),
                Err(error) => problems.push(format!("could not close {title:?}: {error}")),
            },
        }
        match after_closing(launched, tabs_closed) {
            AfterClosing::LeaveNotepad(why) => {
                let left = leave_notepad(agent, launched.pid, title, why);
                let running = left.is_some();
                problems.extend(left);
                if running || why == Left::TabOpen {
                    // The document is kept while Notepad may hold its tab,
                    // so that the tab Notepad restores opens without a
                    // "Cannot find the file" dialog, and a later run closes
                    // it as a tab.
                    return problems;
                }
            }
            AfterClosing::EndOwnersAndLaunch => {
                let (ending, document) = end_owners_and_launch(agent, launched, title);
                problems.extend(ending);
                if document == HarnessDocument::Keep {
                    // As above: a Notepad that was ended, or left running,
                    // may hold the harness tab in its session.
                    return problems;
                }
            }
        }
    } else {
        // Its job, with everything in it: a launcher that started the
        // program as its child and exited, as NVDA's `nvda_slave.exe`
        // does, has the program in its job, so the job is waited on, not
        // the launcher alone.
        problems.extend(end_launch(
            agent,
            launched.pid,
            "launched with no window of its own",
        ));
    }
    if let Some(document) = &launched.document
        && let Err(error) = agent.delete_file(document)
    {
        problems.push(format!(
            "could not delete the harness document {document}: {error}"
        ));
    }
    problems
}

/// Once the windows of `launched`, titled `title`, have closed: waits for
/// each process that owned one to exit, or ends Notepad by its own path
/// ([`end_notepad`]), and then ends the launch with its job
/// ([`end_launch`]). Returns each failure, and whether the harness
/// document is deleted or kept for Notepad's session.
fn end_owners_and_launch(
    agent: &mut AgentClient,
    launched: &Launched,
    title: &str,
) -> (Vec<String>, HarnessDocument) {
    let mut problems = Vec::new();
    let mut document = HarnessDocument::Delete;
    let owners: &[u32] = if launched.closing.owners_exit() {
        &launched.owners
    } else {
        &[]
    };
    for &owner in owners.iter().chain(&launched.also_exit) {
        if launched.closing == Closing::NotepadTabs {
            let (ending, kept) = end_notepad(agent, owner, title);
            problems.extend(ending);
            if kept == HarnessDocument::Keep {
                document = HarnessDocument::Keep;
            }
            continue;
        }
        match agent.wait_for_exit(owner, CLOSE_TIMEOUT) {
            Ok(ProcessState::Exited { .. }) => {}
            Ok(ProcessState::Running) => problems.push(format!(
                "process {owner}, which owned or ran in the window titled {title:?}, did not exit within {CLOSE_TIMEOUT:?} of the window closing"
            )),
            Err(error) => problems.push(format!(
                "could not wait for process {owner} to exit: {error}"
            )),
        }
    }
    let launch = format!("launched to open the window titled {title:?}");
    problems.extend(end_launch(agent, launched.pid, &launch));
    (problems, document)
}

/// Whether a launch's harness document is deleted at its cleanup, or kept
/// while a Notepad session may hold its tab, so that the tab Notepad
/// restores opens without a "Cannot find the file" dialog and a later run
/// closes it as a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HarnessDocument {
    Delete,
    Keep,
}

impl HarnessDocument {
    /// After Notepad's own path came to `end` ([`end_notepad`]): deleted
    /// only when Notepad exited by itself, since one that was ended, or
    /// left running, or not known to have exited because the request
    /// failed, may have saved the harness tab in its session.
    fn after_notepad(end: &io::Result<LaunchedProcessEnd>) -> Self {
        if matches!(end, Ok(LaunchedProcessEnd::Exited)) {
            Self::Delete
        } else {
            Self::Keep
        }
    }
}

/// Waits for process `pid`, `launch` (as "launched to open the window
/// titled ..." says), and everything in its job, to exit once its windows
/// have closed, for up to the close timeout, even when it owned the window
/// and was waited for already, since what it started can outlive it by a
/// moment, as the console host a console program is given
/// does, so a job judged at once after its program exited was ended in
/// clean runs; and when any of them still runs, ends the job through the
/// agent's own handles, as [`AgentClient::end_launched`] ends a launch an
/// earlier run left, and
/// reports that, so a run that had to end something fails; a launch the
/// agent no longer holds has exited, and its pid, which may name another
/// process by then, is never opened. A launch that handed its window to
/// another process and exited, as `explorer.exe` and a second
/// `WindowsTerminal.exe` do, has exited long before, so a clean run waits
/// for nothing here. The job holds only the launch and what it started,
/// never a shared process such as the desktop's `explorer.exe`, so
/// nothing else is ended. Returns each failure.
fn end_launch(agent: &mut AgentClient, pid: u32, launch: &str) -> Vec<String> {
    match agent.end_launch(pid, CLOSE_TIMEOUT, CLOSE_TIMEOUT) {
        Ok(LaunchEnd::Exited) => Vec::new(),
        Ok(LaunchEnd::Ended) => vec![format!(
            "process {pid}, {launch}, or a process it started, was still running after {CLOSE_TIMEOUT:?}, so it was ended with everything it started"
        )],
        Ok(LaunchEnd::StillRunning) => vec![format!(
            "process {pid}, {launch}, or a process it started, did not exit after being ended"
        )],
        Err(error) => vec![format!("could not end process {pid}, {launch}: {error}")],
    }
}

/// What follows once the windows of a launch with a title have been
/// closed ([`after_closing`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AfterClosing {
    /// Each owner exits, Notepad by its own path ([`end_notepad`]), and
    /// then the launch ends with its job ([`end_launch`]).
    EndOwnersAndLaunch,
    /// Notepad is left running, since it may hold a harness tab
    /// ([`leave_notepad`]).
    LeaveNotepad(Left),
}

/// Why Notepad was left running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Left {
    /// A harness tab did not close.
    TabOpen,
    /// Its window never opened, so its process is not known.
    OwnerUnknown,
}

/// What follows once the windows of `launched` have been closed, its
/// harness tabs closed when `tabs_closed`. Notepad is ended only by
/// [`end_notepad`], once its harness tabs have closed and its process is
/// known, never with its launch's job.
fn after_closing(launched: &Launched, tabs_closed: bool) -> AfterClosing {
    match (launched.closing, tabs_closed, launched.owners.is_empty()) {
        (Closing::NotepadTabs, false, _) => AfterClosing::LeaveNotepad(Left::TabOpen),
        (Closing::NotepadTabs, true, true) => AfterClosing::LeaveNotepad(Left::OwnerUnknown),
        _ => AfterClosing::EndOwnersAndLaunch,
    }
}

/// Waits for the Notepad launch `pid`, opened for the window titled
/// `title`, and everything in its job to exit, and leaves them running
/// when they do not, for `why`. Returns the failure that names what was
/// left, when anything was.
fn leave_notepad(agent: &mut AgentClient, pid: u32, title: &str, why: Left) -> Option<String> {
    let why = match why {
        Left::TabOpen => "a harness tab did not close",
        Left::OwnerUnknown => "its window never opened, so its process is not known",
    };
    agent.wait_for_job_empty(pid, CLOSE_TIMEOUT).err().map(|running| {
        format!(
            "Notepad, launched as process {pid} for the window titled {title:?}, was left running with its harness document, since {why}; a later run closes its harness tab as a tab: {running}"
        )
    })
}

/// Ends Windows 11 Notepad process `owner` once the harness tabs of its
/// window titled `title` have closed. Notepad
/// exits by itself when no tab is left; a tab that is not the
/// harness's, such as one it restored from its previous session, keeps
/// it running, which its remaining Notepad windows show. Each of their
/// empty Untitled tabs, with no file and no text, is closed as a tab
/// first, since a window closed by its handle saves even an empty tab in
/// Notepad's session (Claude, 2026-12-08). The windows are then closed by
/// handle, so Notepad saves its session with the harness tabs already
/// gone, and it is waited for. Only if it still runs is it ended, which
/// is reported, and the harness document is then kept: ended before
/// saving its session, Notepad restores the harness tab in the next run.
/// Unsaved text in a window it closes is kept by Notepad's session;
/// ending it loses it. The agent closes by handle only windows that were
/// not open when the scenario started, and ends the process only when the
/// run started it ([`AgentClient::end_launched_process`]): a launch can
/// hand its window to the owner's own Notepad, which is left running.
/// Returns each step's failure, and whether the harness document is
/// deleted or kept ([`HarnessDocument::after_notepad`]).
fn end_notepad(agent: &mut AgentClient, owner: u32, title: &str) -> (Vec<String>, HarnessDocument) {
    let mut problems = Vec::new();
    let windows: Vec<WindowInfo> = match agent.foreground_info() {
        Ok(info) => info
            .windows
            .into_iter()
            .filter(|window| window.pid == owner && window.class == NOTEPAD_CLASS)
            .collect(),
        Err(error) => {
            problems.push(format!(
                "could not find the windows of Notepad process {owner}: {error}"
            ));
            return (problems, HarnessDocument::Keep);
        }
    };
    for window in &windows {
        if let Err(error) = agent.close_empty_untitled_tabs(window, CLOSE_TIMEOUT) {
            problems.push(format!(
                "could not close the empty Untitled tabs of {}, so its window is closed with them: {error}",
                describe_window(window)
            ));
        }
        match agent.close_window(window, CLOSE_TIMEOUT) {
            Ok(None) => {}
            Ok(Some(left)) => problems.push(format!(
                "Notepad's window {} did not close within {CLOSE_TIMEOUT:?}",
                describe_window(&left)
            )),
            Err(error) => problems.push(format!(
                "could not close {}: {error}",
                describe_window(window)
            )),
        }
    }
    match agent.wait_for_exit(owner, CLOSE_TIMEOUT) {
        Ok(ProcessState::Exited { .. }) => return (problems, HarnessDocument::Delete),
        Ok(ProcessState::Running) => {}
        Err(error) => {
            problems.push(format!(
                "could not wait for process {owner} to exit: {error}"
            ));
            return (problems, HarnessDocument::Keep);
        }
    }
    let end = agent.end_launched_process(owner, CLOSE_TIMEOUT);
    let ending = match &end {
        Ok(LaunchedProcessEnd::Exited) => return (problems, HarnessDocument::Delete),
        Ok(LaunchedProcessEnd::Ended) => format!(
            "Notepad, process {owner}, which owned the window titled {title:?}, was ended: it was still running {CLOSE_TIMEOUT:?} after its harness tabs and its {} remaining Notepad window(s) were closed, so its session may hold a harness tab: {}",
            windows.len(),
            foreground_report(agent)
        ),
        Ok(LaunchedProcessEnd::StillRunning) => format!(
            "Notepad, process {owner}, which owned the window titled {title:?}, did not exit within {CLOSE_TIMEOUT:?} of being ended: {}",
            foreground_report(agent)
        ),
        Ok(LaunchedProcessEnd::NotLaunched) => format!(
            "Notepad, process {owner}, which owned the window titled {title:?}, was still running {CLOSE_TIMEOUT:?} after its harness tabs and its {} remaining Notepad window(s) were closed, and was left running: the run did not start it: {}",
            windows.len(),
            foreground_report(agent)
        ),
        Err(error) => format!("could not end Notepad, process {owner}: {error}"),
    };
    problems.push(ending);
    (problems, HarnessDocument::after_notepad(&end))
}

impl Drop for Scenario {
    /// A scenario dropped without its cleanup having run, which happens
    /// only when the run panicked before reaching it: Verbatim is asked to
    /// quit, or, with no connection to ask or when it does not exit, ended
    /// by its process id, and what the scenario opened is closed. Anything that will not close is printed; the run has
    /// already failed.
    fn drop(&mut self) {
        if let Reader::Verbatim(run) = &mut self.reader
            && matches!(
                run.state,
                VerbatimState::Connected(_) | VerbatimState::Unconnected
            )
        {
            let pid = run.pid;
            let exited = match std::mem::replace(&mut run.state, VerbatimState::Quit) {
                VerbatimState::Connected(mut control) => {
                    let _ = control.send(Request::Quit);
                    matches!(
                        self.agent.wait_for_exit(pid, QUIT_TIMEOUT),
                        Ok(ProcessState::Exited { .. })
                    )
                }
                VerbatimState::Unconnected | VerbatimState::Quit | VerbatimState::Exited { .. } => {
                    false
                }
            };
            if !exited {
                for problem in self.end_by_pid() {
                    eprintln!("cleanup after a failed run: {problem}");
                }
            }
        }
        if !self.cleaned_up {
            for problem in self.clean_up() {
                eprintln!("cleanup after a failed run: {problem}");
            }
        }
    }
}

/// That `what`, windows asked to close, did not close, naming each of
/// `remaining`, those still shown when the wait ended; `None` when none is.
fn not_closed(what: &str, remaining: &[WindowInfo]) -> Option<String> {
    (!remaining.is_empty()).then(|| {
        format!(
            "{what} did not close within {CLOSE_TIMEOUT:?}: {}",
            describe_windows(remaining)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notepad(owners: Vec<u32>) -> Launched {
        Launched {
            pid: 100,
            title: Some("verbatim-e2e-notepad_caret-x".to_owned()),
            window: None,
            owners,
            closing: Closing::NotepadTabs,
            document: Some(r"C:\stage\verbatim-e2e-notepad_caret-x.txt".to_owned()),
            also_exit: Vec::new(),
        }
    }

    #[test]
    fn the_harness_document_is_deleted_only_after_notepad_exited_by_itself() {
        let after = |end| HarnessDocument::after_notepad(&end);
        assert_eq!(
            after(Ok(LaunchedProcessEnd::Exited)),
            HarnessDocument::Delete
        );
        assert_eq!(after(Ok(LaunchedProcessEnd::Ended)), HarnessDocument::Keep);
        assert_eq!(
            after(Ok(LaunchedProcessEnd::StillRunning)),
            HarnessDocument::Keep
        );
        assert_eq!(
            after(Ok(LaunchedProcessEnd::NotLaunched)),
            HarnessDocument::Keep
        );
        assert_eq!(
            after(Err(io::Error::other("refused"))),
            HarnessDocument::Keep
        );
    }

    #[test]
    fn notepad_is_ended_by_its_own_path_only_once_its_tabs_closed_and_its_owner_is_known() {
        assert_eq!(
            after_closing(&notepad(vec![200]), true),
            AfterClosing::EndOwnersAndLaunch
        );
        assert_eq!(
            after_closing(&notepad(vec![200]), false),
            AfterClosing::LeaveNotepad(Left::TabOpen)
        );
        assert_eq!(
            after_closing(&notepad(Vec::new()), true),
            AfterClosing::LeaveNotepad(Left::OwnerUnknown)
        );
        assert_eq!(
            after_closing(&notepad(Vec::new()), false),
            AfterClosing::LeaveNotepad(Left::TabOpen)
        );
    }

    #[test]
    fn a_launch_that_is_not_notepad_is_ended_with_its_job_whatever_its_owners() {
        let mockapp = Launched {
            closing: Closing::ByOwner,
            document: None,
            ..notepad(Vec::new())
        };
        assert_eq!(
            after_closing(&mockapp, false),
            AfterClosing::EndOwnersAndLaunch
        );
    }
}
