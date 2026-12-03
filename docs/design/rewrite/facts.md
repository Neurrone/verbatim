# Fact ownership in the rewrite

The three tables `REVIEW.md` requires of a design ("Reviewing a design"), for the whole of the rewrite's design: every fact in every process with its one owner, its writers and its readers; every decision made outside Core's running job, with each fact it depends on and whether the deciding process sees it, in order; and every mechanism added to save calls, round trips, wake-ups or time, with its measurement. Each row was found by a grep of [design.md](design.md), [the state plan](../../porting/state.md), [text-interface.md](text-interface.md), [extensions-design.md](extensions-design.md), [containment](../containment.md), [the guardian](../guardian.md) and [key holding](../../../books/dev/src/explanation/design/key-holding.md), as they stand on 2026-12-04, and names the section that states it. A record's planned shape is the state plan's and is not repeated here.

Terms are the design's ("Terms"). "In turn" means written by the running job through `cx.apply`; "the driver" means Core's driver writing its own records out of turn; "a handler" means a monitor's handler.

## Findings

Rows that fail, each with the sequence that shows it. They are reported, not fixed.

### Two owners or two writers

1. **Whether a held key is still unsent is held twice: the driver's key line and the hook's decision machine.** The design makes `Keys` the driver's record ("Core"), but the hook defers every later transition while "any key held back has not yet reached the application" (key holding, "Keys behind a held key"), which today's machine judges from its own line (`has_outstanding`, `passed_on`, `books/dev/src/reference/crates/verbatim-input.md`); the state plan's hook machine lists only `Sticky` and `PassThrough`, so the design states neither the copy nor how the hook learns a stroke went. Sequence: Down is held; its 150 ms release fires in Core and sends it; the user types `a` before the hook learns of the send, so the hook defers `a` behind a stroke Core has already sent, and `a` waits for Core's next step instead of passing. That copy can only delay a key, never reorder one, so it is a guess that costs time, but it is neither listed nor marked as one.
2. **The hung window's stall is ended by two judges.** The listener's once-per-stall report mark (`hung_marks`, "The listener") and Core's `Hung::Stalled`, ended by its own half-second check ("Core", `Application`), each judge when a stall ends, and the design does not say what clears the listener's mark. Sequence: a window hangs; the listener reports it once and marks it; Core enters `Stalled` and plays the sound; the window recovers for a second with no event reaching the listener, and Core's half-second check moves `Hung` to `Responding`; the window hangs again; the listener, its mark still set, does not report, so Core never re-enters `Stalled`, plays no sound and keeps no recovery entry for the second stall, while the shell's live check still refuses each send.
3. **An extension instance's held ids are the host's fact, copied into Core's `held`.** The host reports the whole set in each `Holding` item, and the lane's handler also adds the ids each read returns (extensions-design, "Held views and generations"), so `held` has two sources. No failing sequence was found, since the lane runs one call and its `Holding` item follows each `Final` on one pipe, but `REVIEW.md` makes a fact with two owners a must-fix whatever sequences pass.
4. **Core's liveness is judged twice from one busy stamp.** The hook's bypass judges Core stale after 1 second (containment, section 3) and the guardian's hang limit after the longest legitimate step, expected 2 to 5 seconds (the guardian, section 6). Sequence: a terminal flood's diff runs Core's thread for 1.5 seconds; the hook passes keys unheld, so a key typed then reaches the application ahead of a held key still waiting (containment's own limitation), while the guardian judges Core alive and nothing restarts. The skeleton phase lists naming one judge as an item; the design names none.

### Decisions made without a fact they need

5. **The terminal's monitor is not told of a key its 150 ms release sent.** The terminal's rules take keys "in the order they reached the program, each with that time" (`books/dev/src/explanation/design/terminal-model.md`, rule 18), and the design tells the monitor of a passed key only through a job's `core.tell` or `ended_waiting` (rule 9's obligation), but the release fires out of turn in the driver, which tells no monitor. Sequence: in a console, a held Down waits behind a front stuck on a slow read; after 150 ms the driver sends it; the program redraws; the monitor's output read finds the change with no key in its window and speaks it as the program's output; the key's own job later finds its stroke sent and says nothing, and its tell, if it makes one, reaches the monitor after the read was judged.
6. **An extension's effects are judged in the lane's handler by facts the handler cannot read.** Every effect is judged on arrival "by attention" (the application in front) and "by the lock-screen rule" (extensions-design, section 9; `docs/porting/extensions.md`), and the lane is a monitor, whose handler receives only its own record and the front view ("Core's state"). The foreground and the lock state are `Foreground`'s, an in-turn record, and a change of either may be waiting in the queue as a newer version. Sequence: Windows locks while a focus read is the front, so the lock entry waits; an `on-command` call's `speak` effect arrives; the handler can read neither the applied lock state nor the waiting one, so it cannot apply the lock-screen rule the design requires there.
7. **The supervisor decides readiness on a fact of Core's.** The skeleton phase makes readiness the supervisor's decision, "announced only once every hook is installed and Core knows the focus" (`docs/roadmap/skeleton.md`, the supervisor's root), and no message in the design tells the supervisor that Core knows the focus. Sequence: every hook is installed and the supervisor announces ready while Core's first focus job still waits on its walk, so a harness waiting for readiness starts its first step before the focus is known.

### Mechanisms added for speed with no measurement

8. **Say-all reads 20 units ahead where NVDA reads one** (text-interface, "Say-all"; marked `PERF(port)`). The call counts and times are measured (`books/dev/src/reference/performance.md`, "Say-all, UIA": 1.0 to 1.6 ms a read remotely), but no measurement shows NVDA's one unit per read missing a budget.
9. **A classic progress bar's read is a record request outside the queue "so no key waits behind it"** ("Who owns a request", Dickson, 2026-11-21). No figure shows a key missing its budget behind a bar's read in the queue; the reason is a ruling of Dickson's, so the finding is his to keep or remove.
10. **The host writes every item of one guest run in one pipe write, "so they add no wake"** (extensions-design, "The messages"). No measurement.
11. **The shell's hang check before each send was placed in the shell because it "costs no hop per request"** (async rule 5). The check itself is a correctness mechanism; its placement for speed has no measurement, and the alternative, the reader's own check, is not shown to miss a budget.
12. **A bare `Ack` is sent only after `W/2` of a reader's messages** ("Messages"), to save messages. No measurement, and `W` itself is not yet a figure.

### Rows the design leaves unstated

These have no stated writer, so no sequence can be derived from the design; each needs its owner stated before it can pass.

- The backend probe verdicts: `Application`'s backend cache "including the probe verdicts" ("Core") and the listener's `ListenedApp.probes` ("The listener") both hold probes, and the design states no writer of either.
- The shell list: the GUI's `Gui::Running { shell_list }` (the state plan, "Core's process: its other roots") and the shell list record in `Features` that owns the walk ("Who owns a request") both name it, and the design does not say which fact each holds.
- `ForegroundLeft` judges a request's window against "the tree and owner chain of the newest foreground window told" ("Ending the front's request"), and the design does not say which message carries a window's place in that tree and chain.

## 1. Facts

### Core: in-turn records

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| The committed focus: node, line, ids, `FocusKind` facts | `Versions` | the focus job's commit; each focus kind's feature jobs for its own facts; the `PeerEnded` entry's detach | jobs; the `Committed` end cause (driver); the held view (driver); the hook view's publication | "Core", `Versions` |
| The committed focus's follow | its `Call` in `Versions` | the commit's transition; the driver resolves its ticket | the committed focus's wake | "What each ask means" |
| The foreground applied, the input desktop, the lock state and what it saved, the plain object's facts | `Foreground` | foreground, desktop and lock entries | jobs; `PlainAnswerer`; the last queued focus's lock-screen test (driver, which also reads waiting lock entries) | "Core", `Foreground` |
| An application's identity, sleep mode, hung windows and sound mark, backend verdicts, bars, documents | its `Application` | its `Process` item's entry creates it; in-turn entries and wakes; its `ProcessExited` entry ends it | jobs; the hook view's publication (sleep) | "Core", `Application` |
| Unfocused terminals' models | their `Application` | in-turn transitions: insertion, the cap's eviction, a model given back by the monitor's job | jobs; the cap's count | "Core's state", monitors |
| The serving lifecycle of the listener, an application, a host | `Serving` in its peer record | the `PeerEnded` entry; the due's wake that asks `Serve` again | jobs | "Core", `Peers` |
| The listener's desktop follow | the listener's `Extra`, its ticket | the listener's start; filter updates by a `Filter` batch | jobs; the pipe's order for which filters a tell passed | "What each ask means" |
| Settings and the profile stack | `Settings` | in-turn jobs | jobs; the background-setting stamp (driver, at arrival); the listener's filters, sent | "Core", `Settings` |
| Each feature's state (say-all with `spoken`, navigator, start marker, menus, typed word, elements list, extensions' lifecycle) | its record in `Features` | its jobs and wakes | jobs; the say-all stamp at a key's arrival (driver) | the state plan, "Core: feature records" |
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
| The key line: strokes, deferred transitions, Alt and toggle keys, say-all's carry-over, each held stroke's 150 ms release | `Keys` | the driver: a key's arrival, a release firing, `core.pass` when the closure returns, `ended_waiting`'s effects; the guardian's panic path takes it whole | jobs after a wait; the say-all stamp; the panic path | "What Core may ask"; "Core", `Keys`; the guardian, section 2.2 |
| Stamps on an entry: key fence, Alt down, background setting, on the focus line, a key's script, sleep mode and `wasInSayAll` | the entry | the driver at arrival | the entry's job | async rule 8 |

### Core: monitors

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| The focused terminal's model and reading state, with its tickets and dues | the terminal's monitor | its handler; the model arrives by a commit's `core.tell` and leaves by a job it pushes | jobs through `&Core`; the cap's count | "Core's state", monitors |
| An extension instance's lifecycle, lane, due calls, `held` and dialog | the instance's monitor, in its `Application` or its extension's `Active` state | its handler, from `Effect`, `Wants`, `Holding` and answers | jobs; the held view | extensions-design, "Records in Core" |

### Core's process: other roots and threads

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| The hook's held-key mode and hold permit | Core's published view | Core's thread after every input | the hook, one lock-free load (the listed exception) | "Core"; key holding, "The hook" |
| Keys down, modifiers, sticky and pass-through state | the hook's decision machine | the hook thread | the hook; reported to Core per transition | the state plan, "Core's process" |
| A held key not yet sent, as the hook defers by it | the hook's decision machine and `Keys` (finding 1) | the hook; the driver | the hook | key holding, "Keys behind a held key" |
| The busy stamp, `io_beat`, `startup_progress` | the Core page, one writer each | Core's thread; Core's shell I/O; Core's main thread at start | the guardian; the hook's bypass (finding 4) | the guardian, sections 2.1 and 4 |
| The GUI's open dialogs, menus and boxes | `Gui` | the GUI thread | the GUI thread | the state plan |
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
| The desktop follow's filters | the listener's `Following` | Core's `Filter` and the follow's ask, applied in the reader step that reads them | the listener's root | "What each ask means" |
| Event registration | `Registration` | the registering worker's completions | the root | "The listener" |
| The pending-foreground hold | `PendingForeground` | the root, from the callback's stamped `GetForegroundWindow` | the root | "The listener" |
| Per application: target handle, identity, worker slots, tokens with positions, probes, stall marks, coalesced items | `ListenedApp` | the root; the waiter's completion ends it | the root | "The listener" |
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
| What an instance holds | the host's lane, reported whole by `Holding` (finding 3) | the guest | Core's `held` | extensions-design, "Held views and generations" |

## 2. Decisions outside Core's running job

| Decision | Made by | Facts it depends on | Sees each, in order |
|---|---|---|---|
| A ticket resolves, once | driver | the answer, a cancel, the peer's end, the shell's refusal | yes: all are driver inputs or its own records |
| A timer fires | driver | the step's `now`; the timer table | yes |
| An end cause ends the front's request | driver | the waiting line (`LaterKey`, `PendingFocus`); `Versions` (`Committed`, judged only after "run what's pending"); the newest foreground told, waiting or applied (`ForegroundLeft`) | yes, except the request window's tree and owner chain (unstated, above) |
| An entry's place: join, merge, drop | driver, through `arrive` | the waiting line, the front view, the last queued focus | yes |
| A waiting entry ended at a foreground change | driver, through `foreground_changed` | the newest foreground told | yes |
| A waiting entry ended at a peer's end | driver | the ids it names, the ended generation | yes |
| The last queued focus skips a focus below the lock screen | driver | the newest lock state told, waiting or applied | yes |
| A generation ends | driver | the pipe's end of file after every earlier message; the liveness judge's due and vitals | yes |
| A held key's 150 ms release sends it | driver | the key line, its press time | yes; the window it reaches is whatever is in front, an accepted limitation (key holding, "Limitations") |
| A stroke goes with the transitions behind it | driver | the key line | yes |
| Stamps at a key's arrival: fence, Alt, script, sleep, `wasInSayAll` | driver (the hook for the script and sleep) | the key line; the say-all record; the hook's map version and Core's published view | yes: each as NVDA's `executeGesture` judges at the press |
| Stamps at an event's arrival: background setting, on the focus line | driver | `Settings`; `Versions` | yes: as NVDA's `shouldAcceptEvent` judges at arrival |
| The terminal's reading: when to read, what output a key owns, what to push | terminal monitor | its model; the front view; keys sent and their times | no: a key the 150 ms release sent is not told (finding 5) |
| An extension's call order, cancellation, an effect's acceptance, a `Wants` check | extension monitor | its record; the front view; the key fence; attention and the lock state; the instance's scope | no: attention and the lock state are `Foreground`'s (finding 6) |
| Refuse a send to a hung window | Core's shell | the window's live hang state; the request's window | yes: a live read at the moment it acts |
| Hold or defer a key | the hook | the published hold permit and its window, checked against the window in front; its own line | the permit yes, as a listed exception; the line from its own copy (finding 1) |
| Pass keys while Core is stale | the hook | the busy stamp | yes, but the guardian judges the same fact (finding 4) |
| Drop an utterance by a cut, `Cull` or fence | speech process | the cut and `Cull` from Core; each utterance's fence | yes: they come in order on Core's pipe |
| Filter an event, coalesce it, hold it for the window | listener | Core's filters, keys and `handled`, from Core's pipe; the event's own stamps | yes: by the pipe's order |
| Hold MSAA tells behind a pending foreground | listener | the callback's stamped `GetForegroundWindow` | yes: its own reads |
| Report a hung window once per stall | listener | the callback's stamp; its mark | no clear for its mark is stated (finding 2) |
| An application's exit | listener | its waiter on the process handle | yes |
| Answer "not there" for a reused MSAA window | outpost | the node's creation identity; its destroy hook on the application | yes: its own hook and reads |
| A watch's check counts as the key's effect | outpost | the starting point; caret reads; UI Automation events of the followed node within 60 ms; the bound from the watch's arrival | yes: the watch is asked after Core has sent the key, so its clock starts after the send |
| Skip an act after a `Cancel`; stop at `not_after` | outpost | Core's `Cancel` and due | yes |
| Mark elements `Lost`; abandon a worker | outpost | Core's foreground-stop `Cancel` | yes |
| Refuse a relaunch for a gone target; launch only after the old one is reaped | supervisor | its own process handles | yes |
| Readiness | supervisor | every hook installed; Core knows the focus | no: nothing tells it Core's focus (finding 7) |
| Restart or stop Core; a hang | guardian | exit codes; the busy stamp, `io_beat`, `startup_progress`; the breaker's history | yes |
| Abandon a lane past the grace | extension host | its lane's call state and clock | yes |

## 3. Mechanisms added to save calls, round trips, wake-ups or time

| Mechanism | Saves | Measurement |
|---|---|---|
| Remote programs for batch steps | calls and time per read | measured: call counts and times pinned in `books/dev/src/reference/performance.md` and `books/dev/src/explanation/design/key-holding.md`, "Costs" |
| Say-all's read of 20 units ahead | calls | counts measured; no budget miss shown for one unit per read (finding 8) |
| The terminal's reading outside the queue | latency of typing echo | the 4.1 ms typing echo it rests on ("Who owns a request") |
| A classic progress bar's read outside the queue | key latency | none; a ruling (finding 9) |
| The console host's 5 ms caret poll | caret key latency | measured: the console host's caret events come on its 530 ms blink (key holding, "The console host's caret poll") |
| A UI Automation event bringing a watch's check forward | caret key latency | NVDA's own branch (`caretMovementDetectionUsesEvents`); parity, not speed |
| Spare outposts | about 40 ms to start an outpost | measured (ADR 0001, "Spare outposts") |
| Coalescing under Core's keys, the window over `handled` | time and memory under a flood | parity with NVDA's limiter (ruled 2026-11-19) and a bound, not speed |
| A bare `Ack` only after `W/2` messages | messages | none (finding 12) |
| One pipe write per guest run | wake-ups | none (finding 10) |
| The hang check placed in the shell | a hop per request | none (finding 11) |
| Held views riding on messages already sent | release messages | the release rule itself (ADR 0006); no separate speed claim |
| The listener's event posted through its root, one more hop | none: the simpler design, kept until the backlog measurement says otherwise | the measurement comes first ("Reader reducers and workers") |
| World capture's reads by remote programs | capture time per event | to be measured at the worst case before it stays on ("World capture") |
