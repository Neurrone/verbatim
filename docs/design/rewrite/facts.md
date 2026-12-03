# Fact ownership in the rewrite

The three tables `REVIEW.md` requires of a design ("Reviewing a design"), for the whole of the rewrite's design: every fact in every process with its one owner, its writers and its readers; every decision made outside Core's running job, with each fact it depends on and whether the deciding process sees it, in order; and every mechanism added to save calls, round trips, wake-ups or time, with its measurement. Each row was found by a grep of [design.md](design.md), [the state plan](../../porting/state.md), [text-interface.md](text-interface.md), [extensions-design.md](extensions-design.md), [containment](../containment.md), [the guardian](../guardian.md) and [key holding](../../../books/dev/src/explanation/design/key-holding.md), as they stand on 2026-12-04, and names the section that states it. A record's planned shape is the state plan's and is not repeated here.

Terms are the design's ("Terms"). "In turn" means written by the running job through `cx.apply`; "the driver" means Core's driver writing its own records out of turn; "a handler" means a monitor's handler.

## Findings

No row fails as the design stands. One fix waits on Dickson: the listener reports every event it drops as hung, coalesced by window, where ADR 0003 has each reader report once per stall, so that Core's `Hung` is the one judge of a stall (design.md, "The listener").

## 1. Facts

### Core: in-turn records

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| The committed focus: node, line, ids, `FocusKind` facts | `Versions` | the focus job's commit; each focus kind's feature jobs for its own facts; the `PeerEnded` entry's detach | jobs; the `Committed` end cause (driver); the held view (driver); the hook view's publication | "Core", `Versions` |
| The committed focus's follow | its `Call` in `Versions` | the commit's transition; the driver resolves its ticket | the committed focus's wake | "What each ask means" |
| The foreground applied, the input desktop, the lock state and what it saved, the plain object's facts | `Foreground` | foreground, desktop and lock entries | jobs; `PlainAnswerer`; through `newest_told()`, which also reads the waiting entries: the last queued focus's lock-screen test, `ForegroundLeft` (driver) and monitors' handlers | "Core", `Foreground`; "Core's state" |
| An application's identity, sleep mode, hung windows and sound mark, backend verdicts, bars' last reported percentages, documents | its `Application` | its `Process` item's entry creates it; in-turn entries and wakes (a backend verdict by the job of the tell that carries it, a stall by a hung-window tell's job); its `ProcessExited` entry ends it | jobs; the hook view's publication (sleep) | "Core", `Application`; "The listener" |
| Unfocused terminals' models | their `Application` | in-turn transitions: insertion, the cap's eviction, a model given back by the monitor's job | jobs; the cap's count | "Core's state", monitors |
| The serving lifecycle of the listener, an application, a host | `Serving` in its peer record | the `PeerEnded` entry; the due's wake that asks `Serve` again | jobs | "Core", `Peers` |
| The listener's desktop follow, and a filter update out | the listener's `Extra`: `Following { follow }` or `Updating { follow, update }` | the listener's start; a filter change, asking a `Follow` of the desktop again, whose `Call` the record holds until its `Final` | jobs; the pipe's order for which filters a tell passed | "What each ask means" |
| Settings and the profile stack | `Settings` | in-turn jobs | jobs; the background-setting stamp (driver, at arrival); the listener's filters, sent | "Core", `Settings` |
| Each feature's state (say-all with `held` and `spoken`, navigator, start marker, menus, typed word, elements list, the shell list's walk and items, extensions' lifecycle) | its record in `Features` | its jobs and wakes; the shell list's chosen row told by the GUI as an input | jobs; the say-all stamp at a key's arrival (driver) | the state plan, "Core: feature records"; "Who owns a request" |
| Focus speech's tags | the focus-speech map | the focus job at its `Say`; the ending's wake removes | the `Cull` judgement in turn | the state plan, "Core: the focus" |
| A running entry's ids | its ids record in `Queue` | `cx.ask` registers; `cx.let_go`; transitions move ids out | the held view | "Release by held views" |

### Core: the driver's records, written out of turn

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| Requests out, with each ticket's `Out` half and owner | the generation's `Out` in `Links` | the driver: asks, answers, cancels, drops, the peer's end | the driver; dumps | "Core", `Links` |
| Timers | the timer table | `due_in` (in turn or in a handler) enters; the driver fires and removes; a `Due`'s drop cancels | the driver; `WakeAt` | "Core's state" |
| A resolved outcome, a fired timer, a speech item, not yet taken | the wake entry that carries it | the driver queues it | the record's wake job | "Core's state" |
| Which record awaits an utterance | the driver's utterance route | `say_for`; the utterance's `Ended` removes | the driver, to queue the wake | "Items" |
| Peer links: starting, its pid, requests waiting for `Ready`, the generation | `Links` | `Started`, `Ready`, the pipe's end of file, the liveness judge | the driver; `cx.ask` for "not there" unsent | "Core", `Links` |
| A peer's "heard from" due | its `Generation` | every message the peer sends moves it | the liveness judge | "Liveness" |
| The waiting line, the front, the paused stack, the menu slot | `Queue` | the driver: placement through `arrive`, merges, drops, ends of waiting entries, the front's start and end | `arrive` hooks through `QueueView`; end causes; jobs through `queue_view()`; the front view | "Core's queue and its async rules" |
| NVDA's last queued focus | `Queue.last_queued` | the driver as each focus tell arrives, skipping one below the lock screen while locked | `arrive`; the duplicate test; the held view | "Core", the last queued focus |
| The key line: strokes, deferred transitions, Alt and toggle keys, say-all's carry-over, each held stroke's 150 ms release, whether a held stroke is unsent | `Keys` | the driver: a key's arrival, a release firing, `core.pass` when the closure returns, `ended_waiting`'s effects; the guardian's panic path takes it whole | jobs after a wait; the say-all stamp; the panic path; the hook, through the published view; the terminal's monitor, told each key as it reaches the program | "What Core may ask"; "Core", `Keys`; the guardian, section 2.2 |
| Stamps on an entry: key fence, Alt down, background setting, on the focus line, a key's script, sleep mode and `wasInSayAll` | the entry | the driver at arrival | the entry's job | async rule 8 |

### Core: monitors

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| The focused terminal's model and reading state, with its tickets and dues, and the keys that reached the program with their times | the terminal's monitor | its handler; the model arrives by a commit's `core.tell` and leaves by a job it pushes; each key told by the driver as it sends or passes it | jobs through `&Core`; the cap's count | "Core's state", monitors; "What Core may ask" |
| An extension instance's lifecycle, lane with the ids its running call's reads returned, due calls, `held` and dialog | the instance's monitor, in its `Application` or its extension's `Active` state | its handler, from `Effect`, `Wants` and answers; `held` from `Holding` items alone | jobs; the held view | extensions-design, "Records in Core", "Held views and generations" |

### Core's process: other roots and threads

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| The hook's held-key mode and hold permit, the newest key taken and whether a held stroke is unsent | Core's published view | Core's thread after every input | the hook, one lock-free load (the listed exception) | "Core"; key holding, "The hook" |
| Keys down, modifiers, sticky and pass-through state, the number of the newest key reported | the hook's decision machine | the hook thread | the hook; reported to Core per transition | the state plan, "Core's process" |
| The busy stamp, `io_beat`, `startup_progress` | the Core page, one writer each | Core's thread; Core's shell I/O; Core's main thread at start | the guardian; the hook's bypass, by the one step limit | the guardian, sections 2.1, 4 and 6; containment, section 3 |
| The GUI's open dialogs, menus and boxes, and the shell list dialog's window and chosen row | `Gui` | the GUI thread | the GUI thread; the chosen row told to Core | the state plan |
| The update check | `Updater` | its jobs | Core | the state plan |
| A blocking work's `not_after` | the work, set by Core | Core | the shell's worker before acting | "Core's queue", `cx.blocking` |

### The speech process and the audio thread

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| Queued utterances, the one current utterance, the preempted ones | `SpeechRoot` | its root, from Core's `Say`, cut and `Cull` | its root | the state plan, "The speech process" |
| Each utterance's ending, once | the speech process | its root, sent as `Ended` | the driver's route; records' maps through wakes | "Items" |
| Speech settings wanted per profile, and the values the driver applied, two versions | `SpeechRoot.settings` | its root | its root | the state plan |
| The synthesizer's start and failures; ducking | `Synth`; `Ducking` | its root | its root | the state plan |
| The audio device and buffers | the audio thread | the audio thread | the audio thread | ADR 0006 |

### The listener

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| The desktop follow's filters | the listener's `Following` | the follow's ask, and each later `Follow` of the desktop, applied in place in the reader step that reads it | the listener's root | "What each ask means" |
| Event registration | `Registration` | the registering worker's completions | the root | "The listener" |
| The pending-foreground hold | `PendingForeground` | the root, from the callback's stamped `GetForegroundWindow` | the root | "The listener" |
| Per application: target handle, identity, worker slots, tokens with positions, the probes begun in the last half second, coalesced items and hung-window reports | `ListenedApp` | the root; the waiter's completion ends it | the root | "The listener" |
| An event's hang state at arrival | the event's `Transit` | the callback | the root, for that event only | "The listener" |

### An outpost

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| The root's life | `Life` | the root | the root | the state plan |
| Elements: backing, window, route, sent position, text objects, `Lost` | `elements` | the root, from completions, held views and its destroy hook | the root; workers by arena id | "An outpost" |
| Requests and their lifecycles, follow registrations, watches | `requests` | the root, from `Ask`, `Cancel` and completions | the root | "An outpost" |
| Worker slots and their generations | `workers` | the root | the root; completions by stamp | "An outpost" |
| A window's creation identity | the element | the root when minting the node | the MSAA read's check | "What each ask means" |

### The supervisor, the guardian and the hosts

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| Children: role, stage, target | `Children` | the supervisor's root, from `Serve`, `Cancel` and worker completions | the root | "The supervisor" |
| Spares and their probes and backoff | `spares` | the root | the root | "The supervisor" |
| A target's exit, for refusing a relaunch | the supervisor's target handle | Windows, through the waiter | the root | "What each ask means" |
| The instance mutex, the restart breaker's history, the session-ending mark, the watched fields' last values | the guardian | the guardian | the guardian | the guardian, sections 3, 6 and 8 |
| A host's lanes: instance store, call state | `HostRoot` | the host's root | the root; the lane's worker by arena | extensions-design, "The host's root" |
| What an instance holds | the host's lane, reported whole by `Holding` | the guest | Core's `held`, written by the reports alone | extensions-design, "Held views and generations" |

## 2. Decisions outside Core's running job

| Decision | Made by | Facts it depends on | Sees each, in order |
|---|---|---|---|
| A ticket resolves, once | driver | the answer, a cancel, the peer's end, the shell's refusal | yes: all are driver inputs or its own records |
| A timer fires | driver | the step's `now`; the timer table | yes |
| An end cause ends the front's request | driver | the waiting line (`LaterKey`, `PendingFocus`); `Versions` (`Committed`, judged only after "run what's pending"); the newest foreground told, waiting or applied (`ForegroundLeft`) | yes: a window's root rides on the tell or answer naming it, and the foreground's owner chain on the foreground tell |
| An entry's place: join, merge, drop | driver, through `arrive` | the waiting line, the front view, the last queued focus | yes |
| A waiting entry ended at a foreground change | driver, through `foreground_changed` | the newest foreground told | yes |
| A waiting entry ended at a peer's end | driver | the ids it names, the ended generation | yes |
| The last queued focus skips a focus below the lock screen | driver | the newest lock state told, waiting or applied | yes |
| A generation ends | driver | the pipe's end of file after every earlier message; the liveness judge's due and vitals | yes |
| A held key's 150 ms release sends it | driver | the key line, its press time | yes; the window it reaches is whatever is in front, an accepted limitation (key holding, "Limitations") |
| A stroke goes with the transitions behind it | driver | the key line | yes |
| Stamps at a key's arrival: fence, Alt, script, sleep, `wasInSayAll` | driver (the hook for the script and sleep) | the key line; the say-all record; the hook's map version and Core's published view | yes: each as NVDA's `executeGesture` judges at the press |
| Stamps at an event's arrival: background setting, on the focus line | driver | `Settings`; `Versions` | yes: as NVDA's `shouldAcceptEvent` judges at arrival |
| The terminal's reading: when to read, what output a key owns, what to push | terminal monitor | its model; the front view; keys sent and their times | yes: the driver tells it each key as it reaches the program, whatever sent it |
| An extension's call order, cancellation, an effect's acceptance, a `Wants` check | extension monitor | its record; the front view; the key fence; attention and the lock state; the instance's scope | yes: attention and the lock state through `newest_told()`, waiting changes included |
| Refuse a send to a hung window | Core's shell | the window's live hang state; the request's window | yes: a live read at the moment it acts |
| Hold or defer a key | the hook | the published hold permit and its window, checked against the window in front; whether a held stroke is unsent | the permit yes, as a listed exception; the unsent stroke from the published view and its own count of keys reported, a guess that can only delay a key, marked as one |
| Pass keys while Core is stale | the hook | the busy stamp, against Core's one step limit | yes; the guardian alone decides a restart, by the same limit |
| Drop an utterance by a cut, `Cull` or fence | speech process | the cut and `Cull` from Core; each utterance's fence | yes: they come in order on Core's pipe |
| Filter an event, coalesce it, hold it for the window | listener | Core's filters, keys and `handled`, from Core's pipe; the event's own stamps | yes: by the pipe's order |
| Hold MSAA tells behind a pending foreground | listener | the callback's stamped `GetForegroundWindow` | yes: its own reads |
| Report an event dropped as hung | listener | the callback's stamp | yes; Core's `Hung` judges the stall |
| An application's exit | listener | its waiter on the process handle | yes |
| Answer "not there" for a reused MSAA window | outpost | the node's creation identity; its destroy hook on the application | yes: its own hook and reads |
| A watch's check counts as the key's effect | outpost | the starting point; caret reads; UI Automation events of the followed node within 60 ms; the bound from the watch's arrival | yes: the watch is asked after Core has sent the key, so its clock starts after the send |
| Skip an act after a `Cancel`; stop at `not_after` | outpost | Core's `Cancel` and due | yes |
| Mark elements `Lost`; abandon a worker | outpost | Core's foreground-stop `Cancel` | yes |
| Refuse a relaunch for a gone target; launch only after the old one is reaped | supervisor | its own process handles | yes |
| Readiness | Core | its keyboard hook installed; the listener's follow registered; its first focus committed | yes: each is an input Core steps in order |
| Restart or stop Core; a hang | guardian | exit codes; the busy stamp, `io_beat`, `startup_progress`; the breaker's history | yes |
| Abandon a lane past the grace | extension host | its lane's call state and clock | yes |

## 3. Mechanisms added to save calls, round trips, wake-ups or time

| Mechanism | Saves | Measurement |
|---|---|---|
| Remote programs for batch steps | calls and time per read | measured: call counts and times pinned in `books/dev/src/reference/performance.md` and `books/dev/src/explanation/design/key-holding.md`, "Costs" |
| Say-all's buffer of up to 10 units held back | none: NVDA's `MAX_BUFFERED_LINES` (`speech/sayAll.py` 238 and 355 to 370), parity, not speed | not needed |
| The terminal's reading outside the queue | latency of typing echo | the 4.1 ms typing echo it rests on ("Who owns a request") |
| The console host's 5 ms caret poll | caret key latency | measured: the console host's caret events come on its 530 ms blink (key holding, "The console host's caret poll") |
| A UI Automation event bringing a watch's check forward | caret key latency | NVDA's own branch (`caretMovementDetectionUsesEvents`); parity, not speed |
| Spare outposts | about 40 ms to start an outpost | measured (ADR 0001, "Spare outposts") |
| Coalescing under Core's keys, the window over `handled` | time and memory under a flood | parity with NVDA's limiter (ruled 2026-11-19) and a bound, not speed |
| A bare `Ack` only once a reader's whole window is stepped | none: the simplest rule that leaves no reader waiting; an earlier ack waits for a measurement | not needed |
| Held views riding on messages already sent | release messages | the release rule itself (ADR 0006); no separate speed claim |
| The listener's event posted through its root, one more hop | none: the simpler design, kept until the backlog measurement says otherwise | the measurement comes first ("Reader reducers and workers") |
| World capture's reads by remote programs | capture time per event | to be measured at the worst case before it stays on ("World capture") |

Not speed mechanisms, so not in this table: one pipe write per guest run, which keeps a run's output whole as it reaches Core (Dickson, 2026-12-04), and the hang check's place in Core's shell, which is ADR 0003's ruling.
