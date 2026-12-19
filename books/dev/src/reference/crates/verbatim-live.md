# verbatim-live

The one door to Windows of the readers and Core's shell
(`books/dev/src/explanation/design/recording.md`, "What is recorded, and where"): `Live`, which
implements each of [verbatim-windows-calls](verbatim-windows-calls.md)'s API traits with one
call into Windows or an application per method, deciding nothing; each
process's start; and the readers' Windows half, the calls the listener and
the outposts make, as the Windows `Platform` of
[verbatim-reader-rules-rewrite](verbatim-reader-rules-rewrite.md), and the
threads that make them. It is in the Windows tier and in no role, so the
readers' binaries in [verbatim-reader-windows](verbatim-reader-windows.md)
reach both roles' logic crates while neither reaches it. The tier check
lets only those binaries, Core's shell and the API matrix depend on it.
It forbids unsafe code: a reader takes the pipes it inherited with
`verbatim_process::take_inherited_pipes`, and every unsafe call is in the
wrapper crates, [verbatim-uia](verbatim-uia.md),
[verbatim-ia2](verbatim-ia2.md), [verbatim-win32](verbatim-win32.md) and
[verbatim-process](verbatim-process.md).

## Core's shell's door

`core_shell` is Core's shell's Windows half. `core_shell::Shell` is its
`ShellApi`, the acts no hand-off line holds, each a recorded call: the
harness's ready event set, a test's fault, written before it is acted, and
the keys Core sends, each answered with how many inputs Windows took.

The stroke sender (`core_shell::strokes`, ported from the old app and
NVDA's `KeyboardInputGesture.send`) turns `SendKeys`' transitions and
`ReleaseAtExit`'s strokes into keyboard inputs, which
`verbatim_win32::keyboard::send` sends with one `SendInput`. A held stroke
is the key released first if Windows has it down, its gesture's modifiers
not down pressed before and released after; only its last input carries
its place (`passed_on_info`), every other place 0. A deferred transition
carries its own place. At exit only the keys Windows still has down are
released. Both take whether a key is down as an injected function, which
the live acts give as `GetAsyncKeyState`, so the exact sequence is tested
without Windows.
`core_shell::door` names, item by item, everything else of
`verbatim-process` and `verbatim-win32` Core's shell uses: its link's
ports, pipes and inboxes, its launches, its process waits and ends, the
guardian's page and crash handshake, its log, its clock, its threads'
priorities and its own integrity level, read once at its start. None is a
recorded call: what the link reads and launches
reaches Core's thread as stamped hand-off lines, what Core writes, launches
and ends is the reducer's effects, which the replay steps again, and the
guardian's page is only written, so a call line would write a fact twice
or record what the replay never reads (Claude, 2026-12-11).

## A process's start

`Live::arguments` reads the process's command line once, first thing in
its `main`, by its `Line`: an outpost's or the listener's line with the
pipes it inherited, an `InheritedPipes` the reader's start consumes, or
Core's `Arguments`. `Live::start` takes what the line says of its
recording (`Logged`),
finds its log by the line's own rule (a reader's role, Core's generation and
the launch's peer generation), starts the recorder with the process's
`Start` in its `process` line, and hands the recorder out; a process that
does not record is handed `Recorder::Off`. A reader's start is
`reader::outpost` or `reader::listener`: the panic hook, the log, the run's
clock, the line, the pipes taken and the recorder, answering how the
outpost's workers read or the processes the listener ignores, and the
`Started` link that `reader::shell::run` and `run_listener` serve. Core's
start reads its guardian's link, hands on the clock, reads its settings and
starts its log's writer between the two calls, in its shell.

## The Windows `Platform`

`WinPlatform<M: Programs>` makes each of the trait's calls as one call of UI
Automation, MSAA or Windows, on the thread that made it, which its `Mta`
proves is in the multithreaded apartment. A worker's has a UI Automation
client of its own (`platform::worker`), as the registration thread's `Live`
has. It keeps the cache requests it builds by the
property ids they ask, and the raw and control view walkers; it judges
nothing.

- An element is `Element`, an `InMta` of UI Automation's, so it crosses from
  the thread that heard it to the worker that reads it. A text range,
  `Range`, and an MSAA object never leave their worker.
- Each call into UI Automation, MSAA or Windows is written, while the
  process records, as a `call` line with its raw arguments and an `answer`
  line with its raw answer (`platform::record`): a `VARIANT` as
  `verbatim_uia::raw_variant` reads it, a failure as the code Windows gave
  before `failure` decodes it. An element, a range, a text pattern and an
  MSAA object carry their reference's recording id (`Rid`), minted by the
  thread that received it, as its answer names it; each wrapper's drop
  writes its `release` line. A remote program is one typed call, `UiaCall::Run`, with its steps'
  shapes and its imports by id, never its bytecode; its answer is each
  register read raw, or the failure's kind with its code.
  `tests/recording.rs` reads them back from a recorder installed as its
  own.
- A failed call is decoded once, in the wrapper that made it, into
  `CallError` ([verbatim-windows-calls](verbatim-windows-calls.md),
  `failure`). `Live` gives the code the error keeps, which is what a
  recording holds, and the readers' `Platform` decodes that code by the same
  function, live and in a replay. A missing text pattern is no failure but `None`. A `VARIANT`
  is parsed into the trait's `Value`; an object or another type is no
  value, and fails the read as `Unreadable`. A window message's failure is
  the thread's last error, which the `Platform` reads as `Gone` when
  `IsWindow`, a call of its own, then says the window is gone.
- Windows' 0 for no window and a process that has ended are the trait's
  `None`, read with `verbatim-win32`'s functions at this boundary. A
  window's class, styles and text answer their failure as the thread's
  last error, never an empty or zero value; the `Platform` reads a failure
  after `IsWindow` as the window's end.
- Each MSAA method is one call into the application: an object's children
  are `accChildCount` and then `AccessibleChildren` for that count, each
  its own method, and the first and last child are one child of
  `AccessibleChildren` at a place the `Platform` chooses, as NVDA reads
  them. `ia2_of` is `verbatim_ia2::Accessible::ia2`, its `Ia2` the
  object's `IAccessible2`.
- A text range is changed on a copy, since the trait's range is one that no
  call changes.
- `send_message` takes only an `IntegerMessage`, a message whose
  parameters are integers, so no other can be asked for; an edit
  control's `EM_GETSEL`, `WM_GETTEXT` and `EM_GETLINE` are
  `edit_selection`, `window_text` and `edit_line`, `verbatim_ia2`'s typed
  sends, and Uniscribe's character breaks over
  a line are `character_breaks`, `verbatim_ia2::uniscribe`'s, a call into no
  application.
- `provider` is the raw probe, parsed by `answers::windows::provider`: a
  provider, none, a timeout or a failed message, each its own
  `ProviderAnswer`, the last two logged as handled
  with the window's handle; a window gone fails the call, and a probe the gate
  refused is refused by the gate, never sent.

The listener's workers' platform runs each step
by calls (`Runs::Listener`), so the listener cannot build a program. It logs
a defect at each new connection (`window_element`), and still makes it,
since only an application's outpost connects to it anew.

## Remote programs

An outpost's workers read runs of text steps as remote programs unless
`--classic-uia` was given (`Runs::Outpost(ReadsBy)`, chosen by
`bin/outpost.rs`). Which steps run as one program, and what its answer
means, are the logic tier's, [verbatim-reader-rules-rewrite](verbatim-reader-rules-rewrite.md)
("Remote programs"); building and running a program is one call of `Live`'s.

## Callbacks and hooks

The `events` module holds what Windows' callbacks give a reducer, each
reader's own kind (`events::Registers::Delivered`): the listener's an event
of the desktop, and an outpost's an event of a followed element with its
nearest window's facts (`FollowHeard`). The shell is typed by the reducer's
role (`Served`), which makes what only that reader asks the process: the
listener's desktop registration and exit waits, and an outpost's follow
registrations. The registrations (`events::Registering`) are made on the
process's one registration thread, `verbatim_uia`'s registering thread
(`verbatim-uia-registrations`), which also releases what a thread that must
stay responsive dropped (`CallbackApis::blocking`): each ask of the root is written
in a `send` line and run there as the thread's work
(`verbatim_uia::Registration::run_queued`), after everything asked of it
before, taken and made through the recorded API with the shared plan
(`verbatim_reader_rules_rewrite::registration::Registrar`), its answer going
to the inbox. The registrar and its API are kept on that thread from the
start's work to the end's, which removes every registration and calls
`RemoveAllEventHandlers`, which waits for running callbacks. The main thread drops no element: at an effect that ends the
reader, the effects after it, and the inbox's items, are kept unreleased
until the process ends; a job or an end that cannot reach its worker ends
the process at a defect with it held. Each UI Automation
handler builds what it heard with the shared builder
(`verbatim_reader_rules_rewrite::event`) on its callback thread, over a
`CallbackCalls` made for the call, recorded, and hands it to the reducer;
the handler catches a panic and drops the event. Each handler's sink routes
its invocation with the shared routing (`registration::heard`). A callback
can make no call into an application, by type: `CallbackCalls` holds the
thread's proof of the apartment and no UI Automation client, and implements
only `CallbackApis`, the cached read and the window, process and clock calls
([containment](https://github.com/Neurrone/verbatim/blob/main/docs/design/containment.md),
section 5.1). The sender's properties, its runtime id among them, come from
the event's cache, and a follow's window is the one its registration was given,
the followed element's nearest window as the worker read it, whose facts
are window functions'. Its local calls and their cost are in the
[performance ledger](../performance.md), "An event a rewrite reader's
callback hears". The window is read once, when the follow is opened: an
element moved under another window is judged by its first window until
Core follows it again, where NVDA reads the nearest window of each
event's sender that is not its focus object
(`docs/parity/backends.md`, "The window a followed element's events are
judged by"). `Hooks`
starts the hook thread, a message loop at the event thread's high
priority (`verbatim_ia2::sink_hook::HookThread`), which sets the
listener's hooks through the recorded API (`set_hooks` in
`verbatim-reader-rules-rewrite`'s `win_event`, one `WinEventApi`
registration per raw event, each with its own sink, so that which hook
heard an event is the sink's own); each sink runs the filter over
`WindowsApi` and builds what it heard (`hooked_heard`, through
`WindowReads`), over `System` recorded, which has the window, process and
clock reads alone, so that no call into an application can be written
there, and the thread marked by `forbid_com` as one
that releases no element, so that a release there ends a debug build, with the listener's `WinEvent` kinds over the desktop. An outpost
has no hook and no hook thread: the listener alone watches a window's
destruction (`docs/design/protocol.md`, change 8).

`events::register` asks `verbatim-uia`'s registration thread for a reducer's
`Register` effect without waiting (`docs/design/protocol.md`, change 10):
the desktop's registration for the listener, under its key 0 (the focus
handler, then the global group's automation events, in NVDA's order), or a
follow's for an outpost, under the follow's number, one registration per
element (the followed properties' changes, the caret's, and the text's,
which only the extended groups hold), its group by the follow's. The
thread takes each followed element, makes its agile reference there and
releases it, so the main thread makes no UI Automation call and releases
no object. Its one answer is posted to the inbox (`Item::Registered`); a
registration never sent, or the thread's end, answers that it failed.
`unregister` and `release` ask the thread to close a follow's registration
by its number, or to release elements, after everything asked before. The
shell starts the thread before the reducer runs, so the first registration
waits for no start; one that cannot start fails the reader's start.

The shell opens each run (`ProcessRun`) the reducer awaits and waits on its
handle on Windows' thread pool (`verbatim-win32`'s `ExitWait`), whose
callback only posts the exit to the main thread's inbox; one that has
exited already, or whose id names a later process, is told at once. The
shell holds each wait in its table, keyed by the run, until the exit is
told (`docs/design/protocol.md`, change 17, for why there and not in the
reducer's record); the reducer awaits each run once, while it is watched, so
each exit is told once, and a second wait on one run is logged as a defect.

## The shell

`shell::run` serves a root, its role's `Root` from the reader rules'
`shell` (the listener's `ListenerRoot`, an outpost's `OutpostRoot`, from
their logic crates), and `shell::run_listener` serves one with the
listener's hooks installed first, on the main thread at high priority,
which holds no API that makes a counted call and is marked by `forbid_com`; each makes its root with the recorder its binary's `main` was handed, so the root's calls are recorded. Each binary's `main` reads its line through `verbatim_live::Live::arguments` and starts its recorder through `Live::start`, whose `process` line holds the reader's `Start`. The turn
that steps the root is the reader rules' `shell`, the neutral half the
replay runs too: it makes the root's `start` effects, then for each wake
steps the root once per input in order, decoding each of Core's frames by
the root's state as its turn comes (`Root::message`), with `Due` first
whenever the root's due has passed, so that no stream of other input holds
it back, and makes its effects in order through the shell's `Link`. This
crate's shell is that link over Windows: it waits on one completion port
for Core's frames, its writes' completions, the inbox's items (workers'
outcomes, callbacks' events, exits), each written in a `send` line by its
sender and taken by the main thread's `take` (`Posts`), and the root's due
time; reads the clock through `Recorded<verbatim_live::System>`; and sends
each job and end a worker stamped the same way (`Jobs`). A write to Core
that fails, as it is made or as it completes, is written as an `unwritten`
line where the main thread learns of it, so the replay fails the same
write (`books/dev/src/explanation/design/recording.md`, "What is recorded, and where"). A job, end or
abandonment of a worker it has no channel for is a defect that ends the
process at once, holding what it could not send; whether a
worker is abandoned is the crew's alone, and a job names only a worker the
crew posts (reader-rules' `Posted`). At
the end of Core's pipe, an undecodable frame or a failed write it ends
cleanly: every worker sent its end and joined, abandoned ones included;
then every keyed registration closed, after every registration asked
before, which the registration thread makes in order; the hooks removed; the exit waits
cancelled; and the process ended without detach code, which releases nothing
the reducer holds. A panic on one of its own threads ends the process
through `install_panic_hook`, before any unwinding.

Every end's exit code is a `ReaderEnd`'s (`verbatim_protocol::peer::end`), the
reader's one end report, which Core parses once into a `ChildEnd`
([the protocol's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/protocol.md), change 6): `PipeClosed`, 0, at the end of
Core's pipe between frames, a write that found the pipe closed waiting
for that end (reader rules' `shell::Stopped`); `PipeBroke` at a failed
read, or a write that failed otherwise;
`Malformed` at a frame that does not decode, or that the reducer's state cannot
take; `StartFailed` when the shell, its hooks or a worker cannot start, the
listener's desktop registration fails (the reducer's own end, `Stop::Ends`), or
the command line or pipes cannot be read (`shell::start_failed`); `Panicked` at a panic; and `Defect` at a
defect, a failed wait on the main thread's port among them. The reader
rules' `shell::exit_code` gives each `Ending`'s.

The crate's two executables, `verbatim-listener-rewrite` and
`verbatim-outpost-rewrite`, parse the launch lines Core's shell writes
(`verbatim_process::arguments::rewrite`), take their inherited pipes and run
the shell with their role's reducer. An outpost starts with no program and
hooks nothing. At its `Assign` its root (`OutpostRoot`) holds its program's run with
`verbatim_reader_rules_rewrite::answers::hold_run`, over its recorded
process calls, for the outpost's life, so that the id names no other
process, before the reducer takes the message: a run that is another or has
exited ends it `ProgramGone`, and one it cannot open ends it `StartFailed` (`docs/design/protocol.md`, change 6). A reducer's
`Effect::Defect`, something only a bug in the reader brings about, is
logged as a defect. The outposts' workers run `Remote`, or `CallsOnly`
when the outpost is started with `--classic-uia` (`uia.remote_operations`
off); the listener's, the reducers and the callbacks run `CallsOnly`.

## Workers

`worker::spawn` starts a worker's thread through
`verbatim_win32::threads::MayBlock::spawn`, whose token its `Worker` keeps
to open the elements it is lent and let go: it joins the apartment, makes its
platform, charged to its lease, and runs each `ToWorker::Job` it is sent,
giving the outcome to its caller (`Done::Ran`) with the job's `Worked`,
when it began on the run's clock, how long it ran and the calls its
platform's gate let through (`Platform::take_counts`),
which the reader's answer carries as its `Spent`, until `ToWorker::End`.
Each reader's executable starts its log with
`verbatim_process::log::start`; the shell's panic hook writes the
panic line straight to standard error, and its deliberate ends
write the log's closing line (`log::finish`). One that cannot join UI Automation gives
`Done::Unstarted` alone and ends, and the shell ends the reader cleanly as
`StartFailed`. It then lets go of its objects, releases
UI Automation's objects of the thread and leaves the apartment.

`Lease` (`verbatim-live`'s) is the root's hold on a worker; the worker's
`Live` holds a `Leased` as its charge, which says the worker is abandoned
once the reducer drops its lease. From then
on, each call the worker would make into an application fails with
`Refused` and is not made, so an abandoned job makes no further call once its
stuck call returns.
