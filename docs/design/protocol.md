# The protocol between Core and its children, under option C: design

Status: approved, with the guardian letting a dead Core's children shut down cleanly before it ends the job; every program named by its run, change 19; partly built, as the roadmap's protocol item (`docs/roadmap/skeleton.md`) records.

One design for one build. It maps the old protocol between Core, the supervisor, the outposts and the listener onto the rewrite's, under Dickson's process layout of 2026-12-07, closes every gap and makes the reductions.

Terms used below:

- Old protocol: legacy:old/verbatim-model-old/src/protocol/mod.rs, `request.rs`, `tell.rs`, the launch lines in `crates/verbatim-process/src/arguments.rs`, the environment the old processes read, and the old supervisor's in-process interface (`OutpostMessage`, legacy:old/verbatim-supervisor/src/lib.rs).
- Rewrite protocol: `crates/verbatim-protocol/src/peer/` and the rewrite's binaries (`crates/verbatim-reader-windows/src/bin/outpost.rs`, `listener.rs`).
- Pair: two processes that exchange messages, Core with the listener, Core with an outpost, Core with an extension host.
- Typestate: a value whose type is its state, so that only the messages valid in that state can be written through it, and a change of state consumes the old value.
- Launcher: the code in Core's process that creates a child's pipes and job and starts it.
- Inline check: a local Windows call the shell makes while applying an effect, whose result is stepped as the next input, as the hang refusal is (books/dev/src/reference/adr/0007-the-rewrite.md, "How a feature's control flow is written", rule 5).
- Registration thread: a reader's one thread that adds and removes every UI Automation event handler and releases what a thread that must stay responsive dropped: `verbatim_uia`'s registering thread (`verbatim-uia-registrations`), which runs the reader's registrations (`crates/verbatim-live/src/reader/events.rs`, `Registering`) as its work.

Rulings applied:

- The process layout: no supervisor process, Core's shell launches, holds and ends its children; the control plane's outpost status read from Core's records with no copy; a stated priority for the thread reading the children's pipes; the speech reducer on its own thread in Core's process, with its own audio thread; synthesizers are extensions in hosts Core launches; the GUI stays in Core with posted messages of plain serializable types; the listener is the one watcher of programs and windows.
- The protocol walkthrough: the outpost's states as types; the listener always listening; `deadline: Option<Time>`; exit codes as the one end report; no step request invalid from the request alone; a round-trip test.
- Earlier the same day: `Assign` is ported; the launcher keeps the ignored processes and reads the foreground's integrity level; the listener's `--generation` is dropped; File Explorer's reused-runtime-id remainder is dropped.
- A refused "still there" check is answered `Failed`, not as gone, since a refusal is no fact about the application (Claude, 2026-12-07).

## 1. The old protocol, item by item

Each row says what the item becomes.

### Core to a reader

| Old item | Becomes |
|---|---|
| `Ping { sent_at_us }` | a `Ping` ask, answered with `Vitals { abandoned }`, which reports no stall ([containment](containment.md), section 5.1); the first answered is the child's readiness (change 2) |
| `NodesHeld`, `ElementsHeld { generation, .. }` | `HeldView { handled, ids }` on every request and cancel and alone as a `HeldView` message; `generation` dropped, since a pipe names its generation |
| `IdleQuery { round }` | a `Barrier` ask |
| `Shutdown` | nothing: Core closes the pipe, and the reader exits with `PipeClosed` (change 6) |
| `Assign { target_pid }` | `ToUnassignedOutpost::Assign(Assignment)` (change 2) |
| `Request(Box<Ask>)` | `Ask { number, deadline, held, ask }` of the pair's asks (change 3) |
| `Cancel { number, reason }` | `Cancel { cancelled, held }`, reasons `ForegroundStop` and `Withdrawn` |
| `WindowDestroyed(WindowHandle)` | nothing: the listener's `Destroy` event (change 8) |
| `ApplicationExited { pid }` (to the listener) | `ToListener::Exited(ProcessRun)`, written as Core's shell tells a run's exit; no `ExitHandled` answers it, since the run key, not a handle held until the answer, keeps a reused id from meeting the old run's record |

### A reader to Core

| Old item | Becomes |
|---|---|
| outpost and listener `Ready` | the answer to the child's first `Ping` (change 2) |
| `Pong { parked_count, .. }` | `Vitals.abandoned` |
| `Fault { detail }` | the child's exit code (change 6) and its standard error log |
| `TargetExited` | Core ends the outpost at its shell's `ProgramExited` (change 8); an outpost whose program is gone at `Assign` ends `ProgramGone` (change 6) |
| `SpareReady` | an unassigned outpost's child moving to `Up` (change 2) |
| `IdleAnswer` | the `Barrier` ask's answer |
| `Tell(Box<tell::Event>)` | `FromListener::Event` or `FromOutpost::Event` (change 3) |
| `Answer(request::Answer)` | `Answer { number, outcome }`; old `probes` became `Ancestry.probes` and `Checked.probe`; old `began_us` and `ended_us` are planned by the terminals' design |
| `Hung(tell::Hung)` | an event of `EventKind::HungWindow` |
| listener `Foreground { .., integrity }` | a `Foreground` or `ShellForeground` event; `integrity` read by the launcher (change 5) |
| listener `ExitHandled`, `Destroyed` | nothing; a `Destroy` event |

### Types beside the messages

| Old item | Becomes |
|---|---|
| `RequestNumber(u64)` | `RequestNumber(NonZeroU64)` |
| `Outcome { Result, Refused, NotThere, NotResponding, Ended }` | the same five (ADR 0003), with no reason in `Refused` (Core reads none, `ending` in `reducer/launches.rs`) or `Ended` |
| `Refusal { NotFocused, ReadThroughUia, ReadThroughMsaa, Unsupported, Malformed }` | removed |
| old `batch::Op` (21 kinds) | the rewrite's step list, narrowed (change 7) |
| `tell::Event.trace_id`, `EventTiming`, `hop_us`, `protocol::Urgent` | `trace: TraceId` on every tell, which the reader that heard the event began, and on every `Ask` and `Ping`, the asking job's (`books/dev/src/reference/adr/0011-logging-and-latency.md`, "Decisions"); pipes are first in, first out |
| `tell::Event.application` | `FromListener::Process { pid, running }` |
| `tell::EventObject` | `Told { Element, Msaa, Followed, Node }` |
| `UiaSnapshotFact`, `DumpedTree` | the event's cached values and kept token; the control plane's `DumpTree` |

### The old supervisor's interface, its handles, timers and status

Every item is mapped in the process layout study, section 11 (`process-layout.md`, beside this file); none is lost. Its two gaps are closed here: the control plane's outpost status (change 9) and the priority of the thread that reads the children's pipes (change 1).

### Launch lines and environment

| Old item | Becomes |
|---|---|
| reader `--pipe-in`, `--pipe-out` | kept |
| outpost `--target-pid`, `--spare <launch>` | removed: every outpost starts unassigned (change 2); the launcher names the log |
| outpost `--classic-uia` | kept: the outpost chooses its workers' platform from it at start (`bin/outpost.rs` 91 to 112); Core gives it at every outpost's launch |
| outpost `--attach` | nothing: deleted with the old crate |
| listener `--listener`, `--generation` | removed: each binary has one role; the generation is dropped (ruling) |
| listener `--ignore-pids` | kept, the one carrier of the list to the listener (change 5) |
| `VERBATIM_IGNORE_PIDS` | read by Core's shell at start (change 5) |
| nothing: the readers' recording | added by the recording's writers, waiting for Dickson (`books/dev/src/explanation/design/recording.md`, "Enabling a recording", decision 8): `--recording-folder <path>` on the listener's and each outpost's line in a recording generation; every argument quoted by Windows' command-line rules, and the line read with `args_os` |
| `VERBATIM_CLOCK_OFFSET_US` | kept: the guardian's first act is `clock::hand_on` |
| each child's trace ring section | created by the launcher (change 1) |
| the guardian's `old_outposts_gone`, `old_listener_gone` | removed: the guardian ends a dead Core's generation before it starts a new Core (change 18) |
| the supervisor's and the speech process's launch inputs | nothing: neither process exists |

Out of scope: `VERBATIM_TEST_AUDIO`, `VERBATIM_RECORD_AUDIO` (read by the speech reducer), `VERBATIM_READY_EVENT`.

## 2. The missing items

1. A launcher: nothing in the rewrite design creates a child's pipes and job, starts it, waits out the old generation, ends it at its limit or keeps unassigned outposts ready.
2. A readiness signal: `Item::Ready` has no producer.
3. An unassigned outpost's program (`Assign`).
4. The integrity level's carrier and record in Core.
5. Readiness waiting for two unassigned outposts (ADR 0001, "Spare outposts"), and Verbatim's own outpost run at once.
6. The control plane's outpost status, read by `verbatim-inspect` and the end-to-end scenarios (`verbatim-e2e/src/scenarios/mod.rs` 243 to 258).
7. The priority of the thread that reads the children's pipes.
8. How Core learns why a child ended.

## 3. The design

### Change 1: Core's shell launches, holds and ends its children

Effects and inputs of Core's shell, which are not Core's protocol.

- Effects: `Launch(LaunchTicket, ChildKind)` with `ChildKind { Listener, Outpost }`, the ticket made only by the reducer for a generation it has just minted; `Open(generation, ProcessRun)`; `ClosePipe(Open)`, which takes the child's open pipe and also waits for the child's exit; `EndChild(generation)`.
- Inputs: `Launched(Open, Pid)`, the launch's ticket become its open pipe, `LaunchFailed(LaunchTicket)`, the ticket given back, so each launch is answered once, `Opened(generation, ProcessRun, Integrity)` with `Integrity { Level(u32), Unreadable }`, `Unopened(generation, Unopened { Ignored, Gone, Refused, Failed })`, `Exited(generation, ChildEnd)` (change 6).
- `Launch` runs on a short-lived thread per launch, so a launch stuck in `CreateProcess` holds no other: it creates the child's pipe pair just before the call, its job (no kill-on-close, nested in the generation job, books/dev/src/reference/adr/0010-the-guardian.md), its trace ring section and its standard error log file, starts it with `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` and `PROC_THREAD_ATTRIBUTE_JOB_LIST`, giving an outpost `--classic-uia` from `uia.remote_operations` and the listener `--ignore-pids`, and posts `Launched` (with the resources) or `LaunchFailed`. Core's shell thread is the one writer of the resource table, keyed by asker (Core's reducer or the speech reducer) and number: it inserts a launch's resources as it takes the completion, associating Core's pipe ends with Core's completion port, and releases them on one path, at `Exited` or `LaunchFailed`.
- `Open` is an inline check of a `ProcessRun` (change 19): the shell opens the process by id with `PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE`, reads its creation time, compares it with the key's, checks it has not exited (a wait of zero on the handle, since an exited process whose handles are still open opens and keeps its creation time), reads its token's integrity level, closes it, and steps `Opened` with the key read; an unreadable token gives `Integrity::Unreadable` (`docs/porting/state.md` 188), never `Unopened`. A process gone, unopenable, of another creation time, or ignored (change 5) steps `Unopened`.
- `ClosePipe` closes Core's ends and sets a wait on the child's process handle on Windows' thread pool (change 17), whose callback posts the exit to the shell's completion port; the shell thread then reads the exit code with `GetExitCodeProcess` on the handle it holds and steps `Exited`. The wait starts only here, so `Exited` is never stepped before the pipe's end of a live link. A wait that cannot start is ended by `EndChild` and stepped as `Exited(EndedByCore)`.
- `EndChild` is `TerminateJobObject` with the code `ENDED_BY_CORE`.
- Core's thread is a thread of its own at `ThreadPriority::Highest`, which runs each step and then applies its effects in order, writing the children's pipes itself; the process's main thread is kept for the GUI and the tray, whose modal loops would otherwise stall Core.
- The shell I/O thread reads every child's pipe at `ThreadPriority::Highest`, as the old relay did (`RELAY_PRIORITY`, `verbatim-supervisor/src/owner.rs` 388). Reason: the scheduling rule for threads that only move messages as an event crosses processes (`verbatim-process/src/scheduling.rs`, measured 2026-10-13: that stage's maximum from about 4 ms to under half a millisecond, with no measurable change in processor time or wake-ups).
- The guardian's `io_beat` goes, and the I/O thread carries no busy stamp, since its turn waits on nothing ([containment](containment.md), section 6). Reason for dropping the beat: no peer is always up to keep it (the listener is down while it restarts, and while Core waits behind its `Ending` child); the guardian's 6 idle wakes a minute go.

Core's reducer holds its children in two maps, so that one address has at most one child by construction: `children: BTreeMap<Address, Child>` for the listener and each program's outpost (`Address { Listener, Outpost(ProcessRun) }`, keyed by the program's run, change 19), and `pool: BTreeMap<PeerGeneration, Child>` for the unassigned outposts. An unassigned outpost taken moves from `pool` to its program's entry. `Child { generation: PeerGeneration, state: ChildState }`: the generation is held in every state, and `Exited(generation)`, `Launched` and `LaunchFailed` act only on the child of that generation. Each child's facts are its typestate (change 2):

| State | Holds | Entered | Left |
|---|---|---|---|
| `Starting { requests, deadline, launch }` | `launch: Opening | Pending(ChildFacts) | Launched { child: Pid, probe: RequestNumber, facts: ChildFacts }`; `deadline` armed as it is entered | `run_peer` with no child of its address: an outpost for a program emits `Open` and is `Opening` until its `Opened`, the shell's next input; the listener or an unassigned outpost emits `Launch` and is `Pending` | the `probe`'s answer: `Up`; the deadline, `LaunchFailed` or the pipe's end: ended before ready; `Unopened`: the `Gone` path (change 8), no failure counted and no re-run |
| `Up { link, child, facts }` | the link's record (`Generation` in `links.rs`, as today), the child's `Pid` and its `ChildFacts` | the first `Ping` answered, or an unassigned outpost taken | the pipe's end, the liveness judge, `Gone`, Core's shutdown |
| `Ending { deadline }` | the shutdown limit | from `Up` or `Starting { Launched }`, emitting `ClosePipe` | `Exited`: dropped, and the address's half of the peer's end queued; at `deadline`, `EndChild` and a second deadline, the guardian's 2-second bound (change 18), at which it is dropped with a defect log and the address's half queued as if exited, since its process runs no thread; its resources stay in the shell's table until the late `Exited`, which finds no child of its generation and releases them |

- No replacement is owed and none waits. A peer's end has two halves, queued at two times:
  - the generation's half at the pipe's end, as today: its requests answered `ReaderEnded`, its link closed, so a `Reader::Run` of the generation is answered `NotThere` (`Shared::run_of` in `reducer/requests.rs`), and the focus detached (`focus.ended`, `peers.rs` 44; pinned by `tests/review.rs` 117 to 126 and `tests/front.rs` 368 to 377, run before and after);
  - the address's half at the child's `Exited` or its second deadline: the failure counted and the backoff started (`peers.rs` 48, 57 to 60), so the re-run, whose first wait is zero (`Serving::failed` in `links/serving.rs`) and whose wait runs from the child's `Exited`, finds the address empty. The failure is counted at the pipe's end's time, carried in the half, so time spent `Ending` is not time the reader stayed up (`Serving::failed` in `links/serving.rs`).
  No request waits for an ending outpost, and no state holds one: the owner of an address's child is the reducer's `children` map, and while that child is `Ending` a request for the address is answered `ReaderEnded` at once by the reducer, as today (`Shared::run_of` in `reducer/requests.rs`), and the job goes on as after any ended reader. The address's re-run starts at the child's `Exited`, and the next request is served by it. A request about a new run of a reused id never meets the old run's ending outpost, since the two runs are two addresses. A request for an address whose child is `Ending` is answered `ReaderEnded` without writing `Serving`, so a run whose `Serving` the `Gone` path dropped is not served again behind its ending outpost. The pool's rule counts its `Ending` children with its `Starting` and `Up` ones, so a crashed pool child is replaced after its exit, once per backoff period. Reason: the owed `Replacement` existed only because the re-run could come before the old child's exit, and a new program of a reused id shared its old program's address; with the end queued at the exit and the address keyed by the run, neither happens, so its three rules go. The cost: a re-run waits for the old child's exit, a few milliseconds after its pipe closes, and at most the shutdown limit and the 2-second bound for a child stuck in a call.
- A detached focus is attached again silently when its program's new outpost is up (Claude, 2026-12-07). A focus becomes `Detached` when its node's outpost ends, and a commit whose read of the program's focus was answered `ReaderEnded`, because the outpost ended while it read, is committed `Detached` (Claude, 2026-12-08), so that the next outpost finds it. Without this job only a new commit would leave `Now::Detached`, and the focus job's repeat test drops a focus event for the same element (`gain_element` and `gain_object` in `focus.rs`), so with no reattachment a user who stays in one field has no caret, review or say-all after an outpost's end. No existing re-check fits, so the focus module gains one job, `reattach(run)`, built from the focus job's own read: the reducer queues it at every outpost child's `Up`. At its turn it reads `core.focus`; if the focus is `Detached` and its window is served by `run` (`AncestryEntry.window.process`, `AncestryEntry` in `focus/record/ancestry.rs`, a `ProcessKey` under change 19), it asks the new outpost the program's focus alone (`focus_of`, as `gain_element` asks it, `focus.rs`), with no walk, acceptance, repeat test or pump. After the answer it reads the focus again: if it is still `Detached` under the same `Generation<Focus>` and the element read `is` the detached focus's identity, the focus becomes `Live` under a newly minted generation, so no job holding the old run's node across a wait can write a review range or keep a late result into it (`keep` and `review_to` judge the generation); its node is watched, its ancestors stay `Kept::Unkept`, and the next commit's walk meets the ancestry as it meets a detached one today; nothing is spoken, announced or told to the profiles, since the job does not call the commit. The review position starts `Unset` and the late results empty, as after today's detach. It relies on `focus.ended` staying a job run in turn, as today, so that an end of the new outpost queued after it detaches again. Cost: one ask of the new outpost, only when the focus is detached on that run; a focus event queued behind it waits for that one ask. Otherwise nothing changes: a new focus is told by the listener and committed by its own job. It adds no state and no second writer: the job writes the focus in turn, as every focus job does. Speech is unchanged, so no parity entry differs.
- So a child of an address waiting for an ending predecessor, and two live children for one address, cannot be written; the pool, which keeps two, is a map of its own. The outposts of two runs of one id are two addresses, which can both be live while the old run's outpost ends; they talk to two applications, not one.
- Frames of an `Ending` child, read before `ClosePipe` but stepped after it, are dropped unparsed: its requests are answered and nothing it tells is judged.
- No other path waits: the old `Held` state's causes, an old generation's children and a child of the address `Ending`, go with the guardian's change (change 18) and the end queued at the exit, and an outpost's inline `Open` is `Starting { Opening }`, so no waiting state remains; checked by grep of this design for every entry it named, and the rewrite's Core has no such state today (`links.rs`, `State { Starting, Up }`).
- An answer whose number is a `Starting` child's `probe` moves it to `Up`; any other answer to a `Starting` child is malformed. Every other message of the pair is stepped as at `Up` and counted in `handled`: the listener's `Process` and `Destroy` can come before its first `Ping` answer. `serving(peer)` skips an `Ending` child.
- A launch whose child is gone: `Launched` for a generation with no child emits `ClosePipe` and `EndChild`, whose `Exited` releases its resources; `LaunchFailed` releases them. A `Starting { Pending }` child whose deadline passes is dropped as ended before ready; the late process is never written to, so it reads nothing.
- `Peer` is `Listener | Outpost(ProcessRun) | UnassignedOutpost`.

### Change 2: the outpost's states as types, and readiness

A child's facts are its typestate, in `Starting` and `Up`:

```rust
enum ChildFacts {
    Listener,                         // the listener, which has one state and so no state value
    Unassigned(UnassignedOutpost),    // an outpost with no program
    Assigned(AssignedOutpost),        // an outpost Core writes `Assign` to at `Launched`, or has written it to
}
```

- The generation keys the table, the address holds the program's pid, and `Up` holds the child's own pid, so the typestates hold none of them; each method that writes takes the generation. `UnassignedOutpost {}` has `ping(&mut self, deadline) -> Effect`, `assign(self, Assignment) -> (AssignedOutpost, Effect)` and `close(self) -> Effect`.
- `AssignedOutpost {}` has `ask`, `cancel`, `held_view` and `close(self)`; its program's run is its address. Each writes only its own state's message type (change 3); `close` consumes either. The listener has no typestate: Core writes `ToListener` to it whenever it has a pipe, in `Starting { Launched }` and `Up`, since it is always listening (change 4).
- Two facts, as the principles ask for a fact both committed and in flight: from `Launched` on, Core's `Assigned` means `Assign` written (in `Starting { Pending }` it is the assignment owed, written first at `Launched`), the fact Core judges; the outpost's own `Assigned` means it took it, a fact in its process that Core never reads. Core needs no answer: pipes are first in, first out, so the outpost takes `Assign` before any request, and an outpost that cannot take it exits with a deliberate code (change 6).
- The outpost decodes by its own state: unassigned, `ToUnassignedOutpost { Assign(Assignment), Ping { number, deadline, handled }, Handled(Handled) }`, where `handled` is how far Core has handled its messages, so its `Ping` answers keep within the outbox's window of 64 (`position.rs` 16, `outbox.rs` 113); it holds no ids, so it is told no ids; assigned, `ToAssignedOutpost { Ask, Cancel, HeldView }`. A request before `Assign`, a `Barrier` while unassigned, or a second `Assign` fails to decode, and the outpost exits `Malformed`. `Assignment { program: ProcessRun }`; the outpost opens its program once at `Assign`, checks its creation time and that it runs (change 6, `ProgramGone`), holds the handle for its life, and reads its name; while a handle is open Windows gives the process's id to no other process ("When does a process ID become available for reuse?", The Old New Thing, 2011-01-07), so every window whose owner is that id is its program's run.
- Readiness is the answer to the child's first `Ping`, written once Core has stepped `Launched`, with the child's start deadline as its deadline. The reader answers once its root runs and its hooks are installed (`shell.rs` 225 to 240), without waiting for its start registrations, which a hung application can hold; the listener's registration `Barrier` waits for them instead. The ruling stands as behaviour: "A process that is not ready a due time (`HANDLING_DEADLINE`) after its `Started` is ended, and run again", `Started` read as the `Launch` effect.
- An outpost child for a program entering `Starting { Opening }` emits `Open(generation, run)`, the run its address names. A job's request names its program by the key its input carried (change 19): an event's (`machinery/thing.rs` 94) or a window's serving process (`thing.rs` 51), never a pid looked up later; a request about an `Unopenable` program is answered `NotThere` unsent, since no outpost can be opened for it. At `Opened(run, level)`:
  - first, the level goes to the program's record in `Peers` (change 5);
  - with an unassigned outpost `Up`, the oldest is taken in one transition: its child's peer becomes `Outpost(run)`, `assign` consumes its `UnassignedOutpost` and Core writes `Assign` and then the waiting requests; the program's `Opening` child is dropped unlaunched;
  - with none, the child moves to `Starting { launch: Pending(Assigned) }` with `Launch(generation, Outpost)`; at `Launched` Core writes `Assign` and then the first `Ping`;
  - `Unopened` is the `Gone` path (change 8).
- Unassigned outposts: one rule, run at the end of every step, launches one while fewer than two children of `pool` are `Starting`, `Up` or `Ending`, `Peers.pool: Serving` is `Served`, and Verbatim's own outpost is `Up` (books/dev/src/reference/adr/0007-the-rewrite.md's start). One that ends before it is taken moves `Peers.pool` to `WaitingOut` with the doubling backoff; the rule refills at its due. One taken leaves the pool at once, and the rule replaces it in the same step. They are probed by ordinary liveness.
- Verbatim's own outpost is run at start beside the listener (`verbatim-app/src/main.rs` 328 to 336, "a cold outpost races a real keypress sent right after Verbatim's menu opens").
- Readiness (books/dev/src/reference/adr/0007-the-rewrite.md, "Where state lives") is five facts: the keyboard hook installed, the listener's registration `Barrier` answered `Idle` (change 4), the first focus committed, Verbatim's own outpost `Up`, two unassigned outposts `Up`. Since links move out of turn, it is checked at the end of every step from all of them, as `tell_stack` is (`Shared::write` in `reducer/calls.rs` and `Shared::tell_stack` in `reducer.rs`), and announced once. The harness's idle report counts Core's `Starting` and `Ending` children.

### Change 3: one message set per pair and per state

No new kind of request: `Ping`, `Barrier` and `Follow` were steps and become asks of their own, so the rules that they stand alone in their batch are types.

```rust
struct Ask<A> { number: RequestNumber, deadline: Option<Time>, held: HeldView, ask: A }
struct Answer<R> { number: RequestNumber, outcome: Outcome<R> }
enum Outcome<R> { Result(R), Refused, NotThere, NotResponding, Ended }

enum ToListener { Ask(Ask<ListenerAsk>), Cancel(Cancel), HeldView(HeldView) }
enum ListenerAsk { Steps(Batch<ListenerStep>), Ping, Barrier }
enum ListenerResult { Steps(Results<ListenerDone>), Pong(Vitals), Idle }
enum FromListener {
    Answer(Answer<ListenerResult>),
    Event(ListenerTell),
    Process(ProcessKey),              // a program, before the first message naming it; its name travels in `Program` (change 19)
}

enum ToUnassignedOutpost { Assign(Assignment), Ping { number: RequestNumber, deadline: Option<Time>, handled: Handled }, Handled(Handled) }
enum ToAssignedOutpost { Ask(Ask<OutpostAsk>), Cancel(Cancel), HeldView(HeldView) }
enum OutpostAsk { Steps(Addressed<Batch>), Follow(Addressed<Follow>), Ping, Barrier }
enum OutpostResult { Steps(Results<OutpostDone>), Pong(Vitals), Idle }
enum FromOutpost { Answer(Answer<OutpostResult>), Event { follow: RequestNumber, tell: Box<Tell> } }
struct Follow { node: ReaderRef<UiaNode>, group: FollowGroup, extra: Option<ReaderRef<UiaNode>> }
```

- An outpost writes `FromOutpost` in both its states, so a `Ping`'s answer written while unassigned and read after Core wrote `Assign` decodes in Core's `Assigned` state too.
- A follow is a standing ask: its events are `FromOutpost::Event` naming it, and its one `Answer` is its ending (`Ended`, `NotThere`, `Refused`). Items, `Part`, `ItemSeq` and the reducer's `Carrier` go.
- The step list is declared once (`steps!`, `peer/batch.rs`), and the listener and an outpost both take every step (`ListenerBatch`).
- Core keeps one `Plan`; its send turns a batch into the pair's type by the child's typestate, the one place, and a batch with a step the peer does not take is answered `Refused` unsent, as the reader answers it today (`listener-logic-rewrite/src/lib.rs` 228 to 233, `outpost-logic-rewrite/src/lib.rs` 124 to 137).
- Removed from the wire: `ToPeer`, `Asked`, `Role`, `Item` (its `Started` and `Ready` by change 2, `Mark` and `Ended` by change 11), `Part` and `ItemSeq` (no reader in Core, `Shared::answered` in `reducer.rs`), `Refusal` (Core reads no reason, `ending` in `reducer/launches.rs`), `EndReason` and `AbortedBy` (a reader ends only a follow, whose answer is its end; `PeerEnded` and `ProcessExited` were the supervisor's and `Aborted` only a retired simulator's fault; Core keeps its `Halt`s), `Followed`, `Bound`, `Filters.ignored`.
- Core and an extension host (extensions phase): `ToHost { Ask(Ask<HostAsk>), Cancel, HeldView }` and `FromHost { Answer, Effect, Wants }` after the same rule (books/dev/src/reference/adr/0007-the-rewrite.md), with an unassigned state if a host is launched before its extension is known; the synthesizer host's pipe, the speech reducer's, is typed by that phase.

### Change 4: the listener is always listening

The listener has no first request and no desktop follow. It is always listening, from its start to its end, so it has one state and no state value.

- At start, before its reducer answers anything, it installs its WinEvent hooks and registers its desktop UI Automation handlers, as the desktop follow's opening did (`events.rs` 313 to 316, `Registering::Desktop`). It waits on no process.
- Always told: `Process` before the first message naming a process, and `Destroy` events.
- Core's shell watches only the programs Core holds records for (`docs/design/typed-protocol.md`, section 7.3). Core's `Effect::Watch(NonEmpty<ProcessRun>)` is written in turn, from Core's program records (change 19), by the `Started` job that makes a program's record; on a cold start Core's own process is the first. The shell opens each run by id and compares its creation time: a running run's exit is posted to Core's inbox as `Item::ProgramExited(run)` by a thread-pool wait, and the run's handle is closed only after Core has stepped it, so the id cannot be given to another process while Core judges it; one already gone, or whose id names a later process, is posted at once; one the shell is refused or fails to open is logged and not watched. A second watch of a run already watched does nothing. The shell lives as long as Core, so a listener's restart changes no watch.
- The listener's record of an id changes only to a run created later, on every path, and the listener tells no exit (Claude, 2026-12-07). A read on the event path is older than the record it is judged against, since callbacks read on their own threads and post to the main thread (`NotHeard` and `not_heard` in `event.rs`): an event whose read names a run older than the record's is dropped, since that run has exited; an event whose read failed (`Unopenable`) while the record holds an opened run of its id is named by that run, which a failed read cannot show to have exited; a read of a later run replaces the record, whose run's exit Core's shell tells. `know` keeps its `newer` guard of `know_programs` (`listener-logic-rewrite/src/lib.rs` 402 to 423) on every path.
- Core drops a run's record only at its `ProgramExited`, which carries the `ProcessRun`. A `Process` of a new run of an id Core holds a record for does nothing to the old record: the two are different keys, and the old run's exit is told by the shell's watch. The one exception is an `Unopenable` record, whose exit is never told: a `Process` of an opened run of its id ends it, as its `ProgramExited` would, since the id can name only one process at once.
- What Core holds before the listener's first `Ping` answer on a cold start: one program, its own. Core records its own process as a program at its start, like any other, read from itself as Windows names it, since Verbatim's own outpost starts at Verbatim's start (`verbatim-app/src/main.rs` 328 to 336); every other program is recorded at the listener's `Process` (`Shared::item` in `reducer.rs`), the foreground's included, and unassigned outposts have none.
- Verbatim's own outpost is no special case beyond starting at Verbatim's start: its program is recorded and watched like any other. Its watch can never fire while Core lives, and costs Core's shell one handle.
- Every other event is told as `FromListener::Event` if its kind is among the kinds Core's drain reads, a fixed list in the listener (`TOLD`, `verbatim-listener-logic-rewrite`).
- A `Barrier` is answered `Idle` once the start registrations are made, as for any other work left. Core asks one at the listener's `Up`; one unanswered `Idle` at its deadline ends the listener. Readiness waits for its answer.
- The listener's record of a process (`ListenedApp`, which routes its events to its workers) is made at its `Process` and kept until Core's `Exited` of its run, a later run of its id replacing it, or the listener's end. Core writes `Exited(run)` as it steps the run's `ProgramExited`, whenever the listener's pipe is open; the listener forgets the record only if it is that run, answering each request at its reading worker `NotThere` once and closing both workers, whose queued checks run and are dropped untold. An unopenable record's exit is never told, so it ends only at a read of an opened run of its id. `Followed::Desktop.known` goes.
- A start registration that fails ends the listener with `StartFailed` (change 6), and Core runs it again.

What the desktop follow did, and what does it now:

| The desktop follow did | Now |
|---|---|
| registered the desktop handlers at its opening (`listener-logic-rewrite/src/lib.rs` 293 to 305) | the listener's start |
| carried `filters`, applied in the step that answered the change | the listener's fixed list of the kinds Core reads |
| carried `known`, so a new listener told which of Core's programs had exited, and waited on those still running | Core's shell's watch of every program Core holds, which a listener's restart does not touch |
| its items: events, `Process`, `ProcessExited` | plain `FromListener` messages, `Event` and `Process`; exits come from Core's shell |
| its `Final` when the registration failed or ended: Core ended the listener (`reducer.rs`, `watch_failed`) | the listener's exit with `StartFailed`; a registration `Barrier` not answered `Idle` by its deadline ends it, as an unanswered follow's opening did (`watch_failed`) |
| its number tagged the window facts an `Application` keeps, dropped at the listener's end (books/dev/src/reference/adr/0007-the-rewrite.md, "How a feature's control flow is written") | the listener's generation |
| `Cancel` of it ended its events (`unfollow`) | Core's `close`: the listener ends with its pipe |
| no event before Core opened it | none before the start registrations are made, which the registration `Barrier`'s answer follows |
| the reducer's `Carrier::Desktop` check that an item came under the desktop follow | the message's type |
| readiness's fact "the desktop follow registered" | the registration `Barrier` answered `Idle` |

### Change 5: the integrity level, the ignored processes and the program's key, read by Core's shell

- The integrity level: read by `Open` and held once, in the program's record in `Peers`, written at each `Opened` and dropped with the record when the program is gone, so it outlives its outpost's end and run again: Windows drops a key Core sends by the program's level, not by whether its outpost is up, and a view that stopped holding as an outpost ended let keys typed next pass a key held there (Claude, 2026-12-18). The hook view's integrity part is derived at the end of every step from the foreground object and the record of the program serving its window (for a console, its host), against Core's own level, read once at Core's start (`Reducer::hook_view`). With no level, nothing is held. The commit's foreground steps ask their read of the program serving the window in front, which opens its outpost before the foreground object is written. The foreground object takes the place of the planned `Foreground { window, owner, kind }` and its `InFront` (`docs/porting/state.md`, "Core: records outside `Application`").
- The ignored processes: Core's shell reads `VERBATIM_IGNORE_PIDS` at start and holds each (`IgnoredProcesses::hold`), gives the ids to every listener on `--ignore-pids`, and steps `Unopened` for one at `Open`. The listener drops their events and `Process` messages, and any event whose `AcceptanceFacts.root.process` is ignored (`verbatim-core/src/focus/execute.rs` 393 to 396). Core's reducer never holds the list.
- The program's key: `Assignment.program`, checked by `Open`. Children and a program's record in `Peers` are keyed by the `ProcessRun` (change 19).

### Change 6: exit codes as the one end report

No message on the wire. One enum in `verbatim-model`, every deliberate end of a reader with a fixed code:

```rust
enum ReaderEnd {
    PipeClosed,   // 0: Core closed its pipe; the clean shutdown ran
    PipeBroke,    // a read on Core's pipe failed, or a write to it failed other than at Core's close
    Malformed,    // a frame of Core's did not decode in the reader's state
    StartFailed,  // its hooks, start registrations, shell or a worker could not start
    Panicked,     // a thread of its own panicked (today's `PANIC_EXIT`, 4)
    Defect,       // it found a defect in itself (today's `DEFECT_EXIT`)
    ProgramGone,  // an outpost's program, opened at `Assign`, had another creation time or had exited
}
```

- A worker that cannot join UI Automation posts that as its first completion, and the shell ends the reader with `StartFailed`. Its panic and its `clippy::panic` exemption (`verbatim-reader-windows/src/worker.rs` 77 to 94) go.
- Core's shell thread reads the code once the thread-pool wait posts the exit, and parses it once: `ChildEnd { Deliberate(ReaderEnd), EndedByCore, Crashed(u32), Unknown(u32), Unread }`, where `EndedByCore` is `TerminateJobObject`'s `ENDED_BY_CORE`, `Crashed` an exception code (the native exception handler's, containment 1.2), `Unknown` any other, and `Unread` an exit whose code could not be read, which the shell steps as `Exited` and logs as a defect (Claude, 2026-12-08).
- Core uses it at `Exited`: it is logged with the generation's end; `Malformed` is also a defect log of Core's, since Core wrote it. The backoff is decided at the child's `Exited`, in turn, by the address's half of the peer's end (change 1): every end but a program's exit backs off. A program's exit is Core's shell's `ProgramExited`, or an outpost's `ProgramGone`, and either takes the run's `Gone` path for its `Serving`, with no failure counted, no relaunch and no backoff (change 8); only `ProgramExited` drops the run's record, which the shell tells in any case.
- `ProgramGone` is the one end that says a program was gone (Claude, 2026-12-07): Core's `Open` checks the run before the launch, but the run can exit, and its id be given to another process, while the outpost starts, when no handle holds the id. So at `Assign` the outpost opens its program by id with `PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE`, compares its creation time with `Assignment.program.created`, checks it has not exited (a wait of zero), and holds the handle for its life; on a mismatch or an exit it ends with `ProgramGone` before it answers anything. An open that is refused or fails ends it with `StartFailed`, which counts a failure and runs it again, since Core's `Open` opened the same run just before and the program may still run. From that check on, its handle holds the id, so every window whose owner is that id is its run. Core's shell is the one watcher of a program's exit, since it already waits on its children and lives as long as Core (`docs/design/typed-protocol.md`, section 7.3).

### Change 7: no step request invalid from the request alone

Every field of the 24 steps was checked against the executors (`crates/verbatim-reader-rules-rewrite/src/execute.rs`, `execute/text.rs`, `node.rs`, `run.rs`) and `Batch::new`'s rules (`peer/batch.rs` 972 to 1180).

Narrowed so it cannot be written:

| Combination always refused or meaningless | Evidence | Narrowed to |
|---|---|---|
| `Ping`, `Barrier` or `Follow` in a batch with other steps or with a condition | `Batch::new` allows one `Follow` alone; a condition on a root step is refused (`run.rs` 174 to 176) | asks of their own (change 3) |
| `Holds::NotAfter` on a step with no text: `Read`, `Test`, a walk kind, `IsOneOf`, `TakeFocus`, or a root step | a root step's refused `Unsupported` (`run.rs` 176); on any other step with a subject the executor compared the points of whatever text the subject had (`execute.rs` 333 to 337), which no Core job asked (no `add_if` outside tests) | `Condition { test: StepHolds { on, check }, negated }` for those steps; a text step's `TextCondition { test: Holds, negated }` holds both; `BatchStep<C>` takes the step's own |
| `WindowOf::ClassPath` | refused always (`node.rs` 313 to 314, "TODO(port) ... the shell phase") | the peer's own `WindowOf`, without `ClassPath` until the shell phase; the old `crate::batch::WindowOf` stays for the old crates (`verbatim-core/src/outside.rs`) until they are deleted |
| `IsOneOf` with no `equal` and no `at_address` | answers `None` whatever the object | `candidates: Candidates { Equal(NodeRef, Vec<NodeRef>), AtAddress(NonEmpty<NodeRef>) }` |

Already unwritable, kept as they are: `Batch::new` and decoding refuse a batch whose `Subject::Result` or `Subject::Item` names a step that gives no nodes, whose `Point::Of` or `Holds::Step` names a step of the wrong kind, whose `ReadColours` or `CompareSelection` names wrong steps, or whose count, depth or time is out of bounds (`within_bounds`, `names_earlier`); `Subject::Token` and `Subject::Focus` are sealed to the model's own reads. A bound on a number checked at the one constructor costs one check; a type per bound would add five types and save no state.

Left as run-time refusals, each depending on the live object or on the port's progress, never on the request:

- `Unsupported`, for the six steps whose executors are planned (`Activate` in the commands phase; `CompareSelection`, `Locate`, `MoveBySentence`, `FindText`, `ReadColours` in the product phase; `execute/text.rs` 217 to 220): a gap of the port, not of the request, and Core's tests build `Activate` today (`verbatim-core-rewrite/src/tests/front.rs`, `keys.rs`, `requests.rs`). Each refusal goes as its executor is built.
- `NoText`: a text step on an object with no text interface. Not from the request: a `Subject::Msaa` or `Subject::Window` object may have IAccessible2 text or be an edit control read by window messages (the matrix's `ia2` and `messages` columns), and a UI Automation element may or may not have the text pattern.
- `NoSuchUnit`: a unit the object's text API lacks (UI Automation has no sentence; IAccessible2 has).
- `OutsideText`: a held point past the text's end now.
- Call failures, `Failed`, and objects gone, `NotThere`.

And `by_id` (`execute.rs` 562 to 584) answers a "still there" check that failed or was refused as `Failed`; only a check that found the object gone (`CallError::Gone`) answers it gone, and the `clippy::map_err_ignore` exemption goes. This changes what Core is told: a kept id whose window check failed or was refused was answered as an id no longer there, so Core dropped the object; now the step fails and Core keeps it (sequence 12). No check can fail or be refused yet: a window's place is read only through calls that answer "not there" (`Platform::window` and the ancestor reads give `Option`), so this is built ahead of a check that can refuse, and has no test until one can.

### Change 8: one watcher of programs and windows

The listener alone watches a program's start (`Process`) and a window's destruction (`Destroy`); Core's shell alone watches a program's exit (`ProgramExited`, for a run Core holds and Windows lets it open, change 4). Core is the one judge:

- The `Gone` path closes the pipe itself and does not detach the focus, as `Became::Gone` does not today; a focus on a gone program is replaced by the next focus.
- At a run's `ProgramExited`, or an `Unopenable` record's end (change 4), Core queues the run's `Exited` and `Gone` and prunes its withdrawn answers (`Shared::item` in `reducer.rs`), keyed by the run; `Gone` drops the run's `Serving`, which ends its child: `Starting { Opening }` and `Starting { Pending }` are dropped with their requests answered `NotThere`; `Starting { Launched }` and `Up` move to `Ending`, their requests answered `NotThere`, no failure counted and no new run asked.
- The outpost has no hook and no hook thread; its elements in a destroyed window answer "not there" at their next call and are released when Core's held view leaves them out. `Lost` stays for an abandoned worker's elements.
- A registered follow lasts past its window's destruction until Core withdraws it, when its owner drops the ticket (the focus at its next commit, the terminal model at its end), or until the outpost itself ends.

### Change 9: the control plane's outpost status, read from Core's records

`Status` is answered on Core's thread between two steps, from the reducer's records (`Reducer::status`), with no copy: one `OutpostStatus` per address `Outpost(run)` with a `Serving` or a child; unassigned outposts are not listed.

| `OutpostStatus` | Read from |
|---|---|
| `program` | the address's run, a `ProcessRun` |
| `state: Starting { outpost }` | the child `Starting`: its `pid` once `Launched`; `None` while `Opening` or `Pending` |
| `state: Ready { outpost }` | the child `Up`, and its `pid` |
| `state: Restarting` | `Serving` is `WaitingOut`, or the address's child is `Ending`, or the address holds no child while `Serving` is held, its exit's job not yet run (Claude, 2026-12-09) |

`StatusInfo.ready` is Core's readiness (change 2). The shape is protocol version 6's, its program named by the run from version 8.

The subscription frame `OutpostEnded { program, end }`, which the crash-recovery scenario waits on (`verbatim-e2e/src/scenarios/crash_recovery.rs`), is sent by Core's step at a program's outpost's `Exited`: `program` the address's run, `end` its `ChildEnd`.

### Change 10: the registering worker removed

The reader's registering worker exists to wait: `Registration::open` blocks until the registration thread answers (`subscribe/registration.rs`), as does `close_key`.

- The reducer's effects gain `Register(number, Registering)` and `Unregister(number)`, and its inputs `Registered(number, Call<()>)`. The shell sends each to the registration thread without waiting: `verbatim-uia` gains a form of `Registration::open` taking a reply token, which the thread fulfils by posting to the main thread's port, and whose drop posts the failure, so a registration has one answer path. The shell starts the registration thread before the reducer runs; the listener's start registrations (change 4) are its first commands.
- The follow's element travels in the `UnopenedElement` from the reading worker that opened the follow to the registration thread, which makes the agile reference. The main thread makes no UI Automation call and releases no COM object.
- Releases: `Backing::Lent` keeps its slot, the routing fact by which the listener sends a batch naming a token to its program's worker (`listener-logic-rewrite/src/lib.rs` 265, 515, 572). The outpost keeps the caret event's element at its `reading` slot instead of the registering one (`outpost-logic-rewrite/src/lib.rs` 344 to 348). An element no one keeps is released on its program's worker: the outpost's `reading`, the listener's program's check worker (lib.rs 518), and, for an event of a program the listener has no worker for, the registration thread, which may block and is never abandoned. The listener's batches waiting on its start registrations hold `Unrun(Run) | Ran(Slot, Run)`.
- Microsoft's rules (`https://learn.microsoft.com/windows/win32/winauto/uiauto-threading`) hold: "A UI Automation client should not use multiple threads to add or remove event handlers": every add, move and remove is the registration thread's; it is "a non-UI thread (which should also be an MTA thread)" and handlers are removed "on the same thread"; elements made on MTA workers are used in the same apartment.
- A panic on the registration thread ends the process at once, as today's hook ends it for any `verbatim-` thread (`shell.rs` 129 to 141), with `Panicked`.

### Change 11: speech in Core's process

- The speech reducer runs on its own thread in Core's process, with no shared locks, and its own audio thread. Core's shell posts it `Say`, `ApplySpeech`, `StopAllSpeech` and `DropStaleSpeech`; it posts Core `SpeechProgress { Mark { utterance, mark }, Ended { utterance } }` and `SpeechApplied`, inputs of Core's reducer. `ApplySpeech` carries the profile stack's speech values, and `SpeechApplied` answers it and each speech setting's change, so that Core, the one owner of every setting, takes a value in effect and saves it only once applied ([the settings design](settings-owner.md), "The apply step").
- The profile stack last told is one reducer field, `told_stack: Stack`, set to Core's starting stack.
- The speech reducer carries no busy stamp; the build measures how often an audio driver's call stalls on the audio thread, the one that calls the driver, and a watch on that thread is designed only if it shows stalls ([the guardian](../../books/dev/src/reference/adr/0010-the-guardian.md), section 6). A panic on it or the audio thread is a panic in Core, which restarts Core. At `Synth::Failed` the speech reducer posts Core, which exits with `CoreEnd::NoSpeech` (books/dev/src/reference/adr/0010-the-guardian.md, "Decisions").
- Synthesizers are extensions in hosts launched by Core's shell for the speech reducer: it posts `Launch`, `ClosePipe` and `EndChild` for its own numbers to Core's shell thread, which posts back `Launched`, `LaunchFailed` and `Exited`. Who reads a host's pipe, and the host's link and its end, are [the speech reducer's design](speech-reducer.md)'s, sections 2 and 7. Until the extensions phase, today's `verbatim-synth-host` is launched this way.

### Change 12: deadlines

`Ask.deadline: Option<Time>`, `None` for no deadline (a follow, a `Barrier` with the batch limit Core judges itself), replaces `due: Bound { At(Time), Open }`. The time stays absolute on the run's shared clock: a duration's start would be ambiguous across the pipe (written, sent or read), and the reader judges an act against it as it runs (`execute.rs` `may_act`, 186).

### Change 13: names

| Now | Becomes |
|---|---|
| `ToPeer::Ack(HeldView)` | `HeldView` in `ToListener` and `ToAssignedOutpost` |
| `Asked::Serve(Role)` | dropped: no process is asked to run another |
| `Asked::Listen` | `SpeechProgress`, the in-process channel |
| `Bound` | `deadline: Option<Time>` |
| "root thread", for a reader's main thread | "main thread" (`shell.rs` 1, 11, 60, 73, 98, 125, 145, 173, 474 and `prioritize_role("root", ..)` at 162; `bin/listener.rs` 41; `ids.rs` 153; `world.rs` 109; `verbatim-reader-windows.md` 126; containment.md 36). `RootPort` stays |

### Change 14: the GUI's interface, as a rule

The GUI's interface to every other reducer is posted messages of plain serializable types, with no `Arc` view of another reducer's state and no synchronous call into another reducer; a dialog shows the values read as it opens. It is the rule for the product phase's GUI rewiring ([the product phase](../roadmap/focus.md), line 51), which rewires the operations, settings read and written by id, so the 32 operations of today's interface (process layout study, section 12) are not named here.

### Change 15: no route subject

`Subject::Route(Box<Route>)` (`peer/batch.rs` 52, 173 to 182) is written by nothing (its own comment, "Core makes none yet", 50 to 52; grep finds no writer in `verbatim-core-rewrite`), and no roadmap item names it. It goes, with the peer's `Route` and the reader's `Finder::route` and `child` (`verbatim-reader-rules-rewrite/src/node.rs` 338 to 360, their only caller `execute.rs` 548). `RouteStep` stays in `verbatim-model/src/request.rs` for the old crates that use it (`verbatim-outpost-logic/src/follow.rs`, `verbatim-uia-rops/src/batch/object.rs`) until they are deleted. The audit's `Route.steps` and `Route.read` half of finding 11 goes with it, and books/dev/src/reference/adr/0007-the-rewrite.md and `verbatim-model.md` 262 and 308 to 310 lose their description of it.

### Change 16: what crosses the protocol is parsed once, at the boundary

Each is a value the type admits that the code must not meet, checked against the code before it was written here.

**The listener's check, by the kind of event.** Today `Tell.checked: Option<Checked>` (`Tell` in `peer/tell.rs`), with `keyboard_focus: Option<Read<bool>>` (162). The listener sets it on every UI Automation event it tells and on nothing else (`listener-logic-rewrite/src/lib.rs` 463, 547 to 557, 575); the outpost's tells never carry one (`outpost-logic-rewrite/src/lib.rs` 378). Core takes a missing check, or a missing read, as focused (`unfocused` in `focus.rs`). A focus with no keyboard focus read is legitimate in two cases, both kept: the check found no window, or the element is NVDA's placeholder menu item, whose focus is allowed with no read (`EventCheck::run` in `reader-rules-rewrite/src/event/check.rs` and `EventCheck::focus_reads` in `reader-rules-rewrite/src/event.rs`). A failed read is taken as focused, as NVDA's `shouldAllowUIAFocusEvent` returns `True` at a `COMError` (`NVDAObjects/UIA/__init__.py` 1632 to 1637).

```rust
enum FromListener { .., Event(ListenerTell), .. }
enum ListenerTell {
    Uia { tell: Box<Tell>, checked: Checked },               // a UI Automation event, not a focus
    UiaFocus { tell: Box<Tell>, checked: FocusChecked },     // `UiaFocus` or `UiaMenuOpened`
    Msaa(Box<Tell>),                                         // an MSAA or window event, which the listener holds, not checks
}
struct Checked { probe: Option<Probe> }
struct FocusChecked { probe: Option<Probe>, kept: Kept, keyboard_focus: KeyboardFocus }
enum KeyboardFocus { Read(Read<bool>), Placeholder, NoWindow }
```

`Tell.checked` and `Checked.previous_sibling` go: Core reads no sibling (grep), and the placeholder decision it fed is the listener's, as today. `FromOutpost::Event` carries a bare `Tell`. Core parses a `ListenerTell` into its `Event` once: a kind in the wrong variant, or a `Told` of the wrong backend, is malformed. `unfocused` reads `KeyboardFocus::Read(Read::Answered(false))` alone. `KeyboardFocus::NoWindow` stands for no window found or a failed walk, and comes only with a tell window of `NoWindow` or `Failed`; the parse checks it against the tell's window. What is spoken does not change.

**Window threads.** `WindowFacts.thread`, `WindowFacet.thread`, `NodeWindow.thread`, `InUse.thread`, `Probe.thread` and `ServedWindow.thread` are a bare `u32` whose 0 looks like a thread (`reader-rules-rewrite/src/platform.rs` 132, `verbatim-model/src/tell.rs` 74, `request.rs` 247, `reducer/check.rs` 21), and `InUse::holds` counts two zeros as in use (`check.rs` 35). They become `ThreadId(NonZeroU32)`, parsed at Windows' boundary, where 0 is already filtered (`verbatim-reader-windows/src/platform.rs` 512 to 514); a window whose thread Windows does not name is a window not found. `Tell.thread` goes: Core reads it nowhere (grep), and the window's thread is in the tell's window facts. The old crates convert at their own construction of `NodeWindow` until they are deleted.

**The tell's cached values.** `Tell.cached: PropertyValues` admits a value of another type than its id's (`Tell` in `peer/tell.rs`), and Core checks each at its use (`Carries::update`, `usable`, `value` and `told_behaviours` in `what/told.rs`). It becomes `Cached`, made only by `Cached::new`, which checks each value against its id's `ValueKind` and refuses the whole list at the first of another type: that is a reader's defect, and it makes the tell malformed, which Core logs and drops. A property change (`PropertyChange::new`) is checked the same way. A `Number` is always finite, so a range value that is not never enters a message: the reader checks it as it reads it and answers that property alone as `AppFailure::Unreadable`, and the rest of the tell stands. Such a value comes from the application; [focus announcement](../parity/focus-announcement.md), "A value that is not a finite number", gives what is said. Core checks no told value at its use, and has no log for one.

**Plan handles.** `Plan::place` writes `StepPlace(u8::MAX)` for another plan's handle or one past place 255 (`peer/plan.rs` 73 to 78), refused later by `Batch::new`. `place`, `result` and `point` return `Result<_, NoPlace>`, `NoPlace { OtherPlan, PastLast }`, which Core's job passes up as `Defect::Plan`, as it is logged today. A branded handle was weighed: handles outlive the plan across an `await` and are captured by its `'static` parser (`plan.rs` 455 to 475), so a lifetime brand cannot hold them.

**A walk down the tree.** `Descendant.parent: Option<u32>` and `.root: u32` (`peer/batch.rs` 674 to 681) pass through `Tree::parse` unchecked (`step.rs` 406 to 417). `Tree::parse` checks that a parent comes earlier in the list and lies under the same start, and that the starts do not go back; a `Branch.parent` becomes a `NodePlace` that only the parse makes. Core reads none yet (grep).

**Speech marks.** Built (Claude, 2026-12-17). A mark is one type from Core to the mixer and back: `SegmentContent::Mark` takes a `SpeechMark` out, `SpeechProgress::Mark { utterance: UtteranceId, mark: SpeechMark, reached: Time }` brings the same one back, and Core's `Marked.jobs` and `Utterances.sent` are keyed by `SpeechMark` and `UtteranceId`. It holds a `u32`, since Core numbers the marks of each utterance from 0, so no mark is cut and the shell checks none. A synthesizer is given a mark by number, beside the numbers of the sounds' places, and `IndexMark::from_number` alone reads one back, a number that fits neither being no mark.

**The worker that keeps an id.** `Keeper::Worker(u64)` (`peer/ids.rs` 22) is compared with `WorkerId(pub u64)` through `.0` (`reader-rules-rewrite/src/ids.rs` 99, 216; `arena.rs` 110). `WorkerId` moves to `verbatim-model` with no public field, made by a public `mint` that `xtask/src/sealing.rs` lets only the reader's crew call, and by decoding, and `Keeper::Worker(WorkerId)`.

**A text read's units.** `Chunks.chunks: Vec<Chunk>` (`peer/batch.rs` 796) is never empty, since the reader fails a read with no unit (`execute/text.rs` 240), yet Core checks it at each use (`editable_text.rs` 128, 174, `Fault::NoUnit`). It becomes `NonEmpty<Chunk>`, and `Fault::NoUnit` goes. `NonEmpty<T> { first: T, rest: Vec<T> }` is the model's own type, a list on the wire whose empty form fails to decode, which is a malformed frame from the reader, a defect handled as any other (the reader fails an empty read before it answers); `Candidates::AtAddress` (change 7) uses it too.

### Change 17: waits on Windows' thread pool

Every wait on a process or an event, in the readers and in Core's shell, is a thread-pool wait: `CreateThreadpoolWait` with a callback, armed once by `SetThreadpoolWait` on the handle. Its callback posts the exit to its main thread's inbox (a reader's port, Core's shell's completion port) and does nothing else; the main thread reads anything further, such as the exit code, with the handle it holds.

- Why `CreateThreadpoolWait` rather than `RegisterWaitForSingleObject`: its cancel, `SetThreadpoolWait(wait, NULL, NULL)` then `WaitForThreadpoolWaitCallbacks(wait, TRUE)` then `CloseThreadpoolWait`, guarantees that no callback runs after it returns, so the wait's owner can be dropped with one answer path; `RegisterWaitForSingleObject` needs `UnregisterWaitEx` with a completion event for the same, and its one-shot form is a flag rather than the default.
- The waiter design's stated reason: the shells' design review found that a thread-pool wait's context is a raw pointer read on another thread, against the rule on raw pointers in posted messages, safe only if the drop waits for a running callback (`shells-design-review.md`, M8), and kept the waiter worker as a decision of record unless that wrapper rule was adopted (books/dev/src/reference/adr/0007-the-rewrite.md). The cancel order above is that fix: the context, a boxed clone of the inbox's sender, is freed only after `WaitForThreadpoolWaitCallbacks` returns. The wrapper and its unsafe calls live in `verbatim-win32`, since `verbatim-reader-windows` forbids unsafe code; books/dev/src/reference/adr/0007-the-rewrite.md and the crate guide (`verbatim-reader-windows.md` 126 to 129) change with it. `WaitForMultipleObjects`' 64-handle limit (`verbatim-win32/src/process.rs` 189 to 191) the pool handles itself.
- Each wait is a token held in its owner's record, whose drop cancels as above, so a wait ends with its owner: Core's shell's resource entry, and in a reader the shell's table of waits keyed by the run (`exits` in `verbatim-reader-windows`), beside the reducer's set of watched runs, which decides what is waited on (Claude, 2026-12-08). Reason: the listener's `ListenedApp` is keyed by the process id and holds only its latest run, a watched run may have no record at all, since Core can have the listener watch a run it never heard from, and a later run's record replaces the earlier while that run is still watched; and the reducer's crate has no Windows code. The wait leaves the table when its exit is told. The callback holds only a clone of the inbox's sender.
- The callback runs on a pool thread, in the process's implicit MTA, and makes no COM call and no call into an application, as the readers' rule for callbacks states (`verbatim-reader-windows.md` 109 to 110, "A callback makes no call into an application"). It cannot panic but for a bug in a channel send, and a panic in an `extern "system"` callback aborts the process, as the panic hook ends one of the reader's own threads now (`shell.rs` 129 to 141). Nothing blocks in it: the send is to an unbounded channel or a completion port post (containment.md 85, "No synchronous wait across threads").
- Removed: `verbatim-reader-windows/src/waiter.rs` (168 lines) and its threads; `verbatim-win32`'s `Wake`, `Waited`, `wait_any` and `MOST_WAITED` (about 75 lines; `waiter.rs` is their only user, by grep) and the test `a_wait_ends_at_its_wake_or_a_process_exit`, whose `open_to_wait` half moves to the new wait's test; the shell's `Item::Exited` place index and `Waiters::exited` counting.

### Change 18: the guardian ends a dead Core's whole generation before the next Core starts

At a dead Core's exit the guardian first lets the generation's children shut down cleanly: their pipes to Core close with Core's process, so each runs its ordinary clean shutdown. The guardian's clean wait lasts until the job is empty or the readers' shutdown limit passes, `SHUTDOWN_LIMIT`: 21 seconds in the skeleton (`retire.rs` 43, books/dev/src/reference/adr/0010-the-guardian.md), 1 second from the product phase. The readers keep no limit of their own, so the guardian holds this one timer. Then it calls `TerminateJobObject` on the generation job, opens and waits on every process of it by handle as it reads them now (books/dev/src/reference/adr/0010-the-guardian.md, `IsProcessInJob` checked), and starts the new Core only when all have exited. A new Core never meets an old child.

- **What bounds the wait.** `TerminateProcess` "stops execution of all threads within the process and requests cancellation of all pending I/O. The terminated process cannot exit until all pending I/O has been completed or canceled" (Microsoft's `TerminateProcess` reference). A process whose driver never completes or cancels an I/O stays unsignalled, and nothing in user mode can end it. The guardian waits up to a bound, 2 seconds until the build measures the exit time after termination (Claude, 2026-12-07); at the bound it logs each process still there, by pid and image, as a defect, closes its handle, and starts the new Core. Reason: no thread of a terminated process runs again, so it can neither call into an application nor touch a pipe; only its kernel I/O holds it. The same bound holds Core's own exit after the guardian terminates it at a hang: at 2 seconds the guardian logs Core as a defect and goes on to end its generation, since Core runs no thread either.
- **Every planned end of a dead Core takes this path**: a crash, a hang (the guardian terminates Core, then this), a panic (`CoreEnd::Panicked`, Core's panic path), an end from Task Manager, the breaker's last end, and a Core exit held while the session may be ending, whose generation is ended and waited out before the cancelled end of session (`WM_ENDSESSION` with `wParam` false, books/dev/src/reference/adr/0010-the-guardian.md, "Decisions") restarts Core. The guardian's own death and a confirmed end of session are unchanged: kill-on-close ends the generation.
- **A clean exit is not a death** (Claude, 2026-12-07, reading the ruling's "dead Core"). A quit, a replacement and `CoreEnd::StartFailed`: Core closes its children's pipes and exits, as now, and the guardian waits for the job to empty, its readers shutting down cleanly, under the same clean wait, then ends the job and waits it out as above: a clean exit and a death take one path after Core's exit, and differ only in that Core closed the pipes itself. Reason: Core waiting out its children before its exit would outlast the guardian's 15-second exiting limit (books/dev/src/reference/adr/0010-the-guardian.md, "Decisions") while the shutdown limit is 21 seconds, so a quit with a hung outpost would be judged a hang and restarted; the guardian already waits out the generation after Core's exit on these paths (books/dev/src/reference/adr/0010-the-guardian.md, "Decisions"). The replacing launch's limit before it ends an unresponsive old guardian is longer than the old guardian's longest path (books/dev/src/reference/adr/0010-the-guardian.md, "Decisions").
- **What it removes.** `old_outposts_gone` and `old_listener_gone` and their handles on `--guardian`; the 13-second grace, its deadline and the guardian's generations in their grace (two crashes within one grace no longer overlap: the second Core starts after the first generation is gone); section 7's holds; Core's `OldGone`, `OldKind` and `OldChildren`; and the `PreviousGeneration` cause of waiting; with it gone, and the one other cause, a child of the address `Ending`, removed by queuing a peer's end at its exit (change 1), the waiting state goes.
- **Restart time and silence.** Today the new Core starts at once and old children exit, by their clean shutdown, in the measured 4 to 443 ms (median 15), overlapped with the new Core's start, with new outposts and the listener held until they have, up to the 13-second grace. Now the clean wait comes first, then the termination and its bound, then the new Core's start. The silence a crash costs, from Core's exit to the new Core's start:
  - every reader free: the clean exits, today's 4 to 443 ms, now before the start rather than overlapped with it;
  - a reader stuck in a hung application's call, in the skeleton: the 21-second clean wait and up to the 2-second bound, about 23 seconds, against today's 13-second grace, which held only the outposts and the listener, accepted only until the product phase brings the 1-second limit;
  - the same from the product phase: the 1-second clean wait and the bound, up to 3 seconds.
  A hang adds the guardian's confirmation and Core's own termination before these. The build compares restart to the focus's first frame, 20 runs, with and without a call abandoned in a hung mockapp, before and after.
- **What changes for the readers.** A reader of a dead Core finds its pipe closed and shuts down cleanly, as today, unless its clean shutdown outlasts the clean wait: only such a reader, one stuck in a call into a hung application, is terminated mid-call. The two recorded reasons for the clean shutdown hold for every reader that is not stuck: killing a UIA client mid-call was the leading suspect in a Windows Terminal crash inside `UIAutomationCore.dll` (architecture.md 120 to 127); and a terminated client's remote operation stays queued in a slow application, so a new outpost's connection meets the recorded fault "A new connection fails while another process's remote operation is queued" (`books/dev/src/reference/uia-bugs.md` 18). For a stuck reader they are given up after the wait, as the 13-second grace gave them up today, stated in Limits.

### Change 19: every program named by its run from the moment it enters Core

Today a program is named by its pid in what crosses the protocol (`Tell.process`, `Tell` in `tell.rs`; `NodeWindow.process` and `ProgramOf::Owner`, `request.rs` 236 and 261) and in Core's children, `Serving` and `Applications.by_process` (`applications.rs` 19), while its run is known only to the reducer's `programs` map, written as `Process` and `ProcessExited` arrive (`Shared::item` in `reducer.rs`). So a job that judges a pid after a reuse judges the next run: it opens the next run's outpost, writes its verdicts into the next run's record, or finds no key at all (review 7, M1).

Every program is named by its run from the moment it enters Core, never by a pid alone:

```rust
enum ProcessKey {                     // a program, as every message and record names it
    Run(ProcessRun),                  // one the reader could open
    Unopenable(Pid),                  // one Windows lets no one open: no creation time is read, and none is guessed
}
struct ProcessRun { pid: Pid, created: u64 }      // its id and its creation time, in Windows' own count
struct Program { key: ProcessKey, name: AppName } // an answer's window's program; `AppName::NotRead` for `Unopenable`
```

- **Read once, by the reader that names it.** The listener reads each process's key and name when it makes its record of the process, as it reads `Running` now (`listener-logic-rewrite/src/lib.rs` 425 to 445), and names the program by them in every message: `Process(ProcessKey)`, its events' `Tell.process`, its answers' `NodeWindow.process` (`ServedBy { Process(ProcessKey), Unreadable }`, `request.rs` 236), its foreground's `ForegroundReport.process` (`request.rs` 864, the same type) and `ProgramOf::Owner(Program)`. An outpost names its own program by the run it was assigned, whose handle it holds (change 2), without a read; a window of another process, such as a console window, whose program is its client (`request.rs` 237 to 244), is opened and read, key and name, when the answer is made: one `OpenProcess`, `GetProcessTimes`, `QueryFullProcessImageNameW` and `CloseHandle`, kernel calls with no call into an application.
- **One record per program, keyed by its key.** Core's `Applications.by_key: BTreeMap<ProcessKey, Application>` holds every per-application fact of the state plan (`docs/porting/state.md` 128 to 145: verdicts, sleep, accepted events, hung, bars, documents, instances), made in turn by the `Started(ProcessKey)` job queued at `Process` and dropped in turn by the `Exited(ProcessKey)` job queued at the run's `ProgramExited` (books/dev/src/reference/adr/0007-the-rewrite.md). The reducer's `programs` map, its `Told` and `app_name` go: no pid is turned into a key, since none arrives without one.
- **Jobs judge the key their input carried.** The focus commit names each entry by its answer's `Program` (`Shared::commit_focus` in `focus.rs`); window verdicts belong to no program: they are keyed by window handle alone, as NVDA's cache is (`machinery/reducer/verdicts.rs`); a request's reader is `Reader::Program(ProcessKey)` from the event or window (`thing.rs` 51, 94); `Serving`, the children, `Open`, `Effect::Watch` and `ProgramExited` use the run. A job whose run has ended asks an address with no `Serving`, whose `Open` finds the run gone and takes the `Gone` path: the request is answered `NotThere`, and the next run's outpost is never opened for it.
- **The `Unopenable` key, at each use.** Recorded at its `Process` like any other, under `Unopenable(pid)`; never watched, so never told exited; its record ends at a `Process` of an opened run of its id (change 4), and otherwise lives until Core's exit. A request whose reader it names is answered `NotThere` unsent, since `Open` could not open it either (as today, where `Open` of a key with no creation time steps `Unopened`). An answer naming it carries `AppName::NotRead`, which keys no profile. Two unopenable runs of one id share the key, and so one record (Limits).
- **Size.** A key in JSON adds `{"Run":{"pid":12345,"created":134096832123456789}}` in place of `12345`: 48 bytes more on each event and on each answer that names a window, computed from the encoder's form (`encode` in `verbatim-process/src/link.rs`, `serde_json`), plus the name, `"name":"explorer"` and the like, on each `Program`. No message is added; the frame's one write and one wake per event are unchanged.

What relied on the old code: `with_programs` in `tests/settings.rs` and the focus tests that name programs (feed `Process`, expect the commit's name), changed to carry the name in the answer, run before and after; `a_program_told_of_as_its_listener_ends_is_known_whatever_job_runs` (`tests/peers.rs`), which pinned `known`, becomes the test that a program told just before a listener ends is watched as its record is made.

### Change 20: each answer and check carries its reader's time, and each queue entry its cause

The latency record follows one trace from its cause to the first audio frame, so the messages that cross a pipe carry the reader's own time, and Core's queue entries carry the cause they serve. The reasons, the stages these figures make, the clock of each stamp and their cost are in `books/dev/src/reference/adr/0011-logging-and-latency.md`, beside this file, sections 4 to 8.

On the pipes:

```rust
pub struct Worked { began: Time, took_us: u64, calls: u32 }   // one worker job: when it began, how long it ran, its calls (`CallCounts::total`)
pub enum Spent { Worker(Worked), NoWorker }                   // `NoWorker`: a `Ping`, a `Barrier`, an ask refused before a step ran
struct Answer<R> { number: RequestNumber, outcome: Outcome<R>, spent: Spent }
struct Checked { probe: Option<Probe>, worked: Worked }                                          // change 16's, gaining `worked`
struct FocusChecked { probe: Option<Probe>, kept: Kept, keyboard_focus: KeyboardFocus, worked: Worked }
enum KeyboardFocus { Read(Result<bool, NoAnswer>), Placeholder, NoWindow }                      // change 16's, `Read` taking failed calls' type
```

- These are the target shapes, change 16's with `worked`. Change 20 is built first, on today's one `Checked` in `Tell.checked` (`peer/tell.rs`), to which it adds `worked: Worked`; change 16's build then splits that `Checked` into the two above, each keeping `worked`, so one name keeps one shape at each commit. `keyboard_focus` takes the type `books/dev/src/reference/adr/0005-calls-that-reach-another-application.md` gives it.
- One request is one worker job. Core's parse refuses a `Worked` whose `began + took_us` overflows, a malformed message (change 6). No message is added and nothing else on a pipe changes: `Tell.at` already exists.

In Core's process:

```rust
pub enum Began { Key(Time), Event { at: Time, check: Check }, Mark(Time), Core(Time) }
pub enum Check { Checked(Worked), Unchecked }
pub struct Cause { trace: TraceId, began: Began, stepped: Time }
struct Waiting { /* as now */ cause: Cause, joined: Time }
struct Turn { /* as now */ cause: Cause, joined: Time, ran: Time, asks: Asks }   // the running entry's shared turn
enum Effect { .., Say(CallerUtteranceId, KeySeq, Speech, Unsaid), .., Log(Option<TraceId>, Decision), Gesture(Option<TraceId>, RaisedGesture), Play(Earcon, TraceId), .. }
struct Say { utterance: UtteranceId, latest_key: KeySeq, speech: Speech, path: Path }   // the speech reducer's input
enum SpeechProgress { Mark { utterance: UtteranceId, mark: SpeechMark, reached: Time }, Ended { utterance: UtteranceId } }
```

- `Event.at` moves into the cause: Core's `Event` loses it, and a tell's time has one holder in Core. Core's parse of a tell takes the `Worked` out of its check into the cause, and `Event` keeps the check without it, as Core's own `Found` (today) or change 16's parsed check.
- `Asks`, `Path` and `Unsaid` (the path before Core's shell stamps `said`) are the design's, section 4.2; each figure is derived from a time Core already holds, so `Out` gains no field. The caller of the queueing call names each entry's cause; `Queue::replace` returns the replaced entries' traces, so a replacement's log line names them.

## 4. Tests

- The round trip: a real Core child record (the reducer with its typestates) and a real outpost reducer loop over an in-memory pipe, both through their encoders and decoders. It runs an outpost through `Ping` while unassigned, `Assign`, requests, a follow and its events, cancels, held views, each deliberate end and the close, and checks that every message each side writes decodes on the other side in the state it arrives in, including a `Ping` answer written before `Assign` and read after it. The listener the same, through its registration `Barrier` and its events.
- A thread-pool wait: a child's exit posts once; a wait dropped before its process exits posts nothing after the drop returns.
- Every check is shown to fail once on a broken case: a request written before `Assign`, a second `Assign`, a `Barrier` while unassigned.
- Core's unit tests of change 1 and 2: a peer's end is queued at its child's `Exited`, and its re-run starts at an empty address; a late `Exited` of a dropped generation releases only its resources (sequence 20); a frame of an `Ending` child is dropped (sequence 21); a late `Launched` is ended; a stuck launch's deadline; an unassigned outpost taken writes `Assign` before the waiting requests; `Unopened` takes the `Gone` path; `Effect::Watch` written at a program's first record, and Core's shell's exit of a run already gone told at once, which ends its record; the status read of change 9; each `ChildEnd`'s log.
- Narrowing is checked by `compile_fail` doc tests for each narrowed type of change 7, each run once against a broken case, since rustdoc checks an error code only on nightly.
- `by_id`: a refused window check answers `Failed`, once a window check can refuse (change 7).
- Program keys (change 19), each run first against today's pid-keyed code, where it fails: a job about a run whose id was reused asks no outpost of the new run (sequence 18); a listener's restart across a reuse ends the old run's record and keeps the new one (sequence 16); the first focus of a new program names it from the answer (sequence 17); an `Unopenable` record ends at a `Process` of an opened run of its id.
- `reattach`: a detached focus becomes live at its program's new outpost's `Up` with nothing spoken; a focus committed while it waits, or another element read, leaves the focus as it is; each run first against today's code, where the focus stays detached.
- An unassigned outpost answers more than 64 `Ping`s while Core tells it `Handled`, and the listener's messages before its first `Ping` answer are counted.

## 5. The tables

### Facts added or changed

| Fact | Owner | Writers | Readers |
|---|---|---|---|
| A child's launch resources (pipe ends, job, process handle, trace section) | Core's shell thread, keyed by asker and number | the launch thread creates them and hands them over in `Launched`; the shell thread alone inserts and releases | the shell I/O thread, the waiters |
| A child's lifecycle, pid and key | Core's reducer, the child and its typestate | the reducer, from `Launched`, `Opened`, the first `Ping`'s answer, the pipe's end, `Exited` | the reducer, the status |
| A program's integrity level | Core's reducer, the program's record in `Peers` | the reducer, at `Opened`; dropped with the record at `Gone` | the hook view |
| `Assign` written | Core's reducer (`AssignedOutpost`) | `UnassignedOutpost::assign` | the reducer |
| `Assign` taken | the outpost's reducer | its decoder | the outpost |
| Why a child ended | the child, as its exit code | the child; `TerminateJobObject` | Core's shell thread, parsed once into `ChildEnd` |
| The unassigned outposts | Core's reducer: children of peer `UnassignedOutpost`, and `Peers.pool: Serving` | the reducer | the reducer; readiness |
| The ignored processes | Core's shell | its start | `Open`; the listener, from its launch line |
| A program's start, exit and its windows' destruction | the listener | its thread-pool waits and hooks | Core, in order on one pipe |
| Which programs Core's shell watches | Core: the `Run` records it holds | the `Started` job, by `Effect::Watch` | Core's shell |
| A program's key and name as a message names it | the reader that read it: the listener's record of the process, or an outpost's held handle of its program and its read of another window's owner | the reader, once per record, or per answer for another process's window | Core's jobs, from the message their input came in |
| A program's `Application` and every per-application fact | Core, `Applications.by_key` | the `applications` job, `Started` and `Exited` in turn | jobs in turn, by the key their input carried; the `Started` job's watch |
| The kinds of event told | the listener, a fixed list of the kinds Core's drain reads | nobody: fixed | the listener |
| What speech reached | the speech reducer | it, posting `SpeechProgress` | Core's reducer |
| The profile stack last told | Core's reducer, `told_stack` | `tell_stack` | `tell_stack` |
| Event registrations | the registration thread; the reader's reducer for which follows are registering | the reducer's effects; the thread's replies | the reducer |

No fact is held twice, checked by grep: `Filters.ignored` (`peer/batch.rs` 310) is Core's only copy of the ignored list, and goes; `InFront::App.integrity` goes; `Generation.stack` moves (`Generation` in `links.rs`); the old supervisor's records and the app's `outposts` status map (`verbatim-app/src/main.rs` 322) have no counterpart.

### Decisions made outside Core's reducer

| Decision | Where | Facts | Sees them, in order? |
|---|---|---|---|
| A program can be read, and its key and level | Core's shell, inline at `Open` | the process now; the key Core holds; the ignored list | yes: read at the moment, stepped as the next input |
| Drop an ignored process's event | the listener | its launch line's list; the event's process and top-level process | yes; the list does not change in a run |
| A watched run is gone or its id names a later process | Core's shell, at its watch | the run's key; the process now | yes: read at the moment |
| Which run an event's process is, against the listener's record | the listener's main thread | the record; the event's read, made earlier on a callback thread | no, the read can be older: so the record changes only to a later run, an older read's event is dropped, and no exit is told from a read (change 4) |
| The clean wait is over, and the 2-second bound | the guardian | the generation job's processes, which it waits on by handle | yes |
| Decode by state | the outpost | its own state | yes |
| Why it ended | each child | its own end | yes |
| A synthesizer host's start, end and fallback | the speech reducer | `Launched` and `Exited`, posted to its inbox; the host's frames and its pipe's end, read on its own port ([the speech reducer](speech-reducer.md), section 2) | yes: the posts in the order the shell makes them, the frames in the pipe's order |
| Core's thread is hung | the guardian | Core's busy stamp, read only under `Judging::On` | yes |

### Mechanisms added for speed

None. An unassigned outpost given a program skips its process start, which ADR 0001 rules.

### Lifecycle states added and removed

- Moved from the supervisor: `Child::Ending`, `Starting.launch`, the unassigned outposts under `Serving`. Removed with the guardian's change: the hold for an old generation's children (`OldChildren`, `OldGone`).
- Added: Core's outpost typestate `Unassigned | Assigned` beside the listener, which has none, replacing `Peer::role`; the outpost reducer's decoder state `Unassigned | Assigned`, replacing `OutpostTarget`; the listener's waiting batch `Unrun | Ran`; the outpost's `Follow::Registering`, its elements with the registration thread, which keeps a `Barrier` waiting as for any work left (change 10).
- Removed: `Peer::Supervisor`, `Peer::Speech` and their links; the listener's desktop follow and its `Desktop` record (`listener-logic-rewrite/src/lib.rs` 299 to 305); the speech link's `Listen`; the registering worker slot in each reader; the outpost's hook thread; `InFront::App.integrity`.
- Removed with the end queued at the exit: the owed `Replacement` and its `Next`.
- Timers: `Starting.deadline` (armed at `Launch`), `Ending.deadline` and its second deadline; the guardian's clean wait, `SHUTDOWN_LIMIT` (21 seconds in the skeleton, 1 second from the product phase), and its 2-second bound after `TerminateJobObject`, both constants in `verbatim_protocol::peer` that Core and the guardian read; the guardian's `io_beat` deadline goes.

### Sequences

1. **Core freezes.** The guardian confirms, snapshots and terminates Core. At Core's exit the generation's readers find their pipes closed and shut down cleanly; the guardian waits for the job to empty, up to the clean wait, then ends the job, waits for every process of it up to the 2-second bound, and starts the new Core (change 18), so the new Core meets no old child. The new Core holds only its own process's record at start, so its shell watches that alone; programs it learns again come by `Process`.
2. **A reader freezes.** Its `Ping` goes unanswered at its deadline: `ClosePipe`, `Ending`, requests answered `ReaderEnded`. At its `Ending` deadline, `EndChild`; at `Exited(EndedByCore)` the child is dropped and its end queued, which counts the failure and, after the backoff, runs a new child of the address, which is empty by then.
3. **Core crashes mid-launch.** The child is in its job or was never created; the guardian ends it with the generation's job before the new Core starts.
4. **A child crashes mid-launch.** Before `Launched`: `LaunchFailed`, the child dropped as ended before ready. After `Launched`, before its `Ping` answer: its pipe's end moves `Starting { Launched }` to `Ending`; `Exited(Crashed)` follows and is logged.
5. **Requests while a program's outpost ends.** Run A's outpost misses its `Ping`: `ClosePipe`, `Ending`; its requests are answered `ReaderEnded` and the focus detached. A job asks about A while it is `Ending`: answered `ReaderEnded` at once, no `Serving` written, nothing held. At its `Exited` the address's half counts the failure and, with a first wait of zero, a new child of `Outpost(A)` enters `Starting { Opening }`; the next request about A waits in that child's `Starting.requests`, owned by its entry in `children`, until its `Up`. A request about run B of the same id meanwhile goes to `Outpost(B)`, which starts at once.
5a. **A launch sticks in `CreateProcess`.** The start deadline drops the child; the re-run launches another. The late `Launched` finds no child: `ClosePipe`, `EndChild`, `Exited`. The late child was never written to.
6. **An unassigned outpost crashes as it is taken.** If its end is stepped first, it was a pool child: the pool waits out and refills, and the program's `Opened` finds one fewer or none and launches. If after the step that wrote `Assign` and the requests: its child, now `Outpost(run)`'s, moves to `Ending`, requests answered `ReaderEnded`; at its `Exited` the program's `Serving` counts the failure and the re-run follows the backoff.
7. **Core crashes while an outpost is taken.** Its pipe closes with Core and it exits; sequence 3.
8. **An outpost crashes while its program exits.** Pipe's end first: `Ending`; `ProgramExited`'s `Gone` then drops `Serving`, so the end queued at `Exited` finds no `Serving` to rerun. `ProgramExited` first: `Gone` moves the child to `Ending` and answers `NotThere`; the pipe's end then changes nothing. With the id reused at once, the new run is another address: its first request opens its own run while the old run's outpost ends.
9. **The listener restarts while a known program exits.** Core's shell's watch of the program is untouched by the restart; at its exit the shell posts `ProgramExited`, so Core ends its outpost and drops its `Application`.
10. **A foreground arrives before its owner's outpost is up.** The hook view holds nothing while the owner's record has no level; from the step that steps `Opened` it uses the level, and keeps it while the outpost ends and runs again.
11. **A follow is registered while the program is hung.** The registration thread waits on the call; the main thread goes on answering `Ping`; the reply is posted when the call ends; a `Cancel` meanwhile is a close after it on the same thread.
12. **A kept id's window check is refused.** The step fails; Core's job ends at the failed step, as for any failed read, and the object stays held, since nothing says it went. Before, Core was told the id was gone and dropped it.
13. **A known program exits after a listener's restart.** Core's shell has watched it since its record was made; at its exit the shell posts `ProgramExited`, and Core takes the `Gone` path.
14. **The listener's first messages arrive while its child is `Starting`.** Any `Process` and `Destroy` are stepped as at `Up` and counted, so the `handled` Core next sends counts them; its `Ping` answer then moves the child to `Up`.
15. **A program starts and exits before Core's shell watches it.** The listener tells `Process`; Core's `Started` job records it and writes `Effect::Watch`; the shell's open by key finds it gone and posts `ProgramExited` at once; Core drops it. With its id given to a new process meanwhile, the creation time tells them apart.
16. **A listener restarts and the old program's id is reused** (review 7, M2). Core holds run A of id 5. The listener ends; A exits; B takes id 5. The new listener tells `Process(B)` before or after its first `Ping` answer: `Started(B)` makes B's record beside A's, and writes `Effect::Watch(B)`. Core's shell has watched A since its record was made, and posts `ProgramExited(A)` at its exit; while Core holds A's record the shell holds A's handle, so B can take id 5 only once Core has stepped A's exit. Core queues `Exited(A)` and `Gone(A)` and prunes A's withdrawn answers: A's record, its outpost and its terminals end (books/dev/src/reference/adr/0007-the-rewrite.md). Neither order drops B, and A leaks in neither.
17. **A new program's first focus.** The focus job asks the listener for the focus's ancestors; the listener tells `Process(B)` of the owner, then answers, each window naming `Program { key: B, name }`. `Started(B)` is queued behind the focus job. The commit names the entry with the answer's name, so the record need not exist yet. Its walk's probes are written as the answer arrives, into the reducer's verdicts, which are keyed by window handle and need no record of B. This applies only to a program first named in an answer: the focus event's own program is told by `Process` before the event, so its `Started` runs first.
18. **A pid reused while a job runs** (review 7, M1, its first and third sequences). Job J was queued from run A's event, naming `Run(A)`. `ProgramExited(A)` arrives, then `Process(B)` for the same id: `Exited(A)`, `Gone(A)` and `Started(B)` are queued behind J. Whether or not `Gone(A)` has run when J asks, J's request names A: with A's outpost `Up` it is asked and answers `NotThere` for A's gone elements; with A's outpost `Ending`, it is answered `ReaderEnded` and no `Serving` is written; with no child and no `Serving` of A, `Open(A)` finds id 5's creation time differs and steps `Unopened`, the `Gone` path answers `NotThere`, and no outpost of B is opened or charged a failure. The probes J's answers carry are written by window handle, which a reused id does not change. An answer read by the listener during J names each window's own run, B's windows as B, so nothing of B is judged as A's or the reverse.
19. **A job's program with no record** (review 7, M1, its second sequence). A job names its reader by the key its input carried, so there is always a key: `Run(A)` after A's `ProgramExited` takes sequence 18's path, and an `Unopenable` key is answered `NotThere` unsent.
20. **An ending child's late exit** (review 7, N1). g1, the outpost of run A, is dropped at its second deadline and its end queued; after the backoff g2 starts at the empty address and later ends; g1's `Exited(g1)` arrives. No child holds g1, so only its resources are released; g2 is untouched.
21. **A frame of an ending child** (review 7, N2). Run A's outpost tells an event, then misses its `Ping`: `ClosePipe`. The event's frame, read before, is stepped after: the child is `Ending`, so it is dropped unparsed.
22. **A program's id reused while its outpost starts** (review 8, M2). Core steps `Opened(A)` and launches; A exits and Core's shell posts `ProgramExited(A)`; B takes id 5. The outpost decodes `Assign(A)`, opens id 5, finds B's creation time, and exits `ProgramGone` before answering anything. Its pipe's end answers its `Starting` requests `ReaderEnded`; at `Exited(ProgramGone)` Core takes A's `Gone` path for its `Serving`, counting no failure. A request about B goes to `Outpost(B)`, opened and assigned as B. Had A exited without the id's reuse, the zero wait finds it exited, the same end. Before, the outpost would have served B under A's key.
23. **A user stays in one edit field across an outpost's end.** Run A's outpost, which keeps the committed focus's node, misses its `Ping`: the pipe's end detaches the focus; the caret is silent. At `Exited` the re-run starts `Outpost(A)`; at its `Up` the reducer queues `reattach(A)`. Its read finds the field focused with the same identity; the focus becomes `Live` under a new generation, nothing is spoken, and the next caret key reads and speaks through the new outpost. Had the user moved meanwhile, the listener's focus event commits the new focus by its own job, and `reattach`, finding another generation after its answer, changes nothing. Had the program focused another element, its identity differs and nothing changes until its focus event.

## 6. Size

| | Before (the rewrite's plan) | After |
|---|---|---|
| Processes | guardian, Core, supervisor, speech and audio, listener, outposts, hosts | guardian, Core, listener, outposts, hosts |
| Threads in Core's process | Core's thread, shell I/O, hook, GUI, blocking-work workers | the same, plus the speech reducer, the audio thread and its device-events thread, one short-lived launch thread per launch in flight, no waiter threads: child exits are thread-pool waits |
| Threads removed elsewhere | | the supervisor's reducer and workers; the speech process's reducer, pipe I/O and workers |
| Threads per outpost | main, reading worker, registering worker, destroy-hook thread, registration thread | main, reading worker, registration thread |
| Threads in the listener | main, per-program workers, registering worker, WinEvent thread, registration thread, waiters | the same less the registering worker and the waiters; Windows' thread pool runs the waits |
| Message types between Core and the readers | 21 types, 41 variants: `ToPeer` 3, `Ask`, `Bound` 2, `Asked` 3, `Role` 2, `Cancel`, `CancelReason` 2, `HeldView`, `Handled` 2, `Answer`, `Part` 2, `ItemSeq`, `Outcome` 5, `Refusal` 2, `EndReason` 4, `AbortedBy` 2, `ProcessKey`, `Running` 2, `Item` 7, `Followed` 3, `Filters` | 22 types, 42 variants (with `NonEmpty`; the tell's `ListenerTell` 3, `Checked`, `FocusChecked`, `KeyboardFocus` 3 and `Cached` besides), every one of them valid in the state it is written in: shared `Ask`, `Answer`, `Outcome` 5, `Cancel`, `CancelReason` 2, `HeldView`, `Handled` 2, `ProcessKey` 2, `ProcessRun`, `Program`, `ServedBy` 2, `Filters`, `Follow`, `Assignment`; the listener's `ToListener` 4, `ListenerAsk` 4, `ListenerResult` 4, `FromListener` 4, `NonEmpty`; the outpost's `ToUnassignedOutpost` 3, `ToAssignedOutpost` 3, `OutpostAsk` 4, `OutpostResult` 3, `FromOutpost` 2 |
| Step kinds on the wire | 24, one list; `Follow`, `Ping`, `Barrier` among them | 21 for an outpost, 20 for the listener; `Follow`, `Ping` and `Barrier` are asks |
| Step field types narrowed | | `Condition`, `StepHolds`, `TextCondition`; `IsOneOf.candidates: Candidates`; the peer's `WindowOf` without `ClassPath` |
| Run-time refusals a request alone caused | reducer steps in batches or with conditions, `NotAfter` on non-text steps, `ClassPath`, an empty `IsOneOf`; and 6 steps not built yet | the 6 steps not built yet, each until its executor |
| Batch rules checked at run time by the readers | `follows`, `watch()`, the root-step conditions | none; `Batch::new` keeps its count, bound and naming rules |
| Reader end reports | exit codes 0, 1, 2, 4 and the defect code, unread | `ReaderEnd`'s 7, read and parsed once by Core |
| New kinds of request | | none (`Assign` approved; `Ping`, `Barrier`, `Follow` were steps) |
| Reader launch flags | 10 (outpost 5, listener 5) | 6: `--pipe-in`, `--pipe-out` on each, the outpost's `--classic-uia`, the listener's `--ignore-pids` |
| Watchers of a program's exit; of a window's destruction | 2; 2 | 1; 1 |
| Crossings per outpost start; per utterance and mark | Core to supervisor, launch, two relays, a `DuplicateHandle`; one pipe message and wake each | none before the child's first `Ping`; none |

NVDA's lines for this behaviour: none to compare; NVDA runs in one process with no children or pipes.

## 7. Limits

- `Open` runs on Core's thread: three local kernel calls per outpost start or outpost taken, measured at the build against Core's step limit in the worst case (a program being torn down).
- A program's integrity level is read again at each outpost's `Open`.
- A process of a dead Core's generation whose kernel I/O never completes or cancels outlives its termination; the guardian starts the new Core 2 seconds after the termination with it still there, logged as a defect. No thread of it runs again.
- A reader of a dead Core still in a call into a hung application when the clean wait ends is terminated mid-call (change 18). This risks the Windows Terminal crash that killing a UIA client mid-call was suspected of (architecture.md 120 to 127), and, in that application, the new outpost's first focus read may come through MSAA or be announced twice (`uia-bugs.md`, "A new connection fails while another process's remote operation is queued"); the 13-second grace gave both up the same way after its deadline.
- In the skeleton a Core crash with a reader stuck in a hung application costs about 23 seconds of silence (the 21-second clean wait and the 2-second bound), against today's 13-second grace, accepted only until the product phase brings the 1-second limit; from the product phase, up to 3 seconds.
- Two unopenable runs of one id share the key `Unopenable(pid)`, and so one record, as today; an unopenable record whose id is never reused by an openable process lives until Core's exit. Unchanged from today (`peer/message.rs` 236).
- An outpost reads the key and name of another process's window per answer, four kernel calls, measured at the build on a console window's focus.
- After an outpost's end the user's review position in the focus is lost, and review starts from the caret again once the focus is attached; NVDA, in one process, never loses it. A difference from NVDA, approved; its parity entry is written in the build.
- A re-run waits for the old child's exit, a few milliseconds after its pipe closes, or the shutdown limit and the 2-second bound for one stuck in a call.
- A watch costs Core's shell one open and one thread-pool wait per program Core records.
- Until a foreground owner's outpost is opened, nothing is held in its window.
- A child's pipe ends are inheritable from their creation until `CreateProcess` returns; another `CreateProcess` in Core's process with inheritance and no handle list could inherit one, so a child's death would give no end of file; liveness still ends it after its silent and probe dues.
- A program's id can be given to a new program once the listener and its outpost have closed their handles; every message names the run. A reader reads a window's owner id and then opens it: an id reused between the two reads, microseconds apart, names the window as the new run.
- `Process` can come twice for one run, as after a listener's restart: a second `Started` of a held key changes nothing. A `Process` of a run that has exited, from a read made before its exit and handled after Core's `Exited`, records the run again in Core and the listener; Core's shell, no longer watching it, finds it ended and tells its exit again at once, which drops both records again. It costs one `Process`, one `Watch`, one open and a second `Exited`, and needs an event read before the exit.
- A program Core knows that exits while no listener runs, and is running again under the same id with the same creation time, cannot occur; one with another creation time is told exited by the new listener's open by key.
- No event is told before a listener's start registrations are made, as none was before the desktop follow opened.
- The speech reducer's faults, WASAPI's and an audio driver's included, land in Core's process; the speech process's end already restarted Core.
- A launched host must be given a lesser token than Core's UIAccess one (security model 6.9); how is the installation phase's measurement.

## 8. What this design replaces

Rulings it reverses, all by Dickson's rulings of 2026-12-07:

| Ruling | Where | Becomes |
|---|---|---|
| The process split with the supervisor and the speech and audio process | ADR 0007 line 52; books/dev/src/reference/adr/0007-the-rewrite.md | guardian, Core, listener, outposts, hosts |
| Spares are kept by the supervisor | books/dev/src/reference/adr/0007-the-rewrite.md | Core's unassigned outposts |
| The guardian launches the supervisor and the speech process | books/dev/src/reference/adr/0010-the-guardian.md | it launches Core alone |
| Core judges the supervisor's and speech process's liveness | books/dev/src/reference/adr/0010-the-guardian.md; books/dev/src/reference/adr/0007-the-rewrite.md | the speech reducer judged by no stamp; its audio thread's driver stalls measured |
| The supervisor ends an outpost as its program exits | books/dev/src/reference/adr/0007-the-rewrite.md | Core's `Gone` path |
| The supervisor keeps the ignored processes and reads the integrity level | skeleton.md 50; product.md | Core's shell |
| The listener's desktop subscription is a `Follow` opened when the listener is ready (Claude, 2026-12-05); the filters changed in place by a `Follow` of `Filters` | books/dev/src/reference/adr/0007-the-rewrite.md | the listener's start registrations and its fixed list of kinds (change 4) |
| A process not ready a due time after its `Started` is ended | books/dev/src/reference/adr/0007-the-rewrite.md | kept, `Started` read as the `Launch` effect |
| A panicked job answers `Ended(EndReason::Panicked)` | containment.md, "Decided" | plain `Ended`, the panic in the reader's log as a defect |

Design text, by document (each line found by grep for "supervisor", "speech process", "registering worker", "desktop" follow or `Bound`; the build rewrites each to this design):

| Document | Lines | Becomes |
|---|---|---|
| `books/dev/src/reference/adr/0007-the-rewrite.md` | 47, 104; 392 (the waiter worker), 406 (the route); 181 to 186 (`Serve`); 187 to 191 (the batch and follow asks, the desktop follow, the filters); 192, 380, 402, 493 (the registering worker); 195 (destroy facts under the follow's number); 198; 207, 208; 242, 244, 335, 363, 368, 370, 543, 669, 912; 343 to 349; 364; 423 to 430; 618, 658, 961; 1070, 1071, 1109; 1092; 1123, 1124, 1138, 1143, 1177 | changes 1 to 14; "The supervisor" section deleted and its rules moved to "Core" |
| `books/dev/src/reference/adr/0010-the-guardian.md` | 11, 12, 24, 55, 71, 78, 95, 96, 101, 111, 117, 119 to 127 (section 7, deleted), 134, 140, 156, 157, 174, 182, 184, 186, 196, 203, 212, 213 | Core holds its children; the generation ended at Core's exit and waited out before the next Core (change 18) |
| `books/dev/src/reference/adr/0007-the-rewrite.md`, `docs/porting/state.md` 281, `docs/roadmap/skeleton.md` 94 and 96 (roadmap wording, Dickson's to agree), `docs/design/containment.md` 77 and 175, `books/dev/src/explanation/architecture.md` 120 to 127, `books/dev/src/reference/adr/0010-the-guardian.md` | | the `Held` stage and the hold for old children go; "a Core restart kills no reader" becomes its opposite; the clean shutdown's reason is kept for clean exits (change 18) |
| `docs/design/containment.md` | 28, 53, 62, 67 to 72, 74 to 79, 164, 166, 174, 207 | 1.5 and 1.6 lose the supervisor and speech process; 1.3 loses the registering worker and the worker's start panic; the exit codes of change 6 |
| `docs/design/rewrite/facts.md` | 32, 76, 80, 81, 91, 101, 105, 109 to 111, 143, 152, 153 | section 5's table |
| `docs/porting/state.md` | 102, 187, 255, 278 to 282 | the child, typestate and unassigned records; `InFront::App` without `integrity`; "The speech reducer" |
| ADR 0007 | 52, 120, 122, 157, 159, 162, 198 | the process list; `HeldView`; asks; a peer's end |
| `books/dev/src/explanation/architecture.md` | 38, 84, 85, 90 | the process list |
| `docs/roadmap/skeleton.md` | 8, 50, 51, 52, 95, 162, 178, 192, 197 | the launcher, the after-restart hold, the speech reducer |
| `docs/roadmap/speech-reducer.md` | 8, 10, 22, 23, 34, 46, 49, 50, 367 to 374, 597, 607, 612, 639 | the speech reducer in Core's process |
| `docs/design/rewrite/extensions-design.md` | 23, 42, 154, 217, 617 | hosts launched by Core's shell; `ToHost` |
| `docs/roadmap.md` 29, 155, 177; `docs/roadmap/extension-host.md` 5, 43; `installation.md` 18; `braille.md` 18; `security-model.md` 151, 244, 252 | | Core launches; scope unchanged |
| ADR 0006 41; glossary 308; `docs/porting/regressions/readme.md` 3, 15, 16; `test-coverage.md` 183 to 185; `ownership.md` 10, 24; `lints-and-unsafe.md` 34, 70; `rust-concurrency.md` 29, 47, 127; `performance.md` 260; crate guides `verbatim-core-rewrite.md` 345, 350, 396, 556, `verbatim-model.md` 347, 470, 472, `verbatim-uia.md` 409, `verbatim-reader-windows.md` | | the same rewording; the old crates' guides go with their crates |

Tests it replaces, each run on the old code first where it pins behaviour kept:

| Test | Pins | Becomes |
|---|---|---|
| `verbatim-core-rewrite/src/tests/peers.rs`: the start tests (`a_request_to_a_starting_peer_is_sent_at_its_ready` and five more), `an_applications_exit_lets_go_of_its_outpost` | the start through the supervisor | driven by `Launched` and the first `Ping`'s answer |
| `peers.rs`: the desktop follow's opening, `known`, the filters' changes, `a_listener_whose_watch_on_the_desktop_ends_is_run_again_once`, `a_new_listener_is_told_which_programs_core_knows` | the desktop follow | the registration `Barrier` at `Up`; Core's shell's watch; a listener exiting `StartFailed` run again |
| `peers.rs` `an_item_its_request_does_not_carry_is_refused` | the `Carrier` check | removed: such a message cannot be written; the round trip covers decoding |
| `tests/things.rs` 165, 198, 256, 278 | the supervisor's "not there" and `Started` | `Unopened`, `Launched` |
| the reducer's `programs`, `Told` and `app_name` (`Shared`, `Shared::app_name` and `Shared::item` in `reducer.rs`); `Applications.by_process`; `Tell.process`, `NodeWindow.process`, `ForegroundReport.process`, `ProgramOf::Owner` as pids | which run a pid named, and a window's program's name | the key and name in every message; `Applications.by_key` (change 19) |
| `ProcessKey { pid, created: Option<u64> }` (`peer/message.rs` 233 to 239) | a process, or one no one could open | `ProcessKey { Run(ProcessRun), Unopenable(Pid) }` |
| `an_utterance_queues_the_jobs_of_its_own_marks` and `a_dropped_marks_ticket_removes_its_record` in `tests/requests/records.rs`, `tests/results.rs` 77 to 85, `tests/stale_speech.rs` 61 to 63 | `Listen` items | `SpeechProgress` inputs |
| `Rig::name` in `tests/effects.rs`, `Rig::ready` in `tests/inputs.rs` and `kind` in `tests.rs` | the supervisor and speech children | the rig without them |
| `verbatim-model/src/peer/tests.rs` and the serde round trips | `ToPeer`, `Item`, `EndReason` | the pair types |
| `verbatim-scenario-replay` (`lib.rs` 153, 526, 560 to 573; `speaker.rs`) | answering `Serve`, `Listen` and the desktop follow | the pair types; kept compiling and passing only |
| `verbatim-outpost-logic-rewrite/tests/protocol.rs`, `verbatim-listener-logic-rewrite/tests/protocol/main.rs` | refusals of `Serve`, `Listen`, root steps in batches; the desktop follow; registrations through the registering worker | decoding by state; the registration `Barrier`; `Register` and `Registered` |
| `verbatim-reader-windows` worker start | the start panic | `StartFailed` |
| `verbatim-win32` `a_wait_ends_at_its_wake_or_a_process_exit` | a waiter's wake and exit | the thread-pool wait's test; `open_to_wait`'s half kept |
| `verbatim-core-rewrite` tests of `Fault::NoUnit` (and tests using it as a sample fault, which take another), the checks of a tell's cached values, `Defect::Plan` (`a_step_naming_another_plans_is_never_sent` in `tests/requests/references.rs`) | checks at the use | the parse's malformed answers; `Defect::Plan` from `NoPlace` |
| `verbatim-reader-rules-rewrite` `by_id` tests | a failed or refused check answered gone | answered `Failed` |
| legacy:old/verbatim-supervisor/tests | the old supervisor | deleted with the crate |

## 9. Decisions still Dickson's

Decided: the design approved; the guardian lets a dead Core's children shut down cleanly before it ends the job; every program named by its `ProcessKey` from the moment it enters Core.

Reported for him beside the figures: in the skeleton, a Core crash with a reader stuck in a hung application costs about 23 seconds of silence, against today's 13-second grace, accepted only until the product phase's 1-second shutdown limit brings it to 3 (change 18).

Recorded as Claude's (2026-12-07), for Dickson to reverse: readiness is the first `Ping`'s answer, checked at the end of every step; the reading mode stays a launch flag; `Open` inline on Core's thread; the backoff decided at the child's exit, the exit code logged; `ProgramGone`, the outpost's check of its run at `Assign` (review 8, M2); numeric bounds kept as `Batch::new` checks;  thread-pool waits by `CreateThreadpoolWait`; `Expect::Pid` dropped, since every program Core asks about has a key; `ProgramExited` carrying the `ProcessRun`; an application's non-finite range value left out of `Cached` and logged, not the tell refused; `NoPlace` in place of the sentinel; the guardian's 2-second bound on a terminated generation's exit, until measured; a peer's end queued at its child's exit in place of the owed `Replacement`; `Effect::Watch` written by the `Started` job in turn from Core's records; an outpost holding its program's handle and reading another process's window's key per answer; an `Unopenable` record ended by a `Process` of an opened run of its id; the pool as a map of its own; the GUI rule stated, not its messages.
