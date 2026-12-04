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
answer, `trace` every event, input and effect with its time, `said` what Verbatim
said in each step, and `cancels` the keys that cancelled speech.

Nothing is random, so a replay always goes the same way. Of the things due
together, what is on its way to a process comes first, then Core's wake, then a
reader's, then the marks and ends of speech, then what the world releases. A message takes no time.

A reader's calls are made as its worker is given them, and their answer comes
5 ms later (Claude, 2026-12-05). So code that acts on a fact that changed while
it waited fails here as it would live, and so does code that reads an effect
before it has come.

## Keys

`keys.rs` does with each recorded key what the keyboard hook would, deciding by
the product's own `DecisionMachine`. Passing a key to the recorded program
releases the program's reaction. A key that the recorded program was passed, and
that the replay never passes, is a miss, which fails its step and every later one.

The caret feature fills in both functions of `Keyboard`, as Core does not publish
what they need yet. A test can set them too:

- `permit` says whether the focus lets keys be held. It lets none be held until
  then, so every key passes at once.
- `job` gives the job that a gesture queues, none until then. When Core has its
  command table, its own type replaces `probe::Job`.

## Speech

`speaker.rs` stands in for the speech process. The product's own presenter gives
each utterance's words, with the built-in theme and no sounds. An utterance takes
60 ms for each character and starts as the one before it ends, as in headless
NVDA. It belongs to the step in which Core says it.

A key that cancels speech cuts every utterance that has not ended, and one said
later with an older fence is cut at once. Core is told of each mark that is
reached, and once of each end. What is still being said when the replay is over
counts as said to its end.

NVDA also cuts speech without a key: all of it when the front window changes
(`NVDAObject.event_foreground`), and a focus's speech once the focus has moved on
(`SpeechManager.removeCancelledSpeechCommands`). Core has no effect for either, and
no line that the trial's recordings expect shows one. A feature that needs one adds
the effect, and the loop does not compile until it is handled.

## The report

`cargo xtask scenario replay [<name>...]` runs the crate's program, which replays
both worlds of each scenario and compares each step's speech with NVDA's run on
that world, exactly (`report.rs`). `files::expected` of
[verbatim-scenario](verbatim-scenario.md) takes out the lines that need a piece of
Verbatim that is not built. Each failing step is printed, starting with `FAILED`,
and so is a run that a panic stopped. The traces are in
`target/scenario-replay/<name>/`.

A step also fails for a read or a deed that the recording does not answer. A key's
fails every later step too. One before the first step is printed and fails nothing.

## What stands in for the rest

- `event.rs` does what Windows' callbacks will do for the listener. It
  translates only the kinds of event Core has asked for, as only those are
  hooked.
- The supervisor starts each reader at once. It and the speech process keep the
  protocol's rules, through `verbatim-model`'s `fixtures::Side`.
- Core's shell answers from the world which windows are hung and which are in
  use.

Anything else stops the run with a panic that names it, the time and the step:
Shift pausing speech, a sound, the clipboard, an outpost's watch on an object, an event that
brings a payload, and whatever would end a reader. So does a defect, a malformed
message, or an item no feature takes.

## Limits

- A held key that repeats in a text gives a release for each press, and the
  recording has one. No trial recording does that.
- The new selection is answered 1 to 2 ms after most keys, while its event comes
  8 to 18 ms after. So code that waits a fixed 5 ms passes here and can fail live.
- A lock key's announcement and a typed character queue no job.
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
