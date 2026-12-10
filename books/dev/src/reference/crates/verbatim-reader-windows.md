# verbatim-reader-windows

The rewrite's readers on Windows: the calls the listener and the outposts make,
as the Windows `Platform` of
[verbatim-reader-rules-rewrite](verbatim-reader-rules-rewrite.md), and the
threads that make them. It is in the Windows tier and in no role, so it may
reach both roles' logic crates while neither reaches it. Its code is safe:
every unsafe call is in the wrapper crates, [verbatim-uia](verbatim-uia.md),
[verbatim-ia2](verbatim-ia2.md) and [verbatim-win32](verbatim-win32.md).

## The Windows `Platform`

`WinPlatform<M: Programs>` makes each of the trait's calls as one call of UI
Automation, MSAA or Windows, on the thread that made it, which its `Mta`
proves is in the multithreaded apartment. A worker's has a UI Automation
client of its own (`WinPlatform::new`); a callback's and the reducer's share the
process's client (`WinPlatform::shared`, an `AddRef` of the client
`events::Hearing` holds). It keeps the cache requests it builds by the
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
  writes its `release` line. A remote program is one `call` with its bytes
  and its imports by id; its `answer` holds the run's status and each
  operand it asked back, read raw a second time from the same result
  (`Operation::raw_answer`), each range under the id its typed read keeps.
  `tests/recording.rs` reads them back from a recorder installed as its
  own.
- A failed call is decoded once, by `platform::failure` given the API's
  test of gone (`UIA`, `element_is_gone`, or `MSAA`, `verbatim_ia2::is_gone`):
  an abort from a thread whose gate is dead is `Refused`; a gone element or
  disconnected object is `Gone`; any other failure is
  `Failed(AppFailure::of_code(code))`, where UI Automation's timeout code
  becomes `TimedOut`. A missing text pattern is no failure but `None`. A `VARIANT`
  is parsed into the trait's `Value`; an object or another type is no
  value, and fails the read as `Unreadable`. A window message's failure is
  `Gone` when the window is gone, and otherwise the thread's last error.
- Windows' 0 for no window and a process that has ended are the trait's
  `None`, read with `verbatim-win32`'s functions at this boundary.
- A text range is changed on a copy, since the trait's range is one that no
  call changes.
- `message` sends only an `IntegerMessage`, a message whose parameters are
  integers; another is a defect, and is not sent.
- `provider` is the raw probe, parsed by `RawProbe::answer`: a provider,
  none, a timeout or a failed message, each its own `ProviderAnswer`; a
  window gone fails the call, and a probe the gate refused is refused.

`Programs` is how a platform answers the steps a program may run as one,
with `Cache`, what it keeps to run them, made on the platform's own thread.
`CallsOnly`, the listener's and every callback's and reducer's, runs each by
calls and its cache is `()`, so the listener cannot build a program. It logs
a defect at each new connection (`window_element`), and still makes it,
since only an application's outpost connects to it anew.

## Remote programs

`programs::Remote` is an outpost's workers' `Programs`. Its `run_segment`
asks `programs::next` what the segment does next, until it is answered: run
the next step by calls (`Next::Calls`), or take what a program read
(`Next::Program`, answered by `programs::answer`). Either gives
`Err(Abandoned)` when a call was refused, which stops the segment.

- A program is a run of fusable steps on one UI Automation text, the kinds
  of the emitter table, `programs/table.rs`: `Caret`, `ReadText`,
  `ReadRange`, `Select`, `Visible`, `Move` and `ComparePoints`, each row with
  its worst case in instructions executed. A step joins while its subject is
  surely the program's (the same node, token, earlier result or item), it
  has no condition, its points are found, and the steps' worst cases stay
  within `table::LIMIT`, 10,000; a program ends after `Select`. A `Caret`
  that adopts another element, and a unit or movement UI Automation has no
  unit for, run by calls. Every other step runs by calls, in order.
- Planning imports the subject once (`Segment::import`), and each point that
  is not the text's start or end or an earlier step's of the same program by
  calls (`Segment::import_point`). The shapes of the steps, everything but
  the imports, are the key of the worker's `ProgramCache`, so a run of the
  same shape runs the built program with its own imports. They are held as
  `Shapes`, whose one way in, `Shapes::push`, refuses a step taking a point
  of a step not before it, or one that step does not read. The emitter's
  `at_spot` still looks the point up in the steps it emitted and the ranges
  imported, which are built in the same order outside `Shapes`, so it keeps
  one `unreachable!` for a miss (Claude, 2026-12-08).
- Each step's emitter (`programs/emit.rs`) is the program's form of the text
  adapter's methods, call for call, and its answer is read into the same
  `Raw` the call gatherer fills (`programs/read.rs`), which one assembly
  answers (`Segment::take_program_reads`). The program reads every unit a `ReadText`
  asks, and the reader cuts them where the calls' reading ahead stops.
- A step whose points depend on an earlier step that found none (a `Caret`
  with no selection) runs only when they were found; when one did not run,
  or the element has no text pattern, it and the rest run by calls, which
  answer as they answer for that, with nothing logged.
- A program's reads that do not parse against its steps (`Misread`: not
  starting at the segment's next step, more reads than steps, fewer without
  the program stopping, or one of another kind than its step) are a defect of
  its plan: no step is answered from them, the defect is logged to
  `verbatim::defect`, and every step the program took runs by calls.
- A program that fails, or whose answer cannot be read, has its unanswered
  steps run by calls, each such rerun logged to
  `verbatim_model::REMOTE_FALLBACK_TARGET` so that a scenario meeting one
  fails, except a run the call gate refused, whose calls are refused too. An
  import refused, an instruction unsupported or remote operations missing
  marks the subject's window, by handle with its owning thread, to be read by
  calls until the worker ends (`RemoteCache`): a guess that costs calls only,
  since both paths read alike. A program that failed after its provider ran
  its `Select` has that selection made again by calls: the same selection,
  with a second selection event from a provider that raises one for each
  call, accepted as rare.

`programs/tests.rs` builds each kind's costliest shapes and checks the
table's worst cases against the programs' lengths, which bound what a
program with no loop executes. The contract suite in
[verbatim-api-matrix](verbatim-api-matrix.md) runs each kind against the real
UI Automation core and compares the program's `Raw` with the calls'.

## Callbacks and hooks

The `events` module holds what Windows' callbacks give a reducer, each
reader's own kind (`shell::Served::Heard`): the listener's an event of the
desktop, and an outpost's an event of a followed element with its nearest
window's facts (`FollowHeard`). The shell is typed by the reducer's role
(`Served`), which makes what only that reader asks the process: the
listener's desktop registration and exit waits, and an outpost's follow
registrations. The main thread drops no element: at an effect that ends the
reader, the effects after it, and the inbox's items, are kept unreleased
until the process ends; a job or an end that cannot reach its worker ends
the process at a defect with it held. Each UI Automation
handler builds what it heard with the shared builder
(`verbatim_reader_rules_rewrite::event`) on its callback thread, with a
platform made for the call from the shared client, and hands it to the reducer;
the registration's handler catches a panic and drops the event. A callback
makes no call into an application: the sender's properties come from the
event's cache, and a follow's window is the one its registration was given,
the followed element's nearest window as the worker read it, whose facts
are window functions'. Its local calls and their cost are in the
[performance ledger](../performance.md), "An event a rewrite reader's
callback hears". The window is read once, when the follow is opened: an
element moved under another window is judged by its first window until
Core follows it again, where NVDA reads the nearest window of each
event's sender that is not its focus object
(`docs/parity/backends.md`, "The window a followed element's events are
judged by"). `Hooks`
starts the hook thread, `verbatim-ia2`'s event thread at its high priority,
under the refusing gate (`Refusing`, a call gate whose charge is always
dead, installed by `refuse_calls`, which also marks the thread as one
that releases no element, so that a release there ends a debug build), with the listener's `WinEvent` kinds over the desktop. An outpost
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

## The shell and the executables

`shell::run` serves a `Root`, the executable's adapter of its role's
reducer, and `shell::run_listener` serves one with the listener's hooks
installed first, on the main thread at high priority under the refusing gate. It
makes the reducer's `start` effects, then
waits on one completion port for Core's frames, its writes' completions,
the inbox's items (workers' outcomes, callbacks' events, exits), each
written in a `send` line by its sender and taken by the main thread's
`take` (`Posts`), and the reducer's due time; steps the reducer once per input in order, decoding each of
Core's frames by the reducer's state as its turn comes (`Root::message`), with `Due` first
whenever the reducer's due has passed, so that no stream of other input holds
it back; and makes its effects in order, each job and end it sends a
worker stamped the same way (`Jobs`). A job, end or abandonment of a
worker it has no channel for is a defect that ends the process; whether a
worker is abandoned is the crew's alone, and a job names only a worker the
crew posts (reader-rules' `Posted`). At
the end of Core's pipe, an undecodable frame or a failed write it ends
cleanly: every worker sent its end and joined, abandoned ones included;
then every keyed registration closed, after every registration asked
before, which the registration thread makes in order; the hooks removed; the exit waits
cancelled; and the process ended without detach code, which releases nothing
the reducer holds. A panic on one of its own threads ends the process
through `install_panic_hook`, before any unwinding.

Every end's exit code is a `ReaderEnd`'s (`verbatim_model::peer::end`), the
reader's one end report, which Core parses once into a `ChildEnd`
([the protocol's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/protocol.md), change 6): `PipeClosed`, 0, at the end of
Core's pipe between frames; `PipeBroke` at a failed read or write;
`Malformed` at a frame that does not decode, or that the reducer's state cannot
take; `StartFailed` when the shell, its hooks or a worker cannot start, the
listener's desktop registration fails (the reducer's own end, `Stop::Ends`), or
the command line or pipes cannot be read (`shell::start_failed`); `Panicked` at a panic; and `Defect` at a
defect, a failed wait on the main thread's port among them.

The crate's two executables, `verbatim-listener-rewrite` and
`verbatim-outpost-rewrite`, parse the launch lines Core's shell writes
(`verbatim_process::arguments::rewrite`), take their inherited pipes and run
the shell with their role's reducer. An outpost starts with no program and
hooks nothing. At its `Assign` its executable holds its program's run with
`verbatim_win32::process::hold_run` for the outpost's life, so that the id
names no other process, before the reducer takes the message: a run that is
another or has exited ends it `ProgramGone`, and one it cannot open ends it
`StartFailed` (`docs/design/protocol.md`, change 6). A reducer's
`Effect::Defect`, something only a bug in the reader brings about, is
logged to the defect target. The outposts' workers run `Remote`, or `CallsOnly`
when the outpost is started with `--classic-uia` (`uia.remote_operations`
off); the listener's, the reducers and the callbacks run `CallsOnly`.

## Workers

`worker::spawn` starts a worker's thread through
`verbatim_win32::threads::MayBlock::spawn`, whose token its `Worker` keeps
to open the elements it is lent and let go: it joins the apartment, makes its
platform, installs its call gate, and runs each `ToWorker::Job` it is sent,
giving the outcome to its caller (`Done::Ran`) with the job's `Worked`,
when it began on the run's clock, how long it ran and the calls it made,
which the reader's answer carries as its `Spent`, until `ToWorker::End`.
Each reader's executable starts its log with
`verbatim_process::log::start`; the shell's panic hook writes the
runtime's panic line straight to standard error, and its deliberate ends
write what the log has queued (`log::finish`). One that cannot join UI Automation gives
`Done::Unstarted` alone and ends, and the shell ends the reader cleanly as
`StartFailed`. It then lets go of its objects, removes its gate, releases
UI Automation's objects of the thread and leaves the apartment.

`Lease` is the root's hold on a worker; the worker's gate holds a `Leased`,
which says the worker is abandoned once the reducer drops its lease. From then
on, each call the worker would make into an application fails with
`Refused` and is not made, so an abandoned job makes no further call once its
stuck call returns.
