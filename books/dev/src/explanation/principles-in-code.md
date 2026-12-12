# The design principles in code

Every design brief and review checks the design principles in `CLAUDE.md`. This page gives each one in full with the incident behind it, and, where a wrong shape has reached a build, that shape beside the right one. The names in the examples are illustrative where the code has no such type. The history behind the principles is in [Ownership: one owner for every fact](design/ownership.md).

## A decision sees its facts

A decision is made by a process that sees, in order, every fact it depends on, and a design lists each decision made outside Core with those facts and who sees them. A reader deciding from its own last read, where the fact is Core's or another reader's, is guessing: a guess that can only cost calls is allowed and marked as one, and a guess that can change what is spoken is not built. Core never corrects a reader by asking it again, because the readers' ancestry cache needed Core's check, a live re-read and an ordered queue.

## One owner and one representation per fact

Logic is a pure reducer with calls as its effects, and no process or thread judges a copy of another's state. Inside one reducer, a lifecycle is one explicit state value, a type whose variants carry the data valid in them, never a combination of flags, optional fields, stamps and lookups in other records. A design that adds a lock, a shared flag, a second writer or a copied fact says why the hand-off cannot be removed instead, because copied state judged in two places caused the focus pipeline rework's fix rounds. This holds inside one process as between processes: a second list, a copy in another record or a second module's flag for the same fact counts. A claim that no fact is held twice is checked with a grep, because one design made that claim while Core's model and the text memory each held the owed history block.

A field repeats another field of the same record, because the focus record's first build held the focus's identity twice (2026-12-05):

```rust
struct Live { identity: Identity, line: Vec<LineEntry> }  // wrong: line[0] also holds the identity
struct Live { line: Line }                                // right: Line { focus: LineEntry, ancestors: Vec<LineEntry> }
```

A lifecycle written as flags and optional fields:

```rust
struct Watch { started: bool, ended: bool, ticket: Option<Ticket> }  // wrong: started and ended can both be true, or a ticket can stay after the end
enum Watch { Starting, Live { ticket: Ticket }, Ended }               // right: each state carries only what is valid in it
```

A copy of a fact that another process or record owns, judged later:

```rust
self.last_focus = core.focus().identity().clone();   // wrong: a feature's copy goes stale at the next commit
if focus.is(&event.identity) { .. }                  // right: judge the owner's value at the job's turn
```

## Invalid states are unrepresentable

Parse rather than validate: a state that must not occur has no way of being written, in a reducer's state as in a message between processes, and input is turned once, at the boundary, into a type that can hold only what is valid, so no later code checks it again. A value that names something only within one message cannot be compared or used as a key outside it.

## A miss is a variant

Code reaches no fallback that could only be a logic bug: a miss is removed by construction, or passed up as an error, never defaulted silently. A value from another process, the system, a file or the user that can be missing or fail is parsed at the boundary into a type whose variants name the miss, because a theme index of 0 saved over the user's theme, and a console's process 0 and a cut at time 0 each passed review (2026-11-27).

```rust
let pid = read.process_id().unwrap_or(0);            // wrong: 0 looks like a process
enum Pid { Known(NonZeroU32), NotReported }          // right: the miss is a variant
```

## No hand-written concurrency

No raw pointers in posted messages, custom lock-free structures, or flags with fences. Where a hand-off stays, it uses plain events, channels or locks, or a well-tested crate checked from its source, because each hand-written hand-off grew its own races, and the keyboard hook's went through four designs before it was deleted.

## Count the lifecycle states

A design lists the waiting states, messages, timers and lifecycles held in two places that it adds and removes (re-dispatch, slots, holds, waiter tables, refused results), and its review asks whether each can be removed, because the outpost reducer removed its races but its added bookkeeping produced all eight of its later defects. The simpler design is chosen, and a mechanism to save calls, round trips, wake-ups or time is added only after a measurement shows the simpler one misses a budget.

## Wakes

- A wake is decided by reading the state when the decision is made, never by assuming the other thread's state, because a push that skipped its wake when the lane looked busy lost wakes.
- A waiter on an event two conditions share checks its own condition again, and no test assumes only one setter, because the mixer's room test failed on GitHub's runner for that reason.
- A loop never times a wake it will not act on, because the outpost's reducer spun at full processor time on a past wake.

## COM releases

A COM object is released only on a thread allowed to block, never on one that must stay responsive, because a release can call into a slow application.

## One answer path

Every request and waiter has exactly one answer path, including after abandonment and re-dispatch, best a token whose drop answers it, because the settle waiters were lost twice that way.

```rust
waiters.insert(id, tx); /* answered by the reply, and again by a timeout */   // wrong
let reply = Reply::new(tx);  // right: one token, whose drop answers "abandoned"
```

## State lives with its owner

State about an owner (an outpost generation, an application's process, a terminal, a reading thread's application) lives in that owner's record, so its ending drops it. Every stage of a lifecycle emits its ending, including stages before the peer exists, and a check against an ended owner's ids is tested.

A late result kept by a record that does not own its subject:

```rust
cx.call(&event, plan).keep(|core, t| core.features.x.pending = Some(t));  // wrong: outlives the focus it was about
cx.call_focus(&focus, plan).keep_for(&focus, ..);                          // right: the focus's commit drops it
```

## Committed and in flight

Where a fact can be both committed and in flight (applied and waiting, held, pending), the design names the two versions as separate facts, after NVDA's own split where it has one (its focus object and its last queued focus), and every rule says which version it judges.
