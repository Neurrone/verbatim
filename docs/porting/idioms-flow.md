# Idioms: waiting, timers, threads and events

Part of [the porting guide](readme.md). 33 of NVDA's recurring patterns, each as NVDA's shape with its pinned citation, Verbatim's one expression with a sketch, and the trap a literal translation falls into. Where the area audits proposed two expressions, the one chosen is marked "(Claude, 2026-12-03)" with its reason; the other is not written. The sketch conventions and stand-ins are in [the guide's index](readme.md#sketch-conventions).

## Waiting for the application's reaction to an act

### Send a key, then poll until the value changes

- NVDA: passes the key, then polls a value with short sleeps until it changes, a time limit passes, a script waits, or a focus is pending. `editableText.py:181` (`_caretMovementScriptHelper`, the wait at 70 to 163); `NVDAObjects/window/winword.py:1746`; `NVDAObjects/window/excel.py:1205`; `JABHandler.py:1166`; `NVDAObjects/UIA/wordDocument.py:973`.
- Verbatim: Core's process is the one sender of every key (Dickson, 2026-12-04; the design's "What Core may ask"). The key's job decides the key's fate in Core's order and asks its starting read, which mints the starting point; in the step that answer is applied it passes the key with `core.pass(held)`, `held` being the key itself, which the job owns, so the driver's key line sends the stroke, and asks the watch, `WaitForCaret` from that point, in which the outpost polls every 10 ms until the effect shows or the bound passes, does the after-read the job asked for, and answers once. The shell applies a step's effects in the order emitted, so the stroke goes before the watch's `Ask` is written. The stages' abort causes are NVDA's `isScriptWaiting` and pending-focus checks, judged in Core. The held key's 150 ms release, a `Due` in the key line from its press, sends the stroke whatever the queue's front, and a key so released says nothing. Any probe other than the caret is undecided (index, "Undecided").
- Trap: a poll loop in a job holds the queue and wakes Core per poll; a poll in the outpost that itself asks "is a key waiting" needs a copy of Core's queue.

```rust
/// editableText.py 181 to 192, _caretMovementScriptHelper
let start = cx.ask(Stage::Start /* aborted by Command, Focus */, outpost, step::Read::<CaretStart>::of(node)).await;
// a stage ended, or the stroke already sent or dropped (the key line read again): return, which lets the key go
cx.apply(|core| core.pass(held)).await;   // the stroke goes before the watch's Ask
let watched = cx.ask(
    Stage::Watch /* aborted by Command, Focus */,
    outpost,
    step::WaitForCaret { .. }, // from the starting point, with the unit and the after-reads
).await;
let Ok(found) = watched else { return };
cx.apply(|core| { core.review.caret_moved(found.caret); core.say(found.text) }).await;
```

### Send a key, then read at once

- NVDA: passes the key and reads at once, sometimes after a pump, racing the application. `NVDAObjects/IAccessible/SysMonthCal32.py:21`; `NVDAObjects/IAccessible/qt.py:87`; `appModules/winamp.py:77`.
- Verbatim: the job passes the key and asks the read in the same `cx.apply`'s step, so the shell sends the stroke before the read's `Ask` is written and the read follows the send, as racy as NVDA's. Chosen over a watched wait, which changes NVDA's timing (Claude, 2026-12-03). Core's process sends the key, never the outpost (Dickson, 2026-12-04).
- Trap: a read asked in a later step than the key's pass, after another wait, lets the application's reaction and other inputs come between them, so a replay gives a different answer from run to run.

```rust
/// NVDAObjects/IAccessible/SysMonthCal32.py 21: send, then read the value
cx.apply(|core| core.pass(held)).await;                                     // the stroke's SendInput is emitted as this closure returns
let read = cx.ask(Stage::Read /* aborted by Command */, outpost, step::Read::<DayRead>::of(node)).await;   // its Ask follows the stroke
```

### Send a key, then set own state

- NVDA: passes the key and sets a flag that the events it causes read. `appModules/calculator.py:189` to 190.
- Verbatim: in Core, the job passes the key and changes its record in the same `cx.apply`, so the events the key causes find the new state. In an extension, a command with `pass-through = true`, whose call is made due before the events its key causes.
- Trap: a guest that sets its flag after the key has crossed races the events that key causes.

```toml
[[commands]]
id = "digit"
gestures = ["kb:0", "kb:1"]
pass-through = true   # the call is due before the key's events
```

### Speak or report, then act

- NVDA: speaks first, then acts on the application; or reports before moving, because moving may change the focus. `globalCommands.py:333` (left click); `globalCommands.py:1716` (move focus); `browseMode.py:578`; `cursorManager.py:289`.
- Verbatim: one job says, then asks with an act step (`Activate`, `Select`), which the outpost skips, with every later step, if Core's `Cancel` reached it first. When the act depends on a read, the read and the act are steps of the same batch.
- Trap: an act sent after speech as its own request runs after a later key cancelled the intent; a read and an act in two requests let the application change between them.

```rust
/// globalCommands.py 333, script_leftMouseClick: speak, then act
cx.apply(|core| core.say(msg!("left-click", "Left click"))).await;
cx.ask(Stage::Act /* aborted by Command */, outpost, step::Activate { .. }).await;
```

### Synchronous action, then speech by its result

- NVDA: copies to the clipboard and speaks the outcome in one call. `api.py:399` (`copyToClip`).
- Verbatim: the approved wait for blocking work on Core's own side, then the phrase chosen by its outcome.
- Trap: a blocking call on Core's thread stalls the queue behind the clipboard's owner.

```rust
/// api.py 399, copyToClip
let copied = cx.blocking(Stage::Copy, Clipboard::Write(text)).await;
cx.apply(|core| core.say(match copied {
    Ok(Ok(())) => msg!("copied", "Copied to clipboard"),
    Ok(Err(_)) | Err(_) => msg!("copy-failed", "Unable to copy"),   // the clipboard refused, the work had not started by its not_after, or it was abandoned at a foreground change
})).await;
```

### Wait loop on NVDA's own state

- NVDA: sleeps and re-reads its own last-seen UI Automation focus until a value appears, up to ten 50 ms tries. `appModules/excel.py:31` to 48.
- Verbatim: no form, because Core's own facts are never polled. A node rule vetoes the unknown-role MSAA focus, so the later UI Automation focus is judged on its own; NVDA's redirect within 500 ms is a parity difference recorded as pending.
- Trap: a reader that polls "the last focus" needs a copy of Core's focus.

```toml
[[rules]]
id = "excel-msaa-focus-waits-for-uia"
subject = "node"
backend = "msaa"
match = { window-class = "EXCEL6", role = "unknown" }
action = "veto-focus"
```

### Unbounded wait ended only by a pending focus

- NVDA: loops with no time bound until a focus event is pending. `NVDAObjects/IAccessible/wx.py:51`.
- Verbatim: an ask with Core's due and `Focus` as its abort cause; the bound is a difference stated in the parity ledger. The probe step (a window's existence) is undecided.
- Trap: an outpost loop that ends on "a focus is pending" needs Core's queue; with no bound, a hung application holds the job for ever.

```rust
/// NVDAObjects/IAccessible/wx.py 51 to 60
cx.ask(Stage::Wait /* aborted by Focus */, outpost, [/* probe: step undecided */]).await;
```

### Deferring for the system to catch up

- NVDA: holds foreground judgement for up to two pump cycles until the system's state is consistent. `IAccessibleHandler/internalWinEventHandler.py:233` (`_shouldGetEvents`).
- Verbatim: the listener's `PendingForeground::Holding { until: Due, .. }`; the in-front judgement is still made live at the candidate's turn.
- Trap: pump cycles mean nothing across processes; a listener deciding by its own cycle count drops or admits what Core would judge otherwise.

```rust
enum PendingForeground { Idle, Holding { window: WindowHandle, until: Due, held: NonEmpty<Tell> } }
```

### Fallback chain tried in order

- NVDA: tries one method or driver and, on failure, the next. `NVDAObjects/UIA/wordDocument.py:1100` (remote operations, then the object model, then the key passed on); `synthDriverHandler.py:504` and 562 (`findAndSetNextSynth`).
- Verbatim: by the chain rule (Claude, 2026-12-03, since the audits differed only by the chain's life): the chain is one job's stages when every step after the first is caused only by the previous answer and no other input reads or ends its intermediate state; otherwise it is a record's variants, as the speech process's `Synth::Starting { trying, left }`. A chain whose steps all stay inside one application, needing no fact of Core's between them, is one reader step.
- Trap: a recursive chain across processes leaves the remaining candidates on the stack of whoever started it; if that caller is cancelled, no one owns the rest.

```rust
/// wordDocument.py 1100: one job, one stage per try, each failure a typed outcome
let moved = match cx.ask(Stage::MoveRemote, outpost, [/* remote program */]).await {
    Ok(m) => m,
    Err(_) => cx.ask(Stage::MoveModel, outpost, [/* object model */]).await?,
};
```

## Re-entering the pump and asking what is pending

### Nested pump inside a handler

- NVDA: calls `api.processPendingEvents` inside a script or handler so queued events run first, then continues, often checking the focus again. `api.py:381`; `NVDAObjects/IAccessible/__init__.py:2035`; `browseMode.py:768`; `editableText.py:96`; `NVDAObjects/window/edit.py:1076`; `NVDAObjects/window/excel.py:1222`; `appModules/msimn.py:92`; `appModules/winamp.py:77`.
- Verbatim: the approved "run what's pending" wait when NVDA pumps with `processEventQueue=True`, its default; nothing when NVDA passes `False`, because Core places every arrival in its queue in the step it arrives, so a pending predicate or an abort cause is already current (Claude, 2026-12-03, choosing by NVDA's argument among the audits' four forms). The wait nests as NVDA's pump does: the entries waiting then, and nothing that arrives later, run inside it, each as front, and the paused job resumes before anything else once they have ended, so any record may change across it as NVDA's state does ([the design](../design/rewrite/design.md#cores-queue-and-its-async-rules)). The job holds no request and no obligation at the wait, but may keep its held key, and reads every fact after it, not before; the world-change check catches a read carried across it.
- Trap: re-entering Core's step from inside a job breaks the one-job-at-a-time order; a "pump" in a reader cannot run Core's queue at all, so a literal port becomes a sleep and a re-read.

```rust
/// NVDAObjects/IAccessible/__init__.py 2025 to 2040, event_alert
if cx.read(|core| core.queue.pending_focus()).await {
    cx.run_pending(Stage::Pump).await;
}
if cx.read(|core| core.versions.line_has(self.node)).await {
    return;
}
```

### Is anything of this kind pending

- NVDA: asks whether an event of a kind is queued (`isPendingEvents`) or a script is waiting (`isScriptWaiting`), and returns, skips an act or waits. `eventHandler.py:90`; `scriptHandler.py:333`; `cursorManager.py:253`; `documentBase.py:424`; `virtualBuffers/__init__.py:687`; `browseMode.py:1979`; `NVDAObjects/IAccessible/__init__.py:2723`; `NVDAObjects/JAB/__init__.py:689`; `UIAHandler/__init__.py:772`; `appModules/explorer.py:434` and 506; `appModules/spotify.py:26`.
- Verbatim: in Core, a predicate over `Queue` read through `cx.read` at the decision when no request is out, and the matching abort cause when the check sits inside a wait; both use one predicate function. The running job is not "pending", as NVDA's running script is not in its queue. A guest reads the context's pending facts, which Core reads again at each `Resume`, so a check made after a read, where NVDA makes it, is live as of that read's answer.
- Trap: a counter or flag beside the queue is a second representation of it and drifts; a reader that answers "is a focus pending" needs Core's queue copied to it.

```rust
/// cursorManager.py 253: drop a backed-up move
if cx.read(|core| core.queue.pending_same_kind(JobKind::CaretMove)).await {
    return;
}
```

## Timers and delayed calls

### One-shot delayed call

- NVDA: `core.callLater` or `wx.CallLater` runs a function later on the main thread: a continuation after an act, a toggle-key report, a fake focus, a settle delay. `core.py:1206`; `browseMode.py:1806` and 2049; `IAccessibleHandler/__init__.py:988` and 796; `globalCommands.py:2561`; `keyboardHandler.py:742`; `NVDAObjects/behaviors.py:279`; `NVDAObjects/window/winConsole.py:90`; `ui.py:46`; `appModules/excel.py:100`.
- Verbatim: a `Due` in the variant of the record that owns the behaviour; when it fires, the driver queues the record's wake, whose job at its turn takes it from the record's current variant with `due.take_fired(wake)` and acts only if that variant still holds the timer the wake names ([the state plan](state.md)). The wake is never dropped or ended before its turn. A job never waits on time. A settle delay that should end early on an event is a second transition of the same variant. Chosen over a stage waiting for the settling event with a due, which would hold the queue for the delay (Claude, 2026-12-03). A live range captured for the delay becomes an anchor id the record names.
- Trap: a timer in a reader or host that speaks on firing is a second speaker outside Core's order; a sleep in a job holds the queue.

```rust
/// browseMode.py 1806: activate the chosen element 100 ms after the list closes
enum ElementsList { Closed, Open { dialog: DialogId }, Activating { item: Named<NodeId>, due: Due } }
// the dialog's answer, in turn: Open -> Activating { item, due: core.due_in(Duration::from_millis(100), RecordKey::ElementsList) }
// the elements list's wake, at its turn: Activating whose due.take_fired(wake) is Some -> Closed, then report and move to the item; anything else, nothing
```

### Restartable or cancellable one-shot timer

- NVDA: a timer restarted on each input, or stopped when the work it reports on completes. `virtualBuffers/__init__.py:558` and 593; `braille/brailleHandler.py:719` (`_resetMessageTimer`); `audioDucking.py:123`.
- Verbatim: a `Due` inside the waiting variant; replacing it restarts it, and leaving the variant drops it, so it cannot fire late.
- Trap: a timer held apart from its state fires after the state moved on.

```rust
enum Progress { Quiet { due: Due }, Announced }   // the document load's "Loading document" after 1 s
```

### Repeating poll while a state holds

- NVDA: re-runs work on a timer or at each pump while a state holds. `contentRecog/recogUi.py:228`; `_magnifier/magnifier.py:217`; `winAPI/sessionTracking.py:123` and 69.
- Verbatim: a periodic read of the application is allowed only when all three hold, with the reasons in the parity entry: NVDA polls that fact at that rate; no event or tell reports the change; and a state that ends it bounds the poll, a repeating `Due` in a record's variant or an outpost watch's bound. Core's own facts are never polled. Each periodic read is listed in the performance ledger with its calls per second (Claude, 2026-12-03, the rule the audits lacked). The magnifier's caret follows existing tells and answers; the session's lock state is a system notification arriving as a shell input.
- Trap: a polling thread keeping "the previous value" holds a second copy of a fact; a 12 ms poll into the application costs calls and wakes on the event path.

```rust
/// recogUi.py 228: refresh while the result is shown
enum Recognition { Idle, Recognizing { call: Call<RecogResult> }, Showing { result: RecogResult, refresh: Due } }
```

### Debounce or stabilise delay

- NVDA: batches change notifications behind a short timer, or waits for text to stop changing. `nvdaHelper/vbufBase/backend.cpp:85`; `NVDAObjects/behaviors.py:381` and 479 (`LiveText.STABILIZE_DELAY`).
- Verbatim: the process that receives the raw changes first and in order keeps the debounce: the injection helper keeps its own; Core keeps LiveText's stabilise delay as a `Due` in the terminal's reading state, because Core orders the change signals (Claude, 2026-12-03).
- Trap: a debounce in two places doubles the delay; one in a process that sees the changes after a crossing loses their order.

```rust
enum Reading { /* .. */ Holding { group_last: Instant, told: Told, typing: Due }, /* .. */ }
```

### Pending value with two consumers

- NVDA: stores a value spoken either by a 250 ms timer or by the next gain focus, whichever comes first. `eventHandler.py:343` to 376 (the virtual desktop name).
- Verbatim: one value, consumed by whichever transition comes first, so it is spoken once.
- Trap: a timer and a focus handler each holding the value speak it twice or not at all.

```rust
enum DesktopName { Idle, Pending { name: String, due: Due } }
```

### Notify once after start

- NVDA: registers on `postNvdaStartup` and unregisters inside the handler. `screenCurtain/_screenCurtain.py:175`.
- Verbatim: a variant recording the debt; Core's start transition queues the job that pays it.
- Trap: a self-unregistering callback fires before Core can speak, or never.

```rust
enum Curtain { Off, AwaitingWarning { span: Span, dialog: DialogId }, On { span: Span }, Failed { told: Told } }
```

### Connection retry and blocking wait for a connection

- NVDA: a thread sleeps and retries; the secure-desktop instance blocks its main thread up to a second for the connection. `_remoteClient/transport.py:705` and 738; `_remoteClient/client.py:85` to 91.
- Verbatim: `Link::Connecting { attempts, retry: Due }`; the start does not wait, and speech that needs the connection follows the link's transition.
- Trap: a sleeping thread holds connection state no one can see or end; a blocking wait at start delays all speech.

```rust
enum Link { Off, Connecting { attempts: NonZeroU32, retry: Due }, Connected { id: ConnId, role: Role }, CertificateRefused { fingerprint: Fingerprint } }
```

## Threads, foreign callbacks and cross-thread reads

### Background work with its result posted to the main thread

- NVDA: a thread does slow work and posts completion with `wx.CallAfter`, `callLater` or `queueFunction`. `updateCheck.py:377` and 428; `addonStore/network.py:118`; `virtualBuffers/__init__.py:556` and 590; `speech/manager.py:590`.
- Verbatim: a job on a worker, or a request a record's variant owns as a `Call`; the completion is an input stamped with the worker's generation, with one ending, and it queues the owning record's wake, which advances the record in turn, as NVDA's posted completion runs on its main thread.
- Trap: a worker writing into shared state or speaking runs outside Core's order; without a generation, a late completion is applied to its successor.

```rust
enum Updater { Waiting { next: Due }, Checking { job: JobId }, Downloading { job: JobId, version: Version }, Ready { file: PathBuf }, Failed { error: UpdateError, next: Due } }
```

### Foreign-thread callback calling straight into an object

- NVDA: a hook or RPC callback calls an object's event method on its own thread. `winConsoleHandler.py:173`; `displayModel.py:319`; `NVDAHelper/__init__.py:442`.
- Verbatim: the callback records a fact and posts a tell in a `Transit`; the reader's root orders it and Core judges it in order. A callback makes no decision and keeps no record.
- Trap: a callback that judges or speaks on its own thread is a second writer.

```rust
// the reader's root, not the callback
fn step(&mut self, input: Input) -> Effects { /* Callback(transit) -> coalesce, then send within the window */ }
```

### Background monitor thread with an event flag and a sleep

- NVDA: a thread waits on an event, sleeps to stabilise, reads text and queues speech. `NVDAObjects/behaviors.py:468` (`LiveText._monitor`).
- Verbatim: a read the terminal monitor owns, with "told, not yet read" as its variants and the stabilise delay a `Due`. It is one of Core's two monitors: its handler takes the change tells, the answers and the due out of turn, as NVDA's monitor thread reads as changes come, and queues only the speech job. No thread holds state. A port never adds a monitor of its own.
- Trap: the thread's last-read text is a copy of the record's; a flag with no owner is hand-written concurrency.

```rust
enum Reading { Idle { follow: Call<FollowEnd> }, Reading { read: Call<Output>, since: Instant, told: Told }, /* .. */ }
```

### Hook-thread read of main-thread state at the press

- NVDA: the keyboard hook or gesture executor reads the focus, sleep mode, say-all state or a sending flag on its thread. `inputCore.py:565` to 581; `_remoteClient/client.py:546` (set at 638); `browseMode.py:446`; `scriptHandler.py:129`.
- Verbatim: the hook reads a view Core published at a version and stamps the press with that version; Core judges anything that speaks at the key's turn, against its current records. A fact is stamped at the press only where NVDA judges it at the press, as `wasInSayAll` (design, async rule 8). Chosen over a view "listed as a copy" with no version, which cannot say which state it reflected (Claude, 2026-12-03). The hook's lock-free load of held-key mode stays the one listed exception.
- Trap: the hook thread reading Core's live state is a race; a hook that resolves the script itself is a second judge.

```rust
// the press carries the map version it was bound under; Core re-judges it at the key's turn
struct Press { stroke: Stroke, bound_under: MapVersion, say_all: SayAllAtPress }
enum SayAllAtPress { Running, NotRunning }   // inputCore.py 574 to 581, wasInSayAll
```

### Event-thread read of main-thread state at arrival

- NVDA: UI Automation's callback thread reads the focus, the last queued focus and pending events to drop or redirect before queueing. `UIAHandler/__init__.py:772`, 809 and 902.
- Verbatim: the job's `arrive`, which reads the `QueueView` and returns `Join` or `Drop` and writes no record, the job's tag with `SupersedeQueued` to replace a queued one, or a stamp under async rule 8; never a copy of Core's focus in a reader.
- Trap: a listener-side copy of the focus is the readers' ancestry-cache failure CLAUDE.md cites.

```rust
fn arrive(&self, q: &QueueView) -> Arrival { /* a drop, or the place to join */ }
```

### Map shared between two threads with no owner

- NVDA: the main thread writes a context-to-rectangle map that the drawing thread reads. `visionEnhancementProviders/NVDAHighlighter.py:520`, 570 and 187.
- Verbatim: the drawing root owns the map; Core sends it effects, and it changes the map in its own step.
- Trap: a shared map behind a lock is a second writer and a lock on the event path.

```rust
struct Overlay { rects: BTreeMap<Context, Rect> }   // changed only by the overlay root's step
```

### Job for a dedicated COM thread with a live re-check

- NVDA: queues a registration to the multithreaded apartment's thread, which re-checks that the element is still the focus. `UIAHandler/__init__.py:697` and 701 to 711.
- Verbatim: a job to the outpost's registering worker; the re-check is replaced by Core's order: the follow is opened only by the commit's transition, so never for a focus already replaced.
- Trap: the worker's "still the focus" check needs Core's focus copied to it.

```rust
// in the commit's transition: the new follow's Call replaces the old in the committed value, whose drop cancels the old follow
let follow = core.call(outpost, step::Follow::of(target), RecordKey::Focus, Ends::Never);
```

### Bounded callback queue that drops the oldest

- NVDA: a fixed-size queue of callbacks into the main thread drops the oldest and releases its handles. `JABHandler.py:564`.
- Verbatim: first-in, first-out pipes with coalescing by key and a window over the held view's `handled`; releases follow held views and arenas, so nothing dropped leaks a handle.
- Trap: dropping a message that carries a handle leaks it or releases it on the wrong thread.

```rust
fn merge_key(&self) -> Option<MergeKey>   // a newer event replaces a waiting one with its key
```

### A host that reads its asker's state

- NVDA: the 32-bit synthesizer host calls back into NVDA for configuration values. `_bridge/clients/synthDriverHost32/launcher.py:53`.
- Verbatim: the values travel in the request; the protocol has no host-initiated query.
- Trap: a call back into the asker is a re-entrant request it may be blocked on.

```rust
// the settings a read or a call needs ride in it, as the configurability phase's profiles do
```

## Event acceptance, filtering and coalescing

### Callback-thread prefilter or veto hook

- NVDA: drops an event on the callback thread before queueing it, by fixed tests or by asking the app module. `UIAHandler/__init__.py:763` to 798; `appModuleHandler.py:786` and 791; `UIAHandler/__init__.py:1100`; `appModules/1password.py:12`.
- Verbatim: rules as data in the listener's desktop follow's filters, applied by the listener with no crossing; any other drop is a job's `arrive` returning `Drop`. No module code runs in a reader.
- Trap: extension code called from the listener's callback puts a host call on the event path and makes the listener a judge.

```toml
[[rules]]
id = "drop-1password-property-floods"   # appModules/1password.py 11 to 20, issue 10508
subject = "event"
match = { kind = ["name-change", "item-status"] }
action = "drop"
```

### Requested events

- NVDA: an app module or overlay asks for background events of a kind from its process, removed when the process ends. `appModules/outlook.py:129`; `appModules/zoom.py:12`; `eventHandler.py:451`; `NVDAObjects/UIA/__init__.py:2737`.
- Verbatim: an `accept` rule in the listener's desktop follow's filters, computed by Core from the registrations its records hold (the module's instance in `Application`), so the follow's next update leaves it out once its owner ends (Claude, 2026-12-03, joining the audits' two forms: the filter is the listener's data, its owner a Core record).
- Trap: a registration made as a side effect of building an object and undone by a clean-up function has two writers and leaks when the clean-up is missed.

```toml
[[rules]]
id = "outlook-date-picker-focus"   # appModules/outlook.py 129
subject = "event"
match = { kind = "focus", window-class = "rctrl_renwnd32" }
action = "accept"
```

### Pump flush with a newest-first focus run

- NVDA: each pump flushes the limiter and runs focus candidates newest first. `IAccessibleHandler/__init__.py:1019`; `IAccessibleHandler/orderedWinEventLimiter.py:82`.
- Verbatim: `Queue` placement with its caps and the menu slot; each focus is a job of its own, grouped in rounds ([the design](../design/rewrite/design.md#cores-queue-and-its-async-rules)).
- Trap: limiting in the listener by its own cycle and again in Core gives two coalescers with different windows.

```rust
struct Queue { waiting: VecDeque<Waiting>, round: EntryId, front: Front, menu: MenuSlot, /* .. */ }
```

### Coalesce to the newest and act at the next cycle

- NVDA: a mouse hook records the newest position; the pump acts on it once. `mouseHandler.py:109` and 277.
- Verbatim: one job kind with a tag and the policy `SupersedeQueued`, so that the newest replaces a queued one past the current round. Two can be queued at once, so at its turn the job reads the newest queued position ([the design](../design/rewrite/design.md#cores-queue-and-its-async-rules)).
- Trap: a shared "latest position" written by the hook and read by Core is a flag with no owner.

```rust
/// mouseHandler.py 109 and 277: the newest move of those past the round
const fn tag(&self) -> Option<Tag> { Some(Tag::MouseMove) }
const fn policy(&self) -> Policy { Policy::SupersedeQueued }
```

### Latest-wins slot with acknowledgement

- NVDA: queues braille writes in one slot under a lock, written by an APC with a waitable timer for the display's acknowledgement. `braille/brailleHandler.py:599` and 1092.
- Verbatim: the driver host's reducer.
- Trap: a lock and an APC across processes is hand-written concurrency.

```rust
enum Driver { Idle, Writing { job: JobId }, AwaitingAck { until: Due, next: Option<Cells> } }
```

### In-process callback that filters and extracts at the event

- NVDA: a helper inside the application filters live-region events and extracts text that exists only then. `nvdaHelper/remote/ia2LiveRegions.cpp:109`.
- Verbatim: the injection helper applies Core-sent filters on the event's own facts, extracts what exists only then, stamps live window facts and tells; Core judges everything else.
- Trap: a helper that also judges against the focus holds a copy of Core's state inside the application.

```rust
// the helper's tell carries the text and the politeness it extracted; Core's live-region feature judges it
```
