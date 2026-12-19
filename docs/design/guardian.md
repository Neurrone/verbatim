# Guardian

The design for the guardian, in [the skeleton phase](../roadmap/skeleton.md), over the rewrite's process reducers ([the rewrite's design](../../books/dev/src/reference/adr/0007-the-rewrite.md)). A guardian process, `verbatim.exe`, starts Core and starts it again after it dies; Core takes one path on any panic; and the guardian owns the single instance, the end of the session, hang detection of Core, dumps of Core, the generations and the restart breaker. What each thread does on a panic, the hook's pass-through, the count of the hook's removal and what judges a reader's threads are [containment](containment.md)'s. Decided with Dickson on 2026-11-05, after an adversarial review.

Terms used here:

- **Guardian**: `verbatim.exe`, the process that starts Core and starts it again after it dies.
- **Core page**: one small unnamed shared-memory section per Core process, created by the guardian and inherited by Core (section 4).
- **Busy stamp**: one 64-bit value a thread writes as its wait returns and sets to 0 just before it waits again; only that thread writes it.
- **Turn**: what a thread does between two of its waits.
- **Core's thread**: the thread that runs `Reducer::step` (`crates/verbatim-core-shell/src/lib.rs`, the `Steps` trait).
- **Generation**: one Core process with the processes of its life, the listener, the outposts and the hosts Core's shell launches ([the protocol's design](protocol.md), change 1), all in the job object the guardian creates for it, the generation job.
- **Launch**: a new `verbatim.exe` deciding whether to start, before it holds the instance (section 3).
- **Restart breaker**: the guardian's limit on restarts (section 8).

## The problem

Nothing outside Core can restart it. A panic on Core's thread leaves Core running but mute, with the hook holding caret keys only Core releases; a dump written at a panic would read the trace's ring while Core's thread may be writing it; a hang is never detected; a crash goes to Windows Error Reporting; and a restarted Core would start new outposts while the old ones are still inside their applications.

## 1. Processes, images and launch

- **`verbatim.exe`** is built from a new crate, `crates/verbatim-guardian`, classed as Windows-specific in `xtask/src/tiers.rs`; its binary is `verbatim-guardian.exe` until the old app no longer builds `verbatim.exe` and it is renamed (`docs/roadmap/skeleton.md`, the rename item). Its dependencies are in its [guide](../../books/dev/src/reference/crates/verbatim-guardian.md): no COM, no UIA, no third-party native code. It has its main thread, which judges Core; the log writer `verbatim-log`, so that thread never blocks on a log write (`logging-latency.md` 3.4); and a short-lived thread per minidump. Its first act is `verbatim_process::clock::hand_on`, so the guardian, Core and every child share one clock offset. It refuses a start it cannot make, such as one from a session with no interactive desktop, on the standard error it was given, and so does a launch that does not become the guardian (section 3.3). Once it holds the instance it makes the launch's log folder, `logs\<guardian's pid>` beside the executables, and prunes the older launches to ten (`verbatim_process::make_launch_logs`), once, before any Core starts; makes `verbatim.log` there its own standard error (`verbatim_process::write_errors_to`), or stays on the one it was given when the folder or the file cannot be made; puts the folder in `VERBATIM_LOG_FOLDER`, as `folder:<path>` or `unmade` when it could not be made, in the environment every Core generation inherits; and starts its log (`verbatim_process::log::start`) last, so no thread runs while the environment changes (`logging-latency.md` 3.3). Each deliberate end, the session's among them, writes the log's closing line (`log::finish`).
- **Core** is `verbatim-core-rewrite.exe`, built from `crates/verbatim-core-shell`; `verbatim-app` stays whole until the deletion's order moves it ([the crate guide](../../books/dev/src/reference/crates/verbatim-core-shell.md)). Core refuses to run without `--guardian` and tells the user to run `verbatim.exe`, so there is one code path; the refusal and the panic hook are in `crates/verbatim-core-shell/src/main.rs`.
- The guardian passes Core its command line, environment and standard handles, inherited with no pipe, so no pipe can fill and block a thread that logs. Its standard error is then the launch's `verbatim.log`, so the guardian, every Core and the recording process write to that one file however Verbatim was started. Core refuses a missing or malformed `VERBATIM_LOG_FOLDER` as a start failure.
- `--guardian` carries handles inherited through `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` only: the Core page; the trace ring's section (section 2.3); events Core sets, `started`, `exiting` and `snapshot_wanted` (section 6); and events the guardian sets, `stop_quit`, `stop_replaced` and `snapshot_taken`. Core waits on each stop event with one threadpool wait, whose callback posts the stop to Core's inbox and nothing else, as an exit wait's does. `--extensions-off` is passed on the last restart only.
- **`started`** is set by Core's thread just before it serves its first turn, after the shell and the reducer are made (`shell::run_core`, before `serve_to_end`). It does not wait for the reducer's `Ready` effect, which needs the keyboard hook and a committed focus ([the crate guide](../../books/dev/src/reference/crates/verbatim-core-shell.md), "The effects"), because a focus read waits on an application, and the guardian judges Core, not applications. So the guardian needs nothing of the hook's build (Claude, 2026-12-08).
- The guardian sets its own error mode to `SEM_NOGPFAULTERRORBOX` before it starts Core: "The system does not invoke Windows Error Reporting", and "A child process inherits the error mode of its parent process" ([`SetErrorMode`](https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-seterrormode)), so Core and every child of Core inherit it (section 9).

## 2. Core's one panic path

**In Core, a panic anywhere ends Core, and the guardian restarts it** (Dickson): no thread absorbs a panic and nothing is rebuilt in place, because every thread of Core shares facts with the others and a restart is the one recovery whose result is known.

### 2.1 The busy stamp

Core's thread writes `reducer_busy` in the Core page: the raw `QueryPerformanceCounter` value as each wait returns, and 0 just before its next wait, so the stamp covers the whole turn: every step, every effect the shell applies (`Open`, `Check`, `Send`, `SendKeys`) and every `take`. Both stores are in `CoreShell::wait`; Core's thread also stores the stamp as it sets `started`, for its first turn (section 1). Reason: a turn's effects run on the same thread as its steps, so a stamp cleared before them would read 0 through a call stuck in an effect. Two relaxed stores per turn suffice, because no other data is published through it. The hook reads it to judge age ([containment](containment.md), section 3); the guardian reads it (section 6). It is the one record of Core's thread's liveness.

### 2.2 Ending Core

One function ends Core, `end(reason, reducer)`, run on Core's thread; it consumes the reducer, so no step can follow it:

1. **Core's unsent keys go out in order.** The reducer's unsent keys hold their places as one value, `Unsent::Whole(places) | Taken`: every write of them goes through one private change method of `UnsentKeys`, which takes them out, leaving `Taken`, runs the change and puts them back on return, so a panic that unwound through a change leaves `Taken` and a panic anywhere else leaves them whole (Claude, 2026-12-18). `Reducer::into_unsent_keys(self)` gives the keys when `Whole` and nothing when `Taken`, with the records as `Spent`, held until the process ends, and `end` sends every stroke and deferred transition of them, in order, in one `SendInput`. Core's process is the one sender of every key ([the rewrite's design](../../books/dev/src/reference/adr/0007-the-rewrite.md), "What Core may ask"), so no unsent key waits on another process. Reason: taking the reducer by value makes a second send, or a step after the send, impossible to write; torn unsent keys are never sent, since `Taken` holds nothing.
2. **The process ends** with `TerminateProcess` on itself, with the reason's `CoreEnd` code (section 8), the reducer still held, as `serve_to_end` holds it today, so no live child's pipe is dropped and logged as a stray. No other teardown runs, because the state that panicked cannot be trusted; the built Core writes no settings (`main.rs`, `read_settings`), so nothing is lost by it. Its children's pipes close with its process, and the guardian waits them out before the next Core starts (section 7).

`serve` returns why it stopped, one of a failed wait, a `ReleaseHeldKeys` taken from the inbox, or a panic caught on Core's thread, and `serve_to_end` hands that reason with the reducer to `end`. The three ways in:

- **A failed wait** of Core's port, or of the shell I/O thread's, which fails Core's wait, as built.
- **A panic on Core's thread.** The panic hook, still inside the panic, runs the crash handshake (section 9) and returns, so the panic unwinds to a `catch_unwind` that `serve_to_end` puts around `serve`, where the reducer is no longer borrowed. The panic hook no longer ends the process before unwinding on Core's thread.
- **A panic on any other thread of Core**, through `core_exit::restart(reason)`: the panic hook runs the crash handshake, then the thread posts `ReleaseHeldKeys` to Core's inbox and parks for good. Core's loop takes it between turns as a shell command, never as an input to `Reducer::step`, and calls `end`. It has no reply and no bound: a Core's thread that never takes it is stuck in a turn, which is a hang of Core's thread, judged by the guardian (section 6). Reason: a bound here would be a second judge of Core's thread's liveness.

The input that panicked is written alone as a one-line dump beside the minidump.

**The hook thread** cannot wait inside the hook procedure, because Windows holds every key system-wide while it runs. The procedure runs under `panics::catching` and returns at once: it swallows the key if this transition already posted a `Held` or `Deferred` report, since Core would send that key again from its unsent keys, and otherwise passes it; `HandedToCore`, a local of the call, records that ([containment](containment.md), section 3.3). It posts `WM_CORE_RESTART` to its own thread, whose message loop unhooks and only then calls `core_exit::restart`; the snapshot then lacks the hook procedure's frames, and the log has the panic's location. A `GetMessageW` error, or the loop ending for any reason but `WM_QUIT`, takes the same path.

A panic that recurs whenever the same input arrives therefore takes the whole path: a restart, the breaker's next restart, its last restart without extensions, then shutdown. Nothing is quarantined (Dickson). Prevention is [lints and unsafe](lints-and-unsafe.md)'s lints and generated tests.

### 2.3 The trace at Core's end

Core's end writes nothing of its own: the panic hook never touches the trace's ring, which removes a deadlock with, or a torn read of, a ring Core's thread is writing. The guardian takes the trace instead, from outside (Claude, 2026-12-04):

- The guardian creates the section that holds Core's ring, as it creates the Core page, and hands it to Core at launch; Core's thread is its one writer. Each process's ring is in a section its parent created ([the rewrite's design](../../books/dev/src/reference/adr/0007-the-rewrite.md), "The trace"), so Core's shell creates its children's ([the protocol's design](protocol.md), change 1).
- After Core's end, by panic, crash, fast-fail or hang alike, the guardian reads the trace's window from the section it holds and writes it beside the dump (section 9), and the trace's replay reads it from there. This is how the trace's "dump just before a process dies of a panic" is written for Core.
- Each record in the ring carries its length and a checksum, so the reader stops at a last record cut mid-write. Reason: the ring has one writer, Core's thread, and the snapshot may catch it mid-record; a self-checking record needs no lock or ordering between the writer and the guardian.

### 2.4 A hang

A turn of Core's thread that does not end is a defect. Past Core's step limit (section 6) the hook passes keys and the guardian begins judging; it sees `reducer_busy` stay nonzero and unchanged past that limit and its confirmations, writes a dump from outside, ends Core and restarts it (section 6).

### 2.5 What users hear

On a panic or a hang, Core ends with no sound of its own; the new Core plays the start sound, its reducer's first effect (`Effect::Play` from `Reducer::new`), then speaks the focus. There is no announcement of the restart. When the breaker stops Verbatim, nothing is heard (section 8).

## 3. Single instance, replacement and the end of the session

### 3.1 The instance pipe

One Verbatim runs per user and session, and its guardian holds the session's **instance pipe**, a named pipe that is both the instance and the one channel of a launch's request (Claude, 2026-12-08). It replaces the process-wide `ChangeWindowMessageFilter(WM_QUIT)` in legacy:old/verbatim-app/src/single_instance.rs (the security model's C6), and no window-message filter is added. Its rules:

- **The name is `\\.\pipe\Verbatim-<session id>-<user SID>`.** Pipe names are one list for the whole system ([Pipe Names](https://learn.microsoft.com/en-us/windows/win32/ipc/pipe-names)), so the session id (`ProcessIdToSessionId`) and the user's SID make it one per user and session; a copy under another account, such as the secure desktop's in the installation phase, has its own.
- **The guardian creates it with `FILE_FLAG_FIRST_PIPE_INSTANCE` and one instance.** "If you attempt to create multiple instances of a pipe with this flag, creation of the first instance succeeds, but creation of the next instance fails with `ERROR_ACCESS_DENIED`" ([`CreateNamedPipeW`](https://learn.microsoft.com/en-us/windows/win32/api/namedpipeapi/nf-namedpipeapi-createnamedpipew)), so exactly one of any number of launches creates it. Reason: creation is the atomic test-and-take that a mutex gave, with no second object to keep in step.
- **The guardian holds it until its process ends**, never closing it earlier. "An instance of a named pipe is always deleted when the last handle to the instance of the named pipe is closed" (the same page), and "an instance of a named pipe may have more than one handle associated with it" (the same page): a client's handle is one too. So a launch closes its own handle before it waits for the holder's exit (section 3.3), and the guardian's is then the instance's last handle: the name frees when the guardian ends, whether it exits, crashes or is terminated, and no launch can take it while the guardian's generation lives. Reason: the name's lifetime is its holder's, with no creator separate from the holder.
- **One instance, so one request at a time.** A launch finding it connected gets `ERROR_PIPE_BUSY` ([Named Pipe Client](https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipe-client)).
- **Its security descriptor** grants read and write to the guardian's user only, and its SACL carries a mandatory label at the guardian's own integrity level with `SYSTEM_MANDATORY_LABEL_NO_WRITE_UP` and `SYSTEM_MANDATORY_LABEL_NO_READ_UP`: "A principal with a lower mandatory level than the object cannot write to the object" and "cannot read the object" ([`SYSTEM_MANDATORY_LABEL_ACE`](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-system_mandatory_label_ace)). So a lower-integrity process can neither send a request nor read an answer, and cannot stop a higher-integrity Verbatim through it. It is created with `PIPE_REJECT_REMOTE_CLIENTS`, "Connections from remote clients are automatically rejected" (`CreateNamedPipeW`). The build's tests show a lower-level launch refused, since that the creator may label its object at its own level is taken from [Mandatory Integrity Control](https://learn.microsoft.com/en-us/windows/win32/secauthz/mandatory-integrity-control) ("objects you create receive your integrity level") rather than stated for an explicit label.
- **The answer goes back on the connection that asked**, so it reaches only the launch that asked, and a launch that dies takes its connection, and any answer to it, with it. Reason: no answer outlives its request, so none can answer a later one.
- **The guardian decides each request from its own phase**, on its one thread, because it alone sees that phase in order; no event tells a launch the guardian's state, since two state events set and cleared in turn could be read between the two writes, both clear or both set.

The pipe is message-type and overlapped, its one event in the guardian's wait. The messages are one byte each: the launch's `Replace`, and the guardian's `Declined` or `Replacing`.

### 3.2 The running guardian's side

The guardian's instance pipe is one value, `Instance` (section 13):

- `Listening`: a `ConnectNamedPipe` is pending. Its completion, or `ERROR_PIPE_CONNECTED`, which "can happen if a client connects in the interval between the call to `CreateNamedPipe` and the call to `ConnectNamedPipe`. In this situation, there is a good connection" ([`ConnectNamedPipe`](https://learn.microsoft.com/en-us/windows/win32/api/namedpipeapi/nf-namedpipeapi-connectnamedpipe)), makes it `Asked` with a deadline 1 second on, and starts a read (Claude, 2026-12-08).
- `Asked { deadline }`: the request read is decided by the phase (section 3.3), into `Declined` or `HandingOver`.
- `Declined { deadline }`: the answer is written, and the guardian waits for the launch to close its end.
- At the launch's close, a failed read, or the deadline, from `Asked` or `Declined`, it calls `DisconnectNamedPipe` and `ConnectNamedPipe` again, which the reuse of an instance requires (the same page), and is `Listening`. Reason: the deadline bounds a launch that connects and never writes or never closes, so one stuck launch cannot hold the one instance; it is acted on when it passes, as the disconnect.
- `HandingOver { launch }`: before it answers `Replacing`, the guardian reads the launch's pid with `GetNamedPipeClientProcessId`, documented for a handle `CreateNamedPipe` made ([`GetNamedPipeClientProcessId`](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-getnamedpipeclientprocessid)), opens it for `SYNCHRONIZE`, and keeps it only if it was created before the connection, as a launch checks its holder. It then keeps the connection and does not listen again, because a disconnect discards an answer the launch has not yet read (`an_unread_answer_is_kept_by_the_connection_and_lost_at_a_disconnect` in `crates/verbatim-process/src/guardian/pipe.rs`; Claude, 2026-12-09), so the launch's close leaves nothing to delete but the guardian's handle, and a later launch's open fails by one of step 2's paths. The launch's process handle is in the guardian's wait, so the guardian sees the launch's death in order (section 3.3); its exit makes the instance `Listening` again. A launch whose process cannot be opened is answered `Declined`, since its death could not be seen.

### 3.3 Launch rules

A launch that fails at any step below writes why to the standard error it was given and shows the same in a message box, as NVDA does when it cannot end the running copy (`nvda.pyw` 158 to 166): plain words first, then the detail with the system's code, both written from one value (`Failure` in `launch.rs`). Reason: started from a shortcut or at sign-in, its standard error has no console, or one that closes with it. The launch's handles are closed first, since the box stays until it is dismissed. A process whose window station is not interactive is refused before its launch, with no box, as nobody could answer one; nothing else suppresses a box. An instance pipe's name that cannot be read is such a failure too.

A launch, in order:

1. **Create the instance pipe.** Success: it is the guardian; it starts. `ERROR_ACCESS_DENIED`: the name is held; step 2. Any other error: it fails.
2. **Open it** with `CreateFileW` for reading and writing, recording the time just before the open.
   - Opened: step 3.
   - `ERROR_ACCESS_DENIED`: the holder is at a higher integrity level, or under another account's descriptor. The launch fails, starting nothing.
   - `ERROR_PIPE_BUSY`: another launch's request is being answered. It calls `WaitNamedPipeW` with the replacing limit (section 12), the documented client's way to wait for an instance ([Named Pipe Client](https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipe-client)), then starts again at step 1, or, if the wait fails or times out, fails.
   - `ERROR_FILE_NOT_FOUND`: the holder ended between steps 1 and 2; start again at step 1.
   - Any other error: it fails.
3. **Check the holder, before trusting any answer from it**. It reads the server's pid with `GetNamedPipeServerProcessId` on its handle, opens the process for `SYNCHRONIZE`, `PROCESS_TERMINATE` and `PROCESS_QUERY_LIMITED_INFORMATION`, and keeps the handle only if the process's creation time is before the recorded time, since a pid freed after the open can only name a process made later. On that handle it reads the image's path (`QueryFullProcessImageNameW`). A holder whose image is the same `verbatim.exe` path as the launch's own is a genuine Verbatim, at any integrity level, and is asked at step 4. A holder whose image differs is a squatter: it is logged as a defect and ended with `TerminateProcess`, and the launch waits 2 seconds for its exit and for the processes it started, and starts again at step 1, taking the name. Reason: anyone can compute the name and create it first, so an answer is worth only what its sender is, and the image tells Verbatim from anything else. A launch below a genuine holder's level fails at step 2. A squatter it cannot end, or a holder whose pid, open, creation time or image cannot be read, fails the launch. Microsoft's page describes the handle `GetNamedPipeServerProcessId` takes as one `CreateNamedPipe` made ([`GetNamedPipeServerProcessId`](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-getnamedpipeserverprocessid)), so the build's first test is this call on a client's handle.
4. **Ask.** It writes `Replace` and reads the answer:
   - `Declined`: the guardian could not check the launch's process (section 3.2) and runs on. The launch fails, and its box says that the running Verbatim is still running. Reason: a user who asked for a restart did not get one.
   - `Replacing`: it closes its pipe handle, since `Answer::Replacing` consumes its `Client`, so it holds only the holder's process handle; it waits on that, and at the holder's exit starts again at step 1, its crash count at zero. Reason: a handle it kept would keep the old instance alive past the old guardian, and its own create at step 1 would fail.
   - The connection closed with no answer: the holder ended, or dropped a request it was too slow to read; it starts again at step 1.
   - A request that cannot be sent or answered otherwise, or a failed wait for the exit: it fails.
5. **An unresponsive holder.** If the answer and then the holder's exit do not both come within one replacing limit (section 12), counted from the request, the launch terminates the holder, whose kill-on-close job ends everything left, waits 2 seconds for its exit and for the processes it started, and starts again at step 1. Reason for waiting on those: the job ends them only as the holder's handles close, so its Core exits after it, a few milliseconds later and longer under load, and until then holds the control pipe a new Core must create first. The launch lists them from a snapshot of every process, keeping one only if created after the holder and before the snapshot, since the holder's pid is unique only while the launch holds its handle; their own children are not waited for, as none holds a name a new generation needs. One still there at the bound is logged and left. A holder it cannot end fails the launch.

The running guardian decides `Replace` by its phase (section 8 names the phases):

- **Starting**: `Replacing`, and the instance is `HandingOver`. Core, which has not reported its start, is ended at once with the guardian's code, with no dump and uncounted, and the phase is `Ending { then: Restart }`. Reason: a user must always be able to restart a Verbatim stuck as it starts by launching it again, and a start judged hung only after 14 seconds, followed by a restart that may stick again, would leave every launch declined meanwhile.
- **Running**: `Replacing`, and the instance is `HandingOver`. It sets `stop_replaced` and becomes `Stopping { then: Restart }`, the restart uncounted: Core stops with no exit sound, closes its children's pipes and exits, and the guardian waits out the generation (section 7).
- **Stopping, ending a dead generation, or awaiting the end of the session**: `Replacing`, and the instance is `HandingOver`; the phase is unchanged.

One rule decides at a generation's end (Claude, 2026-12-08): while the instance is `HandingOver`, the guardian clears the screen reader flag and exits, whatever the phase's `then`; otherwise it does what `then` says. So whether a launch is taking over is the instance's fact alone, and what to do if none does is the phase's alone. If the launch's process exits while `HandingOver`, the launch that asked has died; the instance is `Listening` again, and the phase's `then` holds: after a replacement from `Running`, a new Core, uncounted. A launch that dies after the guardian has exited leaves no Verbatim, as any crash at start does.

So every old process is gone before the new Core starts: the name frees only at the old guardian's end, which comes after its generation's (section 7).

### 3.4 The sequences that test it

- **Two launches at once, none running.** Both create; exactly one succeeds. The other opens it, or waits while it is busy, and asks; the new guardian is `Starting`, ends its Core and hands over. One Verbatim, the second's.
- **Two launches while one runs.** The first connects and is told `Replacing`; the second gets `ERROR_PIPE_BUSY` and waits. At the old guardian's end both start again at step 1: one creates, and the other's request reaches a `Starting` guardian, which hands over to it. One Verbatim, a new one.
- **A launch while the guardian changes phase.** The guardian's one thread takes the request and the phase change in some order from its one wait, and decides by the phase it holds at the request's turn; either order is a reachable answer, and no answer is read between two writes.
- **A launcher dying mid-request.** Before the request is read, the read fails and the guardian listens again. After `Declined`, the write or the read fails and it disconnects and listens again. After `Replacing`, its process's exit, in the guardian's wait, ends `HandingOver`: the guardian disconnects and listens again, and the phase's `then` restarts Core once the generation is gone. No answer is left for a later launch.
- **A medium and an elevated launch.** Medium running and an elevated launch: the holder's image is Verbatim's, so the elevated launch, which may write to a medium object, asks and replaces it. Elevated running and a medium launch: the medium open fails with `ERROR_ACCESS_DENIED`, and so does the launch. Both at once with none running: whichever creates first runs; an elevated launch that loses asks a `Starting` guardian and replaces it, and a medium launch that loses is refused at step 2.
- **The creator exiting.** The creator is the holder, and the launch it answered `Replacing` has closed its handle, so the instance is deleted with the holder and the launch's create at step 1 succeeds.

### 3.5 The end of the session

The guardian owns a **hidden top-level window**, because a message-only window "does not receive broadcast messages" ([Window Features](https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features)). It raises the screen reader flag at its start and clears it at its exit, and takes over legacy:old/verbatim-app/src/screen_reader_flag.rs's reading of `WM_ENDSESSION`, which reads only `wParam` today. Its session mark is one value, `Going | MayEnd`:

The mark is the one record that the session may be ending; nothing else holds it. It is read twice: at Core's exit, where a crash while `MayEnd` is not counted, and at a generation's end, where `MayEnd` turns a `Restart` into `AwaitingSession`.

- **`WM_QUERYENDSESSION`**: it answers yes and becomes `MayEnd`. While `MayEnd`, a Core exit is not counted, and its generation is waited out (section 7); at the generation's end the guardian awaits the session instead of starting a Core.
- **`WM_ENDSESSION` with `wParam` true and `ENDSESSION_CLOSEAPP` clear in `lParam`**: the session is ending; "the session can end any time after all applications have returned from processing this message" ([`WM_ENDSESSION`](https://learn.microsoft.com/en-us/windows/win32/shutdown/wm-endsession)). It clears the flag, writes its recording's `stopped` line, its log's last lines and its closing line (`log::finish`), and exits, whether or not Core still runs; kill-on-close ends the generation. "Applications should perform any required cleanup while processing `WM_ENDSESSION`" ([Shutting Down](https://learn.microsoft.com/en-us/windows/win32/shutdown/shutting-down)), and one with no visible window, such as this, is "automatically terminated" if it does not respond "within 5 seconds" ([Shutdown Changes for Windows Vista](https://learn.microsoft.com/en-us/windows/win32/shutdown/shutdown-changes-for-windows-vista)). The log's end waits at most 1.1 of them and gives up silently, and the `stopped` line goes into room its segment keeps, with no wait on another thread. Clearing the flag comes first, as a flag left set outlives the session; it tells every window, so a window that does not answer can use up the time, and Windows then ends the guardian with its last lines lost and the sign-out not held up further (Claude, 2026-12-17).
- **What the others do at that moment.** Windows tells processes by shutdown level, and all of Verbatim's have the default one ([`SetProcessShutdownParameters`](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-setprocessshutdownparameters)), so nothing orders Core's message and the guardian's. Nothing of Verbatim's waits on another here:
  - Core's hidden frame is wxWidgets', which answers yes and, at `WM_ENDSESSION`, runs the GUI's exit and then C's `exit(0)` (`wxApp::OnEndSession`, `src/msw/app.cpp` 727 to 748 at 3.3.3). It writes no closing line. If that comes first, the guardian reads a Core that stopped, waits out its generation and exits by its ordinary end, or at its own `WM_ENDSESSION`, whichever is first; if the guardian is first, its job ends Core and the readers.
  - The recording process has no window, so it is told nothing. It wakes at the guardian's end and finalizes until it is done or Windows ends it with the session; `verbatim-recorder.exe --finalize` finishes the folder afterwards (`books/dev/src/explanation/design/recording.md`, "The recording process").
- **`WM_ENDSESSION` with `wParam` true and `ENDSESSION_CLOSEAPP` set**: Restart Manager is closing it, "when the application is using a file that needs to be replaced, when it must service the system, or when system resources are exhausted", and "the application must shut down" (the same page, which says to test `lParam` "using a bit-wise operation"). It exits as at a quit: it sets `stop_quit`, becomes `Stopping { then: Exit }`, waits out the generation and exits. It registers no restart, as NVDA registers none and exits on any end of session (`nvda/source/core.py` 662 to 679).
- **`WM_ENDSESSION` with `wParam` false**: the end was cancelled. It becomes `Going`; if it is `AwaitingSession`, the one rule at a generation's end decides again: a launch that asked meanwhile takes over, else it starts a new Core, uncounted, because Windows ended the last one; if a generation is still ending, its `then` decides at its end, now reading `Going`.

A crash just before a sign-out: Core crashes while the mark is `Going`, the crash is counted, and the phase becomes `Ending { then: Restart }`. `WM_QUERYENDSESSION` then makes the mark `MayEnd`. At the generation's end the guardian reads the mark, finds `MayEnd`, and becomes `AwaitingSession`, so no Core starts during the sign-out; `WM_ENDSESSION` then ends the guardian, or, cancelled, starts the Core.

## 4. The Core page

It holds only what a kernel object cannot carry, each field with one writer:

- **`reducer_busy`** (u64): written by Core's thread (section 2.1), read by the hook and the guardian. It is memory because the hook reads it on every key, and an event set on every turn would cost a system call on the event path; relaxed ordering suffices, since readers act only on its value or change.
- **The crash record**: the faulting thread's id, the address of the `EXCEPTION_POINTERS` or 0, and a reason code, written once by the thread that claims it through a process-local `OnceLock`, and read only after `snapshot_wanted` is signalled, whose `SetEvent` and wait order the write before the read.

Nothing else is shared: Core's progress is the `started` and `exiting` events, commands are events, exits are process handles. The guardian uses the crash record only as an argument to `MiniDumpWriteDump`, so a corrupt page can at worst give a poor dump.

## 5. Jobs, and learning that processes have exited

- The guardian creates each generation job with `KILL_ON_JOB_CLOSE` and `BREAKAWAY_OK`, and starts Core inside it with `PROC_THREAD_ATTRIBUTE_JOB_LIST`, so Core is never outside it, running or not. `PssCaptureSnapshot`'s clone of Core's address space is a process, created in Core's job unless the snapshot asks to break away, which the job must allow (a test reads both: `crates/verbatim-process/src/guardian/snapshot.rs`); broken away, the clone is no process of the generation, so the generation's wait does not wait for it and its end cannot kill it before the dump is written. Nothing else in the generation asks to break away, so every process of the generation runs in it. The clone has no handle but the snapshot's, which the guardian frees once its dump is written; if the guardian dies first, the clone ends with the guardian's process, which a test shows (`snapshot.rs`). **If the guardian dies**, every one of them dies with it, mid-call (Dickson), because keeping Core alive without its guardian would need a second owner of the single instance and the restart. The next launch creates the freed instance pipe with no old child left.
- **Each child's job nests inside it.** Core's shell creates one per child it launches, starting the child with `PROC_THREAD_ATTRIBUTE_JOB_LIST` (`verbatim_process::launch_kept`), and holds it in its resource table ([the protocol's design](protocol.md), change 1). A process in a job is placed "in every job in the job chain of its parent process", and "When a job in a job hierarchy is terminated, the system terminates processes in that job and all of its child jobs" ([Nested Jobs](https://learn.microsoft.com/en-us/windows/win32/procthread/nested-jobs)); a test asserts `IsProcessInJob(child, generation job)` for a launched child. The jobs have no `KILL_ON_JOB_CLOSE`; Core ends a child that has not exited at its shutdown limit with `TerminateJobObject`, its `EndChild` effect. So when Core dies, no reader is killed at once: each finds its pipe to Core closed and starts its clean shutdown, which the guardian waits for (section 7). The hosts' sandbox jobs keep kill-on-close and die with Core, since a host holds no connection to an application.
- **No memory cap** on Core or a reader: caps come back once the product is near complete and its real use can be measured (Dickson, 2026-12-15; [resilience](../roadmap/resilience.md)).

Every exit is learnt from **process handles**, never from job messages, whose delivery Windows does not guarantee. When a Core has exited, the guardian reads the generation's process list, opens each process with `SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION`, keeps it only if `IsProcessInJob` confirms it (a pid reused between the list and the open names another process), reads its image name to class it as an outpost, the listener or other, and waits on the handles in its own `MsgWaitForMultipleObjectsEx`. At most 56 process handles are in the wait at once, leaving the rest of its 63 for the guardian's own; as each exits, its exit code is logged, its handle closed, and the next process of the list opened in its place, the list read again when it runs out. Reason: refilling as each exits means one process that never exits holds one place, not the others' turn.

From those exits it judges when the generation is gone, and so when the next Core may start (section 7).

## 6. Hang detection

The guardian judges Core's thread alone, from `reducer_busy`: Core's thread makes no call into an application, its effects being window functions, pipe writes and posts (`crates/verbatim-core-shell/src/shell.rs`), so a stuck turn is a defect a restart alone recovers.

- **The mode**: the step-limit judgement is not turned on in normal use until the longest legitimate turns (a terminal flood's diff, the largest focus and text inputs) are measured under the limit, since the guardian cannot tell a slow turn from a stuck one. The mode is one value of `CoreRun`, `Judging`: `Off`, or `On(StampWatch)`, set once as each Core starts; `On` only when `verbatim.exe` is started with `--judge-steps`, which the end-to-end harness and developers pass, and `Off` otherwise (Claude, 2026-12-08). While `Off` the guardian keeps no stamp state and sets no reading timer, so it never wakes for a judgement it will not make.
- **The reading**: while `On`, the guardian wakes periodically, once per step limit, 1 second, whether Core is busy or idle, and reads the stamp. The timer is its wait's timeout, on `QueryUnbiasedInterruptTime`, which leaves out sleep and hibernation. Reason: a periodic read needs no event from Core, so Core's thread pays nothing per turn for the guardian, and a turn that starts from idle is seen at the next read with no hand-off.
- **The limit**: Core's step limit, 1 second, the one limit the hook's bypass also applies ([containment](containment.md), section 3), so a turn longer than it is a defect, and a legitimate turn this build measures over it is reported as a budget overrun. The startup and exiting judgements are on in normal use, since their limits are not step lengths (Claude, 2026-12-08).
- **Stuck** only after four reads of one nonzero value: the first sees it, the second finds it past the step limit, and two more confirm it, so a hang is judged 3 to 4 seconds after the turn began. A changed value, or 0, starts again. A resume (`PBT_APMRESUMEAUTOMATIC`) discards the reads under way. Reason: the guardian judges only what it saw while awake, so a sleep, a paused virtual machine or Modern Standby's throttling gives the thread a fresh limit and its confirmations.
- **Starting**: Core not `started` within the startup limit of its creation is a hung start. Before `started`, Core reads one file, creates a port and starts one thread, none of which waits on another process; everything after is a turn, judged by the stamp. The limit is the longest start this build measures, plus a margin: about 14 seconds until then (Claude, 2026-12-08).
- **Exiting**: Core not exited within about 15 seconds of `exiting`, or of a stop event the guardian set, is hung.
- **A debugger** attached to Core (`CheckRemoteDebuggerPresent`) suspends judging.
- **Not judged**: Core's shell I/O thread, whose turn waits on nothing ([containment](containment.md), section 6), and the speech reducer, whose turn is posts to and from Core's shell and frames from its hosts ([the protocol's design](protocol.md), change 11). The thread that calls into an audio driver is the speech reducer's audio thread; the build measures how often a driver call stalls there, and a watch on that thread alone is designed only if the measurement shows stalls.
- **Events of each Core**: `started`, `exiting` and `snapshot_wanted` are made anew with each `CoreRun`, so a set left by a dead Core cannot end the next one's `Starting`.

A hang means: snapshot Core, terminate it, count a crash and restart (section 8), then write the dump from the snapshot (section 9).

## 7. A dead Core's generation ends before the next Core starts

An application's new outpost starts only after the old outpost serving it has exited, so two Verbatim processes never talk to one application through UIA, a timed-out request still queued in the application included (`books/dev/src/reference/uia-bugs.md`). So after Core's exit the guardian ends Core's whole generation and starts the next Core only once it is gone:

- **The clean wait.** Core's children's pipes close with Core's process, so each reader runs its ordinary clean shutdown ([containment](containment.md), section 5). The guardian waits until the generation job is empty or the readers' shutdown limit passes (section 12). The readers keep no limit of their own once Core is gone, so the guardian holds this one timer.
- **The end.** It then calls `TerminateJobObject` on the generation job, waits on every process of it by handle (section 5), and starts the new Core only when all have exited, up to a bound of 2 seconds, the same `TERMINATED_BOUND` Core applies to a child it ended (section 12). Reason for the bound: `TerminateProcess` "stops execution of all threads within the process and requests cancellation of all pending I/O. The terminated process cannot exit until all pending I/O has been completed or canceled" ([`TerminateProcess`](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-terminateprocess)), so a process whose driver never completes an I/O stays unsignalled. At the bound the guardian logs each process still there, by pid and image, as a defect, closes its handle, and starts the new Core; no thread of it runs again, so it can neither call into an application nor touch a pipe. Reason for closing: a handle kept for a process that may never exit would have no ending. The same bound holds Core's own exit after the guardian terminates it at a hang.
- **Every end of a dead Core takes this path**: a crash, a hang (the guardian terminates Core first), a panic, an end from Task Manager, the breaker's last end, and a Core exit while the session may be ending, whose generation is waited out before a cancelled end of session restarts Core (section 3.5). The guardian's own death and a confirmed end of session are kill-on-close's (section 5).
- **A clean exit takes the same path after Core's exit.** At a quit, a replacement or `CoreEnd::StartFailed`, Core closes its children's pipes and exits; the guardian waits for the job to empty under the same clean wait, then ends the job and waits it out as above. Reason: Core waiting out its children before its own exit would outlast the 15-second exiting limit (section 6) while the shutdown limit is 21 seconds, so a quit with a hung outpost would be judged a hang.

So a new Core never meets an old child, and no hold, event or table about old children is kept by Core. Within one generation, Core's reducer orders an address's outposts: the re-run starts only at the old child's exit ([the protocol's design](protocol.md), change 1).

**The cost**: the clean wait, the end and the bound come before the new Core's start, rather than overlapped with it. In the common case old children exit in the measured 4 to 443 ms (median 15). A reader stuck in a hung application's call costs the whole clean wait and up to the 2-second bound: about 23 seconds of silence in the skeleton, accepted only until the product phase brings the 1-second shutdown limit, and up to 3 seconds from then. A hang adds the guardian's confirmation and Core's own termination before these.

## 8. Restarting Core, and the restart breaker

**Core's end** is one type, `CoreEnd`, in `verbatim_protocol::peer::end` beside `ReaderEnd`, with one code each, the codes as built kept: `Stopped` 0, a quit or a stop event obeyed; `Defect` 3, a failed wait; `Panicked` 4, a panic on any thread; `StartFailed` 7, a start that cannot succeed on a retry (the main thread's failures before Core's thread, which exit 1 today, and later the GUI's failure to start, [containment](containment.md), section 1.4); and `NoSpeech` 9, the synthesizer's failure ([the protocol's design](protocol.md), change 11). The guardian parses Core's exit code once, as `ChildEnd::parse` does, into `CoreExit`: `Ended(CoreEnd)`, `EndedByGuardian` (its own code at a hang's termination), `Crashed(code)` for an `NTSTATUS` of warning or error severity, `Unknown(code)`, such as Task Manager's 1, or `Unread` when Windows will not give the code (Claude, 2026-12-08).

**The guardian's phase** is one value, `Phase` (section 13), and each exit is judged by it:

- `Starting` and `Running`: an `Ended(Stopped)` is a quit from Core's menu or the control plane: `then` is `Exit`. `Ended(StartFailed)`: Verbatim fails to start: `Exit`, with no restart. Any other exit, while the session mark is `Going`, counts a crash in the breaker as it is taken: `Restart`, or `Exit` on the third. While `MayEnd`, an exit is not counted, and `then` is `Restart`; the mark is read again at the generation's end (section 3.5).
- `Stopping { then }`, entered as the guardian sets a stop event, or as Core sets `exiting`, which is `then: Exit`, since Core sets it only as its quit begins; an exit that wakes the guardian before it has seen `exiting` reads the event first, so the wait's order does not change the judgement: any exit, whatever its code, keeps the `then` set when the stop was: `Exit` for a quit, `Restart` for a replacement, which counts nothing. Reason: a crash racing the stop is still an end the guardian asked for, so it is not counted, and no Core starts that the next launch would kill.
- `Ending { then }`: Core gone and its generation waited out (section 7). At its end, in order: while the instance is `HandingOver`, the guardian exits (section 3.3); on `Exit`, it exits; on `Restart`, it reads the session mark, and starts a new Core while `Going`, or is `AwaitingSession` while `MayEnd`.
- `AwaitingSession`: a restart held at a generation's end while `MayEnd`; `WM_ENDSESSION` decides (section 3.5).

**The restart breaker** counts abnormal exits over 120 seconds, NVDA's window:

- after the first, a normal restart;
- after the second, the last restart, with `--extensions-off`; the saved settings are read as usual, since loading and applying them never panics;
- on the third, no restart: the guardian logs the history, waits out the generation (section 7), clears the flag and exits. No sound and no message box (Dickson); the log says why Verbatim stopped.

The count lives for the guardian's life; starting Verbatim again starts a new count.

## 9. Dumps written from outside Core, and Windows Error Reporting

- **On a crash or a panic**, Core's unhandled-exception filter, or the panic hook on any thread but the hook thread, claims the crash record through the `OnceLock` (a second crashing thread waits forever), fills it, sets `snapshot_wanted` and waits up to 2 seconds. The guardian takes `PssCaptureSnapshot`, which takes milliseconds, sets `snapshot_taken`, waits for Core's exit (ending it after 2 seconds), restarts, and only then writes the minidump from the snapshot on its one low-priority dump thread, which writes the dumps one at a time in order, since the debug help library's functions are single-threaded ([`MiniDumpWriteDump`](https://learn.microsoft.com/en-us/windows/win32/api/minidumpapiset/nf-minidumpapiset-minidumpwritedump)), because the dump takes hundreds of milliseconds and would break the 1-second budget. A snapshot that fails is logged as a defect with its error, `snapshot_taken` is set all the same, and no dump is written. Microsoft's page names neither the handle's access rights nor whether the target is suspended ([`PssCaptureSnapshot`](https://learn.microsoft.com/en-us/windows/win32/api/processsnapshot/nf-processsnapshot-psscapturesnapshot)), so the build tests both.
- **A native exception** in Core: after the handshake, the filter ends the process with `TerminateProcess` and the exception's code, so the guardian reads `Crashed(code)`; the unsent keys are not sent, since a native fault leaves no state worth trusting (Claude, 2026-12-08).
- **On a hang**, the guardian snapshots with no record.
- **What it holds**: the snapshot's threads and stacks, with the trace's window written beside it from the ring's section (section 2.3).
- **Where**: `dumps\core-<UTC time>-<Core's pid>-<reason>.dmp`, the time to the millisecond, and the pid keeping apart the dumps of Cores that end within one millisecond, keeping the 10 newest; the default kept on users' machines is set in the installation phase. The guardian joins its dump thread before it exits.
- **A fast-fail**, such as a double panic's abort, "appear[s] as a second chance non-continuable exception with exception code 0xC0000409", and "no exception handlers are invoked" ([`__fastfail`](https://learn.microsoft.com/en-us/cpp/intrinsics/fastfail)). Core inherits the guardian's `SEM_NOGPFAULTERRORBOX` (section 1), under which "The system does not invoke Windows Error Reporting" ([`SetErrorMode`](https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-seterrormode)). Whether that holds for a fast-fail is not stated there, so the fast-fail scenario of section 11 checks that Core restarts from its exit as for any crash; that no dialog appears is seen only on a live desktop, which the process tests do not watch. Such a crash cannot be dumped from outside; its trace is still read from the ring's section.

## 10. The 1-second silence budget

Measured from Core's death to the first audio frame of the focus utterance, after a panic with no reader stuck (decided: 1 second, no announcement; the best case). A hang adds its detection, about 3 seconds, and a stuck reader the clean wait and the 2-second bound (section 7); those are figures of their own, not inside this budget.

- At Core's start, Core's shell launches the listener, Verbatim's own outpost and the unassigned outposts, and the speech reducer opens the WASAPI device and starts its synthesizer host while Core starts; facts outposts report wait in Core's port, as now.
- The budget includes the old generation's end (section 7), the guardian's launch (about 15 ms, to be measured), Core's startup and the speech reducer's start.
- Whether the focus waits for the start sound, which plays on its own earcon lane, is checked in the measurement and reported, not changed here.
- If the measured cold start exceeds 1 second, the figures go to Dickson rather than being worked around.

## 11. How the harness and developers launch things

- Developers run `target\debug\verbatim-guardian.exe` (`verbatim.exe` once renamed, section 1) and attach a debugger to `verbatim-core-rewrite.exe`, which the guardian then does not judge.
- The end-to-end harness launches the guardian (`verbatim-guardian.exe` until renamed, section 1) with `--judge-steps` through the agent, so its hang scenario is judged (section 6). `verbatim-core-rewrite.exe` joins the staged and crash-dump images and `dumps\core-*.dmp` is collected; Core's pid comes from the control-plane status; a scenario that injected no fault fails on any abnormal exit of Core.
- The developer endpoint gains `InjectFault`, in the developer endpoint only and never in a release build's control plane, so no outside client can crash Verbatim: a panic on Core's thread, a panic in Core's shell I/O, a Core crash, a Core fast-fail, and a Core hang injected while Core is idle, so it starts from idle (section 6). New scenarios pin the restart after a panic on Core's thread, in Core's shell I/O and on another Core thread, the held keys released before it, its time to speech, the fast-fail's restart with no dialog, the hang from idle, and the breaker. Each gets its row in `books/dev/src/reference/test-coverage.md`, and `cargo xtask e2e-durations` runs after its GitHub run.

## 12. Timeouts

Decided by Dickson on 2026-11-05. The rule: every limit is longer than everything inside it, plus a margin.

- **One UIA request**: 10 seconds (`verbatim_uia::TRANSACTION_TIMEOUT`); the connection timeout stays 2 seconds.
- **A request's due**: Core's own bound on its wait; a reader never times out a request ([the rewrite's design](../../books/dev/src/reference/adr/0007-the-rewrite.md), "Messages"). A due that ends Core's wait ends no call: the call runs on in a `Withdrawn` request, or in a worker abandoned at the foreground stop.
- **A reader's clean shutdown**: up to 1 second, decided by Dickson on 2026-11-06 and built with the product phase's outpost retirement; 21 seconds until then. It is one constant, `SHUTDOWN_LIMIT`, which moves from `crates/verbatim-core-rewrite/src/machinery/reducer.rs` to `verbatim_protocol::peer`, beside `MOST_ABANDONED`, and which Core's reducer and the guardian both read. To fit, a program stops at its next call boundary; the MSAA call in flight is cancelled through COM (`CoCancelCall`, with cancellation enabled on each worker), as is the call of a worker abandoned at the foreground stop, so fewer threads stay inside a hung application; and abandoned workers are still joined, each now waiting on at most one 10-second request. The listener's clean shutdown has the same bound: its reads stop at their next call boundary and its abandoned reading workers are joined.
- **The guardian's clean wait for a dead Core's generation**: the readers' shutdown limit, after which it ends the job (section 7).
- **A terminated generation's exit**: 2 seconds, until the build measures the exit time after termination (Claude, 2026-12-07), one constant, `TERMINATED_BOUND`, which moves beside `SHUTDOWN_LIMIT` and which Core's shell and the guardian both read, after which the guardian logs what is left and starts the new Core (section 7).
- **A request's connection**: 1 second from its connection to the launch's close (section 3.2).
- **Replacing a running instance**: the old guardian's longest path after it answers `Replacing`: the exiting limit (15 seconds), Core's termination bound (2), the clean wait (the shutdown limit) and the generation's bound (2), plus a margin of 5 for its dump threads and its own exit: about 45 seconds while the shutdown limit is 21 seconds, and 25 seconds when it is 1 second (section 3.3). A stuck Core's thread is inside it: the exiting limit judges Core whether or not the step-limit judgement is on.
- **Startup judged hung**: Core's longest measured start to `started` plus a margin, about 14 seconds until it is measured (section 6). **Exiting judged hung**: about 15 seconds.

## 13. What the types hold

The guardian, and what it adds to Core's shell, take the shell's patterns: a lifecycle is one enum whose variants carry only what is valid in them, as `table::Entry` is; an obligation is a value consumed by its one discharge, whose drop is the answer or the defect, as `Open` and a launch's `Reply` are; and a value from Windows is parsed once into a type that names the miss, as `ChildEnd::parse` does. They are plain enums and structs, and their tests are scripted, never generated (Claude, 2026-12-08).

### 13.1 Lifecycles

In the guardian's crate, `verbatim-guardian`:

- **`Phase`**: `Starting { core: CoreRun, deadline }`, `Running { core: CoreRun }`, `Stopping { core: CoreRun, deadline, then: Then }`, `Ending { generation: DeadGeneration, then: Then }`, `AwaitingSession`. `CoreRun` holds Core's process handle, the Core page's view, Core's events and its one `StampWatch`, so a phase with no Core holds none of them.
- **`Then`**: `Restart`, `Exit`: what the guardian does at the generation's end if no launch is taking over (section 3.3), the session mark read then. A crash is counted in the breaker as Core's exit is taken, so `Then` carries no count.
- **`Breaker`**: the times of the abnormal exits within its 120-second window; the next start's arguments are read from it.
- **`Judging`**, in `CoreRun`: `Off`, `On(StampWatch)`. **`StampWatch`**, of `reducer_busy`: `Idle`, `Busy { value }`, `Confirming { value, read: First | Second }`, each moved by one periodic read. Whether the reading timer is in the wait is read from `Judging`, never stored.
- **`DeadGeneration`**: the job's handle and its wait, **`GenerationWait`**: `CoreExiting { core, bound }`, after the guardian terminated Core at a hang; `Clean { deadline, watched: Watched }`; `Terminated { bound, watched: Watched }`. `Watched` holds at most 56 process handles and the pids still to open. Its end is the only maker of `GenerationGone`.
- **`Session`**: `Going`, `MayEnd`.
- **`Instance`**, beside the pipe's handle and event: `Listening(Pending)`, `Asked { read: Pending, deadline }`, `Declined { deadline }`, `HandingOver { launch: OwnedHandle }`. `Pending` owns an overlapped operation's `OVERLAPPED` and buffer.
- **`SnapshotWanted`**: made when the wait returns on `snapshot_wanted`, consumed by the snapshot (section 13.5).

In a launch, each step is a function whose result names every outcome: `Created`: `Instance(InstancePipe)`, `Held`, `Failed(io::Error)`; `Opened`: `Connected(Client)`, `HeldHigher(io::Error)`, `Busy`, `Gone`, `Failed(io::Error)`; `InstanceWait`: `Free`, `TimedOut`, `Gone`, `Failed(io::Error)`; `Holder`: `Verbatim(OwnedHandle)`, `Squatter(OwnedHandle)`, `Unknown(HolderMiss)`, with `HolderMiss`: `PidUnread(io::Error)`, `Unopenable(io::Error)`, `MadeLater`, `ImageUnread(io::Error)`; `Answer`: `Declined`, `Replacing`, `Closed`, `TimedOut`, `Failed(io::Error)`; `HolderEnd`: `Exited`, `Unresponsive`.

In Core's shell (`crates/verbatim-core-shell`):

- **`Ended`**, why `serve` stopped: `WaitFailed(io::Error)`, `Released`, `Panicked(payload)`, handed with the reducer to `end`.
- **The unsent keys**: `Unsent`: `Whole(places)`, `Taken`, in the reducer's `UnsentKeys`.
- **The crash handshake**: `CrashRecord::claim()` gives `Option<Claimed>`, `None` for a second crashing thread, which parks; `Claimed::ask(self)` fills the record, sets `snapshot_wanted` and gives `Asked`; `Asked::wait(self)` gives `Snapshot`: `Taken` or `NotTaken(WaitMiss)`, with `WaitMiss`: `TimedOut`, `Failed(io::Error)`.
- **`ReleaseHeldKeys`**: an `Item` of Core's inbox carrying the panic's reason; taking it returns `Ended::Released`. It has no state of its own.
- **`StampWriter`**, of `reducer_busy` (section 13.3).

### 13.2 Order

| Rule | What keeps it |
|---|---|
| One guardian per name | `Guardian::run` takes an `InstancePipe`, which only a successful first-instance create makes (typestate) |
| The old generation is gone before a new Core starts, and before the guardian exits | `start_core` and `exit` each take a `GenerationGone`, which only `GenerationWait`'s end makes (a token consumed by use) |
| Core's own exit, after a hang's termination, before the job is ended | `GenerationWait` starts at `CoreExiting` and moves only forward (variant order) |
| A stop event is set once, before `Stopping` | `Running::stop(self, then)` sets it and gives `Stopping` (the value consumed) |
| A request is answered once | a match by value on `Asked` gives `Declined` or `HandingOver`, or the disconnect drops it (the value consumed) |
| A holder's pid names the process that held the pipe, and no answer is trusted before the holder is checked | `Holder` is made only by the function that checks the creation time and image, and only `Holder::Verbatim` gives the `Client` that asks |
| The unsent keys are sent at most once, and no step follows | `end(ended, reducer)` takes the reducer by value (typestate) |
| The crash record is written before `snapshot_wanted` is set, and the guardian answers once | `Claimed`, then `Asked`, each consumed; `SnapshotWanted` consumed or dropped |
| A stamp is 0 before every wait | `CoreShell::wait` is the one place that waits on Core's thread; run-time, for the same reason |
| The guardian reads the stamp after each wake | one function at the top of each pass of its loop; run-time, since a wake's cause and the reads are separate events |

### 13.3 Threads

- **The guardian's state**, `Guardian`, holds a `NotSend` marker and lives on the one thread `MayBlock::spawn` starts, the main thread only spawning and joining it. Every call that may block, its wait, `OpenProcess`, `TerminateJobObject`, `PssCaptureSnapshot` and a `Pending`'s cancellation, takes `&MayBlock` (`verbatim_win32::threads::MayBlock`).
- **A `Snapshot`**, which owns the snapshot and frees it with `PssFreeSnapshot` at its drop, is `Send` and moves to its dump thread, also started with `MayBlock::spawn`; the guardian keeps each dump thread's `JoinHandle`.
- **The reducer** is not `Send` (its `NotSend`), so `end`, which consumes it, runs on Core's thread.
- **The `StampWriter`** is made once when the Core page is opened, neither `Clone` nor `Copy`, and moved to Core's thread at its start, so the stamp has one writing value. Readers get a `StampReader`, which can only load.
- **`OwnedHandle`** holds every handle: the Core page's section, the trace ring's section, every event, the generation job, every process handle, the instance pipe and a launch's pipe, and the holder's process handle; the mapped views are types that unmap at their drop.

### 13.4 Failures from Windows

Each is parsed once into a variant naming the miss; none is defaulted, and none returns silently.

| Failure | Parsed into | What it becomes |
|---|---|---|
| The guardian's `MsgWaitForMultipleObjectsEx` | `Woken`: `Handle(which)`, `Message`, `Timeout`; or `WaitFailed(io::Error)`, which an abandoned result also gives, since the guardian waits on no mutex | a failed wait ends the guardian, and kill-on-close ends the generation, as at its death |
| Creating the pipe | `Created` | `Held`: the launch opens it; `Failed`: the launch fails, with its box (section 3.3) |
| Opening the pipe | `Opened` | `HeldHigher` (`ERROR_ACCESS_DENIED`): the launch fails; `Busy` (`ERROR_PIPE_BUSY`): bounded wait, then again; `Gone` (`ERROR_FILE_NOT_FOUND`): again; `Failed`: the launch fails |
| `WaitNamedPipeW` | `InstanceWait` | `TimedOut` or `Failed`: the launch fails; `Free` or `Gone`: again |
| The launch's pid, open or creation time, in the guardian | `LaunchMiss`: `PidUnread(io::Error)`, `Unopenable(io::Error)`, `MadeLater` | the request is answered `Declined` and logged |
| The holder's pid, open, creation time or image | `Holder::Unknown(HolderMiss)` | the launch fails, its box's detail the miss |
| `ConnectNamedPipe` | `Asked` on completion or `ERROR_PIPE_CONNECTED`; `Failed(io::Error)` otherwise | a failed connect is logged as a defect and the instance listens again |
| A read or write on a connection | `Closed`, or `Failed(io::Error)` | the launch is gone: disconnect and listen |
| `PssCaptureSnapshot` | `Taken(Snapshot)`, `Failed(code)` | logged as a defect; `snapshot_taken` set; no dump |
| The job's process list | `JobList`: `Read(pids)`, `Failed(io::Error)` | logged as a defect; the job is ended and the bound waited with no handles, then the new Core starts |
| `IsProcessInJob` | `InJob`: `Yes`, `No`, `Unknown(io::Error)` | `Unknown`: logged as a defect, not waited on |
| Opening a listed process | `Process(OwnedHandle)`, `Failed(io::Error)` | logged; not waited on |
| `TerminateJobObject` | `Result` | logged as a defect; the bound still applies |
| Core's exit code | `CoreExit` (section 8) | `Unread` is counted as a crash |
| `SetEvent` in Core, for `started` or `snapshot_wanted` | `Result` | Core ends with `CoreEnd::Defect`, as at a failed wait |
| `SetEvent` in the guardian | `Result` | the guardian ends, as at its failed wait |
| `--guardian`'s handles | parsed once at Core's start into `GuardianLink` | a missing or malformed one ends Core with `CoreEnd::StartFailed` |
| A fast-fail in Core | an exit code in the crash range | `Crashed(code)`; no handler runs (section 9) |

### 13.5 One answer path per request

- **A launch's request**: `Asked` is answered once, by `Declined` or `HandingOver`, or by the disconnect that drops it, which the launch reads as `Answer::Closed`. A launch's `Client`, dropped, closes its end, which the guardian reads as gone.
- **The crash handshake**: `SnapshotWanted` is consumed by the snapshot, which sets `snapshot_taken` on every outcome; its drop sets it too, so a contained panic in the guardian's pass still answers.
- **An overlapped operation**: a `Pending`'s drop cancels it with `CancelIoEx` and waits for its completion, so no buffer is freed while in flight.
- **A launch thread's `Reply`**: as built, its drop answers `LaunchFailed`.
- **`ReleaseHeldKeys` and the stop events** are commands with no reply: their answer is Core's exit, which the exiting limit bounds and the hang judgement covers.
- **A dump thread**: its `JoinHandle`, joined before the guardian exits.

## Tables

Each table holds only what this design adds or changes; the states, order, threads and failures are section 13's.

### Facts

| Fact | Owner and one writer | Readers |
|---|---|---|
| `reducer_busy` | Core's thread, at each wait's return and before each wait | the hook, the guardian |
| `started`, `exiting`, `snapshot_wanted` | Core: Core's thread for `started`; the thread that begins the exit for `exiting`; the crash record's claimant for `snapshot_wanted` | the guardian |
| `Judging` | the guardian, as each Core starts | the guardian |
| `stop_quit`, `stop_replaced`, `snapshot_taken` | the guardian | Core, through threadpool waits that post to its inbox; the crashing thread for `snapshot_taken` |
| The crash record | the thread that claims it through the `OnceLock` | the guardian, after `snapshot_wanted` |
| The unsent keys, `Whole(keys) or Taken` | the reducer, on Core's thread | `end`, which consumes the reducer |
| The guardian's phase, instance state and session mark | the guardian's thread | the guardian's thread |
| The instance | the instance pipe's first instance, held by the guardian until its process ends | launches, by trying to create it |
| The holder's pid | Windows, through the connected pipe | the launch, checked against the process's creation time |
| Core's end | Core's exit code, parsed once into `CoreExit` | the guardian's phase |

### Decisions made outside Core's running job

| Decision | Decider | Facts | Seen in order? |
|---|---|---|---|
| Core's thread is hung | the guardian, while `Judging::On` | `reducer_busy`, read once a second | yes: one writer, read by value; a turn shorter than the period is not seen, which is no hang |
| Core's start is hung | the guardian | Core's creation, `started` | yes: both are its own handles |
| Core's exit is hung | the guardian | `exiting` or its own stop event, Core's process handle | yes |
| Keys pass while Core is stale | the hook | `reducer_busy` and the performance counter, per key | yes; the stamp now covers the turn's effects |
| Accept or decline a launch's request | the running guardian | its own phase, on its own thread | yes |
| Restart, exit or await the session | the guardian | `CoreExit`, its phase, the session mark, the breaker's history | yes: all its own, the exit by process handle |
| The generation is gone | the guardian | the job's process list and each handle | yes, with the bound for one that never exits |
| Start, ask, or exit | a launch | the create's and the open's results, the answer on its own connection | yes |
| End an unresponsive holder | a launch | the holder's process handle, checked by creation time, and its limit | yes |

### Mechanisms added to save calls, wake-ups or time

| Mechanism | Measurement |
|---|---|
| A busy stamp in memory, not an event per turn | ruled for the hook's per-key read; the build measures the turn's two stores |
| The dump written after the restart, on its own thread | the dump's time against the 1-second budget, measured in the build |

### Lifetimes

| Resource | Owner | Ends |
|---|---|---|
| The instance pipe | the guardian | at the guardian's process end |
| A request's connection | the guardian's `Instance` | at the launch's close, a failed read, the 1-second deadline, or the disconnect before `HandingOver` |
| The replacing launch's process handle | `Instance::HandingOver` | at the launch's exit, or the guardian's |
| The generation job | the guardian | after the generation's bound; kill-on-close at the guardian's death |
| Each child's job | Core's shell table | at `Exited`, or with Core |
| A generation's process handles | the guardian | at each one's exit, or at the bound, logged as a defect |
| A snapshot | its dump thread | when the dump is written; the guardian joins dump threads before it exits |

### Test tools

- **Scripted unit tests** over the guardian's pure logic, its phase, instance, breaker, generation wait and stamp reads, with exact postconditions after every step, cover each case: a job that empties within the clean wait, one that does not, a process still there at the bound, a request in each phase, a replacer's death, a value seen at one to four reads, a changed value and a 0 between reads, a resume mid-count, `started` before and after the startup deadline, and `Judging::Off` taking no read; nothing they script is unreal. They cannot produce integrity levels, pid reuse, a real fast-fail, Restart Manager's close, or a hang from idle. No test generates sequences.
- **Integration tests** over real processes: a medium guardian and a launch at low integrity, refused; two launches at once; a launch killed mid-request; `GetNamedPipeServerProcessId` on a client's handle; `IsProcessInJob` for a launched child; Restart Manager closing the guardian.
- **End-to-end fault scenarios** of section 11: a panic, a crash, a fast-fail, and a hang injected while Core is idle.

## Costs

- **Event path**: two relaxed stores per turn of Core's thread (section 2.1). No lock, no system call, and nothing on the shell I/O thread or the speech path.
- **Idle**: with `Judging::On`, one wake of the guardian a second, busy or idle, about 3,600 an hour, each a read of one word and a timer reset. With `Judging::Off`, normal use until the measurement turns it on, none. Children add nothing.
- **Calls into other processes**: none on any path; after a death, the guardian reads the job list, opens each old process and reads its image name and exit code.
- **Memory**: the guardian's working set, expected at 1 to 2 MB; the Core page under 64 bytes.
- **Disk**: each dump of Core is kept with the trace ring's used part, at most 64 MiB, so the 10 kept can take about 700 MB.

Measured before and after: the longest legitimate turn of Core's thread (a terminal flood's diff, the largest focus and text inputs), checked against Core's step limit of 1 second and reported as a budget overrun if over it; the longest start to `started`, which sets the startup limit; on the speech reducer's audio thread, the time of each call into the audio client and of each wait for the device's buffer event while a stream plays, with every one past 100 ms logged at warning with its call (Claude, 2026-12-08), to decide whether that thread needs a watch; idle wake-ups and processor time of the guardian with `Judging::On` and `Off`, and of Core, over 10 minutes; cold start and restart to the focus's first frame, 20 runs each on x64 and ARM64, with and without a hung background application; an injected panic to the process's end, with and without held keys; `PssCaptureSnapshot`'s time and the dump's size with its trace; whether the performance counter runs through sleep; the old children's exit after a Core death, with and without a call abandoned in a hung mockapp. The guardian's idle wake-ups go into `books/dev/src/reference/performance.md`.

## Limitations

- When Core dies or hangs, its unsent keys are lost, and a release deferred behind a held key never reaches the application, leaving that key down there until pressed again. A caught panic sends the unsent keys first, unless they are torn, or Core's thread is stuck, which is then a hang.
- While the step-limit judgement is off in normal use, a stuck turn of Core's thread, its first turn included, is never judged: Core stays mute, its keys passed by the hook, until the user restarts Verbatim. A panic on another thread while Core's thread is stuck ends the same way.
- A deterministic panic shuts Verbatim down: an application whose focus always panics Core's thread ends Verbatim while it is in front, and a gesture that always panics ends it after three presses within 120 seconds.
- Every panic in Core costs a restart, about a second of silence in the common case, including one on a thread that shares no facts, such as the clipboard, the saver, the speech reducer or the audio thread. A restart loses the utterance in progress, Say All's position, an open dialog's unsaved edits and the control-plane clients' connections.
- After a Core death, a reader stuck in a call into a hung application, even a background one, delays the new Core by the clean wait and the 2-second bound (section 7), and is then terminated mid-call. That risks the Windows Terminal crash that killing a UIA client mid-call was suspected of (`books/dev/src/explanation/architecture.md`), and, in that application, the new outpost's first focus read may come through MSAA or be announced twice (`books/dev/src/reference/uia-bugs.md`, "A new connection fails while another process's remote operation is queued"). The guardian's death ends everything mid-call, with the same risk.
- A process of a dead Core's generation whose kernel I/O never completes or cancels outlives its termination; the new Core starts 2 seconds after it with that process still there, logged as a defect, and its later exit is not logged.
- A fast-fail cannot be dumped from outside, so its threads and stacks are lost; its trace is kept.
- A squatter on the instance pipe's name that the launch cannot end, such as one at a higher level, keeps Verbatim from starting: the launch shows the message box and exits.
- A process of the same user that opens the instance pipe and keeps its handle keeps the instance alive past the guardian's end, so the next launch's create fails until that handle closes; the guardian's 1-second connection deadline disconnects it, but a disconnected client's handle still counts. Step 3's check does not reach it: the launch's open fails or finds a pipe whose server has ended, and no call names a client to the launch, only the server, so there is no process to check or end.
- A loop inside a turn of Core's shell I/O thread or of the speech reducer is not judged a hang: Core stays up and mute, with every reader ended by liveness and logged, or speech stopped, until Verbatim is restarted.
- An audio thread stuck in a driver is not judged; its stalls are measured (section 6).
- A launch that dies after the old guardian has exited leaves no Verbatim running.
- The guardian will need UIAccess when Core does (the installation phase).

Accepted risks (Dickson): the guardian's dumps of Core contain user text, as trace dumps do; the Core page is shared, unnamed, between Core and its guardian only.

## Decided

- The guardian launches Core alone: Core's shell launches, holds and ends its children, and speech is a reducer on its own thread in Core's process, so a panic there restarts Core ([the protocol's design](protocol.md)).
- At a dead Core's exit the guardian lets the children shut down cleanly, then ends the generation and starts the next Core only once it is gone (section 7).
- While the step-limit judgement is on, the guardian reads the stamp periodically, once a second, idle or not; no event from Core wakes it (section 6).
- A launch checks the holder's image before trusting any answer: its own `verbatim.exe` path is a genuine Verbatim at any level, replaced as before; any other image is a squatter, ended and its name taken (section 3.3).
- Restart Manager's close exits as a quit, with no restart registration, as NVDA does (section 3.5).
- The guardian judges Core's thread alone; the shell I/O thread and the speech reducer carry no busy stamp, and the audio thread's driver stalls are measured before any watch of it is designed.
- The readers' shutdown limit and the terminated bound are one constant each in `verbatim_protocol::peer`, read by Core and the guardian.
- The guardian is built as `verbatim-guardian.exe` while `verbatim-app` builds `verbatim.exe`, until the old app is deleted, and Core's refusal names it; the generation job allows breakaway for the snapshot's clone alone (section 5).
- A launch replaces a Verbatim that is starting: its Core is ended and the guardian hands over, so a Verbatim stuck as it starts can always be restarted by launching it again (section 3.3).
- Recorded as Claude's (2026-12-09), for Dickson to reverse: the connection kept after `Replacing` (section 3.2); the pid in a dump's name (section 9); a debug build's `VERBATIM_TEST_FAULT`, read by Core at its start, with which the guardian's process tests inject their faults until `InjectFault` (section 11) is built.
- Recorded as Claude's (2026-12-08), for Dickson to reverse: the instance pipe in place of a private namespace and its events, and its 1-second connection deadline (section 3); Core's start judged from its first turn, in place of readiness and a startup counter; the startup and exiting judgements on in normal use; the step-limit judgement's mode as `Judging` in `CoreRun`, on only with `--judge-steps`; new events for each Core; `CoreEnd` and `CoreExit` with the codes as built; a stop's `then` kept whatever Core's exit code, and the instance's `HandingOver` deciding exit at a generation's end; the types of section 13; `end` consuming the reducer, with no reply or bound on `ReleaseHeldKeys`; a native exception ending Core with its own code and no unsent key sent; Windows Error Reporting kept away by the guardian's inherited error mode; a lingering process's handle closed at the bound; process handles refilled as each exits.
