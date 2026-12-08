# Guardian

The design for the guardian, in [the skeleton phase](../roadmap/skeleton.md), over the rewrite's process roots ([the rewrite's design](rewrite/design.md)). A guardian process, `verbatim.exe`, starts Core and starts it again after it dies; Core takes one path on any panic; and the guardian owns the single instance, the end of the session, hang detection of Core, dumps of Core, the generations and the restart breaker. What each thread does on a panic, the hook's pass-through and watcher, and a reader's stalled threads are [containment](containment.md)'s. Decided with Dickson on 2026-11-05, after an adversarial review.

Terms used here:

- **Guardian**: `verbatim.exe`, the process that starts Core and starts it again after it dies.
- **Core page**: one small unnamed shared-memory section per Core process, created by the guardian and inherited by Core (section 4).
- **Busy stamp**: one 64-bit value a thread writes when it starts a step of work and sets to 0 when it goes back to waiting; only that thread writes it.
- **Core's thread**: the thread that runs `Core::step`.
- **Generation**: one Core process with the processes of its life, the listener, the outposts and the hosts Core's shell launches ([the protocol's design](protocol.md), change 1), all in the job object the guardian creates for it, the generation job.
- **Old children**: the processes of a generation whose Core has ended, while the guardian waits them out (section 7).
- **Restart breaker**: the guardian's limit on restarts (section 8).

## The problem

Nothing outside Core can restart it. A panic on Core's thread leaves Core running but mute, with the hook holding caret keys only Core releases; a dump written at a panic would read the trace's ring while Core's thread may be writing it; a hang is never detected; a crash goes to Windows Error Reporting; and a restarted Core would start new outposts while the old ones are still inside their applications.

## 1. Processes, images and launch

- **`verbatim.exe`** is built from a new crate, `crates/verbatim-guardian` (planned), classed as Windows-specific in `xtask/src/tiers.rs`. Its dependencies are `windows`, `verbatim-process` and `tracing`: no COM, no UIA, no third-party native code. It has one thread, plus a short-lived thread per minidump. Its first act is `verbatim_process::clock::hand_on`, so the guardian, Core and every child share one clock offset.
- **`verbatim-core.exe`** is the `verbatim-app` package with its binary renamed. It refuses to run without `--guardian` and tells the user to run `verbatim.exe`, so there is one code path.
- The guardian passes Core its command line, environment and standard handles, inherited with no pipe, so no pipe can fill and block a thread that logs.
- `--guardian` carries handles inherited through `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` only: the Core page; manual-reset events Core sets (`running`, set by Core's shell as it applies the reducer's `Ready` effect, so readiness has one source (Claude, 2026-12-08); `exiting`; `snapshot_wanted`); and events the guardian sets (`stop_quit`, `stop_replaced`, `snapshot_taken`). Core waits on the stop events with one threadpool wait each, both guarded edges. `--extensions-off` is passed on the last restart only.

## 2. Core's one panic path

**In Core, a panic anywhere ends Core, and the guardian restarts it** (Dickson): no thread absorbs a panic and nothing is rebuilt in place, because every thread of Core shares facts with the others and a restart is the one recovery whose result is known.

### 2.1 The busy stamp

Core's thread writes `reducer_busy` in the Core page: the raw `QueryPerformanceCounter` value when a step begins, and 0 when the step's effects are handed to the shell. Two relaxed stores per step suffice, because no other data is published through it. The hook reads it to judge age ([containment](containment.md), section 3); the guardian reads only whether it changes (section 6). It is the one record of Core's thread's liveness; Core's shell I/O keeps no watch of its own.

### 2.2 Ending Core

Every thread of Core runs under the spawner's `RestartCore`, and every edge under `edge::guard`, so a panic anywhere reaches `core_exit::restart(reason)`, which does this in order:

1. **The panic hook**, still inside the panic, fills the crash record, sets `snapshot_wanted` and waits up to 2 seconds for `snapshot_taken`, so the dump shows the panicking frames (section 9).
2. **The keys in Core's line go out in order**, where possible.
   - What goes: every stroke and deferred transition of the key line (`Keys`, the driver's own record), in line order, in one `SendInput`. Core's process is the one sender of every key ([the rewrite's design](rewrite/design.md), "What Core may ask", Dickson, 2026-12-04), so nothing in the line waits on another process and the whole line can go.
   - Who sends: on Core's thread, `core_exit::restart` reads the line through the key module's one function. On any other thread it posts `ReleaseHeldKeys` with a one-shot reply to Core's thread, whose loop takes it between steps as a shell command, never as an input to `Core::step`, and waits at most 250 ms; a Core thread that is stuck, or is the one that panicked inside a step, never answers, and the keys are lost. The reply is answered once or dropped with the process.
   - A torn line is never sent. The line is one value, `Whole(line) | Taken`: each of its two mutating transitions takes it out, leaving `Taken`, and puts the new line back on return, so a panic that unwound through one leaves `Taken`, which sends nothing. Reason: a torn line could send a key twice or not at all, and a state value rather than a flag beside the line makes it unrepresentable.
3. **The process ends** with `TerminateProcess(self, EXIT_RESTART_REQUESTED)`. No other teardown runs, because the state that panicked cannot be trusted, and the settings are already on disk, since the saver writes on every change. Its children's pipes close with its process, and the guardian waits them out before the next Core starts (section 7).

The input that panicked is written alone as a one-line dump beside the minidump.

**The hook thread** cannot wait inside the hook procedure, because Windows holds every key system-wide while it runs. `guard_hook` returns at once: it swallows the key if this transition already posted a `Held` or `Deferred` report, since Core would send that key again from its line, and otherwise passes it; a flag in `HookState`, reset at each call, records that. It posts `WM_CORE_RESTART` to its own thread, whose message loop unhooks and only then calls `core_exit::restart`; the snapshot then lacks the hook procedure's frames, and the log has the panic's location. A `GetMessageW` error, or the loop ending for any reason but `WM_QUIT`, takes the same path. A failed wait in Core's shell I/O takes it explicitly.

A panic that recurs whenever the same input arrives therefore takes the whole path: a restart, the breaker's next restart, its last restart without extensions, then shutdown. Nothing is quarantined (Dickson). Prevention is [lints and unsafe](lints-and-unsafe.md)'s lints and generated tests.

### 2.3 The trace at Core's end

Core's end writes nothing of its own: the panic hook never touches the trace's ring, which removes a deadlock with, or a torn read of, a ring Core's thread is writing. The guardian takes the trace instead, from outside (Claude, 2026-12-04):

- The guardian creates the section that holds Core's ring, as it creates the Core page, and hands it to Core at launch; Core's thread is its one writer. Each process's ring is in a section its parent created ([the rewrite's design](rewrite/design.md), "The trace"), so Core's shell creates its children's ([the protocol's design](protocol.md), change 1).
- After Core's end, by panic, crash, fast-fail or hang alike, the guardian reads the trace's window from the section it holds and writes it beside the dump (section 9), and the trace's replay reads it from there. This is how the trace's "dump just before a process dies of a panic" is written for Core.
- Each record in the ring carries its length and a checksum, so the reader stops at a last record cut mid-write. Reason: the ring has one writer, Core's thread, and the snapshot may catch it mid-record; a self-checking record needs no lock or ordering between the writer and the guardian.

### 2.4 A hang

A step of Core's thread that does not return is a defect. Past Core's step limit (section 6) the hook passes keys and the guardian begins judging; it sees `reducer_busy` stay nonzero and unchanged past that limit and its confirmations, writes a dump from outside, ends Core and restarts it (section 6).

### 2.5 What users hear

On a panic or a hang, Core ends with no sound of its own; the new Core plays the start sound, then speaks the focus. There is no announcement of the restart. When the breaker stops Verbatim, nothing is heard (section 8).

## 3. Single instance, replacement and the end of the session

The guardian owns a **hidden top-level window** of class `VerbatimGuardian`, because a message-only window receives neither `WM_QUERYENDSESSION`, `WM_ENDSESSION` nor `WM_POWERBROADCAST`.

- **The end of the session.** The guardian raises the screen reader flag at its start and clears it at its exit. On `WM_QUERYENDSESSION` it answers yes and marks the session as possibly ending; while marked, a Core exit is neither counted nor restarted, but held. `WM_ENDSESSION` with `wParam` true: it clears the flag and exits, whether or not Core still runs. With `wParam` false (a cancelled sign-out, another application's veto, or Restart Manager's `ENDSESSION_CLOSEAPP`): it clears the mark and, if Core exited meanwhile, ends and waits out its generation (section 7) and starts a new one, uncounted, because Windows ended it. It takes over `crates/verbatim-app/src/screen_reader_flag.rs`'s reading of `wParam`.
- **Single instance, through a private namespace** (Dickson), with no window-message filter. The boundary descriptor holds the user's SID and the guardian's integrity level. Inside it: the **instance mutex**, held by the guardian for its life; the **replace event**, in the guardian's wait with its other handles, so a request costs no wake-up; and the **declined event**, an auto-reset event the running guardian sets to refuse a request. No event tells a new launch the running guardian's state: the running guardian decides each request from its own phase, because it alone sees that phase in order, and two state events set and cleared in turn could be read between the two writes, both clear or both set (Dickson, 2026-12-08). A lower-integrity process cannot open a namespace whose boundary carries a higher label, so it cannot stop a higher-integrity Verbatim, which removes the process-wide `ChangeWindowMessageFilter(WM_QUIT)` in `crates/verbatim-app/src/single_instance.rs` (the security model's C6). A new guardian finding the mutex held compares its token's integrity with the running guardian's and, if its own is lower, logs why and exits. The running guardian's pid comes from its hidden window, found with `FindWindowExW`. NVDA's message box when the old instance cannot be ended, and the 2-second wait after `TerminateProcess`, are kept.
- **Launch rules** (Dickson). A new guardian opens the namespace and:
  - **mutex free or abandoned**: takes it and starts; an abandoned mutex means the old guardian died, and its kill-on-close job ended everything with it;
  - **mutex held**: it takes the namespace's **request mutex**, held until its request is answered, so one request is in flight at a time and each decline answers the request that asked (a second launch waits for it, and takes its turn); it sets the replace event and waits for the mutex's release or the declined event. The running guardian answers by its own phase: **starting**, it sets the declined event and goes on starting, and the launch exits doing nothing; **a Core running**, a replacement: it sets `stop_replaced`, and Core stops at once with no exit sound, closes its children's pipes, saves and exits with 0; the old guardian waits out its generation (section 7), clears the flag, releases the mutex and exits; **between Cores, or shutting down after the breaker**, it starts no other Core, waits out the generation, clears the flag, releases the mutex and exits. A released mutex starts the launch afresh, its crash count at zero;
  - **an unresponsive old guardian**: if the mutex is neither released nor the request declined within the old guardian's longest wait plus a margin (the exit save, the readers' shutdown limit of section 12 and the 2-second bound of section 7: about 25 seconds while the shutdown limit is 21 seconds, recomputed from the same sum when it becomes 1 second), the new guardian ends the old one, whose kill-on-close job ends everything left, and takes the abandoned mutex.

So every old process is gone before the new Core starts.

## 4. The Core page

It holds only what a kernel object cannot carry, each field with one writer:

- **`reducer_busy`** (u64): written by Core's thread, read by the hook and the guardian. It is memory because the hook reads it on every key, and an event set on every step would cost a system call on the event path; relaxed ordering suffices, since readers act only on its value or change.
- **`io_busy`** (u64): the busy stamp of Core's shell I/O thread, set while it handles a completion; read by the guardian as it reads `reducer_busy`. Reason: no peer is always up to keep a beat, and a busy stamp needs no traffic.
- **The speech root's busy stamp** (u64): written by the speech root, the root on its own thread in Core's process ([the protocol's design](protocol.md), change 11), read by the guardian as it reads `reducer_busy`.
- **`startup_progress`** (u64 counter): written by Core's main thread until `running` is set, read by the guardian for change only.
- **The crash record**: the faulting thread's id, the address of the `EXCEPTION_POINTERS` or 0, and a reason code, written once by the thread that claims it through a process-local `OnceLock`, and read only after `snapshot_wanted` is signalled, whose `SetEvent` and wait order the write before the read.

Nothing else is shared: the phase is the `running` and `exiting` events, commands are events, exits are process handles. The guardian uses the crash record only as an argument to `MiniDumpWriteDump`, so a corrupt page can at worst give a poor dump.

## 5. Jobs, and learning that processes have exited

- The guardian creates each generation job with `KILL_ON_JOB_CLOSE` and starts Core suspended inside it; every process of the generation runs in it. **If the guardian dies**, every one of them dies with it, mid-call (Dickson), because keeping Core alive without its guardian would need a second owner of the single instance and the restart. The next launch takes the abandoned mutex with no old child left.
- **Each child's job nests inside it.** Core's shell creates one per child it launches, and holds it in its resource table ([the protocol's design](protocol.md), change 1). The jobs keep their memory caps but not `KILL_ON_JOB_CLOSE`; Core ends a child that has not exited at its shutdown limit with `TerminateJobObject`, its `EndChild` effect. So when Core dies, no reader is killed at once: each finds its pipe to Core closed and starts its clean shutdown, which the guardian waits for (section 7). The hosts' sandbox jobs keep kill-on-close and die with Core, since a host holds no connection to an application.
- **A memory cap on Core**: a per-process memory limit on the generation job, its value set once Core's footprint is measured, and no lower than any child's own cap, since a nested job is held to its parent's limits too. Exceeding it ends Core, which the guardian restarts as any other exit (the security model's A2).

Every exit is learnt from **process handles**, never from job messages, whose delivery Windows does not guarantee. When a Core has exited, the guardian reads the generation's process list, opens each process with `SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION`, keeps it only if `IsProcessInJob` confirms it (a pid reused between the list and the open names another process), reads its image name to class it as an outpost, the listener or other, and waits on the handles in its own `MsgWaitForMultipleObjectsEx`, at most 56 at a time, reading the list again when a batch has exited. It logs each one's exit code as it exits.

From those exits it judges when the generation is gone, and so when the next Core may start (section 7).

## 6. Hang detection

The guardian's wait is deadline-driven (Dickson), so it never times a wake it will not act on.

- **What it remembers**: for each watched field (`reducer_busy`, `io_busy`, the speech root's busy stamp, and while starting `startup_progress`), the value last read and when it was first seen, on `QueryUnbiasedInterruptTime`, which leaves out sleep and hibernation.
- **When it sleeps until**: each field's deadline is its first-seen time plus its limit; a busy stamp of 0 has none, since an idle thread cannot be stuck. The guardian sleeps until the earliest deadline, with its other handles in the same wait. On waking it reads every field; a changed field is first seen now.
- **Limits**: Core's thread's is Core's step limit, 1 second, the one limit the hook's bypass also applies ([containment](containment.md), section 3), so a step longer than it is a defect, and a legitimate step this build measures over it is reported as a budget overrun (Dickson, 2026-12-04); the shell I/O thread's and the speech root's are judged as Core's thread's is; the hang judgement is not turned on in normal use until the longest legitimate steps (a terminal flood's diff, the largest focus and text inputs) are measured under the limit, since the guardian cannot tell a slow step from a stuck one (Dickson, 2026-12-08); startup's is the longest bounded step of Core's startup this build measures, plus a margin, about 14 seconds until then (Claude, 2026-12-04).
- **Stuck** only after three observations of one value: at the deadline wake, then at two confirming wakes 1 second apart, so a hang is judged about two seconds after its limit: about 3 seconds for Core's thread (Dickson, 2026-12-04), and the same for the shell I/O thread and the speech root. A resume (`PBT_APMRESUMEAUTOMATIC`) discards confirmations under way and makes every field first seen now. Reason: the guardian judges only what it saw while awake, so a sleep, a paused virtual machine or Modern Standby's throttling gives a thread the confirmations' two seconds and a fresh limit.
- **Starting** is judged by progress, never by a fixed deadline: before each stage of Core's startup, and before each bounded wait inside one (the GUI's start, the start of its peers), Core increments `startup_progress`, so a slow sign-in whose stages each end is never judged hung. The synthesizer attempts and the device's opening are the speech root's, on its own thread ([containment](containment.md), section 1.5), not stages of Core's startup; the listener's start registrations come after `running`.
- **Exiting**: Core not exited within about 15 seconds of `exiting` is hung.
- **A debugger** attached to Core (`CheckRemoteDebuggerPresent`) suspends judging.

A hang means: snapshot Core, terminate it, count a crash and restart (section 8), then write the dump from the snapshot (section 9).

Idle cost: every busy stamp is 0 while its thread waits, so an idle Verbatim gives the guardian no deadline and no wake.

## 7. A dead Core's generation ends before the next Core starts

An application's new outpost starts only after the old outpost serving it has exited, so two Verbatim processes never talk to one application through UIA, a timed-out request still queued in the application included (`books/dev/src/reference/uia-bugs.md`). So after Core's exit the guardian ends Core's whole generation and starts the next Core only once it is gone (Dickson, 2026-12-07):

- **The clean wait.** Core's children's pipes close with Core's process, so each reader runs its ordinary clean shutdown ([containment](containment.md), section 5). The guardian waits until the generation job is empty or the readers' shutdown limit passes (section 12). The readers keep no limit of their own once Core is gone, so the guardian holds this one timer.
- **The end.** It then calls `TerminateJobObject` on the generation job, waits on every process of it by handle (section 5), and starts the new Core only when all have exited, up to a bound of 2 seconds. Reason for the bound: `TerminateProcess` "stops execution of all threads within the process and requests cancellation of all pending I/O. The terminated process cannot exit until all pending I/O has been completed or canceled" (Microsoft's `TerminateProcess` reference), so a process whose driver never completes an I/O stays unsignalled. At the bound the guardian logs each process still there, by pid and image, as a defect, keeps its handle in the wait to log its exit, and starts the new Core; no thread of it runs again, so it can neither call into an application nor touch a pipe. The same bound holds Core's own exit after the guardian terminates it at a hang.
- **Every end of a dead Core takes this path**: a crash, a hang (the guardian terminates Core first), a requested restart, an end from Task Manager, the breaker's last end, and a Core exit held while the session may be ending, whose generation is ended and waited out before the cancelled end of session restarts Core (section 3). The guardian's own death and a confirmed end of session are kill-on-close's (section 5).
- **A clean exit takes the same path after Core's exit.** At a quit, a replacement or `EXIT_NO_GUI`, Core closes its children's pipes and exits; the guardian waits for the job to empty under the same clean wait, then ends the job and waits it out as above. Reason: Core waiting out its children before its own exit would outlast the 15-second exiting limit (section 6) while the shutdown limit is 21 seconds, so a quit with a hung outpost would be judged a hang.

So a new Core never meets an old child, and no hold, event or table about old children is kept by Core. Within one generation, Core's driver orders an address's outposts: the re-run starts only at the old child's exit ([the protocol's design](protocol.md), change 1).

**The cost**: the clean wait, the end and the bound come before the new Core's start, rather than overlapped with it. In the common case old children exit in the measured 4 to 443 ms (median 15). A reader stuck in a hung application's call costs the whole clean wait and up to the 2-second bound: about 23 seconds of silence in the skeleton, accepted only until the product phase brings the 1-second shutdown limit (Dickson, 2026-12-07), and up to 3 seconds from then. A hang adds the guardian's confirmation and Core's own termination before these.

## 8. Restarting Core, and the restart breaker

- **Exit 0 after `stop_quit`, the menu or the control plane**: the guardian waits out its generation (section 7) and exits.
- **Exit 0 after `stop_replaced`**: as in section 3.
- **`EXIT_NO_GUI`**: Verbatim fails to start; the guardian waits out its generation and exits without a restart ([containment](containment.md), section 1.4).
- **Any other exit while the session is not ending** (`EXIT_RESTART_REQUESTED`, which Core gives on its own panic, the speech root's included ([containment](containment.md), section 1.1); `EXIT_NO_SPEECH`; a crash; a hang the guardian ended; Task Manager): the guardian counts a crash, consults the breaker and, if allowed, starts the new Core once the old generation is gone (section 7).

**The restart breaker** counts abnormal exits over 120 seconds, NVDA's window:

- after the first, a normal restart;
- after the second, the last restart, with `--extensions-off`; the saved settings are read as usual, since loading and applying them never panics;
- on the third, no restart: the guardian logs the history, ends and waits out the generation (section 7), clears the flag and exits. No sound and no message box (Dickson); the log says why Verbatim stopped.

The count lives for the guardian's life; starting Verbatim again starts a new count.

## 9. Dumps written from outside Core, and Windows Error Reporting

- **On a crash or a panic**, Core's unhandled-exception filter, or the panic hook on any thread but the hook thread, claims the crash record through the `OnceLock` (a second crashing thread waits forever), fills it, sets `snapshot_wanted` and waits up to 2 seconds. The guardian takes `PssCaptureSnapshot`, which takes milliseconds, sets `snapshot_taken`, waits for Core's exit (ending it after 2 seconds), restarts, and only then writes the minidump from the snapshot on a short-lived low-priority thread, because the dump takes hundreds of milliseconds and would break the 1-second budget.
- **On a hang**, the guardian snapshots with no record.
- **What it holds**: the snapshot's threads and stacks, with the trace's window written beside it from the ring's section (section 2.3).
- **Where**: `dumps\core-<UTC time>-<reason>.dmp`, keeping the 10 newest; the default kept on users' machines is set in the installation phase (Dickson, 2026-12-08).
- **A fast-fail** (Rust's `abort`, a double panic, heap corruption) skips every filter and goes to Windows Error Reporting. The guardian suppresses Windows Error Reporting's dialog for Core, so a fast-fail never leaves a dialog waiting for a user who cannot see it, and still restarts Core from its exit as for any crash. Such a crash cannot be dumped from outside; its trace is still read from the ring's section.

## 10. The 1-second silence budget

Measured from Core's death to the first audio frame of the focus utterance, after a panic with no reader stuck (decided: 1 second, no announcement; the best case, Dickson, 2026-12-08). A hang adds its detection, about 3 seconds, and a stuck reader the clean wait and the 2-second bound (section 7); those are figures of their own, not inside this budget.

- At Core's start, Core's shell launches the listener, Verbatim's own outpost and the unassigned outposts, and the speech root opens the WASAPI device and starts its synthesizer host while Core starts; facts outposts report wait in Core's port, as now.
- The budget includes the old generation's end (section 7), the guardian's launch (about 15 ms, to be measured), Core's startup and the speech root's start.
- Whether the focus waits for the start sound, which plays on its own earcon lane, is checked in the measurement and reported, not changed here.
- If the measured cold start exceeds 1 second, the figures go to Dickson rather than being worked around.

## 11. How the harness and developers launch things

- Developers run `target\debug\verbatim.exe` and attach a debugger to `verbatim-core.exe`, which the guardian then does not judge.
- The end-to-end harness launches `verbatim.exe` through the agent. `verbatim-core.exe` joins the staged and crash-dump images and `dumps\core-*.dmp` is collected; Core's pid comes from the control-plane status; a scenario that injected no fault fails on any abnormal exit of `verbatim-core.exe`.
- The developer endpoint gains `InjectFault`, in the developer endpoint only and never in a release build's control plane, so no outside client can crash Verbatim (Dickson, 2026-12-08): a panic on Core's thread, a panic in Core's shell I/O, a Core crash or a Core hang. New scenarios pin the restart after a panic on Core's thread, in Core's shell I/O and on another Core thread, the held keys released before it, its time to speech, and the breaker. Each gets its row in `books/dev/src/reference/test-coverage.md`, and `cargo xtask e2e-durations` runs after its GitHub run.

## 12. Timeouts

Decided by Dickson on 2026-11-05. The rule: every limit is longer than everything inside it, plus a margin.

- **One UIA request**: 10 seconds (`verbatim_uia::TRANSACTION_TIMEOUT`); the connection timeout stays 2 seconds.
- **A request's due**: Core's own bound on its wait; a reader never times out a request ([the rewrite's design](rewrite/design.md), "Messages"). A due that ends Core's wait ends no call: the call runs on in a `Withdrawn` request, or in a worker abandoned at the foreground stop.
- **A reader's clean shutdown**: up to 1 second, decided by Dickson on 2026-11-06 and built with the product phase's outpost retirement; 21 seconds until then (`SHUTDOWN_LIMIT`). To fit, a program stops at its next call boundary; the MSAA call in flight is cancelled through COM (`CoCancelCall`, with cancellation enabled on each worker), as is the call of a worker abandoned at the foreground stop, so fewer threads stay inside a hung application; and abandoned workers are still joined, each now waiting on at most one 10-second request. The listener's clean shutdown has the same bound: its reads stop at their next call boundary and its abandoned reading workers are joined.
- **The guardian's clean wait for a dead Core's generation**: the readers' shutdown limit, after which it ends the job (section 7).
- **A terminated generation's exit**: 2 seconds, until the build measures the exit time after termination (Claude, 2026-12-07), after which the guardian logs what is left and starts the new Core (section 7).
- **Replacing a running instance**: the exit save, the shutdown limit and the 2-second bound, plus a margin, about 25 seconds while the shutdown limit is 21 seconds, before the old instance is ended (section 3).
- **Startup judged hung**: Core's longest measured startup step plus a margin, about 14 seconds without progress until it is measured (section 6). **Exiting judged hung**: about 15 seconds.

## Lifecycle states added

- The key line as one value, `Whole(line) | Taken`, telling a torn line from a whole one.
- One `ReleaseHeldKeys` with a one-shot reply and a 250 ms bound, answered once or dropped with the process.
- The crash handshake: the claimed record and its two events.
- The guardian: the current Core's phase, read from its events; the crash history; the next start's arguments; the dead generation being waited out, with its handles, the clean wait's deadline and the 2-second bound; "session possibly ending", with a held Core exit; and the namespace's replace and declined events, the request decided by the guardian's own phase.

Scripted unit tests over the restart breaker's and the dead generation's wait's pure logic, with exact postconditions after every step, cover each case: a job that empties within the clean wait, one that does not, and a process still there at the 2-second bound; the end-to-end fault scenarios of section 11 cover them live. No test generates sequences (Dickson, 2026-12-08).

## Costs

- **Event path**: two relaxed stores per step of Core's thread. No lock, call or wake-up.
- **Idle**: no wake of the guardian, since every busy stamp is 0 while its thread waits (section 6), to be measured. Children add nothing.
- **Calls into other processes**: none on any path; after a death, the guardian reads the job list, opens each old process and reads its image name and exit code.
- **Memory**: the guardian's working set, expected at 1 to 2 MB; the Core page under 64 bytes.
- **Disk**: each dump of Core is kept with the trace ring's used part, at most 64 MiB, so the 10 kept can take about 700 MB.

Measured before and after: the longest legitimate step of Core's thread (a terminal flood's diff, the largest focus and text inputs), checked against Core's step limit of 1 second and reported as a budget overrun if over it; the longest step of Core's startup, which sets the startup limit; idle wake-ups of the guardian and Core over 10 minutes; cold start and restart to the focus's first frame, 20 runs each on x64 and ARM64, with and without a hung background application; an injected panic to the process's end, with and without held keys; `PssCaptureSnapshot`'s time and the dump's size with its trace; whether the performance counter runs through sleep; the old children's exit after a Core death, with and without a call abandoned in a hung mockapp. The guardian's idle wake-ups go into `books/dev/src/reference/performance.md`.

## Limitations

- When Core dies or hangs, the keys in its line are lost, and a release deferred behind a held key never reaches the application, leaving that key down there until pressed again. A caught panic sends the line first, unless Core's thread does not answer within 250 ms or the line is torn.
- A deterministic panic shuts Verbatim down: an application whose focus always panics Core's thread ends Verbatim while it is in front, and a gesture that always panics ends it after three presses within 120 seconds.
- Every panic in Core costs a restart, about a second of silence in the common case, including one on a thread that shares no facts, such as the clipboard, the saver, the speech root or the audio thread. A restart loses the utterance in progress, Say All's position, an open dialog's unsaved edits and the control-plane clients' connections.
- After a Core death, a reader stuck in a call into a hung application, even a background one, delays the new Core by the clean wait and the 2-second bound (section 7), and is then terminated mid-call. That risks the Windows Terminal crash that killing a UIA client mid-call was suspected of (`books/dev/src/explanation/architecture.md`), and, in that application, the new outpost's first focus read may come through MSAA or be announced twice (`books/dev/src/reference/uia-bugs.md`, "A new connection fails while another process's remote operation is queued"). The guardian's death ends everything mid-call, with the same risk.
- A process of a dead Core's generation whose kernel I/O never completes or cancels outlives its termination; the new Core starts 2 seconds after it with that process still there, logged as a defect.
- A fast-fail cannot be dumped from outside, so its threads and stacks are lost; its trace is kept.
- The guardian will need UIAccess when Core does (the installation phase), and on a secure desktop one guardian runs per desktop.

Accepted risks (Dickson): the guardian's dumps of Core contain user text, as trace dumps do; the Core page is shared, unnamed, between Core and its guardian only.

## Decided

- The guardian launches Core alone: Core's shell launches, holds and ends its children, and speech is a root on its own thread in Core's process, so a panic there restarts Core (Dickson, 2026-12-07; [the protocol's design](protocol.md)).
- At a dead Core's exit the guardian lets the children shut down cleanly, then ends the generation and starts the next Core only once it is gone (Dickson, 2026-12-07; section 7).
- The guardian judges Core's shell I/O thread by the `io_busy` stamp, and the speech root by its own busy stamp, as it judges Core's thread (Claude, 2026-12-07).
