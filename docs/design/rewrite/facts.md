# Fact ownership in the rewrite

The three tables `REVIEW.md` requires of a design ("Reviewing a design"), for the whole of the rewrite's design: every fact in every process with its one owner, its writers and its readers; every decision made outside Core's running job, with each fact it depends on and whether the deciding process sees it, in order; and every mechanism added to save calls, round trips, wake-ups or time, with its measurement. Each row was found by a grep of [ADR 0007](../../../books/dev/src/reference/adr/0007-the-rewrite.md), [the state plan](../../porting/state.md), [text-interface.md](text-interface.md), [extensions.md](../extensions.md), [containment](../containment.md), [the guardian](../../../books/dev/src/reference/adr/0010-the-guardian.md), [key holding](../../../books/dev/src/explanation/design/key-holding.md) and the protocol's design, as they stand on 2026-12-07, and names the section that states it. A record's planned shape is the state plan's and is not repeated here.

Terms are the design's ("Terms"). "In turn" means written by the running job through `cx.change`; "the reducer" means Core's reducer writing its own records out of turn; "a handler" means a monitor's handler.

## Findings

Every decision is made on facts its decider sees, in order, except where its row in section 2 says otherwise. Two things are open, each for its phase: how a Windows Terminal tab's end is observed, and the wait by which a holding extension call's entry takes the call's items (books/dev/src/reference/adr/0007-the-rewrite.md, "Limits").

## 1. Facts

### Core: in-turn records

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| The committed focus: its lifecycle (none yet, `Live`, `Detached`), the commit's number, its program, its ancestry's entries (identity, nearest window, read, and for a `Live` ancestor the outpost's node of it), and its node | `core.focus` (`machinery/focus/record.rs`) | the machinery's focus job's commit; the `PeerEnded` entry's detach, when the ancestry holds a node of the ended reader, which keeps the ancestry and the number and drops every node | jobs through `core.focus()` and the `FocusNode` handles it lends; the reducer's half-second check; the held view (reducer); the hook view's publication | "Core", the focus record |
| A focus-ancestry control's behaviours and their facts (`Composed`) | its ancestry entry in the committed focus's record (`objects/behaviours.rs`) | the commit, which chooses them (`choose`, the program's rules, then each behaviour's needs); each behaviour's named transitions for its own facts | each list's behaviour entries; `Presented::of`, through each behaviour's overrides; `features::focus_text` for the hook's view | the state plan, "Core: the focus" |
| The behaviours of an event's control outside the focus ancestry | the event's job, a value | the event's start, from the role and text pattern its tell caches and its tell's window class, or the read that makes its data; unread when a tell caches neither | that event's list | [`machinery/events.rs`](../../../crates/verbatim-core-rewrite/src/machinery/events.rs) |
| The committed focus's follow | its `Ticket` in the committed focus's `Live` | the commit's transition; the reducer resolves it | the reducer; the focus job, which pumps the follow's waiting items when its walk meets the committed focus (ADR 0003, "The narrow ordering rule") | "What each ask means" |
| What was last said of each control of the focus ancestry, property by property (NVDA's `_speakObjectPropertiesCache`) | its ancestry entry's `Reported` in the committed focus's record (`features/announcement.rs`) | the announcement's `speak` and `remember`, in the job that speaks | an event's data, which Core makes as the event starts and again after a hook's `rewrite`: `gained`, `lost` and whether a value was heard | the state plan, "Core: the focus" |
| The late results about the focus, one per `FocusSlot` | their `Ticket`s in the committed focus's `Live` | `keep_for`, for a handle of the committed focus; the commit, which keeps them for the same object and drops them for another; the detach drops them | none: each ticket's drop ends its request | "Who owns a request" |
| The foreground object | `Foreground`, `core.foreground` (`machinery/foreground.rs`) | the focus commit's foreground steps | the steps' own tests; the hook view's publication | "Core", `Foreground` |
| The return to the user's desktop, due after a desktop switch | `DesktopReturn`, `core.desktop` (`machinery/desktop.rs`) | the desktop switch's job; the return's own job | the reducer, which queues the return's job when it is due | "Core", `Foreground` |
| The lock state and what it saved, planned | not placed | the lock's entries | jobs; the reducer: the last queued focus's lock-screen test | "Core", `Foreground` |
| Which window is in front | Windows; Core keeps no copy | Windows | Core, which asks at its half-second check; the listener, with each event | "The front window" |
| Which applications Core knows of, by their keys (`ProcessKey`) | `Applications.by_key`, a set (`machinery/applications.rs`) | the `Started` job queued at its `Process`, or a drain's read of a window's program, adds; the `Exited` job queued at its run's `ProgramExited` drops | jobs, by the key their input carried; the `Started` job's watch | "Core", `Application`; the protocol's design, change 19 |
| An application's sleep mode, hung windows and sound mark, bars' last reported percentages and documents, planned | its `Application`, in place of the key alone | in-turn entries (a stall by a hung-window tell's job) | jobs; the hook view's publication (sleep) | "Core", `Application`; the protocol's design, change 19 |
| The serving lifecycle of the listener, a program's run, the unassigned outposts, a host | `Serving` in `Peers`, keyed by address (`Listener`, `Outpost(ProcessRun)`) | the first question about the program; the address's half of a peer's end, at its child's exit; the due's job that runs it again; the `Gone` entry | jobs; the reducer | "Core", `Peers`; the protocol's design, change 1 |
| Which runs are watched for their exit | Core: the runs `Applications.by_key` holds | the `Started` job, for a run it adds | Core's shell, which waits on each (`crates/verbatim-core-shell/src/shell/children.rs`, `watch_run`) | the protocol's design, change 4 |
| The program names in force: each focus-ancestry entry's program name, as of the commit | its ancestry entry in `core.focus` | the focus commit, from each answer's `Program` | the derived profile stack | "Core", `Settings` |
| Settings values, the profiles with their triggers, the user's choice, and the hold of the program names while the focus is in Verbatim's own program | `core.settings` (`machinery/settings.rs`) | `Cx::set_setting` for values; the focus commit alone for the hold; the choice and the profiles by the settings dialog and file once they hold profiles | `Core::setting`; the background-setting stamp (reducer, at arrival); the listener's filters, sent | "Core", `Settings` |
| The profile stack | none: derived at each read from the choice, say-all, the hold or the committed ancestry's program names, and the base | | `Core::setting`; `Shared::tell_stack`, at the end of every acting `Cx::with` and before each `Say`, which emits it to speech when it differs from the stack told | "Core", `Settings` |
| The profile stack the speech reducer was last told | the reducer, `core.reducer.told_stack`, set to Core's starting stack | `Shared::tell_stack` | `Shared::tell_stack` | "Core", `Settings`; the protocol's design, change 11 |
| The review position: `Unset`, or a range of the focus's text | the committed focus's record, `Reach::Watched.review`; the navigator is the committed focus, held by no record | the commit, which starts it `Unset`; `Cx::review_to`, in turn, for the commit held; the reader's end drops it | review jobs, through `Core::focus().review()` at their turn | the state plan, "Core: feature records" |
| Each feature's state (say-all with its `KeptNode`, reader position and `spoken`, start marker, menus, typed word, elements list, the shell list's walk and items, extensions' lifecycle) | its record in `Features` | its jobs; say-all's `stop`, from a key's cut job and `Shared::cut`, in turn; the shell list's chosen row told by the GUI as an input | jobs; `say_all_reads` (the settings' stack and hold, a press's stamp, the unsent keys' carry at a modifier's arrival) | the state plan, "Core: feature records"; "Who owns a request" |
| Focus speech's subjects | the utterance's record in `core.utterances` | `Shared::say_about` at the `Say`; the reducer removes it at the utterance's `Ended` | the commit's judge, in `Core::commit` | the state plan, "Core: the focus" |
| Which objects of a reader Core holds | the references in records, jobs and requests | whatever copies or drops one | the held view | "References and held views" |
| The press count: the last command run, when, and how many times again | `Presses`, built as `core.presses` (`machinery/commands.rs`) | the machinery alone: a command's entry starting; the `Forget` job a press that runs no command queues | command jobs, through `Core::press_count` | [`machinery/commands.rs`](../../../crates/verbatim-core-rewrite/src/machinery/commands.rs) |

### Core: the reducer's records, written out of turn

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| Requests out, with each ticket's `Out` half and owner | the generation's `Out` in `Links` | the reducer: asks, answers, cancels, drops, the peer's end | the reducer; dumps | "Core", `Links` |
| Timers | the timer table | `queue_after` (in turn or in a handler) enters; the reducer fires and removes; its ticket's drop cancels | the reducer; the shell, through `Reducer::next_due` | "Core's state" |
| A late result whose job has not run | the waiting entry, with what it came from (`Waiting.of`) | the reducer queues it; its ticket's drop removes it | the job | "Core's state" |
| The jobs of an utterance's marks not yet reached | the reducer's `Utterances` | `say_marked` enters; a `Mark` queues those up to it; `Ended` or the ticket's drop removes the rest | the reducer | "Items" |
| Core's children: the `listener`, each program's outpost in `outposts` by its run, the unassigned outposts in `pool`, where a child is held saying which pair's messages it is written; each child's generation and state (`Starting`, `Up`, `Ending`); a `Starting` child's waiting requests | the reducer | `Launched`, `LaunchFailed`, `Opened`, `Unopened`, the first `Ping`'s answer, the pipe's end of file, the liveness judge, `Gone`, `Exited` | the reducer; `cx.ask` for "not there" unsent; the hook view; the control plane's status | the protocol's design, changes 1, 2, 5 and 9 |
| A child's launch resources: pipe ends, job, process handle and its thread-pool wait, trace section | Core's shell thread, keyed by asker and number | the launch thread creates them and hands them over in `Launched`; the shell thread alone inserts and releases | the shell I/O thread; the waits | the protocol's design, changes 1 and 17 |
| The ignored processes | Core's shell | its start, from `VERBATIM_IGNORE_PIDS` | `Open`; the listener, from its launch line | the protocol's design, change 5 |
| Withdrawn requests whose calls may still run | the generation's `withdrawn` in `Links` | the reducer: a withdrawal enters; a later result about the program, the program's exit or a stop removes | the reducer, to send the foreground stop | "The front window" |
| A peer's "heard from" due | its `Generation` | every message the peer sends moves it | the liveness judge | "Liveness" |
| The waiting jobs, the front, the paused stack with what each paused job runs (`Runs`, and for the watch pump the round it widened), the round's last id, and the planned menu slot | the jobs in `Jobs`, the reducer's `Shared.jobs`; the round and its last id in `Queue`, `core.queue` | the reducer: arrivals, the events a newer one replaces, the front's start and end, a pause and its resume | what ends a caret pass; the front view; `Jobs::focus_waits`, read through `cx.queued`, which counts the focus job paused in its pump as a focus waiting | "Core's queue and its async rules" |
| Each window's API verdict, by window handle alone, standing half a second from its probe's start | `core.verdicts` (`machinery/reducer/verdicts.rs`) | the reducer alone, by the record's visibility: each tell's probe as the tell arrives, and every probe an answer carries as the answer reaches its request; a write keeps a standing verdict and drops those no longer standing | the MSAA focus job, once, at its first turn (`Cx::decide`); every walk, sent those standing as its request is sent | [parity](../../parity/backends.md#when-a-focuss-window-is-judged) |
| NVDA's last queued focus: the listener's token for a UI Automation focus, or the object Core read; its writing rules are [the focus idioms](../../porting/idioms-focus.md#last-queued-focus-against-the-focus-executed) | `LastQueuedFocus` in `core.queue` (`machinery/queue/last_focus.rs`) | the reducer as each focus joins, and the re-take; planned: skipping one below the lock screen while locked | the duplicate tests and refusals, through its methods; the cap's exemption; the held view | "Core", the last queued focus |
| The MSAA events no pump has sorted, in NVDA's limiter, with the deferral until the foreground's window is in front (`Defer`) | `Unsorted` in the pump's request, `core.queue` (`machinery/pump.rs`) | the reducer as each MSAA tell arrives; the drain, which judges the deferral by the shell's read of the window in front and takes the events | the drain | [Core's pump, drain and waits](../../../books/dev/src/explanation/design/pump.md) |
| The unsent keys: strokes, which of them were dropped, deferred transitions, Alt and toggle keys, say-all's carry-over from a modifier to the next key (`UnsentKeys.carry`), each held stroke's release | `Keys`, built as `core.keys` | the reducer: a key's arrival, a release firing, `cx.send_key` and `cx.send_caret_key`, the end of its job, a switch away from the user's desktop, the hook's reset; the guardian's panic path takes it whole | jobs after a wait; the say-all stamp; the panic path; the terminal's monitor, told each key as it reaches the program | "What Core may ask"; "Core", `Keys`; the guardian, section 2.2 |
| Whether a job may still send its held key | the unsent keys, by the key in the job's entry in `Jobs` | the reducer | the reducer, as the job calls `cx.send_key` or `cx.send_caret_key` | "What Core may ask" |
| Stamps on an entry: `latest_key`, Alt down, background setting, on the focus ancestry; for a command, its `Pressed`, which names the command and holds `wasInSayAll` | the entry | the reducer at arrival, `Pressed` made only by `commands::resolve` | the entry's job | async rule 8 |

### Core: monitors

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| Every terminal's model, for the terminal's life; the focused terminal's reading state, with its tickets and dues, and the keys that reached the program with their times | the terminal monitor | its handler alone, told focus changes and a terminal's end by jobs, and each key by the reducer as it sends or passes it | jobs through `&Core` | "Core's state", monitors; "What Core may ask" |
| An extension instance's lifecycle, lane, due calls, the handles it was given and those it keeps, and dialog | the instance's monitor, in its `Application` or its extension's `Active` state | its handler, which judges nothing of Core's: calls due and results told by jobs | jobs; the outposts, told which handles are held | [the extension system](../extensions.md), "Hosts and messages" |
| The objects a holding call's reads returned | its job | the answers of `cx.ask` | the held view | "References and held views" |

### Core's process: other reducers and threads

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| Whether the hook may hold keys back, and what text the focus has (`HookForeground`) | Core's published view | Core's thread after every input | the hook, one lock-free load (the listed exception) | "Core"; key holding, "The hook" |
| What the hook does with each command's keys, and which of Core's tables of them is in force (`HookTable`) | Core's commands (`features::COMMANDS`); its published table | Core's thread: the first before the hook is installed, a later one as a step's effect | the hook, one lock-free load a key | [`verbatim-input-windows`](../../../crates/verbatim-input-windows/src/lib.rs), "The table of keys" |
| Keys down, modifiers, sticky and pass-through state, and the places it held or deferred and has not seen come back | the hook's decision machine | the hook thread, a place cleared as its sent stroke comes back through the hook | the hook; reported to Core per transition | "Core"; key holding, "Keys behind a held key" |
| The busy stamp | the Core page | Core's thread | the guardian; the hook's bypass, by the one Core activity limit | the guardian, sections 2.1, 4 and 6; containment, section 3 |
| The GUI's open dialogs, menus and boxes, and the shell list dialog's window and chosen row | `Gui` | the GUI thread | the GUI thread; the chosen row told to Core | the state plan |
| The update check | `Updater` | its jobs | Core | the state plan |
| A blocking work's `not_after` | the work, set by Core | Core | the shell's worker before acting | "Core's queue", `cx.blocking` |

### The speech reducer and the audio thread, in Core's process

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| Queued and handed-on utterances, each one record with the place it goes on from, and whether speech is paused | `SpeechReducer` (`queue`, `handed`, `pause`) | the speech reducer, from Core's `Say`, `StopAllSpeech` and `DropStaleSpeech`, posted by Core's shell, and the hook's `KeyPressed` and `TogglePause` | the speech reducer | [Speech](../../../books/dev/src/explanation/design/speech.md), "The queue" |
| Each utterance's ending, once | the speech reducer, by its `UtteranceEnd` | the speech reducer, posted as `SpeechProgress::Ended` | Core's reducer, for the jobs of its marks | [Speech](../../../books/dev/src/explanation/design/speech.md), "The queue" |
| The running host's descriptors and the values it runs | `Running` | the speech reducer, from the host's answers | the speech reducer; Core, by `SpeechApplied` | [Speech](../../../books/dev/src/explanation/design/speech.md), "The synthesizer's hosts"; the values wanted and the ring's position are Core's ([the settings design](../settings-owner.md)) |
| The synthesizer's start and failures, each synthesizer host's link (`StartingLink`, `Up`, `Ending`) | `Synth`; `ending` | the speech reducer, from the `Launched`, `Exited` and frames Core's shell posts it | the speech reducer | [Speech](../../../books/dev/src/explanation/design/speech.md), "The synthesizer's hosts" |
| The audio device and buffers | the audio thread | the audio thread | the audio thread | ADR 0006 |

### The listener

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| The kinds of event told | the listener's hook, every kind NVDA's pump hooks (`LISTENER_EVENTS`) | nobody: fixed | the listener's hook | `crates/verbatim-listener-logic-rewrite/src/lib.rs` |
| Event registrations | the registration thread; the reducer for which follows are registering | the reducer's effects; the thread's replies | the reducer | the protocol's design, change 10 |
| Per program: its key and name, worker slots, the probes begun in the last half second | `ListenedApp` | the reducer, made at its `Process`; a watched run's exit ends it | the reducer | "The listener"; the protocol's design, change 4 |
| The wait on each watched run | Core's shell, its table keyed by the run | the shell, at Core's effect; removed as its exit is told | the shell | the protocol's design, change 17 |
| A program's start and its windows' destruction | the listener | its reads of events' processes, and its hooks | Core, in order on one pipe | the protocol's design, change 8 |
| A program's exit | Core's shell | its thread-pool wait on the run | Core, as `ProgramExited`; the listener, by Core's `Exited` | the protocol's design, change 8 |
| An event's hang state at arrival | the event's `UnopenedElement` | the callback | the reducer, for that event only | "The listener" |

### An outpost

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| The reducer's life | `Life` | the reducer | the reducer | the state plan |
| Elements: backing, window, sent position, text objects, `Lost` | `elements` | the reducer, from completions, held views and abandoned workers | the reducer; workers by arena id | "An outpost"; "What each ask means" |
| Requests and their lifecycles, follow registrations, watches | `requests` | the reducer, from `Ask`, `Cancel` and completions | the reducer | "An outpost" |
| Worker slots and their generations | `workers` | the reducer | the reducer; completions by stamp | "An outpost" |
| Its state, `Unassigned` or `Assigned`, and its program's run and handle | its reducer's decoder state | its decoder, at `Assign` | the reducer | the protocol's design, change 2 |

### The guardian and the hosts

| Fact | Owner | Writers | Readers | Where stated |
|---|---|---|---|---|
| The instance mutex, the restart breaker's history, the session-ending mark, the watched fields' last values | the guardian | the guardian | the guardian | the guardian, sections 3, 6 and 8 |
| A dead Core's generation being waited out: its process handles, the clean wait's deadline and the 2-second bound | the guardian | the guardian | the guardian | the guardian, section 7 |
| A host's lanes: instance store, call state | `HostRoot` | the host's reducer | the reducer; the lane's worker by arena | [the extension system](../extensions.md), "Hosts and messages" |

## 2. Decisions outside Core's running job

| Decision | Made by | Facts it depends on | Sees each, in order |
|---|---|---|---|
| A ticket resolves, once | reducer | the answer, a cancel, the peer's end, the shell's refusal | yes: all are reducer inputs or its own records |
| A timer fires | reducer | the step's `now`; the timer table | yes |
| A joining command withdraws the front's caret pass | reducer | the waiting jobs | yes |
| Whether a UI Automation focus is native, so whether it waits as a focus | reducer, as the tell arrives | the tell's window class and the probe the listener attached | yes: all are the tell's own; the probe is the listener's, from its own record or fresh, so it can disagree with Core's verdicts inside a half second where one probe timed out, an approved limit ([parity](../../parity/backends.md#when-a-focuss-window-is-judged)) |
| An event replaces a waiting one | reducer, by their kinds | the waiting jobs and the round | yes |
| Give up the running job's wait; stop a request in a newer one's way | reducer | the check's `InUse`; the requests' windows and programs; the announced focus | yes, but for what is in use, which is as old as its read |
| A waiting entry ended at a peer's end | reducer | the ids it names, the ended generation | yes |
| The last queued focus skips a focus below the lock screen | reducer | the newest lock state told, waiting or applied | yes |
| A generation ends, or a child that never became ready | reducer | the pipe's end of file after every earlier message; the liveness judge's due and vitals; before the first `Ping`'s answer, the start deadline armed at `Launch` (`HANDLING_DEADLINE`, [the model's limits](../../../crates/verbatim-model/src/lib.rs)) or `LaunchFailed` | not always: an answer still in the peer's pipe is read after the due is judged ("Liveness") |
| A request out to a hung window ends | reducer | the shell's half-second check of the request's window | yes: its answers are reducer inputs |
| A held key's release sends it | reducer | the unsent keys, the key's press time | yes; the window it reaches is whatever is in front, an accepted limitation (key holding, "Limitations") |
| A held key its job let go is sent | reducer | the unsent keys | yes |
| The unsent keys are dropped at a switch away from the user's desktop, or a reset of the hook's unsent keys | reducer | the listener's tell, or the hook's report | yes, as each arrives |
| A stroke goes with the transitions behind it | reducer | the unsent keys | yes |
| Stamps at a key's arrival: `latest_key`, Alt, `wasInSayAll` | reducer | the unsent keys and their carry; the say-all record | yes |
| A key's effect on speech (`KeySpeech`) and its modifier role, carried on Core's `Press` | the hook, as the key arrives | the key, Shift held, the interrupt settings in its `DecisionConfig`; input help and sleep mode, which only Core sees, are not live yet | yes while input help and sleep mode are not live |
| Which command a press runs, and whether it may | Core's thread, as the key arrives (`commands::resolve`) | the committed focus's ancestry and its behaviours, the user's map, the lock state, sleep mode, input help | yes: as of the jobs run before the press, as NVDA binds against its committed focus (ADR 0003, "Keys and commands") |
| Stamps at an event's arrival: background setting, on the focus ancestry | reducer | `Settings`; `core.focus` | yes: as NVDA's `shouldAcceptEvent` judges at arrival |
| The terminal's reading: when to read, what output a key owns, what to push | terminal monitor | its model; the front view; keys sent and their times | yes: the reducer tells it each key as it reaches the program, whatever sent it |
| An extension's call order and cancellation by the order rule | extension monitor | its own record: the calls due and the one running | yes; an effect, a `Wants` and a command's start are judged in turn, so are not here |
| Refuse a send to a hung window | Core's shell | the window's live hang state; the request's window | yes: a live read at the moment it acts |
| Hold a key, or defer one behind a held key | the hook | the published hold permit and its window, checked against the window in front; its own unsent keys | the permit by the listed exception; its unsent keys yes: it sees each key it swallows and each stroke that comes back |
| Pass keys while Core is stale | the hook | the busy stamp, against the one Core activity limit; its own unsent keys | yes: it defers only behind a key it holds and reads no view of Core's; the guardian alone decides a restart |
| Drop an utterance by `StopAllSpeech`, `DropStaleSpeech` or its `latest_key` | speech reducer | `StopAllSpeech` and `DropStaleSpeech` from Core; each utterance's `latest_key` | yes: Core's shell posts them in order |
| A synthesizer host's start, end and fallback | speech reducer | `Launched`, `Exited`, the host's frames, posted to its inbox | yes, in the order the shell posts them |
| Merge an event into one not yet sent, and hold a message back while too many are unhandled | listener; outpost | the event's merge key (the model's table of what merges); `handled`, from Core's pipe | yes: by the pipe's order |
| Answer a `Barrier` | listener; outpost | its workers' jobs; the events it holds | yes, but for an event still inside a Windows callback |
| Report every event dropped for a hung window (listener) or heard from one (outpost) | listener; outpost | the window's hang state, read as the event arrives | yes: each for its own event; neither keeps a mark, and Core's `Hung` alone judges the stall |
| Skip blocking work past its `not_after` | Core's shell worker | the time Core set, carried with the work; the machine's clock | yes: the worker is its one judge, and Core never ends the work by its own clock |
| A watched run is gone, or its id names a later process | Core's shell, as it begins the watch and from its thread-pool wait | the run's key; the process now | yes: read at the moment |
| Which run an event's process is, against the listener's record | listener's main thread | the record; the event's read, made earlier on a callback thread | no, the read can be older: so the record changes only to a later run, an older read's event is dropped, and no exit is told from a read (the protocol's design, change 4) |
| Drop an ignored process's event | listener | its launch line's list; the event's process and top-level process | yes; the list does not change in a run |
| Skip an act after a `Cancel`; stop at `not_after` | outpost | Core's `Cancel` and due | yes |
| Mark elements `Lost`; abandon a worker | outpost | Core's foreground-stop `Cancel` | yes |
| A program can be read, and its key and integrity level | Core's shell, inline at `Open` | the process now; the key Core holds; the ignored list | yes: read at the moment, stepped as the next input |
| Decode by state; end with `ProgramGone` when its run is gone at `Assign` | outpost | its own state; its program's process now | yes |
| Why a child ended | each child, as its exit code | its own end | yes |
| Readiness | Core, at the end of every step | its keyboard hook installed; the listener's registration `Barrier` answered `Idle`; its first focus committed; Verbatim's own outpost `Up`; two unassigned outposts `Up` | yes: each is a record of Core's |
| Restart or stop Core; a hang; the clean wait over, and the 2-second bound | guardian | exit codes; the busy stamp, read once a second while the judgement is on; the `started` event; the breaker's history; the generation job's processes, waited on by handle | yes |
| Abandon a lane past the grace | extension host | its lane's call state and clock | yes |

## 3. Mechanisms added to save calls, round trips, wake-ups or time

| Mechanism | Saves | Measurement |
|---|---|---|
| Remote programs for batch steps | calls and time per read | measured: call counts and times pinned in `legacy:books/dev/src/reference/performance.md` and `legacy:books/dev/src/explanation/design/key-holding.md`, "Costs" |
| Say-all's buffer of up to 10 units held back | none: NVDA's `MAX_BUFFERED_LINES` (`speech/sayAll.py` 238 and 355 to 370), parity, not speed | not needed |
| The terminal's reading outside the queue | none: NVDA's monitor thread, whose place outside the queue is ruled (ADR 0003) | not needed |
| Unassigned outposts | about 40 ms to start an outpost | measured ([Focus in Core](../../../books/dev/src/explanation/design/focus-in-core.md), "Spare outposts") |
| Coalescing by the model's table, the window over `handled` | time and memory under a flood | parity with NVDA's limiter (ruled 2026-11-19) and a bound, not speed |
| A bare `Ack` only once a reader's whole window is stepped | none: the simplest rule that leaves no reader waiting; an earlier ack waits for a measurement | not needed |
| Held views riding on messages already sent | release messages | the release rule itself (ADR 0006); no separate speed claim |
| The listener's event posted through its reducer, one more hop | none: the simpler design, kept until the backlog measurement says otherwise | the measurement comes first ("Reader reducers and workers") |
| Run recording's reads by remote programs | capture time per event | to be measured at the worst case before it stays on ("Run recording") |

Not speed mechanisms, so not in this table: one pipe write per guest run, which keeps a run's output whole as it reaches Core, and the hang check's place in Core's shell, which is ADR 0003's ruling.
