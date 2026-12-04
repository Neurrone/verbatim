# verbatim-sim

The simulator: it runs the rewrite's Core
([verbatim-core-rewrite](verbatim-core-rewrite.md)) through its real `step`
against fake peers, on a clock of its own, from a seed. Each run is checked by
the invariants of
[the rewrite's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/rewrite/design.md),
"The simulator". It holds test code only, and no product crate depends on it.

## A run

`seeded(seed, profile)` runs a `Profile`: how much the user and the
applications do, whether there are faults, and whether messages arrive on both
sides of each answer the front job awaits. It returns the run's `Choices`, the
first rule it broke, the faults it reached and what Core did at each step.

`Sim` in `run.rs` is the scheduler. It owns the clock, one first-in, first-out
queue for each direction of each pipe, every peer's job with the time it ends,
and every process's start and end. Of the things due together it chooses which
comes first, and it moves the clock only when nothing is due. It also does
what Core's shell does, such as refusing an ask for a hung window.

Once the acts are over the run goes quiet: hung windows and calls go on, no
more faults come, and everything has 90 simulated seconds to settle. Each run
is made twice, and its two logs compared.

A `Process` is a process's logic as the scheduler runs it: Core's driver and
the fake peers implement it, and the readers' roots will.

## The fake peers

One `Fake`, in `fake.rs`, plays every role, since what it is asked says what
it does. `verbatim-model`'s `fixtures::Side` keeps its side of the protocol:
the requests it has open, the ids it keeps, and its window. `jobs.rs` holds
the jobs a run queues in the features' place.

## Choices

Each component draws from its own random stream (`choices.rs`), so a change to
one leaves the others' choices as they were. 0 is always the plainest choice,
and a list that has run out gives 0. So a shorter list, or one with smaller
numbers, is a simpler run, and shrinking deletes and lowers choices while the
same rule breaks.

A failing test prints the shrunk choices as a line for `fixed()` in
`tests.rs`, which keeps the runs that once broke a rule.

## Rules

`Rule` in `check.rs` names what each run is checked by. A `Wrong` is a
deliberate mistake of a peer or of Core's shell, and a `PressJob` a broken
job; `tests.rs` shows each rule broken by one.

To add a fault, give it a variant of `Fault` where it happens. The test that
compares the faults reached with the whole list then shows that the seeds
reach it.

## Limits

- No fake plays an extension host: the protocol has no such role yet.
- The peers answer whatever they are asked, with no world behind them.
