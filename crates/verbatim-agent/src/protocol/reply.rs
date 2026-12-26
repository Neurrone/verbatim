//! What the agent answers, and how a launch, a kill and an exit ended.

use serde::{Deserialize, Serialize};

use super::diagnostics::{ProcessDiagnostics, RunnerLoad, WaitChain};
use super::window::{
    ForegroundInfo, ForegroundOutcome, MinimizeOutcome, SwitcherItem, TaskbarCommand,
    UiaRootAnswer, WindowInfo,
};

/// One server-to-client frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Frame {
    /// Successful answer to a request.
    Reply {
        /// The request id this answers.
        to: u64,
        /// The payload.
        payload: ReplyPayload,
    },
    /// Failed answer to a request.
    Error {
        /// The request id this answers.
        to: u64,
        /// Human-readable reason.
        message: String,
    },
}

/// Payload of a [`Frame::Reply`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ReplyPayload {
    /// Answer to [`Request::Hello`]: the version the agent will speak.
    Hello {
        /// Agreed protocol version.
        protocol_version: u32,
    },
    /// Answer to [`Request::LaunchProcess`](super::request::Request::LaunchProcess).
    Launched {
        /// The spawned process's OS pid.
        pid: u32,
        /// Whether Windows let the agent allow the process to take the
        /// foreground with its first window, as a program a user starts
        /// may (`AllowSetForegroundWindow`). It does when the agent may set
        /// the foreground itself, such as when it injected the last input.
        foreground_allowed: bool,
        /// The pids named to Verbatim as ones to ignore
        /// ([`Request::LaunchVerbatim`](super::request::Request::LaunchVerbatim)),
        /// empty for any other launch.
        #[serde(default)]
        ignored: Vec<u32>,
    },
    /// Answer to [`Request::WriteStdin`]: the text was written.
    StdinWritten,
    /// Answer to [`Request::KillProcess`](super::request::Request::KillProcess).
    Killed(KillOutcome),
    /// Answer to [`Request::EndLaunch`](super::request::Request::EndLaunch).
    LaunchEnd(LaunchEnd),
    /// Answer to [`Request::EndLaunchedProcess`](super::request::Request::EndLaunchedProcess).
    LaunchedProcessEnd(LaunchedProcessEnd),
    /// Answer to [`Request::EndLaunched`]: how many launched processes were
    /// still running and were ended.
    EndedLaunched {
        /// Count of processes ended.
        ended: u32,
    },
    /// Answer to [`Request::ChildProcesses`](super::request::Request::ChildProcesses).
    Processes {
        /// The processes, in the order Windows lists them.
        processes: Vec<ProcessInfo>,
    },
    /// Answer to [`Request::MinimizeAll`]: what became of the taskbar's
    /// command, the desktop in front or the step that failed, and the
    /// desktop as it was when the waits ended.
    Minimized {
        /// What became of the taskbar's Minimize All command.
        taskbar: TaskbarCommand,
        /// The desktop in front, or the step that failed.
        outcome: MinimizeOutcome,
        /// The foreground window and the visible windows.
        desktop: ForegroundInfo,
    },
    /// Answer to [`Request::WaitForWindow`]: whether the condition held when
    /// the wait ended, and the desktop as it was then.
    WindowState {
        /// Whether the condition held.
        met: bool,
        /// The foreground window and the visible windows.
        desktop: ForegroundInfo,
    },
    /// Answer to [`Request::WaitForFile`]: whether the file exists.
    FileExists {
        /// Whether the file existed when the wait ended.
        exists: bool,
    },
    /// Answer to [`Request::WaitForOtherContents`](super::request::Request::WaitForOtherContents): the file's
    /// contents when the wait ended, those given where it ran out.
    ContentsNow {
        /// The contents, base64 encoded, or none for no file.
        data_base64: Option<String>,
    },
    /// Answer to [`Request::CreateEvent`](super::request::Request::CreateEvent).
    EventCreated,
    /// Answer to [`Request::FocusByAutomationId`](super::request::Request::FocusByAutomationId).
    Children {
        /// How many children the focused element has.
        count: u32,
    },
    /// Answer to [`Request::KeyToggled`](super::request::Request::KeyToggled).
    KeyToggled {
        /// Whether the key is on.
        on: bool,
    },
    /// Answer to [`Request::ScreenReaderFlag`](super::request::Request::ScreenReaderFlag).
    ScreenReaderFlag {
        /// Whether the flag is set.
        on: bool,
    },
    /// Answer to [`Request::NvdaRunning`](super::request::Request::NvdaRunning).
    NvdaRunning {
        /// Whether NVDA's window was found.
        running: bool,
    },
    /// Answer to [`Request::LocalClock`](super::request::Request::LocalClock).
    LocalClock {
        /// The time, without seconds, in the locale's format.
        time: String,
        /// The date, in the locale's long format.
        date: String,
    },
    /// Answer to [`Request::ReadCounter`](super::request::Request::ReadCounter).
    Counter {
        /// The performance counter, raw.
        count: i64,
    },
    /// Answer to [`Request::WaitForJobProcess`]: the process that joined.
    Joined {
        /// Its OS pid.
        pid: u32,
        /// Every process that joined the job before it, running or
        /// exited, in the order they joined: after a fault, the faulted
        /// Core's generation and its snapshot's clone.
        before: Vec<u32>,
    },
    /// Answer to [`Request::EditCharacterPosition`](super::request::Request::EditCharacterPosition) and
    /// [`Request::UiaCharacterPosition`]: a point on the screen.
    Position {
        /// The horizontal coordinate.
        x: i32,
        /// The vertical coordinate.
        y: i32,
    },
    /// Answer to [`Request::SwitcherItems`](super::request::Request::SwitcherItems).
    SwitcherItems {
        /// The items, in the list's order.
        items: Vec<SwitcherItem>,
    },
    /// Answer to [`Request::WaitForLastShownLine`](super::request::Request::WaitForLastShownLine).
    LastShownLine {
        /// Whether the line waited for was shown when the wait ended.
        met: bool,
        /// The last line read, empty when nothing was shown.
        last: String,
        /// The text element's facts (control type, framework, class,
        /// process, window and patterns) when the wait ended unmet.
        element: Option<String>,
    },
    /// Answer to [`Request::CaretOffset`](super::request::Request::CaretOffset).
    CaretOffset {
        /// The last offset read.
        offset: u32,
        /// The text element's facts (control type, framework, class,
        /// process, window and patterns) when the wait ended unmet.
        element: Option<String>,
    },
    /// Answer to [`Request::FocusNamed`](super::request::Request::FocusNamed).
    FocusNamed {
        /// The last name read.
        name: String,
        /// The focused element's facts (control type, framework, class,
        /// process, window and patterns) when the wait ended unmet.
        element: Option<String>,
    },
    /// Answer to [`Request::CloseEmptyUntitledTabs`](super::request::Request::CloseEmptyUntitledTabs).
    TabsClosed {
        /// How many tabs were closed.
        closed: u32,
    },
    /// Answer to [`Request::ProcessDiagnostics`](super::request::Request::ProcessDiagnostics).
    ProcessDiagnostics(ProcessDiagnostics),
    /// Answer to [`Request::RunnerLoad`](super::request::Request::RunnerLoad).
    RunnerLoad(RunnerLoad),
    /// Answer to [`Request::ControlledItems`](super::request::Request::ControlledItems).
    ControlledItems {
        /// The size of the set the controlled element's first child
        /// reports (its `SizeOfSet` property).
        count: u32,
        /// The names of its first children, as many as asked for, or all
        /// of them when it has fewer.
        names: Vec<String>,
    },
    /// Answer to [`Request::NameByAutomationId`](super::request::Request::NameByAutomationId).
    Name {
        /// The element's name.
        name: String,
    },
    /// Answer to [`Request::TakeForeignTerminalWindows`](super::request::Request::TakeForeignTerminalWindows).
    TerminalWindows {
        /// The windows shown, in the order they were shown.
        windows: Vec<WindowInfo>,
    },
    /// Answer to [`Request::JobExits`](super::request::Request::JobExits) and [`Request::WaitForJobEmpty`](super::request::Request::WaitForJobEmpty).
    Exits {
        /// The processes that exited, oldest first.
        exits: Vec<ProcessExit>,
    },
    /// Answer to [`Request::WaitForEvent`](super::request::Request::WaitForEvent).
    EventWait(EventOutcome),
    /// Answer to [`Request::WaitForExit`](super::request::Request::WaitForExit).
    ProcessStatus(ProcessState),
    /// Answer to [`Request::SetForeground`]: the window in front, or the
    /// step that failed.
    Foreground(ForegroundOutcome),
    /// Answer to [`Request::WaitForUiaAnswer`](super::request::Request::WaitForUiaAnswer).
    UiaRoot(UiaRootAnswer),
    /// Answer to [`Request::SessionInfo`](super::request::Request::SessionInfo).
    SessionInfo(SessionInfo),
    /// Answer to [`Request::ReadFile`]: the file's raw bytes, base64
    /// encoded. Files larger than a few megabytes are refused as a
    /// [`Frame::Error`] instead (see the agent's `files` module for the
    /// exact cap) — this request is for logs and small dumps, not bulk
    /// transfer.
    FileContents {
        /// The file's contents, base64 encoded (standard alphabet, with
        /// padding).
        data_base64: String,
    },
    /// Answer to [`Request::ForegroundInfo`](super::request::Request::ForegroundInfo).
    ForegroundInfo(ForegroundInfo),
    /// Answer to [`Request::WaitChains`](super::request::Request::WaitChains).
    WaitChains {
        /// The chains, windows' first, in the order asked for.
        chains: Vec<WaitChain>,
    },
    /// Answer to [`Request::CloseProcessWindows`](super::request::Request::CloseProcessWindows)
    /// and [`Request::CloseWindow`]: the windows asked to close that were
    /// still shown when the wait ended, as they were then; empty means
    /// every one closed.
    WindowsClosed {
        /// Windows still shown.
        remaining: Vec<WindowInfo>,
    },
    /// Answer to [`Request::RecordWindows`](super::request::Request::RecordWindows).
    WindowsRecorded {
        /// How many top-level windows the baseline holds.
        count: u32,
    },
    /// Answer to [`Request::WaitForNewWindowsGone`](super::request::Request::WaitForNewWindowsGone).
    NewWindows {
        /// The shown windows not in the baseline that were still shown
        /// when the wait ended; empty means the scenario left none.
        remaining: Vec<WindowInfo>,
    },
    /// Answer to [`Request::CloseAbandonedWindows`](super::request::Request::CloseAbandonedWindows).
    AbandonedWindows {
        /// The windows the abandoned scenario left that were still shown,
        /// each asked to close, as they were before the close.
        found: Vec<WindowInfo>,
        /// Those still shown when the wait ended.
        remaining: Vec<WindowInfo>,
    },
    /// Answer to [`Request::WriteFile`](super::request::Request::WriteFile)
    /// and [`Request::AppendFile`](super::request::Request::AppendFile).
    FileWritten,
    /// Answer to [`Request::DeleteFile`](super::request::Request::DeleteFile).
    FileDeleted,
    /// Answer to [`Request::DeleteFolder`](super::request::Request::DeleteFolder).
    FolderDeleted,
    /// Answer to [`Request::ListFiles`]: the names of the files directly
    /// inside the directory, sorted; subdirectories are left out. Answer to
    /// [`Request::ListFolders`](super::request::Request::ListFolders) too, holding the subdirectories' names
    /// instead, sorted.
    FileNames {
        /// The file names, without the directory.
        names: Vec<String>,
    },
    /// Answer to [`Request::SendKeys`](super::request::Request::SendKeys) and [`Request::SendKeysPaced`]:
    /// every key was injected; and to [`Request::PressKey`](super::request::Request::PressKey) and
    /// [`Request::ReleaseKey`]: the key's transition was.
    KeysSent {
        /// The number the last key stroke carried
        /// (`verbatim_input::harness`), which Verbatim reports once it has
        /// handled it.
        input: u64,
    },
    /// Answer to [`Request::TypeText`](super::request::Request::TypeText) and [`Request::TypeTextPaced`]:
    /// every character was typed.
    TextTyped {
        /// The number the last character's key events carried.
        input: u64,
    },
    /// Answer to [`Request::OpenControlTunnel`]: the agent successfully
    /// opened Verbatim's control-plane pipe and is ready to relay bytes.
    /// A failure to open that pipe is reported as a [`Frame::Error`]
    /// instead, before any tunneling begins.
    TunnelReady,
}

/// What [`Request::KillProcess`](super::request::Request::KillProcess) ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KillReach {
    /// A launch's process with everything in its job; any other process
    /// alone.
    Job,
    /// The process alone, a launch's job left running.
    ProcessAlone,
}

/// Outcome of [`Request::KillProcess`](super::request::Request::KillProcess), distinguishing "terminated it" from
/// "it was already gone" — both success, deterministically reported rather
/// than folding the second case into an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KillOutcome {
    /// The process was running and was terminated.
    Terminated,
    /// The process had already exited; there was nothing to terminate.
    AlreadyExited,
}

/// Answer to [`Request::EndLaunch`](super::request::Request::EndLaunch).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LaunchEnd {
    /// It and everything in its job exited by themselves within the wait,
    /// or had exited before.
    Exited,
    /// It or a process in its job still ran after the wait, and its job
    /// emptied once terminated.
    Ended,
    /// A process in its job still ran after the job was terminated and the
    /// second wait.
    StillRunning,
}

/// Answer to [`Request::EndLaunchedProcess`](super::request::Request::EndLaunchedProcess).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LaunchedProcessEnd {
    /// It had exited, or no process has the id.
    Exited,
    /// It was ended, and exited within the wait.
    Ended,
    /// It was ended, and still ran when the wait ran out.
    StillRunning,
    /// It is in no job of a program the agent launched, so the run did not
    /// start it, and it was left running.
    NotLaunched,
}

/// Answer to [`Request::WaitForExit`](super::request::Request::WaitForExit).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcessState {
    /// The process is still running.
    Running,
    /// The process has exited, with its exit code when it could be read.
    Exited {
        /// The process's exit code, when the OS reported one.
        exit_code: Option<i32>,
    },
}

/// Answer to [`Request::SessionInfo`]: diagnostics about the agent's own
/// process, since a screen reader driven from a non-interactive session
/// (session 0, or a non-interactive window station) can never work.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionInfo {
    /// The Windows session id the agent process is running in
    /// (`ProcessIdToSessionId`).
    pub session_id: u32,
    /// Whether the agent's process window station is interactive
    /// (`GetProcessWindowStation` plus the `WSF_VISIBLE` flag from
    /// `GetUserObjectInformationW`).
    pub interactive_window_station: bool,
    /// The name of the current input desktop, when `OpenInputDesktop`
    /// succeeds. `None` when it cannot be opened, which itself is
    /// diagnostic: a non-interactive window station has no input desktop.
    pub input_desktop_name: Option<String>,
}

/// A process, as [`Request::ChildProcesses`](super::request::Request::ChildProcesses) reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessInfo {
    /// The OS process id.
    pub pid: u32,
    /// The executable file name, such as `verbatim-synth-host.exe`.
    pub image: String,
}

/// A process that exited in a launched process's job, as
/// [`Request::JobExits`](super::request::Request::JobExits) reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessExit {
    /// The OS process id it had.
    pub pid: u32,
    /// Its executable file name.
    pub image: String,
    /// Its exit code, when it could be read.
    pub exit_code: Option<i32>,
    /// Whether Windows reported the exit as abnormal: the process ended on
    /// an unhandled exception, as a crash does.
    pub abnormal: bool,
}

/// How a [`Request::WaitForEvent`](super::request::Request::WaitForEvent) ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventOutcome {
    /// The event was set.
    Signalled,
    /// The process exited first, with its exit code when it could be read.
    Exited {
        /// The exit code.
        exit_code: Option<i32>,
    },
    /// Another process of the launched process's job exited abnormally or
    /// with a code other than 0 first: a part of it failed before it was
    /// ready.
    JobProcessFailed(ProcessExit),
    /// None of these happened within the timeout.
    TimedOut,
}
