# verbatim-scenario-replay

It replays a recording of real programs to Verbatim: the rewrite's real Core,
listener and outposts run over a recorded world
([verbatim-world](verbatim-world.md)) on one thread and one clock, with no
desktop. It holds test code only, and no product crate depends on it.

## A replay

`Replay::new(world)` starts Verbatim when the recording's own reader was ready.
`release()` goes on until the world releases an event, a key or a marker, which
Verbatim has then taken. It returns `None` two seconds after the last of them,
at the end. `misses()` lists every read and deed that the recording does not
answer, `trace` every event, input and effect with its time, and `said` what
Verbatim said.

Nothing is random, so a replay always goes the same way. Of the things due
together, what is on its way to a process comes first, then Core's wake, then a
reader's, then what the world releases. A message takes no time.

A reader's calls are made as its worker is given them, and their answer comes
5 ms later (Claude, 2026-12-05). So code that acts on a fact that changed while
it waited fails here as it would live, and so does code that reads an effect
before it has come.

## What stands in for the rest

- `event.rs` does what Windows' callbacks will do for the listener. It
  translates only the kinds of event Core has asked for, as only those are
  hooked.
- The supervisor starts each reader at once, and the speech process says at once
  that each utterance ended. Both keep the protocol's rules, through
  `verbatim-model`'s `fixtures::Side`.
- Core's shell answers from the world which windows are hung and which are in
  use.

Anything else stops the run with a panic that names it, the time and the step:
keys Core sends, the clipboard, an outpost's watch on an object, an event that
brings a payload, and whatever would end a reader. So does a defect, a malformed
message, or an item no feature takes.

## Limits

- Every call takes 5 ms. A slower call, other orders between processes, and a
  program that answers differently because it was asked later are not shown. The
  tests of real Windows behaviour and the end-to-end runs cover those.
- Code whose calls end more than about 47 ms after the focus reaches `alpha` in
  the first recording of `switching_windows` gets a false miss.
- A program's exit and a window's destruction are not told. `switching_windows`
  closes a program in its first step. Core then keeps its reader, which changes
  no speech.
- A window that closes can leave the recording with no answer for what is in
  front until the next foreground event. In the first step of
  `switching_windows`, a hide or a name change told to Core falls in that gap and
  is a miss. So is a selected item's check in the second step.
