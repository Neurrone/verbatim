# Complete recordings: the replay guesses nothing

Status: settled (Claude, 2026-12-22), built in the four steps at the end. Dickson asked for it (2026-12-22): where the replay would need a guess, the recording is made complete instead. [One route for every input](replay-by-types.md) holds the rest of the replay's design.

## The rule

**Whatever the replay needs that its re-run code does not itself compute is read from one named line. That line is the thread's next one, or one that a line names by number or by its place on a pipe. If it is absent, the replay reports a miss, or, where the thread's log stops inside an open span, says that the recording ends here.**

- Absence is never an answer. A gate that let a call through is known by the call's own line, not by a missing `refused`.
- What the re-run code computes is still held against its line, where the live run wrote one.
- An act with no line is on the list of what is not compared, in the docs of `Outside`.
- Recording never makes Core, speech or a hot path wait. No line here reads, wakes or locks more than a line does now.

No speech changes. NVDA has nothing like this, so there is no size to compare.

## Spans

A thread's log is a sequence of spans. A span is its opener, its steps in order, and its close.

- **An opener** is a `take`, a `receive`, a `delivered` that runs inside no call, an `unwritten` of a write that failed as it completed, a `halt`, or the `thread` line, for what a thread does before its first input. A `halt` is what ends a root with no message and no item: how its pipe ended, bytes that are no frame, a frame that is not JSON, with its bytes, or a wait that failed.
- **A turn is closed by the thread's next opener.** `Turn` borrows its thread's `Turns` mutably, so a second cannot open while one is open. No line is written for it.
- **`over` closes the last turn and ends the loop,** with the reason: a clean end, a reader's end by its exit code and why, Core's exit, or what stopped Core's loop: its wait failed, another thread was lost, the GUI's loop ended, no synthesizer could be started or it panicked. Every loop Verbatim owns writes it as it ends: Core's, a reader's root, each worker, the registration thread and the event thread.
- **A loop with no `over` is where that thread's recording ends,** and no other thread's end makes it an error. A registration thread that panicked takes what was asked behind the panic and then has no end of its own, since its reader ends by that panic, and a reader that ends at a defect ends no other thread first.
- **The registration thread and the event thread write `over` after their last removal,** so a removal that is missing or extra lies inside a closed span. Nothing but `release`, `copy`, `panic` and what is posted from outside a turn may follow an `over` on a reader's thread.
- **On Core's thread, `stopped` closes what follows `over`:** what it takes, hands on, calls and tells of its farewell's sound as it leaves, or the keys it sends as it ends. So a missing or extra line there fails too. An end with no `stopped` line, as after a panic, is where the recording ends, since the process ended there.
- **`ended` closes a callback on a thread that Windows owns,** which has no loop and no next opener to rely on. It names its `delivered` line. A callback on the event thread, whose loop is Verbatim's, writes none, so a flood of events adds no line.
- **A callback inside a call** is a span inside that call's. Its `delivered` line names the call it runs inside by its line, so nesting is read. It names the call and not the input, since the event thread sets its hooks before its first input, where an input's number could not tell a callback inside a call from one of its loop's. The next callback inside the same call, or the call's answer, closes it. The recorder puts the thread's current input back as the callback returns or unwinds.
- **An event that nothing read** is a `delivered` line followed by `refused`, which says why: the hook thread's one API was in use, as it is inside `SetWinEventHook` or another callback's read, or the callback's thread could not join the apartment. The replay then does nothing for that event. The replay, not the loader, holds a `refused` and a `due` to their place: one missing or extra changes what it steps or reads next, which it lists.
- **A panic** closes its span by the `panic` line, which names its catch, and by its input line whether the callback or the turn around it panicked. What follows is the catch's span. On a Windows thread the `panic` line is the callback's close and no `ended` follows: the catch outside the sink only drops the event, and the next opener ends its span.
- **Where the panic was inside the recorder's lock,** no `panic` line can be written, and the line the catch writes is the close: a worker's or the registration thread's `send` of its panic, or a loop's `over`. A callback's catch writes none, so a later callback on that thread has the log refused: the recorder itself has a defect, which is not to be hidden.
- **A span that began before the log** is a kind of its own. It is allowed only at a thread's first held line, or after lost lines: a wrapped ring, a recording started in mid-run, a `gap`. From there it holds everything on the thread up to its last unmatched close, an answer whose call was lost or an `ended` whose `delivered` was, by the number that each names, brackets that match inside it among them. It then goes on to the thread's next opener that runs inside nothing, since a turn has no close of its own. No replay starts inside it, and a dump keeps the same rule.
- **A span with no close** is where the recording ends.

## Every inference, and the line that replaces it

About where a turn ends:

1. That every thread had finished because the process quit: `over`, or its absence, for each thread.
2. A turn's end, by another rule on Core's thread: the next opener, by one rule. Core's `key` lines are no openers.
3. That a turn is its thread's last: `over`, or the log's end.
4. A callback's end inside a call: the call that `delivered` names.
5. The side of a panic a line is on: the `panic` line and its catch.
6. A panic with no `panic` line, found by its catch's item: the catch's own line, which says that it caught one.
7. The registration thread's clean end, found by its first unused call: its `over`.
8. A reader's end, by its exit code: its root's `over`.

About which line answers:

9. A call, by equality among the turn's unused ones: the thread's next line, equal in kind and arguments.
10. A clock read, by the next `clock` line past others: the thread's next line.
11. A hand-off, by route or by content: the thread's next line, on the same route. Other content there is a departure.
12. A `send` from outside a turn, by its content: the route on its line, which its item's type names, never the code that sends it. A route is a turn's or it is from outside (`Route::outside`), so no second mark is written. Every post to Core's inbox is from outside, the ones that Core's thread makes for something that only Windows knows among them, and the words a sound's theme gives it, which speech numbers, have a route of their own, as has a worker's word that Windows refused its start.
13. The gate's refusal, a dropped callback and a failed write, by what is absent: the next line. `refused` says why.

About time and order:

14. A due stepped before an item: a `due` line, holding the due's value. The step's time stays the opener's. `take` of the timer holds its due too.
15. Two processes' turns in the order of their times: a message whose sender's turn has not run is a miss. Turns with no message between them run by the clock, and nothing is claimed of their order.

Values that only look valid:

16. A `take` whose replayed sender made nothing: a miss at the `take`, which then goes on with the recorded content, as Core goes on past a listed mismatch. Before a start point, or from a thread not run, the recorded content is the input and nothing is listed.
17. A listener's log with no event thread: its root is not started, so anything its main thread did after its start is a miss.
18. An error kind this build does not know, or an item that does not serialize: a miss.
19. The first message a receiver took, taken for its pipe's first: a whole log's pipes begin at place 1.
20. A frame that is not JSON, replayed from another form: its bytes are kept.
21. Whether a worker with no part had been left: the number of the next worker in the root's saved state. One not below it is started by the re-run root; any other was let go before.
22. The part a root part means, the first of its name after it: `Part::Worker` and `Part::Registrations` name their root part by its line number.
23. A thread's role, worked out from its holding a `delivered` line: the name on its `thread` line, one of `verbatim_recording::threads` for each thread the replay runs again, the event thread among them; for a thread whose `thread` line the log does not hold, the first root part's table of threads, which repeats that line. A thread with no such name is Windows' own, and its opener, `delivered`, says that it calls back. A role beside the name would hold one fact twice.

Failures that have no line become openers, in the `halt` line. How a child's pipe ended for Core needs none: Core's inbox is told only that it ended, whatever the error, and no step reads more. An event's sound is its `CoreSound` line's, which the renderer writes, and `Route::RootToWorker` holds the worker's number. A message that does not encode needs no line, since encoding moves into the shared body.

## The types

- **The loader parses each thread into spans once.** The close is one value: `Next`, `Over(why)`, `Ended`, `Panicked` or `LogEnds`. A bracket that does not match is refused as the log is loaded. So are a clock that goes back on one thread; a hand-off taken behind an earlier one of its sender's, on its route or pipe, that waits still, since a channel keeps its order and loses nothing; and a sealed log that does not say how its process ended, or that it quit where its exit code is 0.
- **`Cursor`, in a private module of its own, is the only way to a line.** There is one for each thread, over the index of its process's lines. Its one operation takes the kind wanted and gives the next line as that kind. Another kind or other content is a miss; at the log's end what is asked is a note that the recording ends there. Either ends that thread's replay, so a miss is listed once and everything asked later is `Missed`. It has no peek, no index and no way to another thread's lines.
- **A line written only where something happened** (`refused`, a failed write's `unwritten`) is asked for by that kind, and the cursor moves only if it is next. Leaving one unasked is a miss at the next thing asked.
- **It passes over** what no replayed code makes, by one exhaustive `match`: `copy`, `release` and `key` lines, `outside` sends, the recorder's own lines, those of audio and the guardian, and of speech's what only a shell knows: a host's process, and a sound played or not. A saved part is passed over only between two turns.
- **A panic the catch tells of with no `panic` line** is known by the line the catch would write, which the replay gives the cursor before the contained work (`World::contain`).
- **`over` is written by the value that takes a thread's `Turns` at its end,** and what a thread writes after it needs what that gives.
- **What no type holds:** a caller that swallows a `Missed`, which the cursor has listed already; a replay-side method that does nothing, read at review against the list of what is not compared; a wrong arm in an exhaustive `match`, which the removal test finds.

Start points, abandoned workers, a line after a part, a callback that panicked inside a call, and Core restored without a hook keep working as they do.

## Tables

**Facts.** Each is written once by its owner and read by the loader and the cursor alone.

- That a loop ended, and why: the thread, by `over`.
- That a callback on Windows' thread ended: its sink, by `ended`.
- What a callback runs inside: the recorder, which wrote the call's line, in `delivered`.
- Whether a panic was caught, and where: the panic hook's line, or the catch's.
- A due's value: the shell's loop, in `due` or the timer's `take`.
- Whether a `send` is from outside a turn: the item's route.
- A thread's role: its name, on its `thread` line, or its opener.
- Why Core leaves: its reducer's `Effect::Exit`, handed out of the loop as a value.

**Decisions outside Core's running job.** The live side decides nothing new. The replay decides offline, over a loaded log, whether something missing is a miss or the recording's end, from the span's close alone.

**Mechanisms added to save time.** None.

**States.** `Close` above is the only one. A turn is open or closed; a span closed by `LogEnds` is the only one that can say that the recording ends here. A process killed while a thread waits leaves that thread's last turn so closed, which claims less and is never wrong.

**Order, and what keeps it.**

- One open turn for each thread: the borrow of `Turns`.
- No input after `over`: the end takes `Turns` by value.
- Core's `over` before its takes at exit and its `stopped` line: Core's exit leaves its loop as a value, so its turn has closed before `leave` begins. `leave` takes the `Turns`, and what it writes by comes only from them.
- What a callback heard is handed on before the call it runs inside returns, live and replayed: both write or match the `send` in the callback's own `hand`. A hook's callback inside one of the hook thread's own calls hands on nothing live: that thread's one API is in use, so the event is dropped with a defect, and its `refused` line tells the replay.
- No drop writes a line while its thread unwinds: `release`, `ended` and an `over` written by a drop alike. The recorder checks it, in one place, since a second panic inside a drop aborts the process, and Core's unsent keys would not be sent. A reference dropped so has no `release`, which no reader of a log needs. What the panic hook and a drop hand to another thread from outside a turn, such as the error to sound, is still written, since a `take` names it.
- A panic caught inside `Serving::take` leaves the turn alive, so its later drop does not say that it ended cleanly: only `over` says so.

**Threads.** Each thread writes its own openers, steps and closes. A line takes the recorder's lock as now, and no other thread waits for one of these lines.

**Lifetimes.**

- A `Turns` belongs to its thread's loop, and ends at `over`.
- A callback's span belongs to its sink's call, and ends as that returns.
- Core's reducer outlives its loop and its exit: whoever ends the process holds it, so no open pipe of a live child is dropped and taken for a stray, and a panic as Core leaves ends it as one in its loop does.
- An item a replayed callback handed on belongs to the replayed reader until its root takes it.

**Failures.** A failed wait, a pipe's end and a frame that does not decode are openers. A failed write is the line after its `send`. A panic is a close. A recorder that fails ends the log with `stopped`, and the open span then says that the recording ends here.

**Test tools.** The removal test makes logs that no live run writes, to show that each is noticed. It expects no speech and generates no sequence. It cannot show a fact that no line ever held.

## Lines that may go unnoticed

The replay and the loader say nothing where one of these is missing, since nothing they do depends on it. The removal test holds the same list (`MAY_GO`), and any other line that nothing misses fails it.

- An object's `copy` or `release`: a call names the object, not the reference.
- Audio's and the guardian's own lines, a host's process started or ended, and a sound that was not played, which no replay makes.
- The `over` of a worker, the registration thread or the event thread, whose loop ends as its channel closes, and of speech's thread: without it, the recording ends there. A recording is kept for a scenario only with speech's (`Refusal::SpeechUnended`, `crates/verbatim-scenario-replay/src/keep.rs`).
- The last `ended` of a thread of Windows', with nothing after it, for the same reason.
- On a thread the replay does not run, a clock read, and the answer of its last call where no span or loop's end follows.
- In a log begun in mid-run, the first opener after the start of a thread that began before it and has written no part since: what it opened then reads as begun before the log, and is not run.
- An outside `send`, or a pipe's `receive`, that nobody took.
- The `take` of the last hand-off taken of those one thread made on one route, where its step made nothing or its thread is not run. It reads as a hand-off still waiting, which is what the log of a thread that ended first holds.
- The `receive` of a pipe's last message, where its step made nothing: a reader whose Core died may read its last ask and then the pipe's end, and answer nothing. It reads as a message the reader never got to.
- A failed write's `unwritten`, where its step had nothing more to make and the pipe's end is next: the reader ends there alike.
- That a process quit, where its exit code is not known to be 0. A recording that stopped for a failure is not of these.
- A `panic` with nothing after it, in a process that then crashed: the recording ends there with it or without it.

## What stays unknowable

- What a thread did after its last line, in a process killed, crashed, or cut by a dump or a quit.
- Whether a call with no answer took effect.
- Why a panic inside the recorder's own lock happened.
- What a full ring overwrote. No replay starts there.
- The order of two processes' lines with no message between them.
- What the control plane was answered, which is not recorded: no user hears it and no step reads it.

**Limits.** A thread the replay does not run, such as Core's launcher and its pipe threads, is held only to the loader's rules and to its acts. A run under a start fault that ends Core as it leaves, `core:crash-at-exit` or `core:fast-fail-at-exit`, does not replay: the fault's call is a line the replay never makes, a miss.

The loader refuses two sound logs, both rare, naming the line (Claude, 2026-12-22):

- One in which Windows refused a post to speech's queue and took a later one, which only a system out of memory does: the refused item's `send` is never taken, or is taken after a sound's end that was posted behind it.
- A sealed one whose process another program ended with exit code 0, which says that it quit.

**Accepted cost.** A build that stops making a read is a miss, after which that thread's replay stops, until the scenario is recorded again. A build that adds, moves or changes a call is one already.

## The steps

Each lands alone, with main green and no interim code. Sizes are estimates without tests.

1. **Core's exit and the callbacks' hand-offs.** Built. No format change.
   - Core's exit leaves the loop as a value, live as in the replay, and `leave` takes the `Turns`. A replayed callback matches its `send` inside the callback, and its root takes the item by that line's number.
   - Tests: Core's lines at its quit, in a recorded run; a panic as Core leaves; a callback's hand-off judged before the call it ran inside goes on.
2. **The format, all its changes together.** Built, as recording format 22. The lines above, the loader's check of the spans, and the lines' places in the database. The replay reads the facts it needs in place of inferences 12, 14, 22 and 23, and a nested callback's call in place of its position.
   - Files: `verbatim-recording-line`; `turn.rs`, `callback.rs`, `carrier.rs` and `route.rs`; `verbatim-recording`; `verbatim-recording-db`; the shells. About 1,650 added, 510 removed, their comments among them.
   - Tests: what each thread's log ends with in real runs, at a quit, a killed reader, a crash of Core's, a contained panic then a crash, and a panic on Core's thread and beside it; each `halt`, live then replayed; the close that a caught panic and a nested callback each leave; `compile_fail` for an input after `over`.
3. **The cursor.** Built, in `verbatim-scenario-replay`'s `world/cursor.rs`, with recording format 23, whose one change is a route for the word of a worker that could not start.
   - Tests: the cursor's own, over small logs: another kind, other content, a line too many, a line missing and the log's end; a real run's logs cut at each line.
4. **The removal test.** Built, in the guardian's tests (`removed.rs`).
   - It takes each line, one at a time, out of three whole recorded runs: a quit, a crash of Core's and a crash of the listener's; and one line of each form out of a dump over Core's timer and a dump over the readers' checkpoints. Each must be refused by the loader, be a miss or a departure, change what is said, or end the recording where it did not end before. A run takes under a second.
   - It fails when a clock read with no line is given a time.
   - Kinds that none of these runs holds, such as a key's `take`, an `ended`, a `refused` or a failed wait, are held by the unit tests alone.
