# Containment

The design for containment, in [the skeleton phase](../roadmap/skeleton.md), over the rewrite's process roots ([the rewrite's design](rewrite/design.md), "Records, per process" and "Reader reducers and workers"). It decides what a panic or a native crash does in each process and on each thread, how the keyboard hook keeps keys flowing while Core's thread is stuck and comes back after Windows removes it, and how a reader's stalled thread is found. Restarting Core, Core's one panic path, the busy stamps, the Core page and the processes of a generation are [the guardian](guardian.md)'s, which this design builds on. Decided with Dickson on 2026-11-05, after an adversarial review.

Terms used here, besides the rewrite's design's "Terms" (root reducer, worker, worker generation) and the guardian's (Core page, busy stamp, turn, generation):

- **Containment**: catching a panic at the edge of a thread or a callback, so that one fault ends no more than it must.
- **Edge**: a function that the operating system, COM, UI Automation or a thread's start calls into Rust: an `extern "system"` or `extern "C"` function defined in Rust, a COM `_Impl` method, or a thread's body.
- **Catching thread**: a thread while it runs inside `panics::catching` (section 1.2), where a panic unwinds to that call.
- **Core's thread**: the thread that runs `Reducer::step` ([the guardian](guardian.md), "Terms"). It is **stale** while `reducer_busy` is nonzero and older than Core's step limit, 1 second ([the guardian](guardian.md), section 6).
- **Reader**: the listener or an outpost, the processes that hold connections to applications.
- **Main thread**: a reader's thread that runs its root and does all its I/O with Core: it reads Core's command pipe and writes its message pipe on one completion port (`crates/verbatim-reader-windows/src/shell.rs`). A reader has no other pipe thread.
- **Core's shell I/O**: the one thread of Core's that reads every child's pipe; Core's thread writes them, so they go out in the order of its effects (`crates/verbatim-core-shell/src/shell.rs`; Dickson, 2026-12-08).

## The problem

- A panic in a reader's worker, or on its main thread, ends the reader at once in its panic hook, `ReaderEnd::Panicked`, while its other workers may be inside an application's call (`crates/verbatim-reader-windows/src/shell.rs`, `install_panic_hook`); Core's own hook does the same for Core (`crates/verbatim-core-shell/src/main.rs`).
- The listener's WinEvent procedure (`crates/verbatim-ia2/src/hook.rs`, `win_event_proc`) and the keyboard hook procedure (`crates/verbatim-input-windows/src/hook.rs`, `keyboard_hook`) catch nothing; only UI Automation's handlers do (`crates/verbatim-uia/src/com.rs`, `guarded`).
- Windows removes a low-level keyboard hook that times out and tells nobody, and nothing detects it.
- Nothing finds a reader thread that has stalled while the reader's main thread still answers.
- A native crash in a child ends it with no record but its exit code.

## 1. The panic policy

### 1.1 The rules

- **In Core, a panic anywhere ends Core, and the guardian restarts it** (Dickson). Reason: every thread of Core shares facts with the others, so none can be trusted after one has unwound part-way. The path is [the guardian](guardian.md)'s section 2.
- **In a reader, a panic ends only what it must** (Dickson). A worker's panic in a job answers that job's request and replaces that worker; a callback's panic drops its event; a panic on the main thread starts the reader's clean shutdown (section 5); a panic anywhere else ends the reader at once. Reason: a reader serves one application or the desktop's focus, and ending it costs every reading it would do until its replacement is ready.
- **In a process that holds no connection to an application** (the extension and synthesizer hosts), a worker's panic in a job answers that job, and a panic anywhere else ends the process at once with `ReaderEnd::Panicked`'s code (Claude, 2026-12-04). Reason: none of its threads is inside a UI Automation call, so ending at once risks no application.
- **In the guardian**, each pass of its loop is caught, and a caught panic is logged and the loop goes on ([the guardian](guardian.md), section 13.5).
- Panics unwind, the default `panic = "unwind"`, since aborting would make catching impossible.
- **A panicked job is answered plain `Outcome::Ended`**, with no reason, and the panic is written to the reader's log as a defect (Dickson, 2026-12-07). `Outcome::Ended` is the answer already made for a follow that ended (`crates/verbatim-model/src/peer/message.rs`).

### 1.2 Mechanisms

- **One catch, one hook.** `verbatim_process::panics::catching(edge, body)` runs `body` under `catch_unwind` and returns `Result<T, Panicked>`, where `Panicked` carries the payload and the edge's name. While `body` runs, a thread-local mark says the thread is catching; `catching` sets it and restores its previous value when `catch_unwind` returns, on both paths. `panics::install(policy)`, the first call of each `main`, sets the one panic hook, which captures its process's `Policy` and on a panic:
  - logs the payload, the location and the thread's name on the defect target, taking no lock but the log's;
  - in a debug build, aborts the process at once when the payload is a failed lock check, `LockHeldAcrossCall`, on every thread, catching or not, as `verbatim_uia::com::guarded` does today through `abort_if_lock_check`, since "a program answered as panicked could still pass a scenario" (`crates/verbatim-win32/src/held_locks.rs`);
  - on a catching thread, returns, so the panic unwinds to its `catching`; in Core it first runs the guardian's crash handshake, on every thread but the keyboard hook thread ([the guardian](guardian.md), section 9). After that catch, a Core thread other than Core's own calls `core_exit::release`, which posts `ReleaseHeldKeys` and parks with no second handshake, so the crash record is claimed once;
  - on any other thread, carries out its process's policy at once, never returning, so nothing unwinds: `Policy::Core` runs the guardian's `core_exit::restart` (the crash handshake, then `core_exit::release`; [the guardian](guardian.md), section 2.2), and `Policy::Ends` ends the process with `end_without_detach(ReaderEnd::Panicked.code())`.

  Reason: the hook is the one place every panic passes through before it unwinds, so a thread that does not catch is ended before any of its values is dropped on a thread whose rule forbids it, and no edge unwinds into a caller that is not Rust's, which aborts. It replaces the two hooks keyed on thread names, `verbatim-…` and `main`, in `crates/verbatim-core-shell/src/main.rs` and `crates/verbatim-reader-windows/src/shell.rs` (Claude, 2026-12-08).
- **What catches**, and nothing else:
  - in Core: `serve_to_end` around `serve` ([the guardian](guardian.md), section 2.2), the keyboard hook's procedure and its message loop (section 3.3), and the GUI's edges (section 2);
  - in a reader: the main thread around each turn (section 1.3), each worker around each job, UI Automation's handlers per event (`verbatim_uia::com::guarded` becomes a call to `catching`), and the WinEvent procedure per event;
  - in a host: each worker around each job;
  - in the guardian: each pass of its loop.
- **On the keyboard hook thread the panic hook captures no backtrace and runs no handshake**, on any of its edges, the procedure's and the loop's, since either would hold every key system-wide while the hook is installed. The thread is known by a thread-local mark set once at the thread's start by the `KeyHookThread` token, which only `hook_thread` makes and which is not `Send`; a run-time read, since the panic hook is one process-wide function. The thread's handshake runs later, from `core_exit::restart` once it has unhooked (section 3.3).
- **Locks** are `CheckedLock` (`crates/verbatim-win32/src/held_locks.rs`), which takes a poisoned lock as it is, so a caught panic poisons nothing for the next taker. A root holds no lock: the shared-state ratchet keeps the logic crates and Core at zero.
- **Arithmetic that could panic** is refused by Clippy's `arithmetic_side_effects`, denied in every shipped crate (`Cargo.toml`, `[workspace.lints.clippy]`; [lints and unsafe](lints-and-unsafe.md), section 2).
- **A native exception** in a child is handled by an unhandled-exception filter, which "supersede[s] the top-level exception handler of each thread of a process" and "is executed in the context of the thread that caused the fault" ([`SetUnhandledExceptionFilter`](https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-setunhandledexceptionfilter)). It ends the process with `TerminateProcess` and the exception's own code, so Core's shell parses the exit as `ChildEnd::Crashed` (section 1.6). Whether a dump is written first, and by which process, is open (section "Open"). Windows Error Reporting never runs for any child, since each inherits the guardian's `SEM_NOGPFAULTERRORBOX` ([the guardian](guardian.md), section 1): "The default behavior is for the new process to inherit the error mode of the caller" unless `CREATE_DEFAULT_ERROR_MODE` is given ([Process Creation Flags](https://learn.microsoft.com/en-us/windows/win32/procthread/process-creation-flags)), which no launch in `crates/verbatim-process` gives. A child's trace ring is in a section its parent created ([the rewrite's design](rewrite/design.md), "The trace"), so its trace outlives it with no hand-off.

### 1.3 What each thread of a reader does on a panic

- **The main thread**: `Shell::serve` runs each turn under `catching`; a panic becomes `Ending::Panicked`, and the same thread runs the clean shutdown (section 5) with `ReaderEnd::Panicked`. The root is not stepped again, since its records are the process's state and none can be trusted after an unwind. What the unwind drops holds an element only as an `UnopenedElement`, whose drop hands it to the registration thread's release (`Platform::stray`, `crates/verbatim-reader-windows/src/platform.rs`), so nothing is released on the main thread; an element held any other way would be released there, which a debug build ends at once (`verbatim_win32::calls::forbid_com`), a defect.
- **Workers**: the worker's loop runs each job under `catching`. A panic in a job makes the worker answer `Done::Panicked`, its one word for that job, and then take nothing but its end: a job sent after it is let go on the worker, a defect. The root's crew answers the job's request `Outcome::Ended`, or nothing for a job no request awaits, and replaces the panicked worker at its slot as an abandonment does, but uncounted, ending it with `Effect::End`; and the root marks every id the worker kept lost, `Ids::lose_worker`, as `Reader::cancel` does at an abandonment, so a later batch naming one is answered unreachable rather than sent to the new worker, whose arena has none of them (Claude, 2026-12-08). The worker then drops its arena on its own thread, which `MayBlock::spawn` started, leaves the apartment and ends. The lent `UnopenedElement`s the unwind dropped have already strayed to the registration thread, each logged as a defect (`Platform::stray`). Reason: unwinding a job may leave the arena's ids half-made, and a new worker at the slot starts with none, as after an abandonment; and a worker that ended by itself would leave the root's `Effect::End` with no channel, which the shell takes for a defect. A Rust panic is raised between calls, never inside a COM call, so the UI Automation client holds no state for one call. A panicked worker is never counted as abandoned, so a panic cannot bring a reader to the abandonment limit. A worker that cannot join UI Automation says so as its first word, and the shell ends the reader with `StartFailed` ([the protocol's design](protocol.md), change 6), as built.
- **Callbacks**: UI Automation's handlers and the listener's WinEvent procedure, each per event under `catching`; the event is dropped. A callback keeps no record and makes no call into an application (`crates/verbatim-reader-windows/src/events.rs`, `heard_uia`), so nothing is left half-changed.
- **The registration thread** (`verbatim-uia-registrations`), **the WinEvent thread's loop outside its procedure** (`verbatim-event`), and **thread-pool exit-wait callbacks**, which only post an exit to the main thread ([the protocol's design](protocol.md), change 17): not catching, so a panic ends the process at once with `Panicked` in the hook ([the protocol's design](protocol.md), change 10). Reason: the registrations, the event source and an exit's one report cannot be trusted after an unwind, and the process's end tells Core.

A reader's exit code is its one end report, a `ReaderEnd` ([the protocol's design](protocol.md), change 6).

### 1.4 Startup and exit

- **No synthesizer at startup** is the speech root's (section 1.5).
- **wxWidgets fails to initialize: Verbatim fails to start** (Dickson). Core logs the error and exits with `CoreEnd::StartFailed` ([the guardian](guardian.md), section 8), which the guardian takes as a failure to start, with no restart, since a toolkit that cannot start will not start on a retry.
- **No `process::exit` outside the exit paths**: Clippy's `exit` lint is denied, and every exit of Core goes through the guardian's `end` or `core_exit`, every exit of a reader through `end_without_detach`.
- **Loading the settings never panics** (Dickson), since the saved settings are read on every start, the guardian's last restart included. As built, a file that cannot be read gives the defaults with its error logged (`crates/verbatim-core-shell/src/main.rs`, `read_settings`); a value a consumer cannot use is clamped or refused with a warning by that consumer, which is the configurability phase's.

### 1.5 Speech, and the processes that hold no connection to an application

- **The speech root**, a root on its own thread in Core's process with its own audio thread ([the protocol's design](protocol.md), change 11): a panic on either is a panic in Core, which restarts Core. Its start tries the configured synthesizer, then eSpeak NG, then OneCore, each attempt bounded, through `Synth::Starting { trying, left }` ([the state plan](../porting/state.md), "The speech root"). Only at `Synth::Failed` does it post Core, which exits with `CoreEnd::NoSpeech`. A press's cancel of speech goes from the hook straight to the speech queue's port (`KeyPorts`, `crates/verbatim-input-windows/src/ports.rs`), not through the reducer's `StopAllSpeech`, so it works while Core's thread is stale (section 3).
- **A synthesizer host**, launched by Core's shell for the speech root: a panic in one utterance is caught around it, that `Speak` request is answered `Outcome::Ended`, and the host goes on with the next. Any other panic, or a native crash in an engine, ends the host; the speech root sees its end, and its `Synth` record judges it as a failed driver. The host's backoff and its fallback to another synthesizer are the extensions phase's.
- **An extension host**: a panic in a lane's job ends that lane's instance as a trap does, `Ended(Trapped)`, which the extension breaker counts, because a store unwound in the middle of a call cannot be trusted ([the extensions design](rewrite/extensions-design.md)). Any other panic ends the host, whose end takes the extensions design's path for a host's end.

### 1.6 What a child's end causes

- **A reader's end** closes its pipe to Core, and Core's reducer ends the reader's generation at that end of file, after every message the reader wrote before it; its exit code, read by Core's shell on the process handle it holds and parsed once into `ChildEnd` (`ChildEnd::parse`, `crates/verbatim-core-shell/src/shell.rs`, `exit_input`), says why, and the reducer's records decide its replacement as for any end ([the protocol's design](protocol.md), changes 1 and 6). Core ends a reader that has not exited at the shutdown limit through its job (`Effect::EndChild`).
- **A host's end** is its asker's to judge: Core's for an extension host, the speech root's for a synthesizer host.

## 2. The GUI thread

The GUI stays a thread in Core (Dickson). These rules hold for it when it joins the rewrite:

- **wx is touched only on its own thread**, because wx is not thread-safe.
- **No synchronous wait across threads**, in either direction; hand-offs are posted, bounded or coalesced. Reason: a thread waiting on the GUI waits on the user.
- **A real message loop**, never a hand-rolled yield, because input methods need one and a re-entered loop runs callbacks inside callbacks.
- **No network or file work on the GUI thread**, as NVDA's own fix of its freeze on a poor connection moved it off (NVDA's `changes.md`, #17036).
- **A modal returns its result, and its action runs afterwards**, never from inside the modal, as NVDA's dialogs now return a callback run on their result (NVDA's `changes.md`, #17582).
- **No new modal once shutdown starts; Core's shutdown ends open dialogs, then waits for the GUI thread only within a bound**, so an open dialog cannot hold Verbatim's exit.
- **Panel rebuilds are debounced**, because a rebuild's own value-change events flood the outpost reading Verbatim's GUI.
- **The GUI's edges catch**: each method Rust exposes to C++ runs under `catching`, after whose catch the hook has run the handshake, so the GUI thread calls `core_exit::release`; `wxApp::OnExceptionInMainLoop`, which no Rust panic reaches, logs and calls `core_exit::restart`; and every function C++ exports to Rust returns `Result`, so a C++ exception, including one in a modal dialog's or a popup menu's nested loop, reaches the restart path instead of `std::terminate`, which would skip the key line. A unit test throws in each of those places.

Out of scope for now: the GUI stays in Core rather than a process of its own, and file pickers stay the standard dialog in Core. So Core loads the shell extensions a file dialog brings, the input methods of its text fields and other programs' global hook DLLs, as the architecture's section 12 records.

## 3. The hook passes keys while Core's thread is stale

### 3.1 The rule

The hook thread reads `reducer_busy` through a `StampReader` given to `InputHook::start` beside its `KeyPorts` ([the guardian](guardian.md), section 13.3), one relaxed load, and the performance counter. Each key's `KeyInput` carries `core: CoreTurn`, `Fresh` or `Stale`, read for that key and never stored (Claude, 2026-12-08). While `Stale` (decided: 1 second, the guardian's step limit):

- **A key with nothing in the machine's line passes**, the gesture map unread, and a release passes when its press passed.
- **A key with an entry in the line is still deferred and reported**, behind the keys already waiting. Reason: a deferred press followed by a release that passed would later send the press with nothing to release it, leaving the key down system-wide.
- **Everything else continues**: modifier tracking, `keys_down`, the double-tap state, key numbering, and the press's cancel of speech, which `KeyPorts` posts to the speech queue's port ([`docs/nvda/input.md`](../nvda/input.md), "What a key press does to speech").
- **No other report is posted**, apart from the harness's `Handled` marks, because a gesture or caret report handled late would act on a key that already reached the application.

Bypass ends on the first key after the stamp is fresh. After a sleep the age is huge for one key at most, since a turn's end sets the stamp to 0. Bypass adds no stored state.

One limit value judges Core's thread, the step limit written once in [the guardian](guardian.md), section 6, and read by the hook and the guardian from the one stamp (Claude, 2026-12-04); the guardian alone decides a restart. The bypass is on whether or not the guardian's step-limit judgement is, which stays off in normal use until the longest legitimate turns are measured under the limit ([the guardian](guardian.md), section 6). Reason: with no bypass, a stuck Core's thread leaves every key behind a held one, and every bound gesture, waiting for good. The two read the stamp on two clocks: the hook compares the stamp, a `QueryPerformanceCounter` value, with the counter now, so it judges from the turn's start; the guardian times a stamp from when it first reads it on `QueryUnbiasedInterruptTime`, which leaves out sleep, so it judges up to one step limit later and never across a sleep. A legitimate turn, a terminal flood's diff among them, is held under the limit; one measured over it is reported as a budget overrun rather than given a longer limit (Dickson, 2026-12-04). Whether the bypass should follow the judgement's switch is open (section "Open").

### 3.2 Why the hook must never wait

The hook procedure "is called in the context of the thread that installed it", by "sending a message to the thread that installed the hook", so that thread "must have a message loop"; "If the hook procedure times out, the system passes the message to the next hook. However, on Windows 7 and later, the hook is silently removed without being called. There is no way for the application to know whether the hook is removed"; and from Windows 10 version 1709 "The maximum timeout value the system allows is 1000 milliseconds" ([`LowLevelKeyboardProc`](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc)). So the hook thread makes no call that waits on another thread or process (`crates/verbatim-input-windows/src/lib.rs`, "The never-block constraint", checked by `xtask/src/ownership.rs`'s hook rule), and its typed-key translation asks the text services' profile manager, an in-process object of the hook thread's own apartment, directly on that thread.

### 3.3 A panic on the hook thread

The procedure catches as [the guardian](guardian.md), section 2.2, describes: it returns at once, swallowing the key if this transition already posted a `Held` or `Deferred` report, since Core would send that key again from its line, and otherwise passing it. Which it did is one value of the call, `Posted`, `Nothing` or `Line`, a local the procedure passes by `&mut` to the code that posts and reads after `catching` returns (Claude, 2026-12-08). Reason: a field of `HookState` would outlive the call and need resetting at each one; a local cannot be read stale. On the catch it takes `HookState` out of `HOOK_STATE` and forgets it (`std::mem::forget`), since its machine unwound part-way and a drop could run code the unwind left half-done; the process ends with the restart. Keys that Windows sends the procedure before the loop takes the next posted message then pass through the procedure's existing arm for a thread with no state (`crates/verbatim-input-windows/src/hook.rs`, `keyboard_hook`), deciding nothing. Reports `KeyPorts` kept after a refused post are lost with it, as is Core's line at a restart. It then posts `WM_CORE_RESTART` to its own thread, whose loop, itself under `catching`, unhooks and only then calls `core_exit::restart`; a panic in the loop takes the same path. Reason: a thread parked with its hook installed would hold every key until Windows removed the hook.

## 4. The hook watcher

The witness detects that Windows has removed the hook from raw input, with no periodic probe, because a probe wakes Verbatim when idle and its injected keys reach applications. Microsoft's page itself names raw input as the better monitor ([`LowLevelKeyboardProc`](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc), "it should monitor raw input instead"). NVDA reinstalls no hook (`nvda/source/winInputHook.py`), so this is beyond NVDA.

### 4.1 Where it runs

The witness is a Core thread, `verbatim-hook-witness` (Dickson), not catching. It owns a message-only window and, on it:

- a keyboard raw-input registration with `RIDEV_INPUTSINK`, which "enables the caller to receive the input even when the caller is not in the foreground. Note that hwndTarget must be specified", and without `RIDEV_NOLEGACY`, which would stop the legacy keyboard messages ([`RAWINPUTDEVICE`](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-rawinputdevice)). "Only one window per raw input device class may be registered to receive raw input within a process" ([`RegisterRawInputDevices`](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerrawinputdevices)), so no other part of Core registers for the keyboard. Microsoft's pages do not say whether a message-only window receives `WM_INPUT`, so the build's first test is that it does;
- `WTSRegisterSessionNotification` with `NOTIFY_FOR_THIS_SESSION`, whose `WM_WTSSESSION_CHANGE` tells lock and unlock. Called "before the dependent services of Remote Desktop Services have started, an `RPC_S_INVALID_BINDING` error code may be returned", and "When the `Global\TermSrvReadyEvent` global event is set" it succeeds ([`WTSRegisterSessionNotification`](https://learn.microsoft.com/en-us/windows/win32/api/wtsapi32/nf-wtsapi32-wtsregistersessionnotification)); so at that error the witness waits on that event in its own wait and registers then;
- `RegisterSuspendResumeNotification` with `DEVICE_NOTIFY_WINDOW_HANDLE` ([`RegisterSuspendResumeNotification`](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registersuspendresumenotification));
- an out-of-context `EVENT_SYSTEM_DESKTOPSWITCH` hook, "The active desktop has been switched" ([Event Constants](https://learn.microsoft.com/en-us/windows/win32/winauto/event-constants)).

The hook thread takes two posted messages besides `WM_QUIT`: `WM_CORE_RESTART`, its own (section 3.3), and the witness's `WM_REINSTALL`, carrying the raw key's counter value in `LPARAM`. It answers each `WM_REINSTALL` with one `WM_HOOK_DONE` posted to the witness, carrying the answer's kind in `WPARAM` and, for a failure, the Win32 error code, a `u32`, in `LPARAM`, which the witness parses into `Reinstalled`; no pointer travels in a message, because the hook procedure runs on the thread that installed it, where its machine lives. The witness posts a reinstall's count to Core's inbox as a shell item, never an input of the reducer, so Core's shell holds the count `hook_reinstalls` that the developer endpoint's status reads.

### 4.2 The evidence

The hook procedure stores the performance counter in `hook_called` as it is entered, a single-writer stamp the witness reads. On a keyboard `WM_INPUT` while the witness is `Listening` with no check armed, it records the raw key's counter value and the window in front, and sets a one-shot 1-second timer. When the timer fires, it is evidence only if:

- `hook_called` is older than 500 ms before the raw key, a span covering either order of delivery;
- the window recorded is not in a process of higher integrity than Core's, nor one whose integrity cannot be read, nor absent. Reason: Microsoft's pages do not say whether the hook or raw input sees keys sent to a higher-integrity window, and a difference would be false evidence; the build measures both (Claude, 2026-12-08). Dropped when Core gains UIAccess;
- no session, power or desktop event fell inside the check.

Keys Verbatim injects reach the hook, as "input ... injected" ([`LowLevelKeyboardProc`](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc)); whether they reach raw input is measured, and the rule holds either way, since an injected key the hook sees stamps `hook_called`.

### 4.3 Reinstalling

On evidence, outside the cooldown, the witness posts `WM_REINSTALL` if none is pending; evidence while one is pending is dropped, since the hook thread checks `hook_called` itself and a removal that outlasts the reinstall is found again at the next key (Claude, 2026-12-08). The hook thread decides, since it alone writes `hook_called` and so reads it in order: if `hook_called` is newer than 500 ms before the raw key, it answers `Alive`. Otherwise it unhooks the old handle, then installs anew, so two hooks are never in the chain at once and no key is seen twice, resynchronizes (section 4.5) and answers.

- **Success** is logged at warning level, with no sound, and counted.
- **A failed `SetWindowsHookExW`** leaves no hook, so the witness calls `core_exit::restart` with `CoreEnd::Defect`, the handshake's snapshot taken as for any end of Core; the restart breaker bounds a loop ([the guardian](guardian.md), section 8).
- **The cooldown**, 30 seconds, bounds a loop with another program's hook that swallows keys raw input still sees.

### 4.4 Session, power and desktop events

Suspend, lock, and a switch to another desktop drop an armed check and start a quiet period, ending 2 seconds after the matching resume, unlock or switch back, because a raw key queued across a suspend cannot be compared with `hook_called` (whether the performance counter runs through sleep is measured). None of them reinstalls the hook without evidence, so a removal across a suspend is found by the first key after the quiet period (Claude, 2026-12-08). The keys and modifiers released on the secure desktop are not the witness's: Core's view tells the hook each desktop switch, and the hook's machine forgets every key down and its line at it (`DecisionMachine::desktop_switched`), as built.

### 4.5 Resynchronizing with the keyboard at a reinstall

`DecisionMachine::resync(down_now)` is pure: a key with an entry in the line is kept as it is, since Core still holds its transition and will send it; for each such key whose press waits and that the keyboard reports up, a release is deferred behind it, so Core sends press and release in order; every other key not down now leaves `keys_down` and `held_modifiers`; modifiers down now are added as having reached the application; the lone-modifier tap goes idle. Reason: a modifier wrongly left down makes every later key a chord; and the line is Core's, so a reinstall, unlike a desktop switch, at which Core drops its line, clears no entry of it (Claude, 2026-12-08). It differs from `desktop_switched` by that one fact, who still holds the line.

`down_now` is read with `GetAsyncKeyState` after the reinstall, outside the hook procedure, since inside it "the asynchronous state of the key cannot be determined" ([`LowLevelKeyboardProc`](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc)). Its "return value is zero if the call fails", when "The current desktop is not the active desktop" or "UIPI prevents the calling thread from accessing the foreground thread" ([`GetAsyncKeyState`](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getasynckeystate)), so zero cannot tell up from a failure. It is parsed into `KeysNow::Read(down)` only while the window in front is not of higher integrity nor unreadable, which the hook thread reads itself just before it reads the keys, outside the procedure; otherwise `KeysNow::Unreadable`, and only the line's keys are kept and the rest left as they are, logged at warning level.

### 4.6 Tests

- A unit test asserts the raw-input registration holds, and an integration test that a message-only window receives `WM_INPUT`.
- Registering raw input changes nothing applications see: a scenario opens and closes Notepad's menu with Alt and holds Alt for autorepeat, asserting the exact speech and the menu's state, with the witness running.
- `keyboard_hook_reinstalled_after_removal`, against Notepad: the agent gains `SuspendThread { pid, thread_description, resume_after_ms }` and suspends Core's `verbatim-input-hook` thread for 2 seconds; the test types `a`, which reaches Notepad after Windows removes the hook, then `b`; it waits for `hook_reinstalls` to reach 1, presses the report-focus gesture, and asserts its exact speech and that Notepad's text is exactly `ab`.
- Scripted unit tests cover the evidence rule, the witness's states and `resync`, with each line case above.

## 5. A reader's stalled threads, and its clean shutdown

### 5.1 Stalls

The main thread runs the root and all I/O with Core, so a stalled main thread sends nothing, and Core's liveness rule ends it ([the rewrite's design](rewrite/design.md), "Liveness"). The threads that do a reader's other work and must not stall carry busy stamps in the shell's `Vitals`, each with exactly one writer:

- **Listener**: the WinEvent thread, per event; and each UI Automation callback thread, per callback, which claims one of 32 slots on its first callback through a `CheckedLock`, keeping its `StampWriter` in a thread-local `Claim`; a thread past the limit is `Unwatched`, and the log says so once. The `Claim`'s drop, run by Rust's thread-local destructors when UI Automation ends the thread, frees its slot, so the slots count the callback threads alive, not those ever seen.

Each event or callback stamps through a `Busy` guard, made by `StampWriter::busy` outside `catching` and whose drop stores 0, so the stamp clears on return and on a caught panic alike.
- **Outpost**: none until a console host's outpost gains its WinEvent thread in the terminal phase.
- **Not watched**: the workers, whose hung calls Core's dues and abandonment already judge, and the registration thread, which absorbs an application's slow registration by design ([the protocol's design](protocol.md), change 10).

The stall reading has one owner and one path, the main thread's shell: before each frame of Core's it hands the root, it reads the stamps into a `Stalled` value, `Clear` or `Stalled`, any stamp nonzero and older than one probe interval, 3 seconds, and passes it to `Root::message` with the frame. The root uses it only in that step, as `Vitals { stalled, abandoned }` (`crates/verbatim-model/src/peer/batch.rs`) when the frame is a `Ping`, and stores it nowhere: `Reader::stalled` and `Input::Stalled` (`crates/verbatim-reader-rules-rewrite/src/reader.rs`, the two logic crates' `Input`) are removed, so no copy outlives the reading (Claude, 2026-12-08). Reason: the shell cannot tell a `Ping` from another frame, since the root decodes each by its state, and a stored reading would answer later `Ping`s with a stall that has ended. The judge that ends a generation for too many abandoned workers ends it for a stall too (Claude, 2026-12-04). The shell logs once per stall which thread is stuck and for how long. Reason: liveness is judged by any message from the peer, so a withheld answer would not end a reader whose other messages still flow; the stall is a fact the reader reports and Core judges; and the root reads no stamp itself, since the logic crates hold no atomics.

Cost: two relaxed stores per event on each watched thread, and up to 33 loads per frame of Core's; no wake-up.

### 5.2 The clean shutdown

It is the path taken when Core's pipe closes, a frame does not decode, a write fails, the root ends the reader, or the main thread panics (`Shell::end`, `crates/verbatim-reader-windows/src/shell.rs`): no new step; every worker sent its end and joined, abandoned ones included; every registration closed, which waits for running callbacks; the hooks removed; the exit waits cancelled; then `end_without_detach` with the ending's code, which releases nothing the root holds. A program stops at its next call boundary, and the MSAA call in flight is cancelled through COM ([the guardian](guardian.md), section 12). Reason: ending at once could kill a UI Automation client mid-call, the leading suspect in the Windows Terminal crash. Core ends a reader that has not exited at the shutdown limit through its job: 1 second, decided by Dickson on 2026-11-06 and built with the product phase's outpost retirement; 21 seconds until then. After Core's death the guardian holds that limit and then ends the generation ([the guardian](guardian.md), section 7).

## 6. Core's shell I/O

- A panic on it is a panic on a thread that does not catch, so the hook runs the guardian's `core_exit::restart` before anything unwinds. A failed wait posts `ToCore::IoFailed`, which fails Core's wait, as built (`crates/verbatim-core-shell/src/shell.rs`, `start_io`).
- It never stops silently: it returns only from a failed wait or Core's end.
- **Its busy stamp**, `io_busy`, is the guardian's ([the guardian](guardian.md), sections 4 and 6).
- A Core restart ends its readers: they find their pipes closed and shut down cleanly, and a reader still in a call at the shutdown limit is terminated with the generation's job before the next Core starts ([the guardian](guardian.md), section 7).

## 7. The containment scan

`xtask/src/containment.rs` (planned) runs in `cargo xtask ci`. It parses the shipped crates' non-test sources with `syn` and fails on an edge in a module named as a callback's, the readers' `events`, `verbatim-ia2`'s `hook` and `verbatim-uia`'s handlers, whose body is not one call to `panics::catching`. An allow-list holds each exception with its reason. The scan reads syntax only, and finds the `implement` macro's edges by the `_Impl` trait's name. Every other edge needs no catch, since the hook ends the process before a panic on a thread that does not catch unwinds.

## 8. What the types hold

The patterns are this week's (Claude, 2026-12-08): a thread's capability is a `!Send` token, as `MayBlock` and `Mta` are (`crates/verbatim-win32/src/threads.rs`); an obligation is a value consumed by its one discharge, whose drop is the defect or the answer, as `Open` and `Effect::ClosePipe`, `UnopenedElement` and `InFlight` are; a child is held as one `Kept`; the hook's outputs are one concrete type, `KeyPorts`; a lock is a `CheckedLock`; a COM release on a thread that must stay responsive ends a debug build (`verbatim_win32::calls::forbid_com`). Types are plain enums and structs, with no generic associated types and no emulated higher-kinded types, and their tests are scripted, never generated.

### 8.1 Lifecycles

- **`panics::Policy`**: `Core`, `Ends`, captured once by the hook `install` sets.
- **The catching mark**: `Catching`, `Outside` and `Inside { edge }`, one thread-local value written only by `catching`.
- **A worker's loop**: two functions in turn, `serve(worker, jobs)`, which returns `JobsEnded::Ended(outcome)` at its end or `JobsEnded::Panicked(Panicked)`, and `await_end(jobs)` after a panic, which takes only `ToWorker::End`; neither stores the other's state.
- **`Done`**, what a worker tells the root: `Ran(outcome)`, `Unstarted(why)`, `Panicked`. **`ShellInput`** gains `Panicked(WorkerId)`; the crew's `panicked(worker)` gives the request to answer `Ended`, if any.
- **`Ending`**, why a reader ends, gains `Panicked`.
- **`CoreTurn`**: `Fresh`, `Stale`, an input field of each key, never stored.
- **`Posted`**: `Nothing`, `Line`, one hook procedure call's local.
- **The witness**: `Watch`: `Listening { check: Check }`, `Quiet { end: QuietEnd }`, with `Check`: `Idle`, `Armed { raw_key, front: Front }`, and `QuietEnd`: `AtReturn`, `At(deadline)`; `Cooldown`: `Clear`, `Until(deadline)`; `SessionWatch`: `Registered`, `AwaitingTermSrv(OwnedHandle)`. A check cannot be armed while quiet, since `Check` lives only in `Listening`.
- **`Front`**: `Window { integrity: Integrity }`, `None`, with `Integrity`: `NotHigher`, `Higher`, `Unreadable`.
- **`KeysNow`**: `Read(down)`, `Unreadable`.
- **`Reinstall`**, the witness's: `Idle`, `Pending`.
- **`Reinstalled`**, the hook thread's answer as the witness parses it: `Alive`, `Done`, `Failed(WinError)`, where `WinError` is the `Copy` Win32 code.
- **`Unhooked`**: `Done`, `AlreadyGone` (`ERROR_INVALID_HOOK_HANDLE`), `Failed(WinError)`.
- **`Stalled`**: `Clear`, `Stalled`, a value of one step.
- **The hook thread's mark**: `KeyHookThread`, set once at its start.
- **A stall slot**: `Claim`: `Unclaimed`, `Watched(StampWriter)`, `Unwatched`, thread-local per callback thread; and per watched stamp in the shell, `Stall`: `Clear`, `Logged`, so a stall is logged once.

### 8.2 Order

| Rule | What keeps it |
|---|---|
| A thread that does not catch drops nothing after a panic | the hook ends the process or parks the thread before unwinding; run-time, since the hook is one process-wide function Rust calls, which no type reaches |
| The catching mark is restored after each catch | `catching` is the one writer, and restores it after `catch_unwind` returns; run-time, inside one function |
| A worker answers each job once, and takes no job after a panic | `serve` returns at a panic, and `await_end` has no job path but the defect (typestate by function) |
| The crew replaces a panicked worker once, and ends it once | `panicked(worker)` takes the worker from its post as `withdraw` does, so a second call finds none (the post consumed) |
| A panicked reader's root is not stepped again | `Shell::end(self)` consumes the shell after `Ending::Panicked` (typestate) |
| Nothing is released on a reader's main thread during an unwind | elements cross it only as `UnopenedElement`, whose drop strays to the registration thread; a raw element is caught by the debug-build abort, run-time, since a drop's thread is not in its type |
| The hook procedure's fallback reads what this call posted | `Posted` is a local of the call (scope) |
| The hook is unhooked before it is installed again, and never twice in the chain | `Installed::reinstall(self) -> Result<Installed, Failed>` consumes the old hook (a token consumed by use) |
| A watched stamp is 0 once its event or callback returns, by panic or not | the `Busy` guard's drop (scope) |
| The stall reading is used only in the step it was read for | `Stalled` is an argument of `Root::message`, never a field (scope) |
| A panicked worker's ids are lost before any later batch is routed | the root's one arm for `ShellInput::Panicked` calls `lose_worker` and the crew's `panicked`; run-time, inside one function |
| The crash record is claimed once per thread in Core | the hook runs the handshake; after a catch only `core_exit::release` is called, which has none |
| A reinstall resynchronizes before it answers | one function on the hook thread does both, in order; run-time, inside one function |
| The reinstall's keys are read outside the hook procedure | the reinstall's one function reads them, called only from the loop's `WM_REINSTALL` arm; run-time, since the procedure and the loop share the hook's modules. The procedure's own read of the Alt keys at a desktop switch (`alts_down`, `crates/verbatim-input-windows/src/hook.rs`) reads keys other than the one being processed |
| A check is armed only while listening | `Check` is a field of `Watch::Listening` (variant) |

### 8.3 Threads

| Resource | Used on | Blocked on | Dropped on |
|---|---|---|---|
| The keyboard hook's handle, `Installed` | the hook thread, which made it; not `Send` | never | the hook thread, at `WM_QUIT` or a restart, after which nothing is hooked |
| `HookState`, its machine and `KeyPorts` | the hook thread | never | the hook thread |
| `StampReader` of `reducer_busy` | the hook thread | never | the hook thread |
| `hook_called` | written by the hook procedure; read by the witness and the hook thread | never | with Core |
| The witness's window, registrations and timer | the witness thread, which made them; not `Send` | its own wait | the witness thread |
| A worker's arena and lent elements | the worker, a `MayBlock` thread | its calls | the worker, after a panic as at its end |
| An `UnopenedElement` unwound on a main thread | none | none | the registration thread, a `MayBlock` thread, through `Platform::stray` |
| A callback's `StampWriter` | its callback thread | never | with the process |
| The stall slots' `CheckedLock` | callback threads, at a first callback and at the thread's end | briefly | with the process |
| A callback thread's `Claim` | its thread | never | its thread, at its end, freeing the slot |

### 8.4 Failures from Windows

| Failure | Parsed into | What it becomes |
|---|---|---|
| A panic's payload | `Panicked { edge, payload }` | logged on the defect target; then section 1's rule |
| A native exception in a child | its exception code as the exit code | `ChildEnd::Crashed(code)` in Core |
| `SetWindowsHookExW` at a reinstall | `Reinstalled::Failed(WinError)`, posted as a code | `core_exit::restart` |
| `UnhookWindowsHookEx` at a reinstall | `Unhooked` | `AlreadyGone`, which a hook Windows removed may give: logged at warning, and the new hook installed; `Failed`: the old hook may still be in the chain, so none is installed and `core_exit::restart` follows |
| `RegisterRawInputDevices` at the witness's start | `Result` | logged on the defect target; Core runs with the hook unwatched |
| `WTSRegisterSessionNotification` | `Registered`, `NotReady` (`RPC_S_INVALID_BINDING`), `Failed(io::Error)` | `NotReady`: `AwaitingTermSrv`; `Failed`: logged on the defect target, the witness runs without session events |
| `RegisterSuspendResumeNotification`, the desktop-switch hook, `SetTimer` | `Result` | logged on the defect target; the witness runs without that source, or drops that check |
| `GetRawInputData` | `Result` | logged at warning once per failure kind; the key is not a check |
| The window in front, or its process's integrity | `Front` | `None`, `Higher` or `Unreadable`: no evidence |
| `GetAsyncKeyState`'s zero | `KeysNow` | `Unreadable`: only the line's keys kept, logged at warning |
| `PostThreadMessageW` of `WM_REINSTALL` | `Result` | the hook thread is gone: `core_exit::restart` |
| A replacement worker's thread that cannot start | `Result` | the reader ends `StartFailed`, as built |
| A worker channel closed when the root ends a worker | as built, `defect_holding` | the reader ends `Defect`; after this design only a defect can close it, since a panicked worker waits for its end |

### 8.5 One answer path per request

- **A job's request**: answered once, by its outcome, by `Outcome::Ended` at `Done::Panicked`, by its withdrawal, or by the reader's end (`ReaderEnded`, Core's), never two of them, since the crew takes the job from its post at the first.
- **A worker's end**: the root's one `Effect::End`, which a panicked worker waits for.
- **`WM_REINSTALL`**: one `WM_HOOK_DONE` per message, posted by the hook thread's one arm; the witness's `Reinstall` holds at most one.
- **A `Ping`**: answered by the root in the step that reads it, as built; the stall report is the `Stalled` handed with that frame.

## Tables

Each holds only what this design adds or changes; the guardian's tables hold the stamps of Core's threads.

### Facts

| Fact | Owner and one writer | Readers |
|---|---|---|
| Whether a thread is catching | that thread, by `catching` | the panic hook on that thread |
| A process's panic policy | its `main`, once, in the hook's capture | the panic hook |
| `hook_called` | the hook procedure | the witness, as evidence; the hook thread, which decides |
| Core's turn as the hook sees it, `CoreTurn` | no stored fact: read per key from `reducer_busy` | the decision machine, for that key |
| The witness's `Watch`, `Reinstall`, `Cooldown` and `SessionWatch` | the witness thread | the witness thread |
| `hook_reinstalls` | Core's shell, from the witness's posted items | the developer endpoint's status |
| The machine's line, `keys_down` and modifiers | the hook thread's machine, as built; `resync` keeps the line's keys, which Core's `Line` also holds as transitions to send | the hook thread |
| A reader's watched stamps | one writer each: the WinEvent thread, each claimed callback thread | the main thread, at a `Ping` |
| The stall reading, `Stalled` | the reader's main thread, read from the stamps before each frame of Core's and passed with it; never stored | the root, in that step only |
| `Vitals { stalled, abandoned }` | the reader's root, in the `Ping`'s answer | Core's reducer |
| Whether each of Core's ids is backed by a worker, `Ids`' `Backing` | the reader's root; `lose_worker` at an abandonment and at a worker's panic | the root, routing each batch |
| Whether the thread is the keyboard hook's | the hook thread, once, by `KeyHookThread` | the panic hook on that thread |
| A panicked worker | the worker's `Done::Panicked`, then the crew | the root |

### Decisions made outside Core's running job

| Decision | Decider | Facts | Seen in order? |
|---|---|---|---|
| Pass a key while Core is stale | the hook | `reducer_busy`, the performance counter, the machine's line | yes: one load per key, and the line is its own |
| A check is evidence | the witness | the raw key's time, `hook_called`, `Front`, its own session, power and desktop events | no for `hook_called`, written on another thread: a guess that can only cost a reinstall, made safe by the hook thread's recheck below |
| Reinstall or answer `Alive` | the hook thread | `hook_called`, its own | yes |
| Resynchronize | the hook thread | `KeysNow`, its line | yes: read after the reinstall, the line its own |
| Whether a reader thread has stalled | the reader's main thread, reported in `Vitals` | its stamps, read before the frame that carries the `Ping` | yes: each stamp has one writer, read just before the step, and passed into it; Core judges the report |
| A job panicked, answered `Ended` | the reader's root | the worker's `Done::Panicked` and the crew's post | yes |
| End the reader at a panic | the panic hook or the main thread's catch | the thread's catching mark, the process's policy | yes: both the thread's own |

### Mechanisms added to save calls, wake-ups or time

| Mechanism | Measurement |
|---|---|
| The witness's raw input, in place of a periodic probe | ruled (Dickson); measured: the witness's wake-ups and processor time in `measure_keys_notepad` |
| The hook's bypass reading one stamp per key | ruled (Claude, 2026-12-04, on the guardian's stamp); measured with the guardian's stamp stores |
| Stall stamps in memory, read at a `Ping` | two stores per event, measured with the listener's event path |

### Lifetimes

| Resource | Owner | Ends |
|---|---|---|
| The panic hook | the process | with the process |
| The keyboard hook, `Installed` | the hook thread | at `WM_QUIT`, at a reinstall (replaced), at a restart (unhooked first) |
| The witness's window and registrations | the witness thread | at Core's end, with the process |
| A panicked worker's thread | the reader's shell table | at the root's `Effect::End`, then joined |
| A replacement worker | its slot in the crew | as any worker |
| A callback thread's stall slot | its thread's `Claim` | at the thread's end |
| A reader after a main-thread panic | Core's job | at its clean end, or at the shutdown limit |

### Test tools

- **Scripted unit tests** over the pure parts, with exact postconditions after each step: the evidence rule and the witness's states, `resync` with keys in the line and out of it, `CoreTurn` with and without a line, the crew's `panicked` for a running, a withdrawn and an abandoned worker's job. They can script a `KeysNow::Read` that disagrees with the line, which reality gives when a swallowed press is not in the asynchronous state; they cannot produce a hook's removal, raw input across a suspend, or a real UIPI refusal.
- **Integration tests** over real threads and processes: a reader shell whose test root panics while an `UnopenedElement` is in flight, exiting `Panicked` after its registration thread releases the element; a worker whose job panics, answered `Ended`, ended and replaced; a child that faults on purpose, its exit code the exception's; a message-only window receiving `WM_INPUT`; a panic in the hook procedure passing or swallowing as `Posted` says. A test root's panic is a step a recording does not show; it stands for a defect, which no recording can show either.
- **End-to-end**: `keyboard_hook_reinstalled_after_removal` through the agent's `SuspendThread`, which removes the hook the way a slow hook thread does, but cannot remove it mid-call; the Alt menu scenario with the witness running; the guardian's fault scenarios for Core.

## Costs

- **Event path**: `catch_unwind` at each caught edge, free when nothing panics; two relaxed stores per watched event in the listener. No lock, call or wake-up.
- **Key path**: one load and one store in the hook per transition; in the witness, one wake-up and one `GetRawInputData` per key transition, one timer per burst, and at most one timer wake-up a second while typing (Dickson).
- **Speech path and idle**: none.
- **Size**: no NVDA counterpart is ported; NVDA's `winInputHook.py` (161 lines) has no reinstall.

Measured before and after: `measure_keys_notepad`'s wake-ups and processor time per thread, which gives the witness's cost; the reinstall's time in the end-to-end test; whether a key swallowed by another program's later-installed hook still produces `WM_INPUT`; whether injected keys produce `WM_INPUT`; whether the hook or raw input sees keys sent to a higher-integrity window; whether `GetAsyncKeyState` reports a key down after its release was swallowed, or after its press was; whether the performance counter runs through sleep. The witness's wake-up and the stamps go into `books/dev/src/reference/performance.md`.

## Limitations

- Keys passed under bypass reach the application ahead of a held key still waiting, with no echo or caret speech, which can change the text typed: Shift deferred behind a held key, then `x` typed while Core's thread is stale, gives `x` where the user typed `X`.
- While the guardian's step-limit judgement is off, a legitimate turn over 1 second, such as a terminal flood's diff not yet measured, passes keys ahead of a held key while nothing judges Core.
- The witness needs a key typed after the removal, and after the quiet period following a resume or unlock; the keys in its 1-second check are unseen. Keys typed while the hook was gone reach applications ahead of transitions still in Core's line.
- A failed reinstall asks a restart that Core's thread takes between turns; if that thread is stuck while the guardian's step-limit judgement is off, Verbatim stays mute with no hook until it is restarted ([the guardian](guardian.md), "Limitations").
- A panic a reader's worker or callback absorbs drops the request or event it was handling and whatever it would have spoken; a dropped focus event leaves the old focus until the next one. A panic that recurs on every job of an application starts a new worker for each.
- A panic on a reader's registration thread, WinEvent loop or exit-wait callback ends the reader at once, possibly with a worker inside an application's call.
- A panic on the speech root or the audio thread costs a Core restart, about a second of silence, and their faults, WASAPI's and an audio driver's included, land in Core's process.
- A double panic or a fast-fail skips every handler; the guardian's inherited error mode keeps Windows Error Reporting's dialog away ([the guardian](guardian.md), section 9).
- Core loads third-party native code through its GUI thread and its message-pumping threads (section 2).
- The containment scan reads syntax.

## Open

For Dickson's ruling, each with Claude's recommendation; the rest of this design is decided.

- **Who dumps a crashed reader or host** (which process runs which work). Options: the child dumps itself from its exception filter, which Microsoft advises against, since "`MiniDumpWriteDump` should be called from a separate process if at all possible" and a loader deadlock is "one of many potential side effects" ([`MiniDumpWriteDump`](https://learn.microsoft.com/en-us/windows/win32/api/minidumpapiset/nf-minidumpapiset-minidumpwritedump)); Core's shell dumps it from outside through a crash handshake, at the cost of two events per child and a dump thread in Core; the guardian dumps it, since it already has `PssCaptureSnapshot` and dump threads ([the guardian](guardian.md), section 9), at the cost of a handshake from each child to the guardian, which launches none of them; or no dump, only the exit code and the trace window. Recommended: no dump in the skeleton; the outside handshake when a crash cannot be read from its trace. Any choice changes the security model's L5.
- **Which thread writes a crashed child's trace window** (which thread runs which work), if no dump is chosen. Core's thread and its shell I/O thread are each judged at the 1-second step limit ([the guardian](guardian.md), sections 4 and 6), so neither may write up to a ring's window to a file. Options: a short-lived `MayBlock` thread that Core's shell starts at an exit parsed `ChildEnd::Crashed`, holding a view of the ring's section until it has written; or the guardian, which would need each child's section too. Recommended: the short-lived `MayBlock` thread in Core's shell, which already holds the section.
- **A panic on a reader's registration thread** (which thread runs which work). Options: end the reader at once, as written; catch per item on that thread and run the clean shutdown on the main thread without closing the registrations, which needs that thread, so that workers still finish their calls; or move the registrations to a new thread, which would need every registration made again. Recommended: catch per item and shut down cleanly, since it keeps workers from being killed mid-call, which the clean shutdown exists to avoid, at the cost of one more caught edge.
- **Whether the hook's bypass follows the guardian's step-limit switch** (which thread decides). Options: the bypass always on, as written, so a stuck Core's thread never holds keys for good, at the cost of keys passing ahead of a held key during a legitimate turn over 1 second until turns are measured; or off while the judgement is off, so no legitimate turn reorders keys, at the cost of keys held for good while Core's thread is stuck and nothing restarts it. Recommended: always on, since a held key with no end is worse than a reordered one.

## Decided

- A panicked job, in a reader's worker or a synthesizer host's utterance, is answered plain `Ended`, with no reason, and the panic is written to the reader's log as a defect (Dickson, 2026-12-07).
- Recorded as Claude's (2026-12-08), for Dickson to reverse: one `catching` and one panic hook per process in place of a spawner and an edge guard, the hook ending or restarting before any unwind on a thread that does not catch; a panicked worker answered, kept until its end and replaced at its slot uncounted, rather than going on in place; the hook procedure's fallback read from a per-call `Posted`; `CoreTurn` in place of a bypass flag; no reinstall without evidence at a resume or unlock, and the secure desktop's keys left to the existing desktop-switch rule; `resync` keeping the line's keys and deferring a release behind a waiting press; evidence refused while a higher-integrity window is in front; the reinstall count kept by Core's shell; the stall watch reduced to the threads that exist, with the main thread left to liveness; the types of section 8.
