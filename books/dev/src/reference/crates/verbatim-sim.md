# verbatim-sim

The simulator: it runs the rewrite's Core
([verbatim-core-rewrite](verbatim-core-rewrite.md)) through its real `step`
against fake peers, on a clock of its own, from a seed. Each run is checked by
the invariants of
[the rewrite's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/design.md),
"The simulator". It holds test code only, and no product crate depends on it.

## A run

`seeded(seed, profile)` runs a `Profile`: how much the user and the
applications do, and whether there are faults. It returns the run's `Choices`,
the first rule it broke, the faults it reached and what Core did at each step.
A panic is a broken rule like any other, so it has choices and shrinks, and so
is a step that never ends while jobs keep asking Core for something. A job that
loops without asking anything hangs the test.

`Sim` in `run.rs` is the scheduler. It owns the clock, one first-in, first-out
queue for each direction of each pipe, the applications, and every process's
start and end. Of the things due together it chooses which comes first, and it
moves the clock only when nothing is due. `shell.rs` does what Core's shell
does, such as refusing an ask for a hung window, and checks each step.

Once the acts are over the run goes quiet: stalled applications go on, no more
faults come, and everything has 90 simulated seconds to settle. Each run is
made twice, and its two logs compared.

A `Process` is a process's logic as the scheduler runs it: Core's driver and
the fake peers implement it, and the readers' roots will.

## What can happen

A run holds only what Windows allows, because the parts that make it are built
as Windows and the peers are, and nothing is filtered out afterwards:

- An `App` in `world.rs` has two windows, each on a thread of its own, and runs,
  has one of them stall or has exited. The rest follows from that. A stalled
  window raises no events and calls into it do not return; after 5 seconds it is
  hung. One read through UI Automation answers one call at a time, whatever its
  window. Once it has exited, nothing it showed is there, and Windows may give
  its process id to a later application once Core has heard of the exit.
- One `Fake`, in `fake.rs`, plays every peer, since what it is asked says what
  it does. It gives its work to workers, each doing one job at a time: one runs
  batches, one registers follows, and one speaks. `Ping` is the root's own.
  A foreground stop abandons the worker only if it is stuck in that batch, and an
  outpost then loses what that worker found. The listener has a reading worker for
  each program.
  Each run of one counts its ids from 1, as a real reader does, and gives each
  element a runtime id no other run has, so an answer about another reader's
  object shows.
- `verbatim-model`'s `fixtures::Side` keeps the protocol's state at each end of
  a pipe: the requests open, the ids kept, and the window.
- The user goes from window to window, or to none, and the shell answers each
  check with the one in front then.
- The `Keyboard` keeps the keys Core has yet to send, as the hook does, and now
  and then drops them all.

Messages mostly take under a millisecond and calls a few, with a few slow ones.
`jobs.rs` holds the jobs a run queues in the features' place.

## Choices

Each component draws from its own random stream (`choices.rs`), so a change to
one leaves the others' choices as they were. 0 is always the plainest choice,
and a list that has run out gives 0. So a shorter list, or one with smaller
numbers, is a simpler run, and shrinking deletes and lowers choices while the
same rule breaks.

A failing test prints the shrunk choices as a line for `fixed()` in
`tests.rs`, which keeps the runs that once broke a rule.

## Rules

`Rule` in `check.rs` names what each run is checked by, most of it what came
out of Core: the keys sent, the utterances and events that reached their end,
the cancels, and the processes ended. Where a rule needs to know what a job
meant, the job says so through `Reports`. A `Wrong` is a deliberate mistake of
a peer or of Core's shell, and a `PressJob` a broken job; `tests.rs` shows each
kind of mistake caught.

To add a fault, give it a variant of `Fault` where it happens. The test that
compares the faults reached with the whole list then shows that the seeds
reach it.

## Limits

- No fake plays an extension host: the protocol has no such role yet.
- A run checks that Core gives up no wait too early. Core's unit tests check that it
  gives one up in time, and which calls it stops.
- No job here asks for a caret watch, so a run ends none. Core's unit tests do.
- The peers answer whatever they are asked, with no world behind them. They
  refuse nothing and send no `Process`.
- `Rule::Processes` can fail a run where Core does as it should, rarely and
  with faults on alone (seeds 9398 and 25720). While a job is stuck, an
  application exits and a new one takes its process id, so the outpost Core runs
  for the old one reads the new one. The job for the old one's exit, queued all
  along, then ends that outpost, and the next job runs another. Only Core's
  queue tells this from a working process ended for nothing.
- The design's other invariants, on registrations, `Release` jobs, worker
  generations and recordings, need the readers' own roots and recorded worlds.
- The world-change check compares the values of reads, so it misses a carried
  value when a later read of the same type finds the same, and it reports a job
  that used a value before its wait alone.
