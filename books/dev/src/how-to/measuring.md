# Measuring

How to measure Verbatim's latency, wake-ups and processor time on this machine.

## Measuring performance

Verbatim is judged on latency, wake-ups and processor time together
(`legacy:books/dev/src/explanation/design/wake-ups.md`), because a latency
figure alone hides a cost paid on every event. A change passes only if
no workload's wake-ups or processor time rise beyond the run-to-run
variation, unless the rise is its stated purpose and Dickson has agreed
to it; a change that removes a thread shows its wake-ups gone and no
other thread's grown by more than it saved.
`cargo xtask trace scenario` measures them on this machine against a
locally running agent, which it starts and ends itself. It takes over the
desktop as every end-to-end run does, so run it on the console (`cargo
xtask park`) or when the desktop is free, never during a build, and never
with another run going. It does not build Verbatim: build what the run
stages first, the debug binaries, or the release ones for `--release`
("The desktop each run starts from" in [the end-to-end suite](../explanation/design/e2e.md) lists
them). It writes under `target\perf\<label>`, which each run replaces
when the label is the same.

Every measurement reported for Verbatim gives the same figures, so that
runs compare: latency per stage and end to end as
the minimum, P50, P95, P99, and maximum observed, never other
percentiles; the latency of each cross-process hop on its own (an outpost
or the listener to Core, Core to an outpost, the synthesizer host), with
the same five figures, split into the hop itself
and the work on each side; and wake-ups and processor time for every
workload, with the top wakers and readying stacks across all threads, not
only the path to speech. User-cost measurements trace at the `info` level,
with `VERBATIM_E2E_LOG=info`, and on default-mode workloads. Compare with the earlier figures recorded in the design
records rather than rebuilding old commits, except where no earlier
figure exists. No per-process energy estimates: they are impractical.

In a web page, a measured key's step ends `until handled`, not `until
caret`. The agent finds a caret there by reading the page's text before
it, in Edge while Edge handles the key, so the time to speech grew with
the caret's place in the page, from 12 to 50 ms over 80 lines
(2026-12-26).

### Wake-ups and processor time: cargo xtask trace scenario

`cargo xtask trace scenario <name> --after <seconds> --seconds <seconds>
[--release | --verbatim-exe <path>] [--audible] [--wakers <thread>]...
[--stacks <thread>]... [--samples <thread>]... [--symbol-server] [--keep]
[--label <label>]` runs one scenario,
starts a CPU trace `--after` seconds in, stops it `--seconds` later, and
reads it with `verbatim-trace-waits` (`crates/verbatim-trace-waits/src/main.rs`):

- `waits.txt`: every thread of Verbatim's processes, with how many times
  it was woken, its time on a processor, and its ready waits. A wait that
  the trace's end or beginning cuts is told apart from them, as is a thread
  with no switch in the trace.
- `by-name.txt`: the same totalled by process and thread name, the most
  woken first, after the totals for each process and for all.
- `wakers-<thread>.txt` for each `--wakers`: which threads woke the threads
  of that name after a blocked wait.
- `stacks-<thread>.txt` for each `--stacks`: where they were readied from.
- `samples-<thread>.txt` for each `--samples`: where their processor time
  went, by module and by function.

The command chooses the build it stages: this tree's debug build, its
release build with `--release`, or with `--verbatim-exe <path>` another
build, such as a worktree of an older commit, to compare against. It
passes that path, the other build's `verbatim-guardian.exe`, to the
scenario as `VERBATIM_E2E_VERBATIM_EXE`, cannot be combined with
`--release`, and refuses to start unless the path's folder holds
everything a run stages: `verbatim-guardian.exe`,
`verbatim-core.exe`, `verbatim-outpost.exe`,
`verbatim-listener.exe`, `verbatim-recorder.exe`,
`verbatim-synth-host.exe`, `text_box_form.exe`, `espeak-ng-data`,
`sounds` and `extensions`, naming each one missing. A build that lacks only
`extensions`, being older than the built-in modules, is run without them. It
also refuses
to start while `VERBATIM_E2E_VERBATIM_EXE` is set in its environment,
since it sets that variable itself.

Stacks and samples name Verbatim's own functions, for certain only when the
build has debug information (below), from the build's PDBs
(`target\debug`, `target\release` with `--release`, or the named build's
folder with `--verbatim-exe`), and system and
kernel code by its exported functions. `--symbol-server` passes
`--symbol-server` to the reader for those reports, so system and kernel
code is named from PDBs fetched from Microsoft's
public symbol server and kept in `target\symbols`; it needs network
access.

A frame reads `module!function` when debug information says that function
holds the address, and `module near symbol` when only the nearest public symbol
or export before it is known, so the code may be another function's. System
and kernel code reads so, and so does third-party code in a development
build ([setup](setup.md), "The workspace-hack crate"). A release build has no
debug information, so our own functions read so there too; build it with
`CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` in the environment for sure
names, though functions with identical code still read as one, since the linker
keeps one copy of them in an optimized build.

A thread is named as the reader takes it: a name (`verbatim-core-io`), or
`<process.exe>:<name>` for that process's threads of that name, an empty
name meaning threads without one (`verbatim-outpost.exe:` for UI
Automation's own threads in the outposts), or `<process.exe>:#<thread id>`
for one thread by its id, such as an unnamed waker a wakers report named. The trace is deleted once read
unless `--keep` is given; a kept trace is about 20 MB a second, so delete
it from `C:\ProgramData\Verbatim\Traces`, with its `.NGENPDB` folder, as
soon as it has been read again (`cargo xtask trace waits <trace.etl>
...`). Delete it with `cmd /c del` or `cmd /c rd /s /q`: PowerShell's
`Remove-Item` fails there even with `-Force`, because an ordinary account
may delete in that folder but not change attributes, which `-Force` needs.

The window must lie inside the scenario, away from its start and its end.
The command fails when the scenario had ended before the trace did, and
after a trace that covered a scenario's start or end, File Explorer has
three times kept putting the focus on the taskbar's Start button whenever
the desktop was brought forward, and every scenario then failed at its
start with "Start toggle button not pressed" spoken first. It has come with
no trace too (2026-12-28). Restarting File Explorer clears it, and so did, once,
Tab and Shift+Tab with the desktop in front, after which the desktop's list had
the focus again. A scenario's length is in its log
(`finished in`).

A measurement of what a user pays traces at the `info` level, as a
user runs Verbatim: set `VERBATIM_E2E_LOG=info`, since
the suite's own level also logs each gesture and utterance, whose cost
would be measured too.

Idle Verbatim, started directly with nothing happening, is traced by hand:
start `target\debug\verbatim-guardian.exe`, wait 12 seconds, `cargo xtask trace
start`, wait 8, `cargo xtask trace stop`, end Verbatim by its process id,
then `cargo xtask trace waits <trace.etl> --by-name` and delete the trace.
An idle period is time, which the suite's scenarios may not wait on.

Counts in one window depend on what part of the scenario it caught, so
compare per unit of work (per key event, per announcement, per message)
or, for a scenario with a fixed workload, totals over the whole
scenario. Threads that exist
only for the harness, such as the control plane's readers and writers,
are reported with the rest and left out of comparisons.

### The trace commands themselves

`cargo xtask trace start` and `cargo xtask trace stop` record a Windows
Performance Recorder trace with WPR's built-in CPU profile (context
switches, ready threads, and a CPU sample of every processor each
millisecond, with stacks). WPR needs administrator rights, so run
`vm\scripts\Register-VerbatimTraceTask.ps1` once from an elevated
PowerShell; it registers tasks that run WPR as SYSTEM and that your
account may start without elevation, as the park task does. `start` throws
away any recording WPR was making, your own included. Windows makes the
recording, so a command that is stopped does not end it: five minutes after
its start Windows throws away one that nothing stopped. Tasks registered
before there was a limit are refused, and the script registers them again.
Both commands are refused while another command runs scenarios in the same
checkout, whose own recording they would end; start a trace by hand before
that command, and stop it once it has ended. Nothing guards one
checkout's recording from a start in another.
`stop` writes
the trace to `C:\ProgramData\Verbatim\Traces\verbatim-<time>.etl` and
names it in `last-trace.txt` there; that folder is readable by your account,
and your account may delete what is in it. `cargo xtask trace waits <trace.etl>
[report] [process.exe ...]` reads a trace with `verbatim-trace-waits`, any
of its reports (`--by-name`, `--wakers`, `--stacks`, `--samples`,
`--blocked`, `--timeline`, `--schedule`, with `--symbols <folder>` for the PDBs of binaries run from a copy, such as the
end-to-end harness's `target\e2e-stage`). Stacks and samples name kernel
frames by the kernel's exported functions; add `--symbol-server` to fetch
the PDBs of the system images they pass through from Microsoft's public
symbol server, which name far more functions than the exports do.
The PDBs are kept in `target\symbols` (`--symbol-cache <folder>` for
another folder) and reused by later runs; the reader prints what it
fetched, found in the cache, or could not get, and an image without a PDB
falls back to its exports. Read a kept trace before the next build: the
reader takes each program and PDB as it is now, so after a build even a
`module!function` can be wrong. Windows' own `tracerpt` does not
decode context switches, and the Windows Performance Analyzer is not
installed.

`--blocked <process.exe>:*` lists the long blocked waits of any
process's threads, an application's as well as Verbatim's, with the
stacks each waited on and was readied from: what an application's UI
thread, or a Verbatim thread waiting on it, was doing while it stalled.
A thread that hangs to the end of the trace is listed as still blocked, or as
ready and not run, with no stack, because Windows records the stack it waited on
only as it runs again.
A stall at an application's start falls outside the window `cargo xtask
trace scenario` allows, so trace it by hand: `cargo xtask trace start`,
run the scenario, `cargo xtask trace stop`.

`--timeline <thread> <from> <to>` shows what a thread did in a window of
a few milliseconds, taken from the logs' times: every blocked wait in it,
however short, with its stacks, and every CPU sample, with its stack. Use
it on an application's UI thread and on UI Automation's I/O thread in the
application (the unnamed thread whose stacks hold
`OverlappedIOManager::IoThreadProc`) to see how a UIA call from Verbatim
was served there, and on the Verbatim thread that made the call.

`--schedule <from> <to>` prints every context switch and readying of a
window of a few milliseconds, on every processor, with priorities, boosts
and idle states: use it when a thread was readied in time but ran late, to
see what held its processor. A processor with no lines in the window
stayed idle or kept one thread throughout; where most have none while
threads queue on the others, Windows may have parked them. A switch to the
idle thread at priority 63 marks a processor that is parked, though Microsoft
does not document it, and one parked while already idle keeps 0. The
performance counter `\Processor Information(*)\Parking Status`, read during
the run, covers those too. From
Git Bash, set `MSYS_NO_PATHCONV=1`, or the times are rewritten as paths.

### From a key to what is heard: the key_to_sound example

`cargo run --release -p verbatim-audio-wasapi --example key_to_sound -- keys
--window <text of its title> --keys down --count 20` presses a key in the window in
front and times it until Windows has the first frame of the answer that is loud
enough to be heard, by a capture of what the device plays. It asks nothing of the reader, so Verbatim and NVDA are timed
alike. Start the reader and the window yourself. Give both the same synthesizer and
set each of its settings, the voice too, since the two readers' defaults differ. `known` proves the capture's times on a sound played at a known
time, and `overlap` times what starts while something else plays. Read the count and the
reasons of the keys it left out with every figure. The file's header lists the options.
`--limit-ms` waits longer for a slow answer, and `--stretches` prints when each sound began and
ended, for how long a cut took and the silences inside speech. The capture hears every program,
a terminal's bell among them: a sound of the same few lengths in every run is not a reader's.

Verbatim's own latency line ends when the device's clock has passed the first frame,
and that clock does not see all of the wait: at times, for some seconds or minutes, the capture
has all that is played a period of 10 ms or two later than any stream's clock says, on a stream
kept started and on one just started alike. So take turns between the readers, a few
keys each, with nothing else running, and keep other programs silent, since the
capture hears them too.

With no stream to play, the audio engine stops, and the capture gets no packets. The
frames it counts but does not give as it starts again come before the first
of the stream that started it, as `known` proves, so a key is timed after them. To time both
readers from a stopped engine, set both to keep the device awake for 1 second and give
`--quiet-ms 16500`: NVDA leaves its speech stream running for 10 to 15 seconds after it
last spoke (`_IDLE_TIMEOUT` and `_IDLE_CHECK_INTERVAL` in `nvda/source/nvwave.py`), so
after a shorter quiet only Verbatim starts the engine. An answer that starts it is not to be
compared to the millisecond with one on a running engine: as it starts, the engine takes
frames faster than they play, by about 12 ms in the first 50, by the capture and by the
stream's own clock.

### One crossing between processes: the crossing example

`cargo run --release -p verbatim-process --example crossing -- --shape
<floor|direct|relay>` times one crossing between two processes over
unnamed overlapped pipes like Verbatim's, with nothing else of Verbatim's
on the way: the parent plays Core and a contained child plays a reader, and each
round is a tell, Core's request and the answer, each leg timed one way.
`floor` uses the system's pipes and completion ports alone. `direct` adds
the product's framing, `PortReader` and `PipeWriter`, with the child's
producer posting its tells to the child's I/O thread and Core reading the
pipe itself. `relay`, the product's path, adds a relay thread, as Core's
I/O thread, that posts each frame to Core's port.
The file's header lists the options. It prints
each leg's percentiles and every crossing slower than `--slow-us` with its
UTC times, so a trace taken around a run (`cargo xtask trace start`, the
run, `cargo xtask trace stop`) can be read at each slow crossing with
`--schedule`; its threads are named `crossing-core`, `crossing-relay`,
`crossing-producer` and `crossing-io`, and its processes are both
`crossing.exe`.