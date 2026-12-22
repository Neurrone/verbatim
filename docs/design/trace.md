# The crash trace

Status: reviewed and ready to build, in [the skeleton phase](../roadmap/skeleton.md)'s "Recording and replay", in the order of "Build steps". It covers the skeleton's trace items and two parts of [containment](containment.md) that wait for its dumps: a native crash in each reader leaving its trace window, and the panicking input written beside the dump. The rulings it builds on are under "Decisions". No speech changes in any sequence.

Every claim about the code was checked with a grep on main at 97ef3b1db.

Terms used here:

- **Ring**: one process's trace, a fixed-size region of a shared section that its recorder writes, overwriting its oldest bytes.
- **Frame**: one line or one blob in the ring, with a header before it and its length after it.
- **Part**: the saved state of one thread that the replay re-runs, written by that thread as one `checkpoint` line.
- **Checkpoint**: one root part and the parts it asks for, sharing a number. It is whole when every part it names is in the window. Core's checkpoint is its root part alone.
- **Quiet turn**: a moment after a reducer's step at which it holds no job under way. For Core: no job running, paused or waiting, and no request owned by a running job, a record's call or a control request. For a reader: no worker's post holds a job.
- **Turn**: a thread's lines from the line that begins its work (a `take`, a `receive`, a callback's `delivered`) to the next such line.
- **Start point**: where the replay of a thread begins ("Start points and the one rule").
- **Dump**: a folder holding raw copies of one or more processes' sections and the writer's record of how it copied them, with each panicking input beside it.
- **Traced run**: a run without `--record`. Its processes write rings instead of logs.

## The model

The trace is the recording written into a ring. In a recorded run, Core and the readers write lines through `Recorder` into segment files; in a traced run, the same lines through the same `Recorder` into a ring. The sink is chosen once, at the process's start, from one parsed value, so a line is in exactly one place. The replays read a dump's logs as they read a recording's ([the recording](../../books/dev/src/explanation/design/recording.md)).

- `Recorder` writes lines through `Sink` and blobs through `Store` (`crates/verbatim-recording/src/recorder.rs`). The ring is a third implementation of both, beside `Segments` (`crates/verbatim-process/src/recording/segments.rs`) and the test `Memory` (`crates/verbatim-recording/src/memory.rs`).
- One ring per process, not per reducer: a process's lines are in one order, its recorder's lock order, which the replay needs.
- The guardian keeps no ring: its start is `Start::Unreplayed`, and nothing outlives it to read one. The synthesizer host records nothing. The recording process does not run in a traced run.
- A dump writer parses only the panic slots, to write each panicking input beside the dump. Everything else is copied raw and parsed offline by the loader.

## 1. Rings

**The section.** The parent creates it, unnamed and backed by the paging file, and the child inherits its handle, as the Core page is made (`crates/verbatim-process/src/guardian/page.rs`, `CoreLink`). The guardian creates one for each Core, beside the Core page; Core's shell creates one for each reader at its launch. Section creation and mapping (`page.rs`'s `View` over the `#[repr(C)]` `Page`) move into one `verbatim-win32` module, which the Core page and the ring both use.

**Size.** 64 MiB. Each side takes the size from its own view (`VirtualQuery`), so the section is its one owner. A debug build's parent reads `VERBATIM_TEST_RING_BYTES` for a smaller ring, so a test can make one wrap.

**Layout.** Every field is 8-byte aligned and read and written only as atomic words:

1. Four words: the magic and version; `start_end`; `reserved`, the absolute byte offset the writer has claimed up to; `written`, the absolute offset of the end of the last whole frame.
2. The start region: what `Recorder::start` writes (the `header` line with Verbatim's commit, the settings blobs, the `process` line). It is never overwritten, so every dump holds the build's commit. `Recorder::start` calls a new `Sink::begun` once these are in; `Segments` and `Memory` ignore it.
3. The panic slots (section 4).
4. The ring: the rest, addressed by absolute offset modulo its capacity, so a frame may wrap past the end.

**A frame.** Its header holds the ring's own frame sequence number (continuous, counted under the ring's lock), its kind (line or blob), a number (a line's own; for a blob, the last line framed before it, so that a window holding no line still counts the lines overwritten) and its length; then the bytes, padded to 8, then the length again. A blob frame holds the hash and the bytes. `Sink::append` takes each line with its number and whether it is an input line (`take`, `receive` or `delivered`), and returns the frame's offset, which the recorder keeps in the thread's entry beside that input line's number, for the panic slots. The ring checks continuity on its own sequence, since lost lines take numbers (`lose_many`, `crates/verbatim-recording/src/recorder/log.rs`) and a blob frame takes none.

**Writing a frame** happens on the writing thread, under the recorder's lock (one per process) and then the ring's own lock, a plain `Mutex` shared by the ring's `Sink` and `Store`, since `Store::put` runs outside the recorder's lock:

1. Store `reserved` as the frame's end (relaxed), then a release fence.
2. Copy the frame in with relaxed word stores.
3. Store `written` as the frame's end (release).

No system call, no wake-up, no allocation beyond the line's encoding, and the writer never waits: it overwrites the oldest bytes.

**What is never dropped silently.** An overwritten frame shows as a break in the ring's sequence below the window. The loader counts the line numbers it overwrote as `Overwritten`, lost as after a `gap`, and keeps every line frame in the window with its own number: a `gap` line would take a number, and each number below the window's first line belongs to an overwritten line (Claude, 2026-12-21). A line longer than the ring is `Appended::Lost`, a `gap` by the recorder's existing path; a blob longer than the ring fails its `Store::put`, which stops the process's recording with a `stopped` line, as any store's failure does (Claude, 2026-12-21). A panic while another thread holds the recorder's lock writes no `panic` line ([the recording](../../books/dev/src/explanation/design/recording.md), "Limits", item 10).

**The hook's records stay as they are.** The hook thread pushes each key's record into its own in-memory ring (`rtrb`, `crates/verbatim-input-windows/src/records.rs`), which Core's shell drains as `key` lines each time it takes Core's hook ring, before that take's lines, and at Core's end, which also runs after a caught panic on Core's thread. In a traced run those `key` lines go into Core's ring. So every key Core took is in Core's log before the take. What a death loses is the hook's own records after Core's last take, on a native crash, a fast fail, a hang, or a panic on another of Core's threads (Limits). Core's shell also drains before it sends a dump to its thread, so an on-demand dump holds every key decided so far.

**The one module of hand-written concurrency.** The ring's lock-free copy is a seqlock, and the panic slots are single-writer words: the one named exception to CLAUDE.md's "no hand-written concurrency" (Decisions). No crate fits: `rtrb` owns its buffer within one process, so it cannot lie in a section; shared-memory queues such as `ipmpsc` block a full writer; an ETW in-memory session needs trace-control rights, caps an event's size and is a second encoding. The exception is confined to one module of `verbatim-recording`, over a slice of `AtomicU64`. A torn read can only give an image that fails the strict parse, or a window that starts later; nothing live reads the copy. ARM64's weaker ordering is covered by the fences: the writer's release fence comes after its `reserved` store and before its data stores; the reader's acquire fence after its data loads and before it loads `reserved` again, so any data load that saw a newer frame's store also sees that frame's `reserved`, and those bytes are excluded. A `loom` model of `Words::frame` and `Words::slot` against `copy` checks these orderings; the command that runs it is in `ring/words.rs`'s docs.

## 2. Core's state: one root

The first build step. A checkpoint saves each process's state by `Serialize`, so Core's state first becomes one value that derives it. It has two roots: `Core` (`crates/verbatim-core-rewrite/src/core.rs`) and the reducer's `Shared` (`machinery/reducer.rs`), which holds `Core` and seven more records.

### The refactor

Only Core's crate changes, so it lands beside the ring's steps.

- **One root.** `Shared`'s records `told_stack`, `readiness`, `harness`, `lifetime`, `recording`, `own_integrity` and `check` move into `Core`: the harness's as `core.harness`, and the other six as one record, `ReducerFacts` at `core.reducer`, since the sealing check (`xtask/src/sealing.rs`) requires each record of the root to carry `NotSend`, which their enums cannot (Claude, 2026-12-21). `Shared` keeps only `jobs`, `notices` (a `Receiver`), `effects` and the sim call counter. `Queue` (`machinery/queue.rs`) splits into its data (`last`, `traces`, `round`, `pump`, `order`, `last_focus`, `direct`, `newest_key`), which stays in `Core`, and its runtime part (`waiting`, `front`, `paused`, which hold futures), which moves into `Shared` as `Jobs`. Jobs read what waits through `Cx::queued`, which the world-change check does not record: it judged those reads with the waiting entries taken out, and the paused jobs under a running one do not change between its stop and its resume, so none was ever found changed.
- **`ChildFacts` goes.** It repeats which map a child is in (`machinery/links/pair.rs`, matched at `machinery/reducer/launches.rs`). `Links` is keyed as `listener`, `outposts` and `pool`, and `ChildFacts`, `UnassignedOutpost` and `AssignedOutpost` are deleted; `take_unassigned` returns a `Pooled`, an outpost of the pool that is up, which only `Links::assign(pooled, run, effects)` consumes, writing its program and keeping it at that program's address in one call, so only a pool's outpost that is up is assigned and the run written is the address it is kept at; an outpost launched at a program's address is written its program as it runs, decided by `Peer::Outpost`.
- **One `Announcement`.** The reducer's (the recording message still owed) is renamed `OwedRecordingMessage`; `features/announcement.rs`'s keeps its name.
- **The event limiter holds no shared `Rc`.** `Limiter` (`handlers/iaccessible_handler/ordered_win_event_limiter.rs`) puts a foreground's one `Rc<Heard>` in both its focus and generic caches and decides by `Rc::strong_count` and `Rc::ptr_eq`; it is held at a quiet turn inside `Pump::Asked { by: By::At(_), .. }`. Serialized, the two copies would come back as two, and the restored limiter would report a replaced and a capped foreground that live did not. So the refactor keeps each `Heard` once, in `held`, by the counter of its first place, and the caches hold `Place { at, heard }`, a place's own counter and its event's: an event is replaced when no place still holds it, and a capped foreground kept in the other cache is told by its `heard` counter. Plain data, no `saved` entry (Claude, 2026-12-20).

### What is saved, and how

Core holds about 115 types between turns; the rest of its types are made and dropped within one turn. None holds a handle or COM pointer: windows and processes are numbers, and references are `Arc<Object>` values. The readers' state is small maps of recording ids, since `Held<T>` serializes as its `ObjectRef` (`crates/verbatim-windows-calls/src/api.rs`).

- **The `saved` module** (`machinery/saved.rs`, new) serializes what is not plain data, with a restore context the restore scopes:
  - the drop tokens `Ticket`, `Due`, `HeldKey` (each holding a `Sender<Notice>`) and `Open` (holding its `stray` closure), by number, and `Timers`' own `drops` sender (`machinery/tickets.rs`), as nothing; the restore supplies the reducer's `Sender<Notice>` and the replay's `stray`;
  - the harness's idle waiters' `Reply<Idleness>` (`machinery/harness.rs`, a boxed closure, held across quiet turns while a `Barrier` round is out), by its waiter's request number; the restore supplies the replay's answer sink, as it supplies `stray` (Claude, 2026-12-20);
  - `CoreRef`, `NodeRef` and `Out`'s `_names: Vec<Arc<Object>>` (`machinery/links/out.rs`) (`#[serde(with = "saved::held")]`), by an index into one table of the objects every reference shares, keyed by the `Arc`'s pointer, so two references to one `Arc<Object>` share it after a restore and two `Arc`s of one id stay two. `CoreRef` itself stays unserializable for messages, and its `compile_fail` doc tests stay (`crates/verbatim-protocol/src/peer/reference.rs`). A reference is restored only from a record of the protocol's `RestoredObjects`, the table read back, never from a live reference's `Arc<Object>`, and `Object` has no `Deserialize`, so no reference of one kind is restored as another outside a restore (Claude, 2026-12-21);
  - `Pressed`, with its `&'static Command` by the command's name, and a kept fact's `AsOf` and `Generation`, which have no serde of their own: each is a `saved::Held`, a trait outside code cannot name, on the fields that hold it (`#[serde(with = "saved::held")]`), saving only in a save's scope and making only in a restore's. So no code makes or copies a press or a stamp through `serde_json`, and the `compile_fail` tests of the crate root and `machinery/as_of.rs` pin it (Claude, 2026-12-21).
- `HeldObjects` is saved as its run alone (`saved::held_objects`): the restore builds its records from the shared references it re-creates. `Core.now` is skipped: the first input after the start point sets it. `NotSend` serializes as unit.
- `Links`' `Out` owners: `Ping`, `Registration` and `Barrier` are data. `Watch` holds a closure, and its one product maker is the focus watch (`machinery/focus.rs`, `reach`), so its `Each` becomes the data enum `Watcher::Focus(FocusHandle)`, the handle it captures; `Cx::watch`, which no feature calls, becomes `#[cfg(test)]` and keeps a closure variant, so no product watch can hold a closure. `Front`, `Call`, `Control` and that test variant are `#[serde(skip)]`; the reducer refuses its `Quiet` token while any is held, by one exhaustive match on `Owner` with no wildcard, so a new closure owner must be classed there to compile, saving one is never reached, and the checkpoint check would report it.
- `peer_property_set!` (`crates/verbatim-protocol/src/peer/set.rs`) gains the serde derives, covering `FocusRead` and its sibling sets.
- `Core` derives with `remote = "Self"`, so it has no `Serialize` of its own and `serde_json::to_string(core)` does not compile; the inherent `Core::serialize` the derive makes refuses outside a save's scope, by `NotSend`'s entry, Core's first field, so nothing is written before the refusal (Claude, 2026-12-21).
- A map keyed by a type with fields (`ProcessRun`, the limiter's `Key`) is saved as its pairs (`saved::pairs`), since JSON keys a map by text (Claude, 2026-12-21).
- `Core::save` gives an error, not a panic, for a record with no saved form: past the quiet turn's checks, only a test's or a replay's probe job held by a timer (Claude, 2026-12-21).
- No Core cache is dropped at a checkpoint: dropping works only where the live side drops it at the same moment, and Core's derived-looking values either change speech (`Verdicts`, `Composed`, whose input is not kept) or are rebuilt from saved state (`HeldObjects`).

So a new record type adds one derive line, which the root's derive requires to compile; a field holding a `CoreRef` adds one `with` attribute; a new kind of drop token adds one entry to `saved`.

**Options weighed** (Claude, 2026-12-20):

- A hand-written saved copy of `Core`, with derives elsewhere: not taken. It misses `Shared`'s records, has no path for the drop tokens or the shared references, and drifts from `Core` unless built by exhaustive destructuring.
- Records of plain numbers only, with tokens and closures in a side table: not taken. It reverses two principles, a request answered by a token's drop and state about an owner in the owner's record.
- One derived root with a restore context: taken. The tree stays plain except about six token types, which `saved` handles.

## 3. Checkpoints

A dump replays each process from a whole checkpoint in the window: each part is restored at its own line, and every turn after its thread's start point is replayed. [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md)'s "a paused job is not data" rules out saving a paused job, not a snapshot taken when none is paused; a checkpoint plus the input log after it is still "an input log and a replay".

**Who decides, and when.** The process's live shell decides, never its reducer, so the replay re-runs no checkpoint decision and makes no checkpoint item.

- Between two turns, before its wait, Core's shell loads the recorder's count of bytes its sink took since the last root part, lines and blobs (`Parts::due`, by the shell's `Carrier<Part>`). At half the sink's window or more the recorder gives a `DueCheckpoint` token; the shell asks the reducer for its saved form, given only with its `Quiet` token (`Steps::saved`), and writes the root part with it (`crates/verbatim-core-shell/src/shell/checkpoint.rs`). A turn that is not quiet puts the token off and the count stays due. A failed attempt (a save or a state that could not be written, a writer with no log, a lost line) drops the token, a defect logged once, which starts the count again, so the next attempt comes half a window later: a failure retried at every turn woke the next turn by its own error sound (Claude, 2026-12-21). The count is loaded first, so a turn with none due asks the reducer nothing (Claude, 2026-12-21). The live loop alone calls the shell there (`Waits::between`); the replay runs only `begin` and `turn`. Each reader's shell does the same after its steps.
- The count is in the bytes the sink reports it took (`Appended::Written`, `Store::put`): a ring's frames, a line's or blob's bytes padded to a word with the frame's words, about 1.3 to 1.7 times the text; a recorded run's segment's line text, its blobs going to the `blobs` folder, which counts none. So a 64 MiB ring holds its newest root part and the 32 MiB of frames before the next falls due; the margin for the wait from that turn to the first quiet one, and for the part's own line, is the other 32 MiB. After a failed attempt, the ring may hold no whole checkpoint until the next is written, and a dump taken then has none (`Dumped::NoWholeCheckpoint`), as for any window without one. The recorder owns the count: one `AtomicU64` in its `Log`, the bytes left before one is due, 0 when one is, or never (`Checkpoints`); set to half the window at the log's start, by each root part's line and by each failed attempt, set to never by a stop, and taken from by one atomic update as the sink reports, a blob's outside the lock (Claude, 2026-12-21). The window is the sink's (`Sink::window`): a ring's own bytes; a recorded run's segment, 64 MiB, so a recording's checkpoints are as far apart as a trace's (Claude, 2026-12-21); a test's buffer, which keeps every line, none.
- A reader's root part names the parts that follow it (`Part::Root`'s `parts`): each worker holding its lease and the registrations. Its shell then posts a `Checkpoint` item to each named worker, on the worker's channel behind every job sent before it, and to its registration thread: an unstamped control item, writing no `send` or `take` line, so the part's line is its only trace (`crates/verbatim-live/src/reader/shell/checkpoint.rs`). An item queued behind a worker's end is dropped with its channel; a registrar that panicked writes no part. A worker whose job panicked gets none, since the turn that takes its panic ends it and it holds no post. Core posts none and names none.
- Checkpoints are written in recorded runs too, so one format serves both and a recording replays from any checkpoint. The start region is the checkpoint at the start.

**Quiet is a type.** `Core::save(&self, Quiet<'_>)` is the only way to serialize the root, so saving with a job under way cannot be written. The reducer mints the token, since `waiting`, `front`, `paused` and the notice channel are in `Shared`: only between steps, after `write` has taken the notices (`machinery/reducer/calls.rs`), and only when `waiting`, `front` and `paused` are empty and no `Out` is owned by `Front`, `Call`, `Control` or a test watch. The emptiness is a run-time check, as for any collection; the token makes saving without it unwritable. Moving the closure owners out of `Out` into a table in `Shared`, so `Owner` would need no skipped variant, is not taken: it splits who awaits a request between the generation's record and `Shared`, two owners of one fact, and a generation's end would have to find both (Claude, 2026-12-20). A reader's crew gives its token only when no post holds a job; an abandoned worker holds no post (`crates/verbatim-reader-rules-rewrite/src/crew.rs`), so it neither blocks quiet nor has a part, and the crew's saved form holds the abandoned workers' ids and count, which `Vitals { abandoned }` reports.

**The parts.**

| Process | Part | Owner, and when | Holds |
| --- | --- | --- | --- |
| Core | root | Core's thread, at a quiet turn | `Core` through `saved`; the shell's facts the replay's `Replaying` (`crates/verbatim-scenario-replay/src/core/replaying.rs`) rebuilds only from calls and items before the checkpoint, each by recording id (`crates/verbatim-core-shell-logic/src/checkpoint.rs`): each child the shell's table holds, by generation, with its log, its pipe's next place to write or broken, and whether Core closed its pipe; and the ignored processes (`Ignored`, held from Core's start); and the thread table: each numbered thread's `ThreadStart`, which `Log` keeps under its lock as each `thread` line is written |
| reader | root | its main thread, at a quiet turn | the root's saved form with the outbox's data and no delivery, its shell's facts (`ShellFacts`: the places of the next message on its pipe from Core and of its own next message to Core), the listener's probes of the last half second (plain data, `verbatim_model::objects::Probe`), the listener's desktop WinEvent hooks, and the thread table. Elements are their recording ids, since `Held<T>` serializes as its `ObjectRef`. |
| reader | worker | each worker at a post, at its `Checkpoint` item, between jobs | its arena, each slot's recording id, and its call caches (below) |
| reader | registrations | the registration thread, at its `Checkpoint` item | each live registration of the `Registrar`: its kind, its route, its element's and handler's recording ids |

Each part's line also holds its own thread's next object id, as the count of the object ids and reference numbers it gave (`minted`), which the recorder adds from the thread's own entry (`THREADS`), since only that thread can read it. A thread with no part needs none: a replayed thread mints no id, since the replay names each object by the id its recorded answer or hand-off holds. A part names an object by that same id though its live thread keeps a clone, as a worker does of its cached request, so it is restored as it was written.

Core's shell's facts leave out what another record owns (Claude, 2026-12-21): the launches pending are Core's own records, a child `Starting` with its launch `Pending`, each with its ticket out until its `Launched` or `LaunchFailed` is stepped, so the replay rebuilds its tickets from the restored Core; and the count of its own timer's steps, which the replay compares only before and after one turn, so its value at a checkpoint carries nothing.

**Registrations seed the replay's `World`.** `World` keeps a sink for each WinEvent hook and UI Automation handler by recorded id (`crates/verbatim-scenario-replay/src/world.rs`), filled only when the replayed registration call runs, which a replay from a checkpoint does not run. So the restore calls the same `hooked` and `handled` entry points for each saved registration, the listener's desktop hooks among them. Those hooks are set once at the listener's start on its event thread (`Hooks::start`, `crates/verbatim-live/src/reader/events.rs`) and never change, so `Hooks::start` returns their ids and routes to the root, whose part holds them; the `Registrar`'s registrations, which change, are in the registration part.

**The readers' call caches are saved.** A worker's `Platform` caches its cache requests, its raw and control walkers, and the `classic` set of windows whose providers run no remote program (`Caches`, `crates/verbatim-reader-rules-rewrite/src/platform/composed.rs`). The worker's part holds them, a request or a walker as its recording id, as an element is, and the worker keeps them, so the live worker, a worker restored from its part and a replay from the reader's start, which makes no `Checkpoint` item, make the same calls after the checkpoint. Emptying them at the part was rejected: the replay from the start never empties them, so it reused a cache request the live worker had made again, a miss (Claude, 2026-12-21).

**The hook has no part.** A key's `key` line holds only the decision's name (pass or swallow, and the act's name), so what reaches Core, the `HookedKey` with its whole `Decision` (gesture, held key and place, deferred place, mask, speech effect, modifier), would exist in the replay only by deciding the key again with the hook's `KeyDecider` from its state (`crates/verbatim-scenario-replay/src/keys.rs`), and without a hook part that state is unknown after a later checkpoint. So Core's `take` of a key writes the whole `HookedKey`, which Core's thread already holds (`FromHook`'s derived serde, `crates/verbatim-input/src/hooked.rs`; Claude, 2026-12-20). After any checkpoint, the replay gives Core each key from its own `take` line. From the start checkpoint, whose hook state is the initial one, the stand-in still decides each key again from its `key` line and must give the recorded `HookedKey`, a stronger check than a comparison of names. The cost is a limit: a dump replayed from a later checkpoint does not re-check the hook's decisions.

The speech side has no part: the replay takes speech progress from the recorded `Spoke` items.

**Blobs after a checkpoint.** No store keeps a set of the hashes it wrote, so none has one to forget at a checkpoint (`Store::put`): the ring writes a blob again at each store, after the call whose answer names it, so every blob a call names after a checkpoint is written after it; and a recording's `blobs` folder keeps every blob of the run. A blob a thread stored before a checkpoint and a hand-off names after it is harmless while its frame is in the window, since the loader takes every blob frame in the window as the store; if it has been overwritten, the loader starts that process at its next checkpoint after which every named blob is held.

### Start points and the one rule

- A thread with a part starts at its part's line.
- **The process's start point** is the last line of its checkpoint's parts; a checkpoint is whole, and `usable`, only when each part its root part names is written after it and before the next root part; for Core, its root part's line. Every thread with no part starts there: Core's pipe read threads, its wait, control, speech and hook threads, and a reader's callback threads and event thread. So every part is restored before any part-less turn is re-run.
- A worker with no part is decided by its first job, never by whether the root part's thread table holds its thread, which enters the table only at its first recorded line (Claude, 2026-12-21). One whose first job's `send` comes after the root part starts at its thread's first line, though that may come before the process's start point: the re-run root starts it and gives it every job it takes, so a first job not re-run would stay queued and be given to its second take. Any other was abandoned before the root part and is never re-run, even where its thread takes its job after it, since the restored root gives it none.
- **The rule.** The replay re-runs exactly the turns that begin after their thread's start point, and none of a worker that is never re-run, except the hook's, which it re-runs only from the start checkpoint. A turn whose first line the ring overwrote began before the window, so before every start point. A hand-off has two lines: its `send`, in the sender's turn, and its take, where the receiving reducer consumes it.
  - A hand-off taken before its receiver's start point is not delivered: the receiver's state holds it.
  - A hand-off taken after it is re-made by the replayed sender if the sender's turn is re-run, and otherwise delivered from its recorded content.

The rule keys on the take, not the receipt. In Core, a reader's message is read and its `receive` written by a pipe read thread (`crates/verbatim-process/src/link/read_set.rs`, the `Pipe::Reading` arm), and Core consumes it later at the `take` that names it; a message waiting in Core's inbox is not a job, so Core can be quiet with it pending. In a reader, `receive` is written on the root's own thread (`crates/verbatim-live/src/reader/shell.rs`, `received`), so there the receipt is the take.

Delivery from recorded content exists on Core's side: `Replaying::received` (`crates/verbatim-scenario-replay/src/core/read_back.rs`) reads the recorded message back where no replayed reader wrote it. Both sides list a departure, on which `--exact` fails, only where the sender is replayed and should have made the hand-off; where the sender is not in the dump, or its turn began before its start point, delivery from recorded content lists none. A reader's message is one its replayed reader should have written from the place its root part's `sent` names on.

In a reader, a `receive` whose message Core sent before its own start point is delivered from that line (`receive`, `crates/verbatim-scenario-replay/src/lib.rs`). An item its root takes, handed on in a turn begun before its thread's start point, is read back from its `send` line (`given_at`, `crates/verbatim-scenario-replay/src/reader.rs`), in a restore's scope, as its elements are on their way; the replay counts them (`Replayed::readers_from_recorded`). An item no replayed thread made, whose turn began after that point, stays a departure.

**Content before a start point.** A hand-off taken after its receiver's start point and not re-made is read from a line before that point: a `receive` in Core's read thread, a `send` of `Item::Spoke` or of a callback's event. The loader keeps every line of the window for this, and a start point is usable only if every such line its takes name is in the window; otherwise the loader moves to the next checkpoint, as for blobs. A key's content is in Core's own `take`, so keys add none.

**Which root parts are usable.** `usable` (`crates/verbatim-recording/src/load/start.rs`) is the one decider, from the loaded log alone: a root part is usable when no line at or after it names a blob the log's blobs lack, and every take after it names a line the log holds. Only `process` and `returned` lines name blobs, a `returned` line's read as its call's answer type. The loader and the checks both ask it, so they never disagree on where a replay may start.

**Messages Core never read.** A message a replayed reader writes that its live one did not, its turn holding no `send` of it, is judged where it is written. One whose `send` the log holds and whose `receive` Core's log lacks was in flight as either process ended, or dropped as Core closed the pipe, so nothing of the replay's differs in it. It is a departure only where Core's log holds a `receive` of a later message on that pipe, which Core reads in order, and the message was sent after the first line of Core's dump window, before which the ring can have overwritten its `receive`. Core's message that a reader received is delivered from the reader's recorded `receive` when its `send` comes before Core's start point, or when a dump's window lost the `send`; a whole log with no `send` of it is a miss.

| Hand-off | Send line, thread | Take line, thread | Sender starts at |
| --- | --- | --- | --- |
| Core to a reader | Core's `send` | the reader's `receive`, its root | Core's root part |
| A reader to Core | the reader's `send` | Core's `take`; the read thread's `receive` holds the content | the sending thread's start point |
| The hook's key posts | the key's `key` line | Core's `take`, holding the `HookedKey` | re-run only from the start checkpoint; otherwise from the `take`'s own content |
| Speech progress | the speech thread's `send` of `Item::Spoke` | Core's `take` | never re-run: from recorded content |
| A child's exit, a stop, a control request, a launch | `send` of `Item::Exited`, `Stop`, `Control`, `Launched` (`crates/verbatim-core-shell/src/shell/to_core.rs`) | Core's `take` | Core's start point |
| A reader's job to a worker | the root's `send` | the worker's `take` | the root's part |
| A worker's completion | the worker's `send` | the root's `take` | its part |
| The late completion of a worker abandoned before the root part; its gate's `refused` lines | its `send`; `refused` | the root's `take` | never re-run: from recorded content |
| A registration item, and its result | the root's `send`; the registration thread's `send` | the other's `take` | the root's part; the registration part |
| A callback's event | its turn begins at `delivered`, then `send` | the root's `take` | the process's start point |
| `Checkpoint` items | none | none | not hand-offs: the replay never makes them |

For a hand-off H from thread A to thread B: A re-run and H taken after B's start point, the replayed A makes H, matched to its recorded `send`, and B takes it at its recorded take; A re-run and H taken before, H is matched but not delivered; A not re-run and H taken after, H is delivered from recorded content; A not re-run and H taken before, H is already in B's state. No case gives H twice or not at all, because its `send` and its take are each one line in one log.

Why each thread can start at its own point: at the root's quiet turn no post holds a job, and each worker's `Checkpoint` item is queued after every job sent before it, so a worker takes no job between the root's line and its part's line. The registration thread may handle items the root queued before its line; its part, written after them, holds their effect, and their results, sent before its start point, are delivered from recorded content. Turns between the root's line and the process's start point on part-less threads are not re-run, and their hand-offs are delivered from recorded content.

Sequences:

- **A reader's message pending in Core's inbox.** The outpost sends M at 10.000; Core's read thread writes `receive` at 10.001; Core's quiet turn writes its root part at 10.0015; Core takes M at 10.002. M's take is after Core's start point: the replayed outpost makes M again if its sending turn is re-run, and otherwise M is delivered from its `receive` line. Core takes M once.
- **A callback around a reader's checkpoint.** `delivered` at 20.000, the root part at 20.001, the registration part at 20.0012, the callback's `send` at 20.002. The callback's turn began before the process's start point, so it is not re-run, and its event is delivered from recorded content.
- **A message in flight across processes.** Core sends `Ask` R at 10.000; the outpost checkpoints at 10.001 and receives R at 10.002. From an earlier Core checkpoint, replayed Core sends R again and the outpost takes it at its `receive`. From a Core checkpoint after 10.000, R is delivered from recorded content. Had the outpost received R before 10.001, R would not be delivered.
- **A reader of a hung application.** Worker W is abandoned at a foreground stop at 30.000 and its call never returns. The root is quiet at 40.000, since W holds no post; the checkpoint has no part for W. W is never re-run, so the root's take of its completion is delivered from recorded content, and its `refused` lines are kept as recorded. An `EndedByCore` dump of that reader replays from 40.000.
- **A key passed while Core is stale, around a checkpoint.** The hook loads Core's busy stamp, finds Core stale and passes `x`, recording the stamp and counter in its `key` line. Core's quiet turn writes its root part. From that checkpoint, the replay takes `x`'s decision from its line. From the start checkpoint, the replay's `KeyDecider` decides it again from the recorded stamp, never from one the replay computes.
- **A classic window after a reader's checkpoint.** A worker that kept window 0x40 as classic writes its part, which holds 0x40 with its owning thread. Its next read of 0x40 runs by calls; the replay from the reader's start, which kept 0x40 too, and a worker restored from the part, which holds it, make the same calls, which the recording holds.

**Epochs.** The recorded and the replayed epoch ([the recording](../../books/dev/src/explanation/design/recording.md), "Epoch") are both counted from each process's start point, the first line of its loaded log.

### Every input, recorded where it is read

| Input | How it crosses | Recorded as | Added |
| --- | --- | --- | --- |
| Messages between Core and the readers | pipes | `send`; `receive` in a reader's root, or in Core's read thread then Core's `take` | nothing: the rule keys on the take |
| A child's exit, a guardian's stop, a control request, a launch | posted into Core's inbox | `send` lines of their `Item`s, taken by `take` | nothing |
| A key, the hook's decision and what it read, its posts | the hook thread into Core | `key` lines holding the raw key, decision and reads, Core's busy stamp and counter among them (`records.rs`); Core's take of a post holds the whole `HookedKey` | the whole key in the take; lost at some deaths (Limits) |
| Clock reads and a reducer's own timers | within a process | `clock` lines and the first line of each turn, whose time is its first step's; a step of Core's own timer is a `take` of its timer; Core's `Timers` are in its root part | nothing |
| The busy stamp and the crash record, read by the guardian | the Core page and the crash link's | not recorded: the guardian is not replayed, and acts on Core only by a stop or by ending it | nothing |
| A worker's completion, a callback's event | threads within a reader | `Stamped` `send` and `take`; `delivered` | nothing |
| A callback's trace number | `EventTraces`' count (`crates/verbatim-reader-rules-rewrite/src/event.rs`) | its `delivered` line | nothing |
| The worker's gate, whether it was abandoned | a charge shared by the root and the worker | `refused` lines | nothing |
| Speech progress and the synthesizer | threads in Core, the host's pipe | `speech`, `synth`, the `send` of `Item::Spoke` | nothing |
| The checkpoint decision | the recorder's count, read by the live shell | nothing: the replay never decides one | nothing |

A recorded run loses no line: its writers wait for the next segment, and a loss ends the log with why ([the recording](../../books/dev/src/explanation/design/recording.md), "Where a line is written"). In a trace a process's exact replay stops at a `gap`.

### Recording from a running Verbatim

A log that opens with the process's start region and then a checkpoint replays as a dump does, so [recording from a running Verbatim](recording-from-a-running-verbatim.md) needs only a new control request, Dickson's to shape, and each process switching its sink at its next quiet turn.

## 4. Dumps

**Who writes each dump.** One function, in `verbatim-process`, copies whole sections and writes one dump, a minidump of the same moment beside it. In Core and in the guardian it runs on the process's one dump thread, `DumpWriter` ([crash dumps](crash-dumps.md), "2. Threads").

| Path | Writer | Sections |
| --- | --- | --- |
| `DumpRecorder` from the control plane | Core's dump thread | Core's and every live child's |
| A child's end for which `ChildEnd::is_defect` holds, or that Core made of a hung child (a reader ended by liveness or at the shutdown limit, the main way a reader hangs), not of one it has no use for, whose exit code says so ([crash dumps](crash-dumps.md), "Why a child is ended") | the same thread, sent the dump at the parsed exit ([containment](containment.md), "Decided") | the ended child's, Core's and every live child's |
| Core's end with a `.dmp` (a crash or any hang, `Hung("start" \| "hang" \| "exit" \| "crash")`), or an exit other than `Ended(Stopped)` or `Ended(StartFailed)`, whether asked or not, so a panic during a quit is kept; never at `End::Replaced` (`crates/verbatim-guardian/src/run/generations.rs`) (Claude, 2026-12-20) | the guardian's dump thread (`crates/verbatim-guardian/src/run/dumps.rs`), at `generation_gone`, after the `.dmp` if there is one; in a recorded run the `.dmp` alone, into the recording's folder ([crash dumps](crash-dumps.md), section 6) | Core's only |

The dying process writes nothing: its section outlives it and its parent copies it. A worker's caught panic ends no process and writes no dump; its panicking input waits in a panic slot for the next dump (Claude, 2026-12-20; its reason under "Decisions").

**Copying.** Core's shell drains the hook's ring before it sends the dump to its thread. The writer reads the clock, loads `written` (acquire), copies the section with relaxed word loads, up to `written` while the ring has not wrapped and whole once it has, then issues an acquire fence and loads `reserved`. It writes the raw image, up to the ring's extent while the ring has not wrapped (the header, the start region, the slots and the ring up to `max(written, reserved)`, which the loader reads as it reads a whole image) and whole once it has (Claude, 2026-12-21), and in `dump.json` what it observed for each section: the log id from its own records, the clock bound, `written`, `reserved`, and whether the process had ended before the copy. It then parses the copy's panic slots, typed and bounded by the copy's length, stopping at the first word it rejects.

**`DumpRecorder`.** The control plane forwards it to Core's shell, not Core's reducer (`crates/verbatim-control/src/plane/serving.rs`, `crates/verbatim-core-shell/src/shell/dumping.rs`). Between steps, the shell clones an `Arc` of its own section and of each live child's, and sends them to the dump thread with the request's responder, which answers with the dump's folder or the error once the dump is written; its drop answers `ABANDONED`. In a recorded run the reply is the recording's folder and nothing is copied ([the control protocol](../../books/dev/src/reference/control-protocol.md)).

**Core's section at its end.** The guardian's `CoreLink` owns Core's section, and `drop(link)` runs at Core's exit and in `end_core` (`crates/verbatim-guardian/src/run/generations.rs`), before `generation_gone`. So the link gives up its section before each `drop(link)`, and the generation's end carries it, beside the `Dump` if any, to `generation_gone`, which hands it to the dump thread. A reader's message to Core is in Core's log as its `receive` line, so Core's replay needs no reader's ring.

**The common window.** For a dump of several sections, the loader (`load_dump_folder`) takes one bound from `dump.json`: the least, over the sections whose process still ran, of the clock read just before that section's `written` load. It cuts every log at it, keeping the lines timed before it. A section whose process ended before its copy is whole, so it sets no bound, and loses only what is timed at or after the cut. A section with no line of its window before the cut, a reader begun since or a wrapped ring left with its start region alone, has no log. The loader gives one outcome for each section (`Section`), so a section that does not load loses no other. A guardian dump has one section, of an ended process, and no cut.

- A log's lines are in order of their times, whichever threads wrote them: a line's time is read under the lock that numbers it. So the cut takes a log's end off, never a line from its middle.
- A live section may still lack a line timed before its bound: a writer reads the time, then publishes `written`, and the copy may fall between. It is one line at most, the one being written under the lock.
- A kept `receive` still has its `send`. A message is given to its pipe only once its `send` is published, so where the sender's copy lacks the `send`, the message was read after that copy's clock read, at or after the cut, and its `receive` is cut. Where the copy holds the `send`, it is timed no later than the `receive`. This is why a line timed at the bound itself is cut. It holds for both directions of a reader's pipes, the one hand-off between two traced processes that both write; a reader's launch and its exit are lines of Core's alone.
- A message whose `send` is kept and whose `receive` is not was in flight at the cut, unless the receiver's log holds a later message of the same pipe.
- A checkpoint is usable only where its root part and each part it names come before the cut.
- A thread's last turn may stop anywhere at the cut, as at a kill or a crash. What the replay does there past its last line is excused and listed so ([one route for every input](replay-by-types.md), "How a thread's last turn ended").

**Files.** The guardian derives the one dumps folder (`options.dumps`, or `VERBATIM_GUARDIAN_TEST_DUMPS` in a debug build, `crates/verbatim-guardian/src/main.rs`) and passes it to Core on its command line.

- Core's shell writes `trace-<UTC time>-<pid>-<n>-<reason>\`, beside the `.dmp` of a child that crashed or that Core ended hung; the guardian writes `core-<UTC time>-<pid>-<n>-<reason>\` beside its `.dmp`. `n` is the dump thread's count of its dumps, so two of one writer never share a name, however close in time (two of Core's shell's in one millisecond collided; Claude, 2026-12-21). The guardian's reason is its minidump's, or with none how Core exited, `fast-fail` among them. Each holds `dump.json` and one `<log id>.ring` per section.
- Each folder is written as `.part` and renamed whole with `segment::rename_new` (`crates/verbatim-win32/src/segment.rs`).
- Each writer keeps its own 2 newest dumps, with no limit on their size (Dickson, 2026-12-21): the guardian's names begin `core-`, Core's shell's `trace-`. A dump's minidump, folder and panicking-input files share its name, count as one and are deleted together. Each writer deletes the `.part` entries of its kind.

**The panicking input.** Saved beside the dump, written at dump time (Decisions). This is containment's last open item.

- The `panic` line gains `input`: the number of the thread's last input line, the line its unfinished turn began at, which the recorder keeps in its thread entry with the frame's offset.
- In a traced run, as the `panic` line is written, the ring copies that input's frame into the next of its 8 panic slots of 64 KiB, so it survives the ring's later laps. A slot holds its own sequence word, odd while written, then the panic's and the input's line numbers, the length and the bytes. It marks its input overwritten if the frame is already lapped, or too long if it exceeds the slot, keeping the numbers either way.
- The ninth panic before a dump overwrites the oldest slot. A dump does not clear the slots, since no writer writes into a child's section, so a later dump repeats them.
- At dump time the writer parses each slot whose sequence word is even and unchanged across its copy, and writes its input as `<dump name>-panicking-input-<log id>-<n>.jsonl` beside the dump's folder, as a part renamed whole once the folder is, so a failed dump leaves only parts (Claude, 2026-12-21); not in the folder, since `load_folder` rejects an unknown name (`LoadError::Stray`, `crates/verbatim-recording/src/load.rs`). A slot overwritten, too long, torn or rejected gets no file and is noted in `dump.json`.
- The slots are the one copy that outlives a lap, which a worker's caught panic needs: it writes no dump and its reader goes on writing. For a worker, the input line is its job's `take`; a poisonous value in a later `returned` answer is held only in the window.
- The format version (`VERSION`, `crates/verbatim-recording-line/src/line.rs`) went from 6 to 7 for `input`, to 8 for the `checkpoint` kind and the whole key in Core's `take`, to 9 for what told that a call's subject is gone, to 10 for a clone's reference number, apart from its object's id, to 11 for the `take` of Core's own timer, to 12 for the list of a recording's extra files, to 13 for a pipe's end as an item of Core's inbox, to 14 for a reader's turns, which write no `due` line and no line of a write that completed, to 15 for a worker's end at its reader's clean end, which has no line, and to 16 for the Alt keys and the input method's composition a key's decision read, and for a decided key's `arrived`, now the time it was decided by. No converter is needed: the committed recordings are in the old format, awaiting re-recording (`crates/verbatim-scenario-replay/awaiting-recording.txt`).

## 5. Load and replay

The loader gains `load_dump`. For each raw image it parses the four words strictly and walks back from `written` over the ring's sequence, keeping only frames above `max(written, reserved)` less the capacity; counts the line numbers overwritten below the window; takes the blob frames as the store; starts each thread at its start point from the newest whole checkpoint whose named blobs are all held; and `load_dump_folder` cuts every log of a dump at its common window.

Both replays run the resulting logs unchanged. A dump becomes a test only when an agent commits it with a fix, with its snapshot: the speech its first passing replay gives, reviewed as any snapshot is.

As built:

- `load_dump` gives `Dumped::FromStart` for an unwrapped window, `Dumped::FromCheckpoint` with the newest usable root part for a wrapped one, and `Dumped::NoWholeCheckpoint` where none is usable. The replay starts Core where its caller says (`Options::core_from`), and each reader whose window wrapped at its newest usable root part (`ReadersFrom`), as the loader does; a wrapped reader with none is not run, a miss.
- A reader whose section was not copied, does not load, or holds no line though Core took a message from it is not run either, a miss named with its reason (`dump::NotRun`), and the rest of the dump replays: Core takes that reader's messages from its own `receive` lines. Only Core's own section being unusable refuses the dump, so that a crash of Core's replays whatever became of an unrelated outpost's section (Claude, 2026-12-22).
- A reader whose section holds no line and that Core took nothing from, and one Core took a message from that the dump does not list, are named and fail nothing (`dump::PassedOver`): the first may have been starting as the dump was made, and the second may have ended before it, or the dump is the guardian's, which lists no reader (Claude, 2026-12-22).
- A window keeps a line naming a blob its ring overwrote (`Cuts::Kept`), where a log read from its segments ends before it; `usable` then refuses every root part at or before that line.
- A root part's thread table must match every `thread` line the log holds and number at least as many threads as the log does, and each part's `minted` must cover every id its thread gave before it and none it gave after. A part that fails refuses the whole log, since its process's numbering is then not what the log says.
- The speech a replay is held to is what Core's log says it said in the turns the replay runs, so a replay from a root part is not held to what was said before it (Claude, 2026-12-22; the first dump of a run that spoke failed so).
- A log cut at the common window ends in `Ending::Cut`. The replay does not read it: a last turn is judged by what its lines prove, however its log ended.
- A sealed recording is whole, so its loader starts each process at its start; the checks below start Core and each reader at their root parts.

The two checks (`crates/verbatim-scenario-replay/src/checks.rs`):

- **The checkpoint check** replays with Core and each reader's root restored from their own saved forms at each quiet turn, and compares its speech, control answers, misses and departures with the plain replay's. It counts Core's restores and the readers', and the tests assert at least one of each. A reader's workers and registrations are restored only from their parts, at a start point; the design asks no restore of them at their own quiet points.
- **The start-at-each-checkpoint check** replays from each usable root part after a base and compares with the replay from the base: each of Core's, and each of each reader's, one reader at a time, the base starting a wrapped reader at its oldest usable root part. It keeps every line and skips only the turns before each thread's start point. From Core's root part, speech and control answers are compared by the number of the line their turn began at, those after the point only; from a reader's, Core runs from the same base, so all its speech and answers are compared. A departure or a miss the base lacks fails it, one way only, since the base sees turns the later start skips. It is shown failing with the one rule broken on purpose on each side: the last `AwaitIdle` Core took before the start point delivered again to the restored Core, and the last `Barrier` a reader answered before its root part read again by the restored reader. Each is chosen by what it is, since most of what a thread takes may show nothing twice, as a dump asked for, and only where the log holds after the start point what shows it: an `Ask` of Core's that a reader read, or the reader's answer to a later `Barrier` (Claude, 2026-12-22). `checks::breaks` finds them before anything is replayed, a test takes another dump where there are none, and each must be seen.

Both run over real dumps in `crates/verbatim-guardian/tests/guardian/checkpoints.rs` and `reader_checkpoints.rs`, over each sealed recording the replay runs (`cargo xtask scenario replay` and `crates/verbatim-scenario-replay/tests/broken.rs`), and over the dump of a desktop run that speaks, `dump_in_notepad`'s. No scenario is yet recorded in the current format, so today they run over no sealed recording. A dump is loaded for them by one loader (`verbatim_scenario_replay::dump`) and checked from Core's oldest usable root part (`whole::check_dump`, which `cargo xtask scenario replay <dump folder>` runs too).

**The harness.** The end-to-end harness copies Windows Error Reporting dumps (`crates/verbatim-e2e/src/scenario/collected.rs`, `collect_crash_dumps`) and every entry new in Verbatim's dumps folder since the run's start (`scenario/trace_dumps.rs`) into the run's artifacts. Each fails the run as a crash does, but a dump the scenario asked for: one its `check dump` asked of `DumpRecorder` after its last step, named by the reply, and those its `fault` steps make, the guardian's of the Core it ended and Core's of the readers it crashed (Claude, 2026-12-22). A recorded run writes its dumps into its recording, so only a traced run adds entries. A `check dump` scenario runs Verbatim traced whatever level the run asks, on sections of 768 KiB, a ring of about 256 KiB, so that a few keys wrap Core's ring; its dump must pass both checks from one of Core's root parts, restoring Core and holding at least one utterance to the run's, with no reader not run (`dump::NotRun`), or the run fails (Claude, 2026-12-22). The harness runs the replay as a program, `verbatim-scenario-replay --check-dump <dump folder>`, built before the run starts, so that xtask, which links the harness, builds none of Core; it ends one still running after 20 seconds and fails the run naming the dump, where such a replay takes 0.9 to 2.5 (Claude, 2026-12-22).

## 6. Cost

- **Memory**: 64 MiB of commit per traced process (Core, the listener and each outpost), resident as it fills; with ten outposts, about 768 MiB. A `check dump` run's sections are 768 KiB each.
- **Per line, on the writing thread**: the line's JSON encoding, which a traced run now does for every call and hand-off; the recorder's lock; the ring's lock, contended only by a blob; a copy of the line in word stores and two atomic stores. No system call, no wake-up.
- **Per step, in each shell**: one call for the `Quiet` token, and at a quiet turn one relaxed load of the count.
- **Per checkpoint**, about once per 32 MiB written: the root's encoding on its own thread; in a reader, one item to each worker and to the registration thread.
- **Per dump**: a background thread copying each section's used words at below-normal priority, or at the exiting thread's once the process's exit begins: below normal, a dump took over 9 seconds with every processor busy (Claude, 2026-12-22). Its files are not flushed to the disk: a dump written survives any process's end, Verbatim's own included, and only a crash of Windows itself before its cache reaches the disk loses it (Claude, 2026-12-22). The log's line of each dump gives the time it spent copying and writing.
- **Rates**, from the old `dialog_in_notepad` recording: the listener about 283 KiB/s while active (64 MiB in about 4 minutes), Core about 65 KiB/s (about 17 minutes).

Measured with the build, every ring on: the append's time per line at p50, p99 and the maximum; the latency ledger's figures (`Latency`), processor time and wake-ups per thread for an end-to-end scenario traced against untraced, for Core and the readers; bytes per second, idle and active; each part's size and time, and how often a flood gives no quiet turn; how often a checkpoint comes in `fast_keys_in_notepad`; the time to copy a section; resident memory once a ring has wrapped.

## 7. Replaced code, and what relies on it

| Code | Relied on by | Becomes |
| --- | --- | --- |
| `Shared`'s seven records | the reducer's view and its jobs through `Shared` | `core.reducer` (`ReducerFacts`) and `core.harness`, read through the same view; the reducer's tests |
| `ChildFacts`, `UnassignedOutpost`, `AssignedOutpost` (in `links.rs`, `links/pair.rs`, `reducer/launches.rs`) | the launch and assign steps' match on a child's map | the map a child is in; Core's launch tests |
| `Queue`'s single struct | `quiet` and the step loop | its data in `Core`, its runtime part `Jobs` in `Shared` |
| The reducer's `Announcement` | the first focus's recording message | `OwedRecordingMessage`, same behaviour |
| `Each` closure for the focus watch | the focus watch's arrivals | `Watcher::Focus`, dispatched at the arrival; the focus tests |
| `page.rs`'s `View` | the Core page | the `verbatim-win32` section module; the guardian's page tests |
| `DumpRecorder` answering `NO_RECORDER` | nothing but its test | a dump's folder; the integration test |
| A reader's `receive` departure for a message replayed Core never wrote | the replay's checks | delivery from recorded content after a start point; the departure stays before it |

## 8. Tables

### Facts

| Fact | Owner and one writer | Readers |
| --- | --- | --- |
| A process's lines | its recorder, into one sink chosen at start: segments when recorded, its ring when traced, nothing at `Off` | the loader, offline |
| A ring's `reserved`, `written`, `start_end` and frame sequence | the ring writer, under its lock | dump writers, as numbers they note |
| A section's size | the section; each side reads it from its view | the writer, every reader, the loader from the image |
| Bytes since the last checkpoint | the recorder's `Log` | the live shell, after a step at a quiet turn |
| Core's state | `Core`, one root | `Core::save` with a `Quiet` token |
| A checkpoint's parts | each part's owning thread, by its line | the loader, the replay |
| Each thread's `ThreadStart` | `Log`, under its lock, written with the `thread` line | the root part |
| A thread's next object id | its own `THREADS` entry | its own part's line |
| The `Registrar`'s live registrations | the registration thread | its part; the replay's `World`, seeded at restore |
| The listener's desktop hooks | the root, from `Hooks::start` | its part; the replay's `World` |
| A worker's call caches | the worker, kept until it ends | its part |
| Key records not yet drained | the hook's in-memory ring | Core's shell |
| What a key gave Core, its `HookedKey` | the hook's post; written once, in Core's `take` of it | the replay after any checkpoint; the stand-in's comparison from the start one |
| A thread's last input line and frame offset | the recorder's thread entry | the `panic` line, the panic slot |
| A panicking input after its frame is overwritten | the panic slot, the one copy that outlives a lap | the dump writer |
| A child's section | Core's shell's child record, an `Arc` | the dump thread, through each dump's own `Arc` |
| Core's section | the guardian's `CoreLink`, then the generation's end | Core's recorder, Core's dump thread, the guardian's dump |
| The dumps folder | the guardian's `options.dumps`, passed to Core | Core's shell, the guardian |
| `dumps\trace-*`, `dumps\core-*`, their panicking-input files | Core's shell and the guardian, each pruning its own | the harness, the user |

No fact is held twice, by these greps:

- `git grep -n "Recorder::start(" -- crates`, outside tests, finds `crates/verbatim-process/src/recording/start.rs` (every Core and reader process) and `crates/verbatim-recorder/src/finish.rs` (the recording process's own log); the test sinks are `crates/verbatim-recording/src/memory.rs` and `crates/verbatim-live/src/reader/shell/contained.rs`.
- `git grep -n "recorder::install(" -- crates` finds `start.rs`, `crates/verbatim-live/src/start.rs` (the `Off` install) and the two test sinks.
- `git grep -n "struct Shared\|pub struct Core\b"` in `verbatim-core-rewrite` finds the two roots that section 2 merges.
- `ThreadStart` is not kept in `Log` (`ThreadEntry` holds the serial, the number and the object count), so keeping it adds no copy.

The ring is made only in `start.rs`'s one function, on `Recording::{Recorded, Traced, Off}` parsed from the command line (`crates/verbatim-process/src/recording/args.rs`). The section's handle is a `SectionValue` on the parent's side and an `InheritedSection` on the child's, which only the parse of the child's own line makes and which is taken by value, so a second take does not compile. Whether a generation records, `GenerationRecording`, is the guardian's decision and Core's shell's copy for its readers; Core's line says it apart from whether Core's own section was made, so a reader is untraced only when its own section cannot be made. The one deliberate copy is the panic slot.

### Decisions made outside Core's running job

| Decision | Decider | Facts | Seen in order? |
| --- | --- | --- | --- |
| Write a dump at a child's end | Core's shell | the exit code, parsed once into `ChildEnd` | yes: its own parse |
| Write Core's dump | the guardian | Core's exit, judged by `judge_exit`, or its hang | yes: its own judgement |
| Take a checkpoint | the live shell, after a step | the reducer's `Quiet` token, the recorder's count | yes: its own reducer between steps, and one load |
| Each non-root part's content | its owning thread, at the posted item | its own state, after every earlier item | yes: each queue is first in, first out |
| Which panicking inputs are written | the dump writer | its copy of the slots | yes: a slot kept only if its sequence word held still |
| The window, the start points, the cut | the loader, offline | each image and `dump.json` | yes: every copy exists before it reads |

### Mechanisms added to save calls, wake-ups or time

None. The ring and the checkpoints are the roadmap's items, and the lock-free read is required by "a dump never blocks a reducer".

### States

- The sink: `Recording::{Recorded, Traced, Off}`, chosen once. The recorder's `Recording | Stopped` is unchanged.
- The ring writer: `Start` until `Sink::begun`, then `Ring`; a typestate.
- `Quiet`: a token borrowed from the reducer, not a state. No flag records that a checkpoint is due.
- `Out`'s owner: `Front`, `Call`, `Control` and the test watch cannot be saved; the type cannot remove them, since a running job needs them, so the reducer's token checks for them at run time, by one exhaustive match, and the checkpoint check would report a miss.
- A panic slot: its sequence word, odd while written.
- A dump: a `.part` folder, then renamed.
- The loader's view of an image: parsed into `Window` or `RingError`. The words can hold anything, since a child writes them, so the parse is the boundary.

### Order

| Rule | Kept by |
| --- | --- |
| `reserved` before the frame's bytes, `written` after | the ring's one append function; the tear test |
| A slot's sequence word odd before its bytes, even after | the slot's one write function |
| The start region before any ring frame | the `Start` to `Ring` typestate, moved by `Sink::begun`, which `Recorder::start` calls once |
| A blob's frame before the line naming it | `Recorder` stores before it encodes |
| A root part only with no job under way | `Core::save` takes a `Quiet` token, the only way to save |
| A non-root part after every earlier item of its thread | its queue, first in, first out |
| A `send` line before its pipe write; a `receive` after its read | the `Stamped` constructor and receiver |
| The hook's ring drained before a dump is sent to its thread | `Dumping`'s two functions that send one, which take the drain |
| Core's section out of `CoreLink` before `drop(link)` | the `CoreRun` destructuring at both sites, which moves it |
| A dump visible only whole | `.part`, then `rename_new` |

### Threads

| Resource | Use | Block on | Drop |
| --- | --- | --- | --- |
| A ring's view, writing | any recording thread, under the recorder's and the ring's locks | the ring's lock, held for one copy | with the process |
| A section's view, reading | a dump thread | nothing | that thread |
| A child's section `Arc` | Core's shell's thread, the dump thread | nothing | the last holder; Core's shell's `Dumping` waits at Core's exit for the dumps sent |
| Core's section in the guardian | the guardian's loop, then its dump thread | nothing | the dump thread |
| The `saved` restore context | the thread restoring a root | nothing | at the restore's end |

### Lifetimes

| Resource | Owner | Ends |
| --- | --- | --- |
| Core's section | the guardian's `CoreLink`, then the generation's end, then the dump thread | after the guardian's dump, or at the generation's end with none |
| A child's section | Core's shell's child record, the child's own handle and view, any dump not yet written | at the last of those |
| The dump thread | Core's shell's `Dumping` | at Core's exit, which waits within `EXIT_LIMIT` for its dumps, before the control plane's last writes, and closes its channel; or, still writing at that bound, with Core's process |
| A checkpoint | its lines in the ring | when overwritten |
| A reader's `Checkpoint` item | a worker's channel, or the registration thread's queue | taken between two jobs or items; taken and not written by a registrar that panicked, and a defect at a worker whose job panicked, which holds no post; dropped unwritten with a worker's channel at its end |
| A panic slot's input | the slot | at the ninth later panic of its process, or with the section |

### Failures

| Failure | Becomes |
| --- | --- |
| The parent cannot create a section | the child is launched `Off`, with a warning |
| The child cannot map the section, or its start lines do not fit | `Recorder::off()` is installed, with a warning |
| An image fails the loader's parse | that log starts after the break, or its section is `Rejected` with why; the others load |
| A process has no whole checkpoint in its window | the loader says so; the dump replays the other processes, with that process's hand-offs from recorded content |
| A panic slot is overwritten, too long, torn or rejected | no file; `dump.json` says which |
| A dump cannot be written | `DumpRecorder` is answered `Frame::Error` with why; on a death, it is logged |

### Cross-process sequences

Section 3 gives the hand-offs around start points. These are the dumps':

- **A reader dies mid-write.** It stored `reserved` as 9,000 and had copied half a frame from 8,800; `written` is 8,800. The loader walks back from 8,800, so the torn frame is never read; if the ring had wrapped, bytes up to 9,000 less the capacity are excluded too.
- **Core dies while its dump thread copies an ended child.** The thread dies with Core and leaves a `.part`, which the next prune deletes. The guardian's dump holds Core's section; the readers' windows are lost (Limits).
- **A dump request during a terminal flood.** The thread copies without a lock, so no reducer waits. If a writer laps the copy, it moves `reserved`, and the loader excludes the overwritten bytes.
- **A ring that wraps past its only checkpoint.** The listener checkpoints at 0 and is due at 32 MiB, but a flood gives no quiet turn until 70 MiB. A dump at 66 MiB holds no whole checkpoint for the listener; the loader says so, and Core replays with the listener's messages from their recorded content.
- **A message crosses the copies.** Core's bound is 20.0 s; at 20.1 s Core pings an outpost, which reads the ping before its own section is copied. The outpost's log is cut at 20.0 s with Core's, so neither holds the ping.
- **Two processes' clocks.** Every process reads the performance counter plus the guardian's one offset. An outpost idle since 10 s and Core active until 300 s: the outpost's bound is the clock read just before its `written` load, about 300 s, so the cut keeps Core's fault.
- **Core hangs with keys undrained.** Core's thread stalls in a step at 50.0 s and the hook passes 300 keys. The guardian judges the hang, snapshots and ends Core. Core's section holds every key Core took; the 300 records in the hook's in-memory ring are lost (Limits), and Core's replay ends at its last line.
- **A hostile reader.** It sets `written` past its section, writes frames whose lengths disagree, and a panic slot whose length exceeds 64 KiB. The dump writer rejects the slot at its length word; the loader clamps to the image's size and stops the walk at the first break.

### Test tools

- **Unit tests** over a ring in process memory (`Vec<AtomicU64>`, the type the view gives): a wrap; a writer stopped after `reserved` and before `written`; garbage words; frames whose lengths disagree; a break in the ring's sequence; at every lap position of a few-frame ring, the loaded log against the recorder's `Memory` log, every line frame in the window kept with its number and exactly the overwritten numbers counted; `Panic::input` and a panic slot (the ninth panic overwriting the first, an overwritten input, one too long, a slot whose sequence word moved, a length past its bound); the start checkpoint chosen by the blob rule. They make word values only a hostile child writes; they cannot make two processes' real timing.
- **`saved` round trips**: two references to one object share it after a restore, every drop token answers once after a restore, and a `Core` with a running job yields no `Quiet` token.
- **The tear test**: a copy over a word source that lets the test run writer appends between individual word loads, at every position of a few-word ring, for the ring and a slot. It runs on x64 and on `ci-arm64`.
- **The tee test**, an integration test: a real traced process's `Recorder` writes through a sink that tees into `Memory` and into a ring; the dump's loaded logs equal `Memory`'s, and wrapped, they load after the overwritten numbers and start at a checkpoint. Each check is shown failing on a ring broken on purpose.
- **The checkpoint check**, over every recording the test replay runs: at each quiet turn, every reducer is restored from its own saved state and must go on with the same outputs. The replaced reducer is forgotten (`std::mem::forget`), a test's leak, so none of its tokens answers: an `Open`'s `stray` would fail the test, and a `Reply` would answer twice.
- **The start-at-each-checkpoint check**, over every recording the test replay runs: for each checkpoint, the loader loads the log as if the window began there, the replay runs from its start points, and the speech after it must equal the whole replay's speech after the same point. Shown failing once on a rule broken on purpose: delivering a hand-off taken before its receiver's start point. It runs over Core's checkpoints and over the readers'. Recordings are real, so it covers only the sequences they hold.
- **Integration tests over real processes**: a traced child that faults on purpose leaves a dump holding its section and Core's, which `load_dump` loads, with its panicking-input file beside it; the guardian's Core-fault test leaves a `core-*` folder beside the `.dmp`, whose panicking-input file names the request that panicked; `DumpRecorder` answers a path.
- **End-to-end**: `dump_in_notepad`, caret keys in Notepad with `check dump`: Verbatim traced on a small debug ring so it wraps and checkpoints, and a `DumpRecorder` at its end. The dump's replay from its checkpoints must say what the live run said after them.

## 9. Build steps

In landing order. Each step lands with its review, `cargo xtask ci` and GitHub's result. The replay items the readers' replay needs (a callback delivered inside its registration call; the trace number in `delivered`) are built, so no step waits outside this list.

| Step | What it builds | Crates | Files, about |
| --- | --- | --- | --- |
| The ring | the ring, the panic slots and `load_dump` over the start region and an unwrapped window (a wrapped one is reported as having no whole checkpoint until Core is replayed from a start point): `Sink::append` with number, input flag and offset; `Sink::begun`; the ring's `append_last` and `abandon`; the slots' parse; `Panic::input`; version 7. Unit and tear tests | `verbatim-recording`, `verbatim-recording-line`, `verbatim-process` (`Segments` on the new `Sink`) | 14 |
| Every process traced | two commits landed together: the section module, the Core page on it, `Traced`, the ring's start and the dumps folder argument; then Core's section per `CoreLink`, a section per child, the child's start. The tee test; section 6's ring measurements | `verbatim-win32`, `verbatim-process`; then `verbatim-guardian`, `verbatim-core-shell`, `verbatim-live` | 20 |
| Dumps | the one dump function with the panicking-input files; the dump thread, its triggers, the drain before it, pruning; `DumpRecorder` forwarded; the guardian's section carried to `generation_gone` and its `core-*` folder. The integration tests. Containment's two waiting parts follow it: a native crash in each reader leaving its trace window, and the panicking input written beside the dump | `verbatim-process`, `verbatim-core-shell`, `verbatim-control`, `verbatim-guardian` | 14 |
| Core's state refactor | section 2's refactor: one root, `Queue` split, `ChildFacts` gone, `OwedRecordingMessage`, the limiter's `Rc<Heard>` replaced by places | `verbatim-core-rewrite` | 13 |
| Core's records saved | the `saved` module and its tests, `Watcher`, `Core::save` with `Quiet`, the derives, `peer_property_set!`. One commit per Core folder | `verbatim-core-rewrite`, `verbatim-protocol`, `verbatim-model` and the model crates Core's records hold | 50 |
| Core's checkpoints written | the `checkpoint` kind, the count, `ThreadStart` in `Log`, each part's next object id, the store's reset; Core's shell's decision and root part with its shell facts; a key's `take` holding its `HookedKey`. Part size and time measured | `verbatim-recording`, `verbatim-recording-line`, `verbatim-core-shell`, `verbatim-input` | 12 |
| Core replayed from a start point | the loader's checkpoint choice (blobs and content lines held), Core's restore with its shell facts, its part-less threads at its start point, keys from their `take` lines after a checkpoint and the stand-in's `HookedKey` compared from the start one, no departure where the sender is not replayed, epochs from the start point, the checkpoint check and the start-at-each-checkpoint check over Core | `verbatim-scenario-replay` | 9 |
| The readers' checkpoints | two commits landed together: the crew's `quiet()`, the root's saved form, the derives, the caches saved in a worker's part, `Hooks::start` returning its hooks; then the reader shell's decision and its root, worker and registration parts as unstamped items. The checkpoint rate in `fast_keys_in_notepad` measured | `verbatim-reader-rules-rewrite`, `verbatim-listener-logic-rewrite`, `verbatim-outpost-logic-rewrite`; then `verbatim-live` | 26 |
| The readers replayed from a start point | worker and registration parts restored, `World` seeded through `hooked` and `handled`, the fallbacks of a reader's `receive` and of the items its root takes, both checks over the readers | `verbatim-scenario-replay` | 8 |
| The common window | `load_dump_folder`, the cut and `Ending::Cut`; the replay judging what was in flight and a last turn by it | `verbatim-recording`, `verbatim-scenario-replay` | 6 |
| The harness and the end-to-end dump | the harness collecting the dumps folder, the debug ring size, the end-to-end test | `verbatim-e2e`, `verbatim-core-shell`, `verbatim-guardian` | 6 |

About 172 files in all, of which the saved records' derives are about 45 one-line changes in Core. The ring, tracing and dumps do not depend on the state refactor and land first, since containment's two waiting parts need the dumps and the refactor touches only Core's crate; saving Core's records needs the refactor; and the readers' checkpoints and replay come after Core's replay from a start point, so Core's checkpoints and the start-point rule are proven first (Claude, 2026-12-20).

Then the docs: the recording's "The trace", its limits 10 and 11 (11 then true of traced runs too), and "Epoch" counted from a start point; containment's "Decided" trigger; [ADR 0010](../../books/dev/src/reference/adr/0010-the-guardian.md)'s Core page; the control protocol's `DumpRecorder`; `docs/flaky-tests.md`'s "keeps no input ring".

Size: NVDA has no counterpart; it keeps a log and a minidump (`nvda/source/utils/_crashHandler.py`, `crashHandler`), not an input trace.

## 10. Decisions

Dickson's rulings:

- The trace is on by default in every reader as in Core, revisited once terminal floods can be measured (2026-12-20).
- Each process's ring is 64 MiB, kept for now and refined in real use (2026-12-20).
- A dump replays from real use, starting at an arbitrary point, so checkpoints are built; dumps that replay only from Verbatim's start are rejected (2026-12-20). Checkpoints for Core and the readers, Core's first (2026-12-20).
- The keyboard hook's state has no checkpoint (2026-12-20).
- The guardian copies only Core's section; it does not read the living readers' rings after Core's death (2026-12-20).
- A dump becomes a replay test only when an agent commits it as part of a fix, never automatically (2026-12-20).
- Every input that crosses a process or a thread is recorded where it is read (2026-12-20).
- Core and the guardian may read a ring's frames where that simplifies the design, parsed strictly and typed at that boundary (2026-12-20).
- The panicking input is saved beside the dump, though it may hold user text (2026-12-15), and written at dump time (2026-12-20).
- The ring's lock-free reads (a seqlock) and the panic slots are the one named exception to CLAUDE.md's "no hand-written concurrency" (2026-12-20).
- `DumpRecorder`'s dumps are written on the one dump thread in Core's process, as an ended child's are (2026-12-21).
- `DumpRecorder`'s reply names the dump's folder, or the recording's folder in a recorded run; the reply's shape is unchanged (control protocol, 2026-12-20).
- Recording from a running Verbatim is built later in the skeleton's "Recording and replay", on these checkpoints (2026-12-20).

Claude's (2026-12-20), recorded in their homes when built:

- a worker's caught panic writes no dump: its input waits in a panic slot for the next dump, since a dump per worker panic would copy every process's 64 MiB ring for each of an unlimited number of panics;
- one ring per process, and none for the guardian;
- a dump at every defect end and at the end of a hung child Core made; the guardian's at every Core end with a `.dmp` or with an exit other than `Ended(Stopped)` or `Ended(StartFailed)`, asked or not, and never at a replacement;
- the parent, not the dying process, copies after a death;
- 8 panic slots of 64 KiB each;
- checkpoints written in recorded runs too, decided by the live shell;
- each thread with a part starting at its part, every other at the process's start point;
- the hook's records kept in its in-memory ring, with no key region;
- Core's state as one root through a `saved` module, with no hand-written saved copy;
- the readers' call caches saved in each worker's part (2026-12-21); the listener's probes saved with its root;
- the listener's desktop hooks held in its root's part, the `Registrar`'s in the registration part;
- a key's `take` line holding its whole `HookedKey`, so Core's keys after any checkpoint need no hook state;
- the harness's waiters' replies and `Timers`' sender restored through `saved`; the limiter's shared `Rc<Heard>` replaced by counters; `Cx::watch` test-only;
- the `Quiet` token's closure-owner check kept at run time, by one exhaustive match, rather than splitting `Out`;
- the ring, tracing and dumps landed before the state refactor;
- a debug-only `VERBATIM_TEST_RING_BYTES`;
- each dump writer prunes its own kinds to `KEPT`.

## Limits

- A process with no whole checkpoint in its window, after a flood with no quiet turn for half a ring, does not replay from the dump.
- A dump replayed from a checkpoint after Verbatim's start does not re-check the hook's decisions; replays from Verbatim's start do.
- The hook's records after Core's last take are lost on a native crash, a fast fail, a hang or a panic on another of Core's threads, in traced and recorded runs alike ([the recording](../../books/dev/src/explanation/design/recording.md), "Limits", item 11). Core's replay up to its death is whole, since every key it took was drained before the take.
- At Core's death the guardian copies Core's section only, so the readers' windows are lost; Core's replay takes each reader's messages from their recorded content.
- A reader whose ring wrapped and whose window holds no whole checkpoint is not run, which the replay lists as a miss; Core takes its messages from their recorded content, with no departure.
- Core's failed writes to a child are not in the log, and the replay does not need them: Core writes the `send` line of every message it means to send, its pipe broken or not, and learns of a child's end only from its pipe's.
- An ended child whose dump is being written when Core dies, or still at Core's exit bound, loses its window.
- A panic while another thread holds the recorder's lock writes no `panic` line and fills no panic slot ([the recording](../../books/dev/src/explanation/design/recording.md), "Limits", item 10).
- A dump holds at most the newest 8 panicking inputs per process, each at most 64 KiB.
- A blob longer than the ring stops the process's recording.
