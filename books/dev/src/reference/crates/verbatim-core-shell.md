# verbatim-core-shell

The rewrite's Core process, `verbatim-core-rewrite.exe`, built beside
today's `verbatim.exe`, which stays whole until the deletion's order moves
`verbatim-app` onto it (Claude, 2026-12-08). Its shell runs
[verbatim-core-rewrite](verbatim-core-rewrite.md)'s reducer and executes its
effects: it launches, holds and ends Core's children, the listener and the
outposts of [verbatim-reader-windows](verbatim-reader-windows.md), writes
their pipes and reads them
([the protocol's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/protocol.md),
change 1). It also runs the keyboard hook of
[verbatim-input-windows](verbatim-input-windows.md) and today's speech
pipeline, [verbatim-speech](verbatim-speech.md), until the speech reducer
replaces it in the product phase, and the control
plane of [verbatim-control](verbatim-control.md). It is a
Windows-specific crate and depends on `verbatim-core-rewrite`,
`verbatim-model`, `verbatim-live`, `verbatim-config`,
`verbatim-control`, `verbatim-input`, `verbatim-input-windows`,
`verbatim-speech`, `verbatim-audio`, `verbatim-audio-wasapi`,
`verbatim-synth-hosted`, `verbatim-synth-capture` and `verbatim-i18n`, on
no reader crate. It reaches Windows only through
[verbatim-live](verbatim-live.md), whose `core_shell::door` names every
item of `verbatim-process` and `verbatim-win32` it uses, and the outside
crates the tier check names; its tests use those two crates directly. Its
code is safe but for the executable's start, which changes the environment
before any thread runs.

## The process and its threads

- The main thread hands the run's clock on (`clock::hand_on`); reads
  `settings.toml` once and writes nothing, a file that cannot be read
  giving the defaults with a warning; chooses the log filter, `RUST_LOG`,
  else the filter of `settings.toml`'s `log_level`, a filter that does not
  parse, or a level of no name, passed over with a warning, and puts it in `RUST_LOG` for every
  child to inherit; parses the launch's log folder the guardian handed in
  `VERBATIM_LOG_FOLDER`, a missing or malformed value ending the start with
  `StartFailed`'s code; starts the log's writer last
  ([verbatim-process](verbatim-process.md), `log`), so no thread runs
  while the environment changes; holds the processes
  `VERBATIM_IGNORE_PIDS` names, through `verbatim-core-shell-logic`'s
  `Ignored::hold` over its recorded process calls
  (`windows::IgnoredProcesses`, `windows::hold_ignored`); reads what the keyboard hook starts with
  (`keys::KeysStart`: the Verbatim keys, NVDA's two speech interrupt
  settings and the keyboard layout's gesture table) and what speech starts
  with, after loading the strings of the settings' `locale` into the
  interface's language loader (`locale::load`), so that speech and the menu
  are made in the user's language (`speech::SpeechStart`: the speech section, read only, and the
  configured theme, its sounds loaded, or the built-in one when it cannot
  load), the locale folder and the sound files read through one
  `Recorded<Disk>`, so each read is an input line; parses what the end-to-end harness sets (`harness`: the ready
  event and the test audio, which a value other than `null` refuses, ending
  the start with `StartFailed`'s code); parses its recording arguments and
  starts its recorder (`books/dev/src/explanation/design/recording.md`, "Enabling a recording"), whose
  `process` line holds Core's `Start`: every read it made of its
  surroundings at its start, once, before its log's writer (`first`): its
  command line, its own folder, the settings file's bytes as read, and
  each environment variable it reads (`first::VARIABLES`), from which every
  later parse, the settings and the ignored processes among them, is made,
  live and in the replay alike; and at
  the `video` level names its sound file, `speech-core-<pid>-<generation>.wav`,
  which speech's tap writes with its start on the run's clock; makes both
  ends of the GUI's channel (`verbatim_gui::menu`), the handle going to
  Core's thread in its `Start`, whose reducer's part, the reader settings,
  Core's own process and the announcement's words, `Start::new` writes in
  a `send` line that Core's thread takes before it makes the reducer;
  spawns Core's thread; waits once for
  Core's inbox, which the shell publishes as it starts
  (`core_exit::inbox`); and then runs the GUI, Verbatim's tray icon and
  exit-only menu ([verbatim-gui](verbatim-gui.md)), on this thread for the
  process's life, its Exit posting `Item::Quit` to Core's inbox. Every
  `Item` but `Arrived` crosses to Core's thread as `ToCore::Item`,
  stamped by a `send` line on its sender's thread (`From<Item> for
  ToCore`); a message the I/O thread read crosses as `ToCore::Arrived`,
  stamped by its `receive` line. A loop
  ended by Core's exit (`LoopEnd::Asked`) parks the thread while Core's
  thread ends the process; a loop that ended unasked restarts Core
  through the panic path's `ReleaseHeldKeys`, carrying
  `Lost::GuiLoopEnded`, which Core's thread logs as the GUI's loss and
  ends with `Panicked`'s code, since a Core without its GUI cannot open
  its menu; and wxWidgets failing to start ends the process with
  `StartFailed`'s code. The executable embeds the application manifest
  (`build.rs`), whose Common Controls v6 declaration wxWidgets needs to
  start without a modal warning box.
- Core's thread, named verbatim-core, at `Highest`, runs `shell::run_core`,
  which takes everything it owns by value in a `Start`, so the main thread
  may call it or spawn a thread that does; the thread ends the process
  itself when `run_core` returns, which is only when Core could not
  start, or panics before Core's loop. It starts the shell: the
  control plane on the control pipe, a pipe another process holds ending
  the start with `StartFailed`'s code (`shell::Unstarted::ControlPipe`);
  then its devices (`shell::Attached`): speech first, then the keyboard hook,
  telling Core's inbox the hook is installed (`Input::Hooked`, a fact of
  Core's readiness); then the reducer, whose first effect is the start sound, at every
  start, a restart's included, and serves them (`serve_to_end`) until a wait fails, when it
  logs the defect and ends the process with the defect's code, the
  reducer still held, as the panic hook ends it before unwinding: dropped,
  the reducer would drop every live child's open pipe, each logged as a
  stray.
- The shell I/O thread, `verbatim-core-io`, at `Highest`, started with the
  shell, runs `ReadSet::serve`: it reads every child's message pipe,
  decodes each frame once, as its child's pair's message (`FromChild`, the
  listener's `FromListener` or an outpost's `FromOutpost`, by the kind the
  child was launched as, given with its pipe), and posts it, or that it did
  not decode, and each pipe's end to Core's inbox. It only reads and
  decodes; Core's thread turns each message into the reducer's input.
- The keyboard hook's thread, `verbatim-input-hook`, at `Highest`
  ([verbatim-input-windows](verbatim-input-windows.md), "Core's ports"):
  it posts each key's effect on speech to the speech queue's completion
  port, then puts each key Core takes something from in Core's ring
  (`RootPort::ring`, `keys::RING_KEYS` keys), whose push wakes Core's
  port under the ring's own key; Core's wait drains the ring, each key a
  thing taken in turn. For each key it reads the view Core's thread
  published last: after every step and before its effects, Core's loop
  hands the reducer's `hook_view` to `Shell::publish`, which stores it
  through the hook's `ViewPublisher`, kept in `shell::Attached`, so it is
  written by Core's thread alone. Core's start reads its own integrity
  level (`door::process::own_integrity`) for the view's integrity part;
  an unreadable level is logged once, and holds no key.
- Today's speech pipeline's threads, in this process: its queue thread,
  taking the speech queue's port, its synth thread, which drives a
  synthesizer host (`verbatim-synth-host.exe`, beside the executable,
  eSpeak NG or OneCore), and the mixer's audio thread, registered with
  MMCSS as "Pro Audio", and its delivery thread, at `Highest`. Their
  report of a mark reached or an utterance ended of Core's is posted to
  Core's inbox as `SpeechProgress`.
- The control plane's thread, `verbatim-control-plane`
  ([verbatim-control](verbatim-control.md), "The control plane"), which
  serves the control pipe and posts each request it hands to Core to
  Core's inbox; speech's threads post it the speech frames.
- A launch thread, `verbatim-launch-<generation>`, per launch.
- Windows' pool runs each exit wait's callback, which posts the exit's
  generation, or a watched program's run, to Core's inbox and nothing else.

A panic on any of the shell's threads ends the process with a reader's
panic code, after a defect's line. A failed wait of Core's
port, or of the shell I/O thread's, which posts its error to Core's inbox
and so fails Core's wait, ends it the same way with the `Defect` code: the
restart path of `books/dev/src/reference/adr/0010-the-guardian.md`.

## Core's loop

The loop is the shell's neutral half, `verbatim-core-shell-logic`'s
`serve`, which the replay runs too; this crate re-exports it and gives it
the live shell (`Shell` and `Waits`). `serve` first steps `Input::Time` at the start, which brings out the
effects `Reducer::new` queued, given Core's own process as `main` read it,
the listener's launch and Core's own outpost among them, so that
Core does not wait before its first child is launched. Then, for each
thing a wait of its port brings, it steps `Input::Time` first when the
reducer's next wake (`Reducer::next_due`) is due, then what was brought. The
wait ends at that wake, read from the reducer before each wait, so the shell
holds no copy of it. Each thing is turned into inputs
(`Shell::take`) just before it is stepped, so the resource table moves
with the reducer: a launch's resources are taken in when its `Launched` is
stepped, not when the wait brought it. A key the hook told is turned into
inputs there too, by the reducer's records as they are then
(`Steps::key`, `verbatim_core_rewrite::hooked`), so a key behind another
in the same drain is resolved after the first is stepped (ADR 0003, "Keys
and commands"). A `FromHook::WakeRefused` the hook put behind a key whose
wake Windows refused is logged as a defect there, since the hook thread
may not log.

`steps` applies a step's effects in the order given. An effect whose result
is known at once puts its input on a list, stepped only once the whole
effect list is applied, in the order made, each one's effects applied the
same way, so that a job's effects never come between two of an earlier
step's, as a `Say` after a `StopAllSpeech` meant to stop it would. These are
`RefusedHung`, `Opened` or `Unopened`, `Checked`, `Worked`, and an
`Exited(EndedByCore)` for a close whose wait could not start.

## The effects

- `Send(sending)`: with a window, an `Ask` whose window Windows reports
  hung, a ghost taken as the window it stands for, is not written and is
  answered `RefusedHung`. Otherwise the message is encoded and given to the
  `PipeWriter` of the child whose generation `sending` names. A
  failed write is logged and leaves the entry's writer `Broken`, which
  drops every later message unwritten, so a message after a broken pipe is
  no defect: the pipe's end, which the I/O thread reads, is the one path by
  which a child's end reaches the reducer. Core makes a `Send` only through
  the child's `Open`, before its `ClosePipe`, so no sequence of Core's
  reaches a child with no entry; the table stays the writer's one owner,
  since a write in flight holds its buffer past the close, and its lookup's
  miss is the shell's one check, logged as a defect.
- `Launch(ticket, kind)`: a launch thread makes the child's two
  overlapped pipes of `EVENT_PIPE_BUFFER`, its job, with no kill on
  close (`verbatim_process::launch_kept`), and its log
  file, `listener.log` or `outpost-<generation>.log`, and starts the child
  with its launch line (`verbatim_process::arguments::rewrite`): its
  `--generation`, the listener's `--ignore-pids`, an outpost's `--classic-uia` from
  `uia.remote_operations`. Its one answer is its reply token, which
  carries the reducer's `LaunchTicket` back: `Launched` with the
  resources, or `LaunchFailed` when the token is dropped unanswered, by a
  failed launch, a panic or a thread that never started. The ticket comes
  back once, so no generation is launched twice and the table's insert
  has no duplicate to refuse.
- `Open(generation, run)`: inline. An ignored process is `Unopened`;
  otherwise `Windows::open_run` opens the process once by id through
  Core's recorded process calls and judges it by the one rule for "ended",
  `run_state`: its creation time, then a wait of zero, since an exited
  process whose handles are held still opens with its creation time; then
  reads its token's integrity level on the same handle, which is
  `Integrity::Unreadable` when the token cannot be read. A run gone,
  refused, of another creation time or exited is `Unopened`.
- `ClosePipe(open)`: takes the `Open` that the launch's ticket became
  as its `Launched` was stepped, so a pipe is closed once and only after
  its child runs; closes the writer, which writes what it holds first; has
  the I/O thread stop reading; and starts an `ExitWait` on a copy of the
  process handle, whose callback posts the shell's `Exit`, which only that
  close makes. A wait that cannot start ends the child's job with
  `ENDED_BY_CORE` and is answered `Exited(EndedByCore)`.
- `EndChild(generation)`: `TerminateJobObject` with `ENDED_BY_CORE`. Its
  `Exited` is the `ClosePipe` before it's.
- `Watch(runs)`: inline, for each run not watched yet: the run is judged
  by `run_state` on one open, and a running run gets an `ExitWait` whose
  callback posts `Item::ProgramExited(run)`; one gone or whose id names a
  later process is posted at once; one refused or failed is logged and not
  watched, and a wait that cannot start is a defect log, the run not
  watched and Core not ended (`docs/design/typed-protocol.md`, section 7.3).
  A run's wait, and its handle, is kept until the next `take` after Core
  stepped its `ProgramExited`, so no other process can take its id while
  Core still holds its record. The shell lives as long as Core, so a
  listener's restart touches no watch.
- An `Open` Core drops undischarged, a defect, logs it on the defect
  target and posts `Item::Strayed` to Core's thread, which ends the child
  as `ClosePipe` and `EndChild` would; Core takes its exit as one of a
  generation it no longer holds.
- `Check(windows)`: inline: the hung ones, and what is in use (the root
  owner of the window in front, a ghost taken as its hung window, and the
  thread with the keyboard focus), `None` with no window in front.
- `Shell::focus_window()`'s work: inline, NVDA's `objectWithFocus` window:
  the foreground window, or the desktop window with none, then its
  thread's focus window, or that window when the thread names none;
  answered `FocusWindowRead`: the desktop window, a ghost with the hung
  window it stands for, a hung window, a program's window with its facts
  and its process, or `Gone`.
- Each effect of one trace's is made under it (`trace_of`,
  `verbatim_log::under`), so every line its making writes shows it.
- `Log(trace, decision)`: at the levels of
  [logging and latency](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0011-logging-and-latency.md),
  section 3.4 (`Decision::severity`).
- `Gesture(trace, gesture)`: the key's `input` line.
- `Play(earcon, trace)`: the sound, or the theme's words for it, through
  speech's token.
- `Ready`: logged as information, and the harness's ready event set, when it
  named one.
- `Started`: posted once to the control plane as a `JobStarted` frame
  (`control::job_frame`), whether or not a client is subscribed: only the
  plane knows.
- `OutpostEnded`: posted once to the control plane, which writes it to
  its event subscribers; `Decision::Exited` logs the exit. The shell
  also says which child's log must have a closing line, by its exit code
  (`log::exit_read`), a quit's readers among them.
- `Answer`: given, which posts the reply to the control plane.
  `AnswerAfterSpeech`: given once the speech queue has taken everything
  posted before it (`SpeechManager::after_queued`), so on a speech
  connection every utterance Core said first arrives before it.
- `Exit`: the control plane writes what was posted to it, up to one
  second (`ControlPlane::finish`), the log writes its closing line
  (`log::finish`), and the process ends with code 0.
- `Say(id, key, speech, unsaid)`: stamped `said` on the run's clock as
  the shell applies it, which completes its path (`Unsaid::said`); the
  path goes to the latency ledger, then the utterance is spoken by
  today's pipeline under Core's own id and its trace (`SpeechManager::say_as`), queued behind what is said, fenced by its
  key, so that a later key's cut drops it if it arrives after. The three
  speech effects reach the devices as a `speech::SpeechEffect`, a sealed
  record made by one constructor each. `StopAllSpeech`: `SpeechControl::cancel`.
  `DropStaleSpeech(ids)`: `SpeechControl::drop_utterances`. Each is one
  post to the speech queue's port. Their marks and endings come back as
  `SpeechProgress`; an id the pipeline minted itself, at 2^63 and above,
  is no utterance of Core's and is not told.
- `Profiles`: logged as routine detail; today's pipeline speaks under the settings
  it started with.
- `SendKeys`: sent with one `SendInput` through the recorded `ShellApi`
  act (`shell/sending.rs`); keys Windows did not take are logged and lost.
  A key reaches the unsent keys only while the published view holds
  keys, so none are sent before Core's first view.
- `ReleaseAtExit`: each key Windows still has down released, through its
  own act.
- `Press`: logged as a defect; no command presses a chord yet.
- `Work`: answered inline through `Work::ask`, whose `Asked` pairs each
  kind with its own `WorkAnswer`, so no work can be answered with another
  kind's answer or number: the acceptance facts, the foreground window and
  the focus window are read with calls to Windows on window handles alone;
  every other kind is logged as a defect and answered
  `not_built`, which Core's job takes as `WorkFailed::NotBuilt`, apart
  from a real failure. `AbandonWork` does nothing, since every work is
  answered at once.

## The latency ledger

`latency::Ledger` keeps one record per utterance Core says, from its
`Say` until its line is written
([logging and latency](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0011-logging-and-latency.md),
section 4.4). The shell hands it each utterance's path before speech is
given the utterance, so the record is there before any of speech's
callbacks; those come on speech's threads, each a short lock, each
handing the time it read once for its event (the queue's is the speech
frame's too, and the device clock's comes from the callback's own
`Instant`). A record's life is one value, `Said`, `Queued`, `Started`,
then `Playing`, each stage's stamps held in the variant reached; it
leaves at its line or its end. An utterance of a trace already
measured is `Unmeasured`, so a trace has one line, for its
first utterance said. The ledger keeps at most 256 live records, the
oldest leaving unwritten past that. The line is formatted outside the
lock.

The line is made from the control protocol's `LatencyRecord`, with the text
spoken and the last key, which the record does not hold, beside it. The
ledger keeps the last 100 records, and `Ledger::reader` gives the control
plane's thread the way to copy them out under the lock, which answers
`Latency` without a request to Core's thread. `Ledger::said`, on Core's
thread, and speech's callbacks can wait for that copy, at most 100 records.

One line per trace, written by `latency!` with its trace, when
the device's clock passes the first frame, or, with no clock, when the
device takes it, or when the utterance ends first; an utterance that ends
before its first frame writes none. Its opening sentence gives the total,
the time to speech and to sound and the wait behind earlier speech; the
event's stages come from the path (the cause, with the listener's queue and
check, Core's queue, each ask's
crossings and calls, blocking work and running other jobs, the reducer
and the hand to speech), the speech stages from the callbacks; it closes
with the time from the last key (`LastKey`, which the hook writes and
the ledger reads as a `SeenKey`) when that key came before the queue.
Two stamps out of order leave the line out, with a defect, and a device
clock's time that cannot be placed on the run's leaves it out with a warning.
Each of the newest 256 traces has one line, its first utterance's. The speech
frame's event time is the cause's, for a key or a reader's event, as the
ledger gives it.

An error logged anywhere in Core's process posts `Item::ErrorLogged`
(`log::on_error`) with the trace its line was written in, and the reducer
answers `Input::ErrorLogged` with one `Play` of `Earcon::Error` on that
trace, or on one of its own, and logs nothing.

`Effect::ShowMenu`, Verbatim+V's, posts the GUI `show` with
`Placement::CentreOfDesktop`, NVDA's placement; a post the GUI refuses,
once its loop has ended, is logged as a warning. `Effect::Exit(Leaving, TraceId)`
runs `CoreShell::exit`, which never returns, in this order: `exiting` is
set, so the guardian judges only its exiting limit; one deadline is
fixed, `EXIT_LIMIT`, 2 seconds from now; the GUI is asked to end; for
`Leaving::Quit` the exit sound is played and waited for until the
deadline (`Devices::farewell`, a warning when it is not heard), and for
`Leaving::Replaced`, nothing is played; the GUI's end is
waited for until the same deadline, a warning when it does not come;
the exits of the readers whose pipes the quit closed are waited for until
the same deadline (`await_exits`, while the resource table still awaits
one), each code read through the recorded process calls and none stepped, and
anything else the inbox brings is taken and dropped, so that a recording
holds every reader's exit code; the
control plane finishes within `PLANE_FINISH`, writing the `sound: exit`
frame among the rest; the log's writer drains; and the process ends with
`Stopped`'s code.

## The control plane

The plane ([verbatim-control](verbatim-control.md), "The control plane")
is started before speech, so that speech's first frames are in its
startup history, and is held by the shell, so that dropping the shell
ends its thread and releases its pipe; it has a sink that posts each
request it forwards to
Core's inbox as `Item::Control`, turned once into the shell's `Control`
(`control::control_of`; `Item` and `Control` are `verbatim-core-shell-logic`'s
`inbox` types over the shell's live parts); its failure is posted as `ToCore::PlaneFailed`,
which fails Core's wait as the I/O thread's does. Core's thread takes
each in turn: `Status`, `DumpFocus` and `DumpQueue` are read between two steps from
the reducer's records (`Steps::status`, `Steps::focus_report` and
`Steps::queue_report`, turned into the protocol's shapes by
`control::status_reply`, `control::focus_reply` and `control::queue_reply`)
and answered at once, in D5's shape: each focus entry with its API, each
reader's held ids listed, a pending entry's wait as the place in Verbatim's
source it waits at (`WaitsAt`), and the front's request with the peer it is
asked of;
`AwaitIdle` and `DumpTree` are stepped as `ControlInput::AwaitIdle` and
`ControlInput::DumpTree` with a `Reply` whose answer, or drop, answers
the plane's `Responder` once (`control::idle_reply` and
`control::dump_reply`, which turns the reducer's `Dumped` into the
protocol's `TreeDump` and its `DumpFailed` into `TreeNotDumped`, each field
by name); `Quit` stops the
keyboard hook, so no key joins the unsent keys after it, and is stepped as
`Input::Quit(Leaving::Quit)`; `OpenMenu` steps nothing: the GUI is asked
to pop the menu at the pointer, as a click on the tray icon does, and the
client is answered `Ok` once the GUI's channel takes the post, or with
`MENU_ENDED`'s error once the GUI's loop has ended
(`control::answer_open_menu`). The shell takes each of Core's records it
writes apart with the record's `into_parts`, which names every field, so
that a field Core adds does not compile until the shell writes it; the
focus report's entries, read by reference, are still read through their
accessors.
The hook's report that it handled the harness's numbered key is stepped
as `Input::HarnessKey`. Once speech has started it posts the plane, in one call
(`PlaneInbox::speech_ready`), a reader of the active synthesizer
(`SynthName`), which the plane reads as it writes a `Status` reply, and one
of the latency records (`LatencyReader`), which it reads for a `Latency`
reply; before then the one names none and the other is empty. Speech's
events post, through the plane's `Broadcast` constructors, `Speech` as an
utterance is queued, `SpeechStarted`, `Sound` and `SpeechPaused`, and
`SpeechEnded` before Core is told of the end, so a harness answered idle
has been sent every end first. Core's exit finishes the plane, which
writes every frame posted before it ("The effects").

## Under the guardian

Core runs only under [verbatim-guardian](verbatim-guardian.md)
([the guardian's design](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0010-the-guardian.md)).

- The main thread installs the panic hook first (`core_exit`), then takes
  the link `--guardian` names (`GuardianLink`), and `--extensions-off`.
  Without the link it reports that Core runs only under its guardian and
  ends with `StartFailed`'s code; so does every failure before Core's
  thread runs. It installs the unhandled-exception filter, and reads
  `VERBATIM_CONTROL_PIPE`, which names the control pipe in place of the
  default, `VERBATIM_LOG_FOLDER`, the launch's log folder, and, in a debug build only, `VERBATIM_TEST_FAULT`
  (`harness::Fault`: `panic-core`, `panic-thread`, `crash`, `fast-fail`
  or `hang`, injected as Core's first wait returns; `hang-start`, which
  parks Core's thread before it sets `started`; or `crash-at-exit`, an
  access violation, and `fast-fail-at-exit`, a fast fail, once it set
  `exiting`). A release build ignores the
  variable, so one left set cannot stop Verbatim starting. A debug build
  reads `VERBATIM_TEST_HOOK` (`harness::Keyboard`): `none` installs no
  keyboard hook, which every test that starts a real Core sets, since a
  test's suspended or dumped Core would stall each key on the desktop for
  the Verbatim under test ([containment](https://github.com/Neurrone/verbatim/blob/main/docs/design/containment.md),
  section 4); any other value ends the start. A release build ignores it,
  so it always installs the hook.
- Core's thread writes the busy stamp: idle before each wait of its port,
  busy after it, so the guardian reads a turn that does not end as one
  value that does not change. It sets `started` just before its first
  turn (`CoreShell::mark_started`).
- The guardian's two stop events are waited on Windows' thread pool
  (`watch_stops`), whose callback posts `Item::Stop` to Core's inbox;
  Core's thread stops the keyboard hook and steps a quit, its `Leaving`
  saying which: `stop_quit`'s is `Leaving::Quit`, and `stop_replaced`'s,
  a new launch's, `Leaving::Replaced`, which leaves with no exit sound.
  Core's exit sets `exiting` before it ends with `Stopped`'s code.
- A panic: the hook writes the panic line straight to
  standard error (`log::write_panic_line`). On the hook's thread the
  process then ends at once with `Panicked`'s code. On any other thread the hook first asks the guardian
  for a snapshot through the crash record (`handshake`) and waits for it;
  a thread other than Core's then posts `Item::ReleaseHeldKeys`, carrying
  `Lost::Panicked` with the thread's name, and parks, and Core's thread
  ends the process with `Panicked`'s code at its turn;
  on Core's thread the unwind ends it so. A native exception runs the
  same handshake from the exception filter and ends the process with the
  exception's code; a second crashing thread parks.

## The resource table

`table::Table` holds each launched child's writer, its `Kept` (job,
process handle and pid) and its exit wait, by generation; Core's thread is
its one writer. An entry is one value: `Launched` from the stepping of
`Launched` until `ClosePipe`, then `Closing`, whose ending is `Waiting`
with its wait or `Exited`. It keeps its writer until the writer has closed
or failed, since a write in flight keeps its buffer until its completion
reaches Core's port, and the exit's post and that completion come by
different paths in either order; the entry leaves when both have come. A
write's completion finds its writer through `PipeWriter::owns`. An exit's
post carries only its `Exit`, the generation its wait was started for: the
shell reads the exit code through its recorded process calls,
`Windows::exit_code` of `verbatim-core-shell-logic`, which opens the child
by its id while the table's handle keeps that id from reuse and reads its
code, so that the replay answers the read where the shell made it, and
parses it once (`ExitRead::end`, `ChildEnd::parse`); a code Windows
will not give is logged as a defect and stepped as
`ChildEnd::Unread`, so the reducer is never left to its own bound; and an end that is
a defect of Verbatim's own (`Malformed`, `Defect`, `Panicked`, a crash or a
code no reader's end has) is logged as a defect; the reducer's
`Decision::Exited` writes every end as information.

A child's writing end that cannot join Core's port takes the pipe's-end
path, as a read end does in `ReadSet`: its read end is dropped unread,
`Launched` is stepped, and Core's thread posts itself `Item::Unjoined`,
whose take steps `PipeEnded`, so `LaunchFailed` keeps its one meaning, a
child that never started. An exit whose wait cannot start likewise ends the
child and posts `Item::Unwaited`, whose take steps the exit as
`EndedByCore`. Each failure thus reaches the reducer as a stamped
hand-off, which the replay takes as recorded.

The table is generic over its writer, child and wait, so its rules are
tested without processes.

## Limits

- The hook's gesture table is today's (`verbatim_input::Tables`), as the
  replay's is: it swallows the review keys, the menu's and the time keys,
  for which the rewrite's Core has no command yet, so they do nothing.
- The view's keyboard thread is not published, so a console window's
  typed text is read with the layout of the thread Windows names; the
  console's own thread comes with the terminals' re-add.
- Speech settings are read once and never saved, and no profile applies.
  The interface language is not loaded, so the synthesizers' names are
  the built-in English ones.
- A synthesizer or audio device that cannot start, or a hook that cannot
  be installed, ends Core's start with the `Defect` code; the guardian's
  item gives these their own codes.

- Core's end sends its unsent keys, in order, with one `SendInput` through
  the `SendKeys` act, before it ends the process.
- No child gets a trace ring section yet: the trace's item adds it to the
  launch.

## Tests

`src/tests.rs` runs Core's loop over a stand-in shell: the listener's
launch is applied before the first wait, an inline result is stepped
after the rest of its list, and `Time` is stepped first when due. Its key
tests run the hook's wiring with a real decision machine over the gesture
table the hook starts with and a real reducer (`Steps::key`): Shift and
Right Control, which the hook names no gesture for, reach Core as presses
that pass, and F as one that is unbound; Insert, the Verbatim modifier,
pressed and released alone reaches Core as one press that cuts speech, is
a modifier and runs nothing. The shell's other tests and
`tests/children.rs` run with `shell::Detached`, no hook, no speech and a
GUI whose loop has gone, so every menu post is answered `Ended`.
Core's thread makes its posts to the GUI through `MenuApi` over the GUI's
handle (`menu::Gui`) wrapped in `Recorded`: the menu popped at the desktop's
centre or the pointer, answered whether the GUI took it, the GUI's end
asked for with its bound, answered with the end as an object of its own
(`menu::GuiEnding`, recorded with an id), and the wait, which takes that
end and is answered `Gone` or `TimedOut`, so no wait can be made for an
end not asked. The shell's `Devices::end_menu` gives the end and
`Devices::menu_ended` consumes it. So each is a typed
line the replay checks where the shell makes it and answers from the log;
the GUI's own drawing is not replayed.
Its acts on its process and its harness that no hand-off line holds go
through `ShellApi` over `verbatim_live::core_shell::Shell` wrapped in
`Recorded` (`harness::Acts`): the harness's ready event set, answered
`Set` or Windows' code, which the replay makes where the shell does; and a
test's fault, whose `call` line is written before the act, which may end
the process. The guardian's busy stamp is written each turn and recorded
nowhere, and its exiting signal is set unrecorded: the page holds no input
the replay reads.
`shell`'s test fails Core's wait with the shell I/O thread's failed wait,
which then ends the process as Core's own failed wait does.
`shell`'s control tests (`src/control_tests.rs`) run a shell with a real
reducer and a client over a real pipe of each test's own: a held control
pipe fails the start; `Status` is answered from the reducer's records
with nothing stepped; `AwaitIdle` is stepped with a token whose answer is
the client's reply and whose drop answers it abandoned; a tree dump is
answered that it is not built; each of the four quit sources (the
plane's `Quit`, the menu's Exit and the guardian's two stops) stops the
hook and steps its `Leaving`; `OpenMenu` pops the menu at the pointer
and is answered `Ok`, and once the GUI has ended is answered with the
error; an error logged plays the error sound; a lost GUI loop ends Core's
loop with the GUI's own reason and log line; and an outpost's end and
an entry's start, field for field, reach an event subscriber. `control`'s and `harness`'s tests hold each
field of the idle report, the plane's failure, and each value of the
harness's variables.
`speech`'s tests (`src/speech_tests.rs`) hold the speech bridge to what
it tells Core and reports to the plane, in the one order sent: a mark,
the end reported to the plane, then the end told to Core; speech and its
start reported; nothing told to Core of the pipeline's own utterance or
of a mark Core never numbered, and a
synthesizer's saved settings as their kinds, an out-of-range number left
out. The tests take their request numbers from `verbatim-model`'s
fixtures.
`table`'s tests hold an entry until both its write's completion and its
exit have come, in either order. `tests/children.rs` runs the shell with
the real listener and outpost executables over real pipes, with no
desktop input, each test's own code playing the reducer: each child is told
`Launched`, answers its first ping and, at `ClosePipe`, is told `Exited`
with `PipeClosed`, its resources released; a missing executable is told
`LaunchFailed`; an ended child exits `EndedByCore`; a request whose window
is hung is refused and never written; and a program opens with its level
only while its run runs, not when ignored, of another creation time, or
exited with its handle held. Build the readers first:
`cargo build -p verbatim-reader-windows --bins`. `cargo xtask check` on a
change that reaches only this crate does not rebuild them, so its run
uses whatever reader executables the target already holds, which may be
stale; `cargo xtask ci` builds every package's executables first.
