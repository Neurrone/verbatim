# verbatim-agent

The end-to-end suite's test agent. Runs inside the interactive session of
the machine Verbatim runs on, reached over loopback on a developer's
machine or a CI runner, or from another machine (`books/dev/src/how-to/e2e.md`, "Running against another machine"),
and is the only externally reachable doorway into that machine: host-side E2E
tests reach it over TCP to manage processes and to tunnel through to
Verbatim's own control-plane named pipe, which deliberately never listens
on the network itself (decision D8; `books/dev/src/explanation/architecture.md`, "Standing rules without a number").

The agent has no authentication: anyone who can reach its port can launch
and kill processes, read files, and drive Verbatim as the signed-in user.
It binds to loopback by default. `--bind-address` with another address
exposes it to that network, which is given only on a network no one else
shares, such as a VM's private virtual switch, an accepted risk (`books/dev/src/how-to/e2e.md`, "Running against another machine"). Stop it when the suite is done.

Public API:

- `protocol` — the agent's own wire vocabulary, versioned separately from
  the control plane's (`AGENT_PROTOCOL_VERSION`, currently 46) and framed
  with the same newline-JSON helpers the control plane uses
  (`verbatim_control::protocol::write_message`/`read_message`). Its pids
  are raw OS process ids naming a process a test is driving, not
  `verbatim_model::Pid`, which names an application Verbatim observes.
  `Hello` must come first and is refused on any version mismatch. The
  requests, by what they are for:
  - Processes: `LaunchProcess` and `LaunchVerbatim` (see below), `WriteStdin` (text written
    to the standard input of a child launched with `stdin_piped`, such as
    the `q` that stops a recording's ffmpeg cleanly), `KillProcess` (a
    launched child with everything in its job), `EndLaunched` (every process the
    agent launched that still runs, ended by its own handle: the
    pre-launch sweep, never by image name; it then waits, on the jobs' own
    messages and up to the time the request gives, for every process of
    each job it ended to have exited, so a staged file one of them held
    can be copied over once it answers, and answers with an error naming
    those still running when the wait runs out), `EndLaunch` (one launch at cleanup, its job waited on until empty and, if
    any process in it still runs, ended, only through the handles kept from its launch; a pid the agent
    no longer holds a launch for is reported exited and never opened, since
    it may name another process by then), `EndLaunchedProcess` (one
    process alone, such as the owner of a window a scenario left open,
    ended only when it is in the job of a program the agent launched,
    the one handle opened to it both checked against the jobs and ended;
    any other process, such as the owner's own Notepad, is answered
    `NotLaunched` and left running), `CloseEmptyUntitledTabs` (private
    `notepad` module: each tab of one Notepad window, still the process
    and class it was found with, that UI Automation names
    "Untitled. Unmodified." and whose document has no text, closed
    through its own "Close Tab" button and waited for on focus events
    until it has gone; each tab has its own document, so its text is read
    only once the tab is selected and the document shown is not one shown
    for another tab, and a tab whose document is not shown in time is
    left open and reported; it stops at the first such tab with text),
    `ChildProcesses` (the
    processes whose parent is a given pid, such as Verbatim's synthesizer
    host), `JobExits` (the processes that exited in a launched child's job,
    in order, with exit codes and whether the exit was abnormal: how a test
    finds that one of Verbatim's own processes ended while it ran),
    `WaitForJobEmpty` (a wait, on the job's own messages, until no process
    in a launched child's job runs, answered with every exit in the job:
    how a test checks that Verbatim left none of its processes behind and
    how each ended), `WaitForJobProcess` (a wait, on the job's own
    messages, until a process of an image, other than those known, runs
    in a launched child's job: how a test knows Verbatim replaced a
    process it ended), and `WaitForExit` (on the process handle, answered
    with whether the process still runs and, once it has exited, its exit
    code).
  - The desktop: `ForegroundInfo` (the foreground window and the visible
    top-level windows, each with its handle, owning pid, title, class,
    program, whether it is cloaked or minimized, whether Windows judges it not responding, `hung`, whether it has `WS_EX_NOACTIVATE`, so Windows never brings it to the foreground, `no_activate`, and whether it is hidden, `hidden`, which only the foreground window can be), `WaitChains` (private `wait_chain` module: the wait chain, read with Wait Chain Traversal in a synchronous session following chains out of the process, into COM and into critical sections, of the thread owning each window named, and of each thread of each process named that owns a top-level window, or of every thread of one that owns none, each thread once; each chain's nodes with their kind and state, a thread node with its pid, thread id and image name, whether the chain is a cycle, and the error instead when it cannot be read, such as access denied to an elevated process's thread; a named process that has exited, judged by the handle the agent holds for a child it launched so a reused pid never names another process, has one chain saying so with its exit code; the chains are read on a thread of their own, one session of the process at a time, since a session opened and closed while another read a chain crashed the process, and a request not answered within 10 seconds is answered with an error saying so, since Microsoft documents no bound on a synchronous session's call; it registers COM's call and activation state functions from `ole32.dll` once, so a COM wait is followed to the thread serving it), `SetForeground`
    (a window restored and not in front set as the foreground as it is
    while the agent may set it, otherwise minimized first, without
    activating another window; a minimized one restored, then
    `SetForegroundWindow`, injecting no input; the minimize and the
    restore are posted to the window's thread (`ShowWindowAsync`) and
    each waited for on the window's minimized state, a request that is
    not posted failing the call at once, and a request whose wait fails
    logged as still queued, to be carried out whenever the window
    answers; the answer, a `ForegroundOutcome`, is the window in front
    or the step that failed (a minimize or restore not posted, or not
    handled within the limit, or `SetForegroundWindow` refusing the
    window, or accepting it without the window coming to the front), so
    a failure names its cause; the window in front is waited for when
    `SetForegroundWindow` accepts it and read at once when it refuses;
    each call logs, at info, the window's title and when each
    step finished, measured from the call's start: the minimize requested
    and observed, the restore observed, and `SetForegroundWindow`'s
    answer, with whether it accepted the window and whether the window
    was then in front),
    `CaretOffset` and `FocusNamed` (private `evidence`
    module: where the focused edit's caret is, and the focused element's
    name, each waited for on UI Automation's events until it is the one a
    scenario's step names; an element that has gone is waited past. The
    caret's focus is read once, since the step's input went to a text
    the reader reported focused. A classic edit control, `Edit` or a
    class that normalizes to it such as a Windows Forms text box, is read
    by its own messages, `EM_GETSEL` and `WM_GETTEXT`, waking on its
    thread's `WinEvent`s (`focus::ClassicEdit`), since the agent's UI
    Automation client is served such an edit by the MSAA proxy, with no
    text pattern; any other focus with no text pattern fails at once.
    Either way the text's process ending during the wait fails it
    (`focus::ProcessWatch`, or the edit's process handle). A wait that ends unmet, or fails on an
    element, names the element's facts, `focus::ElementFacts`: control
    type, framework, class, name, process, window and the patterns it
    reports),
    `WaitForUiaAnswer` (`WM_GETOBJECT` for
    `UiaRootObjectId` sent to a window with `SendMessageTimeoutW`, blocking
    and returning when its thread ends but not abandoning a thread Windows
    judges hung, answered with the window's result, a timeout, or the
    error, so a window still starting is seen to answer UI Automation
    before it is brought forward; the result, a provider's `0x10000`, holds
    no reference),
    `WaitForWindow` with a `WindowCondition` (`Foreground`, optionally
    requiring the title to mark unsaved changes or not; `Present`; `TitledExactly`; `NoneTitledExactly`; `AllMinimized`; `ForegroundImage`, the foreground window's executable), where a cloaked window, kept but
    not shown, counts as not shown in every condition, as it does for
    `CloseWindows`, which neither closes nor waits for one, `MinimizeAll` (the taskbar's Minimize All command,
    waited for up to `TASKBAR_LIMIT`, then a minimize sent directly to
    each window still restored, logged at info; then a wait, up to the
    request's timeout, until every window that can be minimized is, then
    the desktop brought to the foreground with `SetForegroundWindow` and a
    second wait, up to the same timeout, for it to hold the foreground,
    so the request takes at most `minimize_all_limit` of its timeout,
    which the client reads its reply within; answered `Minimized` with a
    `TaskbarCommand`, whether the taskbar handled the command, there is no
    taskbar, or it did not answer in time with the error, and a
    `MinimizeOutcome`, the desktop in front or the step that failed:
    windows not all minimized in time, no desktop window, or
    `SetForegroundWindow` refusing or accepting the desktop without it
    taking the foreground in time, so a scenario that cannot start names
    its cause and the window that kept the foreground), `CloseWindows` (an
    ordinary close request to every visible window whose title contains
    some text, then a wait for them to go, answered `WindowsClosed` with
    each window still shown when the wait ended, as `ForegroundInfo`
    describes a window, so a failure names each one and whether Windows
    judges it not responding), `CloseWindow` (the same for one window by its
    handle, while it is still owned by the process and class it was found
    with, whatever its title has become, and
    refused for a window in the connection's recorded
    starting windows, since every File Explorer folder window shares one
    process and class), `CloseProcessWindows` (the
    same for every shown window of one process, whatever their titles,
    refused unless the process is in the job of a program the agent
    launched, so a process whose windows are shared, such as File
    Explorer's, is never closed this way), `ProcessDiagnostics` (private `diagnostics` module, which the harness asks of a
    launched process, of Verbatim, and of an application whose window is
    not responding: the process's state,
    its user and kernel processor time from `GetProcessTimes`, the full
    path of each module it has loaded from a Tool Help snapshot, and a
    minidump written to a path given, from `MiniDumpWriteDump` in the
    system folder's `dbghelp.dll`, loaded once, with thread information,
    handles and unloaded modules, one dump at a time, a dump asked for
    while an earlier one that ran out of time is still being written
    refused at once rather than queued; each part that cannot
    be read says why, with how long the reading took, and the request is
    read on a thread of its own and answered with an error after the time
    limit the request gives), `RunnerLoad` (private `runner_load` module: the machine's load, read with
    no window or UI call and without opening any process, so a frozen
    desktop cannot hold it up: memory from `GlobalMemoryStatusEx`; the
    system's processor use from `GetSystemTimes` and every process's
    processor time, working set and threads from two readings of
    `NtQuerySystemInformation`'s process list, the interval apart, giving
    the 12 processes that spent the most and every `dwm.exe`; and the
    physical disks' current and average queue from the performance data
    helper's English counter names; and every running Win32 service with
    the process it runs in, from `EnumServicesStatusExW`, so a busy `svchost.exe` is named. The interval is timed by the pacing
    module's waitable timer. The parts are read on three threads of their
    own and the answer is given at the request's time limit with each part
    not read by then saying so, its thread left to finish alone), and
    `TakeForeignTerminalWindows` (every Windows
    Terminal window shown since the last such request by a process outside
    the jobs of every process the agent launched, forgotten as it is
    reported: a console handed to the default terminal application, or
    anything else reaching the user's own Windows Terminal; the first
    request starts the watch, a `WinEvent` hook for windows shown on a
    thread of its own, and reports nothing).
  - A scenario's windows, proving it left none open whatever their titles
    have become (private `scenario_windows` module):
    `RecordWindows` records every top-level window there is, shown,
    hidden, or cloaked, titled or not, each identified by its handle with
    its owning process and class, never its title, as the baseline of the
    scenario about to start. A window that existed before the scenario is
    never the scenario's, whatever its state, so a window of the owner's
    that was hidden or cloaked then and is shown later is neither reported
    nor closed. `WaitForNewWindowsGone`, at the scenario's cleanup, waits
    on window events for every shown window (visible, titled, and not
    cloaked, owned ones included, the windows every condition judges by,
    so the Settings app's closed, cloaked window has gone) that is not in the baseline to
    be gone, and answers `NewWindows` with those still shown, closing none.
    The baseline belongs to the connection that recorded it and lives in
    the agent, which outlives each test process. When that connection ends
    while the baseline is still held, because its test process was killed
    before its cleanup or the cleanup found windows open, the scenario is
    abandoned: the agent notes the shown windows not in the baseline at
    that moment, and `CloseAbandonedWindows`, at the next scenario's start,
    sends each of those still shown an ordinary close request by its
    handle, its identity checked again first, and answers
    `AbandonedWindows` with the windows it found and those that would not
    close. Only windows absent from the abandoned scenario's baseline and
    open when its connection ended are ever closed, so the owner's own
    windows, open before the scenario or opened after its test process
    ended, are never touched. `RecordWindows` is refused while a baseline
    is held or abandoned windows are not yet closed, and
    `CloseAbandonedWindows` first waits for a scenario still watched on
    another connection to end, since a killed test process's connection is
    seen to end only once the agent has answered the request it was
    making. Either refusal names the asking connection, the connection
    watching, still open, and how long ago it recorded its windows; the
    agent does not track what that connection's process is doing, so the
    refusal does not say whether it is another run or an earlier
    connection of the same run whose request is still being answered.
  - State a test fixes its expectations from, read independently of any
    screen reader: `FocusedElement` (the focused object through MSAA, with
    no UI Automation connection: the focus window's client object, the
    child its `accFocus` names, that child's name, whether it is selected
    when it can be, and, for a Win32 list view such as the desktop's, the
    focused item's position and the item count from the list view's own
    messages, as a `ListPosition`, which otherwise says why there is none:
    the window is not a list view, with its class and whether the focus
    was followed through as many windows as the agent follows, the list
    has no focused item, or it did not answer within a second, with the
    message and the error; a name or state that cannot be read fails the
    request rather than reading as empty), `FocusByAutomationId` (focuses the foreground window's
    element with that identifier with UI Automation's `SetFocus`, injecting
    no input, and answers how many children it has), `ControlledItems`
    (of the first element the focused element's `ControllerFor` relation
    names, the set size its first child reports, `SizeOfSet`, and the
    names of the first children asked for, as a search box's suggestions),
    `NameByAutomationId` (the name of the foreground window's element with
    that identifier, read without focusing it, for a control whose name
    differs between machines), `KeyToggled` (whether a lock key
    is on), `ScreenReaderFlag` (Windows' screen reader flag,
    `SPI_GETSCREENREADER`), `NvdaRunning` (whether NVDA runs in the agent's
    session, found as NVDA finds a running copy of itself, by its window of
    class `wxWindowClassNR` titled `NVDA`; the harness refuses a run of
    Verbatim beside it, and an NVDA recording run's preflight asks it too), `LocalClock` (the local time without seconds
    and the date in the long format, in the user's locale formats, as
    Verbatim formats them; a read due within the given time of the next
    minute first waits for the minute to turn on a waitable timer set for
    it), `EditCharacterPosition` (the screen place of the character at a
    line and column of the focused Win32 edit control, from `EM_LINEINDEX`
    and `EM_POSFROMCHAR`), `UiaCharacterPosition` (the same from the
    focused UI Automation element's text: the top left of the character's
    first bounding rectangle, rounded), `SwitcherItems` (every item of
    the open Alt+Tab switcher's `SwitchItemListControl` list, in its order,
    each one's name, grid
    row and column, position and the list's size; the switcher's window
    is in front before its list exists, so the read first waits, up to
    the request's timeout, on UI Automation's focus-changed events, for
    the focus to be an element whose raw-view parent is that list, and
    reads the items from that parent), and WaitForLastShownLine (waits, up to the request's timeout, for the last line the
    focused element shows, the last line of its text pattern's visible
    ranges with anything but white space on it, trailing white space
    removed, to be the line asked for, reading it at once and again at
    each of the element's text-changed and text-selection-changed events,
    and answers whether it was and the last line read; a scenario waits
    on it for a terminal to show its prompt, read from the terminal rather
    than from Verbatim). The
    requests that keep UI Automation, which need facts only
    it has, report an element or pattern as not found only when UI
    Automation answers with none, and any other failure with its HRESULT
    and message; they log how long each took, at warn from two seconds,
    so their slow answers are counted apart from Verbatim's
    (`books/dev/src/explanation/design/listener-without-connections.md`, section 4.5).
  - Evidence: `WaitForFile` (a file appearing, checked again on each change
    notification for its folder), `CreateEvent` and `WaitForEvent` (a named
    manual-reset event a launched process sets when it reaches a point a
    test waits for, such as Verbatim being ready; the wait ends early if a
    given process exits first).
  - Files: `ReadFile`, `ReadFileChunk` (up to 8 MiB from an offset, for a
    file too large for `ReadFile`, such as a video), `WriteFile` (creating
    missing parent folders), `DeleteFile`, `ListFiles`, `ListFolders`, and
    `DeleteFolder` (a file or folder already gone counting as success).
  - Input: `SendKeys` (real key strokes through
    `verbatim_control::send_keys`, every name validated before any key is
    sent) and `TypeText` (each character mapped to its key and modifier
    state in the foreground window's keyboard layout with `VkKeyScanEx`
    and pressed with `SendInput`, with its scan code, so a keyboard hook
    sees ordinary typing). The agent numbers every key event it injects in
    its `dwExtraInfo` (`verbatim_input::harness`), the last of each key or
    character marked last, and `KeysSent` and `TextTyped` answer with the
    last number, which Verbatim reports once it has handled that input.
    `PressKey` and `ReleaseKey` press one key down
    and leave it down, and release it, each a numbered stroke of its own,
    so a key such as Control can be held while `SendKeys` sends others. A
    connection cannot press a key it already holds or release one it does
    not, and every key a connection holds is released when the connection
    ends, so a failed test or capture never leaves a modifier down.
    `SendKeysPaced` and `TypeTextPaced` inject one stroke or character every
    `interval_us`, timed by a high-resolution waitable timer (the private
    `pace` module): each is due a whole number of intervals after the
    first, so a late one does not delay the rest. Every name or character
    is checked before any is sent, each is numbered as `SendKeys` and
    `TypeText` number theirs, and `KeysSent` and `TextTyped` answer once
    the last is sent. `RepeatKey` holds one key
    down as auto-repeat does: its press, `repeats` more presses with no
    release between them, the first `delay_us` after the press and then
    `interval_us` apart, and its release `interval_us` after the last,
    each numbered and paced by the same timer; `KeysSent` answers with the
    release's number once it is sent.
  - `SessionInfo` and `OpenControlTunnel`.

  Nothing is ended by its image name, and the agent never injects input a
  test did not ask for. `KillOutcome` makes
  "the process was already gone" a non-error reply (`AlreadyExited`).
  `LaunchProcess` gives the child no standard handles by default, as a
  program a user starts has none; `stderr_to` names a file the child's
  standard output and error go to, so a Verbatim that panics at launch
  leaves its message; `console_title` titles the console window a console
  program opens from its first frame (`STARTUPINFO`'s title), since the
  console host started directly otherwise shows its own path until the
  shell sets a title. Both fields default when omitted on the wire. A
  launch that fails names the program and the step: creating the capture
  file, with its path, the standard input pipe, the job,
  `CreateProcessW`, the job's assignment, or the resume of its first
  thread.
  `stdin_piped` gives the child a pipe as its
  standard input, whose writing end the agent keeps with the launch for
  `WriteStdin`: a desktop capture is stopped by writing `q` to it,
  since killing ffmpeg cuts the end off its video. The command
  `AGENT_SELF` launches the agent's own executable,
  wherever it was deployed, such as
  `verbatim-agent capture-desktop --framerate <n> --ffmpeg <path> --
  <ffmpeg output arguments>` (`capture`), which
  duplicates the first output with DXGI Desktop Duplication on a plain
  Direct3D 11 device (`verbatim_win32::duplication`, which the recording
  process uses too) and
  writes a raw BGRA frame to an ffmpeg child every frame interval, the
  newest the compositor presented or the last again, ffmpeg stamping each
  with the wall-clock time it reads it; `q` or the end of its standard
  input closes ffmpeg's input, and it exits with ffmpeg's code once ffmpeg
  has encoded every frame. A duplication lost, as on a mode change, is
  made again at once; a frame that cannot be copied, a duplication that
  cannot be made again, or a frame or duplication of another size than
  the capture began at ends the capture with an error, so a recording is
  never left frozen in silence. ffmpeg's `gdigrab` is not
  used because its GDI blit of the screen waits while the compositor
  renders, seconds at a time on a machine without 3D graphics while the
  console host draws a flood.
  `LaunchVerbatim`, the launch of Verbatim, names to the child, in `VERBATIM_IGNORE_PIDS`, every
  `WindowsTerminal.exe` process outside the agent's jobs and the
  `OpenConsole.exe` processes they host
  (`process::foreign_terminal_processes`, each opened and checked to run
  the image it was listed with), holds them open with the launch's entry
  so their pids name no other process meanwhile, and answers their pids in
  `Launched`'s `ignored`. On a connection's first `LaunchVerbatim`, before
  Verbatim starts, the connection holds a UI Automation element of each
  window its scenario has opened, the shown top-level windows not in its
  recorded baseline whose process is in the job of one of the agent's
  launches (a new window of any other process, such as a notification,
  is skipped with a log line), each looked up by handle on a `CUIAutomation8` client
  of its own (`server/holds.rs`), and keeps them until it ends, so the
  agent's later UI Automation requests into those applications are not
  new connections, which wait about 3 seconds while Verbatim's outpost has
  a remote operation queued there (`books/dev/src/reference/uia-bugs.md`, "A new connection fails while another process's
  remote operation is queued"). A later `LaunchVerbatim` on the connection
  takes none, since Verbatim runs then and a new lookup would meet that
  fault. A connection with no baseline, or a window of a launched process
  still open that cannot be held, fails the launch; a window that closed first is skipped.
  A
  launch without a `console_title` is started with `CREATE_NO_WINDOW`: a
  console program, such as Verbatim or ffmpeg, gets a
  console with no window (and a windowless console host process in its
  job), so Windows never hands its console to the default terminal
  application, which on a development machine is the user's own Windows
  Terminal; the flag changes nothing for a program with windows of its
  own. Only a console host started explicitly (`conhost.exe`, with a
  title) has a console window.
- `server::serve(listener, pipe_name)` — the TCP accept loop, one thread
  per connection; blocking, so callers needing to do other work run it on
  a background thread.
- `session::current()` — session id, whether the process's window station
  is interactive, and the input desktop's name when it can be opened, read
  by `verbatim_process::session` (Verbatim makes the same check at its own
  startup). This is what `Request::SessionInfo` answers, and what the binary checks at
  its own startup: a screen reader test driven from a non-interactive
  session (the "session 0" problem WinRM and PowerShell Direct create) can
  never work, so the agent refuses to even bind a socket in that case,
  with a diagnosis printed instead of a downstream mystery.

Implementation notes: process management (private `process` module)
launches via `CreateProcessW`, inheriting the agent's own interactive
session — the reason this exists at all rather than something reachable
over WinRM or PowerShell Direct — but not its standard handles: those of
an agent started with its output redirected to a log made the console
host, started explicitly as `conhost.exe`, take them as a pseudoconsole's
input and output, open no window, and exit. The command line is quoted
by the C runtime's rules, and an environment override is set over the
agent's own environment. A child given a capture file inherits that
file's handle and no other (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`): the
duplicates `TcpStream::try_clone` makes of a connection's socket are
inheritable, and a child that inherited one held the connection open
after the agent closed it, then reset it when the child exited. Before the child runs, it is allowed to take the
foreground (`AllowSetForegroundWindow`), as a program a user starts may,
and the reply says whether Windows let the agent allow it: it does while
the agent injected the last input, which every end-to-end scenario's keys
make so. A launch with `withhold_foreground` is
never allowed it, for a program the caller brings forward itself, as
File Explorer's folder window and the console host's window are. The
agent never injects a key to become eligible; a launch whose
window does not take the foreground fails the test. A console window
opened under the foreground lock raised its focus events while refused
the foreground, and Verbatim, which drops a refused window's events,
never announced it.

Every wait is event-driven and ends before the client's read timeout,
which the client sets ten seconds past the wait it asked for. Window
waits (private `wait` module) check their condition once, then install
out-of-context WinEvent hooks for the events that can change it (a
top-level window created, destroyed, shown, hidden, renamed, cloaked or
uncloaked, minimized or restored, or brought to the foreground) and check
again on each, blocking in `MsgWaitForMultipleObjectsEx` between them
until a message comes or the wait's time is up, so no thread timer is
needed to bound the wait. Process exits are recorded from each launched child's
job object completion port (private `jobs` module), file waits use
`FindFirstChangeNotificationW`, and event waits use the event's handle.
Nothing polls or sleeps.
Lookup and termination act on raw pids via `OpenProcess`,
`TerminateProcess`, and `GetExitCodeProcess`, so a test can manage a
process it did not itself spawn. The agent also keeps the handle of every
child it launched, and `WaitForExit` reads such a child's exit code from
that handle: without a handle, an exited process's object, and with it the
exit code, is gone the moment it exits, so the exit code is reported
however long after the child exited it is asked for, until a launch made
five minutes or more after one that found the child, and everything in
its job, finished drops the handle. This is what lets the recording read
ffmpeg's exit code after muxing, through `wait_for_exit`.
Each launched child also runs in a job object of its own: it is created
suspended, assigned to the job, and only then resumed, so everything it
starts is in the job from the start. `KillProcess` on a launched child
with `KillReach::Job` terminates its whole job, and with
`KillReach::ProcessAlone` the child alone, which the harness uses to end a
recorded run's guardian and let its recording process, in the same job,
finish the folder. The whole job is the default because killing a launcher such as the
Chocolatey shim for `ffmpeg` left the real program running. The job kills on close, and the agent holds it in
the launch's entry, so the agent exiting, by any path, ends everything it
launched, which no later agent could otherwise find to end; an entry is
dropped only once its job is empty.
`KillProcess`'s tolerance for an already-exited process handles two
distinct races: a pid that cannot be opened at all, and one that opens
fine but has already exited — the latter discovered because
`TerminateProcess` on a zombie process object returns access denied
rather than "not found," so the exit code is checked both before
attempting termination and after a failure.

The control-plane tunnel (private `tunnel` module) is the crate's most
intricate corner. Opening the pipe is split from running the relay so a
failure to open is reported in `OpenControlTunnel`'s own reply, before any
byte relaying begins. The pipe is opened by
`verbatim_control::client::open_relayed_pipe`, the control client's one
open, which waits out a busy pipe and checks the server's session. Its
handle is overlapped, because a synchronous handle serializes reads and
writes at the driver level even across independent handles to the same
instance, which would deadlock a
full-duplex relay needing one thread reading and another writing at once.
Two threads copy bytes, one per direction, and whichever direction finishes
first ends the other. It stops the pipe and shuts down the TCP socket. The
socket shutdown ends a blocked socket read. Stopping the pipe signals a
third event that every pipe read and write waits on alongside its own I/O
event; a waiting operation is then cancelled and waited out, and because
the stop event is never reset, an operation issued after the stop ends at
once too. That last case is the one cancellation alone missed: a direction
that was between reads when the other ended would block on its next read
until Verbatim closed the pipe. The tunnel's closing log line gives each
direction's byte count and why it ended, telling Verbatim closing the pipe
apart from a stop and from an error.
