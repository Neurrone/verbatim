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
answer, `speech_misses` what Verbatim said that the recording cannot time, `trace` every event, input and effect with its time, `said` what Verbatim
said in each step, and `cancels` the keys that cancelled speech.

At the end, once all is quiet, Core may hold only what its focus record needs
(`Focus::held_ids`: the last focus accepted's element, the committed focus's
node and its ancestors') and the elements of the last two events the probe's
record keeps; the replay stops if it holds any other reference, as a record
that keeps one for ever would. Each reader is then told what Core holds, as
Core's next message would tell it (`Reducer::held_view`), and the replay stops
if the reader keeps any other id.

Nothing is random, so a replay always goes the same way. Of the things due
together, what is on its way to a process comes first, then Core's wake, then a
reader's, then the marks and ends of speech, then what the world releases. A message takes no time.

A reader's calls are made as its worker is given them, and their answer comes
5 ms later (Claude, 2026-12-05). Letting go of objects takes no time. So code
that acts on a fact that changed while it waited fails here as it would live, and
so does code that reads an effect before it has come.

## Keys

`keys.rs` does with each recorded key what the keyboard hook would, deciding by
the product's own `DecisionMachine` and turning each decision into Core's inputs
as Core's shell does (`verbatim_core_rewrite::hooked`). Passing a key to the recorded program
releases the program's reaction. A key that the recorded program was passed, and
that the replay never passes, is a miss, which fails its step and every later one.

What the hook asks of Core is answered by Core itself, so a feature that adds a
command needs no change here. A test can set both functions of `Keyboard`:

- `focus_text` says what text the focus has, `features::focus_text` by default.
  Keys are held for a text field, and in a terminal all but Enter. The hook's
  other conditions are under "Limits".
- `command` says what a press of a gesture comes to, `commands::resolve` by
  default. A key the hook names no gesture for comes to
  `commands::unmapped(vk)`: a modifier passes, any other key is unbound.

## Speech

`speaker.rs` stands in for the speech process. The product's own presenter gives
each utterance's words, with the built-in theme and no sounds. An utterance lasts
as long as NVDA's request for speech with its words took in the recording, and
starts as the one before it ends; there is no rate to guess a length by (Dickson,
2026-12-06). It belongs to the step in which Core says it.

An utterance matches the first of NVDA's requests left (its `say` lines) with
exactly its words, any run of white space counting as one space and none at either
end. So the second time Verbatim says a text takes the second time NVDA asked for
it. A request's words are NVDA's before its speech dictionaries and symbol
processing reword them, as Verbatim's own are, so a file name matches as it is
written. A request lasts as long as the utterances NVDA's speech manager made of
it (the `speech` lines whose `of` names it) that were heard took in all, each from
when its synthesizer was given it to its end: spelling splits one request into
several, and one more urgent speech interrupted is given again. A request has no
end unless the utterance that holds its end was heard: one cut off there, one NVDA
cancelled before that utterance was given, or one dropped before any was given, as
a focus's expired speech is. An utterance of no request, such as the end of NVDA's
say-all, times nothing (Claude, 2026-12-06).
One cut at once takes none.

This timing reads the recorded reader's `say` and `speech` lines, which NVDA's
recordings held. Under [ADR 0008](../adr/0008-verification-without-recordings-of-nvda.md)
a recording is of Verbatim's own live run, so where an utterance's length comes
from is settled when that recording is built.

The recording tells when an utterance began and ended, and nothing between: a mark
before its words is reached as it starts, one after them as it ends, and one between
them stops the run. An utterance with no recorded match left, or whose match NVDA
was cut off in, has no end: it and what follows wait until a key, stopping all speech or dropping stale speech
ends them. The first is a miss as it is said; the second is one if it is still being
said when the replay is over. Either fails its step, or the run before the first
step.

A key that cancels speech cuts every utterance that has not ended, and one said
later with an older `latest_key` is cut at once. Core is told of each mark that is
reached, and once of each end. What is still being said when the replay is over,
and has a recorded end, counts as said to its end.

NVDA also cuts speech without a key: all of it when the front window changes
(`NVDAObject.event_foreground`), and a focus's speech once the focus has moved on
(`SpeechManager.removeCancelledSpeechCommands`). Core has no effect for either, and
no line that the trial's recordings expect shows one. A feature that needs one adds
the effect, and the loop does not compile until it is handled.

## The report

`cargo xtask scenario replay [<name>...]` runs the crate's program, which replays
both worlds of each scenario named, or of every one that has recordings. It compares
each step's speech with NVDA's run on that world, exactly but for spaces in a row,
which count as one (`report.rs`). A run fails if the headings in `nvda.txt` are not
the recording's steps. Each failing step is printed, starting with `FAILED`, and so
is a run that a panic stopped. The traces are in `target/scenario-replay/<name>/`.

What cannot be judged is printed too, starting with `not judged`: each step after the
one a run stopped in, and each line of NVDA's that needs a piece of Verbatim that is
not built, which `files::expected` of [verbatim-scenario](verbatim-scenario.md) takes
out.

A step also fails for a read or a deed that the recording does not answer. A key's
fails every later step too. One before the first step is printed and fails nothing.

The program fails after 20 seconds, many times what the replays take, because Core
never returns from a job that goes on for ever without waiting.

## What stands in for the rest

- `event.rs` does what Windows' callbacks will do: it finds each recorded event's
  kind and sender, and builds what a callback posts with the builders the
  product's callbacks use (`verbatim-reader-rules-rewrite`'s `event`, `uia_heard`,
  `win_heard` and `acceptance`, the last of the window each registration was
  given). For the listener it translates
  only the kinds of event Core has asked for, as only those are hooked. An outpost
  hears the UI Automation events of each object Core watches, from the time its
  worker registers for them: the caret's moves, the changes of the properties NVDA
  follows on a focus, and for the extended group the text's.
- Core's shell starts each reader at once, and gives each the messages of its
  pair and state. The listener (`Listening`) and each outpost
  (`Outposting`) are kept apart, each given only its own pair's inputs, its
  workers' outcomes and its registration thread's answers coming back to it
  as a `Back` of its own pair, so no reader can be given the other kind's. It and the speech process keep the
  protocol's rules, through `verbatim-model`'s `fixtures::Side`.
- Core's shell answers from the world which windows are hung and which are in
  use.

Anything else stops the run with a panic that names it, the time and the step:
Shift pausing speech, a sound, the clipboard, a watch on a terminal or on an extra object
such as the parent of a slider's thumb, a desktop event that brings a payload, foreground events of the shell alone, and whatever would end a reader. So does a defect, a malformed
message, or an event no feature takes.

## Limits

- These conditions of the keyboard hook (`crates/verbatim-input-windows/src/hook.rs`)
  are not applied:
  - While the window in front is not the one that Core's view names, or Core has
    published no view, no key is held or deferred. The recorder reads the window in
    front only as an event comes, which is when Core is told too, so a recording does
    not say how long the two differed.
  - While that window's integrity is higher than Verbatim's, or is not known, no key
    is held or deferred.
  - While an input method or a keyboard text service composes, Enter is not held.
  - With Num Lock on, the numpad's operators type and are no commands. It is always
    off here.
  - A command pressed with Alt or the Windows key, or with Control and Shift, is
    followed by a key that does nothing, so that letting go of those does nothing
    either. None is sent here.
  - After a switch to another desktop, such as the secure one, the keys held and
    deferred before it and the modifiers are forgotten, but for an Alt still down.
  - A key that Verbatim itself typed cancels no speech and is never held or deferred.
    Every recorded key counts as the user's.
  - A key that comes while the hook decides another passes.
- A held key that repeats in a text gives a release for each press, and the
  recording has one. The first step of `fast_keys_in_notepad` does that, so the
  scenario always fails, its later steps with the first.
- A caret that moved is found only once its UI Automation event comes, 8 to 18 ms
  after the key. Code that reads the caret once, at an earlier `WinEvent`, finds the
  old one here and may find the new one live.
- A lock key's announcement and a typed character queue no job.
- Every call takes 5 ms. A slower call, other orders between processes, and a
  program that answers differently because it was asked later are not shown. The
  tests of real Windows behaviour and the end-to-end runs cover those.
- A program's exit and a window's destruction are not told. `switching_windows`
  closes a program in its first step. Core then keeps its reader, which changes
  no speech. A watch on something that has gone does not end either.
- A terminal's events are not told.
