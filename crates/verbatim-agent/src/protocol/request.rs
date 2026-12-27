//! What a client asks the agent.

use serde::{Deserialize, Serialize};

use super::reply::KillReach;
use super::window::WindowCondition;

/// One client request with its correlation id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RequestEnvelope {
    /// Client-chosen id echoed in the matching reply or error.
    pub id: u64,
    /// The request.
    pub request: Request,
}

/// A client request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Request {
    /// Must be the first request on a connection; agrees on a protocol
    /// version. Refused on mismatch, as the control plane refuses one.
    Hello {
        /// The highest protocol version the client speaks.
        protocol_version: u32,
    },
    /// Spawns a process via `std::process::Command`, inheriting the
    /// agent's own interactive session — the reason this request exists at
    /// all rather than something `WinRM` or PowerShell Direct could do.
    /// Stdio is inherited (not captured) unless `stderr_to` is set.
    LaunchProcess {
        /// The executable to run.
        command: String,
        /// Arguments, in order.
        args: Vec<String>,
        /// Working directory; `None` inherits the agent's.
        working_dir: Option<String>,
        /// Additional environment variables, added to (not replacing) the
        /// agent's own environment.
        env: Vec<(String, String)>,
        /// When set, a path the agent creates (truncating any existing
        /// file) and redirects the child's stdout and stderr into, so a
        /// panic message that would otherwise vanish with the process is
        /// captured for a later `ReadFile` pull.
        /// `None` (the default on the wire, via `serde(default)`, so an
        /// older client omitting this field still deserializes) inherits
        /// the agent's own stdio exactly as before.
        #[serde(default)]
        stderr_to: Option<String>,
        /// When set, the title of the console window a console program
        /// opens, from its first frame: a console host started directly
        /// otherwise shows its own path until the shell sets a title. When
        /// not set, a console program is started with no console window
        /// (`CREATE_NO_WINDOW`), so Windows never hands its console to the
        /// default terminal application; only a console host started
        /// explicitly, for a scenario that drives its window, is given one.
        #[serde(default)]
        console_title: Option<String>,
        /// Whether the program's first window opens minimized and
        /// inactive, for a caller that brings it forward once it is ready.
        #[serde(default)]
        minimized: bool,
        /// Whether the agent withholds the right it may have to let the
        /// program take the foreground with its first window
        /// (`AllowSetForegroundWindow`), for a program brought forward by
        /// the caller, as File Explorer's folder window is.
        #[serde(default)]
        withhold_foreground: bool,
        /// Whether the child's standard input is a pipe the agent holds,
        /// for [`Request::WriteStdin`] to write to; otherwise the child has
        /// no standard input.
        #[serde(default)]
        stdin_piped: bool,
    },
    /// Launches Verbatim, as [`Request::LaunchProcess`] launches a program
    /// with no console title, opening normally, with its standard input
    /// unset. Answered by [`ReplyPayload::Launched`](super::reply::ReplyPayload::Launched).
    ///
    /// It names, in Verbatim's `VERBATIM_IGNORE_PIDS`, every
    /// `WindowsTerminal.exe` process the agent did not launch, and the
    /// `OpenConsole.exe` processes they host, so the Verbatim under test
    /// never reads the owner's own Windows Terminal. The agent holds those
    /// processes open for as long as it keeps the launch, so their pids
    /// name no other process meanwhile. The portable Windows Terminal a
    /// scenario launches is in the agent's jobs, and is not named.
    ///
    /// On the connection's first Verbatim launch, and before it, the agent
    /// holds a UI Automation element of each window the scenario opened
    /// since it recorded its windows ([`Request::RecordWindows`]) in a
    /// process the agent launched, for as
    /// long as the connection lasts, so the agent's own later UI
    /// Automation requests into those applications are not new
    /// connections, which wait about 3 seconds while Verbatim has a remote
    /// operation queued there. A new window of any other process, such as a
    /// notification, is not held. Refused when the connection recorded no
    /// windows, or a window of a launched process still open cannot be
    /// held.
    LaunchVerbatim {
        /// Verbatim's executable.
        command: String,
        /// Arguments, in order.
        args: Vec<String>,
        /// Working directory; `None` inherits the agent's.
        working_dir: Option<String>,
        /// Additional environment variables, added to the agent's own.
        env: Vec<(String, String)>,
        /// As [`Request::LaunchProcess`]'s.
        stderr_to: Option<String>,
    },
    /// Writes `text` to the standard input of a child launched with
    /// `stdin_piped`, such as the `q` that has ffmpeg finish its output and
    /// exit. Answered by [`ReplyPayload::StdinWritten`](super::reply::ReplyPayload::StdinWritten).
    WriteStdin {
        /// The OS process id, as returned by a prior
        /// [`ReplyPayload::Launched`](super::reply::ReplyPayload::Launched).
        pid: u32,
        /// What to write, as UTF-8.
        text: String,
    },
    /// Terminates a process by pid.
    KillProcess {
        /// The OS process id, as returned by a prior
        /// [`ReplyPayload::Launched`](super::reply::ReplyPayload::Launched).
        pid: u32,
        /// Whether its launch's job ends with it.
        reach: KillReach,
    },
    /// Crashes a process by pid, as a stray write on one of its threads
    /// would: an access violation raised on a new thread of its, which its
    /// unhandled-exception filter takes. Answered at once by
    /// [`ReplyPayload::Killed`](super::reply::ReplyPayload::Killed), without
    /// waiting for its end: `Terminated` once the exception's thread has
    /// started, `AlreadyExited` for a process gone.
    CrashProcess {
        /// The OS process id.
        pid: u32,
    },
    /// Suspends every thread a process has, by pid, so that it hears and
    /// answers nothing until it is ended or resumed. Answered as
    /// `CrashProcess` is.
    SuspendProcess {
        /// The OS process id.
        pid: u32,
    },
    /// Resumes every thread of a process that `SuspendProcess` suspended
    /// once. Answered as it is, once a process with windows has taken in that
    /// it lost the foreground meanwhile, if it did.
    ResumeProcess {
        /// The OS process id.
        pid: u32,
    },
    /// Terminates every process this agent launched that is still running,
    /// with everything each one started (its job object), and reports how
    /// many were running: the pre-launch sweep a test runs, so a process an
    /// aborted earlier run left behind is ended by its own handle, never by
    /// its image name. Waits up to `timeout_us` for every process of the
    /// jobs it ended to have exited, so the files they held are free once
    /// it answers. Answered by [`ReplyPayload::EndedLaunched`](super::reply::ReplyPayload::EndedLaunched), or by
    /// [`Frame::Error`](super::reply::Frame::Error) naming the processes still running.
    EndLaunched {
        /// How long to wait for the ended processes, in microseconds.
        timeout_us: u64,
    },
    /// Ends a launch at cleanup: waits up to `wait_us` for process `pid`,
    /// which this agent launched, to exit, and if it still runs, terminates
    /// its job and waits up to `ended_wait_us` for it to go, all through
    /// the handles the agent kept from its launch, never by opening `pid`
    /// afresh, so a reused pid is never ended. A pid with no launch entry
    /// is reported exited: an entry is kept until five minutes after its
    /// process exited. Answered by [`ReplyPayload::LaunchEnd`](super::reply::ReplyPayload::LaunchEnd).
    EndLaunch {
        /// The OS process id, as returned by a prior
        /// [`ReplyPayload::Launched`](super::reply::ReplyPayload::Launched).
        pid: u32,
        /// How long to wait for it to exit by itself, in microseconds.
        wait_us: u64,
        /// How long to wait for it to go once ended, in microseconds.
        ended_wait_us: u64,
    },
    /// Ends process `pid` alone, and waits up to `timeout_us` for it to go,
    /// only when it is in the job of a program the agent launched: a
    /// process the run started, such as the owner of a window a scenario
    /// left open. Any other process is left running. Answered by
    /// [`ReplyPayload::LaunchedProcessEnd`](super::reply::ReplyPayload::LaunchedProcessEnd).
    EndLaunchedProcess {
        /// The OS process id.
        pid: u32,
        /// How long to wait for it to go once ended, in microseconds.
        timeout_us: u64,
    },
    /// Lists the processes whose parent is `pid`, such as the synthesizer
    /// host a Verbatim started, so a test can act on one process of its own
    /// rather than every process of that name. Answered by
    /// [`ReplyPayload::Processes`](super::reply::ReplyPayload::Processes).
    ChildProcesses {
        /// The parent's OS process id.
        pid: u32,
    },
    /// Brings the window `window` names to the foreground as clicking its
    /// taskbar button does: restored if it is minimized, and then set as the
    /// foreground with `SetForegroundWindow`. Answered by
    /// [`ReplyPayload::Foreground`](super::reply::ReplyPayload::Foreground) once Windows reports the window in
    /// front, or once a bound well within the client's read timeout passes
    /// without it.
    SetForeground {
        /// The window's handle, as [`WindowInfo::window`](super::window::WindowInfo::window) reports it.
        window: u64,
        /// Whether it is minimized and restored even when it is in front, so
        /// that it is switched away from and back to.
        #[serde(default)]
        from_minimized: bool,
    },
    /// Sends `window` the message UI Automation asks a window whether it
    /// has a provider with, `WM_GETOBJECT` for `UiaRootObjectId`, and
    /// waits up to `timeout_us` for the window's thread to answer it: the
    /// evidence that a window still starting answers UI Automation, before
    /// a test brings it forward for a screen reader to read. Nothing is
    /// done with the answer but report it; it holds no reference. Answered
    /// by [`ReplyPayload::UiaRoot`](super::reply::ReplyPayload::UiaRoot).
    WaitForUiaAnswer {
        /// The window's handle, as [`WindowInfo::window`](super::window::WindowInfo::window) reports it.
        window: u64,
        /// How long to wait, in microseconds.
        timeout_us: u64,
    },
    /// Waits up to `timeout_us` for `condition` to hold, checking it again
    /// each time Windows reports a top-level window shown, hidden, created,
    /// destroyed, renamed, cloaked, or brought to the foreground: evidence,
    /// never a poll. Answered by [`ReplyPayload::WindowState`](super::reply::ReplyPayload::WindowState).
    WaitForWindow {
        /// What to wait for.
        condition: WindowCondition,
        /// How long to wait, in microseconds.
        timeout_us: u64,
    },
    /// Minimizes every window as the taskbar's Show Desktop command does,
    /// the state every end-to-end scenario starts from, waits up to
    /// `timeout_us` for every window that can be minimized to be, then
    /// gives the desktop the foreground and waits, again up to
    /// `timeout_us`, for it to hold it; the taskbar's command is given
    /// [`TASKBAR_LIMIT`](super::TASKBAR_LIMIT) first ([`minimize_all_limit`](super::minimize_all_limit)). Answered by
    /// [`ReplyPayload::Minimized`](super::reply::ReplyPayload::Minimized).
    MinimizeAll {
        /// How long to wait, in microseconds.
        timeout_us: u64,
    },
    /// Focuses the first element of the foreground window whose UI
    /// Automation identifier is `automation_id`, with UI Automation's
    /// `SetFocus`, injecting no input, as a script would, and reports how
    /// many children it has. Answered by [`ReplyPayload::Children`](super::reply::ReplyPayload::Children).
    FocusByAutomationId {
        /// The element's UI Automation identifier.
        automation_id: String,
    },
    /// Reports what the focused element controls: of the first element its
    /// UI Automation `ControllerFor` relation names, the set size its first
    /// child reports (`SizeOfSet`) and the names of its first `names`
    /// children, read independently
    /// of any screen reader, as a search box's suggestion list is counted
    /// and named before a test fixes what it expects. Answered by
    /// [`ReplyPayload::ControlledItems`](super::reply::ReplyPayload::ControlledItems).
    ControlledItems {
        /// How many of the children's names to report.
        names: u32,
    },
    /// Reports the name of the first element of the foreground window
    /// whose UI Automation identifier is `automation_id`, read through UI
    /// Automation independently of any screen reader, without focusing it,
    /// as a control whose name differs between machines, such as Settings'
    /// account button, is named before a test fixes what it expects.
    /// Answered by [`ReplyPayload::Name`](super::reply::ReplyPayload::Name).
    NameByAutomationId {
        /// The element's UI Automation identifier.
        automation_id: String,
    },
    /// Reports whether the lock key `key` (a key name of the control
    /// plane's vocabulary, such as `scrolllock`) is on, read independently
    /// of any screen reader. Answered by [`ReplyPayload::KeyToggled`](super::reply::ReplyPayload::KeyToggled).
    KeyToggled {
        /// The key's name.
        key: String,
    },
    /// Reports whether Windows' screen reader flag (`SPI_GETSCREENREADER`)
    /// is set, read independently of any screen reader. Answered by
    /// [`ReplyPayload::ScreenReaderFlag`](super::reply::ReplyPayload::ScreenReaderFlag).
    ScreenReaderFlag,
    /// Reports whether NVDA runs in the agent's session, found as NVDA
    /// finds a running copy of itself: its window of class
    /// `wxWindowClassNR` titled `NVDA` (`nvda/source/nvda.pyw`). Answered by
    /// [`ReplyPayload::NvdaRunning`](super::reply::ReplyPayload::NvdaRunning).
    NvdaRunning,
    /// Reads the local clock and formats it as a screen reader's time
    /// command does: the time without seconds and the date in the long
    /// format, each in the user's own locale formats (`GetTimeFormatEx`
    /// with `TIME_NOSECONDS` and `GetDateFormatEx` with `DATE_LONGDATE`).
    /// When the next minute is due within `turn_within_us`, it first waits
    /// for the minute to turn, on a waitable timer set for that minute, so
    /// a test that acts at once reads the same minute. Answered by
    /// [`ReplyPayload::LocalClock`](super::reply::ReplyPayload::LocalClock).
    LocalClock {
        /// How close to the next minute a read waits for it to turn, in
        /// microseconds.
        turn_within_us: u64,
    },
    /// Reads the performance counter of the agent's machine, which every
    /// process there reads alike, so that the harness can say when it
    /// acted on that machine. Answered by
    /// [`ReplyPayload::Counter`](super::reply::ReplyPayload::Counter).
    ReadCounter,
    /// Waits up to `timeout_us`, on the job's own messages, for a process
    /// whose image is `image` (such as `verbatim-listener-rewrite.exe`) and that
    /// joined more times than `known` names its id, so a known id Windows
    /// gave again to a later process counts, to have joined the job of the
    /// process `pid` the agent launched and still be running: how a test
    /// knows one of Verbatim's processes it ended has been replaced. Answered by
    /// [`ReplyPayload::Joined`](super::reply::ReplyPayload::Joined).
    WaitForJobProcess {
        /// The launched process's OS pid.
        pid: u32,
        /// The image name of the process waited for.
        image: String,
        /// The processes of that image already known, each join of whose
        /// id named here does not count.
        known: Vec<u32>,
        /// How long to wait, in microseconds.
        timeout_us: u64,
    },
    /// Reports the screen position of the character on line `line`, at
    /// `column`, both counted from zero, of the focused Win32 edit control
    /// (the focus of the foreground window's thread), as such a control
    /// gives it: `EM_LINEINDEX`, then `EM_POSFROMCHAR`, converted to screen
    /// coordinates. Answered by [`ReplyPayload::Position`](super::reply::ReplyPayload::Position).
    EditCharacterPosition {
        /// The line, from zero.
        line: u32,
        /// The character on it, from zero.
        column: u32,
    },
    /// Reports the screen position of the character on line `line`, at
    /// `column`, both counted from zero, of the focused UI Automation
    /// element's text: the top left of the first bounding rectangle of the
    /// character range found by moving from the text's start by lines and
    /// then by characters, each coordinate rounded. Answered by
    /// [`ReplyPayload::Position`](super::reply::ReplyPayload::Position).
    UiaCharacterPosition {
        /// The line, from zero.
        line: u32,
        /// The character on it, from zero.
        column: u32,
    },
    /// Reads every item of the Alt+Tab switcher's list ("Running
    /// applications", UI Automation id `SwitchItemListControl`), while the
    /// switcher is open, through UI Automation: each item's name, its grid
    /// row and column and its position in the list, once UI Automation's
    /// focus events show the keyboard focus on an item of the list, waited
    /// for up to `timeout_us`. Answered by [`ReplyPayload::SwitcherItems`](super::reply::ReplyPayload::SwitcherItems).
    SwitcherItems {
        /// How long to wait for an item of the list to have the focus.
        timeout_us: u64,
    },
    /// Waits up to `timeout_us` for the last line the focused UI Automation
    /// element shows (the last line of its text pattern's visible ranges
    /// with anything but white space on it, its trailing white space
    /// removed) to be `line`, reading it now and again at each of the
    /// element's text-changed and text-selection-changed events: how a
    /// terminal is seen to show its prompt, read from the terminal rather
    /// than the screen reader under test. Answered by
    /// [`ReplyPayload::LastShownLine`](super::reply::ReplyPayload::LastShownLine).
    WaitForLastShownLine {
        /// The line waited for.
        line: String,
        /// How long to wait, in microseconds.
        timeout_us: u64,
    },
    /// Waits up to `timeout_us` for the caret's offset in the focused
    /// element's text, in characters from 0, a line's end as one, to be
    /// `want`. The focus is taken once: a classic edit control by its own
    /// messages (`EM_GETSEL`, `WM_GETTEXT`), whichever UI Automation
    /// provider serves it, and any other focus through UI Automation, where
    /// one with no text pattern fails the wait at once, naming the element;
    /// so does a text whose process ends. Answered by [`ReplyPayload::CaretOffset`](super::reply::ReplyPayload::CaretOffset).
    CaretOffset {
        /// The offset waited for.
        want: u32,
        /// How long to wait, in microseconds.
        timeout_us: u64,
    },
    /// Waits up to `timeout_us` for the element with the focus to be named
    /// `name`. Answered by [`ReplyPayload::FocusNamed`](super::reply::ReplyPayload::FocusNamed).
    FocusNamed {
        /// The name waited for.
        name: String,
        /// How long to wait, in microseconds.
        timeout_us: u64,
    },
    /// Closes, through each tab's own close button, every tab of the Notepad
    /// window `window` that has no file, no unsaved change and no text, as
    /// UI Automation reads them, while the window is still owned by `pid`
    /// and of class `class`, waiting up to `timeout_us` for each to go.
    /// Answered by [`ReplyPayload::TabsClosed`](super::reply::ReplyPayload::TabsClosed).
    CloseEmptyUntitledTabs {
        /// The window's handle ([`WindowInfo::window`](super::window::WindowInfo::window)).
        window: u64,
        /// The process that owned it when it was found.
        pid: u32,
        /// Its class name when it was found.
        class: String,
        /// How long to wait for each tab to go, in microseconds.
        timeout_us: u64,
    },
    /// Lists the processes that have exited in the job of the process `pid`
    /// the agent launched (every process it started, and they started), in
    /// the order they exited: how a test finds that one of Verbatim's own
    /// processes ended while it ran. Answered by [`ReplyPayload::Exits`](super::reply::ReplyPayload::Exits).
    JobExits {
        /// The launched process's OS pid.
        pid: u32,
    },
    /// Waits up to `timeout_us` for every process in the job of the process
    /// `pid` the agent launched to have exited, on the job's own messages,
    /// and lists every exit in the job in the order they happened: how a
    /// test checks that Verbatim left none of its processes behind, and how
    /// each one ended. Answered by [`ReplyPayload::Exits`](super::reply::ReplyPayload::Exits); fails, naming
    /// the processes still running, when the wait runs out.
    WaitForJobEmpty {
        /// The launched process's OS pid.
        pid: u32,
        /// How long to wait, in microseconds.
        timeout_us: u64,
    },
    /// Reports, and forgets, every Windows Terminal window shown since the
    /// last such request by a process outside the jobs of every process the
    /// agent launched: a console handed to the default terminal
    /// application, or anything else reaching the user's own Windows
    /// Terminal. The first request starts the watch and reports nothing.
    /// Answered by [`ReplyPayload::TerminalWindows`](super::reply::ReplyPayload::TerminalWindows).
    TakeForeignTerminalWindows,
    /// Waits up to `timeout_us` for process `pid` to exit, on its process
    /// handle. Answered by [`ReplyPayload::ProcessStatus`]: still running
    /// when the wait ran out.
    WaitForExit {
        /// The OS process id.
        pid: u32,
        /// How long to wait, in microseconds.
        timeout_us: u64,
    },
    /// Waits up to `timeout_us` for a file to exist, checking again each
    /// time Windows reports a change in its folder. Answered by
    /// [`ReplyPayload::FileExists`](super::reply::ReplyPayload::FileExists).
    WaitForFile {
        /// Path to the file, agent-local.
        path: String,
        /// How long to wait, in microseconds.
        timeout_us: u64,
    },
    /// Waits up to `timeout_us` for a file's contents to be others than
    /// those given, reading it again each time Windows reports a change in
    /// its folder. Answered by [`ReplyPayload::ContentsNow`](super::reply::ReplyPayload::ContentsNow).
    WaitForOtherContents {
        /// Path to the file, agent-local.
        path: String,
        /// The contents it had, base64 encoded, or none for no file.
        than_base64: Option<String>,
        /// How long to wait, in microseconds.
        timeout_us: u64,
    },
    /// Creates a named, manual-reset event, not yet set, which a process
    /// the agent launches later can open by name and set when it has
    /// reached a point a test waits for, such as Verbatim being ready for
    /// input. The agent keeps it until [`Request::WaitForEvent`] has waited
    /// on it. Answered by [`ReplyPayload::EventCreated`](super::reply::ReplyPayload::EventCreated).
    CreateEvent {
        /// The event's name, such as `Local\verbatim-e2e-ready-1`.
        name: String,
    },
    /// Waits up to `timeout_us` for the event [`Request::CreateEvent`]
    /// made to be set, or for process `pid` to exit first, or another
    /// process of its job to fail, and then forgets the event. Answered by [`ReplyPayload::EventWait`](super::reply::ReplyPayload::EventWait).
    WaitForEvent {
        /// The event's name.
        name: String,
        /// The process expected to set it.
        pid: u32,
        /// How long to wait, in microseconds.
        timeout_us: u64,
    },
    /// Reports the foreground window and the visible top-level windows, so
    /// a test can check the state it starts from and say what held the
    /// foreground when an assertion fails. Answered by
    /// [`ReplyPayload::ForegroundInfo`](super::reply::ReplyPayload::ForegroundInfo).
    ForegroundInfo,
    /// Records the wait chain (Windows' Wait Chain Traversal) of the thread
    /// owning each window in `windows`, and of each thread of each process
    /// in `pids` that owns a top-level window, or of every thread of one
    /// that owns none, each thread once; a process that has exited has one
    /// chain saying so. What a thread that stopped answering waits on, for
    /// the report of a window that did not open or take the foreground in
    /// time. Answered by [`ReplyPayload::WaitChains`](super::reply::ReplyPayload::WaitChains), or by
    /// [`Frame::Error`](super::reply::Frame::Error) when the chains are not read within 10 seconds.
    WaitChains {
        /// Window handles, as [`WindowInfo::window`](super::window::WindowInfo::window) reports them.
        windows: Vec<u64>,
        /// OS process ids.
        pids: Vec<u32>,
    },
    /// Sends a close request to every shown top-level window (visible,
    /// titled, and not cloaked, owned ones included) of process `pid`, and
    /// waits up to `timeout_us` for them to go, whatever their titles.
    /// Refused unless `pid` is in the job of a program the agent launched,
    /// so a process shared with windows that are not the scenario's, such
    /// as File Explorer's, is never closed this way. Answered by
    /// [`ReplyPayload::WindowsClosed`](super::reply::ReplyPayload::WindowsClosed).
    CloseProcessWindows {
        /// The process whose windows are closed.
        pid: u32,
        /// How long to wait for them to close, in microseconds.
        timeout_us: u64,
    },
    /// Records what a launched process is doing when its window did not
    /// appear in time: its processor time, the modules it has loaded, and
    /// a minidump with its threads' information written to `dump_path`.
    /// Answered by [`ReplyPayload::ProcessDiagnostics`](super::reply::ReplyPayload::ProcessDiagnostics), or by
    /// [`Frame::Error`](super::reply::Frame::Error) when they are not read within `timeout_us`.
    ProcessDiagnostics {
        /// The process.
        pid: u32,
        /// Where to write the minidump, agent-local.
        dump_path: String,
        /// How long the reading may take, in microseconds.
        timeout_us: u64,
    },
    /// Records the machine's load: its processor and memory use, its
    /// disks' queue, and the processes that spent the most processor time
    /// over `interval_us`, with every Desktop Window Manager process
    /// (`dwm.exe`). Read with no window or UI call, so a frozen desktop
    /// cannot hold it up; each part not read within `timeout_us` says so.
    /// Answered by [`ReplyPayload::RunnerLoad`](super::reply::ReplyPayload::RunnerLoad).
    RunnerLoad {
        /// How long the processor and disk figures are sampled over, in
        /// microseconds.
        interval_us: u64,
        /// How long the whole reading may take, in microseconds.
        timeout_us: u64,
    },
    /// Sends a close request to one window by its handle, while it is still
    /// shown and still owned by process `pid` with class `class`, so a handle
    /// Windows has given another window since is left alone, and waits up to
    /// `timeout_us` for it to go, whatever its title has become. Refused
    /// when the window is in this connection's baseline
    /// ([`Request::RecordWindows`]), or this connection recorded none: a
    /// window open before the scenario started is never the scenario's,
    /// and every File Explorer folder window has the same process and
    /// class. Answered by [`ReplyPayload::WindowsClosed`](super::reply::ReplyPayload::WindowsClosed), `remaining`
    /// holding the window when it is still shown.
    CloseWindow {
        /// The window's handle ([`WindowInfo::window`](super::window::WindowInfo::window)).
        window: u64,
        /// The process that owned it when it was found.
        pid: u32,
        /// Its class name when it was found.
        class: String,
        /// How long to wait for it to close, in microseconds.
        timeout_us: u64,
    },
    /// Records every top-level window there is, shown, hidden, or cloaked,
    /// each by its handle, process, and class, as the baseline of the
    /// scenario about to start: no window in it is the scenario's. The
    /// baseline belongs to this connection, and outlives the test process
    /// only as the windows an abandoned scenario left
    /// ([`Request::CloseAbandonedWindows`]). Refused while another
    /// scenario's baseline is held, or an abandoned scenario's windows are
    /// not yet closed. Answered by [`ReplyPayload::WindowsRecorded`](super::reply::ReplyPayload::WindowsRecorded).
    RecordWindows,
    /// At a scenario's cleanup, after its own closing steps: waits up to
    /// `timeout_us`, on window events, for every shown top-level window
    /// (visible, titled, and not cloaked, owned ones included, as for
    /// [`Request::CloseProcessWindows`]) that is not in this connection's baseline
    /// to be gone, and reports those still shown, closing none. The
    /// baseline is forgotten when none is left; when some are, it is kept,
    /// so that once this connection ends they are the windows an abandoned
    /// scenario left. Refused when this connection recorded no baseline.
    /// Answered by [`ReplyPayload::NewWindows`](super::reply::ReplyPayload::NewWindows).
    WaitForNewWindowsGone {
        /// How long to wait, in microseconds.
        timeout_us: u64,
    },
    /// At a scenario's start: closes, by handle, the windows an abandoned
    /// scenario left, one whose connection ended while its baseline was
    /// still held, because its test process was killed before its cleanup
    /// or its cleanup found windows open. Those are the shown windows that
    /// were not in its baseline when its connection ended, and only those
    /// still shown are closed. Waits up to `timeout_us` for a scenario
    /// still watched on another connection to end, and then up to
    /// `timeout_us` for the windows to go. Answered by
    /// [`ReplyPayload::AbandonedWindows`](super::reply::ReplyPayload::AbandonedWindows); empty when no scenario was
    /// abandoned.
    CloseAbandonedWindows {
        /// How long each wait may take, in microseconds.
        timeout_us: u64,
    },
    /// Writes a small file, creating or replacing it and any missing parent
    /// directories: a test's own document for an application to open, or a
    /// folder of files, named so its window can be told apart.
    /// Answered by [`ReplyPayload::FileWritten`](super::reply::ReplyPayload::FileWritten).
    WriteFile {
        /// Path to the file, agent-local.
        path: String,
        /// The contents, base64 encoded.
        data_base64: String,
    },
    /// Adds to the end of a small file, creating the file but no folder: a
    /// line of a file the harness keeps in another program's folder, such
    /// as a recording's markers. Answered by
    /// [`ReplyPayload::FileWritten`](super::reply::ReplyPayload::FileWritten).
    AppendFile {
        /// Path to the file, agent-local.
        path: String,
        /// What is added, base64 encoded.
        data_base64: String,
    },
    /// Deletes a file a test wrote with [`Request::WriteFile`], such as a
    /// harness document once its window has closed. A file that does not
    /// exist is not an error. Answered by [`ReplyPayload::FileDeleted`](super::reply::ReplyPayload::FileDeleted).
    DeleteFile {
        /// Path to the file, agent-local.
        path: String,
    },
    /// Deletes a folder a test laid out with [`Request::WriteFile`], with
    /// everything in it, such as a harness folder once the window that used
    /// it has closed. A folder that does not exist is not an error.
    /// Answered by [`ReplyPayload::FolderDeleted`](super::reply::ReplyPayload::FolderDeleted).
    DeleteFolder {
        /// Path to the folder, agent-local.
        path: String,
    },
    /// Asks for the agent's own session diagnostics: session id, whether
    /// its window station is interactive, and the input desktop's name
    /// when it can be opened. Exists so a screen reader test that can
    /// never work in a non-interactive session (the classic session 0
    /// problem) fails with a diagnosis instead of a mystery.
    SessionInfo,
    /// Reads a small file's contents, base64-encoded — logs, dumps. Refused
    /// above a size limit documented on [`ReplyPayload::FileContents`](super::reply::ReplyPayload::FileContents).
    ReadFile {
        /// Path to the file, agent-local.
        path: String,
    },
    /// Reads part of a file of any size, base64-encoded: at most
    /// `MAX_READ_FILE_BYTES` (see the agent's `files` module) from `offset`,
    /// answered by [`ReplyPayload::FileContents`](super::reply::ReplyPayload::FileContents), empty past the end. For
    /// files too large for [`Request::ReadFile`], such as recordings.
    ReadFileChunk {
        /// Path to the file, agent-local.
        path: String,
        /// Where in the file to start reading.
        offset: u64,
    },
    /// Lists the names of the files directly inside a directory, so a test
    /// can fetch logs whose names it cannot know in advance. Answered by
    /// [`ReplyPayload::FileNames`](super::reply::ReplyPayload::FileNames).
    ListFiles {
        /// Path to the directory, agent-local.
        path: String,
    },
    /// Lists the names of the folders directly inside a directory, so a
    /// test can find the folders an earlier run left behind. Answered by
    /// [`ReplyPayload::FileNames`](super::reply::ReplyPayload::FileNames), holding the folders' names.
    ListFolders {
        /// Path to the directory, agent-local.
        path: String,
    },
    /// Synthesizes real OS keyboard input with `SendInput`, in the key-name
    /// vocabulary of the control plane's `SendKeys`, whose parser and
    /// injection this reuses. Exists so a screen reader other than Verbatim
    /// (NVDA, for a transcript) can be driven with no Verbatim running.
    /// Every name is validated before any key is sent. Answered by
    /// [`ReplyPayload::KeysSent`](super::reply::ReplyPayload::KeysSent).
    SendKeys {
        /// Key strokes in order, each a plus-joined combination such as
        /// `shift+tab`.
        keys: Vec<String>,
    },
    /// Presses one key down and leaves it down, such as `control` held
    /// while [`Request::SendKeys`] sends Shift+Tab, as a person holds
    /// Control through a tab switcher. Numbered for the harness like a key
    /// stroke. A key this connection already holds is refused, and every
    /// key a connection holds is released when the connection ends, so a
    /// failed run never leaves a modifier down. Answered by
    /// [`ReplyPayload::KeysSent`](super::reply::ReplyPayload::KeysSent).
    PressKey {
        /// The key's name, one key, in the `SendKeys` vocabulary.
        key: String,
    },
    /// Releases a key [`Request::PressKey`] pressed on this connection;
    /// refused for a key it does not hold. Answered by
    /// [`ReplyPayload::KeysSent`](super::reply::ReplyPayload::KeysSent).
    ReleaseKey {
        /// The key's name, as it was pressed.
        key: String,
    },
    /// Types `text` as real key presses with `SendInput`: each character is
    /// mapped to its virtual key and Shift, Control, and Alt state in the
    /// keyboard layout of the foreground window's thread (`VkKeyScanEx`),
    /// so a keyboard hook sees ordinary typing. A character that layout
    /// cannot type, or a control character such as a line break (named
    /// keys go through [`Request::SendKeys`]), fails the request before any
    /// key is sent. Answered by [`ReplyPayload::TextTyped`](super::reply::ReplyPayload::TextTyped).
    TypeText {
        /// The text to type.
        text: String,
    },
    /// As [`Request::SendKeys`], but each stroke is injected on its own,
    /// `interval_us` after the one before it, timed by a high-resolution
    /// waitable timer: a measurement workload's rate of key presses, such
    /// as auto-repeat's, not a wait for evidence. Every name is validated
    /// before any key is sent. Answered by [`ReplyPayload::KeysSent`](super::reply::ReplyPayload::KeysSent) once
    /// the last stroke is sent.
    SendKeysPaced {
        /// Key strokes in order, each a plus-joined combination such as
        /// `shift+tab`.
        keys: Vec<String>,
        /// Microseconds from one stroke to the next.
        interval_us: u64,
    },
    /// Holds one key down as a keyboard's auto-repeat does: its press, then
    /// `repeats` more presses with no release between them, the first
    /// `delay_us` after the press and each later one `interval_us` after the
    /// one before, then its release `interval_us` after the last, each
    /// numbered for the harness like a key stroke and paced as
    /// [`Request::SendKeysPaced`] paces its strokes. Answered by
    /// [`ReplyPayload::KeysSent`](super::reply::ReplyPayload::KeysSent), with the release's number, once the
    /// release is sent.
    RepeatKey {
        /// The key's name, one key, in the `SendKeys` vocabulary.
        key: String,
        /// Microseconds from the press to the first repeat.
        delay_us: u64,
        /// Microseconds from one repeat to the next, and from the last to
        /// the release.
        interval_us: u64,
        /// How many presses follow the first before the release.
        repeats: u32,
    },
    /// As [`Request::TypeText`], each character typed `interval_us` after
    /// the one before it, as [`Request::SendKeysPaced`] paces its strokes.
    /// Every character is checked before any is typed. Answered by
    /// [`ReplyPayload::TextTyped`](super::reply::ReplyPayload::TextTyped) once the last character is typed.
    TypeTextPaced {
        /// The text to type.
        text: String,
        /// Microseconds from one character to the next.
        interval_us: u64,
    },
    /// Asks the agent to stop speaking this protocol on this connection and
    /// instead relay raw bytes to and from Verbatim's control-plane named
    /// pipe. After the reply to this request, the connection is a raw
    /// tunnel: the caller must switch to the control protocol's own
    /// framing immediately, starting with its own `Hello`.
    OpenControlTunnel,
}
