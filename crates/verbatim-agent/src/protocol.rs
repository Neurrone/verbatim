//! Agent protocol v0.
//!
//! Newline-delimited compact JSON over TCP, framed with
//! [`verbatim_control::protocol::write_message`] and
//! [`verbatim_control::protocol::read_message`] — the same wire convention
//! the control plane uses, reused rather than reinvented. The envelope
//! style mirrors the control protocol too: every [`Request`] carries a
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

use serde::{Deserialize, Serialize};

/// The protocol version this vocabulary defines. Version 2 added
/// [`Request::ListFiles`]; version 3 added [`Request::ForegroundInfo`],
/// [`Request::CloseWindows`], [`Request::WriteFile`], and
/// `BringToForeground`'s title filter; version 4 added
/// [`Request::ReadFileChunk`]; version 5 added [`Request::SendKeys`];
/// version 6 added [`Request::TypeText`]; version 7 added
/// [`Request::DeleteFile`]; version 8 added [`Request::ListFolders`] and
/// [`Request::DeleteFolder`]; version 9 removed killing by image name and
/// forcing a window to the foreground, and added the evidence waits
/// ([`Request::WaitForWindow`], [`Request::WaitForExit`],
/// [`Request::WaitForFile`], [`Request::WaitForEvent`]),
/// [`Request::SetForeground`], [`Request::ChildProcesses`],
/// [`Request::EndLaunched`], and [`Request::CreateEvent`]; version 11
/// added `ignore_foreign_terminals` to [`Request::LaunchProcess`] and
/// `ignored` to its answer, so the owner's own Windows Terminal is never
/// read by the Verbatim under test; version 12 answered
/// [`Request::MinimizeAll`] with [`ReplyPayload::Minimized`], which tells
/// windows left restored from a desktop that did not take the foreground,
/// and added `hung` to [`WindowInfo`]; version 13 added
/// `withhold_foreground` to [`Request::LaunchProcess`]; version 14 added
/// `stdin_piped` to [`Request::LaunchProcess`] and [`Request::WriteStdin`],
/// so a recording's ffmpeg is told to stop rather than killed; version 15
/// added [`Request::RecordWindows`], [`Request::WaitForNewWindowsGone`],
/// and [`Request::CloseAbandonedWindows`], so a scenario's cleanup proves
/// it left no window open, whatever the window's title; version 16 added
/// [`Request::PressKey`] and [`Request::ReleaseKey`], so a key such as
/// Control can be held while other keys are sent; version 17 added
/// [`Request::SendKeysPaced`] and [`Request::TypeTextPaced`], for the
/// measurement workloads' rate of key presses; version 18 listed owned
/// windows, such as a message box, in [`ForegroundInfo`] and judged them
/// in every condition, so a scenario's starting state sees one left
/// restored; version 19 added [`WindowInfo::no_activate`], so that check
/// passes over a window Windows never brings to the foreground; version 20
/// added [`Request::CloseWindow`], so a window whose title has changed,
/// such as a File Explorer window that has navigated, is closed by its
/// handle; version 21 refuses [`Request::CloseWindow`] for a window in
/// the connection's baseline ([`Request::RecordWindows`]), since every
/// File Explorer folder window shares one process and class, so a reused
/// handle could otherwise close the owner's own folder window; version 22
/// removed `WindowCondition::NotForeground` and `Request::ProcessStatus`,
/// which no client sent; version 23 added [`Request::RepeatKey`], for the
/// measurement of a caret key held with auto-repeat; version 24 launches
/// the agent's own executable for [`AGENT_SELF`], which the recordings'
/// desktop capture runs as; version 25 added [`WindowInfo::hidden`], so
/// a failure names a foreground window that is not yet shown; version 26
/// added [`Request::WaitChains`], so a window that did not open in time is
/// reported with what its not-responding windows' threads wait on; version
/// 27 removed `Request::MisspeltWords`, which no client sent; version 28
/// added [`Request::ScreenReaderFlag`], [`Request::LocalClock`],
/// [`Request::WaitForJobProcess`], [`Request::EditCharacterPosition`],
/// [`Request::UiaCharacterPosition`] and [`Request::SwitcherItem`], for the
/// lifecycle, clock, recovery, review location and Alt+Tab scenarios;
/// version 29 replaced `Request::SwitcherItem` with
/// [`Request::SwitcherItems`], so a scenario cycling the switcher's list
/// knows every item, and added [`Request::CloseProcessWindows`], so
/// cleanup closes a launched program's windows by its process rather than
/// their titles, and [`Request::ProcessDiagnostics`], so a launched window
/// that does not appear is reported with its process's processor time,
/// modules and a minidump; version 30 added [`Request::EndLaunch`], so
/// cleanup ends a launch only through the agent's own handles; version 31
/// answers [`Request::SetForeground`] with a [`ForegroundOutcome`], so a
/// window not brought forward is reported with the step that failed;
/// version 32 names the cause of every setup failure: the focused item's
/// [`ListPosition`], [`Request::MinimizeAll`]'s [`TaskbarCommand`] and
/// [`MinimizeOutcome`], the windows left open in
/// [`ReplyPayload::WindowsClosed`], and a wait for the ended processes in
/// [`Request::EndLaunched`]; version 33 has [`Request::SwitcherItems`]
/// wait, up to its timeout, for an item of the switcher's list to have the
/// focus, since the switcher's window is in front before its list exists;
/// version 34 added [`Request::WaitForLastShownLine`], so a terminal is
/// seen to show its prompt, read from the terminal itself; version 35
/// added [`Request::WaitForUiaAnswer`], so a window still starting is seen
/// to answer UI Automation before it is brought forward; version 36 added
/// [`Request::RunnerLoad`], so a failure records the machine's load, and
/// a time limit to [`Request::ProcessDiagnostics`], with how long its
/// reading took in [`ProcessDiagnostics::elapsed_ms`]; version 37 added
/// [`RunnerLoad::services`], so a busy `svchost.exe` is named by the
/// services it runs; version 38 added [`Request::CaretOffset`] and
/// [`Request::FocusNamed`], on which a scenario file's steps end; version 39
/// added [`WindowInfo::root_owner`], so a dialog a scenario opened is known
/// as its application's; version 40 added [`Request::EndLaunchedProcess`],
/// so a window left open at cleanup has its process ended only when the
/// run started it; version 41 added [`Request::CloseEmptyUntitledTabs`],
/// so cleanup closes an empty Notepad tab as a tab; version 42 added
/// [`WindowCondition::ForegroundImage`], so a scenario of the reader's own
/// windows sends its input only once one of them is in front; version 43
/// added [`Request::KillProcess`]'s [`KillReach`], so the harness ends a
/// recorded run's guardian alone and lets its recording process finish
/// (`docs/design/recording.md`, section 7.5). A test run
/// against an older agent is refused at `Hello` instead of losing its
/// connection mid-run, or running without the exclusion.
pub const AGENT_PROTOCOL_VERSION: u32 = 43;

/// How long the agent gives the taskbar to handle its Minimize All command
/// ([`Request::MinimizeAll`]), in milliseconds.
pub const TASKBAR_LIMIT_MS: u32 = 5_000;

/// The longest [`Request::MinimizeAll`] with `timeout` can take on the
/// agent's side: the taskbar's command, then the wait for every window to
/// be minimized and the wait for the desktop to take the foreground, each
/// up to `timeout`; a client reads the reply with a timeout derived from
/// it, so the reply always arrives.
#[must_use]
pub fn minimize_all_limit(timeout: std::time::Duration) -> std::time::Duration {
    std::time::Duration::from_millis(u64::from(TASKBAR_LIMIT_MS))
        .saturating_add(timeout.saturating_mul(2))
}

/// The command of a [`Request::LaunchProcess`] that names the agent's own
/// executable, wherever it was deployed: the recordings launch
/// `verbatim-agent capture-desktop` with it (`crate::capture`).
pub const AGENT_SELF: &str = "<verbatim-agent>";

/// The environment variable that names, to the Verbatim under test, the
/// processes it ignores entirely (`ignore_foreign_terminals` in
/// [`Request::LaunchProcess`]): their pids, separated by commas. The same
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
    /// version. Refused on mismatch, mirroring the control server's rule.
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
        /// For a launch of Verbatim: whether to name, in its
        /// `VERBATIM_IGNORE_PIDS`, every `WindowsTerminal.exe` process the
        /// agent did not launch, and the `OpenConsole.exe` processes they
        /// host, so the Verbatim under test never reads the owner's own
        /// Windows Terminal. The agent holds those processes open for as
        /// long as it keeps the launch, so their pids name no other
        /// process meanwhile. The portable Windows Terminal a scenario
        /// launches is in the agent's jobs, and is not named.
        #[serde(default)]
        ignore_foreign_terminals: bool,
        /// Whether the child's standard input is a pipe the agent holds,
        /// for [`Request::WriteStdin`] to write to; otherwise the child has
        /// no standard input.
        #[serde(default)]
        stdin_piped: bool,
    },
    /// Writes `text` to the standard input of a child launched with
    /// `stdin_piped`, such as the `q` that has ffmpeg finish its output and
    /// exit. Answered by [`ReplyPayload::StdinWritten`].
    WriteStdin {
        /// The OS process id, as returned by a prior
        /// [`ReplyPayload::Launched`].
        pid: u32,
        /// What to write, as UTF-8.
        text: String,
    },
    /// Terminates a process by pid.
    KillProcess {
        /// The OS process id, as returned by a prior
        /// [`ReplyPayload::Launched`].
        pid: u32,
        /// Whether its launch's job ends with it.
        reach: KillReach,
    },
    /// Terminates every process this agent launched that is still running,
    /// with everything each one started (its job object), and reports how
    /// many were running: the pre-launch sweep a test runs, so a process an
    /// aborted earlier run left behind is ended by its own handle, never by
    /// its image name. Waits up to `timeout_ms` for every process of the
    /// jobs it ended to have exited, so the files they held are free once
    /// it answers. Answered by [`ReplyPayload::EndedLaunched`], or by
    /// [`Frame::Error`] naming the processes still running.
    EndLaunched {
        /// How long to wait for the ended processes, in milliseconds.
        timeout_ms: u64,
    },
    /// Ends a launch at cleanup: waits up to `wait_ms` for process `pid`,
    /// which this agent launched, to exit, and if it still runs, terminates
    /// its job and waits up to `ended_wait_ms` for it to go, all through
    /// the handles the agent kept from its launch, never by opening `pid`
    /// afresh, so a reused pid is never ended. A pid with no launch entry
    /// is reported exited: an entry is kept until five minutes after its
    /// process exited. Answered by [`ReplyPayload::LaunchEnd`].
    EndLaunch {
        /// The OS process id, as returned by a prior
        /// [`ReplyPayload::Launched`].
        pid: u32,
        /// How long to wait for it to exit by itself, in milliseconds.
        wait_ms: u64,
        /// How long to wait for it to go once ended, in milliseconds.
        ended_wait_ms: u64,
    },
    /// Ends process `pid` alone, and waits up to `timeout_ms` for it to go,
    /// only when it is in the job of a program the agent launched: a
    /// process the run started, such as the owner of a window a scenario
    /// left open. Any other process is left running. Answered by
    /// [`ReplyPayload::LaunchedProcessEnd`].
    EndLaunchedProcess {
        /// The OS process id.
        pid: u32,
        /// How long to wait for it to go once ended, in milliseconds.
        timeout_ms: u64,
    },
    /// Lists the processes whose parent is `pid`, such as the synthesizer
    /// host a Verbatim started, so a test can act on one process of its own
    /// rather than every process of that name. Answered by
    /// [`ReplyPayload::Processes`].
    ChildProcesses {
        /// The parent's OS process id.
        pid: u32,
    },
    /// Brings the window `window` names to the foreground as clicking its
    /// taskbar button does, injecting no input: a window not already in
    /// front is restored from minimized, after being minimized first when
    /// it was not, and then set as the foreground with
    /// `SetForegroundWindow`, which Windows allows for a window it has just
    /// restored whatever input came last. Answered by
    /// [`ReplyPayload::Foreground`] once Windows reports the window in
    /// front, or once a bound well within the client's read timeout passes
    /// without it.
    SetForeground {
        /// The window's handle, as [`WindowInfo::window`] reports it.
        window: u64,
    },
    /// Sends `window` the message UI Automation asks a window whether it
    /// has a provider with, `WM_GETOBJECT` for `UiaRootObjectId`, and
    /// waits up to `timeout_ms` for the window's thread to answer it: the
    /// evidence that a window still starting answers UI Automation, before
    /// a test brings it forward for a screen reader to read. Nothing is
    /// done with the answer but report it; it holds no reference. Answered
    /// by [`ReplyPayload::UiaRoot`].
    WaitForUiaAnswer {
        /// The window's handle, as [`WindowInfo::window`] reports it.
        window: u64,
        /// How long to wait, in milliseconds.
        timeout_ms: u64,
    },
    /// Waits up to `timeout_ms` for `condition` to hold, checking it again
    /// each time Windows reports a top-level window shown, hidden, created,
    /// destroyed, renamed, cloaked, or brought to the foreground: evidence,
    /// never a poll. Answered by [`ReplyPayload::WindowState`].
    WaitForWindow {
        /// What to wait for.
        condition: WindowCondition,
        /// How long to wait, in milliseconds.
        timeout_ms: u64,
    },
    /// Minimizes every window as the taskbar's Show Desktop command does,
    /// the state every end-to-end scenario starts from, waits up to
    /// `timeout_ms` for every window that can be minimized to be, then
    /// gives the desktop the foreground and waits, again up to
    /// `timeout_ms`, for it to hold it; the taskbar's command is given
    /// [`TASKBAR_LIMIT_MS`] first ([`minimize_all_limit`]). Answered by
    /// [`ReplyPayload::Minimized`].
    MinimizeAll {
        /// How long to wait, in milliseconds.
        timeout_ms: u64,
    },
    /// Reports the focused object as MSAA sees it, read independently of
    /// any screen reader: state a test fixes its expectation from, such as
    /// the desktop's focused item. Answered by
    /// [`ReplyPayload::Focused`].
    FocusedElement,
    /// Focuses the first element of the foreground window whose UI
    /// Automation identifier is `automation_id`, with UI Automation's
    /// `SetFocus`, injecting no input, as a script would, and reports how
    /// many children it has. Answered by [`ReplyPayload::Children`].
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
    /// [`ReplyPayload::ControlledItems`].
    ControlledItems {
        /// How many of the children's names to report.
        names: u32,
    },
    /// Reports the name of the first element of the foreground window
    /// whose UI Automation identifier is `automation_id`, read through UI
    /// Automation independently of any screen reader, without focusing it,
    /// as a control whose name differs between machines, such as Settings'
    /// account button, is named before a test fixes what it expects.
    /// Answered by [`ReplyPayload::Name`].
    NameByAutomationId {
        /// The element's UI Automation identifier.
        automation_id: String,
    },
    /// Reports whether the lock key `key` (a key name of the control
    /// plane's vocabulary, such as `scrolllock`) is on, read independently
    /// of any screen reader. Answered by [`ReplyPayload::KeyToggled`].
    KeyToggled {
        /// The key's name.
        key: String,
    },
    /// Reports whether Windows' screen reader flag (`SPI_GETSCREENREADER`)
    /// is set, read independently of any screen reader. Answered by
    /// [`ReplyPayload::ScreenReaderFlag`].
    ScreenReaderFlag,
    /// Reads the local clock and formats it as a screen reader's time
    /// command does: the time without seconds and the date in the long
    /// format, each in the user's own locale formats (`GetTimeFormatEx`
    /// with `TIME_NOSECONDS` and `GetDateFormatEx` with `DATE_LONGDATE`).
    /// When the next minute is due within `turn_within_ms`, it first waits
    /// for the minute to turn, on a waitable timer set for that minute, so
    /// a test that acts at once reads the same minute. Answered by
    /// [`ReplyPayload::LocalClock`].
    LocalClock {
        /// How close to the next minute a read waits for it to turn, in
        /// milliseconds.
        turn_within_ms: u64,
    },
    /// Waits up to `timeout_ms`, on the job's own messages, for a process
    /// whose image is `image` (such as `verbatim-listener.exe`) and whose
    /// id is not in `known` to have joined the job of the process `pid` the
    /// agent launched and still be running: how a test knows one of
    /// Verbatim's processes it ended has been replaced. Answered by
    /// [`ReplyPayload::Joined`].
    WaitForJobProcess {
        /// The launched process's OS pid.
        pid: u32,
        /// The image name of the process waited for.
        image: String,
        /// The processes of that image already known, which do not count.
        known: Vec<u32>,
        /// How long to wait, in milliseconds.
        timeout_ms: u64,
    },
    /// Reports the screen position of the character on line `line`, at
    /// `column`, both counted from zero, of the focused Win32 edit control
    /// (the focus of the foreground window's thread), as such a control
    /// gives it: `EM_LINEINDEX`, then `EM_POSFROMCHAR`, converted to screen
    /// coordinates. Answered by [`ReplyPayload::Position`].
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
    /// [`ReplyPayload::Position`].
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
    /// for up to `timeout_ms`. Answered by [`ReplyPayload::SwitcherItems`].
    SwitcherItems {
        /// How long to wait for an item of the list to have the focus.
        timeout_ms: u64,
    },
    /// Waits up to `timeout_ms` for the last line the focused UI Automation
    /// element shows (the last line of its text pattern's visible ranges
    /// with anything but white space on it, its trailing white space
    /// removed) to be `line`, reading it now and again at each of the
    /// element's text-changed and text-selection-changed events: how a
    /// terminal is seen to show its prompt, read from the terminal rather
    /// than the screen reader under test. Answered by
    /// [`ReplyPayload::LastShownLine`].
    WaitForLastShownLine {
        /// The line waited for.
        line: String,
        /// How long to wait, in milliseconds.
        timeout_ms: u64,
    },
    /// Waits up to `timeout_ms` for the caret's offset in the focused
    /// element's text, in characters from 0, a line's end as one, to be
    /// `want`. Answered by [`ReplyPayload::CaretOffset`].
    CaretOffset {
        /// The offset waited for.
        want: u32,
        /// How long to wait, in milliseconds.
        timeout_ms: u64,
    },
    /// Waits up to `timeout_ms` for the element with the focus to be named
    /// `name`. Answered by [`ReplyPayload::FocusNamed`].
    FocusNamed {
        /// The name waited for.
        name: String,
        /// How long to wait, in milliseconds.
        timeout_ms: u64,
    },
    /// Closes, through each tab's own close button, every tab of the Notepad
    /// window `window` that has no file, no unsaved change and no text, as
    /// UI Automation reads them, while the window is still owned by `pid`
    /// and of class `class`, waiting up to `timeout_ms` for each to go.
    /// Answered by [`ReplyPayload::TabsClosed`].
    CloseEmptyUntitledTabs {
        /// The window's handle ([`WindowInfo::window`]).
        window: u64,
        /// The process that owned it when it was found.
        pid: u32,
        /// Its class name when it was found.
        class: String,
        /// How long to wait for each tab to go, in milliseconds.
        timeout_ms: u64,
    },
    /// Lists the processes that have exited in the job of the process `pid`
    /// the agent launched (every process it started, and they started), in
    /// the order they exited: how a test finds that one of Verbatim's own
    /// processes ended while it ran. Answered by [`ReplyPayload::Exits`].
    JobExits {
        /// The launched process's OS pid.
        pid: u32,
    },
    /// Waits up to `timeout_ms` for every process in the job of the process
    /// `pid` the agent launched to have exited, on the job's own messages,
    /// and lists every exit in the job in the order they happened: how a
    /// test checks that Verbatim left none of its processes behind, and how
    /// each one ended. Answered by [`ReplyPayload::Exits`]; fails, naming
    /// the processes still running, when the wait runs out.
    WaitForJobEmpty {
        /// The launched process's OS pid.
        pid: u32,
        /// How long to wait, in milliseconds.
        timeout_ms: u64,
    },
    /// Reports, and forgets, every Windows Terminal window shown since the
    /// last such request by a process outside the jobs of every process the
    /// agent launched: a console handed to the default terminal
    /// application, or anything else reaching the user's own Windows
    /// Terminal. The first request starts the watch and reports nothing.
    /// Answered by [`ReplyPayload::TerminalWindows`].
    TakeForeignTerminalWindows,
    /// Waits up to `timeout_ms` for process `pid` to exit, on its process
    /// handle. Answered by [`ReplyPayload::ProcessStatus`]: still running
    /// when the wait ran out.
    WaitForExit {
        /// The OS process id.
        pid: u32,
        /// How long to wait, in milliseconds.
        timeout_ms: u64,
    },
    /// Waits up to `timeout_ms` for a file to exist, checking again each
    /// time Windows reports a change in its folder. Answered by
    /// [`ReplyPayload::FileExists`].
    WaitForFile {
        /// Path to the file, agent-local.
        path: String,
        /// How long to wait, in milliseconds.
        timeout_ms: u64,
    },
    /// Creates a named, manual-reset event, not yet set, which a process
    /// the agent launches later can open by name and set when it has
    /// reached a point a test waits for, such as Verbatim being ready for
    /// input. The agent keeps it until [`Request::WaitForEvent`] has waited
    /// on it. Answered by [`ReplyPayload::EventCreated`].
    CreateEvent {
        /// The event's name, such as `Local\verbatim-e2e-ready-1`.
        name: String,
    },
    /// Waits up to `timeout_ms` for the event [`Request::CreateEvent`]
    /// made to be set, or for process `pid` to exit first, and then
    /// forgets the event. Answered by [`ReplyPayload::EventWait`].
    WaitForEvent {
        /// The event's name.
        name: String,
        /// The process expected to set it.
        pid: u32,
        /// How long to wait, in milliseconds.
        timeout_ms: u64,
    },
    /// Reports the foreground window and the visible top-level windows, so
    /// a test can check the state it starts from and say what held the
    /// foreground when an assertion fails. Answered by
    /// [`ReplyPayload::ForegroundInfo`].
    ForegroundInfo,
    /// Records the wait chain (Windows' Wait Chain Traversal) of the thread
    /// owning each window in `windows`, and of each thread of each process
    /// in `pids` that owns a top-level window, or of every thread of one
    /// that owns none, each thread once; a process that has exited has one
    /// chain saying so. What a thread that stopped answering waits on, for
    /// the report of a window that did not open or take the foreground in
    /// time. Answered by [`ReplyPayload::WaitChains`], or by
    /// [`Frame::Error`] when the chains are not read within 10 seconds.
    WaitChains {
        /// Window handles, as [`WindowInfo::window`] reports them.
        windows: Vec<u64>,
        /// OS process ids.
        pids: Vec<u32>,
    },
    /// Sends a close request to every visible top-level window whose title
    /// contains `title_contains`, cloaked ones aside, and waits up to
    /// `timeout_ms` for them to go. Answered by
    /// [`ReplyPayload::WindowsClosed`].
    CloseWindows {
        /// Text the windows' titles contain.
        title_contains: String,
        /// How long to wait for them to close, in milliseconds.
        timeout_ms: u64,
    },
    /// Sends a close request to every shown top-level window (visible,
    /// titled, and not cloaked, owned ones included) of process `pid`, and
    /// waits up to `timeout_ms` for them to go, whatever their titles.
    /// Refused unless `pid` is in the job of a program the agent launched,
    /// so a process shared with windows that are not the scenario's, such
    /// as File Explorer's, is never closed this way. Answered by
    /// [`ReplyPayload::WindowsClosed`].
    CloseProcessWindows {
        /// The process whose windows are closed.
        pid: u32,
        /// How long to wait for them to close, in milliseconds.
        timeout_ms: u64,
    },
    /// Records what a launched process is doing when its window did not
    /// appear in time: its processor time, the modules it has loaded, and
    /// a minidump with its threads' information written to `dump_path`.
    /// Answered by [`ReplyPayload::ProcessDiagnostics`], or by
    /// [`Frame::Error`] when they are not read within `timeout_ms`.
    ProcessDiagnostics {
        /// The process.
        pid: u32,
        /// Where to write the minidump, agent-local.
        dump_path: String,
        /// How long the reading may take, in milliseconds.
        timeout_ms: u64,
    },
    /// Records the machine's load: its processor and memory use, its
    /// disks' queue, and the processes that spent the most processor time
    /// over `interval_ms`, with every Desktop Window Manager process
    /// (`dwm.exe`). Read with no window or UI call, so a frozen desktop
    /// cannot hold it up; each part not read within `timeout_ms` says so.
    /// Answered by [`ReplyPayload::RunnerLoad`].
    RunnerLoad {
        /// How long the processor and disk figures are sampled over, in
        /// milliseconds.
        interval_ms: u64,
        /// How long the whole reading may take, in milliseconds.
        timeout_ms: u64,
    },
    /// Sends a close request to one window by its handle, while it is still
    /// shown and still owned by process `pid` with class `class`, so a handle
    /// Windows has given another window since is left alone, and waits up to
    /// `timeout_ms` for it to go, whatever its title has become. Refused
    /// when the window is in this connection's baseline
    /// ([`Request::RecordWindows`]), or this connection recorded none: a
    /// window open before the scenario started is never the scenario's,
    /// and every File Explorer folder window has the same process and
    /// class. Answered by [`ReplyPayload::WindowsClosed`], `remaining`
    /// holding the window when it is still shown.
    CloseWindow {
        /// The window's handle ([`WindowInfo::window`]).
        window: u64,
        /// The process that owned it when it was found.
        pid: u32,
        /// Its class name when it was found.
        class: String,
        /// How long to wait for it to close, in milliseconds.
        timeout_ms: u64,
    },
    /// Records every top-level window there is, shown, hidden, or cloaked,
    /// each by its handle, process, and class, as the baseline of the
    /// scenario about to start: no window in it is the scenario's. The
    /// baseline belongs to this connection, and outlives the test process
    /// only as the windows an abandoned scenario left
    /// ([`Request::CloseAbandonedWindows`]). Refused while another
    /// scenario's baseline is held, or an abandoned scenario's windows are
    /// not yet closed. Answered by [`ReplyPayload::WindowsRecorded`].
    RecordWindows,
    /// At a scenario's cleanup, after its own closing steps: waits up to
    /// `timeout_ms`, on window events, for every shown top-level window
    /// (visible, titled, and not cloaked, owned ones included, as for
    /// [`Request::CloseWindows`]) that is not in this connection's baseline
    /// to be gone, and reports those still shown, closing none. The
    /// baseline is forgotten when none is left; when some are, it is kept,
    /// so that once this connection ends they are the windows an abandoned
    /// scenario left. Refused when this connection recorded no baseline.
    /// Answered by [`ReplyPayload::NewWindows`].
    WaitForNewWindowsGone {
        /// How long to wait, in milliseconds.
        timeout_ms: u64,
    },
    /// At a scenario's start: closes, by handle, the windows an abandoned
    /// scenario left, one whose connection ended while its baseline was
    /// still held, because its test process was killed before its cleanup
    /// or its cleanup found windows open. Those are the shown windows that
    /// were not in its baseline when its connection ended, and only those
    /// still shown are closed. Waits up to `timeout_ms` for a scenario
    /// still watched on another connection to end, and then up to
    /// `timeout_ms` for the windows to go. Answered by
    /// [`ReplyPayload::AbandonedWindows`]; empty when no scenario was
    /// abandoned.
    CloseAbandonedWindows {
        /// How long each wait may take, in milliseconds.
        timeout_ms: u64,
    },
    /// Writes a small file, creating or replacing it and any missing parent
    /// directories: a test's own document for an application to open, or a
    /// folder of files, named so its window can be told apart.
    /// Answered by [`ReplyPayload::FileWritten`].
    WriteFile {
        /// Path to the file, agent-local.
        path: String,
        /// The contents, base64 encoded.
        data_base64: String,
    },
    /// Deletes a file a test wrote with [`Request::WriteFile`], such as a
    /// harness document once its window has closed. A file that does not
    /// exist is not an error. Answered by [`ReplyPayload::FileDeleted`].
    DeleteFile {
        /// Path to the file, agent-local.
        path: String,
    },
    /// Deletes a folder a test laid out with [`Request::WriteFile`], with
    /// everything in it, such as a harness folder once the window that used
    /// it has closed. A folder that does not exist is not an error.
    /// Answered by [`ReplyPayload::FolderDeleted`].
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
    /// above a size limit documented on [`ReplyPayload::FileContents`].
    ReadFile {
        /// Path to the file, agent-local.
        path: String,
    },
    /// Reads part of a file of any size, base64-encoded: at most
    /// `MAX_READ_FILE_BYTES` (see the agent's `files` module) from `offset`,
    /// answered by [`ReplyPayload::FileContents`], empty past the end. For
    /// files too large for [`Request::ReadFile`], such as recordings.
    ReadFileChunk {
        /// Path to the file, agent-local.
        path: String,
        /// Where in the file to start reading.
        offset: u64,
    },
    /// Lists the names of the files directly inside a directory, so a test
    /// can fetch logs whose names it cannot know in advance. Answered by
    /// [`ReplyPayload::FileNames`].
    ListFiles {
        /// Path to the directory, agent-local.
        path: String,
    },
    /// Lists the names of the folders directly inside a directory, so a
    /// test can find the folders an earlier run left behind. Answered by
    /// [`ReplyPayload::FileNames`], holding the folders' names.
    ListFolders {
        /// Path to the directory, agent-local.
        path: String,
    },
    /// Synthesizes real OS keyboard input with `SendInput`, in the key-name
    /// vocabulary of the control plane's `SendKeys`, whose parser and
    /// injection this reuses. Exists so a screen reader other than Verbatim
    /// (NVDA, for a transcript) can be driven with no Verbatim running.
    /// Every name is validated before any key is sent. Answered by
    /// [`ReplyPayload::KeysSent`].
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
    /// [`ReplyPayload::KeysSent`].
    PressKey {
        /// The key's name, one key, in the `SendKeys` vocabulary.
        key: String,
    },
    /// Releases a key [`Request::PressKey`] pressed on this connection;
    /// refused for a key it does not hold. Answered by
    /// [`ReplyPayload::KeysSent`].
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
    /// key is sent. Answered by [`ReplyPayload::TextTyped`].
    TypeText {
        /// The text to type.
        text: String,
    },
    /// As [`Request::SendKeys`], but each stroke is injected on its own,
    /// `interval_ms` after the one before it, timed by a high-resolution
    /// waitable timer: a measurement workload's rate of key presses, such
    /// as auto-repeat's, not a wait for evidence. Every name is validated
    /// before any key is sent. Answered by [`ReplyPayload::KeysSent`] once
    /// the last stroke is sent.
    SendKeysPaced {
        /// Key strokes in order, each a plus-joined combination such as
        /// `shift+tab`.
        keys: Vec<String>,
        /// Milliseconds from one stroke to the next.
        interval_ms: u32,
    },
    /// Holds one key down as a keyboard's auto-repeat does: its press, then
    /// `repeats` more presses with no release between them, the first
    /// `delay_ms` after the press and each later one `interval_ms` after the
    /// one before, then its release `interval_ms` after the last, each
    /// numbered for the harness like a key stroke and paced as
    /// [`Request::SendKeysPaced`] paces its strokes. Answered by
    /// [`ReplyPayload::KeysSent`], with the release's number, once the
    /// release is sent.
    RepeatKey {
        /// The key's name, one key, in the `SendKeys` vocabulary.
        key: String,
        /// Milliseconds from the press to the first repeat.
        delay_ms: u32,
        /// Milliseconds from one repeat to the next, and from the last to
        /// the release.
        interval_ms: u32,
        /// How many presses follow the first before the release.
        repeats: u32,
    },
    /// As [`Request::TypeText`], each character typed `interval_ms` after
    /// the one before it, as [`Request::SendKeysPaced`] paces its strokes.
    /// Every character is checked before any is typed. Answered by
    /// [`ReplyPayload::TextTyped`] once the last character is typed.
    TypeTextPaced {
        /// The text to type.
        text: String,
        /// Milliseconds from one character to the next.
        interval_ms: u32,
    },
    /// Asks the agent to stop speaking this protocol on this connection and
    /// instead relay raw bytes to and from Verbatim's control-plane named
    /// pipe. After the reply to this request, the connection is a raw
    /// tunnel: the caller must switch to the control protocol's own
    /// framing immediately, starting with its own `Hello`.
    OpenControlTunnel,
}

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
    /// Answer to [`Request::LaunchProcess`].
    Launched {
        /// The spawned process's OS pid.
        pid: u32,
        /// Whether Windows let the agent allow the process to take the
        /// foreground with its first window, as a program a user starts
        /// may (`AllowSetForegroundWindow`). It does when the agent may set
        /// the foreground itself, such as when it injected the last input.
        foreground_allowed: bool,
        /// The pids named to the process as ones to ignore
        /// (`ignore_foreign_terminals`), empty otherwise.
        #[serde(default)]
        ignored: Vec<u32>,
    },
    /// Answer to [`Request::WriteStdin`]: the text was written.
    StdinWritten,
    /// Answer to [`Request::KillProcess`].
    Killed(KillOutcome),
    /// Answer to [`Request::EndLaunch`].
    LaunchEnd(LaunchEnd),
    /// Answer to [`Request::EndLaunchedProcess`].
    LaunchedProcessEnd(LaunchedProcessEnd),
    /// Answer to [`Request::EndLaunched`]: how many launched processes were
    /// still running and were ended.
    EndedLaunched {
        /// Count of processes ended.
        ended: u32,
    },
    /// Answer to [`Request::ChildProcesses`].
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
    /// Answer to [`Request::CreateEvent`].
    EventCreated,
    /// Answer to [`Request::FocusedElement`].
    Focused(FocusedElement),
    /// Answer to [`Request::FocusByAutomationId`].
    Children {
        /// How many children the focused element has.
        count: u32,
    },
    /// Answer to [`Request::KeyToggled`].
    KeyToggled {
        /// Whether the key is on.
        on: bool,
    },
    /// Answer to [`Request::ScreenReaderFlag`].
    ScreenReaderFlag {
        /// Whether the flag is set.
        on: bool,
    },
    /// Answer to [`Request::LocalClock`].
    LocalClock {
        /// The time, without seconds, in the locale's format.
        time: String,
        /// The date, in the locale's long format.
        date: String,
    },
    /// Answer to [`Request::WaitForJobProcess`]: the process that joined.
    Joined {
        /// Its OS pid.
        pid: u32,
    },
    /// Answer to [`Request::EditCharacterPosition`] and
    /// [`Request::UiaCharacterPosition`]: a point on the screen.
    Position {
        /// The horizontal coordinate.
        x: i32,
        /// The vertical coordinate.
        y: i32,
    },
    /// Answer to [`Request::SwitcherItems`].
    SwitcherItems {
        /// The items, in the list's order.
        items: Vec<SwitcherItem>,
    },
    /// Answer to [`Request::WaitForLastShownLine`].
    LastShownLine {
        /// Whether the line waited for was shown when the wait ended.
        met: bool,
        /// The last line read, empty when nothing was shown.
        last: String,
    },
    /// Answer to [`Request::CaretOffset`].
    CaretOffset {
        /// The last offset read.
        offset: u32,
    },
    /// Answer to [`Request::FocusNamed`].
    FocusNamed {
        /// The last name read.
        name: String,
    },
    /// Answer to [`Request::CloseEmptyUntitledTabs`].
    TabsClosed {
        /// How many tabs were closed.
        closed: u32,
    },
    /// Answer to [`Request::ProcessDiagnostics`].
    ProcessDiagnostics(ProcessDiagnostics),
    /// Answer to [`Request::RunnerLoad`].
    RunnerLoad(RunnerLoad),
    /// Answer to [`Request::ControlledItems`].
    ControlledItems {
        /// The size of the set the controlled element's first child
        /// reports (its `SizeOfSet` property).
        count: u32,
        /// The names of its first children, as many as asked for, or all
        /// of them when it has fewer.
        names: Vec<String>,
    },
    /// Answer to [`Request::NameByAutomationId`].
    Name {
        /// The element's name.
        name: String,
    },
    /// Answer to [`Request::TakeForeignTerminalWindows`].
    TerminalWindows {
        /// The windows shown, in the order they were shown.
        windows: Vec<WindowInfo>,
    },
    /// Answer to [`Request::JobExits`] and [`Request::WaitForJobEmpty`].
    Exits {
        /// The processes that exited, oldest first.
        exits: Vec<ProcessExit>,
    },
    /// Answer to [`Request::WaitForEvent`].
    EventWait(EventOutcome),
    /// Answer to [`Request::WaitForExit`].
    ProcessStatus(ProcessState),
    /// Answer to [`Request::SetForeground`]: the window in front, or the
    /// step that failed.
    Foreground(ForegroundOutcome),
    /// Answer to [`Request::WaitForUiaAnswer`].
    UiaRoot(UiaRootAnswer),
    /// Answer to [`Request::SessionInfo`].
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
    /// Answer to [`Request::ForegroundInfo`].
    ForegroundInfo(ForegroundInfo),
    /// Answer to [`Request::WaitChains`].
    WaitChains {
        /// The chains, windows' first, in the order asked for.
        chains: Vec<WaitChain>,
    },
    /// Answer to [`Request::CloseWindows`], [`Request::CloseProcessWindows`]
    /// and [`Request::CloseWindow`]: the windows asked to close that were
    /// still shown when the wait ended, as they were then; empty means
    /// every one closed.
    WindowsClosed {
        /// Windows still shown.
        remaining: Vec<WindowInfo>,
    },
    /// Answer to [`Request::RecordWindows`].
    WindowsRecorded {
        /// How many top-level windows the baseline holds.
        count: u32,
    },
    /// Answer to [`Request::WaitForNewWindowsGone`].
    NewWindows {
        /// The shown windows not in the baseline that were still shown
        /// when the wait ended; empty means the scenario left none.
        remaining: Vec<WindowInfo>,
    },
    /// Answer to [`Request::CloseAbandonedWindows`].
    AbandonedWindows {
        /// The windows the abandoned scenario left that were still shown,
        /// each asked to close, as they were before the close.
        found: Vec<WindowInfo>,
        /// Those still shown when the wait ended.
        remaining: Vec<WindowInfo>,
    },
    /// Answer to [`Request::WriteFile`].
    FileWritten,
    /// Answer to [`Request::DeleteFile`].
    FileDeleted,
    /// Answer to [`Request::DeleteFolder`].
    FolderDeleted,
    /// Answer to [`Request::ListFiles`]: the names of the files directly
    /// inside the directory, sorted; subdirectories are left out. Answer to
    /// [`Request::ListFolders`] too, holding the subdirectories' names
    /// instead, sorted.
    FileNames {
        /// The file names, without the directory.
        names: Vec<String>,
    },
    /// Answer to [`Request::SendKeys`] and [`Request::SendKeysPaced`]:
    /// every key was injected; and to [`Request::PressKey`] and
    /// [`Request::ReleaseKey`]: the key's transition was.
    KeysSent {
        /// The number the last key stroke carried
        /// (`verbatim_input::harness`), which Verbatim reports once it has
        /// handled it.
        input: u64,
    },
    /// Answer to [`Request::TypeText`] and [`Request::TypeTextPaced`]:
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

/// What [`Request::KillProcess`] ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KillReach {
    /// A launch's process with everything in its job; any other process
    /// alone.
    Job,
    /// The process alone, a launch's job left running.
    ProcessAlone,
}

/// Outcome of [`Request::KillProcess`], distinguishing "terminated it" from
/// "it was already gone" — both success, deterministically reported rather
/// than folding the second case into an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KillOutcome {
    /// The process was running and was terminated.
    Terminated,
    /// The process had already exited; there was nothing to terminate.
    AlreadyExited,
}

/// Answer to [`Request::EndLaunch`].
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

/// Answer to [`Request::EndLaunchedProcess`].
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

/// Answer to [`Request::WaitForExit`].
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

/// Answer to [`Request::WaitForUiaAnswer`]: what the window answered UI
/// Automation's question, or why it did not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiaRootAnswer {
    /// The window's thread answered `answer`: `0x10000` for a window with a
    /// UI Automation provider, as WPF's are, and 0 for one with none.
    Answered {
        /// The window's result.
        answer: i64,
    },
    /// The window's thread did not answer within `limit_ms`.
    TimedOut {
        /// How long the answer was waited for.
        limit_ms: u64,
    },
    /// The message failed otherwise, as for a window or thread that is
    /// gone, with Windows' description of the error.
    Failed {
        /// Windows' message for the error.
        error: String,
    },
}

/// Answer to [`Request::SetForeground`]: the window in front, or the
/// step of bringing it forward that failed, so that a failure names its
/// cause rather than only that the window is not in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ForegroundOutcome {
    /// The window is the foreground window.
    InFront,
    /// The minimize of a restored window not in front could not be posted
    /// to the window, as for a handle no longer valid.
    MinimizeNotPosted,
    /// The window did not handle the posted minimize within `limit_ms`:
    /// its thread was not answering messages.
    NotMinimized {
        /// How long the minimize was waited for.
        limit_ms: u64,
    },
    /// The restore of the minimized window could not be posted to it.
    RestoreNotPosted,
    /// The window did not handle the posted restore within `limit_ms`:
    /// its thread was not answering messages.
    NotRestored {
        /// How long the restore was waited for.
        limit_ms: u64,
    },
    /// `SetForegroundWindow` refused the window, and it is not in front.
    Refused,
    /// `SetForegroundWindow` accepted the window, but it was not in front
    /// within `limit_ms`.
    NotInFront {
        /// How long the window was waited for in front.
        limit_ms: u64,
    },
}

impl ForegroundOutcome {
    /// Whether the window is the foreground window.
    #[must_use]
    pub fn in_front(self) -> bool {
        self == Self::InFront
    }

    /// What happened, as a failure message says it.
    #[must_use]
    pub fn describe(self) -> String {
        match self {
            Self::InFront => "it is in front".to_owned(),
            Self::MinimizeNotPosted => {
                "the minimize before its restore could not be posted to it".to_owned()
            }
            Self::NotMinimized { limit_ms } => format!(
                "it did not handle the minimize before its restore within {limit_ms} ms, so it was not answering messages"
            ),
            Self::RestoreNotPosted => "its restore could not be posted to it".to_owned(),
            Self::NotRestored { limit_ms } => format!(
                "it did not handle its restore within {limit_ms} ms, so it was not answering messages"
            ),
            Self::Refused => "SetForegroundWindow refused it".to_owned(),
            Self::NotInFront { limit_ms } => format!(
                "SetForegroundWindow accepted it, but it was not in front within {limit_ms} ms"
            ),
        }
    }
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

/// A top-level window, as [`ForegroundInfo`] reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent fact about the window"
)]
pub struct WindowInfo {
    /// The window's handle, for [`Request::SetForeground`].
    pub window: u64,
    /// The OS process id of the process that owns it.
    pub pid: u32,
    /// The window's title.
    pub title: String,
    /// The window's class name.
    pub class: String,
    /// The executable file name of the process that owns it.
    pub image: String,
    /// Whether the window is cloaked (DWM hides it although it may hold the
    /// foreground, as the Start menu's search window can after it closes).
    pub cloaked: bool,
    /// Whether the window is minimized.
    pub minimized: bool,
    /// Whether Windows judges the window not responding: its thread has
    /// not taken a message for five seconds (`IsHungAppWindow`). Keys sent
    /// to it wait unread, and go to whichever window is in front when they
    /// are finally read, or when it closes.
    #[serde(default)]
    pub hung: bool,
    /// Whether the window has the `WS_EX_NOACTIVATE` style, so Windows
    /// never brings it to the foreground, neither when it is clicked nor
    /// when the window in front is minimized or closed, as Windows 11's
    /// Widgets board's window has.
    #[serde(default)]
    pub no_activate: bool,
    /// Whether the window is hidden (`IsWindowVisible` is false). Every
    /// listed window is shown; the foreground window can be hidden, as a
    /// console window is between its creation and the console host's first
    /// `ShowWindow`, which can wait tens of seconds on the Desktop Window
    /// Manager (`books/dev/src/how-to/troubleshooting.md`).
    #[serde(default)]
    pub hidden: bool,
    /// The window that owns it at the root of its chain of owners, or its own
    /// handle when none does: a dialog's is the window it was opened from.
    pub root_owner: u64,
}

/// One thread's wait chain, as [`Request::WaitChains`] reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitChain {
    /// The window whose thread this is, when the chain was asked for a
    /// window; `None` for a process's thread.
    pub window: Option<u64>,
    /// The process the window belongs to, as Windows reports it, or the
    /// process asked for.
    pub pid: u32,
    /// The thread the chain starts at; 0 when none was found.
    pub thread: u32,
    /// The chain's nodes, starting at the thread itself: each thread waits
    /// on the object after it, and each object is owned by the thread
    /// after it. Windows reports at most 16.
    pub nodes: Vec<WaitNode>,
    /// Whether the chain loops back on itself: a deadlock.
    pub cycle: bool,
    /// Why the chain could not be read, such as access being denied to an
    /// elevated process's thread; `nodes` is then empty.
    pub error: Option<String>,
}

/// One node of a [`WaitChain`] (`WAITCHAIN_NODE_INFO`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitNode {
    /// What the node is.
    pub kind: WaitNodeKind,
    /// Its state.
    pub status: WaitNodeStatus,
    /// For a thread node, the thread.
    pub thread: Option<WaitThread>,
}

/// A thread in a [`WaitChain`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitThread {
    /// The OS process id of its process.
    pub pid: u32,
    /// Its OS thread id.
    pub thread: u32,
    /// Its process's executable file name; empty when it could not be read.
    pub image: String,
}

/// The kind of a [`WaitNode`] (`WCT_OBJECT_TYPE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaitNodeKind {
    /// A thread.
    Thread,
    /// A critical section.
    CriticalSection,
    /// A message sent to another thread's window (`SendMessage`).
    SendMessage,
    /// A mutex.
    Mutex,
    /// An ALPC call, a local RPC.
    Alpc,
    /// A COM call.
    Com,
    /// A COM activation.
    ComActivation,
    /// A wait on another thread's exit.
    ThreadWait,
    /// A wait on a process's exit.
    ProcessWait,
    /// Socket input or output.
    SocketIo,
    /// SMB input or output.
    SmbIo,
    /// An object Windows reports as of unknown kind.
    Unknown,
    /// A kind this vocabulary does not name, by its number.
    Other(i32),
}

/// The state of a [`WaitNode`] (`WCT_OBJECT_STATUS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaitNodeStatus {
    /// Access to the object was denied.
    NoAccess,
    /// A thread that is running.
    Running,
    /// A thread that is blocked.
    Blocked,
    /// Only the owning process is known.
    PidOnly,
    /// Only the owning process is known, and it is the RPC subsystem.
    PidOnlyRpcss,
    /// A lock held by a thread.
    Owned,
    /// A lock no thread holds.
    NotOwned,
    /// A lock abandoned by a thread that ended holding it.
    Abandoned,
    /// Windows reports the state as unknown.
    Unknown,
    /// Windows reports an error for the object.
    Error,
    /// A state this vocabulary does not name, by its number.
    Other(i32),
}

/// What [`Request::WaitForWindow`] waits for. Titles are matched as
/// containing the given text, the way a test names its own windows with a
/// marker of its run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowCondition {
    /// The foreground window is titled with `title_contains`, is not
    /// cloaked, and, when `unsaved` is set, marks unsaved changes (a title
    /// starting with `*`) or not, as it says.
    Foreground {
        /// Text the title contains.
        title_contains: String,
        /// Whether the title must mark unsaved changes, or must not.
        unsaved: Option<bool>,
    },
    /// A visible top-level window, minimized or not but not cloaked (kept
    /// by the window manager but not shown, as the Settings app keeps its
    /// closed window), is titled with `title_contains`.
    Present {
        /// Text the title contains.
        title_contains: String,
    },
    /// A visible top-level window, as for [`WindowCondition::Present`], is
    /// titled exactly `title`.
    TitledExactly {
        /// The whole title.
        title: String,
    },
    /// No visible top-level window is titled with `title_contains`, cloaked
    /// ones aside, as for [`WindowCondition::Present`].
    Absent {
        /// Text the title contains.
        title_contains: String,
    },
    /// Every visible top-level window that can be minimized is, or is
    /// cloaked, kept by the window manager but not shown.
    AllMinimized,
    /// The foreground window, not cloaked, belongs to a process of the
    /// executable `image`, compared without case, such as the reader's own
    /// process for its menu.
    ForegroundImage {
        /// The executable's file name.
        image: String,
    },
}

/// One item of the Alt+Tab switcher's list, for
/// [`Request::SwitcherItems`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitcherItem {
    /// Its name, its window's title.
    pub name: String,
    /// Its row, counted from one.
    pub row: u32,
    /// Its column, counted from one.
    pub column: u32,
    /// Its position in the list, counted from one.
    pub position: u32,
    /// How many items the list has.
    pub set_size: u32,
}

/// What a launched process was doing, for
/// [`Request::ProcessDiagnostics`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessDiagnostics {
    /// Whether it still runs, or its exit code.
    pub state: ProcessState,
    /// The processor time it has spent in user mode, in milliseconds;
    /// `None` when it could not be read.
    pub user_ms: Option<u64>,
    /// The processor time it has spent in kernel mode, in milliseconds.
    pub kernel_ms: Option<u64>,
    /// The full path of each module it has loaded, in load order.
    pub modules: Vec<String>,
    /// Why its modules could not be read, when they could not.
    pub modules_error: Option<String>,
    /// Why the minidump could not be written; `None` when it was.
    pub dump_error: Option<String>,
    /// How long the reading took, the minidump's writing included, in
    /// milliseconds.
    pub elapsed_ms: u64,
}

/// The machine's load, for [`Request::RunnerLoad`]: each part, or why it
/// was not read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunnerLoad {
    /// The physical memory and commit in use.
    pub memory: Result<MemoryLoad, String>,
    /// Processor use over the interval, system-wide and by process.
    pub processor: Result<ProcessorLoad, String>,
    /// The disks' queue.
    pub disk: Result<DiskQueue, String>,
    /// Every running Windows service and the process it runs in, so a
    /// busy `svchost.exe` among [`ProcessorLoad::top`] is named by its
    /// services.
    pub services: Result<Vec<RunningService>, String>,
    /// How long the reading took, in milliseconds.
    pub elapsed_ms: u64,
}

/// A running Windows service, for [`RunnerLoad::services`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunningService {
    /// Its service name, such as `wuauserv`.
    pub name: String,
    /// The id of the process it runs in.
    pub pid: u32,
}

/// The machine's memory use, for [`RunnerLoad`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryLoad {
    /// The share of physical memory in use, in percent.
    pub load_percent: u32,
    /// Physical memory in all, in megabytes.
    pub total_mb: u64,
    /// Physical memory available, in megabytes.
    pub available_mb: u64,
    /// The commit limit, in megabytes.
    pub commit_limit_mb: u64,
    /// The commit available, in megabytes.
    pub commit_available_mb: u64,
}

/// Processor use over an interval, for [`RunnerLoad`]. Shares are of the
/// whole machine, every logical processor together, in tenths of a
/// percent, as Task Manager gives them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessorLoad {
    /// How long the interval was, in milliseconds.
    pub interval_ms: u64,
    /// The share of the machine's processor time spent busy.
    pub busy_tenths: u32,
    /// How many processes there were at the interval's end.
    pub processes: u32,
    /// The processes that spent the most processor time over the
    /// interval, the most first; the idle process left out.
    pub top: Vec<ProcessLoad>,
    /// Every `dwm.exe`, the Desktop Window Manager, one per session.
    pub dwm: Vec<ProcessLoad>,
}

/// One process's use, for [`ProcessorLoad`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessLoad {
    /// Its image name, such as `MsMpEng.exe`.
    pub name: String,
    /// Its process id.
    pub pid: u32,
    /// Its share of the machine's processor time over the interval.
    pub processor_tenths: u32,
    /// The processor time it has spent since it started, user and kernel
    /// together, in milliseconds.
    pub processor_ms: u64,
    /// Its working set, in kilobytes.
    pub working_set_kb: u64,
    /// How many threads it has.
    pub threads: u32,
}

/// The disks' queue over an interval, all physical disks together, for
/// [`RunnerLoad`], in hundredths of a request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskQueue {
    /// The requests waiting or in service at the interval's end.
    pub current_hundredths: u32,
    /// The average of the requests waiting or in service over the
    /// interval.
    pub average_hundredths: u32,
}

/// The focused object as MSAA reports it, for
/// [`Request::FocusedElement`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusedElement {
    /// Its name.
    pub name: String,
    /// Its position in its list and how many items there are, when it is
    /// the focused item of a Win32 list view, or why there is none.
    pub position: ListPosition,
    /// Whether it is selected, when it can be.
    pub selected: Option<bool>,
}

/// The focused object's position in its Win32 list view, as
/// [`FocusedElement`] reports it, or why it has none, so a failure names
/// its cause.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ListPosition {
    /// The focused item's position, counting from one, and how many items
    /// the list has.
    At {
        /// The position, from one.
        position: i32,
        /// How many items the list has.
        count: i32,
    },
    /// The window the focused object is in is not a list view.
    NotListView {
        /// Its class name.
        class: String,
        /// Whether the focus was followed through as many windows as the
        /// agent follows, so the window read is the last it reached.
        hop_limit: bool,
    },
    /// The list view has no focused item (`LVM_GETNEXTITEM` answered -1).
    NoFocusedItem,
    /// The list view did not answer a message within `limit_ms`, or its
    /// thread was not responding.
    NotAnswering {
        /// The message, such as `LVM_GETNEXTITEM`.
        message: String,
        /// How long the answer was waited for.
        limit_ms: u64,
        /// The error `SendMessageTimeoutW` gave.
        error: String,
    },
}

impl ListPosition {
    /// What happened, as a failure message says it.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::At { position, count } => format!("item {position} of {count}"),
            Self::NotListView { class, hop_limit } => {
                let limit = if *hop_limit {
                    ", the last window the agent follows the focus into,"
                } else {
                    ""
                };
                format!(
                    "the focused object is in a window of class {class:?}{limit} not a list view"
                )
            }
            Self::NoFocusedItem => "the list view has no focused item".to_owned(),
            Self::NotAnswering {
                message,
                limit_ms,
                error,
            } => format!("the list view did not answer {message} within {limit_ms} ms: {error}"),
        }
    }
}

/// What became of the taskbar's Minimize All command, as
/// [`ReplyPayload::Minimized`] reports it: the windows it leaves restored
/// are minimized directly in any case, so this explains a failure rather
/// than deciding one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskbarCommand {
    /// The taskbar handled the command.
    Handled,
    /// There is no taskbar window (`Shell_TrayWnd`) to send it to.
    NoTaskbar,
    /// The taskbar did not handle it within `limit_ms`, or its thread was
    /// not responding.
    NotHandled {
        /// How long it was waited for.
        limit_ms: u64,
        /// The error `SendMessageTimeoutW` gave.
        error: String,
    },
}

impl TaskbarCommand {
    /// What happened, as a failure message says it.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Handled => "the taskbar handled its Minimize All command".to_owned(),
            Self::NoTaskbar => "there is no taskbar to send Minimize All to".to_owned(),
            Self::NotHandled { limit_ms, error } => format!(
                "the taskbar did not handle its Minimize All command within {limit_ms} ms: {error}"
            ),
        }
    }
}

/// Answer to [`Request::MinimizeAll`]: the desktop in front, or the step
/// of getting it there that failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MinimizeOutcome {
    /// Every window that can be minimized is, and the desktop holds the
    /// foreground.
    DesktopInFront,
    /// Not every window that can be minimized was within `limit_ms`, so
    /// the desktop was not given the foreground.
    NotMinimized {
        /// How long the windows were waited for.
        limit_ms: u64,
    },
    /// There is no desktop window (`Progman`) to give the foreground.
    NoDesktopWindow,
    /// `SetForegroundWindow` refused the desktop's window, and the desktop
    /// did not hold the foreground within `limit_ms`.
    Refused {
        /// How long the desktop was waited for in front.
        limit_ms: u64,
    },
    /// `SetForegroundWindow` accepted the desktop's window, but the
    /// desktop did not hold the foreground within `limit_ms`.
    NotInFront {
        /// How long the desktop was waited for in front.
        limit_ms: u64,
    },
}

impl MinimizeOutcome {
    /// What happened, as a failure message says it.
    #[must_use]
    pub fn describe(self) -> String {
        match self {
            Self::DesktopInFront => "the desktop is in front".to_owned(),
            Self::NotMinimized { limit_ms } => {
                format!("not every window was minimized within {limit_ms} ms")
            }
            Self::NoDesktopWindow => "every window was minimized, but there is no desktop \
                                      window (Progman) to bring forward"
                .to_owned(),
            Self::Refused { limit_ms } => format!(
                "every window was minimized, but SetForegroundWindow refused the desktop's \
                 window, and the desktop did not take the foreground within {limit_ms} ms"
            ),
            Self::NotInFront { limit_ms } => format!(
                "every window was minimized, and SetForegroundWindow accepted the desktop's \
                 window, but the desktop did not take the foreground within {limit_ms} ms"
            ),
        }
    }
}

/// A process, as [`Request::ChildProcesses`] reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessInfo {
    /// The OS process id.
    pub pid: u32,
    /// The executable file name, such as `verbatim-synth-host.exe`.
    pub image: String,
}

/// A process that exited in a launched process's job, as
/// [`Request::JobExits`] reports it.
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

/// How a [`Request::WaitForEvent`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventOutcome {
    /// The event was set.
    Signalled,
    /// The process exited first, with its exit code when it could be read.
    Exited {
        /// The exit code.
        exit_code: Option<i32>,
    },
    /// Neither happened within the timeout.
    TimedOut,
}

/// The answer to [`Request::ForegroundInfo`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForegroundInfo {
    /// The foreground window, `None` when there is none.
    pub foreground: Option<WindowInfo>,
    /// The visible, titled top-level windows, owned ones included, in Z
    /// order.
    pub windows: Vec<WindowInfo>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use verbatim_control::protocol::{read_message, write_message};

    #[test]
    fn requests_and_frames_round_trip() {
        let request = RequestEnvelope {
            id: 7,
            request: Request::LaunchProcess {
                command: "notepad.exe".to_owned(),
                args: vec![],
                working_dir: None,
                env: vec![("VERBATIM_TEST_AUDIO".to_owned(), "null".to_owned())],
                stderr_to: Some(r"C:\Verbatim\stderr-e2e.log".to_owned()),
                console_title: Some("A console".to_owned()),
                minimized: true,
                withhold_foreground: false,
                ignore_foreign_terminals: true,
                stdin_piped: true,
            },
        };
        let frame = Frame::Reply {
            to: 7,
            payload: ReplyPayload::Launched {
                pid: 4242,
                foreground_allowed: true,
                ignored: vec![29864, 31000],
            },
        };

        let mut buffer = Vec::new();
        write_message(&mut buffer, &request).expect("writes");
        write_message(&mut buffer, &frame).expect("writes");

        let mut reader = buffer.as_slice();
        let read_request: RequestEnvelope = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        let read_frame: Frame = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        assert_eq!(read_request, request);
        assert_eq!(read_frame, frame);
    }

    /// A `LaunchProcess` request written by an older client that predates
    /// `stderr_to` — the field must be optional on the wire so such a
    /// client stays compatible with a newer agent.
    #[test]
    fn launch_process_without_stderr_to_deserializes_as_none() {
        let json = r#"{"id":1,"request":{"LaunchProcess":{"command":"notepad.exe","args":[],"working_dir":null,"env":[]}}}"#;
        let mut buffer = json.as_bytes().to_vec();
        buffer.push(b'\n');
        let mut reader = buffer.as_slice();
        let envelope: RequestEnvelope = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        match envelope.request {
            Request::LaunchProcess { stderr_to, .. } => {
                assert_eq!(stderr_to, None);
            }
            other @ (Request::Hello { .. }
            | Request::WriteStdin { .. }
            | Request::KillProcess { .. }
            | Request::EndLaunched { .. }
            | Request::EndLaunch { .. }
            | Request::EndLaunchedProcess { .. }
            | Request::ChildProcesses { .. }
            | Request::SetForeground { .. }
            | Request::WaitForUiaAnswer { .. }
            | Request::WaitForWindow { .. }
            | Request::MinimizeAll { .. }
            | Request::FocusedElement
            | Request::FocusByAutomationId { .. }
            | Request::ControlledItems { .. }
            | Request::NameByAutomationId { .. }
            | Request::KeyToggled { .. }
            | Request::ScreenReaderFlag
            | Request::LocalClock { .. }
            | Request::WaitForJobProcess { .. }
            | Request::EditCharacterPosition { .. }
            | Request::UiaCharacterPosition { .. }
            | Request::SwitcherItems { .. }
            | Request::WaitForLastShownLine { .. }
            | Request::CaretOffset { .. }
            | Request::FocusNamed { .. }
            | Request::CloseEmptyUntitledTabs { .. }
            | Request::JobExits { .. }
            | Request::WaitForJobEmpty { .. }
            | Request::TakeForeignTerminalWindows
            | Request::WaitForExit { .. }
            | Request::WaitForFile { .. }
            | Request::CreateEvent { .. }
            | Request::WaitForEvent { .. }
            | Request::ForegroundInfo
            | Request::WaitChains { .. }
            | Request::CloseWindows { .. }
            | Request::CloseProcessWindows { .. }
            | Request::ProcessDiagnostics { .. }
            | Request::RunnerLoad { .. }
            | Request::CloseWindow { .. }
            | Request::RecordWindows
            | Request::WaitForNewWindowsGone { .. }
            | Request::CloseAbandonedWindows { .. }
            | Request::WriteFile { .. }
            | Request::DeleteFile { .. }
            | Request::DeleteFolder { .. }
            | Request::SessionInfo
            | Request::ReadFile { .. }
            | Request::ReadFileChunk { .. }
            | Request::ListFiles { .. }
            | Request::ListFolders { .. }
            | Request::SendKeys { .. }
            | Request::PressKey { .. }
            | Request::ReleaseKey { .. }
            | Request::TypeText { .. }
            | Request::SendKeysPaced { .. }
            | Request::RepeatKey { .. }
            | Request::TypeTextPaced { .. }
            | Request::OpenControlTunnel) => panic!("expected LaunchProcess, got {other:?}"),
        }
    }

    #[test]
    fn kill_and_status_and_session_info_round_trip() {
        let messages = [
            Frame::Reply {
                to: 1,
                payload: ReplyPayload::Killed(KillOutcome::AlreadyExited),
            },
            Frame::Reply {
                to: 2,
                payload: ReplyPayload::ProcessStatus(ProcessState::Exited { exit_code: Some(0) }),
            },
            Frame::Reply {
                to: 3,
                payload: ReplyPayload::SessionInfo(SessionInfo {
                    session_id: 1,
                    interactive_window_station: true,
                    input_desktop_name: Some("Default".to_owned()),
                }),
            },
        ];

        let mut buffer = Vec::new();
        for message in &messages {
            write_message(&mut buffer, message).expect("writes");
        }
        let mut reader = buffer.as_slice();
        for expected in &messages {
            let read: Frame = read_message(&mut reader)
                .expect("reads")
                .expect("not end of stream");
            assert_eq!(&read, expected);
        }
    }

    #[test]
    fn type_text_round_trips() {
        let request = RequestEnvelope {
            id: 11,
            request: Request::TypeText {
                text: "echo hello".to_owned(),
            },
        };
        let frame = Frame::Reply {
            to: 11,
            payload: ReplyPayload::TextTyped { input: 4 },
        };

        let mut buffer = Vec::new();
        write_message(&mut buffer, &request).expect("writes");
        write_message(&mut buffer, &frame).expect("writes");

        let mut reader = buffer.as_slice();
        let read_request: RequestEnvelope = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        let read_frame: Frame = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        assert_eq!(read_request, request);
        assert_eq!(read_frame, frame);
    }

    #[test]
    fn the_paced_input_requests_round_trip() {
        let requests = [
            RequestEnvelope {
                id: 12,
                request: Request::SendKeysPaced {
                    keys: vec!["backspace".to_owned(), "shift+tab".to_owned()],
                    interval_ms: 33,
                },
            },
            RequestEnvelope {
                id: 13,
                request: Request::TypeTextPaced {
                    text: "echo hello".to_owned(),
                    interval_ms: 150,
                },
            },
        ];

        let mut buffer = Vec::new();
        for request in &requests {
            write_message(&mut buffer, request).expect("writes");
        }

        let mut reader = buffer.as_slice();
        for expected in &requests {
            let read: RequestEnvelope = read_message(&mut reader)
                .expect("reads")
                .expect("not end of stream");
            assert_eq!(&read, expected);
        }
    }

    #[test]
    fn the_scenario_window_checks_round_trip() {
        let left = WindowInfo {
            window: 0x0004_0a2e,
            pid: 5120,
            title: "e2e-stage".to_owned(),
            class: "CabinetWClass".to_owned(),
            image: "explorer.exe".to_owned(),
            cloaked: false,
            minimized: false,
            hung: false,
            no_activate: false,
            hidden: false,
            root_owner: 0x0004_0a2e,
        };
        let messages = [
            Frame::Reply {
                to: 1,
                payload: ReplyPayload::WindowsRecorded { count: 312 },
            },
            Frame::Reply {
                to: 2,
                payload: ReplyPayload::NewWindows {
                    remaining: vec![left.clone()],
                },
            },
            Frame::Reply {
                to: 3,
                payload: ReplyPayload::AbandonedWindows {
                    found: vec![left],
                    remaining: Vec::new(),
                },
            },
        ];
        let requests = [
            RequestEnvelope {
                id: 1,
                request: Request::RecordWindows,
            },
            RequestEnvelope {
                id: 2,
                request: Request::WaitForNewWindowsGone { timeout_ms: 15_000 },
            },
            RequestEnvelope {
                id: 3,
                request: Request::CloseAbandonedWindows { timeout_ms: 15_000 },
            },
        ];

        let mut buffer = Vec::new();
        for (request, frame) in requests.iter().zip(&messages) {
            write_message(&mut buffer, request).expect("writes");
            write_message(&mut buffer, frame).expect("writes");
        }
        let mut reader = buffer.as_slice();
        for (request, frame) in requests.iter().zip(&messages) {
            let read_request: RequestEnvelope = read_message(&mut reader)
                .expect("reads")
                .expect("not end of stream");
            let read_frame: Frame = read_message(&mut reader)
                .expect("reads")
                .expect("not end of stream");
            assert_eq!(&read_request, request);
            assert_eq!(&read_frame, frame);
        }
    }

    #[test]
    fn a_wait_chain_request_round_trips() {
        let request = RequestEnvelope {
            id: 14,
            request: Request::WaitChains {
                windows: vec![0x0004_0a2e],
                pids: vec![14224],
            },
        };
        let frame = Frame::Reply {
            to: 14,
            payload: ReplyPayload::WaitChains {
                chains: vec![
                    WaitChain {
                        window: Some(0x0004_0a2e),
                        pid: 14224,
                        thread: 5016,
                        nodes: vec![
                            WaitNode {
                                kind: WaitNodeKind::Thread,
                                status: WaitNodeStatus::Blocked,
                                thread: Some(WaitThread {
                                    pid: 9120,
                                    thread: 5016,
                                    image: "conhost.exe".to_owned(),
                                }),
                            },
                            WaitNode {
                                kind: WaitNodeKind::SendMessage,
                                status: WaitNodeStatus::Blocked,
                                thread: None,
                            },
                            WaitNode {
                                kind: WaitNodeKind::Other(42),
                                status: WaitNodeStatus::Other(17),
                                thread: None,
                            },
                        ],
                        cycle: true,
                        error: None,
                    },
                    WaitChain {
                        window: None,
                        pid: 14224,
                        thread: 7000,
                        nodes: Vec::new(),
                        cycle: false,
                        error: Some("Access is denied.".to_owned()),
                    },
                ],
            },
        };

        let mut buffer = Vec::new();
        write_message(&mut buffer, &request).expect("writes");
        write_message(&mut buffer, &frame).expect("writes");

        let mut reader = buffer.as_slice();
        let read_request: RequestEnvelope = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        let read_frame: Frame = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        assert_eq!(read_request, request);
        assert_eq!(read_frame, frame);
    }

    #[test]
    fn a_process_diagnostics_request_round_trips() {
        let request = RequestEnvelope {
            id: 15,
            request: Request::ProcessDiagnostics {
                pid: 14224,
                dump_path: r"C:\stage\launched-14224.dmp".to_owned(),
                timeout_ms: 60_000,
            },
        };
        let frame = Frame::Reply {
            to: 15,
            payload: ReplyPayload::ProcessDiagnostics(ProcessDiagnostics {
                state: ProcessState::Running,
                user_ms: Some(31_250),
                kernel_ms: None,
                modules: vec![
                    r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe".to_owned(),
                    r"C:\Windows\assembly\NativeImages_v4.0.30319_64\System.Windows.Forms\0f8d\System.Windows.Forms.ni.dll".to_owned(),
                ],
                modules_error: None,
                dump_error: Some("Access is denied.".to_owned()),
                elapsed_ms: 12_480,
            }),
        };

        let mut buffer = Vec::new();
        write_message(&mut buffer, &request).expect("writes");
        write_message(&mut buffer, &frame).expect("writes");

        let mut reader = buffer.as_slice();
        let read_request: RequestEnvelope = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        let read_frame: Frame = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        assert_eq!(read_request, request);
        assert_eq!(read_frame, frame);
    }

    /// A load request and its answer, one part read and two not, round
    /// trip.
    #[test]
    fn a_runner_load_request_round_trips() {
        let request = RequestEnvelope {
            id: 16,
            request: Request::RunnerLoad {
                interval_ms: 1_000,
                timeout_ms: 5_000,
            },
        };
        let dwm = ProcessLoad {
            name: "dwm.exe".to_owned(),
            pid: 1180,
            processor_tenths: 123,
            processor_ms: 48_200,
            working_set_kb: 91_340,
            threads: 22,
        };
        let frame = Frame::Reply {
            to: 16,
            payload: ReplyPayload::RunnerLoad(RunnerLoad {
                memory: Err("memory was not read within 5s".to_owned()),
                processor: Ok(ProcessorLoad {
                    interval_ms: 1_003,
                    busy_tenths: 974,
                    processes: 141,
                    top: vec![dwm.clone()],
                    dwm: vec![dwm],
                }),
                disk: Err("PdhAddEnglishCounterW failed: 0xC0000BB8".to_owned()),
                services: Ok(vec![RunningService {
                    name: "wuauserv".to_owned(),
                    pid: 4496,
                }]),
                elapsed_ms: 5_002,
            }),
        };

        let mut buffer = Vec::new();
        write_message(&mut buffer, &request).expect("writes");
        write_message(&mut buffer, &frame).expect("writes");

        let mut reader = buffer.as_slice();
        let read_request: RequestEnvelope = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        let read_frame: Frame = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        assert_eq!(read_request, request);
        assert_eq!(read_frame, frame);
    }

    #[test]
    fn a_window_wait_round_trips() {
        let request = RequestEnvelope {
            id: 9,
            request: Request::WaitForWindow {
                condition: WindowCondition::Foreground {
                    title_contains: "verbatim-e2e-notes".to_owned(),
                    unsaved: Some(false),
                },
                timeout_ms: 15_000,
            },
        };
        let frame = Frame::Reply {
            to: 9,
            payload: ReplyPayload::WindowState {
                met: true,
                desktop: ForegroundInfo {
                    foreground: None,
                    windows: Vec::new(),
                },
            },
        };

        let mut buffer = Vec::new();
        write_message(&mut buffer, &request).expect("writes");
        write_message(&mut buffer, &frame).expect("writes");

        let mut reader = buffer.as_slice();
        let read_request: RequestEnvelope = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        let read_frame: Frame = read_message(&mut reader)
            .expect("reads")
            .expect("not end of stream");
        assert_eq!(read_request, request);
        assert_eq!(read_frame, frame);
    }
}
