# One route for every input, live and replayed

The design for making the recurring record-and-replay faults impossible to write, and the brief for each step that builds it. It changes no speech, no process's or thread's work, and no message of Core's protocol. References are to 53adf6d90. Dickson asked for this work on 2026-12-21; each step below says whether it is built.

## The rule

Every recorded thread is three shared functions, `begin`, `turn` and `end`, in a logic crate. The live loop is "wait, then `turn`"; the replay's scheduler calls the same functions in the recording's order. **The source of wake-ups is the only difference.**

One blocking loop cannot be shared: the replay interleaves every thread of every process on one thread, so a loop would have to be suspended at its wait, which needs coroutines or hand-written thread hand-overs.

What lets the faults be written today:

- Taking an input, reading the clock and stepping a timer as separate public functions lets lines come in any order and number, and the replay infers what happened.
- One id type names both a reference and its object.
- Core's items, Core's effects, a worker's job and a registration item each have a live and a replayed body.
- Each site decides for itself whether a missing line matters where a log stops, and drops what it forgives.
- About eight functions each answer part of one question: how a hand-off is delivered.

## Every thread, live and replayed

| Thread and work | Now | After | Reason for what stays live-only |
| --- | --- | --- | --- |
| Core: wait | live only, writes `take` lines | live only, writes nothing | it is the source of wake-ups |
| Core: a write's completion | live only, a failure unrecorded | settled in the wait | success or failure, it changes nothing Core reads: each message's `send` line is written either way |
| Core: item to inputs | shared (`items::take`) | shared | |
| Core: key to inputs | shared (`Steps::key`) | shared | |
| Core: effects | shared (`effects::apply`) | shared | |
| Core: checkpoint between turns | live only | live only | reads `&reducer`; the checkpoint check exercises the saved form |
| Core: publishing the hook's view | live only | live only | each key's record holds the view it was decided by |
| Core: what is handed on before its first turn | live only | live only, by `Carrier<Start>` | its start values and `Hooked`, which the replay reads from their lines |
| Core: the hook's records | live only | live only, by `Carrier<Keys>` | the replay checks each key's decision against its line |
| Core: exit (`await_exits`, `drop_items`) | live only | live only, by `Carrier<AtExit>` | no reducer is left; its takes are a listed exception |
| Hook thread | decisions shared (`KeyDecider::decide`), procedure live | the same, its posts stamped by a `HookStamp` | Windows calls it; decisions are checked from Core's start only |
| Speech and audio threads | live only | live only, by `Carrier<Speech>` and, for what they post, `Carrier<Inbox>`, with routes | until the speech reducer makes them a replayed thread |
| Core's pipe read, control and exit-wait threads | live only | live only, by `Carrier<Pipe>` and `Carrier<Inbox>` | they only carry outside input |
| Reader main: messages, items, effects | shared | shared, through the turn | |
| Reader main: its root's start's effects | shared | shared, by `Carrier<Start>` | |
| Reader main: wait, cancels of abandoned calls | live only | live only | the source of wake-ups; a cancelled call's answer is recorded |
| Reader main: `read_to_end` | live only | live only | the root steps no more; its thread's last turn says so |
| Worker: a message, a job or its end | shared (`Serving::take`) | shared | |
| Worker: failed start, end at its channel's close | live only | live only | Windows' own failure, and releases. Its word that it could not start goes by `Carrier<Start>`, and the replay takes it from the recording; at the reader's clean end it ends as its channel closes, with no line |
| Registration: item | shared (`Serving::take`) | shared | |
| Event thread: filter and sink | shared | shared | |
| Callback threads | rules shared | shared, what they post by `Carrier<Inbox>` | the delivery is the source |
| Any thread's part, between two turns | live only | live only, by `Carrier<Part>` | a replay starts from a part and writes none |
| Guardian | live only | live only, by `Carrier<Guardian>` | it takes no input; the replay splits a recording by its lines |

### What stops a new live-only write

`Recorder`'s writing methods are not public. Code gets one of these instead:

- **`Turns`**, one at a time on each thread, made once as the thread's loop starts and handed by value to it. It opens inputs. The registration thread's are the exception: made for each item ("The readers' roots on the turn").
- **`Turn`**, lent by the loop. Sends and pipe writes made inside a turn need it.
- **`Carrier<K>`**, for what writes outside a turn. `K` is one of the closed list in `crates/verbatim-windows-calls/src/api/carrier.rs`, whose docs say who holds each kind and how the replay treats its lines. Each kind has only its own lines' methods.

A new write from the wait, the settling of a completion or any other live-only code has none of these, so it does not compile. Giving it one means adding to the closed list, in one file, and the end check then asks how the replay treats it.

Where the line is drawn:

- **What posts from outside a turn holds `Inbox`, even on Core's own thread** (Claude, 2026-12-21): `ErrorLogged` is posted by the log's callback, `ReleaseHeldKeys` by a lost thread's notice and `Strayed` by a dropped open pipe, and none can be lent a turn.
- **`Start` is for what a thread hands on before its first turn** (Claude, 2026-12-21). `LiveTurns::of_thread` takes it by value, so nothing is written through it once its thread's turns are made.
- **`Guardian` is for the guardian's own lines** (Claude, 2026-12-21), which no replay reads as an input.
- **The hook's thread holds no carrier** (Claude, 2026-12-22). It holds a `HookStamp`, which stamps its posts and holds no recorder, so the hook cannot write a line or wait for the recorder's lock. Core's thread writes the hook's records by `Keys`.
- **A carrier gives nobody its recorder** (Claude, 2026-12-22) but `verbatim-recording`, which writes the lines whose content only it names, by a key that only it can make (`carrier::Owned`).
- **A worker's end at its reader's clean end has no line** (Claude, 2026-12-21). The clean end is after the last turn, so the shell drops the worker's channel: the worker still takes what was queued before, then drops its arena and ends. An end the root decides is its `Effect::End`, made in a turn, and keeps its line.

## The mechanisms

### Lines name objects

`Held<T>` keeps the object's id, which a clone copies, and its own `RefId`, which a clone mints. Content holds only the object's id. `RefId` appears only in `copy` and `release` lines, with no public reader. An object's first reference takes the object's own number, so its `release` names something known.

### The turn

In `verbatim-windows-calls`, its methods called only there, by `Only`, as the calls' are:

```rust
/// Its methods take `Only`, so `Turn` and `Untaken` alone call them.
pub trait Turns {                     // recorded and replayed
    type Miss;
    fn take<T: Serialize>(&mut self, given: Stamped<T>, only: Only) -> Result<(T, u64), Self::Miss>;
    fn timer(&mut self, due: u64, only: Only) -> Result<Option<u64>, Self::Miss>;
    fn clock(&mut self, only: Only) -> Result<u64, Self::Miss>;
}
impl<'t, S: Turns> Turn<'t, S> {
    pub fn next_time(&mut self) -> Result<u64, S::Miss>;  // the line's own time first, then a `clock` line each
}
impl<T: Serialize> Untaken<T> {
    pub fn open<'t, S: Turns>(&mut self, turns: &'t mut S) -> Result<Option<Opened<'t, T, S>>, S::Miss>;
}
```

- **A reader's openers:** `frame`, for a message, and `failed`, for a write that failed as it completed, which ends its root.
- **One `LiveTurns` for each thread is held at run time:** `LiveTurns::of_thread` gives none while the thread has one, and the value cannot leave its thread. Its fields are private, so nothing else makes one.
- **The turn's time is its line's own `t`**, which the recorder reads under its lock (`recorder/log.rs:519`). The write returns it. With recording off, or the line lost, the clock is read. So the time has one owner and no take gains a field.
- **`Take` gains one variant, `Timer`**, written only when the due has come. `timer` replaces the unrecorded check at `crates/verbatim-core-shell/src/shell.rs:517` and the `due` line.
- **`Steps::step` and the reader root's `step` and `message` take `&mut Turn`**, not a `Time`, since `Time(pub u64)` can be made anywhere (`crates/verbatim-protocol/src/peer/message.rs:24`). Each step calls `next_time` once, so each later step of a turn reads afresh and no sleep ends early.
- **The wait returns `Untaken`**, whose content only the shared `turn` can open. It holds one item, one passed due, or a batch of keys that the loop takes one at a time.
- **`Shell::apply` gets the step's time.** `Effect::Say`'s stamp uses it and reads no clock. The next latency figure includes the step's few microseconds; the total is unchanged.
- **`begin` opens from the start's take; `end` takes `Turns` by value,** so no input is opened after it. Core's takes at exit go through `Carrier<AtExit>`.
- **A turn is lent as far as it hands on.** `Turn`, a `Start` carrier and a replayed thread's `ReplayedTurns` share two traits, `Hands` (a `send`) and `Sends` (a message to a pipe too), so the one body of an effect runs in a turn, before the first and in the replay. Core's `Shell::apply` and `Shell::take`, a reader's `Link` methods and speech's posts take it as an argument; no shell keeps a recorder's writes beside it.
- **Jobs and callbacks keep `ClockApi`,** and no `Turn` passes through the readers' rules. Their reads are calls inside an input: `may_act` needs the time in the middle of a job, and UI Automation runs a callback inside a registration call on the same thread. `ClockApi::now` answers `Result<u64, Unread>`, an associated type of its own, since the clock's API has no objects whose `Miss` it could share; live it is `Infallible`. A reader's root stopped by such a read ends with `Ending::Unread`, which the replay lists as no end of the reader's, the read having been judged where it was made.
- **A missing `clock` line is a miss.** `World::now`'s fallback time goes. A build that adds a recorded clock read needs a new recording, as one that adds a call does.

`Stamped` and `Stamp` are in `verbatim-windows-calls`.

**The loop.** `serve::turn` takes one `Untaken`. It steps `Input::Time` if the reducer's due is at or before the turn's time, turns the content into inputs, and steps them. The check is computed from the line, so nothing infers whether it was made. The readers' `shell::turn` does the same.

**What the types do and do not give.** Code outside the two loop functions cannot name the loop's `Turns`, so it can neither open an input through it nor read the loop's clock. Nor can it take an item beside the loop or make a `Stamped`: only `verbatim-windows-calls` makes one, for a turn, a carrier or the replay. The reducer's own `step` lets it step at a time it chose; a `Turns` of its own does not compile, since the trait is sealed. Inside them, a wrong order still compiles, so each has one unit test of its order. Two takes collected before either is stepped also compile there, because the borrow alone does not stop it.

**Core's failed writes.** Core's shell writes the `send` line of every message it means to send, whether or not the child's pipe is broken, and drops the frame when it is. Live and replay then do the same and neither needs to know: no reducer reads whether a write failed. The failed writer drops its handle, which closes the pipe (`a_failed_write_ends_the_pipe_for_a_reader_still_reading`), and a reader still running reads its pipe's end and ends cleanly (`a_ping_is_answered_and_the_pipes_end_ends_the_listener`), so the shell does nothing more to end it. Core learns of a reader's end only from its pipe's end. So a failed write has no line, no saved fact and no part in the replay, and a `send` its reader never read is excused by that reader's end.

**The raw clock** (built). `verbatim-live`'s door gives Core's shell no `now_us`. It gives the time left until a due (`left_until`, a `Duration`) and `ToldAt`, a type no reducer takes, for what the shell tells the control plane and the audio recorder. In `verbatim-core-shell` and `verbatim-live`, a `clippy.toml` bans `Instant::now` and `SystemTime::now`, with an `#[expect]` and its reason at each allowed site: outside tests, the bounds of the waits at Core's exit. A speech callback's own `Instant` is still placed on the run's clock by `at_us`, since it crosses to Core in a recorded hand-off; one that cannot be placed, a defect, is stamped by `ToldAt` in its place and crosses the same way.

### One body per kind of turn

- **Core's items** (built). `items::take` in `verbatim-core-shell-logic` turns what Core's thread takes into inputs, over `Outside`, a trait with no default method for what is outside that thread's work: a launch's resources, an exit's process, a reply. The replay first reads each `take` back into the live type, `inbox::Waking`, and holds a key, a message and a child's end against the replay there. A read or a menu's post the recording lacks, or a `take` that does not read back, stops the replayed Core at that point. A fault whose recorded call never returned ends it with nothing listed.
- **Core's effects** (built). `effects::apply`, beside it and over the same `Outside`, is the one `match` over what the reducer gives: the hung-window check, opening a program, `Ready`, sending keys, and what is a defect. Live, `Outside::applying` runs each effect in its trace; the replay settles what it told once it finished. A call the recording lacks stops the replayed Core there, and what the live shell logs as a defect, the replay lists as a miss. `serve::Shell` is sealed, with one implementation over `Outside`, so neither side can write its own `take` or `apply`.
- **A worker's message** (built). `job::Serving::take` in `verbatim-reader-rules-rewrite` is what a worker does with a `ToWorker`: it runs a job from the first clock read to the figures, takes only its end after a panic, and gives the item to hand the root. The live loop keeps the channel, and each side says by `Catch` how a job's panic is caught: the replay's unwinds where the recording says.
- **A registration item** (built). `registration::Serving::take` is what the registration thread does with an `Asked`: it makes, removes or releases, makes only releases after a panic, and gives the item to hand the root. Each side makes the handlers' sinks and says by `Catch` how a panic is caught. What a reader registers is `Registers`, sealed, with one implementation for each reader.
- **The event sinks** (built). `callbacks::uia` and `callbacks::win_event` are what a callback does; each side says, by `Callbacks`, where it reads and where it hands what it heard. An event dropped because its reads are already in use is a logged defect. What builds an event is private to the reader rules.
- **The listener's hooks** (built). `win_event::set_hooks` sets them and says what the root's part holds of them. A hook Windows refused ends the replayed listener before its root's start, with nothing listed.
- **A key's decision** (built). `KeyDecider::decide` in `crates/verbatim-input/src/deciding.rs` is what the keyboard hook does to decide a key: the order of its reads, the gate that lets a key be held, the presses' numbers and the names its line gives. Each side says, by `KeyReads`, where the reads come from, and only it steps the decision machine, held by `compile_fail` tests (Claude, 2026-12-22). A key's line holds every read, the Alt keys down at a desktop switch and whether an input method composes among them, and the time it was decided by; the replay holds each against its own. Carrying the decision out, by the procedure, is live only.
- **A reader's start** (built). `shell::begin` makes its root's start's effects.
- **A thread's name** (built). `verbatim_recording::threads` names each thread the replay runs: the live thread is spawned with it, and the replay reads its role from it (Claude, 2026-12-22).
- **What a thread is sent is opaque** (Claude, 2026-12-22): only `Serving::take` opens a `ToWorker` or an `Asked`, held by `compile_fail` tests.
- **Saving takes `&self`,** as it does now. A save that empties a cache does not compile, except through a `RefCell`.

### How a thread's last turn ended

```rust
pub enum TurnEnd {
    Finished,                          // the log proves it
    Open { in_call: Option<usize> },   // it may have stopped at any point after its last line
    Panicked { at: usize },            // its `panic` line
}
```

`Process::turn_end` computes it from the loaded log for any turn. A turn followed by another on its thread is `Finished`, or `Panicked` if it holds a `panic` line. **A thread's last turn is `Open` unless its log proves the end** (Claude, 2026-12-22). So a dump's cut, a killed reader, a crashed Core, a power loss and a worker inside a call at its reader's end are one case, and no reader asks how the process ended. The takes Core makes at its exit follow its last turn, so that turn is `Finished`.

`Process::proof` (`proof.rs`) is one `match` over every kind of line, with no catch-all arm, that says what a line proves: that its thread's turn ended, that the thread went on while the replay has yet to use the line, or nothing, with the reason. It is apart from which lines the replay must use (`must_use`), since a line never owed may prove as much (Claude, 2026-12-22).

Which line proves which thread's last turn:

- **A saved part,** a thread's own: written only between two turns.
- **A `key` line,** Core's thread's, which writes the hook's records as its wait returns. It proves nothing in a turn that may have written them itself: a child's exit or an exit that could not be waited for, either of which may be dumped, a dump asked for, and a quit. The log does not say whether an exit was dumped, so every one counts.
- **The turn's own result,** sent by a worker or the registration thread as its last act, or the end it took: that thread's.
- **What a callback handed on,** the last thing it does, on UI Automation's threads and the hook thread alike, inside a call or not. The answer of the call it ran inside proves its end too.
- **Any line of Core's own thread:** what the replay runs of Core's main thread, the hold on the processes to ignore, made before that thread starts.
- **A reader's main thread's panic outside its catch,** which is its clean end's: that thread's.
- **Anything the listener's main thread sent or took,** since it waits for its hooks first: the turn that sets them on the hook thread, never a hook's callback after it.
- **`stopped` with `Quit`:** only the thread that wrote it, which is Core's thread, after its last step, and a reader's main thread. It is written after every other thread's end too, except where a reader finds a defect in itself and quits at once, so alone it proves none of theirs.
- **The `RemoveAllEventHandlers` call,** the last of a reader's clean end and made in no other: every worker's, all waited for before it, and the registration thread's.
- **Both of these:** the hook thread's, a hook's last callback included, since the reader waits for that thread between them.
- **Nothing proves the last callback on a UI Automation thread,** one of Windows', that handed on nothing: `RemoveAllEventHandlers` returns while a callback still runs ([its fact](../../uia-facts/a-client-processs-events-run-on-one-worker/readme.md), `removal`), so it stays `Open`. So does a worker's last turn after the registration thread's panic, when the clean end makes no call.

The end of a reader's registrations is run again after its last turn, and is `Finished` where that last call returned.

**One function judges everything missing,** `Judge::lacks`. It takes the turn's `TurnEnd` and the first line that proves that the live thread went on, so nothing is judged without them. `Judge`'s `miss` and `departure` are private to `judge.rs`; its other two entries are for what no end of a turn's explains: `differs`, what the recording holds otherwise, and `wrong`, what no sound recording holds. A lack is judged as it is made (Claude, 2026-12-22): a line of the turn that the replay has yet to use is proof, though it uses that line later. Beside the kinds that are never proof, such as an object's release, which the replay matches to nothing, three are none:

- What a callback handed on inside an earlier call, which the replay matches only after that call, and the lines of a callback about to be delivered inside the call under way.
- A line on the other side of the turn's panic: a thread's catch, or Core's end, says nothing of how far the work that panicked went.
- What Core's thread posts itself from outside its turns, such as `ErrorLogged`, which the replay never posts, so its line may as well come before the lack as after it.

What a callback heard is itself matched late, so for it any line past the callback's own is proof, used by then or not. `lacks` answers:

- **Excused**, listed in a third list as a typed `Excuse`, its log, its thread's role, how its turn ended and what was lacking, only if the turn is `Open` or `Panicked` and no line proves that the live thread went on.
- Otherwise a miss or a departure, by what is lacking.

What follows from it:

- **Every last turn runs under the existing catch.** A panic past an `Open` turn's last line is excused and ends that thread; on a main thread it ends the reader, by the rule the live catch uses (`From<Unwound> for Ending`), and on Core's it ends Core (`serve::send_unsent`). A main thread's recorded panic belongs to its turn only where its line says a catch contained it (`PanicCatch::Caught`). A panic in a `Finished` turn with no `panic` line is not caught and fails the replay (Claude, 2026-12-22). So a cut just before, or just after, a panic's line stops no replay.
- **A call with no answer ends the thread's turn there.** If it is a registration, the callbacks recorded inside it are delivered inside it, to its sink, kept under the id in their `delivered` line's `to` (`Source::unanswered`).
- **An excused miss leaves that thread stopped,** and its log holds no later turn of it, since only a last turn is `Open`.
- A hook the recording lacks is judged once, where it is set, and ends the replayed listener before its root's start.
- **Every hand-off a replayed turn makes is held against that turn's own `send` lines** (Claude, 2026-12-22), so that a `send` still ahead is evidence: a root's to its workers and registration thread by `Source::handed`, a message to a pipe by its place, and Core's to speech by its kind. A hand-off whose `send` the turn lacks is lacking: a departure, or excused.
- **A reader that ends for a reason of its own** in the replay, such as a defect it finds, is held against the exit code in its log: the same code where the live main thread quit in that turn is no difference, no code there, as in a dump, is excused, and anything else is lacking (Claude, 2026-12-22). An end the recording holds the word of, a worker that did not start, an unread pipe or the registration thread's panic, is not judged.
- **Core's takes at its exit** are replayed by the body the live one runs (`items::at_exit`), which reads a closing child's exit and steps nothing. A line of theirs that this leaves unused is a departure: the live Core had not ended.
- **Speech past an `Open` end** is excused, and left out of the comparison; ahead of a recorded line it is a miss. In a `Finished` turn it is compared with the recording's, so extra speech fails the replay.

Limits: in an `Open` turn whose lines are all used, extra work by the replay is excused, not failed, and the list shows it. Scenario recordings assert that excuses come only from threads' last turns.

### Every line used or listed

`must_use(kind)` is one `match` with no wildcard. At the replay's end, one function, `World::every_line_used`, lists each unused line of each turn that was run again.

| Line unused | Listed as |
| --- | --- |
| a call that acts, a failed write, a `take`, a `delivered` | a miss |
| a `send`, a `clock`, a `refused`, any other call | a departure |
| what no replayed code makes: `process`, `thread`, `gap`, `cut`, `end`, `checkpoint`, `copy`, `release` | nothing |

An unused `send` is only a departure because a later build may rightly make fewer or regrouped steps (`recording.md`, "Matching a call to its answer").

The exceptions, all in that function: turns that are not run again, a last turn that stopped at what `lacks` excused, and what a thread did past its panic, but for what it handed on and, on Core's thread, the acts of Core's end, which sends its unsent keys (Claude, 2026-12-22). Core's takes at its exit are run again by their own body, so they are checked. Of a thread the replay runs nothing on, such as one of Core's shell's, only a call that acts is checked (Claude, 2026-12-22), since nothing in the replay makes the rest.

**Acting is declared.** Each method in an `api!` list says `reads`, `acts`, or `acts if` a named function of its arguments, which `Uia::Run` needs for a program that selects. The macro has no form without one, so leaving it out does not compile. `Registration`, written by hand, answers the same method, `acts`, by an exhaustive match.

**A new recording is refused unless its own build replays it exactly:** no miss, no departure, the same speech. The runner that records a scenario does this before it keeps the recording.

### Routes and delivery

```rust
pub trait HandOff: Serialize { fn route(&self) -> Route; }

pub enum Delivery { Held, Remade, Recorded, InFlight, NeverTaken(Why), Unknowable, Broken(Why) }

pub fn deliver(route: Option<Route>, sent: Seen, taken: Seen, ends: Ends) -> Delivery;
```

`deliver` is in `crates/verbatim-scenario-replay/src/delivery.rs`, and its table, made as a part loads, in `delivery/table.rs`.

- **The route is a method, not a constant,** because one type travels several: a reader's `Item` comes from a worker, the registration thread or a callback, and matches its variants exhaustively, so a new variant asks for its route. A type carried by one channel names that channel's route.
- **The route is one fact, written on the `send` line** (Claude, 2026-12-22): the recorder writes the route the item's `HandOff::route` gives beside its content, the table of deliveries reads it from the line, and a pipe's message takes its route from the pipe's direction. `deliver` matches every `Route` with no catch-all, so a new `Route` does not compile until it is answered. A replayed hand-off on another route than its recorded `send`'s is a departure; Core's hand-offs that its replay claims by kind (speech commands and words, `Hooked`, `ProgramExited`, `Unwaited`) are not held against their route, since none is on a pipe and the route changes no other answer of `deliver`. `deliver` is given no route where the sender's log lost the `send`; nothing it answers then depends on the route.
- **Routes:** Core's start values; Core to a reader; a reader to Core; the hook to Core; Core's inbox; speech to Core; Core, the hook and the audio pass to speech; the root to a worker; a worker to the root; the root to the registration thread, and its answers; a callback to the root.
- **`sent` comes from the sender's own log and `taken` from the receiver's.** Each is `Run`, `Unrun` (before its thread's start point, on a thread no replay runs, or in a reader it does not run: the start points fold in here, Claude, 2026-12-22), `Lost`, `Skipped` or `Absent`. `ends` is `Closed` where Core's log holds its `send` of that child's `Exited` or `Unwaited`, else how the receiver's main thread's last turn ended.
- **A `send` is `Lost`** where its log ends before the other end's line, as a dump's earlier copy does, or lost lines where it could lie (Claude, 2026-12-22): a pipe's sender writes its places in order, so a message's `send` could lie only in lines lost, at the ring's wrap or a `gap`, after the sender's last `send` of an earlier place; a hand-off's `send` is named by its number, lost when the log passed that number and does not hold it. A taking is `Lost` where the receiver's ring begins after the message was sent.
- **A message is `Skipped` only where its receiver took a later place of its pipe** (Claude, 2026-12-22): a reader's root at its `receive`, Core's thread at its `take`. Core's pipe thread writes the `receive`, which is its read and not Core's take, so a message read and never taken is in flight, or never taken on a pipe Core closed.
- **What is matched to what:** a message by its place on its pipe; any other hand-off by its log and the number of its `send`, which its `take` names. A replayed hand-off is matched to its turn's first `send` not yet matched, a callback's inside a call to that callback's own, so content that differs is a departure of that hand-off, with no search by content (Claude, 2026-12-22). Core's commands to speech are claimed by kind and held against their recorded content, which the replay writes by the type the live shell posts, `verbatim_speech::CoreCommand` (Claude, 2026-12-22). A sound's words are claimed by kind alone: the speech side mints their utterance id and takes them from the sound theme, neither of which is in Core's state, so the replay cannot make their content again; the sound itself is played with no hand-off and writes no line (Claude, 2026-12-22).
- **A reader's places on its pipe to Core are one count** (`SentPlaces`, in `verbatim-reader-rules-rewrite`'s shell): the link holds it, the shell's neutral half alone steps it as it sends, live and replayed, and a root part saves it. The replay holds each place against its recorded `send`, so a replay that sent one message more or fewer is found by the place of every later one, not trusted from the line (Claude, 2026-12-22).
- **A message delivered from its recorded content is read from its `receive` line's text,** which is the body the live read gave: the recorder keeps a frame's JSON as it came, and every frame Core writes is `serde_json`'s writing of a typed message, the same bytes the replay makes of its own Core's message (`a_frame_core_writes_is_recorded_as_its_body` in `verbatim-live`). Limit: a body that is not JSON, which only a test's stand-in Core writes, is recorded in an `undecoded` form, which is not the body.
- **The keyboard hook's posts carry no route** (Claude, 2026-12-22): they write no `send` line, the `take` names them by stamp, and `verbatim-input` stays off `verbatim-windows-calls`. They have no row in the table: with no sending line, `deliver` would answer `Recorded` for each taken in a turn the replay runs and `Held` for each before Core's start point, a function of the `take` alone, so the hook's stand-in (`keys::Hook`) gives Core each run `take`'s recorded key itself. `Item::Answered` travels as the registration thread's answer.
- **A reader's message Core read past, and a reader's `receive` of a Core message that no line of Core's whole log holds, are misses** (Claude, 2026-12-22): every `Broken` delivery is listed once, as the part loads.
- **`NeverTaken`** covers a pipe Core closed first and a receiver that ended with the item queued. **`InFlight`** needs a recorded `send`. **`Broken`** is a miss.
- **A hand-off the replay makes that no line records is lacking, so it goes through `lacks`:** a departure, or excused past an `Open` turn's end. At the run's end every message still held, each way, is judged by its delivery: one the receiver took live in a turn the replay runs is a miss; one it took before its start point, whose restored state holds it, one in flight, never taken or unknowable is nothing.
- `deliver` runs once for each recorded hand-off when the recording loads. The scheduler removes each answer as it uses it.
- **`ends` of a hand-off between threads of one process is its main thread's** (Claude, 2026-12-22): a worker or the registration thread ends with its process, and what it never took is `NeverTaken` where the main thread's end is proved and `InFlight` where its log is open; neither is listed, so the difference changes nothing a replay reports.
- **Two equal hand-offs to different workers are interchangeable by place** (Claude, 2026-12-22): a root's turn matches its hand-offs in order, so a replay that gives two jobs of the same content to its workers the other way round is not seen; each worker is given the same item either way.

It replaces `before_core_start`, `read_before_window`, `sent_before_core_start`, `never_read`, the departure in `received` with `senders`, `given_at`'s conditions and `match_send`'s. `unnamed_worker` stays: it decides a start.

### Loading a dump

`load_dump_folder` gives one outcome for each section, and fails only if `dump.json` does not read:

`Loaded(Dumped)`, `Rejected(LoadError)`, `NotCopied(why)`, `NotBegun`, `NothingBeforeCut`.

- A reader's bad ring does not lose Core's log. Tests assert that no section is `Rejected` or `NotCopied`.
- `NothingBeforeCut` includes a wrapped log cut back to its start lines, whose lines alone would pass for a whole log.
- Each kind of dump keeps its 2 newest, with no limit on their size (Dickson, 2026-12-21): `verbatim_recording::dump::KEPT`. A dump's minidump counts with it ([crash dumps](crash-dumps.md), section 6); the guardian's dumps of Core and Core's own are two kinds, counted apart.
- `ended` in `dump.json` only decides the bound. `Ended::unwaited` (`crates/verbatim-core-shell/src/shell/dumping.rs`) passes `false`, since that child was never seen to exit.

## The steps

Each lands alone, with its tests, each shown failing once.

### Lines name objects (built: 82321596b through 43a379dda)

- **Crates:** `verbatim-windows-calls`, `verbatim-recording`, `verbatim-recording-line`, `verbatim-scenario-replay`, `verbatim-api-matrix`.
- **Deletes:** `Copies` and the translations in `call.rs:127`, `world.rs:466` and `world.rs:476`.

The turn is more than one builder can finish in about 200,000 tokens, so it is three steps.

### Core's turn (changes the format; built)

- **Builds:** `Turns`, `Turn` and `Untaken`; `ClockApi`'s `Miss`; `Take::Timer`; keys taken one at a time; `Say`'s time; Core's `send` line of every message, its pipe broken or not; the wait as its own value with no recorder.
- **Crates:** `verbatim-windows-calls`, `verbatim-recording-line`, `verbatim-recording`, `verbatim-recording-db`, `verbatim-core-rewrite`, `verbatim-core-shell-logic`, `verbatim-core-shell`, `verbatim-reader-rules-rewrite` (the clock's `Miss` only), `verbatim-scenario-replay`.
- **Deletes:** the replay's `broken` children, `Pipe::Broken` in the saved shell facts and places that stop at a break; `core/timer.rs`; `on_from_last`, `consumed`, `clock_before`, `resume` and `batch`; `CoreShell::one`; `World::now`'s fallback.
- **Tests:**
  - One unit test of the order in `serve::turn`, over a real reducer: a message as the timer falls due is checked once, and the second of two drained keys has no `take` if the first panics.
  - The stale sleep: an item ends a 5 ms sleep's wait, the abandoned timer has since gone off, and the next 200 ms sleep still ends at its time. The setup waits until the timer is signalled, not for a guessed time.
  - `timer` with a clock that has not reached the due writes no line. This is scripted and replaces the 59 real waits.
  - A message to a child whose pipe is broken has its `send` line, at the next place.
  - `drop_items` keeps an exit that was held before the quit.
- **`compile_fail`:** opening an `Untaken` outside the loop; making a `Turns`; stepping with a `Time`.

### A recording of a crash (built)

It needs none of the steps below and changes no line kind; a pipe's end as an item changed a hand-off's content, so the format's version.

- **What Core's thread takes is one type, live and replayed:** `inbox::Waking` in `verbatim-core-shell-logic`, an item, a reader's message, a reader's frame that did not decode, or what the hook told. Both sides match every variant, so a new kind does not compile until the replay reads it back. What crosses by a `send` line is an `inbox::Item`, a pipe's end (`Item::Ended`) among them, and Core's start values are one type too (`start::Reducing`).
- **Two items read back and are still a miss:** `Strayed`, a defect of Core's, and `ReleaseHeldKeys`, which "How each last turn ended" covers.
- **A recording is split by its Cores.** `parts::split` gives each generation's part: one Core's log, its readers' logs and the guardian's log. `Replay::new` takes a `Part`, which only the split makes.
  - Nothing carries over from one Core to the next: each log has its own settings and start values, and the guardian waits, up to a bound, for a dead Core's readers before it starts the next.
  - Speech, its words included, and every check are judged for each part (`whole::check`). The replay compares speech with the recording's own; whatever compares it with a scenario's snapshot joins the parts' speech in order.
  - `recording open` prints a heading for each part and fails if any part fails. Readers with no Core's log are a miss that names the generation.

### The readers' roots on the turn (built; formats 14 and 15)

- **Built: both readers' roots.** `verbatim_reader_rules_rewrite::shell::turn` is their loop's body, live and replayed, as `serve::turn` is Core's.
  - The wait gives a `Woke`: an `Untaken` of items or of the root's due, the `Frames` of a read, or a `FailedWrite`. `Turns` opens a frame by `frame` and a failed write by `failed`, which gives no time, since it ends the root. A write that completed, and a completion of no pipe of the reader's, are settled in the wait: no line, no clock read and no turn.
  - A step is made at its input's line's time, so a reader's turn writes a `clock` line only for a later step of the same turn.
  - The recorder names a frame's pipe by its own log's id, so `Turns` takes only the frame's place, which the live shell counts as it reads.
  - A replayed clock read that misses gives its input back (`Unstepped::Unread`), since the main thread releases no element.
  - An overdue due whose write finds Core's pipe closed keeps the read's end that came with it: the due is stepped only inside an opened input's turn, and a read's own end is judged after its frames. The old loop lost it, which `a_due_whose_write_finds_the_pipe_closed_keeps_the_reads_end` reproduced over a test root; no reader's root has a due.
- **Built: workers and the registration thread.** Each holds its thread's own `Turns` and takes each item it is given through them, by `Turn::start`; a job's own clock reads stay `ClockApi` calls. A worker's are made as its thread starts and handed by value to its loop, which gives them back at a panic for the takes that follow. The registration thread's loop is `verbatim-uia`'s queue of works, so its `Turns` are made inside each item's work, over the recorder of the reader that asked (Claude, 2026-12-22): the thread is one for its process, and a test process has several readers, so turns kept between works would take one reader's item in another's log. An item that finds the thread's turns open is a defect, logged, and is kept. With recording off, each such item reads the clock once more than before, for a turn time nothing uses.
- **Built: the closed list of carriers, and the recorder's raw writes private.** "What stops a new live-only write" says how. The ids are in `verbatim-windows-calls` (`ids.rs`), since a carrier's lines name a pipe's place (Claude, 2026-12-21). Format 15 has no `send` or `take` of a worker's end at its reader's clean end.
  - Tests write a line outside any turn by `verbatim_recording::recorder::testing`, behind the `test-support` feature.
  - `compile_fail` doc tests: a `send` with neither a `Turn` nor a `Carrier`, a reader's message with neither, a carrier of a kind outside the list, a speech carrier's `send`, a hook's stamp writing a line, a carrier asked for its recorder, and a `Stamped` made outside.
- **Crates:** `verbatim-windows-calls` (`Turns` and `Stamped`), `verbatim-reader-rules-rewrite`, `verbatim-listener-logic-rewrite`, `verbatim-outpost-logic-rewrite`, `verbatim-live`, `verbatim-process`, `verbatim-speech`, `verbatim-input-windows`, `verbatim-recording`, `verbatim-recording-line`, `verbatim-scenario-replay`, `verbatim-core-shell` (its callers).
- **Built: `Turns` is sealed** by a private supertrait.
- **Built: a line after a part is of no turn before it.** A thread writes its part between two turns, so what it writes after the part and before its next input is checked, from a start point there, as a replayed turn's lines are; a deed there that the replay does not make is a miss. Types cannot forbid such a line: a defect logged in Core's wait posts `ErrorLogged` from the log's own callback, and a recorded Windows call needs no `Turn`. An unused `send` there is listed once every line is ("How each last turn ended").

### Core's items and effects, one body each (built)

- **Crates:** `verbatim-core-shell-logic`, `verbatim-core-shell`, `verbatim-live` (the door), `verbatim-speech`, `verbatim-scenario-replay`. No format change.
- **Deletes:** `Replaying::taken`, `item` and `apply`; `CoreShell::take` and `make`; `now_us` from the door.
- **Tests:** existing shell tests move to the shared bodies. Before deleting, list what each copy does that the other does not. `compile_fail`: `now_us` from Core's shell.
- **Built with the items, in no step's list before** (Claude, 2026-12-22): Core's reducer is made by `Reducing::reducer`; the ready event's name is parsed by `start::ready_name`; a child's message, its pipe's JSON and its log's name are in `child`; the replay counts a pipe's places with `Places`.
- **Where each side is right** (Claude, 2026-12-22): a program's exit is always an input, and one not watched is also a logged defect; a refused wake is said and is no miss, since it is Windows' failure and steps nothing.
- **A child's lifecycle is one type** (Claude, 2026-12-22): `table::Table` in the logic crate holds each launched child's pipe as open, closed or its exit taken, live and replayed. So an end of a child whose pipe the replayed Core never closed is a miss.
- **Settled with the effects** (Claude, 2026-12-22): a message to a child whose pipe Core closed takes no place on it, live or replayed, and is a defect; so is a close of a pipe not open, and work of a kind not built. The replay encodes no message, so one too long for a frame is a defect live alone.

### A worker's job and a registration item, one body each (built)

- **Crates:** `verbatim-reader-rules-rewrite`, `verbatim-live`, `verbatim-scenario-replay`. No format change.
- **No more seals for the readers** (Dickson, 2026-12-22): Core holds most of the logic, so a body that is a function on a concrete type is enough.
- **Built with the worker's part** (Claude, 2026-12-22): the shell's workers are one table, `shell::workers::Workers`, whose rules both links share, so a job, an end or an abandonment of a worker the shell does not hold ends the reader at a defect, live and replayed. What a worker is sent is compared whole, its end too. A reader restored at a checkpoint holds the workers its root had abandoned. A worker that could not start ends the replayed reader with nothing listed, as only the recording says it.
- **A clock that goes back in a turn** is a miss, a damaged recording's, never a panic of the replay's (Claude, 2026-12-22).

### How each last turn ended, and every line used

- **Builds:** `TurnEnd`, `lacks`, the excused list, `must_use`, `reads` and `acts`, the outcome for each section, and the exact replay of a new recording.
- **Built:** all of it; the exact replay of a new recording is the keep check (`verbatim_scenario_replay::keep`), built with `cargo xtask e2e <scenario> --keep-recording` ([the recording](../../books/dev/src/explanation/design/recording.md), "Keeping a recording for a scenario").
- **Crates:** `verbatim-windows-calls`, `verbatim-recording`, `verbatim-scenario-replay`, `verbatim-core-shell` (`unwaited`), `verbatim-guardian` (tests), and the crates that record a scenario. No format change.
- **Deletes:** `Process.cut`, `past_cut`, `in_flight_at_cut`, `PastPanic`, `RecordedEnd`, `world/ends.rs`, `Call::deed`.
- **Tests:**
  - **A message across the cut, on purpose** (built: `a_dump_with_messages_across_its_cut_replays`). Take a dump; have Core ask its readers once, and wait for its answer; take a second. `AwaitIdle` asks every reader, so the readers' second rings hold a message Core's first ring lacks. Then make a dump folder from Core's ring and record of the first and the readers' of the second: a dump whose thread was slow between copies. A folder the other way round tests messages to Core. It needs no product hook, no waiting for chance and no invented bytes, and it fails every time without the cut.
  - **A stop at a chosen point.** Take a real dump and set the bound in its `dump.json` to just after a chosen line: a `panic` line on a main thread, a worker and the registration thread; the line before it; a `delivered` inside an open registration call; the listener's first hook; a job's open call. Each cut log is what a dump at that moment holds.
  - **A killed reader and a crashed Core,** by the harness's existing faults. Each fails with its value forced to `Finished`.
  - An extra call before a recorded `send`, and an extra `clock` line, are listed. A ring damaged on purpose is `Rejected` and Core still loads.
  - A cut in the middle of a turn of Core's, one as a reader takes an item, and one as an outpost takes its program, by the bound in `dump.json` (built: `cut_turns.rs` in the guardian's tests).
- **The rule for a turn that stops** (built for a lack; the catch around every last turn keeps it for a panic): a turn that stops at a lack or a panic is judged only on what it finished. What the stop drops, such as Core's reducer with its children's open pipes and the replies it owes, or an item a reader's root was never stepped with, is never an output and never a defect, because the live process never dropped it. What a finished step dropped is still judged, in a cut turn too. In Core, `core/finished.rs` settles what its pipes and replies tell after each step and effect, and discards the rest at a stop; a reader's shell keeps an input it did not step in `Left`.
- **Must also cover:**
  - A program closed before a dump is taken, and the dump replayed.
  - A child whose pipe Core had closed before a root part: the part does not say whether its exit was taken, so Core restored from it takes one as awaited. A second exit of that child, a defect live with no read of its code, is then listed as a missing read, not as the defect.
- **Check there:** an `AwaitIdle` pending at a normal exit may give a false `Abandoned` in the replay; an extra clock read after a cut log's last line is not visible; and whether the checkpoint tests' `until_whole` rounds can be set up on purpose instead of waiting.

### Routes and delivery (built)

- **Crates:** `verbatim-windows-calls`, `verbatim-recording`, `verbatim-core-shell-logic`, `verbatim-core-shell`, `verbatim-reader-rules-rewrite`, `verbatim-live`, `verbatim-process`, `verbatim-speech`, `verbatim-scenario-replay`. Version 19: a hand-off's `send` line names its route.
- **Tests:** one table test of `deliver`, cell by cell; the start-at-each-checkpoint check, failing with one cell reversed; an extra last message each way is a departure; a pipe Core closed first lists nothing; a message more in one turn moves the next off its recorded place; a frame Core writes is recorded as its body; a message Core's pipe thread read and its thread never took is in flight, or never taken on a closed pipe; a `send` a wrapped ring lacks is lost only where the ring may have begun after it; a hand-off on another route departs. `compile_fail`: a `send` of a type with no route.

### What must come before what

- **Before the six scenarios are recorded:** lines name objects, Core's turn, the readers' roots, Core's items and effects, a worker's job and a registration item, and how each last turn ended. The first three change what a log holds. The bodies come first because a difference between a body's two copies would make a good recording be refused. The last decides whether a new recording is accepted. A recording of a crash is built, and waited for none of them.
- **Before the harness collects dumps and replays one end to end:** all of those, and routes and delivery. Hung readers and crashed Cores are the dumps it will collect.

## The findings

"Core's turn", "roots", "bodies", "endings", "routes" and "worker" name the steps above.

| Finding | Fixed by |
| --- | --- |
| **Design review** | |
| A take out of step order compiles | Core's turn, roots: one source, `Untaken`; one test inside each loop |
| The turn's source inside the shell | Core's turn: `Turns` is a separate value |
| Callbacks nest | Core's turn: they keep `ClockApi` |
| The turn's time stored twice | Core's turn: the line's own `t` |
| One route per type | routes: a method |
| `deliver` lacks closed pipes and ended receivers | routes, over the endings |
| An unused `send` as a miss | endings: a departure |
| Departures enforced nowhere | endings: the exact replay of a new recording |
| Core's effects, two bodies | bodies |
| Core's items, two bodies | bodies |
| Core's failed write unrecorded | Core's turn: its `send` line does not depend on the write |
| The timer fault in the readers' loop | roots |
| The registration item, two bodies | worker |
| Gap: `RefId` breaks releases | lines name objects |
| Gap: turn openers missing | Core's turn (start, keys), roots (failed write) |
| Gap: the dependency cycle and omitted crates | Core's turn; the crates are listed under each step |
| A deed left undeclared | endings: `reads` or `acts` |
| An unrecorded clock read | Core's turn (loop), bodies (door, lint) |
| **Common window** | |
| A killed process treated as whole | endings: `Open` by default |
| A reader's extra last message hidden | endings: it is lacking where it is made; routes: at the run's end |
| `past_cut` ignores proof and drops silently | endings: `lacks` and the excused list |
| A contained panic at the cut stops the replay | endings: the catch around every last turn |
| The clock's fallback weakens uncut recordings | Core's turn: a miss |
| One bad ring fails the dump; others silent | endings: an outcome for each section |
| A callback inside an open registration call | endings |
| The listener cut while setting its hooks | endings |
| A wrapped log cut to its start lines | endings: `NothingBeforeCut` |
| `crossed` skips wrapped rings; one direction only | endings: the two mixed folders; it skips only unbegun rings |
| Cases with no test | endings |
| Core's extra last message to a reader | routes |
| **Core's wait** | |
| A: a timer check skipped by inference | Core's turn: `check_of` goes |
| B: unread `clock` lines never listed | endings |
| C: the message-as-due test proves no wiring | Core's turn: a test through `serve::turn` |
| C: the early-wait test depends on the machine | Core's turn: a scripted clock and the stale sleep |
| C: the silences test claims too much | endings: renamed |
| D: "each wake steps the reducer" is untrue | Core's turn: the text says each wake opens a line |
| E: stale comments on batches | Core's turn: the code they describe goes |
| F: the exit change has no test | Core's turn |
| G: the readers' shells | roots |
| `RootPort`'s comment on a stale sleep wake | Core's turn: corrected with its test |

None is left unfixed.

## What a developer writes

- **A new Windows call:** one line in its `api!` list, with `reads` or `acts`. Leaving either out does not compile.
- **A new message between processes:** its variant and its arms. No replay code.
- **A new item between threads:** its variant, its route, and its arm in the one shared body.
- **A new effect:** its variant and its arm in the one shared body. If it reaches something new outside, a method on the trait, which both sides must implement.
- **A new thread:** either a loop over `begin`, `turn` and `end` with its own `Turns`, or a `Carrier` from the closed list. It needs a route for what it sends and a row in the table above.
- **A new field of saved state:** nothing more, if derived. Skipped with a default, the compiler says nothing.
- **A new line kind:** `must_use` and the loader's matches do not compile until it is classed.

## Tables

### Facts

| Fact | Owner and writer | Readers |
| --- | --- | --- |
| A turn's time | its first line's `t`, by the recorder | `turn`, live and replayed |
| That a timer step was made | nobody: computed from that time and the due | |
| An object's name | its first reference | every line, the replay |
| Whether a child's pipe is broken | Core's shell, by one function | the shell's writes alone |
| How a turn ended | `TurnEnd`, computed at load | `lacks`, `deliver`, the catch |
| Whether a call acts | its `api!` line | `must_use` |
| A hand-off's delivery | `deliver`, once | the scheduler |

### Decisions outside Core's running job

| Decision | Decider | Facts | Seen in order |
| --- | --- | --- | --- |
| Whether a timer's wake is a turn | `Turns::timer`, between steps | the due, one clock read | yes |
| Whether something missing matters | `lacks`, offline | the turn's end and its unused lines | yes: the log is loaded |
| How a hand-off is delivered | `deliver`, offline | both logs, start points, endings | yes |

### States and mechanisms

- **Speed mechanisms:** none.
- **Added:** `Turns` with `Turn` and `Untaken`; `Carrier`; `RefId`; `TurnEnd` with `lacks`; `must_use`; `Route` with `deliver`. None is a waiting state.
- **Removed:** the inferred check; turns that run on across bounds; the `due` line; `Copies` and the translations; four second bodies; `cut`, `past_cut`, `PastPanic` and `RecordedEnd`; three end checks; the scattered delivery conditions.
- **Live cost:** a turn with a due set writes two lines fewer and reads the clock less often. No lock, wake or cross-process call is added.

### Order, threads and lifetimes

| Rule or resource | Kept by, or ends |
| --- | --- |
| An input's line before its step | opening it writes the line |
| Lines in step order | one opener per thread, in one tested function |
| No input after the end | `end` takes `Turns` by value |
| Each hand-off delivered once | the scheduler removes its answer: a run-time rule |
| A `Turns` value | its own thread only; ends with the thread's loop; blocks on the recorder's lock, as a line does now |
| Core's wait value | Core's thread only; blocks on the port; ends with Core |

### Failures

| Failure | Becomes |
| --- | --- |
| A write to a child fails | a dropped frame, its `send` line written; the failed writer drops its handle, which closes the pipe and starts the reader's clean end; the child's end comes by its pipe |
| A replayed read has no line | a miss, or excused past an `Open` end; the thread stops |
| A dump's section does not load | that section's outcome: a reader's leaves that reader not run, Core's refuses the dump |
| Recording is off, or the log stopped | a turn whose time is a clock read; nothing is written |

### Test tools

The mixed dump folders give only orders that a slow dump thread gives. The moved bound gives only a cut that a dump at that moment gives. Neither can give a line torn by a real copy; the ring's tear test covers that.

## What stays unprotected

- A wrong order written inside one of the two loop functions, or a wrong cell in `deliver`, past its unit test.
- A field skipped with a default. A check that every hand-off reads back waits until recordings exist.
- A carrier of a listed kind made by code that is given the recorder: the types say what a carrier may write, not who holds it.
- `Instant::now` in the two shell crates, and the raw clock inside `verbatim-live`: a lint, not a type.
- Raw Windows calls in the six crates that `xtask/src/tiers.rs` leaves outside the door, audio, GUI and the hook among them.
- A live-only step that changes a shell's fact with no line. The table is reviewed by hand; the exact replay finds it if it changes an output.
- What a replay does past an `Open` turn's last line: listed, not failed.
- A call marked `reads` that acts.
