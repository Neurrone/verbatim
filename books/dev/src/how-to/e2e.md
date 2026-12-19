# The end-to-end suite

How to run the end-to-end suite on this machine: the test-audio mode its runs use, the agent, `cargo xtask park`, the environment variables, what a run leaves behind, recording a test scenario's video, and how a run is heard and recorded, and how to run it against an agent on another machine. The suite's code, its scenario registry, `Scenario`, the speech assertions and compare mode, is described in [the verbatim-e2e guide](../reference/crates/verbatim-e2e.md).

## Test-audio mode

`VERBATIM_TEST_AUDIO=null`, set in the environment before starting
Verbatim, is a test-only escape hatch Core's shell (`verbatim-core-shell`)
checks at startup. It does two things together: registers the capture synthesizer
(`verbatim-synth-capture`, id `capture`) alongside eSpeak NG and OneCore,
and builds the audio mixer over `verbatim_audio::SilentDevice` instead of
the real `WasapiDevice`. It does not change which synthesizer is
selected: that is still whatever `settings.toml` names, eSpeak NG by
default.

This exists because much of the tooling in these guides needs to run
with no sound card — a bare CI runner, a fresh VM image, or just a dev
machine where you don't want Verbatim actually talking while you script a
test. eSpeak NG is built with Verbatim, so it needs no installed voices
either. The capture synth records every `SpeechSequence` with a
timestamp into an in-memory log and produces only a short quiet tone; the
end-to-end suite does not select it; it serves unit tests and
by-hand use under this variable. `SilentDevice` plays at real-time speed
into silence: frames leave its queue at the rate a real device would play
them, so the mixer reports each utterance's audio start and ending at the
moments a listener would have heard them. Core's latency lines therefore
still give a complete event-to-audio timeline with nothing audible, the
latency each run records still has something to measure, and every
utterance still takes its real duration, so a test's speech is paced
exactly as it would be on real hardware.

Every scenario `crates/verbatim-e2e` launches sets this variable in a
local run unless `VERBATIM_E2E_AUDIBLE` is set (see below).
Every run, silent or audible, selects eSpeak NG, so silent and audible
runs differ only in the device: the same synthesizer produces the same
speech, played into silence or through the real device.

A run records its speech through its own recording's `video` level, into
a sound file in the recording's folder. That works with either device, so
a silent run records its speech too; see "Hearing and recording a run"
below.

## Running the suite on this machine

A local run, also called runner-direct, is one where the agent and the
tests it drives share one machine, your development machine or a plain
GitHub-hosted Windows runner, as opposed to a remote run, which drives an
agent on another machine ("Running against another machine" below). Every
live test in
`crates/verbatim-e2e` is `#[ignore]`d, so `cargo test` and `cargo xtask ci`
list them as ignored, never as passed, and stay green with no agent
anywhere. A run with `--ignored` runs them, and each fails, rather than
passing, when the `VERBATIM_E2E_ENDPOINT` environment variable is unset.

To run a few scenarios locally, each `n` times:

```
cargo xtask e2e <scenario>... --runs <n>
```

It builds the agent and the test binary, starts the agent, waits until it
listens, runs each scenario once per round, each in its own `cargo test`
with its log in `target/e2e-runs/<scenario>-<run>.log`, prints a line per
run with its result and how long it took, and ends the agent. The result
is `pass`, `fail` with the first line of the run's first error, or `no
snapshot` for a local-only scenario with no `snapshot.txt`, whose speech
was held to nothing: a measurement, or a scenario whose snapshot is still
to be accepted. The suite writes a scenario's artifacts to one folder that
its next run replaces, so every run's folder, its timeline with it, is
moved to `target/e2e-runs/<scenario>-<run>`; the command
empties `target/e2e-runs` as it starts, so everything there is from its
own runs. Every xtask command runs in a job that ends
everything in it when the command exits (`xtask/src/contain.rs`), and the
agent's launches are in jobs that end with the agent, so stopping the
command by any means, Ctrl+C or ending its process, ends the agent,
Verbatim and the programs it launched; nothing is left for the next run.
It refuses to start while something already listens on the agent's port.
A scenario run of Verbatim refuses to start while NVDA runs in the
agent's session, before it touches the desktop, saying to exit NVDA:
the agent looks for NVDA's window as NVDA finds a running copy of itself
(`NvdaRunning`). Runs against NVDA, comparing or recording, are not
refused, and the harness never stops NVDA.
Scripts and builders use this command rather than starting an agent by
hand, because an agent started in the background outlives the script
that started it.

To run the whole suite against an agent of your own:

```
cargo build -p verbatim-agent
target\debug\verbatim-agent.exe --bind-address 127.0.0.1 --port 44001
```

The suite builds Verbatim itself (see below), so only the agent needs
building first.

Leave that agent running in its own terminal (it listens on loopback,
its default, so no firewall prompt appears), then in a second terminal:

```
$env:VERBATIM_E2E_ENDPOINT = '127.0.0.1:44001'
cargo test -p verbatim-e2e --test e2e -- --ignored --test-threads=1
```

`--test-threads=1` is not optional: every live test in this crate launches
a real Verbatim on the real desktop and injects real keystrokes, so two
scenarios running at once would each drive the other's windows and hear
the other's speech.
Separate test processes are kept apart by the workspace's run lock,
`target/e2e-run.lock`, which each run holds from before it clears its
artifacts until it has archived them: a scenario started while another
`cargo test` in the same workspace is still running fails at once, saying
so, instead of deleting the other run's artifacts and stage files under it.
Wait for one run's process to exit before starting the next; a script
that stops waiting on a timeout and starts another run is the usual way
two overlap. Worktrees have their own locks, so two worktrees must not
run scenarios against the same desktop at once.
`.github/workflows/ci.yml`'s `e2e` job runs the suite on plain
`windows-latest` runners, split into groups ("How CI runs the suite"
below). Before the suite, the job closes a message box the runner
image shows at logon, "System Properties"
(`SystemPropertiesPerformance.exe`, "Windows created a temporary paging
file..."), which stays all run and takes the foreground whenever the
window in front closes. Closing it prepares the environment, as installing
ffmpeg does; it is the image's dialog, not the harness's.

Every scenario starts from the same desktop, recorded or not: the harness
closes what an earlier run left (processes the agent launched, by their
own handles; harness windows; Notepad's harness tabs, as tabs), minimizes
every window as the taskbar's Show Desktop does, and brings the desktop
forward, all without injecting input. Every shown window other than the
desktop, owned windows such as dialogs included, must then be minimized:
a scenario fails at setup, naming the window, when one is not, because a
window Show Desktop cannot minimize, such as a message box, takes the
foreground whenever the window in front closes, and the scenario would
fail later on what it announced instead. A window with the
`WS_EX_NOACTIVATE` style is the exception, since Windows never brings it to
the foreground: Windows 11 shows its Widgets board's window ("Widgets", of
`msedgewebview2.exe`) on its own, with no input from the harness, and it
stays shown for many minutes. It then asserts Verbatim's startup
speech and the desktop's announcement, which it reads independently
through the agent. The run takes over the desktop while it lasts.

### Parking a Remote Desktop session

On a development VM reached over Remote Desktop, a run needs the session
unlocked with a real foreground window, and disconnecting the RDP client
locks it (see [Troubleshooting](troubleshooting.md)). `cargo xtask park` moves the session onto
the machine's console instead, still signed in and unlocked, so a run
keeps working with no client connected; reconnecting over RDP takes the
session back. It runs `tscon <session> /dest:console` through a scheduled
task that runs as SYSTEM, which needs no password and also brings back a
session already disconnected and locked. Register the task once, from an
elevated PowerShell, with `vm\scripts\Register-VerbatimParkTask.ps1`; after
that `cargo xtask park` needs no elevation. It checks that the session
reached the console, that no lock screen is showing, and that an uncloaked
window holds the foreground, and fails saying which check did not pass.
The console must not lock on its own either: turn off the screensaver,
inactivity locking, and sleep. While parked, the session is unlocked for
anyone who opens the machine's console.

### The staged copy of Verbatim

The suite always runs against a fixed, generated configuration, never
whatever `settings.toml` a developer's own manual runs left behind.
Concretely, in a local run, `Scenario::launch` first runs
`cargo build -p verbatim-guardian -p verbatim-core-shell -p verbatim-reader-windows -p verbatim-recorder -p verbatim-synth-host`,
once per test binary, so
a run can never stage an executable older than the source under test
(`cargo test -p verbatim-e2e` alone builds only this crate and its
libraries, not Verbatim's executables). That build is a no-op when
nothing changed. It then copies `verbatim-guardian.exe`, which the
harness launches, `verbatim-core-rewrite.exe`, `verbatim-outpost-rewrite.exe`,
`verbatim-listener-rewrite.exe`, `verbatim-recorder.exe`,
`verbatim-synth-host.exe`, `text_box_form.exe` (the Windows Forms text
box, which this crate's build script compiles from
`crates/verbatim-e2e/fixtures/text_box_form.cs`), and the `espeak-ng-data` and
`sounds` directories into
`target/e2e-stage` under the workspace root (skipping a copy when the
destination already matches byte-for-byte, file by file for the
directories) and writes a fresh `settings.toml` there — `Settings::for_e2e`
selecting eSpeak NG — before launching that staged copy.
It launches the guardian with `--judge-steps`, so the guardian ends a
Core stuck in one step and starts it again ([the guardian](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0010-the-guardian.md),
section 6); both launch sites, the first and a replacing one, launch it
through `AgentClient::launch_verbatim`, which makes its arguments itself,
the recording's too (below).
Your own build's folder and its `settings.toml` are never read
or mutated by a test run. A remote run stages nothing: the developer copied
the stage to the other machine, and the fixed `settings.toml` is written
there through the agent.

## Environment variables

The harness reads these; set them in the terminal that runs `cargo test`.

- `VERBATIM_E2E_ENDPOINT`: the agent's address, such as
  `127.0.0.1:44001`. Every live test fails without it.
- `VERBATIM_E2E_VERBATIM_EXE`: a path whose folder a scenario stages its
  binaries from, by default `target/debug/verbatim.exe` under the
  workspace root (found from the crate's manifest directory, not the
  working directory); only its folder is read. Setting it skips the automatic build: the named
  binaries are staged as they are. The staged, fixed configuration is the
  same either way.
- `VERBATIM_E2E_REMOTE=1`: a remote run, where the agent, Verbatim and its
  configuration are on another machine, and `VERBATIM_E2E_VERBATIM_EXE`
  names a path in the folder there. Set by `cargo xtask e2e --endpoint`
  ("Running against another machine" below). It skips the local staging;
  the fixed `settings.toml` is still written afresh for every scenario,
  through the agent, so a scenario never leaves a setting changed for the
  next.
- `VERBATIM_E2E_AUDIBLE=1`: an audible run, through the real audio
  device ("Hearing and recording a run" below).
- `VERBATIM_E2E_RECORD`: the run's recording level. Unset or `video`
  records the run with its screen and speech; `detailed` records it
  without the video; `off` records nothing. Any other value fails the run.
  Verbatim's recording process runs the `ffmpeg` on its own `PATH`.
- `VERBATIM_E2E_LOG`: what the Verbatim a scenario launches logs, a level as
  `settings.toml` names it: `disabled`, `info`, `debug_warning`,
  `input_output` or `debug`. After `debug`, categories switch on their own
  routine detail, such as `debug,uia,speech`; the categories are those
  `categories!` declares in `crates/verbatim-log/src/lib.rs`. Unset, Verbatim
  logs at `input_output`, its gestures, the text it speaks and its latency
  lines among them. The lines a run is judged by, defects and UI Automation
  fallbacks, are always written. Any other value fails the run, saying what
  it takes. Verbatim's `RUST_LOG` is made from this alone, so one set in the
  suite's own environment is not used.
- `VERBATIM_E2E_SKIP_LOCAL_ONLY=1`: the run is not on a Windows 11
  desktop, so a local-only scenario run with it set fails ("Local-only
  scenarios" below). Unset, empty, or `0` runs them; any other value fails
  each test saying so. CI's `e2e` job sets it.
- `VERBATIM_E2E_ARTIFACTS_DIR`: the root of the artifacts folders, by
  default `target/e2e-artifacts` under the workspace root.
- `VERBATIM_E2E_COMPARE` and `VERBATIM_E2E_QUIET_MS`: compare mode, a run
  against NVDA, and its quiet period ("Comparing a scenario with NVDA"
  below).

The harness sets these for the Verbatim it launches; nothing else needs
to:

- `VERBATIM_TEST_AUDIO=null`: test-audio mode (above), unless the run is
  audible.
- `VERBATIM_READY_EVENT`: the name of an event the agent created, which
  Verbatim sets once it is ready for input; the harness waits on it.
- `VERBATIM_IGNORE_PIDS`: the Windows Terminal processes, and the console
  hosts they run, that Verbatim must ignore ("The Verbatim under test
  never reads your Windows Terminal" below).

The harness never sets `VERBATIM_TEST_HOOK=none`, which leaves out Core's
keyboard hook: the guardian's integration tests set it, so that their
Cores, some suspended or dumped, do not stall the keys a run sends
([troubleshooting](troubleshooting.md)).

## Running one scenario

The end-to-end test binary (`crates/verbatim-e2e/tests/e2e.rs`) has its
own runner, built on `libtest-mimic` and taking libtest's command line,
with one test per scenario file (`crates/**/scenarios/*.scenario`) named
after the file's stem, so
`cargo test -p verbatim-e2e --test e2e -- --ignored --exact <name> --test-threads=1`
runs exactly that one scenario, the same selection
`cargo xtask e2e <name>` makes. After its
run, `cargo xtask scenario accept <name>` writes its snapshot from what
Verbatim said. The scenario file's format is in
`docs/design/rewrite/scenarios.md`, "The scenario file", and each file
says at its top what it covers. Speech is asserted exactly
(`books/dev/src/reference/testing.md`), and every scenario ends by asserting that nothing
more was said.

Each Windows Terminal scenario opens a window of its own titled
`verbatim-e2e-<name>-<token>`, found by that title, and closes it by the
process the harness started, which owns it, so your own terminals are
left alone, and runs its shell in a folder of the same name
in `target/e2e-stage`, deleted once the window has closed. The terminal
scenarios type through the agent's `TypeText`, which maps each character
with the foreground window's keyboard layout, so any layout that can type
the commands works.

## Keeping your Windows Terminal safe

**The Windows Terminal scenarios never use your own Windows Terminal.**
Windows Terminal runs every window of one installation in one process,
so a scenario that opened its window through `wt.exe` ran inside the
same process as your own terminals, and that process once crashed in
UI Automation, ending every session in it. The
scenarios instead drive a copy of their own: the official portable
release, pinned to the version this machine runs (1.24.12741.0, in
`crates/verbatim-e2e/src/windows_terminal.rs`), downloaded from GitHub
with Windows' `curl.exe`, checked against its pinned SHA-256, for x64 or
ARM64 as the machine is, and unpacked into
`target/e2e-stage/windows-terminal-1.24.12741.0` with a `.portable` file
next to its executable. Portable mode keeps its settings in that folder,
under `settings`, which each scenario deletes first, so every run starts
from the release's defaults. An unpackaged Windows Terminal names the
window class and mutex it finds a running instance by with a hash of its
own executable's path, so the copy never hands its command line to your
installed Windows Terminal, nor yours to it. A local run
downloads it the first time anything is staged; `cargo xtask
windows-terminal` does the same on its own, and a remote run uses the
copy in the stage copied to the other machine.

Each Windows Terminal scenario starts that copy's `WindowsTerminal.exe`
directly, never `wt.exe` from `PATH`, with `-w new --size 120,30 new-tab
--title <title> --suppressApplicationTitle` and the shell, Windows
PowerShell started with `-NonInteractive` so that it prints no notice
that it leaves PSReadLine out, which Windows Terminal could show after
its window is announced (`books/dev/src/reference/crates/verbatim-e2e.md`). Before it
drives the window, it asserts that the process the agent launched owns
the window, and that no other Windows Terminal process opened a window
meanwhile. At cleanup it closes the windows of that copy's process,
which it started and which had no other window, and that process must
exit; nothing else is closed.

Nothing else a run starts can reach your Windows Terminal either. Windows
gives a console program started from a process without a console a new
console, and hands that console to the default terminal application,
which opens it in your Windows Terminal. So every program the agent
starts without a console title, Verbatim and ffmpeg among them,
and every console program the harness itself runs, is started with no console
window (`CREATE_NO_WINDOW`). Every scenario fails if a window of a Windows
Terminal process the agent did not launch appears while it runs.

**The Verbatim under test never reads your Windows Terminal**, since a
stray focus event from it would start an outpost that calls into it,
and a Windows Terminal once crashed inside UI Automation while it was
read. So the agent launches Verbatim with its own request,
`LaunchVerbatim` (`AgentClient::launch_verbatim`): it lists
every `WindowsTerminal.exe` process outside the agent's own jobs, and the
`OpenConsole.exe` processes they host, holds each open for as long as it
keeps the launch, and names their pids to Verbatim in
`VERBATIM_IGNORE_PIDS`, separated by commas. Core holds them open too,
and refuses every event of a window one of them serves. The portable copy a terminal scenario launches is in the agent's
jobs, so it is read as usual. Every scenario fails if Verbatim's log
folder holds an outpost log named for one of those processes. Nothing
else sets the variable, so a Verbatim you start yourself ignores
nothing. What still reaches your Windows Terminal is UI Automation's own
work for any desktop-wide client: while the listener's desktop-wide UIA
registrations exist, UI Automation's code inside Windows Terminal's
process handles each event it raises and reads the registration's cached
properties there, as it does for NVDA or Narrator. Only not registering
desktop-wide would avoid that, and that would lose focus tracking for
every UIA application.
CI's `e2e` job runs `cargo xtask windows-terminal` as a step of its own
before the suite, so GitHub's runner tests the same release, not the
Windows Terminal its image ships.

## Local-only scenarios

Some scenarios are local-only, marked by a `local-only <reason>` line in
their scenario file, because they cannot hold on GitHub's Windows Server
runner. Each gives its reason, with what would let it run there again.

That line is the one place this is recorded, and a scenario cannot be
marked without its reason. A
local-only scenario is part of the suite: every local run and every
remote run includes it. CI's `e2e` job leaves them out of
its groups (`cargo xtask e2e-plan` and `e2e-group` read it) and sets
`VERBATIM_E2E_SKIP_LOCAL_ONLY=1`, so one that ran there anyway would fail
rather than report a pass. The skip comes from that setting alone, never
from detecting the machine, so a local run cannot silently lose a
scenario. Mark a new scenario local-only only when it needs what the
runner's Windows Server lacks, such as Windows 11 Notepad, or fails there
for a cause outside Verbatim, recorded in the known failures, and give the
reason in its `local-only` line.

`cargo xtask e2e --local-only` runs every local-only scenario of the
suite, with any others named beside it; it is a selection, for a change
that touches their paths, and nothing schedules it.

## How CI runs the suite

The `e2e` job runs the suite in groups, `e2e (1)`, `e2e (2)` and on, each
on a runner of its own and all at once, with `fail-fast` off so one
group's failure does not cancel the others; NVDA's system tests are
split the same way. Each group builds, prepares the runner, starts the
agent, and runs its own scenarios with
`cargo test -p verbatim-e2e --test e2e -- --ignored --exact <names...> --test-threads=1`
and `VERBATIM_E2E_SKIP_LOCAL_ONLY=1`. A group's setup, from checkout to
the suite with a warm cache, took about two and a half minutes of the
single job the groups replaced.

A group's scenarios must finish within 11 minutes: the step that runs
them times out then. The limit is met by design, not found by a timeout:
the `plan` job, on Linux, chooses the number of groups every run with
`cargo xtask e2e-plan`, the fewest whose estimates are each within 9
minutes, leaving a minute's margin and a minute for a failure's evidence,
since a failed scenario may wait up to a minute for a minidump on a
stalled runner (one minute for all of a failure's dumps together), and
prints the
`e2e` job's matrix.
It starts from the suite's total estimate over 9 minutes, rounded up, and
adds a group while the greedy split still leaves one over. Nobody edits
the count. The one failure is a single scenario estimated over 9
minutes, which no group can hold: the plan fails naming it, and that
scenario is made faster. A total that grows adds groups on its own.

A coverage run (`books/dev/src/how-to/coverage.md`) keeps the same limit and
budget and gets more groups instead of longer ones: its plan,
`cargo xtask e2e-plan --coverage`, multiplies every estimate by 1.25
(`COVERAGE_SLOWDOWN` in `xtask/src/plan.rs`) before holding it against
the budget, and splits the scenarios as an ordinary plan of that count
would, so `cargo xtask e2e-group` is unchanged (Claude, 2026-11-04),
because one limit for every kind of run stops a hung group at the same
point, and more groups cost runners rather than the run's length. The
factor is the instrumented build's measured slowdown with a margin.

The estimates come from `xtask/e2e-durations.txt`, the median seconds of
each scenario on GitHub's runner. A scenario the table lacks counts as 60
seconds, and a table entry naming no scenario, such as a deleted one, is
ignored. `cargo xtask e2e-durations <runs>` rewrites the table from the
`e2e` jobs of the last `<runs>` completed runs of CI on `main`, read with
`gh`: each scenario's duration in a job's log is the seconds on its line
of the end-of-run summary (below), or, in a log from before the summary,
the time between its `test <name> ... ok` or `FAILED` line and the line
before it, since the scenarios run one at a time; its figure is the median over every job
that ran it. Refresh it when the scenarios' durations change, such as
after making them faster.

The plan reads the suite from the source, since the Linux job builds
neither the registry crate nor the test binary: the scenario files the
test binary builds its tests from, less those marked local-only, and the
one test the binary adds outside them, the agent's session check. Each
group then runs `cargo xtask e2e-group <index>/<count>`, which takes the scenarios from
the test binary's own listing and the real registry, fails naming the
difference when they are not the plan's, so a scenario is never dropped
silently, and prints its share, one name a line, split as the plan split
it: the longest first, each to the group with the least time so far, so
the split depends only on the scenarios and the table.

Each group uploads, for passing and failing runs alike:

- `e2e-group-<group>`: the group's test output and the agent's standard
  output and error logs, and nothing else.
- `e2e-symbols-<group>`, only when one of the group's scenarios dumped
  Verbatim (a `verbatim-<pid>.dmp` in its directory): the job's
  executables and symbols, which a debugger needs beside the minidump
  ("Reading Verbatim's minidump").
- `e2e-<scenario>`: for each scenario the group ran, its whole directory,
  video included, so one scenario's run is downloaded alone; its
  `summary.txt` says whether it passed. No artifact holds every scenario.
  The step calls `@actions/artifact`, the library `actions/upload-artifact`
  uses, from `actions/github-script`, since that action makes one artifact
  per step.

The scenario artifacts are stored uncompressed (compression level 0),
since the videos are already compressed. A group of about 15 scenarios
stays far below GitHub's limit of 500 artifacts a job.

Started by hand, as `gh workflow run ci.yml -f scenario=<name> -f
repeat=<n>`, the workflow runs its `changes` and `plan` jobs and its `e2e` job, as one job rather than
one per group and without the 11-minute limit, which runs that one
scenario n times, each in its own test process, and uploads every run's copy from the history (below) as the
`verbatim-e2e-history` artifact, so an intermittent failure on GitHub's
runner can be measured without a push for each run. It sets
`VERBATIM_E2E_SKIP_LOCAL_ONLY=0`, so a local-only scenario runs too: that
is how its reason is tested on the runner. The job fails before
any run when n is below 1 or the name does not list exactly one test,
since a misspelt name runs nothing and passes.

## Recording a test scenario's video

`cargo xtask demo <scenario> [--name <name>]` records one scenario on this
machine: it builds and starts an agent of its own, from `CARGO_TARGET_DIR`
when that is set, runs the scenario at the `video` level, and copies the
run's `recording/video.mp4` to `videos/tests/<name>.mp4`, the name being
the scenario's with hyphens for underscores unless `--name` gives one
(`videos/readme.md` describes every video). Like any local run, it takes
over the desktop.

## What a run leaves behind

Every scenario run, pass or fail, keeps its artifacts in
`target/e2e-artifacts/<scenario name>` (under `VERBATIM_E2E_ARTIFACTS_DIR`
when set), whether the agent is on this machine or another, and
losing any of them fails the run:

- `summary.txt`: one fact per line: name, its result (`pass`, `fail`
  with `first_error:`, the first line of its first error, or `no
  snapshot`), latency counts,
  the outpost crashes it saw, and the optional utterances it heard. The
  latency counts and maxima cover every utterance that carries its
  event's time (the startup speech and the desktop's announcement carry
  none): `latency_records` utterances, `latency_reached_audio` of them
  played, and the worst event to queue and event to audio, in
  milliseconds to a tenth, with how many had a time out of order
  (`latency_out_of_order`), which a maximum leaves out. They count
  utterances, not traces, and an utterance's
  event to audio includes the time it waited behind the speech queued
  before it. They are taken once Verbatim has quit, from every speech
  frame it sent, so they include the run's last utterance and a failed
  run's speech after its failing step.
- `latency.csv`: each utterance's step, text, and event-to-queue and
  event-to-audio times, or by how much a time is out of order, when
  Verbatim stamped it before its event, each in milliseconds to a tenth.
- `timeline.txt`: the interleaved timeline of inputs and speech, whole.
- `foreground.txt`: what held the foreground before setup and after
  teardown, so a failure can be read against the desktop it started from.
  After teardown, a `SystemSettings.exe` whose every window is cloaked is
  named as the Settings app suspended rather than listed among the visible
  windows: Windows starts that app ahead of use and keeps it suspended with
  its window cloaked, and keeps a Settings a scenario opened so once its
  window closes, and which of the two it is cannot be told. The cloaked
  "Settings" frame of `ApplicationFrameHost.exe` that hosts it stays
  listed, as cloaked, since the agent's window list does not say which
  application a frame hosts.
- `wait-chains.txt`, only when a launched application's window did not
  open within 30 seconds, opened but did not take the foreground
  within 30 seconds, or opened but the file it was to write once ready
  was not written within 30 seconds: one line per thread, the wait chain (Windows'
  Wait Chain Traversal) of the thread owning the opened window, when it
  opened, and of each window the failure reports as not responding, and
  of the threads of the launched process that own a window, or of all
  its threads when none does. Each line names the window or process and
  the thread, then each node in order, a thread with its process's image
  and pid, an object by its kind (critical section, send message, mutex,
  ALPC, COM, and the rest), each with its state, then whether the chain
  is a cycle, a deadlock. A thread that cannot be read, such as an
  elevated process's, has the error instead, and a launched process that
  has exited has one line saying so, with its exit code. When the request
  for the chains itself fails, such as when the agent does not read them
  within 10 seconds, the file holds one line giving the reason. The same
  lines are appended to the failure message. When the
  window was the scenario's document, which opens before Verbatim, the
  launch fails before any other artifact is collected, and this file, the
  two below and `runner-load-launched-process-<pid>.txt` are the only
  ones.
- `not-responding-wait-chains.txt`, only when the body failed after
  Verbatim had played the application-not-responding sound: read as soon
  as the body fails, while the application may still hang, the wait chain
  of the thread owning each window the desktop reports as not responding,
  then of the foreground window's when it is not one of them, one a line
  as in `wait-chains.txt`, with a first line saying so when no window is
  reported as not responding. The same lines are appended to the failure
  message.
- `runner-load.txt`, whenever the body failed: the machine's load, read
  after the wait chains above and before any dump ("The runner's load"
  below). A line summing it up is appended to the failure message.
- `runner-load-launched-process-<pid>.txt`, beside `wait-chains.txt` and
  only with it: the machine's load as the launch's wait ran out, read
  after the wait chains and before the process's dump, in the same form.
- `verbatim-<pid>.txt` and `verbatim-<pid>.dmp`, only when the body
  failed because a wait for speech ran out (an utterance not queued, not
  started or not ended in time), or failed after the
  application-not-responding sound with one of the windows whose wait
  chains were read, a window not responding or the foreground window,
  being Verbatim's own: one pair per process dumped, Core's, then the
  listener's, then each outpost's, never the guardian's, whose state says
  nothing of the wait.
  Each holds the process's state, processor time and
  modules, one fact a line as in `launched-process-<pid>.txt` below, and
  its minidump, read once the wait chains and the machine's load above
  are, while a stalled thread may still be stalled. A line summing them
  up, or saying why the minidump could not be written, is appended to
  the failure message. A failure's dumps, this one and those below, share
  one deadline of 60 seconds, the minute the job's step limit leaves for
  them: a process whose turn comes with less than a second left is not
  dumped, and a line in the failure message names it. A dump the agent
  is asked for while an earlier one that ran out of time is still being
  written is refused at once with that reason. The minidump holds every
  thread's stack and registers and no other memory, so it stays small (a
  few megabytes at most), and "Reading Verbatim's minidump" below says
  how to read it.
- `not-responding-process-<pid>.txt` and `not-responding-process-<pid>.dmp`,
  only when the body failed after the application-not-responding sound:
  one pair for each process other than Verbatim that owns a window the
  desktop reports as not responding, such as `explorer.exe` for a folder
  window, in the form of `launched-process-<pid>.txt` and `.dmp` below
  and within the same deadline, read after Verbatim's dump. A
  wait chain that ends in a call into another process, such as a COM
  call, names nothing past it, while the minidump gives the call each
  thread is in; read it as "Reading Verbatim's minidump" says, with
  Microsoft's symbol server alone for a Windows program. A line summing
  each up is appended to the failure message. A responding foreground
  window's application is not dumped.
- `launched-process-<pid>.txt`, beside `wait-chains.txt` and only with
  it: the process the harness launched to open the window, as the agent
  read it when the wait ran out. One fact a line: whether it still runs
  or its exit code; the processor time it has spent in user and in kernel
  mode, which tells a process busy working from one blocked or idle;
  which `System.Windows.Forms` it loaded, the precompiled native image
  (`System.Windows.Forms.ni.dll`) or the plain assembly
  (`System.Windows.Forms.dll`), which the runtime compiles as it loads,
  or neither; every module it has loaded, in load order; and the
  minidump, or why there is none; and how long the reading took, the
  minidump's writing included. A part the agent could not read says
  why, and when the agent does not read them within 60 seconds, longer
  than the runner's stalls have lasted, the file holds the reason alone.
  The failure message gives the first three facts on one line and names
  these files.
- `launched-process-<pid>.dmp`, with it: the process's minidump, with
  its threads' stacks and information, its handles and its unloaded
  modules, for a debugger such as WinDbg. The agent writes it into the
  run's folder for harness files, and the harness copies it here and
  deletes it there.
- Every file of the launch's log directory, `logs\<pid>` next to the
  launched executable: `verbatim.log`, with the guardian's, Core's and the
  recording process's lines, the latency lines among them, and a file for
  each child, such as `listener.log`. A scenario fails when either of those
  two is missing, when a log lost lines (`the log ends dropped=N`, above
  zero), or when a process that ended deliberately has no such closing
  line, the guardian and the recording process among them once the guardian
  exited with 0.
- `stderr.log`: what Verbatim wrote to the standard output and error it was
  launched with: what its launch met before it had a log, such as the
  Verbatim it replaced, why a launch was refused, declined or failed, when
  there is no log folder, and the whole log if its file could not be made.
  A launch that fails shows a message box and stays until it is closed, so
  the harness sees a Verbatim that is not ready in time, and ends it. When Verbatim did not become ready, the launch fails
  before any other artifact is collected, and the runner writes this file
  and `verbatim.log` from the failed launch's error.
- `replaced-<pid>`, only for a scenario that started a second Verbatim:
  the same files of the replaced Verbatim.
- `recording/`: the recording's folder as the recording process left it
  ("Hearing and recording a run" below), the video `video.mp4` among its
  files, and `recording-2/` for a second start's.
- Any crash dump written during the run ("Crash dumps" in
  [Troubleshooting](troubleshooting.md)).

The folder holds only the latest run; each run is also copied to
`target/e2e-artifacts/history/<scenario name>/<UTC time>-<pass or fail>`,
keeping the newest 100 runs of each scenario, without the video, so an
intermittent failure survives the runs after it. None of this is a retry
mechanism: a failed scenario is reported failed exactly once, and nothing
re-runs it.

## The end-of-run summary

Once every test the run selected has finished, the suite's test binary
prints, after libtest's own result line, a heading and one line per
scenario that ran, in the order they ran:

`end-of-run summary, one line per scenario that ran:`

`summary: notepad_caret pass 41.2s`

Each line is `summary: `, the scenario's name, `pass` or `fail`, and its
seconds with one decimal place followed by `s`, separated by single
spaces; the seconds run from before Verbatim's launch to after the
scenario's artifacts are archived. A tool finds the lines by their
`summary: ` start and splits them on spaces. A run that ran no scenario
prints neither the heading nor any line. The session check,
`agent_reports_an_interactive_window_station`, is not a scenario and has
no line.

## Reading a failure

Match a failure to [the known failures](https://github.com/Neurrone/verbatim/blob/main/docs/flaky-tests.md) before rerunning it or debugging it. `cargo xtask flaky <run-id>` does the matching for a GitHub Actions run: it reads the run's failed logs with `gh run view <run-id> --log-failed` and prints `known: <name>: <entry heading>` for each failed test or scenario an entry names, by the exact name the entry gives in backticks in its heading or a top-level item other than How, Cause and Fix, `new: <name>` for one no entry names, and `unnamed: <job>` for a failed job whose log names no test. It changes nothing.

Once the run's logs are collected, every failure prints three things,
once, where the scenario failed, so that a run cut off later, such as a
GitHub step stopped at its time limit, keeps them; the `failures:` section
at the end of the run names each failed scenario and points there. First, what failed: for a speech assertion, the expected and actual
sequences, escaped (`{:?}`), with the index of the first utterance that
differs and the first character in it that differs; for any other
failure, its panic's message; and any problem found after the body.
Second, the failing step's trace: every line carrying its trace ID in
Verbatim's log and every other log the run collected, merged in time
order, each prefixed with its file's name. Third,
the run's timeline up to
the failure: each earlier step on one line (when it started, the input,
and what was said), then the failing step in full, one entry per line,
each prefixed with the milliseconds since the first entry.

The timeline records each utterance as queued, its start as an `audio`
line, and its ending as a `completed`, `cancelled`, or `failed` line (with
the reason), and a pause or resume as `speech paused` or `speech resumed`.
Because the inputs appear alongside the speech they did or did not
provoke, the last line before speech stopped is usually the diagnosis:
the exact input that went out, and whether Verbatim said something close
(wrong wording, a race with unrelated desktop activity) or nothing
relevant at all (a real regression, or focus never reached the expected
control). An utterance that failed because it was cancelled was usually
cut off by something: a key press (injected keys included), a new
foreground window, entering a menu, a focus change that left the focus it
announced, or interrupting speech; the lines just above the `cancelled`
line show what. A timeout and an outright connection failure read
differently: the second appends "underlying error: ...".

## The runner's load

On GitHub's runners every window has at times stopped answering for 5 to
55 seconds at once ([the known failures](https://github.com/Neurrone/verbatim/blob/main/docs/flaky-tests.md), "A stand-in's window that does not answer after it shows"). So every failed body, and every launch whose window did not
appear in time, records the machine's load as it failed, in
`runner-load.txt` or `runner-load-launched-process-<pid>.txt` ("What a
run leaves behind"). The agent reads it with no window or UI call and
without opening any process, so a frozen desktop cannot hold it up, and
gives up after 5 seconds with what it has, each part it did not read
saying so. One fact a line:

- how long the reading took;
- the processor: the share of the whole machine's processor time spent
  busy over a 1-second interval, as Task Manager gives it, and how many
  processes ran;
- memory: the share of physical memory in use, the megabytes available of
  the total, and the commit available of its limit;
- the disks' queue, all physical disks together: the requests waiting or
  in service at the interval's end and on average over it;
- each `dwm.exe`, the Desktop Window Manager, which draws every window:
  its share of the processors over the interval, the processor time it
  has spent since it started, its threads and its working set;
- the 12 processes that spent the most processor time over the interval,
  the most first, in the same form, each `svchost.exe` and any other
  service host ending with the Windows services it runs, from the service
  control manager's list (`services wuauserv, BITS`), which the summary
  line gives too; when the list was not read, a `services:` line says why.

Read it beside the wait chains. A runner whose processor is near 100%
busy names its cause in the top processes: Defender (`MsMpEng.exe`),
Windows Update (`TiWorker.exe`, `TrustedInstaller.exe`, or a
`svchost.exe` running `wuauserv` or `UsoSvc`), search indexing
(`SearchIndexer.exe`), or the recorder's `ffmpeg.exe`. A disks' queue
well above 1 with an idle processor points at the disk; little memory
available, at paging. A runner idle on every count while a window does
not answer points back at that window's thread and the Desktop Window
Manager, whose processor time and threads are given either way.

## Reading Verbatim's minidump

`verbatim-<pid>.dmp` ("What a run leaves behind") answers what each of
Verbatim's threads was doing when the body failed, such as the call its
GUI thread was blocked in when a wait chain says only "blocked". Read it
with cdb ([Debugging other processes with cdb](debugging.md)):

```
cdbX64.exe -z <scenario>\verbatim-<pid>.dmp -y "srv*<repository>\target\symbols*https://msdl.microsoft.com/download/symbols;<build>" -i "<build>" -c "~*k 40; q"
```

- `<build>` is the folder holding the dumped process's executable and
  its PDB, such as `verbatim-core-rewrite.exe` and
  `verbatim_core_rewrite.pdb`, of the build that ran: `target\debug` for a local run while nothing has
  been rebuilt, and for a run on GitHub the downloaded `e2e-symbols-<group>`
  artifact of the same job (`gh run download <run> -n e2e-symbols-<group>`).
  The debugger needs the executable as well as the PDB, because a minidump
  holds no code and x64 and ARM64 stacks are walked with the unwind tables
  in the executable: without it, the frames of Windows' DLLs above
  Verbatim's first frame are still named, and everything below is a guess.
- Windows' own DLLs need nothing from the run: the debugger fetches each
  one's image and PDB from Microsoft's symbol server by the timestamp and
  size the minidump records, so a dump from GitHub's Windows Server reads
  on this machine. It needs network access the first time.
- Use the debugger of the dump's architecture, `cdbARM64.exe` for a dump
  from an ARM64 runner.
- The GUI thread is the one whose id the wait chain's line names:
  `~~[<id in hexadecimal>]k 40` prints its stack alone (cdb prints thread
  ids in hexadecimal, the wait chains in decimal). The blocking call is
  the top of the stack, read downwards to the first frame of Verbatim's.

## Remote-operation fallbacks fail a scenario

A scenario fails, after its body, for every `uia-classic-fallback`
line of an outpost's log: a remote operation that failed
and was read by the classic calls instead, the line naming the program,
its error and the window, or a window marked for classic reading
(`artifacts::fallback_lines`). No scenario expects one. A
fallback found this way is triaged and its cause fixed, not declared
expected, because each fallback until then passed unseen behind speech
that came out right.

## Hearing and recording a run

How a run sounds, and whether it is recorded, are independent:

- A run is silent unless `VERBATIM_E2E_AUDIBLE=1` is set (see
  "Test-audio mode" above), when it plays eSpeak NG through the real
  `WasapiDevice`.
- Every scenario is recorded, in every mode (a local run on a
  development machine, the CI `e2e` job, and a remote run),
  whenever ffmpeg can be started on the agent's machine. Set
  `VERBATIM_E2E_RECORD=off` to turn recording off. A run is recorded by
  Verbatim itself, its folder in
  `target/e2e-artifacts/<scenario name>/recording/`, the video with its
  speech as `video.mp4` there, on the machine running the tests, pass or
  fail.

Listening live and recording work together, over Remote Desktop or on a
local machine, because the recording's audio does not come from any audio
device: Verbatim records it itself (decision D16 in
`books/dev/src/explanation/architecture.md`).

**To hear a run on another machine live:** connect to that machine's
signed-in session by any means that redirects its audio, such as Remote
Desktop signed in as the same user, which takes over that session rather
than creating a second one, and run the scenario audibly. As with any RDP
disconnect, see [Troubleshooting](troubleshooting.md)'s note on a locked
desktop silently swallowing `SendInput` if gestures or keys stop landing
after a session.

Every run speaks through eSpeak NG, audible or not, so the speech
assertions are the same in every mode.

**How a run is recorded**
(`crates/verbatim-e2e/src/run_recording.rs`). The launch names the level
and an empty folder, `--record <level> --record-folder <run
directory>\recording`, which the harness empties first; the guardian
starts its recording process, which at the `video` level copies the
screen into ffmpeg, and starts Core only once it is ready, so the harness
waits up to 65 seconds for Verbatim's start. Core says the level after
its start sound ("Recording with screen and audio capture enabled"),
which every scenario's start speech expects. After the guardian exits,
the harness waits for the folder's `recorder.jsonl`, up to a twentieth of
the run's length plus 120 seconds,
the recording process's account of its finishing, before it waits for the
launch's job to empty, since the recording process is in that job. At
cleanup a guardian still running is ended alone first, so the recording
process finishes the folder, and its job after. `Scenario::finish_recording`
copies the folder into the scenario's artifacts and checks it: the
account names no log left unfinalized, no failed seal and, at `video`, a
join of at least one sound file; `recording.sqlite` loads; and at `video`,
the video's lines, read from the database, started and closed, and the frames it counts reach the end
of the scenario's body, read on the performance counter and placed on the
run's clock by the recording's header, or the guardian's last line where the body ends with Verbatim's own exit, since the video stops only after the guardian ends. [Recording and replay](../explanation/design/recording.md), "The recording process", gives the
recording process's own rules.

A local run therefore needs ffmpeg on `PATH` to record
(for example `winget install ffmpeg`, then a new terminal), or
`VERBATIM_E2E_RECORD=off`, and so does a remote run on the other
machine. The CI `e2e` job installs ffmpeg and
uploads every video in its scenario's artifact.

The video needs a desktop that is being drawn. An RDP session that is
connected, or a console session no RDP client has touched, both
are; a session left behind by a plain RDP disconnect is locked, which
breaks the run itself before it matters for the video (see
[Troubleshooting](troubleshooting.md)'s note on a locked desktop).

## Comparing a scenario with NVDA

A scenario can also run against NVDA instead of Verbatim, asserting
nothing, to see what it expects beside what NVDA says, step by step, as
an exploration tool: [the NVDA transcript guide](nvda.md), "Comparing a
scenario", gives its rules, how to run it, and which scenarios cannot be
compared.

## Running against another machine

`cargo xtask e2e <scenario>... --endpoint <address>:44001 --verbatim-dir
<folder>` runs scenarios against an agent already started on another
machine or VM, launching the Verbatim in that machine's folder: it builds
the test binary but no agent, starts none, and sets `VERBATIM_E2E_ENDPOINT`,
`VERBATIM_E2E_REMOTE` and `VERBATIM_E2E_VERBATIM_EXE` for each run.

That machine needs Windows 11 with a signed-in interactive session that
does not lock or sleep, the Visual C++ runtime, ffmpeg on its `PATH` for
recording, its network adapter on the Private profile, and an inbound
firewall rule allowing TCP 44001 on that profile only (for example
`New-NetFirewallRule -DisplayName "Verbatim Agent" -Direction Inbound
-Protocol TCP -LocalPort 44001 -Action Allow -Profile Private`, run once
as an administrator). Copy into one folder there the folder a local
`cargo xtask e2e` run stages, `target/e2e-stage` (Verbatim's binaries,
the Windows Forms text box, eSpeak NG's data, the sounds and Windows
Terminal), and
`verbatim-agent.exe`; start the agent in the signed-in session with
`--bind-address` set to that machine's address. The agent has no
authentication, injects real input and launches programs, so whoever
reaches it controls that machine: give it an address other than loopback
only on an isolated network, such as a VM's private virtual switch, an
accepted risk (the architecture's D3). A run
installs nothing there and restores nothing; the scenario's settings,
logs, dumps and recordings travel through the agent.

Recordings take their audio from Verbatim's own rendering (D16), so no
virtual audio device is provisioned and a run can be heard live over RDP
or locally while it is recorded. The desktop stops rendering in a
disconnected session, so screen capture needs the session attached, or a
headless run. Loopback capture from a virtual audio device is not used,
because it made recording and listening mutually exclusive.
