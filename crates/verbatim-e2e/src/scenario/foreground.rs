//! A window brought to the front and kept there, and what is in front when it is
//! not.

use std::io;
use std::time::Duration;

use verbatim_agent::protocol::{
    ForegroundInfo, ForegroundOutcome, NewWindow, WindowCondition, WindowInfo,
};

use super::cleanup::Closing;
use super::launch_evidence::LaunchEvidence;
use super::{
    LAUNCHED_PROCESS_FILE_STEM, Launched, RUNNER_LOAD_FILE_STEM, ScenarioRun,
    WAIT_CHAINS_FILE_NAME, WINDOW_TIMEOUT,
};
use crate::agent_client::{AgentClient, Launched as AgentLaunch};

/// How the window that a launch opens is known from the others.
#[derive(Clone, Copy, Debug)]
enum Opens<'a> {
    /// By its title, which holds this text and no other window's does, such as
    /// one with the harness's mark.
    Titled(&'a str),
    /// By its not having been there before, where the user can have one with the
    /// same title.
    New(&'a NewWindow),
}

impl Opens<'_> {
    /// What its title is, or holds.
    fn title(&self) -> &str {
        match self {
            Self::Titled(title) => title,
            Self::New(new) => &new.title,
        }
    }

    /// Holds once it is shown.
    fn shown(&self) -> WindowCondition {
        match self {
            Self::Titled(title) => WindowCondition::Present {
                title_contains: (*title).to_owned(),
            },
            Self::New(new) => WindowCondition::New((*new).clone()),
        }
    }

    /// It among `windows`. A cloaked window is not shown: the Settings app keeps
    /// its closed window so, and shows it again when opened.
    fn among<'w>(&self, windows: &'w [WindowInfo]) -> Option<&'w WindowInfo> {
        windows.iter().find(|window| match self {
            Self::Titled(title) => !window.cloaked && window.title.contains(title),
            Self::New(new) => new.is(window),
        })
    }

    /// Whether `front`, which has its title, is it, having opened as window
    /// `opened`.
    const fn is(&self, front: &WindowInfo, opened: u64) -> bool {
        match self {
            Self::Titled(_) => true,
            Self::New(_) => front.window == opened,
        }
    }
}

impl ScenarioRun {
    /// Records `launch` for cleanup, its window titled with `title` and
    /// closed as `closing` says, waits for that window,
    /// opened minimized and inactive, to appear, restores it and sets it as
    /// the foreground, injecting nothing, and waits for it to take the
    /// foreground ([`ScenarioRun::launch`]); with `ready`, only once
    /// that file exists ([`Launch::ready`](super::starting::Launch::ready)).
    pub(super) fn bring_forward(
        &mut self,
        launch: AgentLaunch,
        title: &str,
        closing: Closing,
        ready: Option<&str>,
    ) -> io::Result<WindowInfo> {
        self.bring_forward_once(launch, title, closing, ready, None)
    }

    /// [`ScenarioRun::bring_forward`], for `new`, a window known by its not
    /// having been there before, closed by its handle.
    pub(super) fn bring_new_forward(
        &mut self,
        launch: AgentLaunch,
        new: &NewWindow,
    ) -> io::Result<WindowInfo> {
        self.bring_opened_forward(launch, Opens::New(new), Closing::ByHandle, None, None)
    }

    /// [`ScenarioRun::bring_forward`], and with `settled`, only once the shell
    /// in the window has titled it ([`Launch::settled`](super::starting::Launch::settled)).
    pub(super) fn bring_forward_once(
        &mut self,
        launch: AgentLaunch,
        title: &str,
        closing: Closing,
        ready: Option<&str>,
        settled: Option<&str>,
    ) -> io::Result<WindowInfo> {
        self.bring_opened_forward(launch, Opens::Titled(title), closing, ready, settled)
    }

    fn bring_opened_forward(
        &mut self,
        launch: AgentLaunch,
        opens: Opens<'_>,
        closing: Closing,
        ready: Option<&str>,
        settled: Option<&str>,
    ) -> io::Result<WindowInfo> {
        let title = opens.title();
        self.launched.push(Launched {
            pid: launch.pid,
            title: Some(title.to_owned()),
            window: None,
            owners: Vec::new(),
            closing,
            document: None,
            also_exit: Vec::new(),
        });
        let (present, desktop) = self.agent.wait_for_window(opens.shown(), WINDOW_TIMEOUT)?;
        let Some(window) = opens.among(&desktop.windows).filter(|_| present) else {
            let evidence =
                LaunchEvidence::record(&mut self.agent, &self.run_dir, &desktop, None, launch.pid);
            self.launch_evidence.push(evidence.clone());
            return Err(WindowWaitFailure::error(
                format!(
                    "no {}window titled {title:?} opened within {WINDOW_TIMEOUT:?}: {}",
                    if matches!(opens, Opens::New(_)) {
                        "new "
                    } else {
                        ""
                    },
                    describe_foreground(&desktop)
                ),
                evidence,
            ));
        };
        // A window of a process it shares with the machine's user is the
        // scenario's only as this names it, and only then may be closed.
        if closing == Closing::ByHandle {
            self.agent.name_window(window)?;
        }
        if let Some(launched) = self.launched.last_mut() {
            launched.window = Some(window.clone());
        }
        if let Some(ready) = ready
            && !self.agent.wait_for_file(ready, WINDOW_TIMEOUT)?
        {
            let message = format!(
                "{ready} was not written within {WINDOW_TIMEOUT:?}, so the window titled {title:?} was not brought forward"
            );
            let desktop = match self.agent.foreground_info() {
                Ok(desktop) => desktop,
                Err(error) => {
                    return Err(io::Error::other(format!(
                        "{message}; the desktop could not be read to record the launch: {error}"
                    )));
                }
            };
            let evidence = LaunchEvidence::record(
                &mut self.agent,
                &self.run_dir,
                &desktop,
                Some(window.window),
                launch.pid,
            );
            self.launch_evidence.push(evidence.clone());
            return Err(WindowWaitFailure::error(message, evidence));
        }
        // A shell that titles its tab shows "<title> settling", which comes
        // after the console host's "Administrator: " prefix on an elevated
        // runner, and on `settled` its title: the window comes forward with
        // no prefix to announce.
        if let Some(settled) = settled {
            self.await_titled_exactly(&format!("{title} settling"))?;
            self.agent.write_file(settled, b"")?;
            self.await_titled_exactly(title)?;
        }
        let outcome = self.agent.set_foreground(window.window, false)?;
        if !outcome.in_front() {
            return Err(io::Error::other(format!(
                "the window titled {title:?} could not be brought to the foreground: {}",
                not_brought_forward(&mut self.agent, outcome)
            )));
        }
        let opened = window.window;
        self.require_in_front(opens, launch, opened)
    }

    /// Waits for a window titled exactly `title`.
    fn await_titled_exactly(&mut self, title: &str) -> io::Result<()> {
        let (titled, desktop) = self.agent.wait_for_window(
            WindowCondition::TitledExactly {
                title: title.to_owned(),
            },
            WINDOW_TIMEOUT,
        )?;
        if titled {
            return Ok(());
        }
        Err(io::Error::other(format!(
            "no window was titled exactly {title:?} within {WINDOW_TIMEOUT:?}: {}",
            describe_foreground(&desktop)
        )))
    }

    /// Every visible, titled top-level window, owned, minimized, and
    /// cloaked ones included.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn top_level_windows(&mut self) -> io::Result<Vec<WindowInfo>> {
        Ok(self.agent.foreground_info()?.windows)
    }

    /// Brings the window titled with `marker`, one the scenario opened and
    /// another window has since taken the foreground from, to the
    /// foreground as clicking its taskbar button does, and waits on window
    /// events until it is in front: a user switching back to it.
    ///
    /// # Errors
    ///
    /// Returns an error if a request fails, no window is titled with
    /// `marker`, or it does not take the foreground in time.
    pub fn bring_window_forward(&mut self, marker: &str) -> io::Result<()> {
        self.show_in_front(marker, false)
    }

    /// Minimizes the window whose title contains `marker` and restores it once
    /// the window then in front has given a control of its own the focus, to
    /// be in front as at [`Self::bring_window_forward`]: a user switching away
    /// from it and back. The focus waited for next is then one it took since.
    ///
    /// The taskbar's Minimize All is not used where a window is to come back:
    /// it answers before Explorer has minimized, so a window restored at once
    /// after it was minimized a second time and the taskbar took the focus
    /// (2026-12-25).
    ///
    /// # Errors
    ///
    /// As [`Self::bring_window_forward`].
    pub(crate) fn switch_away_and_back(&mut self, marker: &str) -> io::Result<()> {
        self.show_in_front(marker, true)
    }

    fn show_in_front(&mut self, marker: &str, from_minimized: bool) -> io::Result<()> {
        let marker = marker.to_owned();
        let desktop = self.agent.foreground_info()?;
        let window = desktop
            .windows
            .iter()
            .find(|window| window.title.contains(&marker))
            .ok_or_else(|| {
                io::Error::other(format!(
                    "no window is titled {marker:?}: {}",
                    describe_foreground(&desktop)
                ))
            })?;
        let outcome = self.agent.set_foreground(window.window, from_minimized)?;
        if !outcome.in_front() {
            return Err(io::Error::other(format!(
                "the window {:?} could not be brought to the foreground: {}",
                window.title,
                not_brought_forward(&mut self.agent, outcome)
            )));
        }
        self.wait_for(
            WindowCondition::Foreground {
                title_contains: marker.clone(),
            },
            WINDOW_TIMEOUT,
            &format!("{marker} to be in front"),
        )
    }

    /// Waits for the window that `opens` tells of, which `launch` opened as
    /// window `opened`, to take the foreground, and records the process
    /// that owns it.
    fn require_in_front(
        &mut self,
        opens: Opens<'_>,
        launch: AgentLaunch,
        opened: u64,
    ) -> io::Result<WindowInfo> {
        let title = opens.title();
        let (met, desktop) = self.agent.wait_for_window(
            WindowCondition::Foreground {
                title_contains: title.to_owned(),
            },
            WINDOW_TIMEOUT,
        )?;
        let is = |front: &WindowInfo| met && opens.is(front, opened);
        let Some(window) = desktop.foreground.clone().filter(is) else {
            let evidence = LaunchEvidence::record(
                &mut self.agent,
                &self.run_dir,
                &desktop,
                Some(opened),
                launch.pid,
            );
            self.launch_evidence.push(evidence.clone());
            return Err(WindowWaitFailure::error(
                format!(
                    "the window titled {title:?} did not take the foreground within {WINDOW_TIMEOUT:?}{}: {}",
                    if launch.foreground_allowed {
                        ""
                    } else {
                        " (Windows did not let the agent allow its launch to take the foreground)"
                    },
                    describe_foreground(&desktop)
                ),
                evidence,
            ));
        };
        if let Some(launched) = self
            .launched
            .iter_mut()
            .find(|launched| launched.pid == launch.pid)
            && !launched.owners.contains(&window.pid)
        {
            launched.owners.push(window.pid);
        }
        Ok(window)
    }

    /// Waits up to `timeout`, on window events, for `condition`, failing
    /// with the desktop's state and `what` when it does not hold.
    pub(super) fn wait_for(
        &mut self,
        condition: WindowCondition,
        timeout: Duration,
        what: &str,
    ) -> io::Result<()> {
        let (met, desktop) = self.agent.wait_for_window(condition, timeout)?;
        if met {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "waited {timeout:?} for {what}: {}",
                describe_foreground(&desktop)
            )))
        }
    }

    /// Waits, on window events, until a window titled with
    /// `title_contains` is in the foreground, and returns it.
    ///
    /// # Errors
    ///
    /// Returns an error, with the foreground report, if it is not in front
    /// within `timeout`.
    pub fn wait_for_window_in_front(
        &mut self,
        title_contains: &str,
        timeout: Duration,
    ) -> io::Result<WindowInfo> {
        let (met, desktop) = self.agent.wait_for_window(
            WindowCondition::Foreground {
                title_contains: title_contains.to_owned(),
            },
            timeout,
        )?;
        desktop.foreground.clone().filter(|_| met).ok_or_else(|| {
            io::Error::other(format!(
                "waited {timeout:?} for the window titled {title_contains:?} to take the foreground: {}",
                describe_foreground(&desktop)
            ))
        })
    }

    /// One line describing the foreground window and the visible windows,
    /// for failure messages and the run's artifacts.
    pub fn foreground_report(&mut self) -> String {
        foreground_report(&mut self.agent)
    }
}

/// The foreground window and the visible windows, as
/// [`ScenarioRun::foreground_report`] gives them.
pub(super) fn foreground_report(agent: &mut AgentClient) -> String {
    match agent.foreground_info() {
        Ok(info) => describe_foreground(&info),
        Err(error) => format!("the foreground could not be read: {error}"),
    }
}

/// `window`'s title, class, process id, and program, whether Windows judges
/// it not responding, and whether it can never be activated, for a report.
pub(super) fn describe_window(window: &WindowInfo) -> String {
    let hung = if window.hung { ", not responding" } else { "" };
    let no_activate = if window.no_activate {
        ", no-activate"
    } else {
        ""
    };
    format!(
        "{:?} (class {}, pid {}, {}{hung}{no_activate})",
        window.title, window.class, window.pid, window.image
    )
}

/// Each of `windows` as [`describe_window`] gives it, separated by
/// semicolons.
pub(super) fn describe_windows(windows: &[WindowInfo]) -> String {
    windows
        .iter()
        .map(describe_window)
        .collect::<Vec<_>>()
        .join("; ")
}

/// Waits for the window titled with `marker` that the start's launch `pid`,
/// the last of `opened`, opens minimized and inactive, records its owner,
/// and, once the file `ready` is written when there is one, restores it,
/// sets it as the foreground and waits for it to take the foreground.
pub(super) fn bring_launched_forward(
    agent: &mut AgentClient,
    run_dir: &str,
    marker: &str,
    pid: u32,
    ready: Option<&str>,
    opened: &mut [Launched],
) -> io::Result<()> {
    let (present, desktop) = agent.wait_for_window(
        WindowCondition::Present {
            title_contains: marker.to_owned(),
        },
        WINDOW_TIMEOUT,
    )?;
    let Some(window) = desktop
        .windows
        .iter()
        .find(|window| present && window.title.contains(marker))
    else {
        let evidence = LaunchEvidence::record(agent, run_dir, &desktop, None, pid);
        return Err(WindowWaitFailure::error(
            format!(
                "no window titled {marker:?} opened within {WINDOW_TIMEOUT:?}: {}",
                describe_foreground(&desktop)
            ),
            evidence,
        ));
    };
    // Its owner, recorded once the window is present, so that a window that
    // never comes forward is still closed by its own path, Notepad's
    // ([`end_notepad`]) or its owner's.
    if let Some(launched) = opened.last_mut() {
        launched.owners.push(window.pid);
    }
    if let Some(ready) = ready
        && !agent.wait_for_file(ready, WINDOW_TIMEOUT)?
    {
        return Err(io::Error::other(format!(
            "{ready} was not written within {WINDOW_TIMEOUT:?}, so the window titled {marker:?} was not brought forward"
        )));
    }
    let outcome = agent.set_foreground(window.window, false)?;
    if !outcome.in_front() {
        return Err(io::Error::other(format!(
            "the window {:?} could not be brought to the foreground: {}",
            window.title,
            not_brought_forward(agent, outcome)
        )));
    }
    let shown = window.window;
    let (met, desktop) = agent.wait_for_window(
        WindowCondition::Foreground {
            title_contains: marker.to_owned(),
        },
        WINDOW_TIMEOUT,
    )?;
    if !met || desktop.foreground.is_none() {
        let evidence = LaunchEvidence::record(agent, run_dir, &desktop, Some(shown), pid);
        return Err(WindowWaitFailure::error(
            format!(
                "the window titled {marker:?} did not take the foreground within {WINDOW_TIMEOUT:?}: {}",
                describe_foreground(&desktop)
            ),
            evidence,
        ));
    }
    Ok(())
}

/// The dialogs among `windows` that `window` has open, the innermost first,
/// as Windows lists them.
pub(super) fn dialogs_of<'a>(
    window: &'a WindowInfo,
    windows: &'a [WindowInfo],
) -> impl Iterator<Item = &'a WindowInfo> {
    windows
        .iter()
        .filter(|other| other.root_owner == window.window && other.window != window.window)
}

/// A launch whose window did not open or take the foreground in time, with
/// what was recorded of it ([`LaunchEvidence`]): the error such a launch
/// returns, so the runner can write the evidence to the scenario's
/// artifacts ([`launch_evidence_of`](super::launch_evidence::launch_evidence_of)) even when no [`ScenarioRun`] was made.
#[derive(Debug)]
pub(super) struct WindowWaitFailure {
    pub(super) message: String,
    pub(super) evidence: LaunchEvidence,
}

impl WindowWaitFailure {
    /// `message` with `evidence` summed up, as an I/O error.
    fn error(message: String, evidence: LaunchEvidence) -> io::Error {
        io::Error::other(Self { message, evidence })
    }
}

impl std::fmt::Display for WindowWaitFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let pid = self.evidence.pid;
        let dump = if self.evidence.dump.is_some() {
            format!(" and {LAUNCHED_PROCESS_FILE_STEM}-{pid}.dmp")
        } else {
            String::new()
        };
        write!(
            formatter,
            "{}\n{}; see {WAIT_CHAINS_FILE_NAME}, {LAUNCHED_PROCESS_FILE_STEM}-{pid}.txt{dump} in the scenario's artifacts\n{}; see {RUNNER_LOAD_FILE_STEM}-{LAUNCHED_PROCESS_FILE_STEM}-{pid}.txt",
            self.message, self.evidence.summary, self.evidence.load_summary,
        )?;
        if !self.evidence.chains.is_empty() {
            write!(
                formatter,
                "\nwait chains:\n{}",
                self.evidence.chains.join("\n")
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for WindowWaitFailure {}

/// Why a window was not brought forward, from `outcome`, the step that
/// failed, and the desktop as it stands after the attempt, read from
/// `agent`, rather than as it stood before it.
pub(super) fn not_brought_forward(agent: &mut AgentClient, outcome: ForegroundOutcome) -> String {
    let after = match agent.foreground_info() {
        Ok(desktop) => describe_foreground(&desktop),
        Err(error) => format!("the desktop could not be read: {error}"),
    };
    format!("{}; after the attempt, {after}", outcome.describe())
}

/// `info` as one line: the foreground window, then the visible windows.
pub(super) fn describe_foreground(info: &ForegroundInfo) -> String {
    let describe = |window: &WindowInfo| {
        format!(
            "{:?} ({} pid {}, class {}{}{}{}{}{})",
            window.title,
            window.image,
            window.pid,
            window.class,
            if window.hidden { ", hidden" } else { "" },
            if window.cloaked { ", cloaked" } else { "" },
            if window.minimized { ", minimized" } else { "" },
            if window.hung { ", not responding" } else { "" },
            if window.no_activate {
                ", no-activate"
            } else {
                ""
            }
        )
    };
    let foreground = info
        .foreground
        .as_ref()
        .map_or_else(|| "none".to_owned(), describe);
    let windows: Vec<String> = info.windows.iter().map(describe).collect();
    format!(
        "foreground window {foreground}; visible windows: {}",
        windows.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::tests::window;

    /// A dialog the user has open is not the one the scenario opens, before it
    /// opens or after, though their titles are one; nor is another window whose
    /// title holds that title, as a browser's page about it has.
    #[test]
    fn a_dialog_the_user_has_open_is_not_the_scenarios() {
        let dialog = |handle, title: &str, class: &str| WindowInfo {
            window: handle,
            class: class.to_owned(),
            ..window(title, "explorer.exe", 1)
        };
        let new = NewWindow {
            title: "File Explorer Options".to_owned(),
            class: "#32770".to_owned(),
            before: vec![1],
        };
        let opens = Opens::New(&new);
        let mut shown = vec![
            dialog(1, &new.title, &new.class),
            dialog(2, "File Explorer Options - Page", &new.class),
            dialog(3, &new.title, "CabinetWClass"),
        ];
        assert_eq!(opens.among(&shown), None);
        shown.push(dialog(4, &new.title, &new.class));
        let opened = opens.among(&shown).map(|window| window.window);
        assert_eq!(opened, Some(4));
        assert!(opens.is(&shown[3], 4) && !opens.is(&shown[0], 4));
    }

    #[test]
    fn a_windows_dialogs_are_those_it_owns_and_not_itself() {
        let owned = |handle, root_owner| WindowInfo {
            window: handle,
            root_owner,
            ..window("a", "Notepad.exe", 1)
        };
        let windows = [owned(4, 1), owned(3, 1), owned(1, 1), owned(2, 2)];
        let dialogs = dialogs_of(&windows[2], &windows).map(|dialog| dialog.window);
        assert_eq!(dialogs.collect::<Vec<_>>(), [4, 3]);
    }

    /// A console window the console host has made but not yet shown, its
    /// thread waiting on the Desktop Window Manager, can hold the foreground
    /// while no shown window has its title; the report says it is hidden
    /// and not responding, so it does not read as a window that opened.
    #[test]
    fn a_hidden_foreground_window_not_responding_is_described_so() {
        let mut console = window("verbatim-e2e-console-flood", "powershell.exe", 14224);
        console.class = "ConsoleWindowClass".to_owned();
        console.minimized = false;
        console.hidden = true;
        console.hung = true;
        let desktop = ForegroundInfo {
            foreground: Some(console),
            windows: vec![window("Untitled - Notepad", "Notepad.exe", 11016)],
        };
        assert_eq!(
            describe_foreground(&desktop),
            "foreground window \"verbatim-e2e-console-flood\" (powershell.exe pid 14224, class ConsoleWindowClass, hidden, not responding); visible windows: \"Untitled - Notepad\" (Notepad.exe pid 11016, class Class, minimized)"
        );
    }
}
