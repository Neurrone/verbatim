# Complete recordings: the replay guesses nothing

Status: settled (Claude, 2026-12-22), built in the four steps at the end, the first of them built. Dickson asked for it (2026-12-22): where the replay would need a guess, the recording is made complete instead. [One route for every input](replay-by-types.md) holds the rest of the replay's design.

## The rule

**Whatever the replay needs that its re-run code does not itself compute is read from one named line. That line is the thread's next one, or one that a line names by number or by its place on a pipe. If it is absent, the replay reports a miss, or, where the thread's log stops inside an open span, says that the recording ends here.**

- Absence is never an answer. A gate that let a call through is known by the call's own line, not by a missing `refused`.
- What the re-run code computes is still held against its line, where the live run wrote one.
- An act with no line is on the list of what is not compared, in the docs of `Outside`.
- Recording never makes Core, speech or a hot path wait. No line here reads, wakes or locks more than a line does now.

No speech changes. NVDA has nothing like this, so there is no size to compare.

## Spans

A thread's log is a sequence of spans. A span is its opener, its steps in order, and its close.

- **An opener** is a `take`, a `receive`, a `delivered`, a failed write, wait or decode, or the `thread` line, for what a thread does before its first input.
- **A turn is closed by the thread's next opener.** `Turn` borrows its thread's `Turns` mutably, so a second cannot open while one is open. No line is written for it.
- **`over` closes the last turn and ends the loop,** with the reason: a clean end, the pipe's end, a defect by its text, an exit and its kind, or a panic. Every loop Verbatim owns writes it: Core's, a reader's root, each worker, the registration thread and the event thread. What follows it is the thread's end, such as Core's takes at its exit or the registrations' removal.
- **`ended` closes a callback on a thread that Windows owns,** which has no loop and no next opener to rely on.
- **A callback inside a call** is a span inside that call's. Its `delivered` line names the input line it runs inside, so nesting is read. The next callback of the same input, or the call's answer, closes it. The sink puts the thread's current input back as the callback returns.
- **A panic** closes its span by the `panic` line, which names its catch. Where the panic was inside the recorder's lock, no `panic` line can be written, and the line the catch writes is the close. What follows either is the catch's span.
- **A span that began before the log** is a kind of its own. It is allowed only at a thread's first held line, or after lost lines: a wrapped ring, a recording started in mid-run, a `gap`. From there it holds everything on the thread up to its last unmatched close, an answer whose call is not held or an `ended` whose `delivered` is not, brackets that match inside it among them. It then goes on to the thread's next opener that runs inside nothing, since a turn has no close of its own. No replay starts inside it, and a dump keeps the same rule.
- **A span with no close** is where the recording ends.

## Every inference, and the line that replaces it

About where a turn ends:

1. That every thread had finished because the process quit: `over`, or its absence, for each thread.
2. A turn's end, by another rule on Core's thread: the next opener, by one rule. Core's `key` lines are no openers.
3. That a turn is its thread's last: `over`, or the log's end.
4. A callback's end inside a call: the input line that `delivered` names.
5. The side of a panic a line is on: the `panic` line and its catch.
6. A panic with no `panic` line, found by its catch's item: the catch's own line, which says that it caught one.
7. The registration thread's clean end, found by its first unused call: its `over`.
8. A reader's end, by its exit code: its root's `over`.

About which line answers:

9. A call, by equality among the turn's unused ones: the thread's next line, equal in kind and arguments.
10. A clock read, by the next `clock` line past others: the thread's next line.
11. A hand-off, by route or by content: the thread's next line, on the same route. Other content there is a departure.
12. A `send` from outside a turn, by its content: `outside` on the line. It is derived from the item's route or type, never claimed by the code that sends it. It covers what Core's thread posts for something that only Windows or speech knows.
13. The gate's refusal and a failed write, by what is absent: the next line. `refused` says why.

About time and order:

14. A due stepped before an item: a `due` line, holding the due's value. The step's time stays the opener's. `take` of the timer holds its due too.
15. Two processes' turns in the order of their times: a message whose sender's turn has not run is a miss. Turns with no message between them run by the clock, and nothing is claimed of their order.

Values that only look valid:

16. A `take` whose replayed sender made nothing: a miss at the `take`, which then goes on with the recorded content, as Core goes on past a listed mismatch. Before a start point, or from a thread not run, the recorded content is the input and nothing is listed.
17. A listener's log with no event thread: a miss.
18. An error kind this build does not know, or an item that does not serialize: a miss.
19. The first message a receiver took, taken for its pipe's first: a whole log's pipes begin at place 1.
20. A frame that is not JSON, replayed from another form: its bytes are kept.
21. Whether a worker with no part had been left: the root's saved state.
22. The part a root part means, the first of its name after it: `Part::Worker` and `Part::Registrations` name their root part by its line number.
23. A thread's role, worked out from its holding a `delivered` line: the `thread` line says it, or the opener; for a thread whose `thread` line the log does not hold, the first root part's table of threads, which repeats that line.

Failures that have no line become openers: how a reader's pipe ended, a frame that did not decode, and a failed wait. `Act::Sound` holds the sound, and `Route::RootToWorker` the worker's number. A message that does not encode needs no line, since encoding moves into the shared body.

## The types

- **The loader parses each thread into spans once.** The close is one value: `Next`, `Over(why)`, `Ended`, `Panicked` or `LogEnds`. A bracket that does not match is refused as the log is loaded.
- **`Cursor`, in a private module of its own, is the only way to a line.** Its one operation takes the kind wanted and gives that step or a `Stop`, whose constructor is private. It has no peek, no index and no way to another span. It works over today's index of a process's lines, so `next_call`, `now`, `refused`, `unwritten`, `matched`, `claim_send` and `match_pipe_send` go. After a miss it answers `Missed` to everything else and lists the miss once.
- **It passes over** `copy`, `release` and `key` lines, and `outside` sends, by one exhaustive `match`.
- **`over` is written by the value that takes a thread's `Turns` at its end,** and what a thread writes after it needs what that gives.
- **What no type holds:** a caller that swallows a `Missed`, which the cursor has listed already; a replay-side method that does nothing, read at review against the list of what is not compared; a wrong arm in an exhaustive `match`, which the removal test finds.

Start points, abandoned workers, a line after a part, a callback that panicked inside a call, and Core restored without a hook keep working as they do.

## Tables

**Facts.** Each is written once by its owner and read by the loader and the cursor alone.

- That a loop ended, and why: the thread, by `over`.
- That a callback on Windows' thread ended: its sink, by `ended`.
- What a callback runs inside: its sink, in `delivered`.
- Whether a panic was caught, and where: the panic hook's line, or the catch's.
- A due's value: the shell's loop, in `due` or the timer's `take`.
- Whether a `send` is an input: the item's route or type.
- A thread's role: the thread, on its `thread` line or its opener.
- Why Core leaves: its reducer's `Effect::Exit`, handed out of the loop as a value.

**Decisions outside Core's running job.** The live side decides nothing new. The replay decides offline, over a loaded log, whether something missing is a miss or the recording's end, from the span's close alone.

**Mechanisms added to save time.** None.

**States.** `Close` above is the only one. A turn is open or closed; a span closed by `LogEnds` is the only one that can say that the recording ends here. A process killed while a thread waits leaves that thread's last turn so closed, which claims less and is never wrong.

**Order, and what keeps it.**

- One open turn for each thread: the borrow of `Turns`.
- No input after `over`: the end takes `Turns` by value.
- Core's `over` before its takes at exit and its `stopped` line: Core's exit leaves its loop as a value, so its turn has closed before `leave` begins. `leave` takes the `Turns`, and what it writes by comes only from them.
- What a callback heard is handed on before the call it runs inside returns, live and replayed: both write or match the `send` in the callback's own `hand`. A hook's callback inside one of the hook thread's own calls hands on nothing live: that thread's one API is in use, so the event is dropped with a defect, which only step 2's `refused` line will tell the replay.
- Nothing is written while a thread unwinds: a drop checks for it, since a second panic inside the recorder would abort Core before its unsent keys are sent. The `panic` line is the close.
- A panic caught inside `Serving::take` leaves the turn alive, so its later drop does not say that it ended cleanly: only `over` says so.

**Threads.** Each thread writes its own openers, steps and closes. A line takes the recorder's lock as now, and no other thread waits for one of these lines.

**Lifetimes.**

- A `Turns` belongs to its thread's loop, and ends at `over`.
- A callback's span belongs to its sink's call, and ends as that returns.
- Core's reducer outlives its loop and its exit: whoever ends the process holds it, so no open pipe of a live child is dropped and taken for a stray, and a panic as Core leaves ends it as one in its loop does.
- An item a replayed callback handed on belongs to the replayed reader until its root takes it.

**Failures.** A failed wait, a pipe's end and a frame that does not decode are openers. A failed write is the line after its `send`. A panic is a close. A recorder that fails ends the log with `stopped`, and the open span then says that the recording ends here.

**Test tools.** The removal test makes logs that no live run writes, to show that each is noticed. It expects no speech and generates no sequence. It cannot show a fact that no line ever held.

## What stays unknowable

- What a thread did after its last line, in a process killed, crashed, or cut by a dump or a quit.
- Whether a call with no answer took effect.
- Why a panic inside the recorder's own lock happened.
- What a full ring overwrote. No replay starts there.
- The order of two processes' lines with no message between them.
- What the control plane was answered, which is not recorded: no user hears it and no step reads it.

**Accepted cost.** A build that stops making a read is a miss, after which that thread's replay stops, until the scenario is recorded again. A build that adds, moves or changes a call is one already.

## The steps

Each lands alone, with main green and no interim code. Sizes are estimates without tests.

1. **Core's exit and the callbacks' hand-offs.** Built. No format change.
   - Core's exit leaves the loop as a value, live as in the replay, and `leave` takes the `Turns`. A replayed callback matches its `send` inside the callback, and its root takes the item by that line's number.
   - Tests: Core's lines at its quit, in a recorded run; a panic as Core leaves; a callback's hand-off judged before the call it ran inside goes on.
2. **The format, all its changes together.** The lines above, the loader's check of the spans, and the lines' places in the database. The replay reads the facts it needs in place of inferences 12, 14, 22 and 23.
   - Files: `verbatim-recording-line`; `turn.rs`, `callback.rs`, `carrier.rs` and `route.rs`; `verbatim-recording`; `verbatim-recording-db`; the shells; `verbatim-uia`. About 400 added, 100 removed.
   - Tests: the close that a turn, a caught panic, a nested callback and a quit during a callback each leave; `compile_fail` for an input after `over`. The cost of a line and a flood in the listener are measured before and after.
3. **The cursor.** Files: `verbatim-scenario-replay`, its `world.rs`, `recording.rs`, `judge.rs` and `caught.rs`. About 250 added, 450 removed.
   - Tests: a case for each inference, seen first to pass on the old reading; real logs cut at each line.
4. **The removal test,** about 150 lines, all test. It takes every line, one at a time, out of a small real run, and one of each form out of a scenario's recording, as if it had never been written. Each must be refused, be a miss or a departure, or end the recording. At most 5 seconds.
   - Only `copy`, `release`, speech and device lines may go unreported. A saved part that a root part names must be refused.
   - Shown failing by letting the cursor pass over a `clock` line.
