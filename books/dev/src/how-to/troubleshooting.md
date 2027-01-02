# Troubleshooting

The traps that have cost this project time, each with its symptom, its cause, the rule, and the reason for the rule. The trap above all, the interactive-session rule, is in [the tooling guide](readme.md).

**The agent, or what it launches, is tied to a terminal you are using.**
An agent started from your own Windows Terminal is attached to it, and so
is everything it starts. Start it from a shell with a hidden console of
its own, for example from PowerShell:
`Start-Process powershell.exe -WindowStyle Hidden -PassThru -ArgumentList '-NoProfile','-Command',"& 'target\debug\verbatim-agent.exe' --bind-address 127.0.0.1 --port 44001 *> agent.log"`,
and stop it afterwards by the process ids of the agent and of that shell,
so that the scenarios never touch or close a terminal of yours.

**Binding a port around 47600 fails with "address already in use".** On
at least one development machine every port in that band refused binds
while neither `Get-NetTCPConnection` nor
`netsh interface ipv4/ipv6 show excludedportrange` showed anything holding
it, almost certainly a reservation by security software. So
`verbatim_agent::protocol::DEFAULT_PORT` is 44001. If 44001 is blocked on
a machine, override it everywhere consistently: `verbatim-agent.exe
--port <N>`, and the matching endpoint wherever the suite expects one
(`VERBATIM_E2E_ENDPOINT`, or `--endpoint` on `cargo xtask e2e`), because a
mismatch looks like an unreachable agent.

**Gestures and status queries succeed, but nothing is heard and focus
never moves.** A locked screen or an active screensaver makes `SendInput`
inject nothing, with no error anywhere in the chain; the control plane
still answers `Ok`, since sending input is fire-and-forget. Disabling
the screensaver and locking is not enough: a manual Win+L or a plain RDP
disconnect locks the workstation again. Check that the console sits
at an unlocked desktop before looking anywhere else, because nothing
else reports it.

**Launched applications never take the foreground, and the scenarios
that launch them fail.** Attention moves only when a window becomes the
foreground, so on a desktop with no foreground window
(`GetForegroundWindow` returns null, and `SendInput` injects nothing), or
with the foreground held by a cloaked window such as the Start search
host's `Windows.UI.Core.CoreWindow`, nothing the suite launches is
spoken. Before a local run, check that `GetForegroundWindow` returns a
window and that `DwmGetWindowAttribute` with `DWMWA_CLOAKED` (14) reads 0
for it; if not, click into a real window on the session's console first.

**Windows' foreground lock keeps launched applications behind.** A newly
launched application is refused the foreground unless the process that
allows it may set the foreground itself: Windows raises its foreground
event but keeps the previous window in front, and raises no second event
if the application is given the foreground later, so Verbatim, like NVDA,
says nothing. Only the process that sent the last input may set or allow the
foreground, and the lock never expires on the development machine
(`SPI_GETFOREGROUNDLOCKTIMEOUT` reads 2147483647 ms). So an agent that Windows
refuses sends one empty mouse event, with no movement and no click, which no
keyboard or mouse hook sees, and asks again, once (`allowed_to`, `crates/verbatim-agent/src/desktop.rs`): typing or
clicking on the machine yourself, or another program's `SendInput`, then takes
the right from it only until it next asks. The rules:

- `ScenarioRun::launch` (the Windows Forms text box, Windows Terminal)
  opens the window
  minimized and inactive (`SW_SHOWMINNOACTIVE`) and then restores it and
  sets it as the foreground.
- A program a script opens by hand beside a running Verbatim is brought
  forward the same way, minimized and then restored. A click in its window, or
  `SetForegroundWindow` once it is allowed, puts it in front with no
  foreground or focus event, so its arrow keys say nothing (hand tries on
  2026-12-23 took that for a fault of the focus).
- A launch can be made without the right (the launch's
  `withhold_foreground`), because with it a console window took the
  foreground by itself before its shell had started, and the harness's
  own bring-forward was then a repeat Verbatim did not announce.
- File Explorer (`ScenarioRun::open_folder`) is launched without it and is
  not opened minimized, because a folder window the shell opens minimized
  has no keyboard focus in its file list once restored, so arrow keys say
  nothing in NVDA or Verbatim. One that had its focus loses it the same way
  when it is minimized and restored, but not when the window in front of it
  closes. The shell opens it in front by its own
  right, or restored and inactive, when it is brought forward as below.
  It is opened through the running shell, because `explorer.exe <folder>`
  starts a process that answers no call for about a second, and NVDA then
  drops the focused item.
- A window that is restored and not in front, as msinfo32's opens
  whatever show state it is given, is set as the
  foreground as it is, as its taskbar button does, because
  minimizing it first held Notepad's interface thread for about 0.8 s, so
  that NVDA's watchdog cancelled its calls and NVDA read the document
  through MSAA, as "edit". A page in Edge whose window was brought forward so
  as it loaded never got the focus (2026-12-25). A minimize or restore that is
  asked for is posted to the window's thread, so a hung window cannot block the
  agent, because synchronous `ShowWindow` calls blocked on a hung terminal
  window and failed its scenario in four of six runs; `SetForeground` then
  waits for the window to be in front.
- A window a scenario brings forward while it answers nothing is
  minimized before it stops answering, so it comes forward by its own
  restore. Restored behind another window, it could come forward only by
  the right: refused that, `SetForegroundWindow` still raises the window's
  foreground event, the reader's read of it is the call held, and the
  window never handles the restore, which failed such a scenario in four
  runs of five once it ran after Verbatim's menu, whose injected Control
  tap (`crates/verbatim-gui/src/foreground.rs`) takes the right.
- A window that a scenario switches away from and back to is restored only
  once a control of the window then in front, as the taskbar's Start button,
  has the focus. Restored before that, it was in front for a moment, and the
  taskbar, still giving its own controls the focus, took it again.
- Every `SetForeground` logs a "bring forward steps" line at info, with
  the window's title and when each step finished since the call began
  (`minimize_requested_ms`, `minimized_ms`, `left_ms`, `restored_ms`,
  `set_foreground_ms`, and `total_ms` for the whole call), in milliseconds
  to a tenth; a step the call did not take is left out of the line. So a
  slow switch can be explained. A switch takes about 150 to 300 ms and has taken 1.4 s, so a
  scenario that switches while speech plays allows that long.
- The harness never injects a key to take the foreground, and nobody
  taps keys by hand or from a script to fix a run, because the readers hear a
  key. The agent's empty mouse event is none. It is sent once, when Windows refuses the
  foreground, which is then asked for again: a window that is still not in front after
  that is a failure the test reports.

**Notepad opens with tabs from its previous session, or a "Cannot find
the file" dialog.** Windows 11 Notepad keeps the tabs of a window that
was closed, rather than whose tabs were closed, and opens them again next
time beside a harness document. The harness closes its documents as tabs,
never by closing Notepad's window, and closes every harness tab it finds,
including ones an earlier run left. It knows one by the whole name it gives
a document, `verbatim-e2e-`, the scenario's name and the run's token, so a file of yours
that only starts with `verbatim-e2e-` is left alone. A tab whose
title marks unsaved changes is saved first: the harness's Control+W, sent as
a restored tab came to the front, once typed a "w" into it instead of
closing it (2026-12-17). A restored
tab whose file was deleted shows "Cannot find the file", which blocks
closing tabs until dismissed. A restored tab of your own keeps Notepad
running after the harness tabs close, which its remaining windows show.
A window closed by its handle saves even an empty tab, so the harness
first closes each empty Untitled tab, with no file and no text as UI
Automation reads it, through the tab's own close button (Claude,
2026-12-08); it then closes the remaining windows by handle, so Notepad saves its session, your tabs and their unsaved
text included, with the harness tabs already gone, and waits for it to
exit. Only if it still runs, and the run started it, is it ended, which
loses unsaved text and fails the scenario, and the harness document is
kept, since its session may then hold a harness tab: ended straight after
its tabs closed, Notepad had not yet saved its session, and the next run
restored the deleted harness document behind a "Cannot find the file"
dialog. When a harness tab failed to close, or
Notepad's window never opened, Notepad is left running with its windows
and the harness document, which fails the scenario. An agent that exits
still ends it with the agent's jobs, as `cargo xtask scenario` and
`cargo xtask e2e` do when they finish, so the harness keeps a document
until its tab has closed, and its pre-launch sweep never deletes one: the
tab Notepad opens again finds its document, and a later run's cleanup
closes it as a tab. A document whose Notepad never opens the tab again
stays in the run folder (`target\e2e-stage`) until you delete it. Notepad
is one process for all its windows, so a Notepad window you open while a
run's Notepad is running joins the run's process and is ended with it.

**Notepad starts but opens no window, or opens one 5 s late.** Starting
`notepad.exe` hands the new window to a Notepad process already running,
windowless or not, which opens it on its own thread. While that process
does not answer, as when it is hung or held in a debugger, no launch opens
a window: the starting process waits on a named event and the window
appears only once the old process answers. A process killed just after it
opened its window can leave its hand-off behind, and the next launch then
waits 5 s before opening a process of its own. So when a scenario fails
with "no window titled verbatim-e2e-... opened", look for any
`Notepad.exe` process, not for a Notepad window (2026-12-07). `cargo xtask
scenario nvda` refuses to start a run of a scenario with a Notepad fixture
while any `Notepad.exe` is alive, and names each live one, with its process
id and start time, when such a run fails.

**Crash dumps.** Any of Verbatim's own processes that exits unexpectedly
during a scenario fails it, read from the exits the agent records for
Verbatim's job. Verbatim dumps its own native crashes and hangs. A fast
fail runs no code of Verbatim's, so its native call stack is only in
Windows' own dump, which takes two steps, both needed:

- Run `vm\scripts\Enable-VerbatimCrashDumps.ps1` once from an elevated
  PowerShell (Dickson runs it himself; the harness never does). It sets
  Windows Error Reporting's LocalDumps keys for `verbatim-core.exe`,
  `verbatim-outpost.exe`, `verbatim-listener.exe` and
  `verbatim-synth-host.exe`, writing dumps into
  `C:\ProgramData\Verbatim\CrashDumps`.
- Set `windows_crash_dumps = true` in `settings.toml` and start Verbatim
  again ([the settings file](../reference/settings-format.md)). Without it
  Verbatim's processes keep Windows Error Reporting away, and Windows
  writes nothing. The synthesizer host has the mode Core has. The guardian
  is never dumped.

The suite leaves the setting off (`Settings::for_e2e`), so a scenario wanted
with Windows' dumps turns it on in its own settings. The suite copies every
dump written during a scenario into its artifacts.
Core and the synthesizer host get minidumps; an outpost and the listener
get a full-memory dump with handle data and thread information (DumpType 0,
CustomDumpFlags 0x1826), 100 to 300 megabytes each, at most 10 kept, so the
heap behind a crash inside UI Automation's own code can be read in cdb.
Windows holds the crashed process until its dump is written, seconds
without speech, so the dump is complete when the suite sees the exit.

**Stacks of a hung process.** Write a dump and read the stacks from it:
`cdb -pv -p <pid> -c ".dump /ma <file>; qd"`, then `cdb -z <file>` with
the symbol server. Never run commands or load symbols while attached to a
live process: a `-pv` attach suspends every thread of the process until
it detaches, and one left loading symbols froze the desktop's shell for
two minutes (2026-12-07). `dwm.exe` runs under its own account, so
dumping it needs an elevated debugger.

**A parked session that blocks.** After `cargo xtask park` on this
virtual machine, whose console uses QEMU's QXL display-only driver, the
session was reported blocked by the Local Session Manager for the whole
time it was parked; File Explorer hung creating its title bar, waiting
on `dwm.exe`, and a restarted Explorer hung at once (2026-12-07). Signing
the session out from the Remote Desktop prompt cleared it.

**Counting outpost crashes.** After each scenario the suite writes a line
to stderr, for passing and failing scenarios alike, naming each crash of
Core, an outpost or the listener it saw, with its pid, its exit code (the exception code, such as
`0xC0000005` for an access violation or `0xC0000409` for a fail-fast) and
its dump, followed by the running total for the test process ("in this
test run so far: 1 in 20 scenario(s)"); a full suite runs in one test
process, so its last line is the suite's total. Each scenario's
`summary.txt` keeps an `outpost_crashes` count and one `outpost_crash`
line each. To count across separate runs, such as twenty runs of one scenario with
`--exact`, read the archived summaries under
`target/e2e-artifacts/history/<scenario>`, because no single process
sees them all.

**Stray processes or windows survive a failed run.** Cleanup closes what
a scenario opened, by process id or window, and fails the run when
something will not close; `ScenarioRun`'s `Drop` does the same after a
panic, and ends Verbatim by its process id when it will not quit. The
rules, each so that nothing of yours is touched, but for a Notepad the
scenario opened that also holds your tabs, as above:

- Nothing is ever ended by its image name, and nothing without
  `verbatim-e2e-` in its name is ever deleted.
- Notepad is opened only when no Notepad window is open, on a harness
  document it named itself, so its window and process
  are the scenario's own; its tab is closed with Control+W, saved first
  when changed, then Notepad's exit is awaited, its remaining windows
  closed first if it holds other tabs, and ended, failing the run, only
  if it still runs and the run started it; the document, and the
  folders made for Explorer and terminal windows, deleted.
- The agent records every top-level window when a scenario starts. A later
  one is the scenario's only when a program the agent launched opened it,
  or when the harness named it by its handle as it opened it in a process
  it shares with you, as it does File Explorer's windows. Cleanup's last
  step waits, on window events and up to the close timeout, for those to be
  gone; one still open fails the run with its title, class, process id and
  program, and is closed by its handle, its process ended if it does not
  close and the run started it. Titles alone are not enough because a window
  can lose its title, as File Explorer windows do once their folders are
  deleted.
- Any other window that opens while a scenario runs, such as your own
  terminal, is never closed and fails no scenario: the run's output and its
  `foreground.txt` name it.
- When the test process is killed outright (Ctrl+C, a CI cancellation),
  no cleanup runs; the agent notices its connection end and keeps the
  abandoned scenario's windows. The next launch then closes Notepad
  harness tabs as tabs, ends every process the agent launched that still
  runs by its own handle and waits for them to exit (`EndLaunched`),
  prints and closes by handle each
  window the abandoned scenario opened and left, failing only if one will not
  close, prints each window somebody else opened meanwhile and leaves it,
  deletes harness files and
  folders in `target/e2e-stage`, and minimizes the desktop. Restarting the
  agent forgets the recorded windows: one that is still titled with a
  harness name is then printed for you to close.
- A launch that fails after opening its Notepad document, its window
  not opening or not coming forward included, closes that tab, ends
  that Notepad with its job when it does not exit, and deletes the
  document before reporting; when that cleanup fails too, its failure is
  appended to the launch's own.
- Minimizing sends the taskbar's Minimize All, waits for the taskbar to
  handle it, then minimizes directly, without activating another window,
  each window still restored, because Minimize All has left a just-opened
  window restored.

**A gesture pressed just after launch does nothing, though the control
plane answers `Ok`.** The control plane starts before Core's GUI can
act on gestures, and before the focus listener and the outpost reading
Verbatim's own windows are ready, so an early gesture's menu is never
shown or never seen. Wait for `ready` in
`StatusInfo`: `ScenarioRun::launch` passes a named event in
`VERBATIM_READY_EVENT`, which Verbatim sets once it is ready, and a
hand-rolled script can do the same or check `Status`, rather than
pausing for a fixed time, because a fixed pause is either too short or
wasted.

**A key the agent sent never reaches Core, while a Verbatim test process
runs.** The agent's log shows the key sent, each `SendInput` taking about
300 ms per key transition, but Core's recording has no `key` line for it,
and the scenario fails waiting for speech. A low-level keyboard hook
installed after Core's is called before it, and while that hook's thread
is stuck, here a test's Core suspended on purpose or frozen while its
guardian dumps it, Windows waits about 300 ms on it and then skips the
rest of the chain, Core's hook included, for that key, while Core's hook
stays installed ([containment](../explanation/design/containment.md),
"Keys another hook skips").
So every test that starts a real Core sets `VERBATIM_TEST_HOOK=none`, and
that Core installs no hook and logs `installs no keyboard hook`; a test
that starts one without it, or any other program on the desktop with a
stuck hook, does the same to the run.

**Speech frames Verbatim wrote never reach the suite.** The cause is
unknown. Read the agent log's `control tunnel closed` line first: it
gives each direction's byte total and why the tunnel ended, telling a
closed pipe from a stop and from an error.

**A provider probe answers "no" after about three seconds, and the focus
is read through MSAA, spoken as "pane", or announced twice.** The
readers probe with the raw probe, one `WM_GETOBJECT` that waits at most
3 seconds. From `debug_warning`, the reader's log holds `the provider
probe timed out` for a timeout and `the provider probe failed`, with its
code, for a refusal, each with the window's handle. A "no" after about 3 seconds is a timeout: the
window's thread did not answer in time because the application was busy, starting up or
hung. Look at the application, not at UIA, because the raw probe makes no
UIA connection, so neither UIA fault that gives
`UiaHasServerSideProvider` a slow false "no" (`books/dev/src/reference/uia-bugs.md`, "A new
connection fails while another process's remote operation is queued" and
"UiaHasServerSideProvider says no for a new conhost window while another
process has an event handler") reaches it.

**A window's title-bar information takes seconds while tests make
windows in parallel.** The Desktop Window Manager does work for every
top-level window made or destroyed anywhere in the session (on the
development VM about 30 ms for a hidden one, 200 ms for a visible one,
and 110 to 120 ms for every desktop made) and does it in turn, so
anything that waits on it, such as `WM_GETTITLEBARINFOEX`, which the MSAA
proxy sends, can wait seconds while tests that make windows and desktops
run in parallel (up to 13 s measured, against 35 ms idle). No test times or tightly bounds such a read
(`books/dev/src/reference/testing.md`, "Waits are for evidence"), because it would fail from
load elsewhere in the session rather than from its own code.

**Minimizing a console after a flood takes 30 to 45 seconds.** The
Desktop Window Manager's backlog on the development VM.

**A scenario run soon after a flood fails its setup with "no window
titled ... opened within 30s", the foreground being that very window,
marked "hidden, not responding".** It is the same backlog: the console
host makes its window hidden and already titled, and its window thread
waits on the manager's API port (`\Sessions\<n>\Windows\DwmApiPort`)
before its first `ShowWindow`, for more than 30 seconds after a flood;
Windows Terminal's window does not appear in that time either. The
hidden window can hold the foreground, and the harness waits for a shown
window. It affects any terminal scenario run straight after a long
flood of output, recording on or off. The harness
does not wait for the manager; instead, before a
scenario's setup, wait until the counter `\Process(dwm)\% Processor Time`
reads under 130 percent, for example with
`(Get-Counter '\Process(dwm)\% Processor Time').CounterSamples.CookedValue`,
because `Get-Process` cannot read the manager's protected process.

**`cargo xtask trace scenario` refuses to start while
`VERBATIM_E2E_VERBATIM_EXE` is set.** Name the other build with
`--verbatim-exe <path>` instead, because the command once discarded the
variable silently, so a comparison of two builds measured the current
build in both arms.

**A script's capture or measurement fails at once on the desktop.** These
traps each broke a capture or measurement script on its first run, so a
script is run by its author before it is handed over:

- Windows gives the foreground only to a program that the injecting
  process started, or after it sent the last input. A window a script
  starts itself is brought forward with the capture tool's `--front`,
  after a key the agent sends (Shift alone does nothing), not with
  `--await-front`, which waits for the program to take the foreground by
  itself.
- A notification can hold the front, for example a browser's request to
  pin itself to the taskbar, and Windows then refuses every
  `SetForegroundWindow`. Find it with UI Automation and press its
  "Move this notification to Notification Center" button, which answers
  neither yes nor no.
- The capture tool's agent ends what it launched when the capture ends, so
  a window that a later step still needs is started by the script.
- Under `Set-StrictMode -Version Latest`, a missing hashtable key fails as
  `$h.Key`; read it as `$h['Key']`. Cargo writes its progress to stderr,
  which `$ErrorActionPreference = 'Stop'` raises as an error: run cargo
  under `Continue` and judge `$LASTEXITCODE`.
- `Start-Process -PassThru` reports no exit code unless the script reads
  `$p.Handle` before the process exits.
- A process's standard input writer in Windows PowerShell puts a
  byte-order mark before the first line, which a program reading commands
  from its input takes as part of its first command; write an empty
  first line, or wrap the base stream in a UTF-8
  writer without one.
- A browser profile or an NVDA configuration copy can pass 260 characters
  in its paths; keep such folders short, under `%TEMP%\vbcap`, and delete
  them with `cmd /c rd /s /q "\\?\<path>"`.
- A shell whose working directory is inside an output folder locks it
  against deletion.
- A full disk shows as a Windows "Low disk space" window, which the
  harness refuses to start beside; keep the drives as free as [the main session's guide](https://github.com/Neurrone/verbatim/blob/main/.claude/skills/orchestrate/references/main-session.md) asks.

**A subagent keeps waiting after its command has finished.** Waiting with a
command that polls a log, or with several waits queued in one message, runs
each to its time limit, because they run one after another and a `tail -f`
does not end when the line it waits for has passed. Start anything longer
than about four minutes, `cargo xtask ci` included, in the background with
`run_in_background`, do other work that does not touch what it builds, then
end your turn with one line of text and no hand-back. Claude Code wakes you
when the command ends, and your caller isn't told that you've finished.

**A commit made with Git's plumbing breaks every checkout of main.** Text
passed to `git mktree`, `git hash-object` or `git commit-tree` through a
text-mode pipe on Windows, from Python with `text=True` or from PowerShell,
has each newline turned into a carriage return and a newline, so every
name in the tree gains a carriage return and the files vanish from the
paths they had; a commit built that way once broke main. Commit with
ordinary `git add` and `git commit`: to change one file on main without
touching your own branch, add a temporary worktree at `origin/main` with
`--detach`, edit and commit there, check that
`git diff --stat origin/main HEAD` names only that file, push with
`git push origin HEAD:main`, and remove the worktree.
