# The state plan

Part of [the porting guide](readme.md). Every record the rewrite plans, process by process, with its Rust shape, so a porter uses the planned record instead of inventing one (Claude, 2026-12-03, under Dickson's rules of that date). A planned shape changes here first, by a reviewed edit, and then in code; a built one is shown as built, and its crate guide says where it is kept.

Every fact's one owner, its writers and readers, in every process, and the decisions made outside Core's running job, are tabled in [the fact tables](../design/rewrite/facts.md); a record added here gets its row there.

## The rules

- A job reads and changes Core's state only through `cx.read` and `cx.change`. Only the running job writes Core's records; out of turn only the reducer writes, and only its own records: tickets, timers, peer links and generations and their ends, the window verdicts (`core.verdicts`), and the queue's arrival bookkeeping, the unsent keys among them ([the design](../../books/dev/src/reference/adr/0007-the-rewrite.md)).
- An answer to a record's request, a watched event, a due and a speech mark are late results: each becomes the job it was given, at the back of the queue, and its ticket is in the record (Claude, 2026-12-05). Leaving the variant that holds the ticket removes the job too, so a job that runs is still wanted. A tell, a key and a foreground or lock change are entries, applied in turn.
- Two monitors are the exception: the terminal monitor, which owns every terminal's model, and, from the extensions phase, an extension instance's call lane, which only carries its calls. Each is the only writer of its own state, out of turn, through its handler; jobs read it, and tell it something only with `core.tell(monitor, input)`. A port never adds a monitor: a new one is a ruling of Dickson's.
- Each owner's record puts its lifecycle outermost, as one enum, and each variant holds the fields valid in it. A record with no lifecycle is one struct. Leaving a variant drops everything in it, so no owner has a second map, a second record or a pair of entries to keep in step (Claude, 2026-12-03).
- A request in flight lives in the variant that awaits it, as its `Ticket`. Leaving the variant drops the ticket, and the drop cancels the request at its peer and resolves its `Out` half, so nothing pairs a variant with its call. Who may own a request is stated once, in the design's ["Who owns a request"](../../books/dev/src/reference/adr/0007-the-rewrite.md). The request's lifecycle (the ask, the ticket and its endings) is Core's one shared mechanism, in `machinery/`; a feature never writes its own.
- A due's `Ticket` lives inside the variant that waits for it. In Core it is made by `cx.queue_after(delay, job)` from the step's `now()`, and dropping it cancels its timer. The reducer alone judges that it fired.
- One fact, one version. A fact that is both committed and in flight keeps its in-flight version in the queue, read by predicate, as NVDA's `isPendingEvents` reads its queue; a record never keeps a second, observed copy beside the committed one.
- A fact about a control of the focus ancestry belongs to one of its behaviours, as a field of that behaviour's facts in the control's ancestry entry (`Composed`, "Core: the focus"): made at the commit that brings the control into the ancestry and dropped with the entry. The test for a new field there: it is true of that control only, while it is in the ancestry; otherwise it belongs to another record.
- The ticket of a late result about the focused control is in the committed focus too, so the next focus cancels it. The next focus is another node, or the sleeping focus of the secure desktop, whose `restore` keeps no such ticket. The same node committed again keeps every `FocusSlot` (["Who owns a request"](../../books/dev/src/reference/adr/0007-the-rewrite.md)).
- One owner and one representation per fact. Before adding a field, find the record that owns the fact; read it there or pass it in. A field that would copy a fact another record owns is not written. A new field is listed in its design's facts table, which review checks against `REVIEW.md`'s state tables.
- A lifecycle is one enum whose variants carry the data valid in them, never flags, optional fields or stamps beside it. `Option<T>` stays only where `None` is a genuine value that is neither a lifecycle stage nor a miss; a `bool` stays only where it is orthogonal to every enum beside it, and even then a two-variant enum with names reads better.
- No valid-looking value stands for "missing", "failed" or "not supported". A miss gets a named variant at the boundary where it is parsed.
- A record keeps a reader's object as a reference, such as a `NodeRef`, and the reader keeps the object while it does ([readers](readers.md#ids-in-answers)).
- Records are sealed: private fields, data-carrying enums private to their module, named transitions, one `fixture` constructor per record module.
- A fact a record owns and other code keeps, across a wait or in another record, leaves the record only as an `AsOf<Owner, T>` stamped by it, judged only by asking the owner when deciding, with `cx.is` or `cx.still`; a value used within one step stays plain, read through `cx.read` so the world-change check judges it. An owner's fields, its `FactOwner` impl and its `Seal` live in one record module that holds no job, `machinery/focus/record.rs` for the focus, and `cargo xtask ci`'s sealing check keeps the `Seal` there and `Judging` in `machinery/cx.rs`.

## Shared shapes

Library types every record uses, shaped once. Use them rather than writing their fields again.

```rust
struct Ticket { of: Awaited, .. }                           // a request, a watch, a time or an utterance's marks, inside the variant that waits for it; dropping it cancels it, its waiting jobs included
struct Due { timer: TimerNumber }                           // the reducer's own one-shot timer, and another process's; dropping it cancels the timer
enum Window<T> { Closed, Open { since: Instant, value: T } } // a time window
enum Debounce<T> { Idle, Pending { latest: T, due: Ticket } }  // the newest value and when it fires
enum LastReported<T> { Never, Was(T) }                      // "never reported" is a variant, not a default
enum Tally { None, Last { command: CommandName, at: Time, repeats: u32 } } // repeated presses; built inside `core.presses`, a `Presses`
struct Generation<O: FactOwner> { number: NonZeroU64, .. }  // the owner's count of its writes of a fact: one private field of the owner, bumped at each write
struct AsOf<O: FactOwner, T> { value: T, at: Generation<O> } // a value of the fact O owns, as of one generation: no ==, no Ord, no Hash, and a Debug naming neither
```

A node's states keep only independent facts: one optional check state and one optional expansion state, the expansion `Expanded`, `Collapsed` or `ExpandedAndCollapsed`, the third written only by the MSAA reader and spoken "expanded collapsed" as NVDA does.

The job of a record's answer moves the record on from the variant that holds the ticket.

## Core: the focus

The committed focus and the last focus accepted, built as `core.focus` (`machinery/focus/record.rs`, the crate guide's ["The focus"](../../books/dev/src/reference/crates/verbatim-core-rewrite.md#the-focus)):

```rust
struct Focus { now: Now, generation: Generation<Focus>, accepted: LastAccepted }   // bumped by each commit and reattach, not by a detach
enum Now {
    Starting,                    // no "no focus yet" value stands in
    Live(Box<Live>),
    Detached(Box<Ancestry<()>>),     // after a reader whose node the ancestry holds ended: no references
    // planned: Sleeping { restore }, on the secure desktop, taking Live or Detached only
}
struct Live { ancestry: Ancestry<Kept>, reach: Reach, late: BTreeMap<FocusSlot, Ticket> }
struct Ancestry<N> { focus: AncestryEntry, ancestors: Vec<(AncestryEntry, N)> }   // nearest first; the focus's node is Reach's alone
enum Kept { Node(NodeRef), Unkept }   // the outpost's node of an ancestor, by which a walk meets an MSAA one; Unkept: the listener read it
struct AncestryEntry { identity: Option<Identity>, window: NodeWindow, app: AppName, read: FocusRead, composed: Composed, reported: Reported }
enum Reach { Watched { node: NodeRef, watch: Ticket }, Unfound }
enum LastAccepted { None, Element { token: CoreRef<Token> }, Object { identity: Option<Identity> } }   // Object: an MSAA focus, by its identity as read
struct Composed { plain: Behaviours, edit: Option<EditFacts> /* .. one field per behaviour that keeps facts */ }
```

- Each ancestry entry keeps the control's behaviours in `Composed` (`objects/behaviours.rs`), chosen once by the commit that brings the control into the ancestry, as NVDA builds an object's classes once, and kept for as long as the entry stays in the ancestry. A behaviour that keeps facts has its own field, `Option` of its feature's struct (`EditFacts` by `editable_text`), so it is present exactly when its facts are; the others are bits of `plain`. A feature adds a field to its own struct, and a new behaviour with facts adds its field to `Composed`.
- What was last said of each control of the ancestry, NVDA's `_speakObjectPropertiesCache`, is its ancestry entry's `Reported` (`features/announcement.rs`): only the announcement's speaking functions write it, and an event's diff (`gained` and `lost`, or whether a value was heard) is the only way other code sees it. A tree item's announced states are its `Reported`, so no feature keeps its own copy (Claude, 2026-12-05).
- A focus not yet committed belongs to the job that holds it, not beside the committed value.

The last queued focus, planned, is the queue's arrival bookkeeping ("Core: the queue"), written by the reducer as each focus tell arrives, as NVDA writes its `lastQueuedFocusObject` at queueing. It is a fact apart from the committed focus, as NVDA keeps the two apart: they can differ, each rule names which one it judges ([the focus idioms](idioms-focus.md)), and the committed focus keeps no copy of it.

The last focus accepted is a third fact, `LastAccepted` in Core's focus record, `core.focus`, beside the committed focus (Claude, 2026-12-05): both tests for a repeated focus judge it. [The focus idioms](idioms-focus.md#last-queued-focus-against-the-focus-executed) say what it holds and when it is written and emptied. Its token keeps a UI Automation focus's element at the listener until then, after the focus's job has ended.

Focus speech: the subject of each focus utterance not yet ended, the control it announced, `Sent::Focus(AsOf<Focus, Announced>)`, the utterance's one record in `core.utterances` (`machinery/speech.rs`). `Cx::say_about` marks it at the `Say` by `Focus::mark`, which drops and logs speech about a control that is no longer the focus or one of its ancestors, as NVDA's manager drops a command cancelled as it reaches it (Claude, 2026-12-10); the reducer removes it at the utterance's `Ended`; `Focus::expired` judges it at each commit, against the ancestry just written, and the focus job sends a `DropStaleSpeech` of the expired ones (Claude, 2026-12-06). It keeps no had-focus mark, since a subject is marked only while its control is in the committed ancestry, and no ancestors, since the ancestry judged is the committed one.

## Core: feature records

- The review position, built in the committed focus's record, `Reach::Watched { node, watch, review: Review }` (`machinery/focus.rs`), with no navigator record, since without object navigation the navigator is the committed focus:
  ```rust
  enum Review { Unset, Text { range: Box<HeldRange> } }   // Unset: NVDA's reviewPosition None; HeldRange: two TextPos, each an anchor the reader keeps and an offset
  ```
  Each commit starts it `Unset`, as NVDA's `setNavigatorObject(obj, isFocus=True)` drops it; only `Cx::review_to` writes it, for the commit held. `Column`, `ReviewMode` and `Rebuild` join it with the line keys, the review modes and the miss build. The lock's saved navigator is left to the lock's port.
- The navigator apart from the focus, and the had-focus mark, are shaped here by an item of [the product phase](../roadmap/focus.md), "Focus and announcements", in the Core lane's row from 2026-12-10 ([the roadmap](../roadmap.md), "Plan").
- The start marker: `None | Marked { at: HeldRange } | Selected { at: HeldRange, range: HeldRange }`.
- Say-all, its node, its reader position and its utterances in flight inside the variant that awaits them, built in `features/say_all.rs`:
  ```rust
  enum State {
      Idle,
      Running { mode: SayAllMode, node: KeptNode, reader: HeldRange, spoken: BTreeMap<u64, Ticket> },
      Finishing { mode: SayAllMode, node: KeptNode, spoken: BTreeMap<u64, Ticket> },
  }
  ```
  `KeptNode` is a committed focus's node without its commit's number, made only by `FocusNode::keep`, NVDA's reader object kept while the focus moves on. `stop`, from a key's cut job or `Shared::cut`, leaves either variant for `Idle`, so the tickets go with it and a mark from a stopped run cannot move a new run's caret. Say-all's reading joins it with these, planned: `caret: Follows`, `held: Held` in `Running`, and `Idle(LastRun)`:
  ```rust
  struct Reached { at: HeldRange, ends: Option<u64> }   // a mark's job: its own unit's range and, for the last mark of an utterance, that utterance's number in `spoken`
  struct Held(Vec<(HeldRange, String)>)   // the units speaking without pauses holds back, each with its text not yet sent; at most 10, NVDA's MAX_BUFFERED_LINES
  struct LastRun { mode: SayAllMode, from: StartedFrom }
  enum StartedFrom { Script, Other }
  enum Follows { MovesCaret, ReviewOnly }
  ```
  Each mark's job has its own unit's range, and moves the caret, or the review position, to it, so an utterance that failed misplaces no later one. A ticket covers a whole utterance, so only the job of its last mark lets go of it, with those of any earlier utterance, which failed: dropped at an earlier mark, it would cancel the rest. The read is the `SayAllRead` job's (stage `say_all.read`), whose request its running entry owns: a key's cut, a queued job, stops say-all, and a read answered after the run left `Running` changes nothing.
- Menus: `None | Noted { prev_focus }`.
- The typed word: `Empty | Word(NonEmptyString)`; typed-character suppression is a `Window<NonZeroU32>`.
- The terminal flood policy has no record: "lines in full, or N lines skipped past 30" is a function of one read's output, and the held typing's 300 ms is a due in the terminal's reading state.
- Profiles, built as `core.settings` (`machinery/settings.rs`): the base, each profile's values, the triggers, the user's choice and `enum Hold { FromAncestry, Held { names: Vec<AppName>, say_all: bool } }`; the stack is derived at each read, never stored. A program's name is `enum AppName { Told(Executable), NotTold }`. The order, the hold and the write rule are the crate guide's ["Settings"](../../books/dev/src/reference/crates/verbatim-core-rewrite.md#settings). Per-profile speech values are the speech reducer's.
- Settings: the file parses into `enum Loaded { File(Config), Missing, Unreadable(ParseError) }`; a key absent from the file is the schema's stated default, chosen by the schema, never by the reader of the value.
- The press tally: `core.presses`, a `Presses` holding a `Tally`, written only by the machinery (["Commands"](../../books/dev/src/reference/crates/verbatim-core-rewrite.md#commands)); a command reads it as `Core::press_count`.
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
- The screen curtain: `Off | AwaitingWarning { span, dialog } | On { span } | Failed { told }`, with `enum Span { Session, UntilRestart }` and `enum Told { NotYet, Told }`; its double press is read from `core.presses`.
- Recognition: `Idle | Recognizing { call: Ticket } | Showing { result, refresh: Ticket }`.
- Remote: the link and the leader's choices are one value, `Link` ("Core: records outside `Application`"), the leader's choices inside `Role::Leader`.
- Maths: `Inactive | Interacting { source, document }`.
- Braille: `Main { blink: Blink, scroll: AutoScroll } | Message { until: Ticket, key }`, with `enum Blink { Off, On { next: Ticket } }` and `enum AutoScroll { Off, Running { next: Ticket } }`; braille input `Empty | Composing { dots: Cells, window: Window<()> }`.
- Plain last reported values (cell memory as `LastReported<Cell { table, row, column }>`, the last tree level, table memory, pass-through, Excel's formatting): each a `LastReported<T>`.
- Time windows (the toast, the live region, Visual Studio's tool tip): each a `Window<T>`, written in turn at the job's run.
- One-shot timers (the desktop name, the lock key report, the move to the parent document, the spelling sound, the elements list, the cursor shape): each a due's `Ticket` inside the variant that waits.
- Table navigation's expectation: `enum Expecting { Nothing, TableMove { from: Cell, due: Ticket } }`.

## Core: `Application`, one per process

Created only with its identity, its process id and its creation time, by the listener's `Process` item, so identity is never optional, and dropped at Core's shell's `ProgramExited` item, which is its lifecycle: one struct, each per-feature fact one map. Built as `core.applications` (`machinery/applications.rs`) with `process` alone, made and dropped by an in-turn job the reducer queues at those items; the other fields come with their features.

```rust
struct Application {
    process: ProcessKey,
    sleep: Sleep,                                // enum Sleep { Awake, Asleep }
    accepted: AcceptedEvents,
    hung: Hung,
    bars: BTreeMap<ScreenPoint, Bar>,            // by each bar's centre, as NVDA's progressValueCache
    docs: BTreeMap<DocId, Document>,
    instances: BTreeMap<Layer, Instance>,        // each instance's call lane a monitor, from the extensions phase
}
enum Serving { Served, WaitingOut { _until: Ticket } }   // the listener's, each program's outpost's, the unassigned outposts' and a host's one serving lifecycle, moved in turn; in `Peers`, since an Application is dropped while its outpost may still be ending
```

A child's own lifecycle is the reducer's record, in ["Core's children"](#cores-children).

- Hung windows: `enum Hung { Responding, Stalled { windows: NonEmpty<WindowHandle>, since: Instant, check: Ticket, sound: Sound } }` with `enum Sound { Owed, Played }`.
- A window's backend verdict is not an application's: it is the reducer's own record, `core.verdicts` (`machinery/reducer/verdicts.rs`), a `Verdict { by, at }` per window handle, keyed by the handle alone as NVDA's cache is. The reducer writes every probe it is told as the tell or answer carrying it arrives, unless a verdict on its window stands, and each write drops the verdicts no longer standing; a verdict stands half a second from its probe's start, and every walk is sent those standing. Only the MSAA focus job reads one, at its first turn; a UI Automation focus is judged by its tell's own probe as it arrives. The listener's `probes` record the probes it began, whose answers ride on its tells. No reader yet tells a failed probe from one that found no provider, and both are MSAA.
- The terminal monitor, a record of `Core`'s beside the applications' and a request owner, written only by its handler (the design's "Core's state"). It owns every terminal's model until that terminal ends, and the focused terminal's reading state:
  ```rust
  enum Reading {
      Baselining { read: Ticket, follow: Ticket },
      Idle { follow: Ticket },
      Reading { read: Ticket, since: Instant, told: Told },
      Holding { group_last: Instant, told: Told, typing: Ticket },
      Released { read: Ticket, owed: Owed },
  }
  enum Told { Nothing, Since(Position) }
  ```
  The shape of `Owed` is open (Claude's, ADR 0007, "Limits"); write it as `TODO(port)` until it is decided.
- A classic progress bar, one entry per bar: `struct Bar { reported: LastReported<Percent> }`; its value change is a queued tell whose job reads the bar at its turn.
- The browse document, one entry per document, its lifecycle nested so its variants do not multiply:
  ```rust
  enum Document {
      Loading { read: Ticket, progress: Progress, kind: LoadKind },
      Presented { state: DocState, changes: Standing, reload: Reload },
      Failed { error: LoadError },
  }
  enum Progress { Quiet { due: Ticket }, Announced }   // "Loading document" after 1 s
  enum LoadKind { Initial(Expectation), Reload }
  enum Reload { No, Asked(Ticket) }
  struct DocState { mode: Mode, memory: Memory, selection: SelectionMode, expecting: Expecting, table: TableMemory, scroll: Window<()> }
  enum Mode { Browse, Focus(Why) }
  enum Why { Auto, Sticky }
  enum SelectionMode { Virtual, Native }
  struct Memory { entering: Entering, last_move: LastMove }
  ```
  Provisional until the browse document's design.
- The extension instance, one entry per layer, its call lane a monitor and its calls' tickets inside its variants, as the extensions design's section 6 gives it: `Closed | Pending { due: NonEmpty<DueCall> } | Open { .. } | Draining { .. }`, with `enum Lane { Free, Running(CallState) }`, `enum CallState { Live(Address), Cancelled }`, and the list dialog's `None | Held | Open`. A choice kept per layer, such as which module claims it, is a field of the entry, never a second map.

## Core: records outside `Application`

```rust
enum ForegroundObject { Unset, Object { identity: Option<Identity>, window: NodeWindow } }   // NVDA's foreground object, written by the commit's foreground steps
enum InputDesktop { User, Other { return_check: Ticket } }
enum Lock { Unlocked, Locked { since: Instant, saved: Navigator } }   // the navigator saved at the lock, restored at the unlock

enum Stroke { Held { release: Due }, Passed, Dropped, Deferred { state: Pressed } }   // release: fired by the reducer whatever the front; Passed: let go by its job behind an earlier held stroke; Dropped: never sent, kept until its job lets go; a sent stroke has no place any more

enum Link { Off, Connecting { attempts: NonZeroU32, retry: Ticket }, Connected { id: ConnId, role: Role }, CertificateRefused { fingerprint: Fingerprint } }
enum Role { Leader { control: Control, muted: Muted }, Follower }
enum Control { Local, Remote }
```

- The unsent keys, their `Stroke`s and say-all's modifier carry-over, are the reducer's own record, the queue's arrival bookkeeping for input, written out of turn as keys arrive and a held stroke's release fires, and when a job passes its key or lets it go ([the design](../../books/dev/src/reference/adr/0007-the-rewrite.md)). Built as `UnsentKeys` (`machinery/keys.rs`); its mechanism is the crate guide's ["The unsent keys"](../../books/dev/src/reference/crates/verbatim-core-rewrite.md#the-unsent-keys).
- Core's own integrity level is read once at start, not per foreground. A program's level is read once per outpost, by Core's shell as it opens the program, and held in the program's record of whether Core serves it, which outlives the outpost's end and run again; the hook view's integrity part is derived from the foreground and that record at the end of every step.
- The mouse: `LastReported<ScreenPoint>`. The hook view: derived from Core's records after every step and published whole, carrying no version, since the hook reads only the last.

## Core: the queue

One front by construction, built in `machinery/queue.rs` (the crate guide's ["The queue"](../../books/dev/src/reference/crates/verbatim-core-rewrite.md#the-queue)):

```rust
struct Queue { last: EntryId, round: EntryId, waiting: VecDeque<Waiting>, front: Option<Front>, paused: Vec<Paused>, newest_key: KeySeq }
struct Waiting { id: EntryId, kind: Kind, latest_key: KeySeq, key: Option<HeldKey>, of: Option<Awaited>, job: Job }   // of: the late result it came from, whose ticket's drop removes it
struct Front { latest_key: KeySeq, key: Option<HeldKey>, job: &'static str, at: Option<&'static Location<'static>>, run: Run }
struct Run { waits: Waits }
enum Waits { Nothing { chain: Option<Time> }, Answer { number: RequestNumber, began: Time }, CaretPass { number: RequestNumber, began: Time }, Work { number: RequestNumber, began: Time, deliver: Worked }, Sleep { due: Due, slept_at: Time, wake: Sender<()> }, Paused { resume: Resume, runs: Pause } }   // began: when the wait's chain of requests began, judged by the give-up; a joining command withdraws a caret pass alone
struct Paused { front: Front, resume: Resume, runs: Runs }   // a job whose drain runs the queue, its future held by the reducer
enum Runs { Round, Of { of: Awaited, before: EntryId } }   // Of: the focus job's pump of its watch
// planned: a menu slot, `enum MenuSlot { Empty, Held(Job) }`, and the last queued focus,
// `enum LastQueuedFocus { None, Told { token: CoreRef<Token>, place: Place, role: Role, since: Fence }, Object { identity: Option<Identity> } }`, NVDA's lastQueuedFocusObject, written at arrival
```

The pending facts are predicates over `waiting`, read as `Core::focus_waits` and `Core::command_waits`; the caps are planned as constants. A flush, `cx.drain(Drain::Flush(..))`, pushes the running job on `paused` and begins a round; the round's entries run, and the paused job resumes before anything else once none waits ([the design](../../books/dev/src/reference/adr/0007-the-rewrite.md)). The planned last queued focus is the reducer's arrival bookkeeping, the one record it will write in `Queue` out of turn besides the waiting jobs themselves.

## Core's process: its other reducers

- The hook machine: `enum Sticky { Off, Latched, Locked }`; `enum PassThrough { Off, Next(NonZeroU32) }`; and its unsent keys, the places it held or deferred, cleared as each sent stroke comes back through the hook, so it defers only behind a key it holds ([the design](../../books/dev/src/reference/adr/0007-the-rewrite.md)).
- The GUI: `enum Gui { Running { menu: Up, settings: Open, shell_list: ShellList, boxes: Vec<BoxId> }, ShuttingDown }`; the box count is `boxes.len()`. `shell_list` is the list dialog's own state, its window and the row chosen, told to Core when the user chooses; the walk, its items and the click are the shell list's record in `Features` ([the design](../../books/dev/src/reference/adr/0007-the-rewrite.md)).
- The overlay: a rectangle per context.
- The updater: `enum Updater { Waiting { next: Due }, Checking { job: JobId }, Downloading { job: JobId, version: Version }, Ready { file: PathBuf }, Failed { error: UpdateError, next: Due } }`.

## The listener

- The listener is always listening and has one state: it registers its desktop handlers at its start and tells a fixed list of the kinds Core reads; Core's shell, not the listener, watches each program's exit ([the protocol's design](../design/protocol.md), change 4).
- `registration: Unregistered | Registering { job } | Registered | Failed { error }`.
- `ListenedApp`, one per process: `target: Waitable(handle) | Unwaitable { created }`; two `WorkerSlot`s, `Idle(gen) | Busy { gen, job, since } | Abandoned { gen, since, replacement }`; tokens, each with `enum TokenFor { Focus, Other }`; custom property ids `Resolved(PropertyId) | Unavailable(RegisterError)`, so UI Automation's id 0 never stands in; `probes`, the probes begun in the last half second; the console thread map; identity.

## An outpost

- The reducer's life: `enum Life { Serving, Releasing { until: Due }, Stopping { reason: StopReason } }`.
- `Request`: its states are in [the design](../../books/dev/src/reference/adr/0007-the-rewrite.md).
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

## The speech reducer

One reducer on its own thread in Core's process, with its own audio thread, and one current utterance by type:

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

- It posts Core's reducer `SpeechProgress`, `Mark { utterance, mark }` and `Ended { utterance }`; Core's shell posts it `Say`, `Profiles`, `StopAllSpeech` and `DropStaleSpeech` ([the protocol's design](../design/protocol.md), change 11). Every utterance Core sent gets exactly one `Ended`, spoken or dropped by `StopAllSpeech`, by `DropStaleSpeech`, or because its `latest_key` is older than the newest key; an ending removes the utterance here, and ended utterances are not kept.
- Speech settings, two versions named apart: `wanted: BTreeMap<ProfileName, Values>`, what the user set per profile, and the running driver's applied values, each `enum Applied<T> { Accepted(T), Refused { wanted: T, kept: T }, Unsupported }`. The settings ring's position is `enum Ring { At(SettingId) }`, never "none".
- The last reported language: `LastReported<Lang>`.

## Core's children

Core's shell launches, holds and ends every child; their records are the reducer's ([the protocol's design](../design/protocol.md), changes 1 and 2):

- `children: BTreeMap<Address, Child>`, `Address { Listener, Outpost(ProcessRun) }`, and `pool: BTreeMap<PeerGeneration, Child>` for the unassigned outposts, so one address has at most one child by construction.
- `Child { generation: PeerGeneration, state: ChildState }`, `ChildState { Starting { requests, deadline, launch }, Up { link, child, facts }, Ending { deadline } }`, with `launch: Opening | Pending(ChildFacts) | Launched { child, probe, facts }`.
- `ChildFacts { Listener, Unassigned(UnassignedOutpost), Assigned(AssignedOutpost) }`, the outpost's states as types. A program's `Integrity { Level(u32), Unreadable }` is held in the program's record in `Peers`, not in its child, so it outlives the outpost's end.
- A peer's end is queued in two halves, the generation's at its pipe's end and the address's at the child's exit, so no state waits for an old child; why a child ended is its exit code, parsed once into `ChildEnd`.

## Invariants no type holds

Each is kept by an owner's end, an id checked on arrival, or one in-turn transition, never by a lookup that can silently miss. Each stays for the reason given; the lifecycle-outermost rule and queue first removed the rest.

- A request in flight names a live peer generation: the peer's end consumes its `Generation` and answers each ticket `ReaderEnded`. It stays because a request has two owners, the asker and the peer, in two records.
- Every id a record names belongs to its peer's current generation; an ask naming an ended one is answered "not there" by Core. It stays because records outlive the peer generations whose ids they name.
- A running outpost request's slot and generation are the slot's `Busy` generation, by the completion's stamp. It stays because a worker's completion crosses threads.
- `Preempted` resumes only priorities below the current one, an order between values no variant can state.
- A `Pending` extension instance exists only while its extension is `RulesReady`. It stays because the extension and the application are different owners.

## Where variants would multiply

Nest enums inside the feature module that owns them, as each behaviour's facts in `Composed` are: the browse document's `DocState` (11 variants nested against 48 flat), `Application`'s per-feature entries, the speech settings as maps of `Applied<T>`, and the extension instance's four nested enums. If `Output` gains variants, move `preempted` into a struct beside a `Playing | Paused | WaitingForDuck` state so it is written once.

## Not yet shaped

The sound split, the Remote transport's reducer and the injection helper's reducer have no design; a port that needs one stops and reports rather than shaping it alone.
