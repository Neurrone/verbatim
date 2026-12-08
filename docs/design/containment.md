# Containment

The design for containment, in [the skeleton phase](../roadmap/skeleton.md), over the rewrite's process roots ([the rewrite's design](rewrite/design.md), "Records, per process" and "Reader reducers and workers"). It decides what a panic or a native crash does in each process and on each thread, how the keyboard hook keeps keys flowing while Core is stuck and comes back after Windows removes it, how a reader's stalled thread is found from the threads that do its work, and how a scan keeps every edge guarded. Restarting Core, Core's single panic path, the busy stamp and the processes of a generation are [the guardian](guardian.md)'s, which this design builds on. Decided with Dickson on 2026-11-05, after an adversarial review.

Terms used here, besides the rewrite's design's "Terms" (root reducer, worker, worker generation):

- **Containment**: catching a panic at the edge of a thread or a callback, so that one fault does not end more than it must.
- **Edge**: a function that the operating system, COM, UIA, wxWidgets or a thread's start calls into Rust: an `extern "system"` or `extern "C"` function, a COM `_Impl` method, a cxx `extern "Rust"` function, or a thread's body.
- **Busy stamp**: one 64-bit value a thread writes when it starts a step of work and sets to 0 when it goes back to waiting; only that thread writes it.
- **Core's thread**: the thread that runs `Reducer::step`. It is **stale** while its busy stamp is nonzero and older than Core's step limit, 1 second, the one limit [the guardian](guardian.md) also judges by (section 6).
- **Reader**: the listener or an outpost, the processes that hold connections to applications.
- **Pipe I/O threads**: the threads of a process that read its pipes and hand each message to its root as an input, and in a reader also write them. Core's is **Core's shell I/O**, which only reads: Core's thread writes the children's pipes, so they go out in the order of its effects with no hand-off (Dickson, 2026-12-08).

## The problem

- Without containment, a panic on Core's thread leaves Core running but mute, with the hook holding keys only Core releases; and no edge has a guard: the hook procedure, Core's shell I/O, the GUI's callbacks, the UIA and WinEvent callbacks, and the audio device's notification client.
- A caught panic would poison locks that the shells take with `expect`.
- Nothing detects that Windows has removed the keyboard hook.
- A reader's liveness probe is answered whatever its working threads are doing, so a stalled thread, such as the listener's WinEvent thread, is never seen.
- A native crash in any process goes to Windows Error Reporting.

## 1. The panic policy

### 1.1 The rules

- **In Core, a panic anywhere ends Core, and the guardian restarts it** (Dickson). Reason: every thread of Core shares facts with the others, so none can be trusted after one has unwound part-way, and a restart is the one recovery whose result is known. The path is [the guardian](guardian.md)'s section 2.
- **In a reader, a panic ends only what it must** (Dickson). A worker absorbs a panic in its job, answering the one request, and a callback absorbs one in its event, dropping it; a panic in the main thread or a pipe I/O thread starts the reader's clean shutdown (section 1.3). Reason: a reader serves one application or the desktop's focus, and ending it costs every reading it would do until its replacement is ready.
- **In a process that holds no connection to an application** (the extension and synthesizer hosts), a worker absorbs a panic in its job as a reader's does, and a panic anywhere else ends the process at once with `EXIT_THREAD_PANICKED` (Claude, 2026-12-04). Reason: none of its threads is inside a UI Automation call, so ending at once risks no application, and a clean shutdown would be a second path with nothing to protect. Section 1.5 gives each one's rules, and the speech root's, which is a root in Core's process; section 1.6 gives what a child's end causes.
- **In the guardian**, each pass of its loop is contained, and a caught panic is logged and the loop goes on, because its state is a handful of handles and times.
- Panics unwind (`panic = "unwind"`), because aborting would make containment impossible.

### 1.2 Mechanisms

- **One spawner.** `verbatim_process::thread::spawn(role, on_panic, body)` replaces every `thread::Builder::spawn` in the shipped crates. It runs `body` under `catch_unwind` and on a panic carries out `on_panic`, one of:
  - `RestartCore(reason)`: every thread of Core.
  - `ShutDownHere(code)`: a reader's main thread. The spawner catches around the root's step loop, not around the shell that owns the workers and pipes, and runs the shell's clean shutdown on the same thread, because the root that would run it is the one that panicked.
  - `ShutDown(code)`: every other thread of a reader that is not a worker. The thread posts the root the input the pipe's end posts, carrying `code`, so the root runs its one clean shutdown.
  - `EndProcess(code)`: every thread of a process that holds no connection to an application.
  - `Continue`: the guardian.

  A worker's loop is the spawner's one worker module: it catches each job's panic itself (sections 1.3 and 1.5), and a panic in the loop outside a job takes its process's rule for threads that are not workers. A failed spawn returns an error instead of panicking: at startup the process fails to start, and later each call site handles it.
- **One edge guard.** `verbatim_process::edge::guard(name, fallback, body)` runs `body` under `catch_unwind`. Its behaviour is set once, at the process's start: in Core it calls `core_exit::restart` and never returns; in a reader it logs at error level and returns `fallback`; in a process that holds no connection to an application it ends the process. COM `_Impl` methods use `guard_com`, whose fallback is `E_UNEXPECTED`; the hook procedure uses `guard_hook` ([the guardian](guardian.md), section 2.2). `verbatim_uia::com::guarded` becomes a call to `edge::guard`.
- **The panic hook only logs**, in every process: the payload, the location and the thread's name, taking no lock but the log's. On the hook thread and the audio thread, marked by a thread-local real-time flag, it captures no backtrace, because resolving symbols there would hold the keyboard or the device. In Core it also runs the guardian's crash handshake; elsewhere it runs none. A double panic aborts through `__fastfail` (Limitations).
- **Locks.** A root holds no lock, since the shared-state ratchet keeps the logic crates and Core at zero ([the rewrite's design](rewrite/design.md), "Checks from the first commit"). Every `Mutex` a shell keeps is taken through `verbatim_process::sync::lock`, which ignores poisoning. Reason: one way to take a lock under the lints of [lints and unsafe](lints-and-unsafe.md), and no cascade from one panic.
- **`Instant` arithmetic** becomes `checked_add`, saturating at a far deadline, so a huge duration cannot panic.
- **A native-exception handler in every process but the guardian and Core.** It writes a minidump into Verbatim's dumps folder, and then reports the exception handled, so Windows Error Reporting never runs and nothing is uploaded (the security model's L5). A host in a sandbox (the synthesizer host and the extension hosts) writes into a file handle passed to it at launch, since its sandbox cannot open the folder. The process's trace ring is in a section its parent created ([the rewrite's design](rewrite/design.md), "The trace"), so a native crash keeps its trace with no hand-off. The process then ends, and its end takes the path of section 1.6. Core's own dumps are written from outside by the guardian.
- **The GUI**, a thread in Core: each `GuiCore` method in the cxx `extern "Rust"` block runs under `edge::guard`, which restarts Core; `wxApp::OnExceptionInMainLoop` logs and calls `core_exit::restart`; and every function C++ exports to Rust returns `Result`, so a C++ exception, including one in a modal dialog's or a popup menu's nested loop, reaches the restart path instead of `std::terminate`, which would skip the held keys and the dump. A unit test throws in each of those places.

### 1.3 What each thread of a reader does on a panic

The listener and each outpost have the same kinds of thread ([the rewrite's design](rewrite/design.md), "Reader reducers and workers"):

- **Workers**, every worker slot included (an outpost's worker in charge, the listener's check and reading workers): the loop catches the job's panic and posts its completion as panicked, the root answers that one request (section "Open"), and the worker takes its next job, in the same worker generation. A Rust panic is raised between calls, never inside a COM call, so the UI Automation client holds no state for one call and stays usable; the arena is the worker's own, with no lock to poison; unwinding releases the job's new objects on the worker, a thread allowed to block; and the ids the job minted were never sent, so they are released as a request's unsent ids are. A panicked worker is never counted as abandoned, because counting it held an application at the abandonment limit for good after two panics. A worker that cannot join UI Automation posts that as its first completion, and the shell ends the reader with `StartFailed` ([the protocol's design](protocol.md), change 6), with no panic.
- **The registration thread**, which adds and removes every UI Automation event handler: a panic there ends the process at once, with `Panicked`, since its registrations cannot be trusted after an unwind ([the protocol's design](protocol.md), change 10).
- **Thread-pool wait callbacks**, which only post a process's exit to the main thread: a panic in one aborts the process, as any panic in an `extern "system"` callback does ([the protocol's design](protocol.md), change 17).
- **Callback threads** (UI Automation's callbacks, and the WinEvent callbacks of the listener and of a console host's outpost): contained per event, the event dropped. A callback keeps no record, so nothing is left half-changed.
- **The main thread**, which runs the root: a panic in `step` starts the clean shutdown with `Panicked`, run on the main thread itself (`ShutDownHere`). Reason: the root's records are the process's state, and after an unwind none can be trusted.
- **Pipe I/O threads, and the WinEvent thread's message loop outside its callbacks**: a panic is treated as the pipe's end (`ShutDown`): the root's clean shutdown runs with `Panicked`, as when Core's pipe closes. Reason: each owns something the whole process depends on, its link to Core or its event source.

The clean shutdown is section 5's. A reader's exit code is its one end report, a `ReaderEnd` ([the protocol's design](protocol.md), change 6).

### 1.4 Startup and exit

- **No synthesizer at startup** is the speech root's (section 1.5).
- **wxWidgets fails to initialize: Verbatim fails to start** (Dickson). Core logs the error and exits with `CoreEnd::StartFailed` ([the guardian](guardian.md), section 8); the shutdown sequence (the hook, the save, its peers) runs on that path as on every other, since `run_gui`'s error does not leave `run` through `?`. The guardian treats `CoreEnd::StartFailed` as a failure to start, ending without a restart, because a toolkit that cannot start will not start on a retry.
- **No `process::exit` outside the exit paths**: every exit of Core goes through the shutdown sequence or `core_exit`.
- **Loading and applying settings never panics** (Dickson), since the saved settings are read on every start, the guardian's last restart included, and a value that panicked would end Verbatim at each start. `ConfigStore::load` turns unreadable or invalid content into the defaults for that value, and the `Settings` record's transitions and each consumer of a setting clamp or refuse a value it cannot use, with a warning. Generated tests over arbitrary files and values are the configurability phase's.

### 1.5 Speech, and the processes that hold no connection to an application

- **The speech root**, a root on its own thread in Core's process with its own audio thread ([the protocol's design](protocol.md), change 11): a panic on either is a panic in Core, which restarts Core (section 1.1). Its start tries the configured synthesizer, then eSpeak NG, then OneCore, each attempt bounded, through `Synth::Starting { trying, left }` ([the state plan](../porting/state.md), "The speech root"). Only at `Synth::Failed` does it post Core, which exits with `EXIT_NO_SPEECH`. eSpeak NG's start from an installation path that is not ASCII is tested (NVDA #11392 and #19582).
- **A synthesizer host**, launched by Core's shell for the speech root: a panic in one utterance, eSpeak NG's callback included, is caught around it, that `Speak` request ends as failed (section "Open"), and the host goes on with the next. Any other panic, or a native crash in an engine, ends the host; the speech root sees its end, and its `Synth` record judges it as a failed driver. The host's backoff and its fallback to another synthesizer are the extensions phase's.
- **An extension host**: a panic in a lane's job ends that lane's instance as a trap does, `Ended(Trapped)`, which the extension breaker counts, because a store unwound in the middle of a call cannot be trusted ([the extensions design](rewrite/extensions-design.md)). Any other panic ends the host, whose end takes the extensions design's path for a host's end.

### 1.6 What a child's end causes

- **A reader's end** closes its pipe to Core, and Core ends the reader's generation at that end of file, after every message the reader wrote before it; its exit code, read by Core's shell when the process exits and parsed once into `ChildEnd`, says why, and Core's records decide its replacement as for any end ([the protocol's design](protocol.md), changes 1 and 6). Core ends a reader that has not exited at the shutdown limit through its job (`EndChild`).
- **A host's end** is its asker's to judge: Core's for an extension host, the speech root's for a synthesizer host.

## 2. The GUI thread

The GUI stays a thread in Core (Dickson). These rules hold for it, from NVDA's history of 77 GUI issues, nearly all of whose freezes came from the GUI and the core sharing one thread:

- **wx is touched only on its own thread**, because wx is not thread-safe and NVDA's timers touched from another thread broke (NVDA #6152).
- **No synchronous wait across threads**, in either direction, because a thread waiting on a GUI confirmation blocked the waiter (NVDA #18076); hand-offs are posted, bounded or coalesced.
- **A real message loop**, never a hand-rolled yield, because input methods need it (NVDA #14789) and a re-entered loop ran callbacks inside callbacks (NVDA #7077).
- **No network or file work on the GUI thread**, because a 120-second connect timeout there froze NVDA's keys (NVDA #17036).
- **A modal returns its result, and its action runs afterwards**, never from inside the modal, because an action run from inside one restarted NVDA in an unsafe state (NVDA #17582).
- **No new modal once shutdown starts, and Core's shutdown ends open dialogs, then waits for the GUI thread only within a bound**, because an open dialog blocked NVDA's exit (NVDA #15448, #12183).
- **Panel rebuilds are debounced**, because a rebuild's own value-change events flood the outpost reading Verbatim's GUI (NVDA #20519).
- **No privileged helper process for the GUI**, because each added privileged process is attack surface (NVDA #19555).

Out of scope for now: the GUI stays in Core rather than a process of its own, and file pickers stay the standard dialog in Core, with no helper process. Reason: NVDA has no report of a crash from shell extensions in its own file dialogs, and a separate GUI thread already removes the class of freeze NVDA's GUI suffers. So Core loads the shell extensions a file dialog brings, the input methods of its text fields and other programs' global hook DLLs, as the architecture's section 12 records.

## 3. The hook passes keys while Core's thread is stale

The hook procedure reads Core's thread's busy stamp ([the guardian](guardian.md), section 2.1), one atomic load, and the performance counter, through an `Arc<CorePage>` given to `InputHook::start` before the hook is installed. While Core's thread is stale (decided: 1 second, the guardian's step limit), the decision machine decides with `HoldPermit::None` and `KeyInput::bypass: true`:

- **A key with nothing in the machine's line passes**, and a release passes when its press passed.
- **A key with an entry in the line is still deferred and reported**, behind the keys already waiting. Reason: a deferred press followed by a release that passed would later send the press with nothing to release it, leaving Shift stuck system-wide.
- **Everything else continues**: modifier tracking, `keys_down`, the double-tap state, key numbering, and speech cancelled on a press (NVDA #12610, written from `docs/parity/input.md`).
- **No other report is posted**, apart from the harness's `Handled` marks, because a gesture or caret report handled late would act on a key that already reached the application.

Bypass ends on the first key after the stamp is fresh. After a sleep the age is huge for one key at most, because the step's own end sets the stamp to 0. Bypass adds no lifecycle state.

One limit judges Core's thread, Core's step limit, written once in [the guardian](guardian.md), section 6, and read by the hook and the guardian from the one stamp (Claude, 2026-12-04): a step longer than it is a defect, so the bypass starts only where the guardian has begun judging a hang, and the guardian alone decides the restart, after its confirmations. A legitimate step, a terminal flood's diff among them, is held under the limit; one measured over it is reported as a budget overrun rather than given a longer limit (Dickson, 2026-12-04). Reason: two limits on one stamp let a legitimate 1.5-second step pass keys ahead of a held key while the guardian judged Core alive.

## 4. The hook watcher

Windows removes a low-level keyboard hook silently when one call takes longer than `LowLevelHooksTimeout` (at most 1,000 ms), and the program is never told. The witness detects it from raw input, with no periodic probe, because a probe wakes Verbatim when idle and its injected keys reach applications.

### 4.1 Where it runs

The witness is a Core thread, `verbatim-hook-witness` (Dickson). It owns a message-only window and, on it, a keyboard raw-input registration (`RIDEV_INPUTSINK`, without `RIDEV_NOLEGACY`), `WTSRegisterSessionNotification`, `RegisterSuspendResumeNotification` and an out-of-context `EVENT_SYSTEM_DESKTOPSWITCH` hook. The hook thread takes two more posted messages besides `WM_QUIT`, `WM_REINSTALL(raw_key)` and `WM_RESYNC`, and answers each with one `WM_HOOK_DONE(result)` posted to the witness, because the hook procedure runs on the thread that installed it, where its machine lives.

### 4.2 The evidence

The hook procedure stores the performance counter in `hook_called`, a single-writer stamp shared with the witness. On a keyboard `WM_INPUT` outside a quiet period, when no check is armed, the witness records the raw key's counter value and `GetForegroundWindow`, and sets a one-shot 1-second timer. When it fires, it is evidence only if:

- `hook_called` is older than 500 ms before the raw key, a span covering either order of delivery;
- the window recorded was not in a process of higher integrity than Core's, read only on suspicion, because the hook does not see those keys and raw input does (dropped when Core gains UIAccess);
- no session, power or desktop event fell inside the check.

Keys Verbatim injects, and the harness's, reach both the hook and raw input, so they count on both sides.

### 4.3 Reinstalling

On evidence, outside a 30-second cooldown, the witness posts `WM_REINSTALL` if none is pending; if one is, one more is queued behind it, so a resume during a reinstall is not lost. The hook thread then rechecks (if `hook_called` is newer than 500 ms before the raw key it answers "alive"; resume and unlock requests skip this), unhooks the old handle and installs anew, so two hooks are never in the chain at once (NVDA #5629), resynchronizes (section 4.5) and answers.

- **Success** is logged at warning level, with no sound, and `hook_reinstalls` in the developer endpoint's status goes up by one.
- **A failed `SetWindowsHookExW`** leaves no hook, so the witness asks for a Core restart; the restart breaker bounds a loop.
- **The cooldown** bounds a loop with another program's hook that swallows keys raw input still sees.

The witness has four states: the armed check (a burst of keys arms one timer), the pending reinstall and the one queued behind it, the end of the quiet period, and the end of the cooldown.

### 4.4 Session, power and desktop events

- Suspend, lock, and a switch to another desktop drop an armed check and start a quiet period ending 2 seconds after the matching resume, unlock or switch back, because raw input queued over a suspend is false evidence.
- Resume and unlock post `WM_REINSTALL` without evidence.
- Every return to the default desktop, and every unlock, posts `WM_RESYNC`, because modifiers released on the secure desktop were never seen (NVDA #1856).

### 4.5 Resynchronizing with the keyboard

`DecisionMachine::resync(is_down)` is pure: keys not down now leave `keys_down` and `held_modifiers`; modifiers down now are added as having reached the application; the lone-modifier tap goes idle; the line is cleared. The hook thread calls it with `GetAsyncKeyState` after a reinstall and on `WM_RESYNC`. Reason: a modifier wrongly left down makes every later key a chord (NVDA #21083).

### 4.6 Edge cases and tests

- Raw input is registered once per process and device class; a unit test asserts the registration holds.
- Registering raw input changes nothing applications see: a scenario opens and closes Notepad's menu with Alt and holds Alt for autorepeat, asserting the exact speech and the menu's state, with the witness running.
- The input-method profile query runs off the hook thread (decision of 2026-11-05), because a slow call there makes Windows remove the hook; typed-key translation stays on it, for dead-key timing.
- `keyboard_hook_reinstalled_after_removal`, against Notepad: the agent gains `SuspendThread { pid, thread_description, resume_after_ms }` and suspends Core's `verbatim-input-hook` thread for 2 seconds; the test types `a`, which reaches Notepad after Windows removes the hook, then `b`; it waits for `hook_reinstalls` to reach 1, presses the report-focus gesture, and asserts its exact speech and that Notepad's text is exactly `ab`.
- Pure unit tests cover the evidence rule and `resync`.

## 5. A reader's stalled threads, and its clean shutdown

Each reader's shell keeps a `Vitals` struct of busy stamps, each with exactly one writing thread:

- **Outpost**: the root (each step), the writer (each message it encodes, not while it waits for room in the pipe, which is Core's to judge) and, in a console host's outpost, the WinEvent thread (each event).
- **Listener**: the root, the WinEvent thread, the writer, and every UI Automation callback thread, each of which claims one of 32 slots through a small lock on its first callback; a thread past the limit is not watched, and the log says so.
- **Not watched**: the workers, whose hung calls Core's dues and abandonment already judge.

When Core's `Ping`, its liveness probe, reaches a reader, its shell reads the stamps as it hands the ping to the root, and gives the root the role and age of any thread whose stamp is nonzero and older than one probe interval (3 seconds). The ping's answer carries that report beside the count of abandoned workers, and the judge that ends a generation for too many abandoned workers ends it for a stall too ([the rewrite's design](rewrite/design.md), "Liveness") (Claude, 2026-12-04). The shell logs once per stall which thread is stuck and for how long. Reason: liveness is judged by any message from the peer, so a withheld answer would not end a reader whose other messages still flow; the stall is a fact the reader reports and its judge decides; and the root reads no stamp itself, since the logic crates hold no atomics. A stalled root sends nothing at all, so the liveness rule ends it.

The clean shutdown is the path taken when Core's pipe closes, and the one path a panic in a reader's root or pipe I/O takes: no new work, a program stopped at its next call boundary and the MSAA call in flight cancelled through COM ([the guardian](guardian.md), section 12), the workers joined within the shutdown limit, then an exit with the code it was given. Reason: ending at once could kill a UI Automation client mid-call, the leading suspect in the Windows Terminal crash. Its exit code is its end report (section 1.6), and Core ends it through its job at the shutdown limit, 1 second, decided by Dickson on 2026-11-06 and built with the product phase's outpost retirement; 21 seconds until then, if it does not finish. After Core's death the guardian holds that limit and then ends the generation ([the guardian](guardian.md), section 7).

Cost: two relaxed stores per step on each watched thread and a few dozen loads per probe; no wake-up.

## 6. Core's shell I/O

- Each completion and each message handed to Core's thread runs under `catch_unwind`; a panic or a failed wait restarts Core, as every panic in Core does, and the `assert!`s in `crates/verbatim-process/src/overlapped.rs` become errors.
- It never stops silently: it returns only from Core's shutdown.
- **Its busy stamp**: Core's shell I/O thread sets `io_busy` in the Core page while it handles a completion, and the guardian judges it as it judges Core's thread ([the guardian](guardian.md), sections 4 and 6).
- A Core restart ends its readers: they find their pipes closed and shut down cleanly, and a reader still in a call at the shutdown limit is terminated with the generation's job before the next Core starts ([the guardian](guardian.md), section 7). The clean shutdown's reason holds for every reader that is not stuck.

## 7. The containment scan

`xtask/src/containment.rs` (planned) runs in `cargo xtask ci`. It parses the shipped crates' non-test sources with `syn` and fails on:

- **an unguarded edge**: an `extern "system"` or `extern "C"` function defined rather than declared, a `*_Impl` trait method, or a method of a type named in a cxx `extern "Rust"` block, whose body is not one call to `edge::guard`, `edge::guard_com` or `edge::guard_hook`;
- **a raw thread spawn**: `std::thread::spawn` or `std::thread::Builder::spawn` outside `verbatim_process::thread`.

An allow-list holds each exception with its reason. The scan reads syntax only, and finds the `implement` macro's edges by the `_Impl` trait's name.

## Lifecycle states added

- Hook bypass: none.
- The hook's line-report flag: one boolean reset at each call, deciding `guard_hook`'s fallback.
- The witness: four states (section 4.3).
- A reader's stalls: the stall-reported mark in the shell, so a stall is logged once; UI Automation slots claimed once per thread. The `Ping` answer's stall report is a value read at each probe, not a state.
- The clean shutdown's exit code, carried in the input that starts it.

## Costs

- **Event path**: `catch_unwind` at thread and edge boundaries, free when nothing panics, and two relaxed stores per watched step. No lock, call or wake-up.
- **Key path**: one load and one store per transition in the hook; in the witness, one wake-up and one `GetRawInputData` per key transition, one timer per burst, and at most one timer wake-up a second while typing (Dickson).
- **Speech path and idle**: none.

Measured before and after: `measure_keys_notepad`'s wake-ups and processor time per thread, which gives the witness's cost; the reinstall's time in the end-to-end test; whether a key swallowed by another program's later-installed hook still produces `WM_INPUT`; whether `GetAsyncKeyState` reports a key down after its release was swallowed. The witness's wake-up and the stamps go into `books/dev/src/reference/performance.md`.

## Limitations

- Keys passed under bypass, once Core's step has passed its limit, reach the application ahead of a held key still waiting, with no echo or caret speech, which can change the text typed: Shift deferred behind a held key, then `x` typed while Core's thread is stale, gives `x` where the user typed `X`.
- The witness needs a key typed after the removal; the keys in that second are unseen. One raw keyboard registration per process.
- A panic a reader's worker or callback absorbs drops the request or event it was handling and whatever it would have spoken; a dropped focus event leaves the old focus until the next one.
- A panic on the speech root or the audio thread costs a Core restart, about a second of silence, and their faults, WASAPI's and an audio driver's included, land in Core's process.
- A double panic or a `__fastfail` skips every handler and reaches Windows Error Reporting; the guardian keeps its dialog away ([the guardian](guardian.md), section 9).
- Core loads third-party native code through its GUI thread and its message-pumping threads (section 2).
- The containment scan reads syntax.

## Decided

- A panicked job, in a reader's worker or a synthesizer host's utterance, is answered plain `Ended`, with no reason, and the panic is written to the reader's log as a defect (Dickson, 2026-12-07).
