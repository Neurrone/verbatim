# verbatim-guardian

Verbatim's guardian, `verbatim-guardian.exe`
([the guardian's design](https://github.com/Neurrone/verbatim/blob/main/books/dev/src/reference/adr/0010-the-guardian.md)).
It holds the session's single instance, starts the rewrite's Core
(`verbatim-core-rewrite.exe`, built from
[verbatim-core-shell](verbatim-core-shell.md), beside it) in a
kill-on-close generation job, judges Core's exits and hangs, restarts it
under the restart breaker, writes Core's dumps from outside, and follows
the end of the session. It is named `verbatim-guardian.exe` while
verbatim-app builds `verbatim.exe` (Claude,
2026-12-09). It is a Windows-specific crate and depends on
`verbatim-log`, `verbatim-process`, `verbatim-win32` and
`verbatim-i18n`: no COM, no UI Automation and no third-party native code.
It holds no unsafe code but for the clock's hand-on at the start of
`main`; every Windows call is in `verbatim_process::guardian`
([verbatim-process](verbatim-process.md), "The guardian's calls").

## The modules

- `main`: installs the panic hook (`log::write_panics`), hands the clock on,
  refuses a malformed recording argument and a non-interactive session on
  the standard error it was given, and runs the launch. Once the launch holds
  the instance it makes the launch's log folder and hands it to Core in
  `VERBATIM_LOG_FOLDER`, makes `verbatim.log` there its standard error, which
  Core and the recording process inherit, and starts its log
  ([verbatim-process](verbatim-process.md), `log`) with `RUST_LOG`, else
  `info`, a filter that does not parse passed over with a warning. It takes
  `--judge-steps`, keeps Windows Error Reporting away
  (`SEM_NOGPFAULTERRORBOX`, which Core inherits), raises the screen reader
  flag, clears it at a console close, and runs the guardian's thread to its
  end, clearing the flag. Each of its ends, the Windows session's among them
  (`run::session_ended`), writes the log's closing line (`log::finish`).
- `launch`: a launch's steps (design, section 3.3). It creates the
  instance pipe, before the process has a log or a thread: what it meets is a
  `Met`, written to the standard error it was given as it happens and again
  at the start of the guardian's log. If the pipe is held, it opens it, checks the holder's image
  against its own path, case-insensitively, and asks it `REPLACE`. A
  holder the launch can open, made before the launch connected, whose
  image is not Verbatim's is a squatter: it is ended with
  `ENDED_BY_GUARDIAN`, waited for up to `TERMINATED_BOUND`, and the launch
  starts again. Within the same bound it waits for the processes the
  ended holder started (`children`), since the holder's kill-on-close job
  ends an old Core only as the holder's handles close, and that Core,
  exiting after it, still serves the control pipe a new Core needs; a
  child still there at the bound is logged and left. A pipe the launch is refused, held at a higher integrity
  or by another account, fails the launch. A
  `DECLINED` answer fails the launch; after `REPLACING` it closes the
  pipe and waits for the holder's process to exit, then starts again. One
  `REPLACING_LIMIT` (45 seconds), counted from the request, bounds the
  answer and that exit together; past it the holder is ended. A
  holder that cannot be ended fails the launch. Each way a launch fails is a
  `Failure`, whose `tell` writes it to the standard error and shows it in
  NVDA's message box for a running copy it could not end, in the built-in
  English: plain words, then its `Display`, the detail with the system's
  code.
- `recording`: a recorded run's guardian side (`books/dev/src/explanation/design/recording.md`,
  "Enabling a recording" and "The recording process"). `main` takes `--record` and `--record-folder`
  before anything else and checks the folder before the launch; once the
  launch holds the instance, `recording::start` takes the folder with the
  guardian's own log, `guardian-1.jsonl`, created new, and starts
  `verbatim-recorder.exe` with its handles. `run` waits for its `ready`
  in `Phase::AwaitingRecorder` before the first Core, at most 35 s or 5 s
  after the recording process's end; hands each Core generation its
  `CoreRecording`, `video-failed` when `video_running` is not set and
  `recorder-failed` when the recording process never got ready; and
  writes a `generation` line at each Core's start and end and an `exit`
  line for each process it sees end.
- `logic`: the pure rules, tested with a scripted job. `judge_exit`
  turns an exit (`CoreExit`) and what was asked (`Asked`) into `Then`,
  restart or exit, counting abnormal exits in the `Breaker` (120-second
  window; the third exits, and the restart after two runs without
  extensions). `StampWatch` judges the busy stamp stuck at its fourth
  read of one nonzero value; `Judging` reads it once a step limit, only
  under `--judge-steps`, and starts again after a debugger or a resume.
  `GenerationWait` waits out a
  dead Core's generation: the clean wait until the job empties or the
  shutdown limit passes, then the job ended and each process waited for
  by handle, at most 56 at once, up to the terminated bound;
  `GenerationGone` is the one token that lets the next Core start or the
  guardian exit.
- `run`: the guardian's one thread. Its state is a `Phase` (`Starting`,
  `Running`, `Stopping`, `Ending`, `AwaitingSession`) and an
  `Instance` (`Listening`, `Asked`, `Declined`, `HandingOver`), each
  variant holding only what is valid in it. One wait,
  `GuardianWindow::wait`, covers the phase's handles, the instance pipe's
  event and the hidden window's session messages, with the earliest
  deadline as its timeout. Core setting `exiting` enters `Stopping` with
  `then: Exit`, as a stop the guardian set does, so an exit or a crash
  after it is judged as asked; an exit that wakes the guardian before it
  has seen `exiting` reads the event first, so the order of the wait's
  handles does not change the judgement. The answer to a launch is written
  synchronously, bounded at 1 second, on this thread.

## Core's run

- Core starts inside a new generation job, placed in it at its creation
  with `PROC_THREAD_ATTRIBUTE_JOB_LIST`, with `--guardian` and the
  seven handle values of its link (`CoreLink`): the Core page and the
  events `started`, `exiting`, `snapshot_wanted`, `snapshot_taken`,
  `stop_quit` and `stop_replaced`; the breaker's restart without
  extensions adds `--extensions-off`.
- `started` not set within the startup limit (14 seconds), or Core not
  exited within the exiting limit (15 seconds) of setting `exiting` or of
  a stop the guardian set, is a hang: the guardian snapshots Core, ends it
  with `ENDED_BY_GUARDIAN`, waits for its exit up to the terminated
  bound, and then for its generation.
- A crash or a panic sets `snapshot_wanted` from Core's handshake; the
  guardian snapshots Core, sets `snapshot_taken`, and ends Core if it has
  not exited within 2 seconds.
- Every end of Core is judged once, at Core's exit, then its generation
  is waited out, and only then does the next Core start or the guardian
  exit. A crash's or a hang's dump is written after that, on the one
  dump thread at below-normal priority, which writes the dumps one at a
  time in order, since the debug help library is single-threaded, as
  `dumps\core-<UTC time>-<pid>-<reason>.dmp` beside the executable, the 10
  newest kept; the guardian joins its dump thread before it exits. The
  snapshot's clone of Core's address space breaks away from the
  generation job, which allows it, so the generation's wait and end never
  meet it; the snapshot's free ends it, and so does the guardian's
  death.
- A launch that asks while Core runs is answered `REPLACING`; the guardian
  sets `stop_replaced`, waits out Core and its generation, and exits for
  the launch to take the instance. One that asks while Core starts ends
  Core at once and is handed over the same way. A replacing launch that
  dies leaves the guardian listening again, its `then` restarting Core.

## The session

`QueryEnd` marks the session as possibly ending; a Core exit then waits
(`AwaitingSession`) instead of restarting, and a cancelled end restarts
it, unless a launch asked meanwhile, which takes over as at a
generation's end. A confirmed end clears the flag and ends the process at once; the
generation job's kill-on-close ends Core and its children.

## Test settings

A debug build reads `VERBATIM_GUARDIAN_TEST_INSTANCE`, a suffix to the
instance pipe's name, and `VERBATIM_GUARDIAN_TEST_DUMPS`, the dumps'
folder; `VERBATIM_GUARDIAN_LEAVE_FLAG` leaves the screen reader flag
alone. Core reads `VERBATIM_CONTROL_PIPE` and, in a debug build,
`VERBATIM_TEST_HOOK`, which the guardian's tests set to `none` so that
their Cores install no keyboard hook, and `VERBATIM_TEST_FAULT`
([verbatim-core-shell](verbatim-core-shell.md), "Under the guardian").

## Limits

- No trace ring section, so no trace window is written beside a dump;
  the trace's item adds it.
- The interface language is not loaded, so the message box is in
  English.
- A panic on the hook thread ends Core with no snapshot and no dump, as
  its handshake is not run there; the panicking input's one-line dump is
  not written; and the `MayBlock` token is not passed through every call
  that may block.
- The restart's silence budget, `CoCancelCall` of MSAA calls and the
  `WM_QUIT` filter's removal are not built; nor is the sending of
  the unsent keys, which waits for the hook's rewrite.

## Tests

`src/logic_tests.rs` drives every rule of `logic` with a scripted job,
and `run`'s test holds the calendar date of a day count.
`tests/guardian.rs` runs the real guardian and the real Core, each test
with its own instance pipe, control pipe and dumps folder, one at a time
(`xtask`'s serial tests): a quit ends the guardian with 0; a Core killed
from outside is restarted; Core's injected panic on its own thread, panic
on another thread, crash and hang (under `--judge-steps`) are restarted
twice, dumped, and stop Verbatim at the third; a fast fail is restarted
with no dump; a crash after Core set `exiting` stops Verbatim, dumped,
and so does a fast fail, with no dump (the `fast-fail-at-exit` fault); a
launch replaces a running guardian, and one stuck as it starts (the
`hang-start` fault); of two launches at once one is left; a launch that
connects and never asks does not hold the instance; a replacing launch
that dies leaves Verbatim running with no defect; and a squatter on the
instance pipe is ended, its Core exiting before the launch's Core is
created, by the kernel's times. A launch refused by the instance pipe, and
one whose pipe cannot be created, show why in their message boxes
(`tests/guardian/logs.rs`), which the tests read and close; `launch`'s unit
test holds each failure's text. `verbatim-process`'s snapshot tests show the
clone outside the job and ended with its owner's death.

Not built: unit tests of `run`'s phase and instance machines, which hold
real process, job and pipe handles, so the session's messages
(`QueryEnd`, `Cancelled`, `CloseApp`, `AwaitingSession`) and a
replacement during `Ending` are tested only through `logic`'s rules;
a launch refused by a Verbatim that is really at a higher level and Restart Manager's close, which need a
helper that starts a process with a lowered token and a Restart Manager
session that shuts the guardian down, neither written yet; and
`IsProcessInJob` for a child Core launches, which waits for the
end-to-end suite's readers under the guardian. Build Core
and its children first:
`cargo build -p verbatim-core-shell -p verbatim-reader-windows -p verbatim-synth-host --bins`.
