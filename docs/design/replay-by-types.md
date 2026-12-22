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
| Core: publishing the hook's view | shared (`Shell::publish`) | shared | giving it to the hook, whose record of each key holds the view it was decided by |
| Core: a child's launch and its end | shared (`effects`) | shared | starting and ending the process |
| Core: what is handed on before its first turn | live only | live only, by `Carrier<Start>` | its start values and `Hooked`, which the replay reads from their lines |
| Core: the hook's records | live only | live only, by `Carrier<Keys>` | the replay checks each key's decision against its line |
| Core: exit (`await_exits`, `drop_items`) | live only | live only, by the `AfterTurns` its `LiveTurns` end as | its last turn has closed and it steps no more; its takes are a listed exception |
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
- **`begin` opens from the start's take; `end` takes `Turns` by value,** so no input is opened after it. `LiveTurns::over` ends a thread's turns by value too, and gives the `AfterTurns` that Core's exit hands on and takes by, once the turn that asked for the exit has closed.
- **A turn is lent as far as it hands on.** `Turn`, a `Start` carrier and a replayed thread's `ReplayedTurns` share two traits, `Hands` (a `send`) and `Sends` (a message to a pipe too), so the one body of an effect runs in a turn, before the first and in the replay. Core's `Shell::apply` and `Shell::take`, a reader's `Link` methods and speech's posts take it as an argument; no shell keeps a recorder's writes beside it.
- **Jobs and callbacks keep `ClockApi`,** and no `Turn` passes through the readers' rules. Their reads are calls inside an input: `may_act` needs the time in the middle of a job, and UI Automation runs a callback inside a registration call on the same thread. `ClockApi::now` answers `Result<u64, Unread>`, an associated type of its own, since the clock's API has no objects whose `Miss` it could share; live it is `Infallible`. A reader's root stopped by such a read ends with `Ending::Unread`, which the replay lists as no end of the reader's, the read having been judged where it was made.
- **A missing `clock` line is a miss.** `World::now`'s fallback time goes. A build that adds a recorded clock read needs a new recording, as one that adds a call does.

`Stamped` and `Stamp` are in `verbatim-windows-calls`.

**The loop.** `serve::turn` takes one `Untaken`. It steps `Input::Time` if the reducer's due is at or before the turn's time, turns the content into inputs, and steps them. The check is computed from the line, so nothing infers whether it was made. The readers' `shell::turn` does the same.

**What the types do and do not give.** Code outside the two loop functions cannot name the loop's `Turns`, so it can neither open an input through it nor read the loop's clock. Nor can it take an item beside the loop or make a `Stamped`: only `verbatim-windows-calls` makes one, for a turn, a carrier or the replay. The reducer's own `step` lets it step at a time it chose; a `Turns` of its own does not compile, since the trait is sealed. Inside them, a wrong order still compiles, so each has one unit test of its order. Two takes collected before either is stepped also compile there, because the borrow alone does not stop it.

**Core's failed writes.** Core's shell writes the `send` line of every message it means to send, whether or not the child's pipe is broken, and drops the frame when it is. Live and replay then do the same and neither needs to know: no reducer reads whether a write failed. The failed writer drops its handle, which closes the pipe (`a_failed_write_ends_the_pipe_for_a_reader_still_reading`), and a reader still running reads its pipe's end and ends cleanly (`a_ping_is_answered_and_the_pipes_end_ends_the_listener`), so the shell does nothing more to end it. Core learns of a reader's end only from its pipe's end. So a failed write has no line, no saved fact and no part in the replay, and a `send` its reader never read is that reader's end's doing.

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

### Where a thread's log ends

Each process is judged by its own log, and the replay of a thread stops at its last recorded line (Dickson, 2026-12-22). When a replayed thread asks for or makes something its log lacks, only its position in that log says what it is (`World::position`):

- **A note,** and that thread's replay stops there: the turn is its thread's last, and no line of it that the replay must use (`must_use`) is left unused.
- **A miss or a departure,** by what is lacking: a line of the turn is left unused, or the turn is not the last. A line used only later counts as unused, since the lack came before it. A turn is not its thread's last where another turn or a part follows it, since a part is written only between two turns.

A dump's cut, a kill, a crash and a power loss are therefore one case, and no reader of a log asks which it was. `Judge::lacks` judges everything that is lacking. `Judge::differs` lists what the recording holds otherwise, and `Judge::wrong` what no sound recording holds.

What a note means (`Note::fails`; Claude, 2026-12-22):

- **In a recording** it fails if the process ended cleanly, which its quit or an exit code of zero says: its threads had finished their work. `whole::check` applies it both when a recording is kept and when it is replayed later.
- **Past a turn's own `panic` line** it is only a note, however the process ended, since a reader that contains a worker's panic goes on and may quit cleanly later. A note elsewhere in that process still fails.
- **Where the process crashed, was killed or hung,** it is only a note, since a recording of a crash must replay as a whole.
- **In a dump** it is only a note, since the copied process was still running.
- **A call the log holds with no answer** is only a note in each case. A reader that quits ends its other threads inside whatever calls they are in, and the log itself says that the thread stopped there. A line of the same thread's after such a call is a miss.

Callbacks and panics have positions too:

- **A callback inside a call** ends at the next callback inside it or at the call's answer. At its log's end it ends as any last turn does. What it heard is matched among its own lines as it runs, before that call returns, so once it ran nothing of it lies ahead of the thread's position.
- **A call with no answer** ends the thread's turn. The callbacks recorded inside a registration are delivered first, and the call is judged after them.
- **A registration's call line holds the id of the hook or handler it registers** (Claude, 2026-12-22), minted before the call, and its answer says only whether it was made. The replay keeps the sink under that id before it answers the call (`Source::registering`), as Windows holds it, so a callback of a registration that never returned reaches it, inside the call or on another thread, and no id is learned from a callback.
- **A turn that panicked** ends at its `panic` line, whether or not it is the last. The live panic may have been in code only the live process runs, so the replay may go past it. This stays by hand: until the replay has unwound, only lines before the panic are ahead, and afterwards only lines after it. On a reader's main thread only a caught panic is a turn's (`PanicCatch::Caught`), since one outside its catch is its clean end's.
- **Every last turn runs under the existing catch.** This stays by hand too: a panic there may be one whose line a cut or a crash lost, and without the catch it would end the replay. Past the last line it is a note and ends that thread. On a main thread it ends the reader, by the rule the live catch uses (`From<Unwound> for Ending`), and on Core's it ends Core (`serve::send_unsent`).

What follows from it:

- A hook the recording lacks is judged once, where it is set, and ends the replayed listener before its root's start.
- **Every hand-off a replayed turn makes is held against that turn's own `send` lines** (Claude, 2026-12-22): a root's to its workers and registration thread by `Source::handed`, a message to a pipe by its place, and Core's to speech by its kind.
- **A reader that ends for a reason of its own** in the replay, such as a defect it finds, agrees with a log whose reader quit in its main thread's last turn with the same exit code. Otherwise the end is lacking. An end the recording holds the word of, such as a worker that did not start, a panic or a closed pipe, is the recording's.
- **Core's takes at its exit** are replayed by the body the live one runs (`items::at_exit`), which reads a closing child's exit and steps nothing. A line of theirs that this leaves unused is a departure: the live Core had not ended.
- **Speech past the last line** is a note, and left out of the comparison. Ahead of a recorded line it is a miss, and in an earlier turn it is compared with the recording's.

Limit: in a dump, extra work past the last line of a last turn is a note even if the live thread had finished that turn, for example where only `key` lines follow it.

### Every line used or listed

`must_use(kind)` is one `match` with no wildcard. At the replay's end, one function, `World::every_line_used`, lists each unused line of each turn that was run again.

| Line unused | Listed as |
| --- | --- |
| a call that acts, a failed write, a `take`, a `delivered` | a miss |
| a `send`, a `clock`, a `refused`, any other call | a departure |
| what no replayed code makes: `process`, `thread`, `gap`, `cut`, `end`, `checkpoint`, `copy`, `release` | nothing |

An unused `send` is only a departure because a later build may rightly make fewer or regrouped steps (`recording.md`, "Matching a call to its answer").

The exceptions, all in that function: turns that are not run again, a last turn that stopped with a note, and what a thread did past its panic, but for what it handed on and, on Core's thread, the acts of Core's end, which sends its unsent keys (Claude, 2026-12-22). Core's takes at its exit are run again by their own body, so they are checked. Of a thread the replay runs nothing on, such as one of Core's shell's, only a call that acts is checked (Claude, 2026-12-22), since nothing in the replay makes the rest.

**Acting is declared.** Each method in an `api!` list says `reads`, `acts`, or `acts if` a named function of its arguments, which `Uia::Run` needs for a program that selects. The macro has no form without one, so leaving it out does not compile. `Registration`, written by hand, answers the same method, `acts`, by an exhaustive match.

**A new recording is refused unless its own build replays it exactly:** no miss, no departure, the same speech. The runner that records a scenario does this before it keeps the recording.

### Routes and delivery

```rust
pub trait HandOff: Serialize { fn route(&self) -> Route; }
```

**What a receiver takes is what its own log says it took** (Dickson, 2026-12-22). It is given the replayed sender's version where a replayed sender made one, and the recorded content otherwise. Nothing else is asked of a hand-off: one taken before the receiver's start point, still waiting as its log ends, or never taken is not asked for.

- **The route is a method, not a constant,** because one type travels several: a reader's `Item` comes from a worker, the registration thread or a callback, and matches its variants exhaustively, so a new variant asks for its route. A type carried by one channel names that channel's route.
- **The route is one fact, written on the `send` line** (Claude, 2026-12-22): the recorder writes the route the item's `HandOff::route` gives beside its content. A replayed hand-off on another route than its recorded `send`'s is a departure; Core's hand-offs that its replay claims by kind (speech commands and words, `Hooked`, `ProgramExited`, `Unwaited`) are not held against their route.
- **Routes:** Core's start values; Core to a reader; a reader to Core; the hook to Core; Core's inbox; speech to Core; Core, the hook and the audio pass to speech; the root to a worker; a worker to the root; the root to the registration thread, and its answers; a callback to the root; and three that no thread takes, for what Core does outside its thread, a launch, an end of a child's process and the hook's view.
- **What Core does outside its thread is a hand-off** (Claude, 2026-12-22): `act::Act` in `verbatim-core-shell-logic`, whose `send` line the shared body writes just before the act. The replay holds its own Core's against it, so a child ended wrongly, an extra launch or a wrong view is a departure. No `take` names one, which nothing reports. On Core's thread a hand-off is matched to the turn's first unused `send` on its own route, since speech's and `Unwaited` are claimed by kind.
- **The hook's view has a line only as it changes** (Claude, 2026-12-22): after each step the shared body compares it with the one the hook has, read from the hook's own cell, so no second copy is held. A replay from a start point begins with the restored Core's view.
- **The ends of a child with no such line:** one whose exit cannot be waited for, which its `Unwaited` item says; and any after Core's own panic, a lost thread or a failed wait, and at a quit, where Core ends no process: a quit closes the pipes and waits, and otherwise Core's own exit ends the pipes.
- **A sender that made nothing is found by its own log** (Dickson, 2026-12-22): its recorded `send` stays unused, a departure (`World::every_line_used`). The receiver's side uses that line only where the replay does not run its turn, as it does not the word of a worker that could not start.
- **A worker or the registration thread that took what its replayed root never asked is a miss,** and is not given the recorded job: its `take` is a line the replay could not use (Claude, 2026-12-22).
- **A message its receiver passed over is a miss** (Claude, 2026-12-22), found as a part loads, from the receiver's log alone (`passed_over`): a reader's root takes a pipe's messages at each `receive`, and Core's thread at the `take` that names its pipe thread's `receive`, each in order. One read and not taken as the log ends is still waiting. Past lost lines the next place may be any.
- **What is matched to what:** a message by its place on its pipe; any other hand-off by its log and the number of its `send`, which its `take` names. A replayed hand-off is matched to its turn's first `send` not yet matched, a callback's inside a call to that callback's own, so content that differs is a departure of that hand-off, with no search by content (Claude, 2026-12-22). Core's commands to speech are claimed by kind and held against their recorded content, which the replay writes by the type the live shell posts, `verbatim_speech::CoreCommand` (Claude, 2026-12-22). A sound's words are claimed by kind alone: the speech side mints their utterance id and takes them from the sound theme, neither of which is in Core's state, so the replay cannot make their content again; the sound itself is played with no hand-off and writes no line (Claude, 2026-12-22).
- **A reader's places on its pipe to Core are one count** (`SentPlaces`, in `verbatim-reader-rules-rewrite`'s shell): the link holds it, the shell's neutral half alone steps it as it sends, live and replayed, and a root part saves it. The replay holds each place against its recorded `send`, so a replay that sent one message more or fewer is found by the place of every later one, not trusted from the line (Claude, 2026-12-22).
- **A message delivered from its recorded content is read from its `receive` line's text,** which is the body the live read gave: the recorder keeps a frame's JSON as it came, and every frame Core writes is `serde_json`'s writing of a typed message, the same bytes the replay makes of its own Core's message (`a_frame_core_writes_is_recorded_as_its_body` in `verbatim-live`). Limit: a body that is not JSON, which only a test's stand-in Core writes, is recorded in an `undecoded` form, which is not the body.
- **The keyboard hook's posts carry no route** (Claude, 2026-12-22): they write no `send` line, the `take` names them by stamp, and `verbatim-input` stays off `verbatim-windows-calls`. What Core takes of them is a function of the `take` alone, so the hook's stand-in (`keys::Hook`) gives Core each run `take`'s recorded key itself. `Item::Answered` travels as the registration thread's answer.
- **A message with no `send` in its sender's whole log is taken all the same.** Limit: where the replayed sender makes no such message and none follows it on its pipe, nothing lists it.
- **A hand-off the replay makes that no line records is lacking, so it goes through `lacks`:** a departure, or a note past the thread's last line.
- **Two equal hand-offs to different workers are interchangeable by place** (Claude, 2026-12-22): a root's turn matches its hand-offs in order, so a replay that gives two jobs of the same content to its workers the other way round is not seen; each worker is given the same item either way.

### Loading a dump

`load_dump_folder` gives one outcome for each section, and fails only if `dump.json` does not read:

`Loaded(Dumped)`, `Rejected(LoadError)`, `NotCopied(why)`, `NotBegun`.

- A reader's bad ring does not lose Core's log. Tests assert that no section is `Rejected` or `NotCopied`.
- Each kind of dump keeps its 2 newest, with no limit on their size (Dickson, 2026-12-21): `verbatim_recording::dump::KEPT`. A dump's minidump counts with it ([crash dumps](crash-dumps.md), section 6); the guardian's dumps of Core and Core's own are two kinds, counted apart.
- `ended` in `dump.json` says whether the process had ended before its copy, for who reads the record; the replay does not read it. `Ended::unwaited` (`crates/verbatim-core-shell/src/shell/dumping.rs`) passes `false`, since that child was never seen to exit.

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
- **Two items read back and are still a miss:** `Strayed`, a defect of Core's, and `ReleaseHeldKeys`, which "Where a thread's log ends" covers.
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
- **Built: a line after a part is of no turn before it.** A thread writes its part between two turns, so what it writes after the part and before its next input is checked, from a start point there, as a replayed turn's lines are; a deed there that the replay does not make is a miss. Types cannot forbid such a line: a defect logged in Core's wait posts `ErrorLogged` from the log's own callback, and a recorded Windows call needs no `Turn`. An unused `send` there is listed once every line is ("Where a thread's log ends").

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

### Where each thread's log ends, and every line used

- **Builds:** `World::position`, `lacks`, the notes, `must_use`, `reads` and `acts`, the outcome for each section, and the exact replay of a new recording.
- **Built:** all of it; the exact replay of a new recording is the keep check (`verbatim_scenario_replay::keep`), built with `cargo xtask e2e <scenario> --keep-recording` ([the recording](../../books/dev/src/explanation/design/recording.md), "Keeping a recording for a scenario").
- **Crates:** `verbatim-windows-calls`, `verbatim-recording`, `verbatim-scenario-replay`, `verbatim-core-shell` (`unwaited`), `verbatim-guardian` (tests), and the crates that record a scenario. No format change.
- **Deletes:** `Process.cut`, `past_cut`, `in_flight_at_cut`, `PastPanic`, `RecordedEnd`, `world/ends.rs`, `Call::deed`.
- **Tests:**
  - **A message across the copies, on purpose** (built: `a_dump_with_messages_across_its_copies_replays`). Take a dump; have Core ask its readers once, and wait for its answer; take a second. `AwaitIdle` asks every reader, so the readers' second rings hold a message Core's first ring lacks. Then make a dump folder from Core's ring and record of the first and the readers' of the second: a dump whose thread was slow between copies. A folder the other way round tests messages to Core. It needs no product hook, no waiting for chance and no invented bytes, and every run of it has such messages.
  - **A stop at a chosen point.** Take a real dump and end its logs just after a chosen line: a `panic` line on a main thread, a worker and the registration thread; the line before it; a `delivered` inside an open registration call; the listener's first hook; a job's open call. Each cut log is what a process that stopped at that moment leaves.
  - **A killed reader and a crashed Core,** by the harness's existing faults. Each is listed as a miss where a note is not given.
  - An extra call before a recorded `send`, and an extra `clock` line, are listed. A ring damaged on purpose is `Rejected` and Core still loads.
  - A cut in the middle of a turn of Core's, one as a reader takes an item, and one as an outpost takes its program, each log ended there (built: `cut_turns.rs` in the guardian's tests).
- **The rule for a turn that stops** (built for a lack; the catch around every last turn keeps it for a panic): a turn that stops at a lack or a panic is judged only on what it finished. What the stop drops, such as Core's reducer with its children's open pipes and the replies it owes, or an item a reader's root was never stepped with, is never an output and never a defect, because the live process never dropped it. What a finished step dropped is still judged, in a cut turn too. In Core, `core/finished.rs` settles what its pipes and replies tell after each step and effect, and discards the rest at a stop; a reader's shell keeps an input it did not step in `Left`.
- **Must also cover:**
  - A program closed before a dump is taken, and the dump replayed.
  - A child whose pipe Core had closed before a root part: the part does not say whether its exit was taken, so Core restored from it takes one as awaited. A second exit of that child, a defect live with no read of its code, is then listed as a missing read, not as the defect.
- **Check there:** an `AwaitIdle` pending at a normal exit may give a false `Abandoned` in the replay; and whether the checkpoint tests' `until_whole` rounds can be set up on purpose instead of waiting.

### Routes and delivery (built)

- **Crates:** `verbatim-windows-calls`, `verbatim-recording`, `verbatim-core-shell-logic`, `verbatim-core-shell`, `verbatim-reader-rules-rewrite`, `verbatim-live`, `verbatim-process`, `verbatim-speech`, `verbatim-scenario-replay`. Version 19: a hand-off's `send` line names its route.
- **Tests:** the start-at-each-checkpoint check, failing with something taken before a start point delivered again; a hand-off a replayed thread does not make, listed by its own line, though its root takes the recorded one; a replayed reader's changed message taken in place of the recorded one; a message Core's thread or a reader's root passed over, a miss, and one still waiting, nothing; an extra last message each way is a departure; a message more in one turn moves the next off its recorded place; a frame Core writes is recorded as its body; a hand-off on another route departs. `compile_fail`: a `send` of a type with no route.

### What must come before what

- **Before the six scenarios are recorded:** lines name objects, Core's turn, the readers' roots, Core's items and effects, a worker's job and a registration item, and where each thread's log ends. The first three change what a log holds. The bodies come first because a difference between a body's two copies would make a good recording be refused. The last decides whether a new recording is accepted. A recording of a crash is built, and waited for none of them.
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
| A killed process treated as whole | where a log ends, by position: a note |
| A reader's extra last message hidden | endings: it is lacking where it is made; routes: at the run's end |
| `past_cut` ignores proof and drops silently | positions: `lacks` and the notes |
| A contained panic at the cut stops the replay | endings: the catch around every last turn |
| The clock's fallback weakens uncut recordings | Core's turn: a miss |
| One bad ring fails the dump; others silent | endings: an outcome for each section |
| A callback inside an open registration call | endings |
| The listener cut while setting its hooks | endings |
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
- **A new effect:** its variant and its arm in the one shared body. If it reaches something new outside, a method on the trait, which both sides must implement, and, where no other line shows it, an `Act`.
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
| Where a thread's log ends | its last line, read by `World::position` | `lacks`, the catch |
| Whether a call acts | its `api!` line | `must_use` |
| What was received | the receiver's log | the receiver |

### Decisions outside Core's running job

| Decision | Decider | Facts | Seen in order |
| --- | --- | --- | --- |
| Whether a timer's wake is a turn | `Turns::timer`, between steps | the due, one clock read | yes |
| Whether something missing matters | `lacks`, offline | the thread's position in its log and its unused lines | yes: the log is loaded |
| What a receiver is given | the replay, at the receiver's line | the receiver's log, and what the replayed sender made | yes |

### States and mechanisms

- **Speed mechanisms:** none.
- **Added:** `Turns` with `Turn` and `Untaken`; `Carrier`; `RefId`; `World::position` with `lacks`; `must_use`; `Route`. None is a waiting state.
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
| A replayed read has no line | a miss, or a note past the last line; the thread stops |
| A dump's section does not load | that section's outcome: a reader's leaves that reader not run, Core's refuses the dump |
| Recording is off, or the log stopped | a turn whose time is a clock read; nothing is written |

### Test tools

The mixed dump folders give only orders that a slow dump thread gives. Logs ended at one time give only what processes that all stopped then leave. Neither can give a line torn by a real copy; the ring's tear test covers that.

## What stays unprotected

- A shared body given a `Recorded` over a recorder that writes nothing: `Witnessed` says that a call has a line, not that the line is kept.
- A wrong order written inside one of the two loop functions.
- Which sound Core plays: a worded sound is held only by its kind.
- A line after a failure: why Core's wait failed, a message that would not encode, and a callback dropped as its reads could not be had. Each is loud in the replay.
- A field skipped with a default. A check that every hand-off reads back waits until recordings exist.
- A carrier of a listed kind made by code that is given the recorder: the types say what a carrier may write, not who holds it.
- `Instant::now` in Core's shell (`verbatim-core-shell`), and the raw clock inside `verbatim-live`: a lint, not a type.
- Raw Windows calls in the six crates that `xtask/src/tiers.rs` leaves outside the door, audio, GUI and the hook among them.
- A live-only step that changes a shell's fact with no line. The table is reviewed by hand; the exact replay finds it if it changes an output.
- What a replay does past a thread's last recorded line: a note, which fails only a recording whose process ended cleanly ("Where a thread's log ends").
- A quit line written while another thread is in the middle of a turn: that thread's log ends there though its process ended cleanly, so a note there can fail a sound recording.
- A log that lacks its receiver's first message with no line lost: `passed_over` takes the first message a receiver took to be the pipe's first, whatever its number.
- A call marked `reads` that acts.
