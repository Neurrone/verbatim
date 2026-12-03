# The state plan

Part of [the porting guide](readme.md). Every record the rewrite plans, process by process, with its Rust shape, so a porter uses the planned record instead of inventing one. The shapes come from the inventory and shapes studies of 2026-12-03 (Claude, 2026-12-03, under Dickson's rules of that date); a shape changes here first, by a reviewed edit, and then in code.

Every fact's one owner, its writers and readers, in every process, and the decisions made outside Core's running job, are tabled in [the fact tables](../design/rewrite/facts.md); a record added here gets its row there.

## The rules

- A job reads and changes Core's state only through `cx.read` and `cx.apply`. Only the running job writes Core's records; out of turn only the driver writes, and only its own records: tickets, timers, peer links and generations and their ends, and the queue's arrival bookkeeping, the key line among it ([the design](../design/rewrite/design.md#cores-state), Dickson, 2026-12-04).
- An answer to a request a record owns, a due a record holds, and an item of an utterance a record awaits each queue one wake naming the record and carrying what woke it: the request with its outcome, the timer, or the utterance with its item. At its turn the record's `wake` job matches the record on its current variant and takes the outcome from the wake when the variant still holds that request or timer, `call.take(wake)` or `due.take_fired(wake)`; a variant left meanwhile dropped its ticket or due, so the wake finds nothing (Claude, 2026-12-04). A tell, a key, a foreground or lock change, a speech mark and an utterance's ending are entries, applied in turn.
- Two monitors are the exception: the focused terminal's reading state and, from the extensions phase, an extension instance's call lane. Each is the only writer of its own state, out of turn, through its handler; jobs read it, and tell it something only with `core.tell(monitor, input)`. A port never adds a monitor: a new one is a ruling of Dickson's.
- Each owner's record puts its lifecycle outermost, as one enum, and each variant holds the fields valid in it. A record with no lifecycle is one struct. Leaving a variant drops everything in it, so no owner has a second map, a second record or a pair of entries to keep in step (Claude, 2026-12-03).
- A request in flight lives in the variant that awaits it, as a `Call` holding its ticket. Leaving the variant drops the ticket, and the drop cancels the request at its peer and resolves its `Out` half, so nothing pairs a variant with its call. Who may own a request is stated once, in the design's ["Who owns a request"](../design/rewrite/design.md#who-owns-a-request). The request's lifecycle (the ask, the ticket and its endings) is Core's one shared mechanism, in `machinery/`; a feature never writes its own.
- A `Due` lives inside the variant that waits for it. In Core it is made by `due_in(delay, key)` from the step's `now()`, `key` being the record's `RecordKey`, and dropping it cancels its timer. The driver alone judges that it fired, and its wake takes it with `due.take_fired(wake)`; the wake is never dropped or ended before its turn.
- One fact, one version. A fact that is both committed and in flight keeps its in-flight version in the queue, read by predicate, as NVDA's `isPendingEvents` reads its queue; a record never keeps a second, observed copy beside the committed one.
- A fact about the focused control is a field of that control's `FocusKind` variant, replaced whole at the next commit. The test for a new field there: it is true of the focused control only; otherwise it belongs to another record.
- One owner and one representation per fact. Before adding a field, find the record that owns the fact; read it there or pass it in. A field that would copy a fact another record owns is not written. The state ledger (`xtask/src/ledger.rs`, its baseline in `xtask/ownership-baseline/state-ledger.txt`) lists every field of every root with its category, and a new root's fields admit no `known-copy`; classify each new field there when you add it.
- A lifecycle is one enum whose variants carry the data valid in them, never flags, optional fields or stamps beside it. `Option<T>` stays only where `None` is a genuine value that is neither a lifecycle stage nor a miss; a `bool` stays only where it is orthogonal to every enum beside it, and even then a two-variant enum with names reads better.
- No valid-looking value stands for "missing", "failed" or "not supported". A miss gets a named variant at the boundary where it is parsed.
- Every record derives `NamesIds`, so the held view sees every id it names; ids are held only as `Named<Id>` in records and `IdRef` in a job.
- Records are sealed: private fields, data-carrying enums private to their module, named transitions, one `fixture` constructor per record module.

## Shared shapes

Library types every record uses, shaped once. Use them rather than writing their fields again.

```rust
struct Due { timer: TimerNumber }                           // a one-shot timer, only inside the variant that waits for it; dropping it cancels the timer
enum Window<T> { Closed, Open { since: Instant, value: T } } // a time window
enum Debounce<T> { Idle, Pending { latest: T, due: Due } }  // the newest value and when it fires
enum LastReported<T> { Never, Was(T) }                      // "never reported" is a variant, not a default
enum Tally { None, Last { script: ScriptId, at: Instant, count: NonZeroU8 } } // repeated presses
struct Call<A> { ticket: Ticket<A> }                        // a request in flight, inside the variant that awaits it; its outcome arrives in a wake, taken by take(wake)
```

A node's states keep only independent facts: one optional check state and one optional expansion state (Dickson, 2026-10-28), the expansion `Expanded`, `Collapsed` or `ExpandedAndCollapsed`, the third written only by the MSAA reader and spoken "expanded collapsed" as NVDA does (Dickson, 2026-11-09).

A record's wake takes its answer from the variant that holds the `Call` and moves the record on in the same transition.

## Core: the focus

The committed focus, created by the first commit:

```rust
enum Started { Starting, Running(Versions) }   // no "no focus yet" value stands in
enum Committed {
    Live(Box<Focus>),
    Detached { copied: CopiedLine, kind: FocusKind },   // after the outpost's generation ended: no ids
    Sleeping { restore: Box<Committed> },               // on the secure desktop; takes Live or Detached only
}
struct Focus { node: Named<NodeId>, line: Line, ids: FocusIds, kind: FocusKind }
enum FocusKind {
    Edit(EditFacts),
    Document(DocumentFacts),       // classic Word, the office phase
    TreeItem(TreeFacts),
    Terminal(TerminalHandle),
    Other,
}
struct EditFacts { selection: Selection, ime: Ime, protection: Protection }
enum Selection { NotDetecting, Detecting { last: Baseline, anchored: AnchorEnd, since_last: Content } }
enum AnchorEnd { Start, End }
enum Content { Unchanged, Changed }
enum Ime { Closed, Open { composition: Composition, candidates: Candidates } }   // the input method's state, changed by its tells in turn
enum Composition { None, Composing(Text) }
enum Candidates { Hidden, Shown(List) }
enum Protection { Plain, Protected }   // a latch: Plain to Protected only, as editableText's protected flag
struct DocumentFacts { selection: Selection, caret_report: CaretReport }
enum CaretReport { SkipIfUnchanged { last: Baseline }, ForceNext }
struct TreeFacts { announced: LastReported<TreeStates> }
```

- Each `FocusKind` variant's struct is owned by its feature's folder (`EditFacts` by `editable_text`, `TreeFacts` by the tree view's feature, `DocumentFacts` by the Word module), so a feature adds a field to its own struct, never a variant of `Committed`.
- A focus not yet committed (today's `postponed`) belongs to the job that holds it, not beside the committed value.

The last queued focus is the queue's arrival bookkeeping ("Core: the queue"), written by the driver as each focus tell arrives, as NVDA writes its `lastQueuedFocusObject` at queueing. It is a fact apart from the committed focus, as NVDA keeps the two apart: they can differ, each rule names which one it judges ([the focus idioms](idioms-focus.md)), and the committed focus keeps no copy of it. Its token stays held at the listener through `NamesIds`, after the entry that read it has ended, for the duplicate test.

Focus speech: one map, `BTreeMap<UtteranceId, FocusTag>`, the tag being each focus utterance's subject, its had-focus mark and its ancestors. The job adds an entry at its `Say`; the utterance's ending, an item of the speech process's `Listen` request that every utterance gets once, spoken or dropped, queues the record's wake, which removes it in turn. Its one effect is named `Cull`.

## Core: feature records

- The navigator:
  ```rust
  enum Navigator { FollowingFocus, At(Review) }
  struct Review { node: Named<NodeId>, point: Point }
  enum Point { Object, Text { range: HeldRange, column: Column, mode: ReviewMode, rebuild: Rebuild } }   // Object: NVDA's unset review position; HeldRange, Column and Rebuild: the text interface's (docs/design/rewrite/text-interface.md)
  ```
  The navigator saved at the lock lives in `Foreground`'s `Lock::Locked` ("Core: records outside `Application`"), so the lock and what it saved are one value.
  The annotation origin is a `Tally` with a `LastReported<usize>`.
  The navigator's point changes by the text interface's rules ("Records, lifecycles and states" there): following the caret sets `Object`, and the column is kept by line moves only.
- The start marker: `None | Marked { at: HeldRange } | Selected { at: HeldRange, range: HeldRange }`.
- Say-all, its node, its reader position and its utterances in flight inside the variant that awaits them:
  ```rust
  enum SayAll {
      Never,
      Idle(LastRun),
      Running { mode: Mode, node: Named<NodeId>, reader: HeldRange, caret: Follows, trigger: Trigger, held: Held, spoken: BTreeMap<UtteranceId, Units> },
      Finishing { last_run: LastRun, node: Named<NodeId>, spoken: BTreeMap<UtteranceId, Units> },
  }
  struct Units(Vec<(Mark, HeldRange)>)   // the utterance's units not yet reached, each range under its speech mark: one utterance may carry several units
  struct Held(Vec<(HeldRange, String)>)   // the units speaking without pauses holds back, each with its text not yet sent; at most 10, NVDA's MAX_BUFFERED_LINES
  struct LastRun { mode: Mode, from: StartedFrom }
  enum StartedFrom { Script, Other }
  enum Follows { MovesCaret, ReviewOnly }
  enum Trigger { NotEntered, Entered(ProfileId) }
  ```
  A speech mark or an utterance's ending queues say-all's wake, carrying its utterance and the item; one that names no utterance of the current variant changes nothing, so a mark from a stopped run cannot move a new run's caret. A mark takes the units up to it from its utterance's entry and moves the caret, or the review position, to the last of them. The read is the `SayAllRead` job's (stage `say_all.read`), whose request its running entry owns: a key's cut, a queued job, stops say-all, and a read answered after the run left `Running` changes nothing.
- Menus: `None | Noted { prev_focus } | FakeFocusDue { due: Due }`.
- The typed word: `Empty | Word(NonEmptyString)`; typed-character suppression is a `Window<NonZeroU32>`.
- The terminal flood policy has no record: "lines in full, or N lines skipped past 30" is a function of one read's output, and the held typing's 300 ms is a `Due` in the terminal's reading state.
- Profiles: `Manual: None | Named` and a trigger's `Active | Suspended`; the active stack is derived, never stored. Per-profile speech values are the speech process's.
- Settings: the file parses into `enum Loaded { File(Config), Missing, Unreadable(ParseError) }`; a key absent from the file is the schema's stated default, chosen by the schema, never by the reader of the value.
- The press tally: a `Tally`, written at the command job's start.
- Extensions:
  ```rust
  enum Extension {
      Loading,
      RulesReady { version: Version, rules: Rules },
      Active { current: Loaded, reload: Reload, breaker: Window<Failures>, origin: Origin },
      Failed { reason: LoadError },
      Disabled { by: DisabledBy },
  }
  enum Reload { None, HaveRules(Rules), HaveCode(Code) }
  enum Origin { BuiltIn { turned_off: BTreeSet<ModuleId> }, Installed }
  enum DisabledBy { User, Breaker }
  ```
- The screen curtain: `Off | AwaitingWarning { span, dialog } | On { span } | Failed { told }`, with `enum Span { Session, UntilRestart }` and `enum Told { NotYet, Told }`; its double press is a `Tally`.
- Recognition: `Idle | Recognizing { call: Call<RecogResult> } | Showing { result, refresh: Due }`.
- Remote: the link and the leader's choices are one value, `Link` ("Core: records outside `Application`"), the leader's choices inside `Role::Leader`.
- Maths: `Inactive | Interacting { source, document }`.
- Braille: `Main { blink: Blink, scroll: AutoScroll } | Message { until: Due, key }`, with `enum Blink { Off, On { next: Due } }` and `enum AutoScroll { Off, Running { next: Due } }`; braille input `Empty | Composing { dots: Cells, window: Window<()> }`.
- Plain last reported values (cell memory as `LastReported<Cell { table, row, column }>`, the last tree level, table memory, pass-through, Excel's formatting): each a `LastReported<T>`.
- Time windows (the toast, the live region, Visual Studio's tool tip): each a `Window<T>`, written in turn at the job's run.
- One-shot timers (the desktop name, the lock key report, the move to the parent document, the spelling sound, the elements list, the cursor shape): each a `Due` inside the variant that waits.
- Table navigation's expectation: `enum Expecting { Nothing, TableMove { from: Cell, due: Due } }`.

## Core: `Application`, one per process

Created only with its identity by the listener's `Process` item, so identity is never optional, and dropped at its `ProcessExited` item, which is its lifecycle: one struct, each per-feature fact one map.

```rust
struct Application {
    identity: Identity,
    serving: Serving<()>,                        // Core's view; the link and its generation are the driver's (below)
    sleep: Sleep,                                // enum Sleep { Awake, Asleep }
    accepted: AcceptedEvents,
    hung: Hung,
    terminals: Terminals,                        // the mirror, plus the focused terminal's reading, a monitor
    backends: BTreeMap<WindowHandle, Backend>,
    bars: BTreeMap<RuntimeId, Bar>,
    docs: BTreeMap<DocId, Document>,
    instances: BTreeMap<Layer, Instance>,        // each instance's call lane a monitor, from the extensions phase
}
enum Serving<Extra> { Served(Extra), WaitingOut { until: Due } }   // the listener's, an application's and a host's one serving lifecycle, moved in turn
// the driver's own record, in machinery/, keyed by the peer's address and moved out of turn by Started, Ready and the peer's end
enum Link { Starting { pid: Started, waiting: Vec<Out> }, Up(Generation) }   // waiting: the Out halves of requests asked before Ready
enum Started { NotYet, Pid(Pid) }
```

- Hung windows: `enum Hung { Responding, Stalled { windows: NonEmpty<WindowHandle>, since: Instant, check: Due, sound: Sound } }` with `enum Sound { Owed, Played }`.
- A window's backend verdict: `enum Backend { Probed { by: Api, at: Instant }, ProbeFailed { at: Instant, error: ProbeError } }`; a window not probed has no entry. The verdict rides on the tell its probe was made for and is written by that tell's job, in turn; the listener's `probes` record only which probes it has begun.
- The terminal's reading state, a request owner and a monitor, written only by its handler (the design's "Core's state"). The monitor holds the focused terminal's model with it, moved to it by the commit with `core.tell` and given back by a job it pushes; every other model is its `Application`'s, inserted and evicted in turn:
  ```rust
  enum Reading {
      Baselining { read: Call<Baseline>, follow: FollowState },
      Idle { follow: FollowState },
      Reading { read: Call<Output>, since: Instant, told: Told },
      Holding { group_last: Instant, told: Told, typing: Due },
      Released { read: Call<Output>, owed: Owed },
  }
  enum Told { Nothing, Since(Position) }
  enum FollowState { Asking(Ticket<..>), Following { token: Named<Token>, resent: Resent } }
  enum Resent { Not, Once }
  ```
  The shape of `Owed` is open (Claude's, ADR 0007, "Limits"); write it as `TODO(port)` until it is decided. The terminal models' cap of 16 across applications is a count at insertion, not a stored counter.
- A classic progress bar, one entry per bar: `struct Bar { reported: LastReported<Percent> }`; its value change is a queued tell whose job reads the bar at its turn (Dickson, 2026-12-04).
- The browse document, one entry per document, its lifecycle nested so its variants do not multiply:
  ```rust
  enum Document {
      Loading { read: Call<Tree>, progress: Progress, kind: LoadKind },
      Presented { state: DocState, changes: Standing, reload: Reload },
      Failed { error: LoadError },
  }
  enum Progress { Quiet { due: Due }, Announced }   // "Loading document" after 1 s
  enum LoadKind { Initial(Expectation), Reload }
  enum Reload { No, Asked(Call<Tree>) }
  struct DocState { mode: Mode, memory: Memory, selection: SelectionMode, expecting: Expecting, table: TableMemory, scroll: Window<()> }
  enum Mode { Browse, Focus(Why) }
  enum Why { Auto, Sticky }
  enum SelectionMode { Virtual, Native }
  struct Memory { entering: Entering, last_move: LastMove }
  ```
  Provisional until the browse document's design.
- The extension instance, one entry per layer, its call lane a monitor and its calls' tickets inside its variants, as the extensions design's section 6 gives it: `Closed | Pending { due: NonEmpty<Due> } | Open { .. } | Draining { .. }`, with `enum Lane { Free, Running(CallState) }`, `enum CallState { Live(Address), Cancelled }`, and the list dialog's `None | Held | Open`. A choice kept per layer, such as which module claims it, is a field of the entry, never a second map.

## Core: records outside `Application`

```rust
struct Foreground { window: WindowHandle, owner: Owner, kind: InFront }
enum Owner { Process(Pid), Unknown(QueryError) }
enum InFront { App { integrity: Integrity }, Console { host: Pid }, Ghost { stands_for: WindowHandle }, Plain(PlainFacts) }
enum Integrity { Level(u32), Unreadable(QueryError) }
enum InputDesktop { User, Other { return_check: Due } }
enum Lock { Unlocked, Locked { since: Instant, saved: Navigator } }   // the navigator saved at the lock, restored at the unlock

enum Stroke { Held { passing: Passing }, Deferred { state: Pressed } }
enum Passing { Kept { release: Due }, Passed { to: PassedTo } }   // Kept: its 150 ms release, from the press, fired by the driver whatever the front
enum PassedTo { App, Terminal(TerminalKey) }

enum Link { Off, Connecting { attempts: NonZeroU32, retry: Due }, Connected { id: ConnId, role: Role }, CertificateRefused { fingerprint: Fingerprint } }
enum Role { Leader { control: Control, muted: Muted }, Follower }
enum Control { Local, Remote }
```

- The key line, its `Stroke`s and say-all's modifier carry-over, is the driver's own record, the queue's arrival bookkeeping for input, written out of turn as keys arrive and a held stroke's 150 ms release fires, and when a job passes a key with `core.pass` (Dickson, 2026-12-04; [the design](../design/rewrite/design.md#core)). Core's process is the one sender of every key; a stroke goes with every transition deferred behind it up to the next unsent held stroke, in one `SendInput`.
- Core's own integrity level is read once at start, not per foreground.
- The mouse: `LastReported<Point>`. The hook view: a publication carrying the version of Core's records it was computed from.

## Core: the queue

One front by construction:

```rust
struct Queue { waiting: VecDeque<Waiting>, front: Front, paused: Vec<Paused>, menu: MenuSlot, last_queued: LastQueuedFocus }
enum Waiting { Arrived(Job), Wake(Wake) }   // Wake: the machinery's own entry, seen by no feature hook
struct Wake { key: RecordKey, cause: WakeCause }
enum WakeCause { Answered { request: RequestNumber, outcome: Outcome }, Fired(TimerNumber), Spoken { utterance: UtteranceId, item: SpeechItem } }
struct Paused { job: JobId, runs_left: u32 }   // a job that asked to run what's pending, its future held by the driver; runs_left starts at the entries waiting plus one, as NVDA's flushQueue; resumes when it is spent or the line is empty
enum Front { Empty, Running { job: JobId, stage: FrontStage } }
enum LastQueuedFocus { None, Told { token: Named<Token>, place: Place, role: Role, since: Fence } }   // NVDA's lastQueuedFocusObject, written at arrival
enum FrontStage { Computing, Asking { stage: Stage, call: Ticket<..> }, Applying }   // the end causes are stage.ends_on()
enum MenuSlot { Empty, Held(Job) }
```

The caps are constants and the pending counts are predicates over `waiting`; each job also has its ids record, an ordinary sealed record. "Run what's pending" pushes the running job on `paused` with its count of runs, the entries waiting then plus one; the head of the line runs that many times while the line is not empty, and the paused job resumes before anything else once they have ended, as NVDA's nested pump does ([the design](../design/rewrite/design.md#cores-queue-and-its-async-rules)). `last_queued` is the driver's arrival bookkeeping, the one record it writes in `Queue` out of turn besides the line itself.

## Core's process: its other roots

- The hook machine: `enum Sticky { Off, Latched, Locked }`; `enum PassThrough { Off, Next(NonZeroU32) }`; the number of the newest key it reported. It keeps no line of held keys: whether a held stroke is unsent is `Keys`', which the published view carries with the newest key number Core has taken ([the design](../design/rewrite/design.md#core)).
- The GUI: `enum Gui { Running { menu: Up, settings: Open, shell_list: ShellList, boxes: Vec<BoxId> }, ShuttingDown }`; the box count is `boxes.len()`. `shell_list` is the list dialog's own state, its window and the row chosen, told to Core when the user chooses; the walk, its items and the click are the shell list's record in `Features` ([the design](../design/rewrite/design.md#who-owns-a-request)).
- The overlay: a rectangle per context.
- The updater: `enum Updater { Waiting { next: Due }, Checking { job: JobId }, Downloading { job: JobId, version: Version }, Ready { file: PathBuf }, Failed { error: UpdateError, next: Due } }`.

## The listener

- The desktop follow: a `Following { number, filters, next_item }` among the listener's requests, one per listener generation, its `filters` and registration updated in place by a later `Follow` of the desktop, whose own request is answered at once.
- `registration: Unregistered | Registering { job } | Registered | Failed { error }`.
- `PendingForeground: Idle | Holding { window: WindowHandle, until: Due, held: NonEmpty<Tell> }`.
- `ListenedApp`, one per process: `target: Waitable(handle) | Unwaitable { created }`; two `WorkerSlot`s, `Idle(gen) | Busy { gen, job, since } | Abandoned { gen, since, replacement }`; tokens, each with `enum TokenFor { Focus, Other }`; custom property ids `Resolved(PropertyId) | Unavailable(RegisterError)`, so UI Automation's id 0 never stands in; `probes`, the probes begun in the last half second; `coalesce` as a `Debounce`, which also coalesces hung-window reports by window; the console thread map; identity.

## An outpost

- The root's life: `enum Life { Serving, Releasing { until: Due }, Stopping { reason: StopReason } }`.
- `Request: Queued | Running | Withdrawn | Waiting | Following`, with `opened`'s registrations `Asked | Made | Removed`.
- An element:
  ```rust
  enum Element { Live { node, runtime_id, window, route, backing: Backing, sent: Sent, text: Text }, Lost { node } }
  enum Sent { NotYet, At(Position) }
  enum Text { NotText, Unread, Read(TextObjects) }
  ```
  A `Lost` element has no backing, so no job can name its dead arena.
- `Backing: Worker { slot, arena_id } | Helper { helper_gen, id } | ObjectModel { source, id }`.
- The injection helper: `HelperSlot: NotWanted | Loading { job } | Ready(HelperGen) | Refused(InjectError)`.
- Step answers name every miss ([Asking the readers](readers.md)).

## Hosts

- An extension host's lane: `Idle | Computing { call } | Suspended { call, wants } | Importing { call }`.
- A braille driver host: `Idle | Writing { job } | AwaitingAck { until: Due, next: Option<Cells> }`; `next` is a genuine optional value.

## The speech process

One root, one current utterance by type:

```rust
struct SpeechRoot { queues: [VecDeque<Utterance>; PRIORITIES], output: Output, synth: Synth, settings: SpeechSettings, ducking: Ducking }
enum Output {
    Silent,
    Speaking { current: Current, preempted: BTreeMap<Priority, Resume> },
    Paused { current: Current, preempted: BTreeMap<Priority, Resume> },
    WaitingForDuck { next: Current, preempted: BTreeMap<Priority, Resume> },
}
struct Current { priority: Priority, utterance: UtteranceId, from: FromMark, source: Source }
enum FromMark { Start, Mark(MarkId) }
enum Source { Local, Remote(ConnId) }
enum Synth { Starting { trying: DriverId, left: Vec<DriverId> }, Running { driver: DriverId, applied: Applied }, Failed { tried: NonEmpty<(DriverId, StartError)> } }
enum Ducking { Off, Ducking, Ducked, Releasing { due: Due } }
```

- Its messages to Core are the items of the `Listen` request Core opens on it for its life, `Mark { utterance, mark }` and `Ended { utterance }` (the design's "Items"). Every utterance Core sent gets exactly one `Ended`, spoken or dropped by a cut, a `Cull` or a fence; an ending removes the utterance here, and ended utterances are not kept.
- Speech settings, two versions named apart: `wanted: BTreeMap<ProfileId, Values>`, what the user set per profile, and the running driver's applied values, each `enum Applied<T> { Accepted(T), Refused { wanted: T, kept: T }, Unsupported }`. The settings ring's position is `enum Ring { At(SettingId) }`, never "none".
- The last reported language: `LastReported<Lang>`.

## The supervisor

- The root's life: `enum Life { Running, Idle(IdleStage), ShuttingDown { reply: Sender<ShutdownSummary> } }`.
- `Child.stage: Held | Launching | Running { process, writer }`, `Held` while its kind's old children still run ([the guardian](../design/guardian.md), section 7); a fault is the reason in the child's ending, not a field.
- A spare: `Starting { since } | Ready { heard: Due } | BackingOff { until: Due, failures: NonZeroU32 }`, the supervisor probing a silent spare itself.

## Invariants no type holds

Each is kept by an owner's end, an id checked on arrival, one in-turn transition, or a simulator invariant, never by a lookup that can silently miss. Each stays for the reason given; the lifecycle-outermost rule and queue first removed the rest.

- A request in flight names a live peer generation: the peer's end consumes its `Generation` and answers each ticket `Ended`. It stays because a request has two owners, the asker and the peer, in two records.
- Every id a record names belongs to its peer's current generation; an ask naming an ended one is answered "not there" by Core. It stays because records outlive the peer generations whose ids they name.
- A running outpost request's slot and generation are the slot's `Busy` generation, by the completion's stamp. It stays because a worker's completion crosses threads.
- `Preempted` resumes only priorities below the current one, an order between values no variant can state.
- `Protection` moves only from `Plain` to `Protected` within one committed focus, a rule on transitions rather than on states.
- A `Pending` extension instance exists only while its extension is `RulesReady`. It stays because the extension and the application are different owners.
- The terminal-model cap of 16, by a count at insertion, since the models belong to several applications.

## Where variants would multiply

Nest enums inside the feature module that owns them, as `FocusKind` does: the browse document's `DocState` (11 variants nested against 48 flat), `Application`'s per-feature entries, the speech settings as maps of `Applied<T>`, and the extension instance's four nested enums. If `Output` gains variants, move `preempted` into a struct beside a `Playing | Paused | WaitingForDuck` state so it is written once.

## Not yet shaped

The sound split, the Remote transport's root and the injection helper's reducer have no design; a port that needs one stops and reports rather than shaping it alone.
