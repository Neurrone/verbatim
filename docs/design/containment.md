# Containment

The design for containment, in [the skeleton phase](../roadmap/skeleton.md), over the rewrite's process reducers ([the rewrite's design](../../books/dev/src/reference/adr/0007-the-rewrite.md), "Records, per process" and "Reader reducers and workers"). It decides what a panic or a native crash does in each process and on each thread, how the keyboard hook keeps keys flowing while Core's thread is stuck, what a removal of the hook costs, and how a reader's callbacks are kept, by type, from calling into an application. Restarting Core, Core's one panic path, the busy stamp, the Core page and the processes of a generation are [the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md)'s, which this design builds on. Decided with Dickson on 2026-11-05, after an adversarial review.

Terms used here, besides the rewrite's design's "Terms" (reducer, worker, worker generation) and the guardian's (Core page, busy stamp, turn, generation):

- **Containment**: catching a panic at the edge of a thread or a callback, so that one fault ends no more than it must.
- **Edge**: a function that the operating system, COM, UI Automation or a thread's start calls into Rust: an `extern "system"` or `extern "C"` function defined in Rust, a COM `_Impl` method, or a thread's body.
- **Catching thread**: a thread while it runs inside `panics::catching` (section 1.2), where a panic unwinds to that call.
- **Core's thread**: the thread that runs `Reducer::step` ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md), "Terms"). It is **stale** while `reducer_busy` is nonzero and older than the Core activity limit, 1 second: how long Core may take over one thing at most ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md), `verbatim_model::CORE_ACTIVITY_LIMIT`).
- **Reader**: the listener or an outpost, the processes that hold connections to applications.
- **Main thread**: a reader's thread that runs its reducer and does all its I/O with Core: it reads Core's command pipe and writes its message pipe on one completion port (`crates/verbatim-live/src/reader/shell.rs`). A reader has no other pipe thread.
- **Core's shell I/O**: the one thread of Core's that reads every child's pipe; Core's thread writes them, so they go out in the order of its effects (`crates/verbatim-core-shell/src/shell.rs`).

## The problem

- A panic in a reader's worker, or on its main thread, ended the reader at once in a panic hook keyed on thread names, `ReaderEnd::Panicked`, while its other workers might be inside an application's call; Core's own hook did the same for Core.
- The listener's WinEvent procedure (legacy:crates/verbatim-ia2/src/hook.rs, `win_event_proc`) and the keyboard hook procedure (`crates/verbatim-input-windows/src/hook.rs`, `keyboard_hook`) catch nothing; only UI Automation's handlers do (`crates/verbatim-uia/src/com.rs`, `guarded`).
- Microsoft says Windows removes a low-level keyboard hook that times out and tells nobody.
- A UI Automation callback makes no call into an application only by convention: its platform can make live reads and walks, and one run-time filter keeps a calling property out of an event's cached set (`crates/verbatim-reader-rules-rewrite/src/event.rs`, `uia_cached`).
- A native crash in a child ends it with no record but its exit code.

## 1. The panic policy

### 1.1 The rules

- **In Core, a panic anywhere ends Core, and the guardian restarts it** (Dickson). Reason: every thread of Core shares facts with the others, so none can be trusted after one has unwound part-way. The path is [the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md)'s section 2.
- **In a reader, a panic ends only what it must** (Dickson). A worker's panic in a job answers that job's request and replaces that worker; a callback's panic drops its event; a panic on the main thread starts the reader's clean shutdown (section 5); a panic anywhere else ends the reader at once. Reason: a reader serves one application or the desktop's focus, and ending it costs every reading it would do until its replacement is ready.
- **In a process that holds no connection to an application** (the extension hosts), a worker's panic in a job answers that job, and a panic anywhere else ends the process at once with `ReaderEnd::Panicked`'s code (Claude, 2026-12-04). Reason: none of its threads is inside a UI Automation call, so ending at once risks no application.
- **In the guardian, a panic ends Verbatim**, with nothing caught on the guardian's thread (Claude, 2026-12-20). Reason: each pass of its loop moves the generation's `Instance` and `Phase` by value (`crates/verbatim-guardian/src/run.rs`, `check_times` and `woken`), so an unwind out of a pass drops the kill-on-close `GenerationJob`, killing Core, and the `GenerationGone` token, leaving no state for a next pass. The panic takes the guardian's existing failure path: logging's panic line (`log::write_panics`), then the failed join of its thread, which `main` logs before it clears the screen reader flag and exits, and the job's close ends Core's generation ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md)).
- Panics unwind, the default `panic = "unwind"`, since aborting would make catching impossible.
- **A panicked job is answered plain `Outcome::Ended`**, with no reason, and the panic is written to the reader's log as a defect. `Outcome::Ended` is the answer already made for a follow that ended (`crates/verbatim-protocol/src/peer/message.rs`).

### 1.2 Mechanisms

- **One catch, one hook.** `verbatim_process::panics::catching(edge, body)` runs `body` under `catch_unwind` and returns `Result<T, Panicked>`, where `Panicked` carries the payload and the edge's name. While `body` runs, a thread-local mark says the thread is catching; `catching` sets it and restores its previous value when `catch_unwind` returns, on both paths. `panics::install(policy)`, the first call of each `main`, sets the one panic hook, which captures its process's `Policy` and on a panic:
  - logs the payload, the location and the thread's name in the panic line, which fails a scenario as a defect does, taking no lock but standard error's, then writes the recording's `panic` line, skipped rather than waited for when another thread holds the recorder's lock;
  - in a debug build, on a thread outside any catch, aborts the process when the payload is a failed lock check, `LockHeldAcrossCall`, since "a program answered as panicked could still pass a scenario" (`crates/verbatim-win32/src/held_locks.rs`). On a catching thread the abort is `catching`'s, made as it catches, so it holds where no hook is installed, as in the event recorder and the API matrix's tests, which run UI Automation's handlers with none; each panic stops at exactly one of the two (Claude, 2026-12-20);
  - on a catching thread, returns, so the panic unwinds to its `catching`; in Core it first runs the guardian's crash handshake, on every thread but the keyboard hook thread ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md)). After that catch, a Core thread other than Core's own calls `core_exit::release`, which posts `ReleaseHeldKeys` and parks with no second handshake, so the crash record is claimed once;
  - on any other thread, carries out its process's policy at once, never returning, so nothing unwinds: `Policy::Core` runs the crash handshake, then Core's release, `core_exit::release_panicked`, which calls `core_exit::release` ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md)), and `Policy::Ends` ends the process with `end_without_detach(ReaderEnd::Panicked.code())`.

  Reason: the hook is the one place every panic passes through before it unwinds, so a thread that does not catch is ended before any of its values is dropped on a thread whose rule forbids it, and no edge unwinds into a caller that is not Rust's, which aborts. It replaces the two hooks keyed on thread names, `verbatim-…` and `main`, in `crates/verbatim-core-shell/src/main.rs` and `crates/verbatim-live/src/reader/shell.rs` (Claude, 2026-12-08).

  As built in `crates/verbatim-process/src/panics.rs` (Claude, 2026-12-20): `Policy::Core` carries Core's `release` as a function, since `verbatim-process` cannot reach Core's shell, and the handshake is `verbatim_process::guardian::page::crash::handshake`. Core's thread is marked by one `catching` around its whole run, because a logic crate cannot reach `verbatim-process`; `serve_to_end`'s own catch inside it hands the reducer to Core's end. On the keyboard hook's thread outside a catch, Core's policy ends the process at once with no handshake, since parking would hold every key. The hook writes the recording's `panic` line after logging's line, with no backtrace on the hook's thread ([the recording's design](../../books/dev/src/explanation/design/recording.md), "Crashes and panics"). `core_exit::restart`, the handshake followed by `core_exit::release_panicked`, is called by the keyboard hook's thread once it has unhooked after a caught panic (section 3.3); `verbatim-input-windows` cannot reach Core's shell, so `InputHook::start` takes it as a function, `Restart` (Claude, 2026-12-20). The GUI thread's failures take the hook's path for a thread that does not catch (section 2).
- **What catches**, and nothing else:
  - in Core: `serve_to_end` around `serve` ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md)) and the keyboard hook's procedure and its message loop (section 3.3); the GUI thread does not catch, and its C++ exceptions reach its terminate handler (section 2);
  - in a reader: the main thread around each turn (section 1.3), each worker around each job, the registration thread around each item, UI Automation's handlers per event (`verbatim_uia::com::guarded` becomes a call to `catching`), and the WinEvent procedure per event;
  - in a host: each worker around each job.
- **On the keyboard hook thread the panic hook captures no backtrace and runs no handshake**, on any of its edges, the procedure's and the loop's, since either would hold every key system-wide while the hook is installed. The thread is known by a thread-local mark set once at the thread's start by `KeyHookThread::spawn`, which makes the thread's `KeyHookThread` token, neither `Send` nor `Sync`; installing the hook, `verbatim_input_windows::install_keyboard_hook`, takes the token by reference, so a hook installed on a thread `spawn` did not start fails to compile (Claude, 2026-12-20). The mark is a run-time read, since the panic hook is one process-wide function. The thread's handshake runs later, from `core_exit::restart` once it has unhooked (section 3.3).
- **Locks** are `CheckedLock` (`crates/verbatim-win32/src/held_locks.rs`), which takes a poisoned lock as it is, so a caught panic poisons nothing for the next taker. A reducer holds no lock: the shared-state ratchet keeps the logic crates and Core at zero.
- **Arithmetic that could panic** is refused by Clippy's `arithmetic_side_effects`, denied in every shipped crate (`Cargo.toml`, `[workspace.lints.clippy]`; [lints and unsafe](lints-and-unsafe.md), section 2).
- **A native exception** in a child is handled by an unhandled-exception filter, which "supersede[s] the top-level exception handler of each thread of a process" and "is executed in the context of the thread that caused the fault" ([`SetUnhandledExceptionFilter`](https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-setunhandledexceptionfilter)). It ends the process with `TerminateProcess` and the exception's own code, so Core's shell parses the exit as `ChildEnd::Crashed` (section 1.6). No dump is written, and the trace window is written by a short-lived thread of Core's shell, whose ending is in the Threads and Lifetimes tables (section "Decided"). The filter is what keeps Windows Error Reporting from a child's crash: it ends the process before the system's own handling, so no report and no Application Error entry is written. The guardian's `SEM_NOGPFAULTERRORBOX`, which each child inherits ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md)), since "The default behavior is for the new process to inherit the error mode of the caller" unless `CREATE_DEFAULT_ERROR_MODE` is given ([Process Creation Flags](https://learn.microsoft.com/en-us/windows/win32/procthread/process-creation-flags)), which no launch in `crates/verbatim-process` gives, keeps only the error dialog away: a reader's crash with no filter wrote an Application Error entry (the guardian's `readers` tests, failing with the filter removed, 2026-12-20).

  As built (Claude, 2026-12-20): each reader installs the filter in its start, after its panic hook (`crates/verbatim-live/src/reader/begin.rs`). A reader has no crash link to the guardian, so the filter ends it at once with the exception's code, which Core's shell parses as `ChildEnd::Crashed` and Core replaces as any end (section 1.6); the guardian judges Core alone. The crashed reader's trace window is not written yet: it comes with the crash trace's dumps step ([the skeleton](../roadmap/skeleton.md), "The trace"). A child's trace ring is in a section its parent created ([the rewrite's design](../../books/dev/src/reference/adr/0007-the-rewrite.md), "The trace"), so its trace outlives it with no hand-off.

### 1.3 What each thread of a reader does on a panic

- **The main thread**: `Shell::serve` runs each turn under `catching`; a panic becomes `Ending::Panicked`, and the same thread runs the clean shutdown (section 5) with `ReaderEnd::Panicked`. The root is not stepped again, since its records are the process's state and none can be trusted after an unwind. What the unwind drops holds an element only as an `UnopenedElement`, whose drop hands it to the registration thread's release (`Platform::stray`, `crates/verbatim-live/src/reader/platform.rs`), so nothing is released on the main thread; an element held any other way would be released there, which a debug build ends at once (`verbatim_win32::calls::forbid_com`), a defect.
- **Workers**: the worker's loop runs each job under `catching`. A panic in a job makes the worker answer `Done::Panicked`, its one word for that job, which its shell posts to the main thread as `Item::Panicked(worker)` beside `Item::Completed`, and then take nothing but its end: a job sent after it is let go on the worker, a defect. The root retires the worker through one function, `Reader::retire(worker, why)`, which calls the crew's transition and `Ids::lose_worker` together, as `Reader::cancel` combines `withdraw` and `lose_worker` today (Claude, 2026-12-08). It is keyed by the worker, never by its slot, and acts only on the worker a post holds now:
  - **`Retired::Panicked`, the worker at its post**: its job's request is answered `Outcome::Ended`, or nothing for a job no request awaits; a new worker generation takes the slot; every id the worker kept is lost, so a later batch naming one is answered unreachable rather than sent to the new worker, whose arena has none of them; and the worker is ended with `Effect::End(worker, Outcome::Done)`. It is never counted, so a panic cannot bring a reader to the abandonment limit.
  - **`Retired::Stuck`, a foreground stop's**: the same, but the worker is counted in `abandoned` and let go with `Effect::Abandon(worker)`.
  - **`Done::Panicked` from a worker at no post**, one already abandoned: the path built for an abandoned worker's answer (`Crew::completed`, `crates/verbatim-reader-rules-rewrite/src/crew.rs`): it leaves `abandoned`, which lowers the count, is ended with `Effect::End(worker, Outcome::Done)`, and nothing is answered.

  The race this keying settles: Core sends `Cancel(R, ForegroundStop)` while worker W, at slot S, runs R and panics. If the cancel is stepped first, `retire(W, Stuck)` puts W in `abandoned` and W2 at S, which takes the next job R2; W's later `Done::Panicked` finds W at no post and only ends W, so R2 and W2 are untouched. If the panic is stepped first, `retire(W, Panicked)` answers R `Ended` and ends W; the later cancel finds no job for R, and the outbox's cancel drops any answer still waiting. Either way R has one answer, and each worker one end. The worker then drops its arena on its own thread, which `MayBlock::spawn` started, leaves the apartment and ends. The lent `UnopenedElement`s the unwind dropped have already strayed to the registration thread, each logged as a defect (`Platform::stray`). Reason: unwinding a job may leave the arena's ids half-made, and a new worker at the slot starts with none, as after an abandonment; and a worker that ended by itself would leave the root's `Effect::End` with no channel, which the shell takes for a defect. A Rust panic is raised between calls, never inside a COM call, so the UI Automation client holds no state for one call. A worker that cannot join UI Automation says so as its first word, and the shell ends the reader with `StartFailed` (`ChildEnd::parse`), as built.
- **Callbacks**: UI Automation's handlers and the listener's WinEvent procedure, each per event under `catching`; the event is dropped. A callback keeps no record and cannot make a call into an application (section 5.1), so nothing is left half-changed.
- **The registration thread** (`verbatim-uia-registrations`) runs each item under `catching`. A panic posts `Ending::Panicked` to the main thread, which runs the clean shutdown (section 5) without closing the registrations, whose thread can no longer be trusted, so workers finish their calls; the registration thread then takes only its strays' releases until the process ends. Reason: ending at once could kill a worker inside an application's call, which the clean shutdown exists to avoid.
- **The WinEvent thread's loop outside its procedure** (`verbatim-event`) and **thread-pool exit-wait callbacks**, which only post an exit to the main thread (`verbatim-core-shell`'s shell): not catching, so a panic ends the process at once with `Panicked` in the hook. Reason: the event source and an exit's one report cannot be trusted after an unwind, and the process's end tells Core.

A reader's exit code is its one end report, a `ReaderEnd` (`ChildEnd::parse`).

As built (Claude, 2026-12-20), in `crates/verbatim-live/src/reader` and `crates/verbatim-reader-rules-rewrite/src/{crew,reader,shell}.rs`:

- One `catching` runs around the main thread's whole serving (`neutral::serve`), not one per turn: either way the mark is set for every turn and the root is not stepped after a panic. What is left unstepped is held by the caller outside the catch (`serve` takes the caller's `Left`), so an unwind drops none of it on the main thread.
- The registration thread's panic reaches the main thread as its own hand-off, `Item::RegistrationPanicked`, beside `Item::Panicked(WorkerId)`, and both main-thread and registration panics end as `Ending::Panicked(PanickedOn)`, whose `Registration` variant makes the clean end skip closing the registrations. The registrar is kept as `Serving::Panicked` on that thread: a registration or removal asked after is dropped, a release is still made, and the end leaves it unclosed.
- `Reader::retire` returns the request it answered `Ended`, with `Spent::NoWorker`, so the outpost drops a follow whose opening panicked; the listener keeps no record beyond the crew's. The panic is logged as a defect by the root (`Effect::Defect`) and by the worker with its message.
- A worker given a job after its panic logs a defect and lets the job go on its own thread.
- The new items are values of a hand-off's content, not line kinds. The `panic` line names the catch its panic unwound to, or none, and a `delivered` line its event's number: recording format version 6, with no reading of older recordings (Claude, 2026-12-20). A contained panic replays as an input taken from the recording, never decided by whether the replay's own code panics, since a dump must replay from real use and a panic in code only the live reader runs never recurs in the replay (Claude, 2026-12-20): a worker's job or a registration item whose turn holds the thread's recorded `send` of `Item::Panicked` or `Item::RegistrationPanicked` hands the root that item; a callback whose turn holds a `panic` line drops its event undelivered; a main thread's turn holding a `panic` line, of a reader whose exit code Core read as `ReaderEnd::Panicked`, ends the reader there, only when that `panic` line was written inside the main thread's catch, so a panic in the reader's clean end after its last turn is not taken for that turn's. The code still runs under the replay's catch, its reads past the live panic unlisted once every call and clock line before the panic is used, so a departure before it is listed, and a panic of its own is held against the `panic` line by message and file; a callback delivered inside a call is caught on its own, a panic there listed as a miss before it unwinds on; nothing else is caught, so any other panic fails the replay. The rule is in `crates/verbatim-scenario-replay/src/reader.rs`'s docs. Limit: a panic on a thread inside the recorder's locked section writes no `panic` line. The conforming tests (`crates/verbatim-live/src/reader/shell/contained.rs`) run the real listener in a child with a fault point at each edge, the worker's job, the registration item, the main thread's read, the focus handler and the clean end, record it, and replay its log alone past the panic, each with exactly the departures it expects; one, with `verbatim-live`'s `faults` feature, replays a run with no fault while a fault point in the code the replay shares panics on the replaying thread alone, and expects the replay to fail; the focus handler's runs inside the listener's registration call, where UI Automation delivers the focus, which the replay delivers inside that call's turn ([the recording's design](../../books/dev/src/explanation/design/recording.md), "The test replay").
- The tests raise a test-supplied panic where the panicking code is the test's own (a test root, a `WinEvent` sink, a UI Automation callback) and a fault point where it is not (`ReaderJobPanics`, `RegistrationItemPanics`, `ReaderMessagePanics`, `UiaCallbackPanics`, compiled only under `cfg(test)`).

### 1.4 Startup and exit

- **No synthesizer at startup** is the speech reducer's (section 1.5).
- **wxWidgets fails to initialize: Verbatim fails to start** (Dickson). Core logs the error and exits with `CoreEnd::StartFailed` ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md)), which the guardian takes as a failure to start, with no restart, since a toolkit that cannot start will not start on a retry.
- **No `process::exit` outside the exit paths**: Clippy's `exit` lint is denied, and every exit of Core goes through the guardian's `end` or `core_exit`, every exit of a reader through `end_without_detach`.
- **Loading the settings never panics** (Dickson), since the saved settings are read on every start, the guardian's last restart included. As built, a file that cannot be read gives the defaults with its error logged (`crates/verbatim-core-shell/src/main.rs`, `read_settings`); a value a consumer cannot use is clamped or refused with a warning by that consumer, which is the configurability phase's.

### 1.5 Speech, and the processes that hold no connection to an application

- **The speech reducer**, a reducer on its own thread in Core's process with its own audio thread ([the speech reducer's design](speech-reducer.md), "The speech boundary in Core's process"): a panic on either is a panic in Core, which restarts Core. Its start tries the configured synthesizer, then eSpeak NG, then OneCore, each attempt bounded, through `Synth::Starting { trying, left }` ([the state plan](../porting/state.md), "The speech reducer"). Only at `Synth::Failed` does it post Core, which exits with `CoreEnd::NoSpeech`. A press's cancel of speech goes from the hook straight to the speech queue's port (`KeyPorts`, `crates/verbatim-input-windows/src/ports.rs`), not through the reducer's `StopAllSpeech`, so it works while Core's thread is stale (section 3).
- **A synthesizer** gets no containment of its own: every synthesizer, the built-in ones included, becomes an extension and runs in an extension host (D18, [architecture](../../books/dev/src/explanation/architecture.md)), so the next rule covers it (Dickson, 2026-12-15). Until then `verbatim-synth-host` stays as it is.
- **An extension host**: a panic in a lane's job ends that lane's instance as a trap does, `Ended(Trapped)`, which the extension breaker counts, because a store unwound in the middle of a call cannot be trusted ([the extensions design](rewrite/extensions-design.md)). Any other panic ends the host, whose end takes the extensions design's path for a host's end.

### 1.6 What a child's end causes

- **A reader's end** closes its pipe to Core, and Core's reducer ends the reader's generation at that end of file, after every message the reader wrote before it; its exit code, read by Core's shell on the process handle it holds and parsed once into `ChildEnd` (`ChildEnd::parse`, `crates/verbatim-core-shell/src/shell/children.rs`, `exit_input`), says why, and the reducer's records decide its replacement as for any end ([`verbatim-core-shell`](../../crates/verbatim-core-shell/src/lib.rs)). Core ends a reader that has not exited at the shutdown limit through its job (`Effect::EndChild`).
- **A host's end** is its asker's to judge: the speech reducer's for a synthesizer's, Core's for any other.

### 1.7 Faults raised for the tests

A fault raised now, in a running Core, comes through the control protocol's `InjectFault { fault }`; a fault armed when a process starts, for its whole life, comes from `VERBATIM_TEST_FAULT`, read once at start in a debug build. Reason: no control plane reaches Core before its start or at its exit, nor ever the guardian, a synthesizer host or a reader, and the environment cannot reach a process already running.

As built (Claude, 2026-12-20):

- `InjectFault`'s faults are the protocol's `InjectedFault`: a panic on Core's thread, a panic on a new thread of Core's, a panic in the keyboard hook's procedure, an access violation, a fast fail and a hang, the last three on Core's thread. A release build's plane answers `Frame::Error` and raises nothing, a pure function of the build kind (`crates/verbatim-control/src/plane/faults.rs`). A debug build's has no reply, as `Quit` has none: the connection's end as Core's process ends answers it, and the connection reads no later request (`Session::Ending`).
- Core's faults reach Core's thread as `Forwarded::InjectFault`, which carries no responder, then the recorded hand-off `Control::InjectFault`, acted in the turn that takes it through the recorded `fault` call, whose line is written before the act. A hang is judged from that turn's busy stamp.
- The hook's panic is a key the plane sends itself with `SendInput`, as `SendKeys` does: a press and release of a reserved virtual-key code tagged `FAULT_TAG` (`crates/verbatim-input/src/extra.rs`), so no message reaches the hook thread from another thread. A debug build's procedure records the key as not decided and panics at the tag before deciding it, so `HandedToCore` is `No` and the key passes (section 3.3). A release build's hook reads no such tag, since any program can send it. A `SendInput` Windows refuses is answered `Frame::Error`, and so is the fault for a Core with no hook (a test's, under `VERBATIM_TEST_HOOK=none`), before any key is sent, since nothing would take the key and nothing would answer: Core tells the plane as it starts it whether it installs its hook.
- A reader crashed while it runs is raised from outside it, by the end-to-end agent's `CrashProcess`: a new thread of the reader's starts at `ntdll`'s `RtlRaiseStatus` with `STATUS_ACCESS_VIOLATION`, so the reader's own filter ends it, as any native crash on any of its threads. A scenario's `fault crash-listener` and `fault crash-outposts` crash every running reader of the kind, Core's children. Reason: a fault sent to a reader through Core would be a new kind in Core's protocol to the readers ([ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md)), and a start fault crashes only at a reader's first turn (Claude, 2026-12-20).
- A start fault's value names its process as a prefix: `core:hang-start`, `core:crash-at-exit`, `core:fast-fail-at-exit`, `guardian:panic`, `synth:panic`, `listener:crash` and `outpost:crash`, the last two an access violation on the reader's main thread at its first turn. Each process takes only its own prefix, so one value given to a whole run, which every child inherits, never stops another process starting; an unknown fault under its own prefix, or a value under no process's prefix, ends that start (`crates/verbatim-process/src/start_fault.rs`).

## 2. The GUI thread

The GUI stays a thread in Core (Dickson). These rules hold for it when it joins the rewrite:

- **wx is touched only on its own thread**, because wx is not thread-safe.
- **No synchronous wait across threads**, in either direction; hand-offs are posted, bounded or coalesced. Reason: a thread waiting on the GUI waits on the user.
- **A real message loop**, never a hand-rolled yield, because input methods need one and a re-entered loop runs callbacks inside callbacks.
- **No network or file work on the GUI thread**, as NVDA's own fix of its freeze on a poor connection moved it off (NVDA's `changes.md`, #17036).
- **A modal returns its result, and its action runs afterwards**, never from inside the modal, as NVDA's dialogs now return a callback run on their result (NVDA's `changes.md`, #17582).
- **No new modal once shutdown starts; Core's shutdown ends open dialogs, then waits for the GUI thread only within a bound**, so an open dialog cannot hold Verbatim's exit.
- **Panel rebuilds are debounced**, because a rebuild's own value-change events flood the outpost reading Verbatim's GUI.
- **A failure on the GUI thread ends Core as any panic on a thread that does not catch does.** A Rust panic in a function C++ calls is taken by the hook, which runs the handshake and Core's release and parks the thread, so nothing unwinds into C++. A C++ exception reaches the GUI thread's one terminate handler, which the C++ layer sets as its loop starts (the CRT keeps one per thread): every function the bridge declares is `noexcept` on the C++ side, so a throw out of one ends there, and `wxApp::OnExceptionInMainLoop` calls `std::terminate` for a throw in an event handler, in the main loop or a modal dialog's or the popup menu's nested loop. The handler hands the exception's text to a Rust function that panics, so the same hook ends Core. As built (Claude, 2026-12-20), in place of a catch at each of the bridge's functions: `crates/verbatim-gui/src/bridge.rs` and `cpp/gui.cpp`, each place shown by `crates/verbatim-gui/tests/terminate.rs`.

Out of scope for now: the GUI stays in Core rather than a process of its own, and file pickers stay the standard dialog in Core. So Core loads the shell extensions a file dialog brings, the input methods of its text fields and other programs' global hook DLLs, as the architecture's section 12 records.

## 3. The hook passes keys while Core's thread is stale

### 3.1 The rule

The hook thread reads `reducer_busy` through a `StampReader` given to `InputHook::start` beside its `KeyPorts` ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md)), one relaxed load, and the performance counter. Each key's `KeyInput` carries `core: CoreResponsiveness`, `Responsive` or `Unresponsive`, read for that key and never stored (Claude, 2026-12-08). While `Unresponsive` (decided: 1 second, the Core activity limit):

- **A key with nothing among the machine's unsent keys passes**, the gesture map unread, and a release passes when its press passed.
- **A key with an entry among the unsent keys is still deferred and reported**, behind the keys already waiting, a held key's entry included; its release is still swallowed when its press was held, since Core sends both. Reason: a deferred press followed by a release that passed would later send the press with nothing to release it, leaving the key down system-wide. The unsent keys carry their key for this, and Verbatim's own keys, never deferred, are not (Claude, 2026-12-20).
- **Everything else continues**: modifier tracking, `keys_down`, the double-tap state, key numbering, and the press's cancel of speech, which `KeyPorts` posts to the speech queue's port ([`docs/nvda/input.md`](../nvda/input.md), "What a key press does to speech").
- **No other report is posted**, apart from the harness's `Handled` marks and the change of Alt's state, which keeps Core's copy of the machine's modifiers, because a gesture or caret report handled late would act on a key that already reached the application: a key passed around Core raises, observes, types and toggles nothing (Claude, 2026-12-20).

The hook records what it read in the key's `key` line, under `read.core`: `waiting`, or the stamp and the counter it compared it with, read only while the stamp is busy (`verbatim_model::CoreReading`), so the replay judges the key again from the recording by the same limit and the header's frequency, reading nothing live. The line's content changed, so the recording format's version is 5, and a version-4 recording is refused at load rather than missing a read at its first key; no committed recording is in version 4, so none is converted (Claude, 2026-12-20).

Bypass ends on the first key after the stamp is fresh. After a sleep the age is huge for one key at most, since a turn's end sets the stamp to 0. Bypass adds no stored state.

One limit value judges Core's thread, the Core activity limit, defined once as `verbatim_model::CORE_ACTIVITY_LIMIT` beside `CoreThread` and read by the hook, the guardian and the replay from the one stamp (Claude, 2026-12-04); the guardian alone decides a restart. It is defined in the vocabulary crate rather than beside the page in `verbatim_process`, since the replay, which runs without Windows, judges by it too (Claude, 2026-12-20). The bypass and the guardian's judgement are both on in normal use ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md)). Reason: with no bypass, a stuck Core's thread leaves every key behind a held one, and every bound gesture, waiting for good. The two read the stamp on two clocks: the hook compares the stamp, a `QueryPerformanceCounter` value, with the counter now, so it judges from the turn's start; the guardian, from Core's start, reads the stamp once a second on `QueryUnbiasedInterruptTime`, which leaves out sleep, so it judges from its first read of a value, up to one limit later, and never across a sleep. A legitimate turn, a terminal flood's diff among them, is held under the limit; one measured over it is reported as a budget overrun rather than given a longer limit: at the turn's end, before its wait, Core's thread logs a warning with the turn's length in milliseconds, under the first trace the turn made an effect for (`crates/verbatim-core-shell/src/shell/overrun.rs`; the first, since a turn is most often one input's steps, Claude, 2026-12-20).

### 3.2 Why the hook must never wait

The hook procedure "is called in the context of the thread that installed it", by "sending a message to the thread that installed the hook", so that thread "must have a message loop"; "If the hook procedure times out, the system passes the message to the next hook. However, on Windows 7 and later, the hook is silently removed without being called. There is no way for the application to know whether the hook is removed"; and from Windows 10 version 1709 "The maximum timeout value the system allows is 1000 milliseconds" ([`LowLevelKeyboardProc`](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc)). So the hook thread makes no call that waits on another thread or process (`crates/verbatim-input-windows/src/lib.rs`, "The never-block constraint", checked by `xtask/src/ownership.rs`'s hook rule), and its typed-key translation asks the text services' profile manager, an in-process object of the hook thread's own apartment, directly on that thread.

### 3.3 A panic on the hook thread

The procedure catches as [the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md), describes: it returns at once, swallowing the key if this transition already posted a `Held` or `Deferred` report, since Core would send that key again from its unsent keys, and otherwise passing it. Which it did is one value of the call, `HandedToCore`, `No` or `Yes`, a local the procedure passes by `&mut` to the code that posts and reads after `catching` returns (Claude, 2026-12-08). Reason: a field of `HookState` would outlive the call and need resetting at each one; a local cannot be read stale. On the catch it takes `HookState` out of `HOOK_STATE` and forgets it (`std::mem::forget`), since its machine unwound part-way and a drop could run code the unwind left half-done; the process ends with the restart. Keys that Windows sends the procedure before the loop takes the next posted message then pass through the procedure's existing arm for a thread with no state (`crates/verbatim-input-windows/src/hook.rs`, `keyboard_hook`), deciding nothing. Reports `KeyPorts` kept after a refused post are lost with it, a kept `Held` or `Deferred` post among them, whose key was swallowed as `HandedToCore::Yes` and is then never sent: accepted, since a post is kept only behind a full ring of 1,024 items, which needs Core's thread stuck (Claude, 2026-12-20). The keys Core already holds are sent at Core's end, which the restart asks for. It then posts `CoreRestart`, a message number registered by name with `RegisterWindowMessageW` so that no `WM_APP` message another component posts to the thread can start a restart (Claude, 2026-12-20), to its own thread, whose loop, itself under `catching`, unhooks and only then calls `core_exit::restart`; a panic in the loop takes the same path. Reason: a thread parked with its hook installed would hold every key until Windows removed the hook. On this thread the panic hook writes logging's direct line with one raw `WriteFile` on the standard error handle, past std's lock on standard error, which Core's log-writer thread holds while it writes, so the procedure never waits for that thread (Claude, 2026-12-20).

Core's end leaves no key down: its unsent keys are sent in order, then the release of each key a deferred press among them leaves down, the last pressed first (Claude, 2026-12-20). Reason: Core's end ends the process and its hook with it, so nothing swallows the key's physical release when it comes, and the press alone would stay down system-wide; with Down held, Shift deferred behind it and a panic, everything typed after would be capitals. A physical release arriving later is a harmless extra key-up. This holds at every Core end that sends its unsent keys, not only after the hook's panic.

## 4. The hook's removal, and keys another hook skips

Microsoft says a low-level keyboard hook whose procedure runs past its timeout, at most 1 second from Windows 10 version 1709, is "silently removed", and "There is no way for the application to know whether the hook is removed" ([`LowLevelKeyboardProc`](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc)). The procedure never waits (section 3.2), so a removal of Verbatim's own hook needs its hook thread to go unscheduled for more than a second, or to be suspended. A removal is not detected: Verbatim then hears no gesture until it restarts, a documented limit, revisited once real use shows removals (Limitations). NVDA's hook thread checks only `UnhookWindowsHookEx`'s result at its end (`nvda/source/winInputHook.py` lines 125 to 128).

Measured on Windows 11 build 26300, with `LowLevelHooksTimeout` unset, a test program's hook was never removed (Claude, 2026-12-20): its procedure took 1.6 seconds for each of 40 injected keys, and its thread stopped taking messages for 2.5 seconds around each of 40 keys, for 6 seconds around each of 8, and for 12 seconds around 10 keys at a time, 3 times. Each transition that waited past the timeout never reached the procedure, yet the next key always did, and `UnhookWindowsHookEx` succeeded at the end, as for a hook never made to wait. So no removal could be made to compare a check against, and none is built.

Verbatim also loses keys with its own hook thread running and its hook still installed. A stuck hook of another process, installed after Verbatim's, is called before it; Windows waits about 300 milliseconds on that hook for each key transition, then goes on without calling the rest of the chain, Verbatim's hook among them, although the same Microsoft page says that on a timeout "the system passes the message to the next hook". Measured with a test program's hook installed first and the guardian's integration tests running beside it, whose Cores each install a hook and some of which are suspended or frozen while dumped: most injected keys, a press and a release each, took about 560 to 700 milliseconds to send, and of the 35 keys sent while the tests ran, the earlier hook was called for neither transition of 26 and for only one of 3 more, yet was called for both transitions of every key after, so it had not been removed (`a3.log` and `loop3.out` in [the experiment](../../experiments/a-stuck-hook-skips-the-hooks-installed-before-it/readme.md)). The end-to-end suite's agent met this as keys Core never recorded; a test's Core now installs no hook (`VERBATIM_TEST_HOOK=none`, set by the guardian's tests; [troubleshooting](../../books/dev/src/how-to/troubleshooting.md)). Any program on the user's desktop with a stuck hook does the same to Verbatim, and nothing in Verbatim can prevent it. NVDA has the same exposure: its hook thread installs its hooks once and runs a message loop, with no reinstall and no check while it runs (`nvda/source/winInputHook.py`, `hookThreadFunc`). So Verbatim builds no watcher and no reinstall.

## 5. A reader's threads, and its clean shutdown

### 5.1 What judges each thread

No thread of a reader carries a busy stamp, and the answer to `Ping` reports no stall. Each thread is judged by what already exists, or cannot stall on an application by its type:

- **The main thread** runs the reducer and all I/O with Core, so a stalled main thread sends nothing, and Core's liveness rule ends it ([the rewrite's design](../../books/dev/src/reference/adr/0007-the-rewrite.md), "Liveness").
- **The workers**: a request's due, the abandonment at a foreground stop and the abandonment limit, which the answer to `Ping` reports as `Vitals { abandoned }` (`crates/verbatim-protocol/src/peer/batch.rs`).
- **The registration thread** absorbs an application's slow registration by design ([ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md)).
- **The callbacks** hold only APIs that cannot call into an application, by type (Claude, 2026-12-15).
  - **The WinEvent procedure** has this already: its thread holds `Recorded<System>` (`Hooks::start`, `crates/verbatim-live/src/reader/events.rs`), and `System` implements the window, process, clock and win event APIs and neither UI Automation's nor MSAA's.
  - **UI Automation's handlers** hold a `CallbackCalls` (`sink`, the same file; `crates/verbatim-live/src/lib.rs`).
    - **The API.** `UiaCacheApi`, whose one call is `GetCachedPropertyValueEx`, is apart from `UiaApi`. `CallbackApis` is the bound a handler's code takes: `UiaCacheApi`, `WindowsApi`, `ProcessApi` and `ClockApi`. `Apis`, the workers' bound, is `CallbackApis` and the rest, so a rule written over the first runs on both. `stray` and `blocking` are `CallbackApis`', since a handler puts its sender on its way as an `UnopenedElement`, whose drop needs them: they queue the release to the registration thread and wait for nothing. `MayBlock` is `Apis`', so a handler has no proof that opens an element in transit.
    - **The live type.** `CallbackCalls` holds the callback's `Mta` and implements `CallbackApis` and nothing else, its window, process and clock calls being `System`'s. `heard`, `uia_heard` and `property_changed` take its recorded form. Two `compile_fail` doctests pin that it has no `current` and no `walk`.
    - **No client and no lock.** A cached read is a call on the element, which the apartment's proof opens, so a handler needs no UI Automation client.
    - **The runtime id** is read as the cached property 30000, which is in every event's cache request, not with `GetRuntimeId`, which is a call on the live element and can reach the provider ([UI Automation bugs](../../books/dev/src/reference/uia-bugs.md), "UI Automation's copy of an element's runtime id lapses"). The cached read makes no provider call for any kind of event, in the callback or after the copy has lapsed, and gives `GetRuntimeId`'s id (`uia-facts/uia-answers-some-calls-in-the-client/`; the API matrix's `uia::ask_follow::value`). A sender with no runtime id is not heard.
    - **The cached properties.** An event kind's cached set is a list of `CachedId`, whose variants are only the properties a cache answers. `ParentAutomationId`, `Suggestions` and `Value`, which reads a combo box's selected item when it has no `Value` pattern, need calls and have no `CachedId`; the check worker reads the parent's id (`focus_reads`, `crates/verbatim-reader-rules-rewrite/src/event/check.rs`). The reader of an element's values (`crates/verbatim-reader-rules-rewrite/src/values/uia_values.rs`) is `Cached`, the cached conversions over `CallbackApis`, and `Uia`, over `Apis`, those four, the runtime id read live, and the role rule that asks the element's parent (Claude, 2026-12-16).

  A UI Automation handler can then call nothing in an application, and posts to the reducer without blocking. Nor can it wait for a process: no call in its reach takes a timeout, `ProcessApi::has_exited` being a wait of zero inside the live wrapper (Claude, 2026-12-16).

### 5.2 The clean shutdown

It is the path taken when Core's pipe closes, a frame does not decode, a write fails, the reducer ends the reader, or the main thread panics (`Shell::end`, `crates/verbatim-live/src/reader/shell.rs`): no new step; every worker sent its end and joined, abandoned ones included; every registration closed, which waits for running callbacks; the hooks removed; the exit waits cancelled; then `end_without_detach` with the ending's code, which releases nothing the reducer holds. A program stops at its next call boundary, and the MSAA call in flight is cancelled through COM ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md)). Reason: ending at once could kill a UI Automation client mid-call, the leading suspect in the Windows Terminal crash. Core ends a reader that has not exited at the shutdown limit through its job: 1 second, decided by Dickson on 2026-11-06 and built with the product phase's outpost retirement; 21 seconds until then. After Core's death the guardian holds that limit and then ends the generation ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md)).

An MSAA call stuck in an application is cancelled through COM when its worker is abandoned, then again every 50 milliseconds until the worker's thread ends, and at the clean end (section "Decided"). As built (Claude, 2026-12-20), in `crates/verbatim-live/src/reader/worker/cancel.rs` over `verbatim_win32::cancel`:

- Each worker enables cancellation as its platform is made. A cancel is `CoCancelCall` with no timeout, which returns at once, so the main thread never waits on it.
- At an abandonment the main thread drops the lease and cancels at once. The worker's record keeps when it is next due (`Leased::Dropped(Cancelling)`), moved to the ended list when the root ends the worker, since the release of what it holds may be a call too; the record's end drops it.
- The repeat needs no thread of its own: the main thread's wait times out at the earliest cancel due before the root's due, makes the cancels due and waits again, unseen by the root. Which workers are cancelled is read from the table as the wait is made, and every such timeout cancels, but the one due after the worker's thread has ended, which finds it ended and joins it: one wake more per abandonment, since a thread's end wakes nothing.
- A wake that cancels one worker cancels every abandoned worker due within the next 50 milliseconds too, so several workers stuck in calls no cancel ends cost the main thread 20 wakes a second in all, not 20 for each (Claude, 2026-12-20).
- A cancel is made only through the worker's thread handle paired with its id (`verbatim_win32::cancel::CallThread`), so no id outlives its thread's join, after which Windows may give it to another thread.
- At the clean end every worker's lease is dropped before its end is sent, so a program its cancel stops makes no further call; then the main thread cancels each worker whose thread has not ended and waits up to 50 milliseconds on the first, until all have ended.
- A cancel that finds no call (`RPC_E_NO_CONTEXT`), which a worker between calls or inside a window message answers, is harmless, so the race between the check and the cancel needs no order. A cancelled call fails as any failed call (`AppFailure`); its job's answer is dropped, since the worker was abandoned or the reader is ending.
- The 50 milliseconds are NVDA's `RECOVER_ATTEMPT_INTERVAL` (`nvda/source/watchdog.py`). A proxy's first call is two COM calls, `accParent` then the one asked for, and one cancel ends only the first; the second ends at the next cancel (`a_call_the_first_cancel_does_not_end_ends_at_the_next` in `crates/verbatim-api-matrix/src/msaa/facts.rs`).

## 6. Core's shell I/O

- A panic on it is a panic on a thread that does not catch, so the hook runs the crash handshake and Core's release before anything unwinds. A failed wait posts `ToCore::IoFailed`, which fails Core's wait, as built (`crates/verbatim-core-shell/src/shell.rs`, `start_io`).
- It never stops silently: it returns only from a failed wait or Core's end.
- **It carries no busy stamp**. Its turn waits on nothing: it takes a completion, decodes one frame of bounded size, hands it on with a channel send and a post to Core's port, and issues its next read (`crates/verbatim-process/src/link/read_set.rs`, `ReadSet::serve`). A loop in it leaves every reader silent; Core's liveness rule then ends each, logged.
- A Core restart ends its readers: they find their pipes closed and shut down cleanly, and a reader still in a call at the shutdown limit is terminated with the generation's job before the next Core starts ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md)).

## 7. What the types hold

The patterns are this week's (Claude, 2026-12-08): a thread's capability is a `!Send` token, as `MayBlock` and `Mta` are (`crates/verbatim-win32/src/threads.rs`); an obligation is a value consumed by its one discharge, whose drop is the defect or the answer, as `Open` and `Effect::ClosePipe`, `UnopenedElement` and `InFlight` are; a child is held as one `Kept`; the hook's outputs are one concrete type, `KeyPorts`; a lock is a `CheckedLock`; a COM release on a thread that must stay responsive ends a debug build (`verbatim_win32::calls::forbid_com`); and what a thread may call is the trait its platform implements, as `CallbackApis` is for a callback. Types are plain enums and structs, with no generic associated types and no emulated higher-kinded types, and their tests are scripted, never generated.

### 7.1 Lifecycles

- **`panics::Policy`**: `Core`, `Ends`, captured once by the hook `install` sets.
- **The catching mark**: `Catching`, `Outside` and `Inside { edge }`, one thread-local value written only by `catching`.
- **A worker's loop**: two functions in turn, `serve(worker, jobs)`, which returns `JobsEnded::Ended` at its end or `JobsEnded::Panicked(Panicked)`, and `await_end(jobs)` after a panic, which takes only `ToWorker::End`; neither stores the other's state.
- **`Done`**, what a worker tells the root: `Ran(outcome)`, `Unstarted(why)`, `Panicked`.
- **`Retired`**, why a worker is retired: `Panicked`, uncounted, ended with `Effect::End(worker, Outcome::Done)`; `Stuck`, counted, abandoned with `Effect::Abandon`. `Reader::retire(worker, why)` is the one transition for both, in place of the abandoning half of `withdraw`, and acts only on the worker a post holds now.
- **`Item`**, what a reader's threads post its main thread, gains `Panicked(WorkerId)`.
- **`CallbackCalls`**, what a UI Automation callback calls through, implementing `CallbackApis` alone; **`CachedId`**, a property a cache can answer.
- **`Ending`**, why a reader ends, gains `Panicked`.
- **`CoreThread`**: `Waiting`, `Busy { since: NonZeroU64 }`, what a read of `reducer_busy` gives the hook and the guardian, in place of a `u64` whose 0 each reader must know means waiting (`StampReader::read` and `CoreLink::stamp`, `crates/verbatim-process/src/guardian/page.rs`). The page keeps the integer, since shared memory must be valid for any bits and be written in one store (Claude, 2026-12-15).
- **`CoreResponsiveness`**: `Responsive`, `Unresponsive`, an input field of each key, never stored.
- **`HandedToCore`**: `No`, `Yes`, one hook procedure call's local.
- **The hook thread's mark**: `KeyHookThread`, set once at its start.

### 7.2 Order

| Rule | What keeps it |
|---|---|
| A thread that does not catch drops nothing after a panic | the hook ends the process or parks the thread before unwinding; run-time, since the hook is one process-wide function Rust calls, which no type reaches |
| The catching mark is restored after each catch | `catching` is the one writer, and restores it after `catch_unwind` returns; run-time, inside one function |
| A worker answers each job once, and takes no job after a panic | `serve` returns at a panic, and `await_end` has no job path but the defect (typestate by function) |
| A worker is retired once, and ended or abandoned once | `retire` is keyed by the worker and acts only while a post holds it; a worker at no post takes `completed`'s path, which removes it from `abandoned`, so a second answer of it finds neither; run-time, inside one function |
| A panicked reader's reducer is not stepped again | `Shell::end(self)` consumes the shell after `Ending::Panicked` (typestate) |
| Nothing is released on a reader's main thread during an unwind | elements cross it only as `UnopenedElement`, whose drop strays to the registration thread; a raw element is caught by the debug-build abort, run-time, since a drop's thread is not in its type |
| The hook procedure's fallback reads what this call posted | `HandedToCore` is a local of the call (scope) |
| A retired worker's ids are lost before any later batch is routed | `Reader::retire` calls the crew and `lose_worker` together; run-time, inside one function |
| The crash record is claimed once per thread in Core | the hook runs the handshake; after a catch only `core_exit::release` is called, which has none |
| A callback makes no call into an application | a UI Automation callback holds a `CallbackCalls`, which implements only `CallbackApis`, its rule functions are bound by `CallbackApis`, and the WinEvent procedure holds a `System` (a concrete type and a trait bound; the `compile_fail` doctests) |
| No event kind's cache names a calling conversion | the cached set is a list of `CachedId`, which has no variant for one (a type) |

### 7.3 Threads

| Resource | Used on | Blocked on | Dropped on |
|---|---|---|---|
| The keyboard hook's handle | the hook thread, which made it; not `Send` | never | the hook thread, at `WM_QUIT` or a restart, after which nothing is hooked |
| `HookState`, its machine and `KeyPorts` | the hook thread | never | the hook thread |
| `StampReader` of `reducer_busy` | the hook thread | never | the hook thread |
| A crashed child's trace-writing thread, and its view of the ring's section | a `MayBlock` thread Core's shell starts at an exit parsed `ChildEnd::Crashed`; the view is that thread's, unmapped at its drop | its write | itself, at the write's end, after which it posts its end and the shell joins it; at Core's end it dies with Core's process |
| A worker's arena and lent elements | the worker, a `MayBlock` thread | its calls | the worker, after a panic as at its end |
| An `UnopenedElement` unwound on a main thread | none | none | the registration thread, a `MayBlock` thread, through `Platform::stray` |
| A UI Automation callback's `CallbackCalls` | its callback thread | never | its callback thread |
| A `verbatim_uia::Registration`'s waiting close (`close`, `close_key`, `close_every_key`) | a `MayBlock` thread, whose token each asks for, so the compiler refuses it elsewhere; as built (Claude, 2026-12-20) | its running callbacks | the registering thread; a registration's drop queues its close without waiting |

### 7.4 Failures from Windows

| Failure | Parsed into | What it becomes |
|---|---|---|
| A panic's payload | `Panicked { edge, payload }` | written in the panic line; then section 1's rule |
| A native exception in a child | its exception code as the exit code | `ChildEnd::Crashed(code)` in Core |
| `RegisterWindowMessageW`, the hook thread's restart message | `CoreRestart::register`'s `Result`, its number a `NonZeroU32` | the hook is not installed and `InputHook::start` returns the error, as for `SetWindowsHookExW` |
| A replacement worker's thread that cannot start | `Result` | the reader ends `StartFailed`, as built |
| A worker channel closed when the reducer ends a worker | as built, `defect_holding` | the reader ends `Defect`; after this design only a defect can close it, since a panicked worker waits for its end |

### 7.5 One answer path per request

- **A job's request**: answered once, by its outcome, by `Outcome::Ended` at `retire(worker, Panicked)`, by its withdrawal, or by the reader's end (`ReaderEnded`, Core's), never two of them, since the crew takes the job from its post at the first.
- **A worker's end**: the reducer's one `Effect::End` or `Effect::Abandon`, which a panicked worker waits for.
- **A `Ping`**: answered by the root in the step that reads it, as built, with `Vitals { abandoned }`.

## Tables

Each holds only what this design adds or changes; the guardian's tables hold the busy stamp of Core's thread.

### Facts

| Fact | Owner and one writer | Readers |
|---|---|---|
| Whether a thread is catching | that thread, by `catching` | the panic hook on that thread |
| A process's panic policy | its `main`, once, in the hook's capture | the panic hook |
| Core's turn as the hook sees it, `CoreResponsiveness` | no stored fact: read per key from `reducer_busy` | the decision machine, for that key |
| The machine's unsent keys, `keys_down` and modifiers | the hook thread's machine, as built; Core's `Unsent` also holds their transitions to send, as before this design | the hook thread |
| `Vitals { abandoned }` | the reader's reducer, in the `Ping`'s answer | Core's reducer |
| Whether each of Core's ids is backed by a worker, `Ids`' `Backing` | the reader's reducer; `lose_worker` at each retirement | the reducer, routing each batch |
| Whether the thread is the keyboard hook's | the hook thread, once, by `KeyHookThread` | the panic hook on that thread |
| A panicked worker | the worker's `Done::Panicked`, posted as `Item::Panicked`, then `Reader::retire` | the reducer |
| An abandoned worker's next cancel | the reader's main thread, in the worker's record (`Leased::Dropped`, then `Ended::Abandoned`) | the main thread's wait |
| A worker's thread id | the worker's thread, fixed; read from its `JoinHandle` as it starts | the main thread's cancels |
| Cancellation enabled | the worker, once as its platform is made | COM |

### Decisions made outside Core's running job

| Decision | Decider | Facts | Seen in order? |
|---|---|---|---|
| Pass a key while Core is stale | the hook | `reducer_busy`, the performance counter, the machine's unsent keys | yes: one load per key, and the unsent keys are its own |
| A job panicked, answered `Ended`; a worker retired | the reader's reducer | the worker's `Done::Panicked` or Core's `Cancel(ForegroundStop)`, and the crew's post | yes |
| End the reader at a panic | the panic hook or the main thread's catch | the thread's catching mark, the process's policy | yes: both the thread's own |
| Cancel a worker's call | the reader's main thread, at an abandonment, at a due cancel and at the clean end | whether the worker is abandoned, from its record, and whether its thread has ended | no: the thread can end or leave its call between the check and the cancel, which then finds no call and does nothing |

### Mechanisms added to save calls, wake-ups or time

| Mechanism | Measurement |
|---|---|
| The hook's bypass reading one stamp per key | ruled (Claude, 2026-12-04, on the guardian's stamp); measured with the guardian's stamp stores |
| Cancellation enabled on every worker, for the cancels at an abandonment and the clean end | its cost per MSAA call through a proxy and per UI Automation read, `enabling_cancellation_costs_each_call_little` and `enabling_cancellation_costs_each_ui_automation_read_little` in `crates/verbatim-api-matrix/src/msaa/facts.rs`, in a release build |
| One wake cancels every abandoned worker due within 50 milliseconds | the main thread's cancel wakes with several stuck workers, `many_stuck_workers_share_the_main_threads_cancel_wakes` in `crates/verbatim-live/src/reader/worker/cancel.rs` |

### Lifetimes

| Resource | Owner | Ends |
|---|---|---|
| The panic hook | the process | with the process |
| The keyboard hook | the hook thread | at `WM_QUIT`, at a restart (unhooked first) |
| A crashed child's trace-writing thread | Core's shell, which keeps its `JoinHandle` in its resource table | at its write's end, joined by the shell; at Core's end, with Core's process |
| A panicked worker's thread | the reader's shell table | at the reducer's `Effect::End`, then joined |
| A replacement worker | its slot in the crew | as any worker |
| A reader after a main-thread panic | Core's job | at its clean end, or at the shutdown limit |

### Test tools

- **Scripted unit tests** over the pure parts, with exact postconditions after each step: `CoreResponsiveness` with and without a line; `retire` for a running, a withdrawn and an abandoned worker's job, `Panicked` and `Stuck`, with the abandonment count after each; `retire(W, Stuck)` then `Done::Panicked` from W, the replacement and its job untouched, and the reverse order, the request answered once. They cannot produce a hook's removal or a real panic's unwind across a COM call.
- **Compile tests**: `compile_fail` doctests of `current` and of `walk` on a `CallbackCalls`.
- **Integration tests** over real threads and processes: the cached runtime id read through a `CallbackCalls`, with mockapp's provider calls counted at none; a reader shell whose test root panics while an `UnopenedElement` is in flight, exiting `Panicked` after its registration thread releases the element; a worker whose job panics, answered `Ended`, ended and replaced; a child that faults on purpose, its exit code the exception's; a panic in the hook procedure passing or swallowing as `HandedToCore` says. A test root's panic is a step a recording does not show; it stands for a defect, which no recording can show either.
- **End-to-end**: `verbatim_menu_exit`, whose Down Arrow in Core's own popup menu the hook must decide; the Alt menu scenario, which opens and closes Notepad's menu with Alt and holds Alt for autorepeat, asserting the exact speech and the menu's state; the guardian's fault scenarios for Core.

## Costs

- **Event path**: `catch_unwind` at each caught edge, free when nothing panics. No lock, call, store or wake-up.
- **Key path**: one load in the hook per transition, and no timer.
- **Speech path and idle**: none, but for abandoned workers stuck in calls no cancel ends, for which the reader's main thread wakes every 50 milliseconds, however many there are, to cancel them until their threads end.
- **MSAA calls**: enabling cancellation adds about a fifth to each call through a proxy into an application, 18 to 26 microseconds on a call of about 100 in a release build (`enabling_cancellation_costs_each_call_little` in `crates/verbatim-api-matrix/src/msaa/facts.rs`).
- **UI Automation reads**: enabling cancellation costs nothing measurable, a read of an element's name taking 85 to 92 microseconds without it and 88 to 90 with it, medians of three release runs (`enabling_cancellation_costs_each_ui_automation_read_little`, beside it) (Claude, 2026-12-20).
- **Size**: no NVDA counterpart is ported; NVDA's `winInputHook.py` (161 lines) has no reinstall and checks only the unhook's result.

With no count, measured on `fast_keys_in_notepad` in a debug build, three traced runs each way (Claude, 2026-12-20): the hook thread's wake-ups went from a median of 130 to 92 per run, and its processor time from 5.8 to 4.6 ms. A fourth run replaced the first, which compiled the scenario's test inside its trace window, took 19 seconds against 7, and caught 7 of the hook's wake-ups.

## Limitations

- Keys passed under bypass reach the application ahead of a held key still waiting, with no echo or caret speech, which can change the text typed: a key can pass ahead of a deferred modifier, so Shift deferred behind a held key, then `x` typed while Core's thread is stale, gives `x` where the user typed `X`. An Alt release with no entry of its own among the unsent keys can pass ahead of its gesture's queued mask when Core passes the limit while Alt is held, so the application sees Alt alone and activates its menu bar. Both are accepted and logged rather than given ordering machinery, since each needs a stall of over a second in the middle of a chord (Claude, 2026-12-20).
- After a panic on the hook thread, keys typed before Core's end reach the application ahead of Core's unsent keys, which go only after the crash handshake, up to 2 seconds later, so text can be reordered, as at a dead Core's end ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md), "Limits"); accepted, since it needs a panic in the hook while a key is held (Claude, 2026-12-20).
- A legitimate turn over 1 second, such as a terminal flood's diff not yet measured, passes keys ahead of a held key and, past four of the guardian's reads, restarts Core; until terminal floods are measured, the overrun's warning is the only sign.
- A removal of the keyboard hook by Windows is not detected: every gesture stops until Verbatim restarts, as in NVDA, and nothing is logged, reinstalled or spoken (section 4). Revisited once real use shows removals.
- While another process's hook installed after Verbatim's is stuck, each key transition waits about 300 milliseconds on it and Verbatim's hook never sees it, as in NVDA (section 4).
- A loop inside Core's shell I/O thread's turn is not detected as a hang: Core stays up and mute, with every reader ended by liveness and logged.
- A panic a reader's worker or callback absorbs drops the request or event it was handling and whatever it would have spoken; a dropped focus event leaves the old focus until the next one. A panic that recurs on every job of an application starts a new worker for each.
- A panic on a reader's WinEvent loop or exit-wait callback ends the reader at once, possibly with a worker inside an application's call.
- A worker stuck in a call no cancel ends, a UI Automation call or a window message such as `WM_GETOBJECT`, keeps its thread as before, and while it is abandoned the reader's main thread wakes every 50 milliseconds to cancel it, one wake for all such workers, as NVDA's watchdog cancels while its core is frozen. A cancelled call still runs in the application once its thread is free; only its answer is discarded.
- A panic on the speech reducer or the audio thread costs a Core restart, about a second of silence, and their faults, WASAPI's and an audio driver's included, land in Core's process. An audio thread stuck in a driver is not judged; the guardian's design measures how often it happens.
- A guardian defect ends Verbatim with nothing to restart it, and its job's close kills Core and the readers at once, a reader possibly mid-call, without the shutdown limit (section 1.1).
- A double panic or a fast-fail skips every handler; the guardian's inherited error mode keeps Windows Error Reporting's dialog away ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md)).
- Core loads third-party native code through its GUI thread and its message-pumping threads (section 2).
- An injected fault that reaches Core after a `Quit` on another connection has been taken turns the quit into a restart (section 1.7); accepted, since only a test sends faults (Claude, 2026-12-20).

## Decided

- Verbatim's processes take a mandatory label with no read, write or execute up at their own level: the guardian labels itself at its start, and Core and the readers are labelled as they are created, so a Low-integrity process cannot terminate, wait on or query them (2026-12-20). Built in `verbatim_win32::integrity::ProcessLabel`, given to every child Verbatim starts through `CreateProcess`'s security attributes, and shown by `a_low_integrity_process_is_refused_verbatims_pipes_and_processes` in `crates/verbatim-guardian/tests/guardian/low.rs`.
- No hook watcher and no reinstall after a removal (2026-12-15). A removed hook is a documented limit for now, not detected, since no check that tells a removal was found (section 4) (2026-12-20).
- No containment scan of the caught edges: the tests that panic at each kind of edge are kept (2026-12-20).
- An MSAA call stuck in an application is cancelled through COM at once when its worker is abandoned, then every 50 milliseconds until the worker's thread ends, and at a reader's clean end (2026-12-20).
- No thread of a reader carries a busy stamp and the answer to `Ping` carries no stall report: a callback cannot call into an application by the type it calls through (section 5.1). This reverses the ruling of 2026-12-04 that the answer carries a stall report.
- Core's shell I/O thread carries no busy stamp.
- `InjectFault` goes in the control protocol, one request with six faults, refused with an error by a release build and with no reply in a debug build: control protocol version 9 (2026-12-15, its shape 2026-12-20). Faults armed at a process's start stay in `VERBATIM_TEST_FAULT`, read only in debug builds (2026-12-20). The hook's fault is answered `Frame::Error` when its key's `SendInput` is refused and when Core has no hook (2026-12-20).
- A panicked worker is retired by the crew's one transition with abandonment, `Retired::Panicked` uncounted and `Retired::Stuck` counted.
- No dump of a crashed reader or host in the skeleton: the exit code and the trace window are kept, and a dump from outside, by Core's shell, is added when a crash cannot be read from its trace.
- A crashed child's trace window is written by a short-lived `MayBlock` thread that Core's shell starts at an exit parsed `ChildEnd::Crashed`, holding a view of the ring's section until it has written.
- A panic on a reader's registration thread is caught per item on that thread, and the main thread runs the clean shutdown without closing the registrations, so workers finish their calls.
- The hook's bypass is always on, since a key held for good is worse than one reordered; the guardian's judgement of the Core activity limit is on in normal use too (2026-12-20), revisited once terminal floods can be measured.
- A panicked job, in a reader's worker, is answered plain `Ended`, with no reason, and the panic is written to the reader's log as a defect.
- Recorded as Claude's (2026-12-08), for Dickson to reverse: one `catching` and one panic hook per process in place of a spawner and an edge guard, the hook ending or restarting before any unwind on a thread that does not catch; the hook procedure's fallback read from a per-call `HandedToCore`; `CoreResponsiveness` in place of a bypass flag; `CallbackCalls` with `CallbackApis` and `CachedId`, the runtime id read from the cache, and `ParentAutomationId` left to the check worker; `retire` keyed by the worker on `Reader`; the types of section 7.
