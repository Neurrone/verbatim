# Guardian

The design for the guardian, in [the skeleton phase](../roadmap/skeleton.md), over the rewrite's process roots ([the rewrite's design](rewrite/design.md)). A guardian process, `verbatim.exe`, starts Core and starts it again after it dies; Core takes one path on any panic; and the guardian owns the single instance, the end of the session, hang detection of Core, dumps of Core, the generations and the restart breaker. What each thread does on a panic, the hook's pass-through and watcher, and a reader's stalled threads are [containment](containment.md)'s. Decided with Dickson on 2026-11-05, after an adversarial review.

Terms used here:

- **Guardian**: `verbatim.exe`, the process that starts Core and starts it again after it dies.
- **Core page**: one small unnamed shared-memory section per Core process, created by the guardian and inherited by Core (section 4).
- **Busy stamp**: one 64-bit value a thread writes when it starts a step of work and sets to 0 when it goes back to waiting; only that thread writes it.
- **Core's thread**: the thread that runs `Core::step`.
- **Generation**: one Core process with the processes of its life, the supervisor, the speech and audio process and every child the supervisor starts, all in the job object the guardian creates for it, the generation job.
- **Old children**: the processes of a generation whose Core has ended, while they still run.
- **Restart breaker**: the guardian's limit on restarts (section 8).

## The problem

Nothing outside Core can restart it. A panic on Core's thread leaves Core running but mute, with the hook holding caret keys only Core releases; a dump written at a panic would read the trace's ring while Core's thread may be writing it; a hang is never detected; a crash goes to Windows Error Reporting; and a restarted Core's supervisor would start new outposts while the old ones are still inside their applications.

## 1. Processes, images and launch

- **`verbatim.exe`** is built from a new crate, `crates/verbatim-guardian` (planned), classed as Windows-specific in `xtask/src/tiers.rs`. Its dependencies are `windows`, `verbatim-process` and `tracing`: no COM, no UIA, no third-party native code. It has one thread, plus a short-lived thread per minidump. Its first act is `verbatim_process::clock::hand_on`, so the guardian, Core and every child share one clock offset.
- **`verbatim-core.exe`** is the `verbatim-app` package with its binary renamed. It refuses to run without `--guardian` and tells the user to run `verbatim.exe`, so there is one code path.
- The guardian passes Core its command line, environment and standard handles, inherited with no pipe, so no pipe can fill and block a thread that logs.
- `--guardian` carries handles inherited through `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` only: the Core page; manual-reset events Core sets (`running`, once Core's thread has started and the hook is installed; `exiting`; `snapshot_wanted`); and events the guardian sets (`stop_quit`, `stop_replaced`, `snapshot_taken`, `old_outposts_gone`, `old_listener_gone`). Core waits on the stop events with one threadpool wait each, both guarded edges. The two old-children events reach the supervisor, which alone waits on them (section 7). `--extensions-off` is passed on the last restart only.

## 2. Core's one panic path

**In Core, a panic anywhere ends Core, and the guardian restarts it** (Dickson): no thread absorbs a panic and nothing is rebuilt in place, because every thread of Core shares facts with the others and a restart is the one recovery whose result is known.

### 2.1 The busy stamp

Core's thread writes `reducer_busy` in the Core page: the raw `QueryPerformanceCounter` value when a step begins, and 0 when the step's effects are handed to the shell. Two relaxed stores per step suffice, because no other data is published through it. The hook reads it to judge age ([containment](containment.md), section 3); the guardian reads only whether it changes (section 6). It is the one record of Core's thread's liveness; Core's shell I/O keeps no watch of its own.

### 2.2 Ending Core

Every thread of Core runs under the spawner's `RestartCore`, and every edge under `edge::guard`, so a panic anywhere reaches `core_exit::restart(reason)`, which does this in order:

1. **The panic hook**, still inside the panic, fills the crash record, sets `snapshot_wanted` and waits up to 2 seconds for `snapshot_taken`, so the dump shows the panicking frames (section 9).
2. **The keys Core alone holds go out in order**, where possible.
   - What goes: the strokes and deferred transitions of the `Keys` record's line that are ahead of any stroke handed to an outpost, in one `SendInput`. A stroke handed to an outpost is the outpost's alone, which sends it within its 150 ms bound or loses it at its end ([the rewrite's design](rewrite/design.md), "What Core may ask"), so Core never sends it; and the transitions deferred behind a handed stroke are lost and logged, because sending them now could reach the application before the outpost sends the stroke they wait for (Claude, 2026-12-04).
   - Who sends: on Core's thread, `core_exit::restart` reads the line through the key module's one function. On any other thread it posts `ReleaseHeldKeys` with a one-shot reply to Core's thread, whose loop takes it between steps as a shell command, never as an input to `Core::step`, and waits at most 250 ms; a Core thread that is stuck, or is the one that panicked inside a step, never answers, and the keys are lost. The reply is answered once or dropped with the process.
   - A torn line is never sent. The line is one value, `Whole(line) | Taken`: each of its two mutating transitions takes it out, leaving `Taken`, and puts the new line back on return, so a panic that unwound through one leaves `Taken`, which sends nothing. Reason: a torn line could send a key twice or not at all, and a state value rather than a flag beside the line makes it unrepresentable.
3. **The process ends** with `TerminateProcess(self, EXIT_RESTART_REQUESTED)`. No other teardown runs, because the state that panicked cannot be trusted, and the settings are already on disk, since the saver writes on every change.

The input that panicked is written alone as a one-line dump beside the minidump.

**The hook thread** cannot wait inside the hook procedure, because Windows holds every key system-wide while it runs. `guard_hook` returns at once: it swallows the key if this transition already posted a `Held` or `Deferred` report, since Core would send that key again from its line, and otherwise passes it; a flag in `HookState`, reset at each call, records that. It posts `WM_CORE_RESTART` to its own thread, whose message loop unhooks and only then calls `core_exit::restart`; the snapshot then lacks the hook procedure's frames, and the log has the panic's location. A `GetMessageW` error, or the loop ending for any reason but `WM_QUIT`, takes the same path. A failed wait in Core's shell I/O takes it explicitly.

A panic that recurs whenever the same input arrives therefore takes the whole path: a restart, the breaker's next restart, its last restart without extensions, then shutdown. Nothing is quarantined (Dickson). Prevention is [lints and unsafe](lints-and-unsafe.md)'s lints and generated tests.

### 2.3 The trace at Core's end

Core's end writes nothing of its own: the panic hook never touches the trace's ring, which removes a deadlock with, or a torn read of, a ring Core's thread is writing. The guardian takes the trace instead, from outside (Claude, 2026-12-04):

- Core's main thread writes the ring's address and length into the Core page once, before it sets `running` (section 4).
- Every minidump of Core includes that range of memory (section 9), so the dump holds the trace's window, and the trace's replay reads it from the minidump. This is how the trace's "dump just before a process dies of a panic" ([the rewrite's design](rewrite/design.md), "The trace") is written for Core; a child's native-exception handler includes its own ring the same way ([containment](containment.md), section 1.2).
- Each record in the ring carries its length and a checksum, so the reader stops at a last record cut mid-write. Reason: the ring has one writer, Core's thread, and the snapshot may catch it mid-record; a self-checking record needs no lock or ordering between the writer and the guardian.

### 2.4 A hang

A step of Core's thread that does not return is a defect. The hook passes keys after 1 second; the guardian sees `reducer_busy` stay nonzero and unchanged past the hang limit, writes a dump from outside, ends Core and restarts it (section 6).

### 2.5 What users hear

On a panic or a hang, Core ends with no sound of its own; the new Core plays the start sound, then speaks the focus. There is no announcement of the restart. When the breaker stops Verbatim, nothing is heard (section 8).

## 3. Single instance, replacement and the end of the session

The guardian owns a **hidden top-level window** of class `VerbatimGuardian`, because a message-only window receives neither `WM_QUERYENDSESSION`, `WM_ENDSESSION` nor `WM_POWERBROADCAST`.

- **The end of the session.** The guardian raises the screen reader flag at its start and clears it at its exit. On `WM_QUERYENDSESSION` it answers yes and marks the session as possibly ending; while marked, a Core exit is neither counted nor restarted, but held. `WM_ENDSESSION` with `wParam` true: it clears the flag and exits, whether or not Core still runs. With `wParam` false (a cancelled sign-out, another application's veto, or Restart Manager's `ENDSESSION_CLOSEAPP`): it clears the mark and, if Core exited meanwhile, starts a new one at once, uncounted, because Windows ended it. It takes over `crates/verbatim-app/src/screen_reader_flag.rs`'s reading of `wParam`.
- **Single instance, through a private namespace** (Dickson), with no window-message filter. The boundary descriptor holds the user's SID and the guardian's integrity level. Inside it: the **instance mutex**, held by the guardian for its life; the **replace event**, in the guardian's wait with its other handles, so a request costs no wake-up; and two manual-reset events, **`ready`**, set while a Core runs, and **`restarting`**, set between Cores or while shutting down after the breaker. A lower-integrity process cannot open a namespace whose boundary carries a higher label, so it cannot stop a higher-integrity Verbatim, which removes the process-wide `ChangeWindowMessageFilter(WM_QUIT)` in `crates/verbatim-app/src/single_instance.rs` (the security model's C6). A new guardian finding the mutex held compares its token's integrity with the running guardian's and, if its own is lower, logs why and exits. The running guardian's pid comes from its hidden window, found with `FindWindowExW`. NVDA's message box when the old instance cannot be ended, and the 2-second wait after `TerminateProcess`, are kept.
- **Launch rules** (Dickson). A new guardian opens the namespace and:
  - **mutex free or abandoned**: takes it and starts; an abandoned mutex means the old guardian died, and its kill-on-close job ended everything with it;
  - **mutex held, neither `ready` nor `restarting` set**: the instance is still starting, so the launch exits doing nothing;
  - **mutex held, `ready` set**: a replacement. It sets the replace event; the old guardian sets `stop_replaced`, and Core stops at once with no exit sound, ends its peers, whose readers shut down cleanly, saves and exits with 0; the old guardian waits until every process of its generation has exited (section 5), clears the flag, releases the mutex and exits;
  - **mutex held, `restarting` set**: it sets the replace event, which stops the old guardian starting another Core, waits for the old guardian to exit, and starts afresh with its crash count at zero;
  - **an unresponsive old guardian**: in each waiting case, if the mutex is not released within about 15 seconds (the exit save, the clean shutdown, 1 second, decided by Dickson on 2026-11-06 and built with the product phase's outpost retirement; 21 seconds until then, a margin), the new guardian ends the old one, whose kill-on-close job ends everything left, and takes the abandoned mutex.

So every old process is gone before the new Core starts.

## 4. The Core page

It holds only what a kernel object cannot carry, each field with one writer:

- **`reducer_busy`** (u64): written by Core's thread, read by the hook and the guardian. It is memory because the hook reads it on every key, and an event set on every step would cost a system call on the event path; relaxed ordering suffices, since readers act only on its value or change.
- **`io_beat`** (u64 counter): written by Core's shell I/O, read by the guardian for change only; memory because a kernel object signalled per pass would cost a system call per pass.
- **`startup_progress`** (u64 counter): written by Core's main thread until `running` is set, read by the guardian for change only.
- **`trace_ring`** (address and length): written once by Core's main thread before `running` is set, read by the guardian only as a range of Core's memory to include in a dump (section 2.3).
- **The crash record**: the faulting thread's id, the address of the `EXCEPTION_POINTERS` or 0, and a reason code, written once by the thread that claims it through a process-local `OnceLock`, and read only after `snapshot_wanted` is signalled, whose `SetEvent` and wait order the write before the read.

Nothing else is shared: the phase is the `running` and `exiting` events, commands are events, exits are process handles. The guardian uses the crash record and `trace_ring` only as arguments to `MiniDumpWriteDump`, so a corrupt page can at worst give a poor dump.

## 5. Jobs, and learning that processes have exited

- The guardian creates each generation job with `KILL_ON_JOB_CLOSE` and starts Core suspended inside it; every process of the generation runs in it. **If the guardian dies**, every one of them dies with it, mid-call (Dickson), because keeping Core alive without its guardian would need a second owner of the single instance and the restart. The next launch takes the abandoned mutex with no old child left.
- **The supervisor's per-child jobs nest inside it.** The supervisor creates one per child it launches, as a job on its workers ([the rewrite's design](rewrite/design.md), "The supervisor"), and the child's `Running` stage holds it. The jobs keep their memory caps but not `KILL_ON_JOB_CLOSE`; the supervisor's root ends a child that has not exited at its shutdown limit with `TerminateJobObject`, as an effect. So when Core or the supervisor dies, no reader is killed: each finds its pipe to Core closed and shuts down cleanly. The hosts' sandbox jobs keep kill-on-close and die with the supervisor, since a host holds no connection to an application.
- **A memory cap on Core**: a per-process memory limit on the generation job, its value set once Core's footprint is measured, and no lower than any child's own cap, since a nested job is held to its parent's limits too. Exceeding it ends Core, which the guardian restarts as any other exit (the security model's A2).

Every exit is learnt from **process handles**, never from job messages, whose delivery Windows does not guarantee. When a Core has exited, the guardian reads the generation's process list, opens each process with `SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION`, keeps it only if `IsProcessInJob` confirms it (a pid reused between the list and the open names another process), reads its image name to class it as an outpost, the listener or other, and waits on the handles in its own `MsgWaitForMultipleObjectsEx`, at most 56 at a time, reading the list again when a batch has exited. It logs each one's exit code as it exits.

From those exits it sets `old_outposts_gone` once no old outpost of any generation in its grace runs, and `old_listener_gone` likewise, so the new supervisor can wait without knowing any old child; and it ends a generation with `TerminateJobObject` when it is empty or at its 13-second deadline, whichever comes first. It keeps every generation still in its grace, because two crashes inside one grace leave stragglers from both.

## 6. Hang detection

The guardian's wait is deadline-driven (Dickson), so it never times a wake it will not act on.

- **What it remembers**: for each watched field (`reducer_busy`, `io_beat`, and while starting `startup_progress`), the value last read and when it was first seen, on `QueryUnbiasedInterruptTime`, which leaves out sleep and hibernation.
- **When it sleeps until**: each field's deadline is its first-seen time plus its limit; a `reducer_busy` of 0 has none, since an idle Core thread cannot be stuck. The guardian sleeps until the earliest deadline, with its other handles in the same wait. On waking it reads every field; a changed field is first seen now.
- **Limits**: Core's thread's is the longest legitimate step this build measures, expected 2 to 5 seconds; the shell I/O's is three missed beats, about 9 seconds, matching the ping cadence; startup's is the longest bounded step of Core's startup this build measures, plus a margin, about 14 seconds until then (Claude, 2026-12-04).
- **Stuck** only after three observations of one value: at the deadline wake, then at two confirming wakes 1 second apart, so a hang is judged about 12 seconds after it begins. A resume (`PBT_APMRESUMEAUTOMATIC`) discards confirmations under way and makes every field first seen now. Reason: the guardian judges only what it saw while awake, so a sleep, a paused virtual machine or Modern Standby's throttling gives a thread the confirmations' two seconds and a fresh limit.
- **Starting** is judged by progress, never by a fixed deadline: before each stage of Core's startup, and before each bounded wait inside one (the GUI's start, the start of its peers), Core increments `startup_progress`, so a slow sign-in whose stages each end is never judged hung. The synthesizer attempts and the device's opening are the speech process's ([containment](containment.md), section 1.5), not stages of Core's startup; the listener's registration and the supervisor's wait for old children come after `running`.
- **Exiting**: Core not exited within about 15 seconds of `exiting` is hung.
- **A debugger** attached to Core (`CheckRemoteDebuggerPresent`) suspends judging.

A hang means: snapshot Core, terminate it, count a crash and restart (section 8), then write the dump from the snapshot (section 9).

Idle cost: the supervisor's pongs reach Core's shell I/O at least every 3 seconds, so each deadline wake finds the beat changed and sleeps a full limit, about 6 wakes a minute, to be measured.

## 7. Old children exit before their replacements

An application's new outpost starts only after the old outpost serving it has exited, so two Verbatim processes never talk to one application through UIA, a timed-out request still queued in the application included (`books/dev/src/reference/uia-bugs.md`). After a Core dies, the new generation's supervisor starts no outpost and gives no spare an application until every old outpost of every generation in its grace has exited, and starts the new listener only once the old listener has exited (Dickson).

- **The supervisor holds**: it waits on `old_outposts_gone` and `old_listener_gone` through one wait job each on its workers, whose completion is an input to its root. A `Serve` arriving while its kind's old children run waits in its child's `Held` stage (`Held | Launching | Running`), and Core's requests for that peer wait in Core's records, in the application's `Asked` variant, as for any starting peer. Spares launch at once, since a spare touches no application until given one; giving one is held as a launch is.
- **The old listener**: the supervisor launches the new listener once `old_listener_gone` is set; until then its readiness for input, the supervisor's decision, is not given.
- The new Core and supervisor know the old children only through the two events, so no table about them is kept anywhere. Within one generation, the supervisor's own rule orders a target's outposts: it launches a new one only after the previous one for that target has been reaped ([the rewrite's design](rewrite/design.md), "The supervisor").

**The cost**: a clean shutdown takes up to 1 second, decided by Dickson on 2026-11-06 and built with the product phase's outpost retirement; 21 seconds until then (section 12), so when Core dies while any application, even a background one, is hung with a call inside it, every application waits up to the 13-second grace. In the common case old children exit in the measured 4 to 443 ms (median 15), overlapped with the new Core's start. A child not exited 13 seconds after Core's death is ended with its generation job.

## 8. Restarting Core, and the restart breaker

- **Exit 0 after `stop_quit`, the menu or the control plane**: the guardian waits out its generation and exits.
- **Exit 0 after `stop_replaced`**: as in section 3.
- **`EXIT_NO_GUI`**: Verbatim fails to start; the guardian waits out its generation and exits without a restart ([containment](containment.md), section 1.4).
- **Any other exit while the session is not ending** (`EXIT_RESTART_REQUESTED`, which Core gives on its own panic and on an end of its supervisor or speech process it did not ask for ([containment](containment.md), section 1.6); a crash; a hang the guardian ended; Task Manager): the guardian counts a crash, consults the breaker and, if allowed, starts the new Core at once.

**The restart breaker** counts abnormal exits over 120 seconds, NVDA's window:

- after the first, a normal restart;
- after the second, the last restart, with `--extensions-off`; the saved settings are read as usual, since loading and applying them never panics;
- on the third, no restart: the guardian logs the history, ends the generation after its grace, clears the flag and exits. No sound and no message box (Dickson); the log says why Verbatim stopped.

The count lives for the guardian's life; starting Verbatim again starts a new count.

## 9. Dumps written from outside Core, and Windows Error Reporting

- **On a crash or a panic**, Core's unhandled-exception filter, or the panic hook on any thread but the hook thread, claims the crash record through the `OnceLock` (a second crashing thread waits forever), fills it, sets `snapshot_wanted` and waits up to 2 seconds. The guardian takes `PssCaptureSnapshot`, which takes milliseconds, sets `snapshot_taken`, waits for Core's exit (ending it after 2 seconds), restarts, and only then writes the minidump from the snapshot on a short-lived low-priority thread, because the dump takes hundreds of milliseconds and would break the 1-second budget.
- **On a hang**, the guardian snapshots with no record.
- **What it holds**: the snapshot's threads and stacks, and the `trace_ring` range, so every dump of Core carries its trace (section 2.3).
- **Where**: `dumps\core-<UTC time>-<reason>.dmp`, keeping the 10 newest.
- **A fast-fail** (Rust's `abort`, a double panic, heap corruption) skips every filter and goes to Windows Error Reporting. The guardian suppresses Windows Error Reporting's dialog for Core, so a fast-fail never leaves a dialog waiting for a user who cannot see it, and still restarts Core from its exit as for any crash. Such a crash cannot be dumped from outside.

## 10. The 1-second silence budget

Measured from Core's death to the first audio frame of the focus utterance (decided: 1 second, no announcement).

- At Core's start, the supervisor with its listener and spares and the speech and audio process start together, and the speech process opens the WASAPI device and starts its synthesizer while Core starts; facts outposts report wait in Core's port, as now.
- The budget includes the guardian's launch (about 15 ms, to be measured), Core's startup, the speech process's start, and the old foreground outpost's and old listener's exits, in the common case within Core's own start.
- Whether the focus waits for the start sound, which plays on its own earcon lane, is checked in the measurement and reported, not changed here.
- If the measured cold start exceeds 1 second, the figures go to Dickson rather than being worked around.

## 11. How the harness and developers launch things

- Developers run `target\debug\verbatim.exe` and attach a debugger to `verbatim-core.exe`, which the guardian then does not judge.
- The end-to-end harness launches `verbatim.exe` through the agent. `verbatim-core.exe` joins the staged and crash-dump images and `dumps\core-*.dmp` is collected; Core's pid comes from the control-plane status; a scenario that injected no fault fails on any abnormal exit of `verbatim-core.exe`.
- The developer endpoint gains `InjectFault` (a panic on Core's thread, a panic in Core's shell I/O, a Core crash, a Core hang). New scenarios pin the restart after a panic on Core's thread, in Core's shell I/O and on another Core thread, the held keys released before it, its time to speech, and the breaker. Each gets its row in `books/dev/src/reference/test-coverage.md`, and `cargo xtask e2e-durations` runs after its GitHub run.

## 12. Timeouts

Decided by Dickson on 2026-11-05. The rule: every limit is longer than everything inside it, plus a margin.

- **One UIA request**: 10 seconds (`verbatim_uia::TRANSACTION_TIMEOUT`); the connection timeout stays 2 seconds.
- **A request's due**: Core's own bound on its wait; a reader never times out a request ([the rewrite's design](rewrite/design.md), "Messages"). A due that ends Core's wait ends no call: the call runs on in a `Withdrawn` request, or in a worker abandoned at the foreground stop.
- **A reader's clean shutdown**: up to 1 second, decided by Dickson on 2026-11-06 and built with the product phase's outpost retirement; 21 seconds until then (`SHUTDOWN_LIMIT`). To fit, a program stops at its next call boundary; the MSAA call in flight is cancelled through COM (`CoCancelCall`, with cancellation enabled on each worker), as is the call of a worker abandoned at the foreground stop, so fewer threads stay inside a hung application; and abandoned workers are still joined, each now waiting on at most one 10-second request. The listener's clean shutdown has the same bound: its reads stop at their next call boundary and its abandoned reading workers are joined.
- **The guardian's grace for an old generation**: 13 seconds, after which it ends the job.
- **Replacing a running instance**: about 15 seconds before the old instance is ended.
- **Startup judged hung**: Core's longest measured startup step plus a margin, about 14 seconds without progress until it is measured (section 6). **Exiting judged hung**: about 15 seconds.

## Lifecycle states added

- The key line as one value, `Whole(line) | Taken`, telling a torn line from a whole one.
- One `ReleaseHeldKeys` with a one-shot reply and a 250 ms bound, answered once or dropped with the process.
- The supervisor's `Held` stage for a child, and its two waits on the old-children events, each cleared by its event.
- The crash handshake: the claimed record and its two events.
- The guardian: the current Core's phase, read from its events; the crash history; the next start's arguments; the generations in their grace, each with its handles and deadline; "session possibly ending", with a held Core exit; and the namespace's `ready` and `restarting` events.

Generated tests against a much simpler reference model, with exact postconditions after every step, cover the restart breaker and the generations in their grace (two crashes within one grace included), and the supervisor's holds (an event set before its wait was registered, a reused pid, a spare given an application during the hold).

## Costs

- **Event path**: two relaxed stores per step of Core's thread. No lock, call or wake-up.
- **Idle**: the guardian's deadline wake about 6 times a minute, to be measured. Children add nothing.
- **Calls into other processes**: none on any path; after a death, the guardian reads the job list, opens each old process and reads its image name and exit code.
- **Memory**: the guardian's working set, expected at 1 to 2 MB; the Core page under 64 bytes.
- **Disk**: each dump of Core grows by the trace ring's used part, at most 64 MiB, so the 10 kept can take about 700 MB.

Measured before and after: the longest legitimate step of Core's thread (a terminal flood's diff, the largest focus and text inputs), which sets its hang limit; the longest step of Core's startup, which sets the startup limit; idle wake-ups of the guardian and Core over 10 minutes; cold start and restart to the focus's first frame, 20 runs each on x64 and ARM64, with and without a hung background application; an injected panic to the process's end, with and without held keys; `PssCaptureSnapshot`'s time and the dump's size with its trace; whether the performance counter runs through sleep; the old children's exit after a Core death, with and without a call abandoned in a hung mockapp. The guardian's idle wake-ups go into `books/dev/src/reference/performance.md`.

## Limitations

- When Core dies or hangs, the keys in its line are lost, and a release deferred behind a held key never reaches the application, leaving that key down there until pressed again. A caught panic releases what Core alone holds first, unless Core's thread does not answer within 250 ms or the line is torn; what is deferred behind a stroke handed to an outpost is always lost.
- A deterministic panic shuts Verbatim down: an application whose focus always panics Core's thread ends Verbatim while it is in front, and a gesture that always panics ends it after three presses within 120 seconds.
- Every panic in Core costs a restart, about a second of silence in the common case, including one on a thread that shares no facts, such as the clipboard or the saver. A restart loses the utterance in progress, Say All's position, an open dialog's unsaved edits and the control-plane clients' connections.
- After a Core restart, a hung background application with a call abandoned inside it delays all reading up to the 13-second grace, and its old child is then killed mid-call. The guardian's death ends everything mid-call, with the same risk.
- A fast-fail cannot be dumped from outside, so its trace is lost.
- An outpost replaced while Core is alive may get its spare before the old outpost has exited; that ordering is the product phase's outpost retirement's.
- The guardian will need UIAccess when Core does (the installation phase), and on a secure desktop one guardian runs per desktop.

Accepted risks (Dickson): the guardian's dumps of Core contain user text, as trace dumps do; the Core page is shared, unnamed, between Core and its guardian only.

## Open

For Dickson, since it is which process runs which work (CLAUDE.md, "Who decides", item 3), and the rewrite's design does not place it:

- Which process launches the supervisor and the speech and audio process: Core or the guardian. This design needs only that both run in the generation job, that Core asks for their end at its own exit, and that the supervisor inherits the two old-children events, which hold under either choice.
- Which process judges the supervisor's and the speech process's liveness, and so whether each keeps busy stamps as a reader does ([containment](containment.md), section 5): the process that launches it, Core from their messages, or the guardian from stamps in a page of their own.

Until he rules, the skeleton builds the rest of this design.
