# The state plan

Part of [the porting guide](readme.md). Every record the rewrite plans, process by process, with its Rust shape and the half it belongs to, so a porter uses the planned record instead of inventing one. The shapes come from the inventory and shapes studies of 2026-12-03 (Claude, 2026-12-03, under Dickson's rules of that date); a shape changes here first, by a reviewed edit, and then in code.

## The rules

- A job reads and changes Core's state only through `cx.read` and `cx.apply`. `decided` holds values Core chose by running a job and is changed only by the running job. `observed` holds Core's latest picture of the outside world and Core's own requests in flight.
- An input handled out of turn (a tell, an answer, a due time in an observed lifecycle, a peer's end) may change `observed`, queue a job, or end an owner, and nothing else. Its handler receives a view that reaches observed records whole and only the `Observed` fields of decided ones, so the compiler refuses a decided write out of turn.
- Each owner's record puts its lifecycle outermost, as one enum, and each variant holds the fields valid in it. A lifecycle belongs to one half: it is decided when only jobs change its variant, observed when out-of-turn inputs do. A decided lifecycle's variants hold its decided fields plainly and its observed ones marked `Observed<T>`; an observed lifecycle holds no decided field. A record with no lifecycle is one struct whose fields are marked `Decided<T>` or `Observed<T>`. Leaving a variant drops everything in it, so no owner has a second map, a second record or a pair of entries to keep in step (Claude, 2026-12-03).
- A request in flight lives in the variant that awaits it, as a `Call` holding its ticket. Leaving the variant drops the ticket, and the drop cancels the request at its peer and resolves its `Out` half, so nothing pairs a variant with its call. Who may own a request is stated once, in the design's ["Who owns a request"](../design/rewrite/design.md#who-owns-a-request). The request's lifecycle (the ask, the ticket and its endings) is Core's one shared mechanism, in `machinery/`; a feature never writes its own.
- A `Due` lives inside the variant that waits for it. A due in a decided lifecycle fires as a queued job, which at its turn matches on the record's current variant and acts only if that variant holds a due whose time has come; a variant left or replaced meanwhile holds none, or a later one, so the job carries no stamp. A due in an observed lifecycle (a held key's release, the hung check, the input desktop's return) fires out of turn and writes only `observed`.
- A fact about the focused control is a field of that control's `FocusKind` variant, replaced whole at the next commit. The test for a new field there: it is true of the focused control only; otherwise it belongs to another record.
- One owner and one representation per fact. Before adding a field, find the record that owns the fact; read it there or pass it in. A field that would copy a fact another record owns is not written. The state ledger (`xtask/src/ledger.rs`, its baseline in `xtask/ownership-baseline/state-ledger.txt`) lists every field of every root with its category, and a new root's fields admit no `known-copy`; classify each new field there when you add it.
- A lifecycle is one enum whose variants carry the data valid in them, never flags, optional fields or stamps beside it. `Option<T>` stays only where `None` is a genuine value that is neither a lifecycle stage nor a miss; a `bool` stays only where it is orthogonal to every enum beside it, and even then a two-variant enum with names reads better.
- No valid-looking value stands for "missing", "failed" or "not supported". A miss gets a named variant at the boundary where it is parsed.
- Every record derives `NamesIds`, so the held view sees every id it names; ids are held only as `Named<Id>` in records and `IdRef` in a job.
- Records are sealed: private fields, data-carrying enums private to their module, named transitions, one `fixture` constructor per record module.

## Shared shapes

Library types every record uses, shaped once. Use them rather than writing their fields again.

```rust
struct Due { at: Instant }                                  // a one-shot timer, only inside the variant that waits for it
enum Window<T> { Closed, Open { since: Instant, value: T } } // a time window
enum Debounce<T> { Idle, Pending { latest: T, due: Due } }  // the newest value and when it fires
enum LastReported<T> { Never, Was(T) }                      // "never reported" is a variant, not a default
enum Tally { None, Last { script: ScriptId, at: Instant, count: NonZeroU8 } } // repeated presses
enum Call<A> { Out(Ticket<A>), Answered(A) }                // a request in flight, inside the variant that awaits it
struct Decided<T>(T);                                       // a field only the running job changes
struct Observed<T>(T);                                      // a field out-of-turn input may change
```

A node's states keep only independent facts: one optional check state and one optional expansion state (Dickson, 2026-10-28), the expansion `Expanded`, `Collapsed` or `ExpandedAndCollapsed`, the third written only by the MSAA reader and spoken "expanded collapsed" as NVDA does (Dickson, 2026-11-09).

An answer moves its `Call` from `Out` to `Answered` and queues the job that acts on it; the job, at its turn, takes the answer and moves the record on.

## Core: the focus

The committed focus, `decided`, created by the first commit:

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
enum Ime { Idle, Composing(Composition) }
enum Protection { Plain, Protected }   // a latch: Plain to Protected only, as editableText's protected flag
struct DocumentFacts { selection: Selection, caret_report: CaretReport }
enum CaretReport { SkipIfUnchanged { last: Baseline }, ForceNext }
struct TreeFacts { announced: LastReported<TreeStates> }
```

- Each `FocusKind` variant's struct is owned by its feature's folder (`EditFacts` by `editable_text`, `TreeFacts` by the tree view's feature, `DocumentFacts` by the Word module), so a feature adds a field to its own struct, never a variant of `Committed`.
- A focus not yet committed (today's `postponed`) belongs to the job that holds it, not beside the committed value.

The readers' last focus, `observed`, its own record, replaced whole by each focus tell. It is a fact apart from the committed focus, as NVDA keeps its last queued focus apart from its focus object: the two can differ, each rule names which one it judges ([the focus idioms](idioms-focus.md)), and the committed focus keeps no copy of it. Its token stays held at the listener through `NamesIds`, after the entry that read it has ended, for the duplicate test. This is the one statement of its shape; the design points here.

```rust
struct LastTold { token: Named<Token>, place: Place, role: Role, since: Fence }
```

Focus speech: one `observed` map, `BTreeMap<UtteranceId, FocusTag>`, the tag being each focus utterance's subject, its had-focus mark and its ancestors. The job adds an entry at its `Say`; the speech process's report of the utterance's ending, an observed input and not a `Call` since the speech process is not a peer, removes it. Its one effect is named `Cull`.

## Core: feature records

- The navigator:
  ```rust
  enum Navigator { FollowingFocus, At(Review) }
  struct Review { node: Named<NodeId>, point: Point }
  enum Point { Object, Text { anchor: Named<Anchor>, mode: ReviewMode } }
  enum LockSave { Unlocked, Locked { saved: Navigator } }   // decided: the navigator saved at the lock, restored at the unlock
  ```
  `LockSave` stays beside `Foreground`'s observed `Lock` ("Invariants no type holds" says why).
  The annotation origin is a `Tally` with a `LastReported<usize>`.
- The start marker: `None | Marked { anchor } | Selected { anchor, range }`.
- Say-all, its reads and utterances in flight inside the variant that awaits them:
  ```rust
  enum SayAll {
      Never,
      Idle(LastRun),
      Running { mode: Mode, cursor: Cursor, caret: Follows, trigger: Trigger, read: Observed<Ahead>, spoken: Observed<BTreeMap<UtteranceId, Cursor>> },
      Finishing { last_run: LastRun, spoken: Observed<BTreeMap<UtteranceId, Cursor>> },
  }
  enum Ahead { Waiting, Asked(Call<Lines>) }
  struct LastRun { mode: Mode, from: StartedFrom }
  enum StartedFrom { Script, Other }
  enum Follows { MovesCaret, ReviewOnly }
  enum Trigger { NotEntered, Entered(ProfileId) }
  ```
  A speech mark or an utterance's ending is an observed input naming its utterance; one that names no utterance of the current variant changes nothing, so a mark from a stopped run cannot move a new run's cursor. Leaving `Running` drops its read's ticket.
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
- Recognition: `Idle | Recognizing { call: Observed<Call<RecogResult>> } | Showing { result, refresh: Due }`.
- Remote, the leader's choices: `enum Leading { No, Yes { conn: ConnId, control: Control, muted: Muted } }` with `enum Control { Local, Remote }`; the link is observed (below), and the pair stays ("Invariants no type holds").
- Maths: `Inactive | Interacting { source, document }`.
- Braille: `Main { blink: Blink, scroll: AutoScroll } | Message { until: Due, key }`, with `enum Blink { Off, On { next: Due } }` and `enum AutoScroll { Off, Running { next: Due } }`; braille input `Empty | Composing { dots: Cells, window: Window<()> }`.
- Plain last reported values (cell memory as `LastReported<Cell { table, row, column }>`, the last tree level, table memory, pass-through, Excel's formatting): each a `LastReported<T>`.
- Time windows (the toast, the live region, Visual Studio's tool tip): each a `Window<T>`, written in turn at the job's run.
- One-shot timers (the desktop name, the lock key report, the move to the parent document, the spelling sound, the elements list, the cursor shape): each a `Due` inside the variant that waits.
- Table navigation's expectation: `enum Expecting { Nothing, TableMove { from: Cell, due: Due } }`.

## Core: `Application`, one per process

Created only with its identity, so identity is never optional, and dropped at the process's exit, which is its lifecycle: one struct, each per-feature fact one map whose entry holds both halves.

```rust
struct Application {
    identity: Identity,
    serving: Observed<Serving>,
    sleep: Decided<Sleep>,                       // enum Sleep { Awake, Asleep }
    accepted: Decided<AcceptedEvents>,
    hung: Observed<Hung>,
    terminals: Observed<Terminals>,              // the mirror, plus the focused terminal's reading
    backends: Observed<BTreeMap<WindowHandle, Backend>>,
    ime: Observed<ImeTold>,
    bars: BTreeMap<RuntimeId, Bar>,
    docs: BTreeMap<DocId, Document>,
    instances: Observed<BTreeMap<Layer, Instance>>,
}
enum Serving { Asked { waiting: Vec<Ticket<..>> }, Starting { waiting: Vec<Ticket<..>> }, Ready(Generation), WaitingOut { until: Due } }
```

- Hung windows: `enum Hung { Responding, Stalled { windows: NonEmpty<WindowHandle>, since: Instant, check: Due, sound: Sound } }` with `enum Sound { Owed, Played }`.
- A window's backend verdict: `enum Backend { Probed { by: Api, at: Instant }, ProbeFailed { at: Instant, error: ProbeError } }`; a window not probed has no entry.
- The IME as told: `enum ImeTold { Closed, Open { composition: Composition, candidates: Candidates } }`, with `enum Composition { None, Composing(Text) }` and `enum Candidates { Hidden, Shown(List) }`. The committed focus's `Ime` is the decided version, updated only by a job pushed from this one; the pair stays ("Invariants no type holds").
- The terminal's reading state, a request owner:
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
- A classic progress bar, one entry per bar: `struct Bar { reported: Decided<LastReported<Percent>>, read: Observed<BarRead> }`, with `enum BarRead { Idle, Asked(Call<Percent>), Marked(Call<Percent>) }`.
- The browse document, one entry per document, its lifecycle decided and nested so its variants do not multiply:
  ```rust
  enum Document {
      Loading { read: Observed<Call<Tree>>, progress: Progress, kind: LoadKind },
      Presented { state: DocState, changes: Observed<Standing>, reload: Observed<Reload> },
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
- The extension instance, one entry per layer, its lifecycle observed and its calls' tickets inside its variants, as the extensions design's section 6 gives it: `Closed | Pending { due: NonEmpty<Due> } | Open { .. } | Draining { .. }`, with `enum Lane { Free, Running(CallState) }`, `enum CallState { Live(Address), Cancelled }`, and the list dialog's `None | Held | Open`. A choice kept per layer, such as which module claims it, is a field of the entry, never a second map.

## Core: observed records outside `Application`

```rust
struct Foreground { window: WindowHandle, owner: Owner, kind: InFront }
enum Owner { Process(Pid), Unknown(QueryError) }
enum InFront { App { integrity: Integrity }, Console { host: Pid }, Ghost { stands_for: WindowHandle }, Plain(PlainFacts) }
enum Integrity { Level(u32), Unreadable(QueryError) }
enum InputDesktop { User, Other { return_check: Due } }
enum Lock { Unlocked, Locked { since: Instant } }

enum Stroke { Held { release: Release, passing: Passing }, Deferred { state: Pressed } }
enum Release { Down, Up { due: Due } }
enum Passing { Kept, Passed { to: PassedTo } }
enum PassedTo { App, Terminal(TerminalKey) }

enum Link { Off, Connecting { attempts: NonZeroU32, retry: Due }, Connected { id: ConnId, role: Role }, CertificateRefused { fingerprint: Fingerprint } }
enum Role { Leader, Follower }
```

- Core's own integrity level is read once at start, not per foreground.
- The mouse: `LastReported<Point>`. The hook view: a publication carrying the version of Core's records it was computed from.

## Core: the queue

One front by construction:

```rust
struct Queue { waiting: VecDeque<Waiting>, front: Front, menu: MenuSlot }
enum Waiting { Arrived(Job), Paused(JobId) }   // Paused: a job that asked to run what's pending, its future held by the driver
enum Front { Empty, Running { job: JobId, stage: Stage } }
enum Stage { Computing, Asking { name: StageName, call: Ticket<..>, ends_on: &'static [EndCause] }, Applying }
enum MenuSlot { Empty, Held(Job) }
```

The caps are constants and the pending counts are predicates over `waiting`; each job also has its ids record, an ordinary sealed record. "Run what's pending" moves the running job to the back of `waiting` as `Paused`, behind exactly the entries waiting then ([the design](../design/rewrite/design.md#cores-queue-and-its-async-rules)).

## Core's process: its other roots

- The hook machine: `enum Sticky { Off, Latched, Locked }`; `enum PassThrough { Off, Next(NonZeroU32) }`.
- The GUI: `enum Gui { Running { menu: Up, settings: Open, shell_list: ShellList, boxes: Vec<BoxId> }, ShuttingDown }`; the box count is `boxes.len()`.
- The overlay: a rectangle per context.
- The updater: `enum Updater { Waiting { next: Due }, Checking { job: JobId }, Downloading { job: JobId, version: Version }, Ready { file: PathBuf }, Failed { error: UpdateError, next: Due } }`.

## The listener

- `watch: Closed | Open { number, filters, next_item }`.
- `registration: Unregistered | Registering { job } | Registered | Failed { error }`.
- `PendingForeground: Idle | Holding { window: WindowHandle, until: Due, held: NonEmpty<Tell> }`.
- `ListenedApp`, one per process: `target: Waitable(handle) | Unwaitable { created }`; two `WorkerSlot`s, `Idle(gen) | Busy { gen, job, since } | Abandoned { gen, since, replacement }`; tokens, each with `enum TokenFor { Focus, Other }`; custom property ids `Resolved(PropertyId) | Unavailable(RegisterError)`, so UI Automation's id 0 never stands in; `hung_marks`; `coalesce` as a `Debounce`; the console thread map; identity.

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

- An ending is a message to Core that removes the utterance; ended utterances are not kept.
- Speech settings, two versions named apart: `wanted: BTreeMap<ProfileId, Values>`, what the user set per profile, and the running driver's applied values, each `enum Applied<T> { Accepted(T), Refused { wanted: T, kept: T }, Unsupported }`. The settings ring's position is `enum Ring { At(SettingId) }`, never "none".
- The last reported language: `LastReported<Lang>`.

## The supervisor

- The root's life: `enum Life { Running, Idle(IdleStage), ShuttingDown { reply: Sender<ShutdownSummary> } }`.
- `Child.stage: Launching | Running { process, writer }`; a fault is the reason in the child's ending, not a field.
- A spare: `Starting { since } | Ready { last_pong: Instant } | BackingOff { until: Due, failures: NonZeroU32 }`.

## Invariants no type holds

Each is kept by an owner's end, an id checked on arrival, one in-turn transition, or a simulator invariant, never by a lookup that can silently miss. Each stays for the reason given; the lifecycle-outermost rule removed the rest.

- A request in flight names a live peer generation: the peer's end consumes its `Generation` and answers each ticket `Ended`. It stays because a request has two owners, the asker and the peer, in two records.
- Every id a record names belongs to its peer's current generation; an ask naming an ended one is answered "not there" by Core. It stays because records outlive the peer generations whose ids they name.
- A running outpost request's slot and generation are the slot's `Busy` generation, by the completion's stamp. It stays because a worker's completion crosses threads.
- `Leading::Yes { conn }` names the current `Link::Connected { id }`; the link's change pushes the job that ends `Leading`.
- `LockSave::Locked` only while `Foreground`'s lock is `Locked`; the lock change pushes the job that saves or restores.
- The committed focus's `Ime` changes only by a job pushed from `ImeTold`.
- These three pairs stay because each is one fact in two versions named apart, as CLAUDE.md asks of a fact both committed and in flight: the observed version changes out of turn, the decided one only at a job's turn, and nesting the decided version inside the observed lifecycle would let an out-of-turn input drop it.
- `Preempted` resumes only priorities below the current one, an order between values no variant can state.
- `Protection` moves only from `Plain` to `Protected` within one committed focus, a rule on transitions rather than on states.
- A `Pending` extension instance exists only while its extension is `RulesReady`. It stays because the extension and the application are different owners.
- The terminal-model cap of 16, by a count at insertion, since the models belong to several applications.

## Where variants would multiply

Nest enums inside the feature module that owns them, as `FocusKind` does: the browse document's `DocState` (11 variants nested against 48 flat), `Application`'s per-feature entries, the speech settings as maps of `Applied<T>`, and the extension instance's four nested enums. If `Output` gains variants, move `preempted` into a struct beside a `Playing | Paused | WaitingForDuck` state so it is written once.

## Not yet shaped

The sound split, the Remote transport's root and the injection helper's reducer have no design; a port that needs one stops and reports rather than shaping it alone.
