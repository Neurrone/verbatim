//! The desktop a run starts from: a suspended Settings app closed, and every
//! window minimized.

use verbatim_agent::protocol::{ForegroundInfo, MinimizeOutcome, TaskbarCommand, WindowInfo};

use crate::scenario::DESKTOP_CLASS;
use crate::scenario::foreground::describe_foreground;

/// Why the start of a scenario, every window minimized and the desktop in
/// front ([`AgentClient::minimize_all`](crate::agent_client::AgentClient::minimize_all)), did not happen: windows left
/// restored, with what became of the taskbar's command, a desktop that did
/// not take the foreground, naming the step that failed and the window
/// that kept it, or, once both held, a shown window other than the desktop
/// that is not minimized and can be activated, naming it. That last is a
/// window Show Desktop does not minimize, such as a message box or another
/// owned window, which takes the foreground whenever the window in front
/// closes. A window with `WS_EX_NOACTIVATE` never does, so it passes, as
/// Windows 11's Widgets board's window does when Windows shows it on its
/// own. `None` when every check held.
pub(in crate::scenario) fn minimize_failure(
    taskbar: &TaskbarCommand,
    outcome: MinimizeOutcome,
    desktop: &ForegroundInfo,
) -> Option<String> {
    if let MinimizeOutcome::NotMinimized { .. } = outcome {
        return Some(format!(
            "{}; {}: {}",
            outcome.describe(),
            taskbar.describe(),
            describe_foreground(desktop)
        ));
    }
    if outcome != MinimizeOutcome::DesktopInFront {
        let holder = desktop.foreground.as_ref().map_or_else(
            || "no window".to_owned(),
            |window| {
                format!(
                    "{:?} of {} (pid {})",
                    window.title, window.image, window.pid
                )
            },
        );
        return Some(format!(
            "{}; {holder} kept it: {}",
            outcome.describe(),
            describe_foreground(desktop)
        ));
    }
    let restored: Vec<String> = desktop
        .windows
        .iter()
        .filter(|window| {
            !window.cloaked
                && !window.minimized
                && !window.no_activate
                && window.class != DESKTOP_CLASS
        })
        .map(|window| {
            format!(
                "{:?} of {} (pid {}, class {})",
                window.title, window.image, window.pid, window.class
            )
        })
        .collect();
    if !restored.is_empty() {
        return Some(format!(
            "a window other than the desktop is still shown and not minimized, so it would take \
             the foreground when a window in front closes: {}",
            restored.join(", ")
        ));
    }
    None
}

/// The processes among `windows` that are a suspended Settings app: a
/// `SystemSettings.exe` whose every window listed is cloaked. Windows
/// starts the app ahead of use and keeps it suspended with its window
/// cloaked, and keeps a Settings a scenario opened so once its window
/// closes, so it is Windows' prelaunch or a Settings left suspended by this
/// or an earlier scenario, and no window a scenario left.
/// Which it is cannot be
/// told: a scenario
/// opens Settings through `explorer.exe`, and the window it waits for is
/// the frame host's, so no `SystemSettings.exe` is among the processes it
/// records as started.
pub(in crate::scenario) fn settings_prelaunch(windows: &[WindowInfo]) -> Vec<u32> {
    let mut pids: Vec<u32> = windows
        .iter()
        .filter(|window| window.image.eq_ignore_ascii_case("SystemSettings.exe"))
        .map(|window| window.pid)
        .collect();
    pids.sort_unstable();
    pids.dedup();
    pids.retain(|&pid| {
        windows
            .iter()
            .filter(|window| window.pid == pid)
            .all(|window| window.cloaked)
    });
    pids
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::tests::window;

    /// Only a `SystemSettings.exe` with every window cloaked is taken for a
    /// suspended Settings app; the frame host's cloaked frame is not.
    #[test]
    fn only_a_settings_app_with_every_window_cloaked_is_taken_as_suspended() {
        let cloaked = |pid| WindowInfo {
            cloaked: true,
            ..window("Settings", "SystemSettings.exe", pid)
        };
        let windows = [
            cloaked(10),
            cloaked(11),
            cloaked(12),
            window("Settings", "SystemSettings.exe", 12),
            window("Settings", "SystemSettings.exe", 13),
            WindowInfo {
                cloaked: true,
                ..window("Settings", "ApplicationFrameHost.exe", 14)
            },
        ];
        assert_eq!(settings_prelaunch(&windows), [10, 11]);
    }

    #[test]
    fn a_desktop_that_did_not_take_the_foreground_names_the_window_that_kept_it() {
        let desktop = ForegroundInfo {
            foreground: Some(window("phase 6", "WindowsTerminal.exe", 29864)),
            windows: Vec::new(),
        };
        let refused = MinimizeOutcome::Refused {
            limit_us: 15_000_000,
        };
        let failure =
            minimize_failure(&TaskbarCommand::Handled, refused, &desktop).expect("a failure");
        assert_eq!(
            failure,
            "every window was minimized, but SetForegroundWindow refused the desktop's window, and the desktop did not take the foreground within 15000.0 ms; \"phase 6\" of WindowsTerminal.exe (pid 29864) kept it: foreground window \"phase 6\" (WindowsTerminal.exe pid 29864, class Class, minimized); visible windows: "
        );
        assert_eq!(
            minimize_failure(
                &TaskbarCommand::Handled,
                MinimizeOutcome::NotMinimized {
                    limit_us: 15_000_000
                },
                &desktop
            )
            .expect("a failure"),
            "not every window was minimized within 15000.0 ms; the taskbar handled its Minimize All command: foreground window \"phase 6\" (WindowsTerminal.exe pid 29864, class Class, minimized); visible windows: "
        );
        assert_eq!(
            minimize_failure(
                &TaskbarCommand::Handled,
                MinimizeOutcome::DesktopInFront,
                &desktop
            ),
            None
        );
    }

    /// A message box Show Desktop cannot minimize, as the paging-file one
    /// GitHub's runner image shows at logon, fails the start, named; the
    /// desktop, windows that are minimized or cloaked, and a window Windows
    /// never activates, as the Widgets board's, do not.
    #[test]
    fn a_shown_window_left_restored_besides_the_desktop_fails_the_start_naming_it() {
        let mut desktop_window = window("Program Manager", "explorer.exe", 7644);
        desktop_window.class = DESKTOP_CLASS.to_owned();
        desktop_window.minimized = false;
        let mut cloaked = window("Settings", "ApplicationFrameHost.exe", 4100);
        cloaked.minimized = false;
        cloaked.cloaked = true;
        let mut message_box = window("System Properties", "SystemPropertiesPerformance.exe", 7692);
        message_box.class = "#32770".to_owned();
        message_box.minimized = false;
        let terminal = window("verbatim-agent.exe", "WindowsTerminal.exe", 5564);
        let mut widgets = window("Widgets", "msedgewebview2.exe", 13720);
        widgets.class = "Chrome_WidgetWin_1".to_owned();
        widgets.minimized = false;
        widgets.no_activate = true;
        let mut desktop = ForegroundInfo {
            foreground: Some(desktop_window.clone()),
            windows: vec![terminal, cloaked, widgets, desktop_window, message_box],
        };
        assert_eq!(
            minimize_failure(
                &TaskbarCommand::Handled,
                MinimizeOutcome::DesktopInFront,
                &desktop
            ),
            Some(
                "a window other than the desktop is still shown and not minimized, so it would \
                 take the foreground when a window in front closes: \"System Properties\" of \
                 SystemPropertiesPerformance.exe (pid 7692, class #32770)"
                    .to_owned()
            )
        );
        desktop.windows.pop();
        assert_eq!(
            minimize_failure(
                &TaskbarCommand::Handled,
                MinimizeOutcome::DesktopInFront,
                &desktop
            ),
            None
        );
    }
}
