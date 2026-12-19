# verbatim-scenario-replay

Replays a recording of Verbatim's own run (`books/dev/src/explanation/design/recording.md`,
"The replay") on one thread, with no desktop: Core's reducer, the listener's
and each outpost's roots, their workers, their registration threads and
their callbacks run again, each turn of each thread at its recorded place,
every call answered from the recording, and every hand-off and message held
against the recorded one. `cargo xtask scenario replay [<name>...]` runs it
over each scenario's committed `recording.sqlite`, read by
[verbatim-recording-db](verbatim-recording-db.md); a path names a recording
of its own, a database or its folder, as `cargo xtask recording open` does.
With no names it runs every scenario, checked against the committed list of
those awaiting a recording, `crates/verbatim-scenario-replay/awaiting-recording.txt`:
a scenario on it is reported by name; one with no recording off it, one on it
with a recording, and a name on it that is no scenario each fail.

## A replay

`Recording::load` (`src/recording.rs`) loads the sealed file, its blobs read
from the `blobs` folder beside it (`books/dev/src/explanation/design/recording.md`, "The format"),
which answer each replayed file read, and indexes each
process's log: its lines by place, each thread's lines, each call's answer,
and each thread's role, read from its name: Core's thread, a reader's main
thread (its root), a worker (`verbatim-worker-N`), the registration thread,
the threads callbacks run on, and every other thread, whose items are read
back rather than run (a launch, an exit wait, the speech side, the control
plane, the pipes' reading thread).

`turns` (`src/lib.rs`) lists every turn of every thread the replay runs, in
recorded time order: a reader's start at its main thread's `thread` line,
each line that begins a turn (`take`, `receive`, `delivered`, `key`, and a
reader's `unwritten` line of a write that failed as it completed) and each
of Core's `due` lines. Each runs where it was recorded:

- Core's turn (`src/core.rs`) takes the run of `take` and `key` lines one
  wake brought, in order, and runs a `turn` of Core's loop
  (`verbatim-core-shell-logic`'s `serve`) for each `take`, and for a `due`
  line no check consumed, over the replay's shell: each item read back from its hand-off's content
  into the input the shell makes of it; a reader's message given as the
  replayed reader wrote it. Its effects are done by the shell's neutral half
  (`verbatim-core-shell-logic`) over the recording's answers, and Core's
  messages are put on their pipes at their places.
- A reader's root (`src/reader.rs`) takes Core's message at its place, or
  what a worker, the registration thread or a callback handed it, matched to
  the recorded `send` the `take` names, each through the shell's neutral
  half (`verbatim-reader-rules-rewrite`'s `shell`) over the bench, its
  link, so the replay steps the root, its due and its effects as the live
  shell does.
- A worker runs the job its root gave it, through the bench
  (`verbatim-reader-rules-rewrite`'s `Bench::run_on`), and hands its outcome
  with the job's figures to its root.
- The registration thread takes what its root asked, in order, and makes
  it through the bench with the shell's `Registrar`, checked against the
  recorded `send` its `take` names; a registration's answer goes to its
  root.
- A callback is delivered into the sink the replay set: a `WinEvent` into
  its hook's, which runs the neutral filter and `heard_win`, and a UI
  Automation handler's invocation into the handler's, which routes it as
  the shell's does (`registration::heard`).

`World` (`src/world.rs`) answers each process's calls: within the thread's
turn, the first unused recorded call equal to it; failing that, a miss,
since a call is never answered across a world input's arrival. A turn
entered at a place its thread has no line at is a miss, and ends the turn,
so no later call is answered from a turn gone stale. A clock read takes the turn's next clock line. Core's turns run on
from where its last stopped, since its loop reads the clock for its timer
before writing a message's `take`.

## The checks

- Speech: what Core said, by utterance id, segments and key, against the
  recording's `Speak` hand-offs (`src/report.rs`).
- A miss fails the replay: a call the recording does not answer, a key the
  hook decides otherwise, a callback of a hook or handler never set, a turn of
  a reader never started, a turn entered at a place its thread lacks, a
  `gap`, or a log that stopped short. At the replay's end, each recorded
  deed (`Call::deed`, such as Core's keys sent) no replayed call took is a
  miss naming its line and call (`World::unmade_deeds`). A miss in a read
  of Core's shell stops the replayed Core there (`State::Missed`), so no
  step is taken on a read the recording lacks.
- A departure is listed and fails nothing, since a changed build may order
  its hand-offs otherwise; `--exact`, the completeness check's mode, fails on
  one.
- A reader's message Core never read is judged at the replay's end: it is
  a departure unless the replayed Core closed that reader's pipe, since
  Core's close drops what it had not read (`never_read`). A write that
  failed as it was made is no such message: the bench fails the same write
  where the turn's `send` is followed by its `unwritten` line
  (`World::unwritten`); one the replay never made is a miss at its end
  (`World::unreached_failures`). The line of a write that failed as it
  completed is a turn of the reader's main thread (`Reader::main`); the frames
  that write lost were sent in the replay, as the live sends were made, so
  they are judged here as messages Core never read. Either way the
  replayed reader stops where the live one did, its later effects unmade.
- The run-twice check: each recording is replayed twice, and the two must
  say and depart alike.

Trace ids are taken out of every comparison: a live callback that dropped its
event took a number the replay never sees, and two threads may take theirs in
another order. A difference is printed whole, so search the recorded logs for
the recorded side's id.

## Keys

`src/keys.rs` decides each recorded key with the hook's decision machine,
started from the settings Core read (its log's `settings file` call) by
Core's own `KeysStart`, and with the live hook's permit, `HoldPermit::gate`
and `HoldPermit::for_window` over the window the record says the hook read;
a window read the gate does not make, or one it makes and the record lacks,
is a miss. It compares the decision with the recorded one, then gives Core
the hooked key its `take` names.

## Limits

- An input method's composition and the Alt keys down at a desktop switch
  are not recorded; the replay's keys take none.
- A delivered `WinEvent`'s age (`raised_ago_us`) is not an input of any
  reducer, and is 0.
- Remote programs are not replayed.
- The speech side is not run: its progress comes from the recorded `Spoke`
  items.
- The completeness check is not yet run by the end-to-end runner after
  each live run; `--exact` is its mode, and every committed recording
  passes it.

## Tests

`tests/broken.rs` holds each check against a copy of `dialog_in_notepad`'s
committed recording broken in the test, each test ignored until the
scenarios are recorded in the current format: a changed answer fails on speech, a
call the recording lacks is a miss, a dropped line fails to load, and two
items taken out of order depart. The run-twice check's test is in
`src/main.rs`.
