# Containment

What a panic or a crash ends in each of Verbatim's processes, how the keyboard goes on working while Core is stuck, and how a reader is kept from being stuck or from dying in the middle of an application's call. [The guardian](../../reference/adr/0010-the-guardian.md) starts Core again after its end; this page is about everything short of that.

Terms used here:

- **Edge**: a function that Windows, COM, UI Automation or a thread's start calls into Rust.
- **Catching thread**: a thread while it runs inside `verbatim_win32::catching::catching`, to which a panic unwinds.
- **Reader**: the listener or an outpost, the processes that hold connections to applications. Its **main thread** runs its reducer and does all its reading from and writing to Core.
- **Core activity limit**: how long one turn of Core's thread may take, 1 second (`verbatim_model::CORE_ACTIVITY_LIMIT`). Past it the thread is **stale**, told by the busy stamp that each turn writes on a page Core shares with the guardian.

## What a panic ends

- **In Core, a panic on any thread ends Core, and the guardian restarts it** (Dickson). Every thread of Core shares facts with the others, so none can be trusted after one has unwound part-way. Speech and the audio thread are in Core, so this holds for them too.
- **In a reader, a panic ends only what it must** (Dickson). A reader serves an application or the desktop's focus, and ending it costs every reading it would do until its replacement is ready. "A panic in a reader", below, says what each thread does.
- **In the guardian, a panic ends Verbatim** (Claude, 2026-12-20). Nothing on its thread is caught, because each pass of its loop moves its record of the running Core by value, so an unwind leaves no state for another pass. The job it holds then closes, which ends Core and the readers at once.

Panics unwind, since aborting would make catching impossible, and one panic hook per process, installed first in `main`, decides what each does. A panic on a catching thread unwinds to its catch. On any other thread the hook carries out the process's policy and never returns, so nothing there is dropped on a thread whose rules forbid it, and nothing unwinds into code that is not Rust's. The hook's mechanism, and what it writes, is in [`panics.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-process-record/src/panics.rs); Core's path to its end is in [`core_exit.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-core-shell/src/core_exit.rs).

Few threads catch: Core's own thread, so that its unsent keys are sent as it ends; the keyboard hook's thread; and a reader's main thread, workers, registration thread and callbacks. The GUI thread does not ([`verbatim-gui`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-gui/src/lib.rs), "The GUI thread's rules"). No scan checks the edges: tests that panic at each kind of edge do.

A caught panic poisons no lock, since a `CheckedLock` takes a poisoned lock as it is.

### Starting

- **wxWidgets failing to start ends Verbatim** (Dickson). Core exits with `CoreEnd::StartFailed`, which the guardian does not restart, since a toolkit that cannot start will not start on a retry.
- **Loading the settings never panics** (Dickson), since every start reads them, the guardian's last restart included. A file that cannot be read gives the defaults, with its error logged.

## Native crashes and fast fails

An access violation or another native exception in Core or a reader is taken by the process's own exception filter. It waits a short time for a snapshot of the process to be taken from outside ([crash dumps](dumps.md)), then ends the process with the exception's code. Windows Error Reporting never sees it.

A fast fail, which is an abort or a double panic, runs no filter. The process's error mode has Windows end it at once instead of holding the dead process for seconds, with no speech meanwhile, unless the setting `windows_crash_dumps` leaves Core's and the readers' to Windows ([`error_reporting.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-win32/src/error_reporting.rs)).

For a reader that crashed, Core's shell writes its call stacks and its trace from outside, on Core's one dump thread, since the crashed process can be trusted with neither ([the crash trace](dumps.md), "4. Dumps").

## What a child's end causes

A reader's end closes its pipe. Core takes every message the reader wrote before its end, then ends its record of that reader and starts a replacement as for any end. The exit code, read once into a `ChildEnd`, says only why. A synthesizer host's end is speech's to judge ([Speech](speech.md)).

At Core's end its readers find their pipes closed and shut down cleanly, and the guardian ends those left at the shutdown limit before it starts the next Core.

## A panic in a reader

- **A worker, in a job.** The job's request is answered `Ended`, with no reason, and the panic is logged as a defect. A new worker takes the slot, and the ids the old one held are lost, because the unwind may have left them half-made; a later request that names one is answered as unreachable. The old worker takes nothing more but its end.
- **A callback**, a UI Automation handler or the WinEvent procedure. The event is dropped. A callback keeps no record, so nothing is left half-changed.
- **The main thread.** The reducer is not stepped again, since its records are the process's state, and the reader shuts down cleanly.
- **The registration thread.** The main thread shuts the reader down cleanly, leaving the registrations unclosed, since that thread can no longer be trusted to close them. Ending at once instead could kill a worker inside an application's call.
- **Any other thread**: the WinEvent thread's loop outside its procedure, or a wait's callback. The process ends at once, because the source of events cannot be trusted after an unwind.

One transition, `Reader::retire`, takes a worker from its post, for a panic or because a foreground stop abandons a worker stuck in a call. It is keyed by the worker, never by the slot, and acts only on the worker that holds a post now. So when a panic and an abandonment cross, whichever comes second touches neither the replacement nor its job, the request has one answer, and each worker one end. Only an abandoned worker counts towards the number that ends a reader; a panicked one does not.

## Keys around a stuck Core

Core holds some keys and sends them on later ([key holding](key-holding.md)). If its thread is stuck, every key behind a held one, and every bound gesture, would wait for good. So the hook reads Core's busy stamp at each key and, while it is past the Core activity limit:

- **A key with nothing among the unsent keys passes**, without the table of keys being read, and its release passes with it. The release of a key whose press the hook never saw passes too, since the application may have that key down.
- **A key with an entry among the unsent keys still waits** behind them, and its release is still swallowed if its press was held. If the release passed, Core would later send the press with nothing to release it, and the key would stay down in every program.
- **A passed key raises, observes, types and toggles nothing in Core**, because a gesture or caret report handled late would act on a key the application already has.
- **Tracking of modifiers and held keys, the double tap and the press's cancel of speech go on.** The cancel goes from the hook straight to speech, so it works while Core's thread is stuck.

What the hook judges is read at each key and stored nowhere, so passing ends at the first key after Core's turn does. The recording holds both numbers it read, so the replay judges the key again.

The guardian judges the same stamp by the same limit, and it alone decides a restart. It reads the stamp once a second, on a clock that leaves out sleep, and counts from its first read of a turn. The hook compares the stamp with the performance counter and so counts from the turn's start; after a sleep it can misjudge one key at most, since a turn's end clears the stamp. A turn that runs past the limit and then ends is logged as a budget overrun, never given a longer limit.

The bypass is always on, since a key held for good is worse than one reordered (2026-12-20).

## The keyboard hook's thread

Windows removes a low-level keyboard hook that is too slow, and tells nobody: Microsoft says it "is silently removed without being called. There is no way for the application to know whether the hook is removed", with a timeout of at most 1 second from Windows 10 version 1709 ([`LowLevelKeyboardProc`](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc)). While it waits, every key waits. So the hook's thread waits on no other thread or process ([`verbatim-input-windows`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-input-windows/src/lib.rs), "The never-block constraint").

### A panic on the hook's thread

The procedure returns at once. It swallows the key if this call had already handed it to Core, which will send it, and passes it otherwise. The keys after it pass, deciding nothing. The thread then unhooks, and only then runs the crash handshake and asks Core to send its unsent keys and end, because a thread stopped with its hook still installed would hold every key until Windows removed the hook.

Core's end leaves no key down: after its unsent keys it sends the release of each key that a deferred press among them leaves down ([the guardian](../../reference/adr/0010-the-guardian.md), "Decisions").

### The hook's removal

Verbatim has no watcher of its hook and never installs it again (Dickson, 2026-12-15). A removal is a documented limit, as in NVDA, whose hook thread checks nothing while it runs (`nvda/source/winInputHook.py`, `hookThreadFunc`). It is revisited once real use shows removals.

The reason is that no removal could be made to happen, so nothing exists to test a check against. Measured on Windows 11 build 26300 with `LowLevelHooksTimeout` unset (Claude, 2026-12-20), a test program's hook survived a procedure that took 1.6 seconds for each of 40 keys, and a thread that stopped taking messages for 2.5 seconds around each of 40 keys, for 6 seconds around each of 8, and for 12 seconds around 10 keys at a time, 3 times. Each key that waited past the timeout went on without the hook, the next was always given to it, and removing the hook at the end succeeded. The matrix's test `system::keyboard_hook::a_procedure_past_the_time_limit_loses_that_key_alone` holds this for one such key on every push.

### Keys another hook skips

Verbatim can also lose keys while its own hook is installed and running. A hook that another program installs after Verbatim's is called first. If that program is stuck, Windows waits about 300 milliseconds on it for each press and each release, and then calls none of the hooks behind it, although Microsoft's page says the next one is called. Of 35 keys sent past stuck hooks, the hook installed first missed both transitions of 26 and one of 3 more, yet heard every key afterwards ([the experiment](https://github.com/Neurrone/verbatim/blob/main/experiments/a-stuck-hook-skips-the-hooks-installed-before-it/readme.md)). Nothing in Verbatim can prevent it, and NVDA is exposed the same way. So the Cores that the guardian's tests start install no hook.

## What judges a reader's threads

No thread of a reader carries a busy stamp, and its answer to Core's `Ping` reports no stall. Each thread is judged by something that exists already, or cannot stall on an application:

- **The main thread** does all the reader's talking to Core, so when it stalls Core's liveness rule ends the reader.
- **A worker** is bounded by its request's due time and by its abandonment at a foreground stop. A reader with too many abandoned workers is ended (`MOST_ABANDONED`).
- **The registration thread** exists to absorb an application's slow registration.
- **A callback cannot call into an application, by its types** (Claude, 2026-12-15). A UI Automation handler is given a `CallbackCalls`, which reads the event's cache and Windows' own facts and has no live read and no walk. The properties an event caches are `CachedId`s, which name only what a cache can answer. The sender's runtime id is read from the cache too, since `GetRuntimeId` can reach the application ([UI Automation bugs](../../reference/uia-bugs.md), "UI Automation's copy of an element's runtime id lapses"). The WinEvent procedure holds only Windows' own calls.

Core's thread that reads its children's pipes carries no stamp either: its turn waits on nothing.

## A reader's clean shutdown

A reader shuts down cleanly when Core closes its pipe, when that pipe fails or a frame does not decode, when its reducer ends it or a worker cannot start, and after a panic on its main or registration thread. A defect its shell finds in itself, or a wait for its next job that Windows cannot make, ends it at once, as does a panic on a thread that does not catch. It ends every worker and waits for each, abandoned ones included, closes its registrations, removes its hooks, and ends its process without running any DLL's detach code. Ending at once could kill a UI Automation client in the middle of a call, the leading suspect in a crash of Windows Terminal.

So that the wait is short, a worker's MSAA call that is stuck in an application is cancelled through COM: when the worker is abandoned, at the clean shutdown, and every 50 milliseconds until its thread ends, as NVDA's watchdog does (2026-12-20). One cancel is not always enough, since one call through a proxy can be two COM calls. [`cancel.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-reader-shell/src/worker/cancel.rs) has the mechanism, and which calls no cancel ends, and [the readers' performance](../../reference/performance/readers.md), "MSAA calls and their cancellation", its cost.

A reader still running at the shutdown limit is ended through its job. The limit is 21 seconds (`SHUTDOWN_LIMIT`).

## Faults raised for the tests

Tests make each of these ends happen on purpose, in one of three ways:

- **In a running Core**, the control protocol's `InjectFault` raises one of `InjectedFault`'s faults. Only a debug build does; a release build refuses. The hook's panic is raised by a tagged key that the control plane sends, so that no message reaches the hook's thread from another thread. A release build reads no such tag, since any program can send one.
- **At a process's start**, `VERBATIM_TEST_FAULT` arms a fault for its whole life, read once and only by a debug build ([`start_fault.rs`](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-process/src/links/start_fault.rs)). It exists because no request reaches Core before its start or at its exit, nor ever the guardian, a synthesizer host or a reader.
- **In a running reader**, the end-to-end agent raises an access violation on a new thread of the reader's, for a scenario's `fault crash-listener` and `fault crash-outposts`. A fault sent through Core would be a new kind of request in its protocol to the readers, for tests alone.

## Not built

- The shutdown limit of 1 second (Dickson, 2026-11-06), which comes with outpost retirement, in [the resilience phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/resilience.md).
- The extension hosts' containment, which will also be the synthesizers' (Dickson, 2026-12-15), in [the extension host phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/extension-host.md). Until then a synthesizer host has none of its own.
- The remaining tests of this page, in [the resilience phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/resilience.md#moved-from-the-skeleton).

## Limits

[The guardian's limits](../../reference/adr/0010-the-guardian.md) cover what a restart of Core costs and loses.

- **A key passed around a stuck Core can overtake a waiting one**, which can change the text typed. With Shift waiting behind a held key, `x` typed while Core is stale gives `x` where the user typed `X`. An Alt release can pass ahead of the mask its gesture queued, so the application sees Alt alone and opens its menu bar. Both are accepted, since each needs a stall of over a second in the middle of a chord (Claude, 2026-12-20). A passed key also has no echo and no caret speech.
- **After a panic on the hook's thread**, keys typed before Core has ended reach the application ahead of Core's unsent keys, for up to 2 seconds. Accepted, since it needs a panic in the hook while a key is held (Claude, 2026-12-20).
- **A legitimate turn over 1 second**, such as a terminal flood's, passes keys ahead of a held one, and the overrun's log line is its only sign until floods are measured.
- **A removed hook** leaves Verbatim deaf to every gesture until it restarts, with nothing logged or spoken.
- **A panic that a worker or a callback absorbs** loses what the request or event would have said. A dropped focus event leaves the old focus until the next one, and a panic at every job of one application starts a worker for each.
- **A panic on a thread of a reader that does not catch** can end the process while a worker is inside an application's call. So does a panic in the guardian, for every reader.
- **A worker stuck in a UI Automation call, a window message** such as `WM_GETOBJECT`, **or the question which window an object is in** (`WindowFromAccessibleObject`), in either of COM's apartments, cannot be cancelled, and keeps its thread. The main thread goes on trying, waking 20 times a second in all, however many are stuck. An MSAA call that was cancelled still runs in the application once that answers; only its answer is discarded.
- **A loop in Core's pipe-reading thread** is not detected as a hang. Core stays up and mute, while liveness ends each reader, logged.
- **Core loads third-party native code** through its GUI thread, and other programs' hook DLLs through every thread that takes window messages.
- **A test's fault that reaches Core after a quit** turns the quit into a restart (Claude, 2026-12-20).
