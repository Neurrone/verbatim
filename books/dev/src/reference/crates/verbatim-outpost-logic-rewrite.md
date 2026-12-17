# verbatim-outpost-logic-rewrite

The rewrite's outpost: one application's reader, as one reducer. It is built
beside verbatim-outpost-logic, whose name it takes
when that one is deleted. Its parts are
[verbatim-reader-rules-rewrite](verbatim-reader-rules-rewrite.md)'s.

`Outpost::step` takes one `Input` and returns `Effect`s; `next_due` says when
it is next to be stepped with no input, and `dump` gives what a simulation
checks. `root::OutpostRoot` is the outpost as the shell's neutral half steps
it (the reader rules' `shell::Root`), live and in the replay alike: it
decodes Core's frames by its stage, and at its `Assign` holds its program's
run through the `ProcessApi` it is given, recorded live and replayed in the
replay. Its log line there names the program by its file too
(`answers::held_exe`), and a name that cannot be read ends nothing. It has one
worker, which reads; a follow is registered by the
process's registration thread (`OutpostAsks::Register`), so a registration never
holds up a read, and the elements of the events it tells are released on the
reading worker, which also keeps the caret's element.

A batch that waits its turn or runs is the crew's. Any other request has one
state, `Request`:

- A batch at its `WaitForCaret` waits between looks. `Watch` times them: at
  once, then at each interval until the bound has passed. An event of
  the watched text's caret or content brings a look forward.
- It takes Core's messages by its state (`Stage`): before its program only
  `Ping`, `Handled` and `Assign`, once (`Outpost::unassigned`); after it only
  requests, cancels and held views (`Outpost::assigned`). Either refuses a
  message of the other state (`Untaken`), and its executable decodes each
  frame by the state, so such a frame ends it `Malformed`. `Outpost<E, R>`
  holds its program's run as `R` inside its assigned state, from its
  `Assign`: `unassigned` takes a `hold` that holds the run an `Assign`
  names, and refuses the `Assign` with `Refused::Unheld` when it cannot. The
  executable holds a `RunHeld` there, so the run's id names no other
  process; a replay holds nothing (`hold_nothing`).
- A `Barrier` is held until no watch waits and no worker has anything left to
  do but release, and is answered `Idle`. A `Ping` is answered `Pong` at once.
- A follow has its record from when it arrives, before the reading worker looks
  for its elements. It lasts until it is withdrawn, its node is not found, or
  its registration fails. The outpost hears nothing of a window's end: the
  listener alone watches it, and Core withdraws the follow, as its next focus
  does; an element gone with its window answers "not there" at its next call
  and is released when Core's held view leaves it out
  (`docs/design/protocol.md`, change 8). A worker's result for a follow that
  has no record is released.
- A follow's record holds its stage: its `Open` job runs (`Opening`), its
  elements are being registered (`Registering`), they are registered
  (`Registered`), or it follows an MSAA object, whose events the listener
  hears (`Unheard`). A `Barrier` waits for a registration being made. Only a
  follow being registered or registered owes an `Unregister` at its end,
  given at once, which the registration thread makes after the
  registration, even one that failed, which may have registered some of its
  elements. A registration's answer for a follow that has ended is dropped;
  one for a stage that makes no registration, or the desktop's, is a
  defect.

A batch Core withdrew while it ran is released and not answered. A withdrawal
because the foreground left its window abandons the worker, even for a batch
withdrawn before. An event from a hung window is told after a report of the
hang. An event is told under its program's key, read as it is heard; one
whose program had ended by then is dropped and logged, since no key names
it.

The tests are reducer tests, fed the outpost's messages directly over the
reader rules' rig (`tests/served/mod.rs`): each plays Core, the workers and
the registration thread, answers every job and ask, and asserts every
effect whole, and its end fails on an effect never taken, a job never
answered or an ask never taken. `tests/protocol.rs` has a test for each
rule, `tests/reads.rs` the caret key's looks, their timing and the
terminal's changes, and `tests/references.rs` the ids Core is given and
what is released. What a worker reads is tested in the reader rules
([verbatim-reader-rules-rewrite](verbatim-reader-rules-rewrite.md)) and by
replaying recordings.
