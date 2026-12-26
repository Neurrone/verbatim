//! Agent protocol v0.
//!
//! Newline-delimited compact JSON over TCP, framed with
//! [`verbatim_control::protocol::write_message`] and
//! [`verbatim_control::protocol::read_message`] — the same wire convention
//! the control plane uses, reused rather than reinvented. The envelope
//! style mirrors the control protocol too: every [`Request`](request::Request) carries a
//! client-chosen correlation id in a [`RequestEnvelope`], and every
//! [`Frame`] answering one echoes that id.
//!
//! This is a deliberately separate vocabulary from
//! [`verbatim_control::protocol`]: the agent's pids are raw OS process ids
//! for test process management (Notepad, `verbatim.exe` itself), not
//! [`verbatim_model::Pid`]s naming an *observed* application in the
//! accessibility domain the control plane speaks about. Keeping the two
//! protocols and their pid types apart avoids conflating "the process this
//! test is driving" with "the process Verbatim is watching".

mod diagnostics;
mod reply;
mod request;
mod window;

pub use diagnostics::{
    DiskQueue, MemoryLoad, ProcessDiagnostics, ProcessLoad, ProcessorLoad, RunnerLoad,
    RunningService, WaitChain, WaitNode, WaitNodeKind, WaitNodeStatus, WaitThread,
};
pub use reply::{
    EventOutcome, Frame, KillOutcome, KillReach, LaunchEnd, LaunchedProcessEnd, ProcessExit,
    ProcessInfo, ProcessState, ReplyPayload, SessionInfo,
};
pub use request::{Request, RequestEnvelope};
pub use window::{
    ForegroundInfo, ForegroundOutcome, MinimizeOutcome, SwitcherItem, TaskbarCommand,
    UiaRootAnswer, WindowCondition, WindowInfo,
};

/// The protocol version this vocabulary defines. Version 2 added
/// [`Request::ListFiles`](request::Request::ListFiles); version 3 added [`Request::ForegroundInfo`](request::Request::ForegroundInfo),
/// `Request::CloseWindows`, [`Request::WriteFile`](request::Request::WriteFile), and
/// `BringToForeground`'s title filter; version 4 added
/// [`Request::ReadFileChunk`](request::Request::ReadFileChunk); version 5 added [`Request::SendKeys`](request::Request::SendKeys);
/// version 6 added [`Request::TypeText`](request::Request::TypeText); version 7 added
/// [`Request::DeleteFile`](request::Request::DeleteFile); version 8 added [`Request::ListFolders`](request::Request::ListFolders) and
/// [`Request::DeleteFolder`](request::Request::DeleteFolder); version 9 removed killing by image name and
/// forcing a window to the foreground, and added the evidence waits
/// ([`Request::WaitForWindow`](request::Request::WaitForWindow), [`Request::WaitForExit`](request::Request::WaitForExit),
/// [`Request::WaitForFile`](request::Request::WaitForFile), [`Request::WaitForEvent`](request::Request::WaitForEvent)),
/// [`Request::SetForeground`](request::Request::SetForeground), [`Request::ChildProcesses`](request::Request::ChildProcesses),
/// [`Request::EndLaunched`](request::Request::EndLaunched), and [`Request::CreateEvent`](request::Request::CreateEvent); version 11
/// added `ignore_foreign_terminals` to [`Request::LaunchProcess`](request::Request::LaunchProcess) and
/// `ignored` to its answer, so the owner's own Windows Terminal is never
/// read by the Verbatim under test; version 12 answered
/// [`Request::MinimizeAll`](request::Request::MinimizeAll) with [`ReplyPayload::Minimized`], which tells
/// windows left restored from a desktop that did not take the foreground,
/// and added `hung` to [`WindowInfo`]; version 13 added
/// `withhold_foreground` to [`Request::LaunchProcess`](request::Request::LaunchProcess); version 14 added
/// `stdin_piped` to [`Request::LaunchProcess`](request::Request::LaunchProcess) and [`Request::WriteStdin`](request::Request::WriteStdin),
/// so a recording's ffmpeg is told to stop rather than killed; version 15
/// added [`Request::RecordWindows`](request::Request::RecordWindows), [`Request::WaitForNewWindowsGone`](request::Request::WaitForNewWindowsGone),
/// and [`Request::CloseAbandonedWindows`](request::Request::CloseAbandonedWindows), so a scenario's cleanup proves
/// it left no window open, whatever the window's title; version 16 added
/// [`Request::PressKey`](request::Request::PressKey) and [`Request::ReleaseKey`](request::Request::ReleaseKey), so a key such as
/// Control can be held while other keys are sent; version 17 added
/// [`Request::SendKeysPaced`](request::Request::SendKeysPaced) and [`Request::TypeTextPaced`](request::Request::TypeTextPaced), for the
/// measurement workloads' rate of key presses; version 18 listed owned
/// windows, such as a message box, in [`ForegroundInfo`] and judged them
/// in every condition, so a scenario's starting state sees one left
/// restored; version 19 added [`WindowInfo::no_activate`], so that check
/// passes over a window Windows never brings to the foreground; version 20
/// added [`Request::CloseWindow`](request::Request::CloseWindow), so a window whose title has changed,
/// such as a File Explorer window that has navigated, is closed by its
/// handle; version 21 refuses [`Request::CloseWindow`](request::Request::CloseWindow) for a window in
/// the connection's baseline ([`Request::RecordWindows`](request::Request::RecordWindows)), since every
/// File Explorer folder window shares one process and class, so a reused
/// handle could otherwise close the owner's own folder window; version 22
/// removed `WindowCondition::NotForeground` and `Request::ProcessStatus`,
/// which no client sent; version 23 added [`Request::RepeatKey`](request::Request::RepeatKey), for the
/// measurement of a caret key held with auto-repeat; version 24 launches
/// the agent's own executable for [`AGENT_SELF`], which the recordings'
/// desktop capture runs as; version 25 added [`WindowInfo::hidden`], so
/// a failure names a foreground window that is not yet shown; version 26
/// added [`Request::WaitChains`](request::Request::WaitChains), so a window that did not open in time is
/// reported with what its not-responding windows' threads wait on; version
/// 27 removed `Request::MisspeltWords`, which no client sent; version 28
/// added [`Request::ScreenReaderFlag`](request::Request::ScreenReaderFlag), [`Request::LocalClock`](request::Request::LocalClock),
/// [`Request::WaitForJobProcess`](request::Request::WaitForJobProcess), [`Request::EditCharacterPosition`](request::Request::EditCharacterPosition),
/// [`Request::UiaCharacterPosition`](request::Request::UiaCharacterPosition) and [`Request::SwitcherItem`](request::Request::SwitcherItem), for the
/// lifecycle, clock, recovery, review location and Alt+Tab scenarios;
/// version 29 replaced `Request::SwitcherItem` with
/// [`Request::SwitcherItems`](request::Request::SwitcherItems), so a scenario cycling the switcher's list
/// knows every item, and added [`Request::CloseProcessWindows`](request::Request::CloseProcessWindows), so
/// cleanup closes a launched program's windows by its process rather than
/// their titles, and [`Request::ProcessDiagnostics`](request::Request::ProcessDiagnostics), so a launched window
/// that does not appear is reported with its process's processor time,
/// modules and a minidump; version 30 added [`Request::EndLaunch`](request::Request::EndLaunch), so
/// cleanup ends a launch only through the agent's own handles; version 31
/// answers [`Request::SetForeground`](request::Request::SetForeground) with a [`ForegroundOutcome`], so a
/// window not brought forward is reported with the step that failed;
/// version 32 names the cause of every setup failure: the focused item's
/// `ListPosition`, [`Request::MinimizeAll`](request::Request::MinimizeAll)'s [`TaskbarCommand`] and
/// [`MinimizeOutcome`], the windows left open in
/// [`ReplyPayload::WindowsClosed`], and a wait for the ended processes in
/// [`Request::EndLaunched`](request::Request::EndLaunched); version 33 has [`Request::SwitcherItems`](request::Request::SwitcherItems)
/// wait, up to its timeout, for an item of the switcher's list to have the
/// focus, since the switcher's window is in front before its list exists;
/// version 34 added [`Request::WaitForLastShownLine`](request::Request::WaitForLastShownLine), so a terminal is
/// seen to show its prompt, read from the terminal itself; version 35
/// added [`Request::WaitForUiaAnswer`](request::Request::WaitForUiaAnswer), so a window still starting is seen
/// to answer UI Automation before it is brought forward; version 36 added
/// [`Request::RunnerLoad`](request::Request::RunnerLoad), so a failure records the machine's load, and
/// a time limit to [`Request::ProcessDiagnostics`](request::Request::ProcessDiagnostics), with how long its
/// reading took in [`ProcessDiagnostics::elapsed_us`]; version 37 added
/// [`RunnerLoad::services`], so a busy `svchost.exe` is named by the
/// services it runs; version 38 added [`Request::CaretOffset`](request::Request::CaretOffset) and
/// [`Request::FocusNamed`](request::Request::FocusNamed), on which a scenario file's steps end; version 39
/// added [`WindowInfo::root_owner`], so a dialog a scenario opened is known
/// as its application's; version 40 added [`Request::EndLaunchedProcess`](request::Request::EndLaunchedProcess),
/// so a window left open at cleanup has its process ended only when the
/// run started it; version 41 added [`Request::CloseEmptyUntitledTabs`](request::Request::CloseEmptyUntitledTabs),
/// so cleanup closes an empty Notepad tab as a tab; version 42 added
/// [`WindowCondition::ForegroundImage`], so a scenario of the reader's own
/// windows sends its input only once one of them is in front; version 43
/// added [`Request::KillProcess`](request::Request::KillProcess)'s [`KillReach`], so the harness ends a
/// recorded run's guardian alone and lets its recording process finish;
/// version 44 replaced
/// `WindowCondition::Absent` with [`WindowCondition::NoneTitledExactly`], so
/// a Notepad tab that gained the `*` of unsaved changes is seen to have
/// changed; version 45 gave every length of time in microseconds, so
/// the harness keeps one time format; version 46 replaced
/// `ignore_foreign_terminals` with [`Request::LaunchVerbatim`](request::Request::LaunchVerbatim), which also
/// holds the scenario's windows, and added [`Request::NvdaRunning`](request::Request::NvdaRunning), so a
/// Verbatim run is refused beside NVDA; version 47 ends
/// [`Request::CaretOffset`](request::Request::CaretOffset) at once on a focus with no text pattern or a
/// text whose process ended, gives the element's facts with every wait on
/// an element that ends unmet, and ends [`Request::WaitForEvent`](request::Request::WaitForEvent) on
/// [`EventOutcome::JobProcessFailed`]; version 48 reads a focused
/// classic edit's caret for [`Request::CaretOffset`](request::Request::CaretOffset) by the edit's own
/// messages; version 49 added [`Request::CrashProcess`](request::Request::CrashProcess), so a scenario
/// crashes one of Verbatim's readers while it runs; version 50 added
/// [`Request::ReadCounter`](request::Request::ReadCounter) and [`Request::AppendFile`](request::Request::AppendFile), with
/// which the harness marks its steps in a recording; version 51 added
/// [`Request::SuspendProcess`](request::Request::SuspendProcess), so a scenario holds a reader
/// that hears nothing before it crashes it; version 52 removed
/// `Request::FocusedElement`, `Request::CloseWindows` and the `unsaved`
/// condition of [`WindowCondition::Foreground`], which no client sent; version 53
/// added [`Request::ResumeProcess`](request::Request::ResumeProcess), so a program a scenario
/// holds still goes on; version 54 added
/// [`Request::WaitForOtherContents`](request::Request::WaitForOtherContents), so a step waits for
/// a setting to be in the settings file. A test run
/// against an older agent is refused at `Hello` instead of losing its
/// connection mid-run, or running without the exclusion.
pub const AGENT_PROTOCOL_VERSION: u32 = 54;

/// How long the agent gives the taskbar to handle its Minimize All command
/// ([`Request::MinimizeAll`](request::Request::MinimizeAll)).
pub const TASKBAR_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The longest [`Request::MinimizeAll`](request::Request::MinimizeAll) with `timeout` can take on the
/// agent's side: the taskbar's command, then the wait for every window to
/// be minimized and the wait for the desktop to take the foreground, each
/// up to `timeout`; a client reads the reply with a timeout derived from
/// it, so the reply always arrives.
#[must_use]
pub fn minimize_all_limit(timeout: std::time::Duration) -> std::time::Duration {
    TASKBAR_LIMIT.saturating_add(timeout.saturating_mul(2))
}

/// The command of a [`Request::LaunchProcess`](request::Request::LaunchProcess) that names the agent's own
/// executable, wherever it was deployed: the recordings launch
/// `verbatim-agent capture-desktop` with it (`crate::capture`).
pub const AGENT_SELF: &str = "<verbatim-agent>";

/// The environment variable that names, to the Verbatim under test, the
/// processes it ignores entirely ([`Request::LaunchVerbatim`](request::Request::LaunchVerbatim)): their pids, separated by commas. The same
/// name as `verbatim_process::held::IGNORE_PIDS_ENV`, which this crate
/// does not depend on.
pub const IGNORE_PIDS_ENV: &str = "VERBATIM_IGNORE_PIDS";

/// The default TCP port the agent listens on.
///
/// Deliberately not a port in the 47000s: on a real development machine, a
/// whole band around 47600 (47600, 47601, 47650, 47712, 47800, 47900 all
/// tried) refused every bind attempt with "address already in use", while
/// nothing owned any of those ports per `Get-NetTCPConnection` and none of
/// them appear in `netsh interface ipv4/ipv6 show excludedportrange` — an
/// invisible reservation, almost certainly security software, that
/// standard tooling cannot see or explain. Since this protocol's whole
/// purpose is talking to unpredictable machines and CI runners,
/// picking a default outside that band (44001, empirically clear on the
/// same machine) is cheaper than debugging invisible port policy on every
/// machine this ever runs on. Override with `--port` when even this one is
/// unavailable.
pub const DEFAULT_PORT: u16 = 44001;

#[cfg(test)]
mod tests;
