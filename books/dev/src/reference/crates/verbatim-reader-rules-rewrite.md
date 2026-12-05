# verbatim-reader-rules-rewrite

What the rewrite's listener and outposts share, with no Windows call in it.
It is built beside [verbatim-reader-rules](verbatim-reader-rules.md), whose
name it takes when that one is deleted (Claude, 2026-12-04). The rules and
their reasons are in
[the rewrite's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/design.md),
"Reader reducers and workers", and the messages are ADR 0003's.

A reader is a root, which is a pure reducer, and workers, which make calls.
The root answers `step(input, now)` with effects, gives each worker one job
at a time, and is stepped with what the job gave.

## The parts of a root

`Reader` holds what both roots are made of, and `Reader::finish` ends each
step: it sends what there is room for, releases what is let go, and gives
each idle worker its next job.

- `Crew` is the workers, and the one owner of where a batch at a worker is:
  waiting, running, or withdrawn while it ran. A slot keeps its jobs in order
  when its worker is replaced, and a worker's id is never used twice (Claude,
  2026-12-04). A job for a slot that has ended gets a worker of its own, since
  an object is let go only on a worker. An abandoned worker's late answer is
  logged and the worker ended.
- `Ids` is the objects Core has references to. A worker keeps the objects its
  steps read, each by an id of its own; abandoning it loses them. An
  event's element is kept by the root and lent to whichever worker reads it,
  so no worker's end loses it (Claude, 2026-12-04). An object is released
  when a held view leaves it out and nothing waits to bring it.
- `outbox` sends messages in order, 64 at most beyond what Core has stepped.
  While messages wait, a newer event replaces an older one it merges with, by
  the model's table (`Tell::merge_key`), and goes to the back.

## Steps

`Run` is one batch on its way: the steps' outcomes so far, and the objects
kept for it. As it finishes, those its answer does not name are released. A worker's `Segment` runs the steps that read an application, and
hands the run back at a step the root answers, which are `WaitForCaret`,
`Ping`, `Barrier` and a change of the desktop's filters. It also hands it back
before a step that acts on the application, so that a `Cancel` is seen before
the act. A follow is a batch's only step, and leaves what it found to register
on in `Run::opened`. An act past its
request's `due` fails with the steps after it. A step is `Skipped` only for its
condition, so one that names the answer of a step not run is "not there".

`Segment::look` is one look for a caret key's effect.

Every read gives a new id. `IsOneOf` and an ancestor walk's end compare objects by NVDA's equality
(`Finder::same`).

`EventCheck` is the calls NVDA's handler makes as an event is delivered, in
its order. `Crew::check` replaces a waiting check that the new event merges
with, so a flood costs no calls. The elements of earlier events it compares with
are looked up as a worker takes it (`Crew::dispatch`).

`Front` is what is in front as a callback reads it. `Front::judge` says by it
whether a window is in front or under the window that is, with no call.

## The platform

`Platform` is the calls themselves, as UI Automation, MSAA and the window
functions make them. Workers hold elements; a root holds a `Transit`, which
only a worker can open, so a root can make no call.

With the feature `world`, `WorldPlatform` answers the same calls from
[verbatim-world](verbatim-world.md), and `Bench` runs a root's workers for a
test and lists every effect. `tests/conformance.rs` holds `WorldPlatform` to a
recorded world. An element of the world released while its root steps
(`world::stepping`) panics, as does a recorded process neither refused nor
given its creation time (`world::running`), a broken record.

## Limits

- The steps outside the prototype's slice answer `Refused(Unsupported)`, and
  an MSAA object's text `NoText`. Each is marked `TODO(port)`.
- A character is the provider's own, not a grapheme cluster.
