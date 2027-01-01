# The state plan

Part of [the porting guide](readme.md). The records the rewrite plans, process by process, with their Rust shapes, so a porter uses the planned record instead of inventing one (Claude, 2026-12-03). A planned shape changes here first, by a reviewed edit, and then in code. A built record's shape is its module's, and this page only names where it is. A planned fact's owner and writers are stated here, a built one's in its record's module; a record added here states them.

## The rules

The design principles of `CLAUDE.md` (one owner per fact, a lifecycle as one enum, a miss as a variant) apply to every record. Beside them:

- A job reads and changes Core's state only through `cx.read` and `cx.change`. Only the running job writes Core's records; out of turn only the reducer writes, and only its own: tickets, timers, peer links and generations, the window verdicts (`core.verdicts`), and the queue's arrival bookkeeping, the unsent keys among them ([ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), "Values that go stale across a wait").
- An answer to a record's request, a watched event, a due and a speech mark are late results: each becomes the job it was given, at the back of the queue, and its ticket is in the record (Claude, 2026-12-05). Leaving the variant that holds the ticket removes the job too, so a job that runs is still wanted. A tell, a key and a foreground or lock change are entries, applied in turn.
- Two monitors are the exception: the terminal monitor, which owns every terminal's model, and, from the extension host's phase, an extension instance's call lane. Each is the only writer of its own state, out of turn, through its handler; jobs read it and tell it something only with `core.tell(monitor, input)`. A new monitor is a ruling of Dickson's.
- Each owner's record puts its lifecycle outermost, and each variant holds the fields valid in it, so leaving a variant drops everything in it (Claude, 2026-12-03).
- A request in flight lives in the variant that awaits it, as its `Ticket`, whose drop cancels the request at its peer. Who may own a request is in [Asking the readers](readers.md#who-owns-a-request); the request's lifecycle is Core's one mechanism, in `machinery/`.
- A due's `Ticket` lives inside the variant that waits for it, made by `cx.queue_after(delay, job)`; dropping it cancels the timer, and the reducer alone judges that it fired.
- A fact both committed and in flight keeps its in-flight version in the queue, read by predicate, as NVDA's `isPendingEvents` reads its queue; a record never keeps an observed copy beside the committed one.
- A fact about a control of the focus ancestry is a field of one of its behaviours' facts in its ancestry entry (`Composed`): true of that control only, while it is in the ancestry. The ticket of a late result about the focused control is in the committed focus too, so the next focus cancels it.
- A record keeps a reader's object as a reference, such as a `NodeRef`, and the reader keeps the object while it does ([readers](readers.md#ids-in-answers)).
- Records are sealed: private fields, data-carrying enums private to their module, named transitions, one `fixture` constructor per record module.
- A fact a record owns that other code keeps across a wait leaves the record only as an `AsOf<Owner, T>`, judged by asking the owner with `cx.is` or `cx.still`. An owner's fields, its `FactOwner` impl and its `Seal` live in one record module that holds no job, and `cargo xtask ci`'s sealing check keeps them there.

## Shared shapes

Built, given here for the sketches below: `Time`, a moment on the run's clock (`crates/deterministic/verbatim-protocol/src/peer/message.rs`), `Ticket` and `Due` (`machinery/jobs/tickets.rs`), `Generation` and `AsOf` (`machinery/focus/still_current.rs`) and `LastReported` (`features/announcement.rs`, private to it until a second feature needs it). Planned: `Window` and `Debounce`.

```rust
struct Ticket { of: Awaited, .. }                           // a request, a watch, a time or an utterance's marks, inside the variant that waits for it; dropping it cancels it
struct Due { timer: TimerNumber }                           // the reducer's own one-shot timer, and another process's; dropping it cancels the timer
enum Window<T> { Closed, Open { since: Time, value: T } } // a time window
enum Debounce<T> { Idle, Pending { latest: T, due: Ticket } }  // the newest value and when it fires
enum LastReported<T> { Never, Was(T) }                      // "never reported" is a variant, not a default
struct Generation<O: FactOwner> { number: NonZeroU64, .. }  // the owner's count of its writes of a fact
struct AsOf<O: FactOwner, T> { value: T, at: Generation<O> } // a value of the fact O owns, as of one generation: no ==, no Ord, no Hash
```

A node's states keep only independent facts: one optional check state and one optional expansion state, the expansion `Expanded`, `Collapsed` or `ExpandedAndCollapsed`, the third written only by the MSAA reader and spoken "expanded collapsed" as NVDA does.

## Core: the focus

Built as the focus's record ([`machinery/focus/record.rs`](../../crates/deterministic/verbatim-core/src/machinery/focus/record.rs)), read by `Core::focus`: the committed focus with its ancestry, each held in the [table of controls](../../crates/deterministic/verbatim-core/src/machinery/tracked_controls.rs). The navigator, with the review position in it, is a record of its own ([`machinery/navigator.rs`](../../crates/deterministic/verbatim-core/src/machinery/navigator.rs)) that holds an entry of the same table. The table has each control's behaviours (`Composed`), what was last said of it (`Reported`) and its node. The last queued focus is the queue's ("Core: the queue"). Focus speech's subjects are each utterance's record in `core.utterances` (`machinery/commands_and_events/speech.rs`). Planned:

- The sleeping focus of the secure desktop, which keeps the ancestry held, with its nodes or detached, to restore.
- `Column`, `ReviewMode` and `Rebuild` beside the review position, with the line keys, the review modes and the miss build; the had-focus mark, shaped by [the focus phase](../roadmap/focus.md).

## Core: feature records

Built: say-all (`features/say_all.rs`), the synthesizer settings ring (`features/synth_settings_ring.rs`), the tree level last said (`features/announcement.rs`), the settings file's read (`Loaded`, `crates/deterministic/verbatim-settings/src/read.rs`), the profiles (`core.settings`, [`machinery/settings_apps_and_rules/settings.rs`](../../crates/deterministic/verbatim-core/src/machinery/settings_apps_and_rules/settings.rs)), the press tally (`core.presses`, [`machinery/commands_and_events/commands.rs`](../../crates/deterministic/verbatim-core/src/machinery/commands_and_events/commands.rs)) and the generations of extensions' rules (`core.rules`, [`machinery/settings_apps_and_rules/rules.rs`](../../crates/deterministic/verbatim-core/src/machinery/settings_apps_and_rules/rules.rs)). Planned:

- Say-all's reading adds `caret: Follows` and `held: Held` to `Running`, and `Idle(LastRun)`:
  ```rust
  struct Reached { at: HeldRange, ends: Option<u64> }   // a mark's job: its unit's range and, for an utterance's last mark, its number in `spoken`
  struct Held(Vec<(HeldRange, String)>)   // units held back by speaking without pauses; at most 10, NVDA's MAX_BUFFERED_LINES
  struct LastRun { mode: SayAllMode, from: StartedFrom }
  enum StartedFrom { Script, Other }
  enum Follows { MovesCaret, ReviewOnly }
  ```
- The start marker: `None | Marked { at: HeldRange } | Selected { at: HeldRange, range: HeldRange }`.
- Menus: `None | Noted { prev_focus }`.
- The typed word: `Empty | Word(NonEmptyString)`; typed-character suppression is a `Window<NonZeroU32>`.
- The terminal flood policy has no record: it is a function of one read's output, and the held typing's 300 ms is a due in the terminal's reading state.
- Extensions:
  ```rust
  enum Extension {
      Loading,
      Active { current: Loaded, reload: Reload, breaker: Window<Failures>, origin: Origin },
      Failed { reason: LoadError },
      Disabled { by: DisabledBy },
  }
  enum Reload { None, Preparing }
  enum Origin { BuiltIn { turned_off: BTreeSet<ModuleId> }, Installed }
  enum DisabledBy { User, Breaker }
  ```
- The screen curtain: `Off | AwaitingWarning { span, dialog } | On { span } | Failed { told }`, with `enum Span { Session, UntilRestart }` and `enum Told { NotYet, Told }`; its double press is read from `core.presses`.
- Recognition: `Idle | Recognizing { call: Ticket } | Showing { result, refresh: Ticket }`.
- Maths: `Inactive | Interacting { source, document }`.
- Braille: `Main { blink: Blink, scroll: AutoScroll } | Message { until: Ticket, key }`, with `enum Blink { Off, On { next: Ticket } }` and `enum AutoScroll { Off, Running { next: Ticket } }`; braille input `Empty | Composing { dots: Cells, window: Window<()> }`.
- Plain last reported values (cell memory, table memory, pass-through, Excel's formatting): each a `LastReported<T>`.
- Time windows (the toast, the live region, Visual Studio's tool tip): each a `Window<T>`.
- One-shot timers (the desktop name, the lock key report, the move to the parent document, the spelling sound, the elements list, the cursor shape): each a due's `Ticket` inside the variant that waits.
- Table navigation's expectation: `enum Expecting { Nothing, TableMove { from: Cell, due: Ticket } }`.

## Core: `Application`, one per process

Built as `core.applications` (`machinery/settings_apps_and_rules/applications.rs`) with `process` alone, made and dropped by in-turn jobs at the listener's `Process` item and Core's shell's `ProgramExited`; the window verdicts are the reducer's own record, `core.verdicts` (`machinery/processes/verdicts.rs`). The other fields come with their features:

```rust
struct Application {
    process: ProcessKey,
    sleep: Sleep,                                // built, in `machinery/commands_and_events/commands.rs`: Awake, Asleep or Full; no record holds one yet
    requested: Requested,                        // built, in `machinery/commands_and_events/acceptance.rs`: events asked for by name, process and window class; the gate judges by an empty one
    hung: Hung,
    bars: BTreeMap<ScreenPoint, Bar>,            // by each bar's centre, as NVDA's progressValueCache
    docs: BTreeMap<DocId, Document>,
    instances: BTreeMap<Layer, Instance>,        // each instance's call lane a monitor, from the extension host's phase
}
```

- Hung windows: `enum Hung { Responding, Stalled { windows: NonEmpty<WindowHandle>, since: Time, check: Ticket, sound: Sound } }` with `enum Sound { Owed, Played }`. A hung-window tell's job writes it, and it alone judges the stall: the readers report each event dropped for a hung window and keep no mark.
- The terminal monitor, a record of `Core`'s beside the applications', written only by its handler. It owns every terminal's model until that terminal ends, the focused terminal's reading state, and the keys that reached the program with their times. Jobs tell it focus changes and a terminal's end; the reducer tells it each key as it sends or passes it.
  ```rust
  enum Reading {
      Baselining { read: Ticket, follow: Ticket },
      Idle { follow: Ticket },
      Reading { read: Ticket, since: Time, told: Told },
      Holding { group_last: Time, told: Told, typing: Ticket },
      Released { read: Ticket, owed: Owed },
  }
  enum Told { Nothing, Since(Position) }
  ```
  The shape of `Owed` is open; write it as `TODO(port)` until it is decided.
- A classic progress bar: `struct Bar { reported: LastReported<Percent> }`; its value change is a queued tell whose job reads the bar at its turn.
- The browse document, provisional until its design, its lifecycle nested so its variants do not multiply (11 nested against 48 flat):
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
- The extension instance, one entry per layer, as [the extension system](../design/extensions.md), "Lifecycles", gives it: `Closed | Open { lane, due, .. }`, where `due` holds the calls waiting their turn, with `enum Lane { Free, Running(Address), Finishing }`, `Finishing` being a cancelled call that has not returned yet, and the list dialog's `None | Held | Open`. A choice kept per layer is a field of the entry, never a second map.

## Core: records outside `Application`

Built: the unsent keys (`UnsentKeys`, `machinery/commands_and_events/keys.rs`), NVDA's foreground object (`Foreground`, `machinery/focus/foreground_object.rs`, its control in the same table as the focus's), the return to the user's desktop (`DesktopReturn`, `machinery/focus/desktop.rs`), the integrity levels, Core's own in `ReducerFacts` (`machinery/reducer.rs`) and each program's beside whether Core serves it (`machinery/processes/links/serving.rs`), and the hook's view, derived from Core's records after every step and published whole (`Reducer::hook_view`). Planned:

```rust
enum Lock { Unlocked, Locked { since: Time, saved: Navigator } }   // the navigator saved at the lock, restored at the unlock
enum Link { Off, Connecting { attempts: NonZeroU32, retry: Ticket }, Connected { id: ConnId, role: Role }, CertificateRefused { fingerprint: Fingerprint } }
enum Role { Leader { control: Control, muted: Muted }, Follower }   // Remote: the leader's choices inside Role::Leader
enum Control { Local, Remote }
```

- The reducer judges whether a queued focus is below the lock screen, and so not the last queued focus, by the newest lock state told, waiting or applied, since `Lock` changes only in turn.
- The mouse: `LastReported<ScreenPoint>`.
- The hook's view is to be derived from an application's `sleep` too.

## Core: the queue

Built in [`machinery/jobs/queue.rs`](../../crates/deterministic/verbatim-core/src/machinery/jobs/queue.rs), over [`verbatim-jobs`](../../crates/deterministic/verbatim-jobs/src/lib.rs), which decides what runs next, with the last queued focus (`LastQueuedFocus`, `machinery/focus/last_queued_focus.rs`) and the MSAA events no pump has sorted, NVDA's one menu slot among them (`Limiter`, `machinery/commands_and_events/msaa_events/ordered_win_event_limiter.rs`).

## Core's process: its other reducers

- The hook machine: `enum Sticky { Off, Latched, Locked }`; `enum PassThrough { Off, Next(NonZeroU32) }`. It decides a key's effect on speech as the key arrives, without input help or sleep mode, which only Core sees; that is right only while neither is built, so whichever is built first settles how the hook takes them into account.
- The GUI: what is open is built as `Lifecycle` ([`lifecycle.rs`](../../crates/verbatim-gui/src/lifecycle.rs)). Planned: its shell list holds the list dialog's window and chosen row, told to Core when the user chooses.
- The overlay: a rectangle per context.
- The updater: `enum Updater { Waiting { next: Due }, Checking { job: JobId }, Downloading { job: JobId, version: Version }, Ready { file: PathBuf }, Failed { error: UpdateError, next: Due } }`.

## The listener

Its built state is [the listener's guide](../../crates/deterministic/verbatim-listener-logic/src/lib.rs). Planned: custom property ids `Resolved(PropertyId) | Unavailable(RegisterError)`, so UI Automation's id 0 never stands in.

## An outpost

Built: its program and its requests ([`verbatim-outpost-logic`](../../crates/deterministic/verbatim-outpost-logic/src/lib.rs)), and, shared with the listener, its workers (`Crew`) and the objects Core holds with what backs each (`Ids`), in [`verbatim-reader-process`](../../crates/deterministic/verbatim-reader-process/src/lib.rs), and what a worker keeps of them (`Arena`), in [`verbatim-reading`](../../crates/deterministic/verbatim-reading/src/lib.rs). Planned:

- The reducer's life: `enum Life { Serving, Releasing { until: Due }, Stopping { reason: StopReason } }`.
- Two more kinds of backing: `Helper { helper_gen, id } | ObjectModel { source, id }`.
- The injection helper: `HelperSlot: NotWanted | Loading { job } | Ready(HelperGen) | Refused(InjectError)`.
- Step answers name every miss ([Asking the readers](readers.md)).

## Hosts

- An extension host's lane: `Idle | Computing { call } | Suspended { call, wants } | Importing { call }`.
- A braille driver host: `Idle | Writing { job } | AwaitingAck { until: Due, next: Option<Cells> }`; `next` is a genuine optional value.

## The speech reducer

Its state is one value, `State` ([`reducer.rs`](../../crates/verbatim-speech/src/reducer.rs)), explained in [Speech](../../books/dev/src/explanation/design/speech.md).

## Core's children

Built in Core's reducer; [`verbatim-core-shell`](../../crates/verbatim-core-shell/src/lib.rs) gives the launch, hold and end.

## Invariants no type holds

Each is kept by an owner's end, an id checked on arrival, or one in-turn transition, never by a lookup that can silently miss.

- A request in flight names a live peer generation: the peer's end answers each ticket `ReaderEnded`. It stays because a request has two owners, the asker and the peer.
- Every id a record names belongs to its peer's current generation; an ask naming an ended one is answered "not there". It stays because records outlive the peer generations whose ids they name.
- A reader's completion is taken only from the worker a slot holds now, by the worker's id, which is never used twice. It stays because a worker's completion crosses threads.

## Not yet shaped

The sound split, the Remote transport's reducer and the injection helper's reducer have no design; a port that needs one stops and reports rather than shaping it alone.
