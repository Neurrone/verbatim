# Idioms: waiting, timers, threads and events

Part of [the porting guide](readme.md). NVDA's recurring patterns, each as NVDA's shape with its pinned citation, Verbatim's one expression, with a sketch where no other example shows it, and the trap a literal translation falls into. Where the area audits proposed two expressions, the one chosen is marked "(Claude, 2026-12-03)" with its reason; the other is not written. The sketch conventions and stand-ins are in [the guide's index](readme.md#sketch-conventions), and the records' shapes are in [the state plan](state.md).

## Waiting for the application's reaction to an act

### Send a key, then poll until the value changes

- NVDA: passes the key, then polls a value with short sleeps until it changes, a time limit passes, a script waits, or a focus is pending. `editableText.py:181` (`_caretMovementScriptHelper`, the wait at 70 to 163); `NVDAObjects/window/winword.py:1746`; `NVDAObjects/window/excel.py:1205`; `JABHandler.py:1166`; `NVDAObjects/UIA/wordDocument.py:973`.
- Verbatim: Core's process sends every key ([Asking the readers](readers.md#the-held-caret-key)). The key's job decides the key's fate in Core's order and asks its starting read, which mints the starting point; in the step that answer arrives it sends the key, `cx.send_caret_key()`, and runs the caret wait, NVDA's `_hasCaretMoved` as a loop in the job (`has_caret_moved`, `machinery/commands_and_events/caret.rs`): each pass checks for a waiting command, drains with `cx.drain`, checks for a waiting focus and caret events, then asks the outpost for one read compared with the starting point, with a 10 ms `cx.sleep` after each pass from the fourth, until the effect shows or the bound passes. The shell applies a step's effects in the order emitted, so the stroke goes before the first pass's `Ask` is written. A command that joins while a pass is out withdraws it at once. The held key's release ([the unsent keys](../../crates/deterministic/verbatim-core/src/lib.rs)) sends the stroke whatever the queue's front, and `cx.send_caret_key` then fails (`KeyEffect::KeySent`), so the job says nothing. For any value but the caret, the job sends the key with `cx.send_key()?`; how it waits for the value is undecided (index, "Undecided").
- Trap: a poll run in the outpost cannot see Core's queue, so it cannot end at a waiting command or focus as NVDA's does; the loop stays in the job, a round trip per pass ([ADR 0003](../../books/dev/src/reference/adr/0003-readers-tell-core-asks.md)).

The code is the caret example in `crates/deterministic/verbatim-core/src/lib.rs`, which is compiled.

### Send a key, then read at once

- NVDA: passes the key and reads at once, sometimes after a pump, racing the application. `NVDAObjects/IAccessible/SysMonthCal32.py:21`; `NVDAObjects/IAccessible/qt.py:87`; `appModules/winamp.py:77`.
- Verbatim: the job sends the key and then asks the read, with no wait between, so the shell sends the stroke before the read's `Ask` is written and the read follows the send, as racy as NVDA's. A key that went late, or was never held, still reads and speaks. Chosen over a watched wait, which changes NVDA's timing (Claude, 2026-12-03).
- Trap: a read asked in a later step than the key's pass, after another wait, lets the application's reaction and other inputs come between them, so a replay gives a different answer from run to run.

```rust
/// NVDAObjects/IAccessible/SysMonthCal32.py 21: send, then read the value
cx.send_key()?;   // fails only if the key never reaches the program
let day = cx.ask(node, step::Read::<DayRead>::of(node)).await?;
```

### Send a key, then set own state

- NVDA: passes the key and sets a flag that the events it causes read. `appModules/calculator.py:189` to 190.
- Verbatim: in Core, the job calls `cx.send_key()?;` and then changes its record with `cx.change(..)`, with no wait between, so the events the key causes find the new state. A key that went late, or was never held, still changes it. In an extension, a command with `pass-through = true`, whose call is made due before the events its key causes.
- Trap: a guest that sets its flag after the key has crossed races the events that key causes.

```toml
[[commands]]
id = "digit"
gestures = ["0", "1"]   # and 2 to 9, and the number pad's
pass-through = true   # the call is due before the key's events
```

### Speak or report, then act

- NVDA: speaks first, then acts on the application; or reports before moving, because moving may change the focus. `globalCommands.py:333` (left click); `globalCommands.py:1716` (move focus); `browseMode.py:578`; `cursorManager.py:289`.
- Verbatim: one job says, then asks with an act step (`Activate`, `Select`), which the outpost skips, with every later step, if Core's `Cancel` reached it first. When the act depends on a read, the read and the act are steps of the same batch.
- Trap: an act sent after speech as its own request runs after a later key cancelled the intent; a read and an act in two requests let the application change between them.

```rust
/// cursorManager.py 285 to 294: speak the unit, then select it
speak_text_info(&mut cx, unit, TextUnit::Line, Reason::Caret).await?;
cx.ask(node, step::Select { .. }).await?;
```

### Synchronous action, then speech by its result

- NVDA: copies to the clipboard and speaks the outcome in one call. `api.py:399` (`copyToClip`).
- Verbatim: the approved wait for blocking work on Core's own side, then the phrase chosen by its outcome. Core reads the clipboard and does not write it yet: the first port that copies adds the write, `WriteClipboard` in the sketch, under `held` in `works!` ([A command](changes.md#a-command)).
- Trap: a blocking call on Core's thread stalls the queue behind the clipboard's owner.

```rust
/// api.py 392 to 420, copyToClip, and ui.py 219 to 241
if text.is_empty() {
    return Ok(());   // nothing is copied or said
}
// `?`: the user left the focus's window while it hung, so the job ends in silence.
let copied = cx.blocking(WriteClipboard(text.clone())).await?;
cx.say(match copied {
    Ok(()) => Span::phrase(Phrase::Copied(text)),   // "Copied to clipboard: {text}", and "{n} characters" in place of a text of 1,024 or more
    Err(_) => Span::message(Message::CopyFailed),   // "Unable to copy": the clipboard refused
});
```

### Wait loop on NVDA's own state

- NVDA: sleeps and re-reads its own last-seen UI Automation focus until a value appears, up to ten 50 ms tries. `appModules/excel.py:31` to 48.
- Verbatim: no form, because Core's own facts are never polled. An event rule that refuses the unknown-role MSAA focus leaves the later UI Automation focus to be judged on its own. That rule is not written yet; its form is that of `syslink-container-focus` with `event = "refuse"`, and NVDA's redirect within 500 ms is then a difference for the parity ledger.
- Trap: a reader that polls "the last focus" needs a copy of Core's focus.

### Unbounded wait ended only by a pending focus

- NVDA: loops with no time bound until a focus event is pending. `NVDAObjects/IAccessible/wx.py:51`.
- Verbatim: a wait that only a waiting focus ends is not built yet. Core's due bounds it, a difference stated in the parity ledger. The probe step (a window's existence) is undecided.
- Trap: an outpost loop that ends on "a focus is pending" needs Core's queue; with no bound, a hung application holds the job for ever.

```rust
/// NVDAObjects/IAccessible/wx.py 51 to 60
cx.ask(window, [/* probe: step undecided */]).await?;
```

### Deferring for the system to catch up

- NVDA: holds foreground judgement for up to two pump cycles until the system's state is consistent. `IAccessibleHandler/internalWinEventHandler.py:233` (`_shouldGetEvents`).
- Verbatim: Core's drain, which sees every queued event in order, defers by `Defer::Until { window, tries }` (`crates/deterministic/verbatim-core/src/machinery/commands_and_events/msaa_events/internal_win_event_handler.rs`) for at most two pumps; the listener tells each event at once, with what was in front as it was heard.
- Trap: pump cycles mean nothing across processes; a listener deciding by its own cycle count drops or admits what Core would judge otherwise.

### Fallback chain tried in order

- NVDA: tries one method or driver and, on failure, the next. `NVDAObjects/UIA/wordDocument.py:1100` (remote operations, then the object model, then the key passed on); `synthDriverHandler.py:504` and 562 (`findAndSetNextSynth`).
- Verbatim: by the chain rule (Claude, 2026-12-03, since the audits differed only by the chain's life): the chain is one job's stages when every step after the first is caused only by the previous answer and no other input reads or ends its intermediate state; otherwise it is a record's variants, as the speech reducer's `Synth::Starting { trying, left }`. A chain whose steps all stay inside one application, needing no fact of Core's between them, is one reader step.
- Trap: a recursive chain across processes leaves the remaining candidates on the stack of whoever started it; if that caller is cancelled, no one owns the rest.

```rust
/// wordDocument.py 1100 to 1127: one job, one stage per try, each failure a typed outcome
let moved = match cx.ask(node, by_text_pattern).await {
    Ok(moved) => moved,
    Err(_) => match cx.ask(node, by_object_model).await {
        Ok(moved) => moved,
        Err(NotRead::Step(StepFailed::Refused(StepRefusal::Unsupported))) => {
            cx.say(Span::message(Message::NoSentences));   // "Navigating by sentence not supported in this document"
            cx.send_key()?;
            return Ok(());
        }
        Err(why) => return Err(why.into()),
    },
};
```

## Re-entering the pump and asking what is pending

### Nested pump inside a handler

- NVDA: calls `api.processPendingEvents` inside a script or handler so queued events run first, then continues, often checking the focus again. `api.py:381`; `NVDAObjects/IAccessible/__init__.py:2035`; `browseMode.py:768`; `editableText.py:96`; `NVDAObjects/window/edit.py:1076`; `NVDAObjects/window/excel.py:1222`; `appModules/msimn.py:92`; `appModules/winamp.py:77`.
- Verbatim: `cx.drain(Drain::Flush(press.may_flush()))` when NVDA pumps with `processEventQueue=True`, its default, and `cx.drain(Drain::Only)` when NVDA passes `False`, which drains the MSAA events Core has heard into the queue and runs nothing ([Core's pump, drain and waits](../../books/dev/src/explanation/design/pump.md)). Only a command's job runs the queue, by the `MayFlush` its `Pressed` gives ([Core's pump, drain and waits](../../books/dev/src/explanation/design/pump.md)). Where NVDA pumps in a handler, the port judges the queue's pending facts instead ("Is anything of this kind pending"), as the Taskbar's "drop this if a focus waits" does. The wait nests as NVDA's pump does: the entries waiting then, and nothing that arrives later, run inside it, each as front, and the paused job resumes before anything else once they have ended, so any record may change across it as NVDA's state does ([ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), "Values that go stale across a wait"). The job holds no request and no obligation at the wait, but may keep its held key, and reads every fact after it, not before; the world-change check catches a read carried across it.
- Trap: re-entering Core's step from inside a job breaks the one-job-at-a-time order; a "pump" in a reader cannot run Core's queue at all, so a literal port becomes a sleep and a re-read.

```rust
/// browseMode.py 766 to 769, script_passThrough
focus_last_focusable(&mut cx, &document).await?;
cx.drain(Drain::Flush(press.may_flush())).await;   // the command's own `Pressed`
cx.send_key()?;                 // what the focus became is read after the wait, not before
```

### Is anything of this kind pending

- NVDA: asks whether an event of a kind is queued (`isPendingEvents`) or a script is waiting (`isScriptWaiting`), and returns, skips an act or waits. `eventHandler.py:90`; `scriptHandler.py:333`; `cursorManager.py:253`; `documentBase.py:424`; `virtualBuffers/__init__.py:687`; `browseMode.py:1979`; `NVDAObjects/IAccessible/__init__.py:2723`; `NVDAObjects/JAB/__init__.py:689`; `UIAHandler/__init__.py:772`; `appModules/explorer.py:434` and 506; `appModules/spotify.py:26`.
- Verbatim: in Core, a predicate over the queue's jobs (`Jobs`) read through `cx.queued` at the decision when no request is out, as the caret key's wait reads it at each pass. The running job is not "pending", as NVDA's running script is not in its queue, but a focus job paused in its watch pump is: `queue::focus_waits` counts it as a focus waiting, as NVDA's queue holds that focus behind the changes the pump runs (ADR 0003, "The narrow ordering rule"). An event is asked for by NVDA's name for it, and by its object when NVDA gives one: `cx.event_waits::<E>(Some(&on))`, which makes no call, so an MSAA object reached by other ids is not matched. Asking it of a focus does not compile. A guest reads the context's pending facts, which Core reads again at each `Resume`, so a check made after a read, where NVDA makes it, is live as of that read's answer.
- Trap: a counter or flag beside the queue is a second representation of it and drifts; a reader that answers "is a focus pending" needs Core's queue copied to it.

```rust
/// cursorManager.py 253, isScriptWaiting: any command that waits, not only another move
if cx.queued(queue::command_waits) {
    return Ok(());
}
```

## Timers and delayed calls

### One-shot delayed call

- NVDA: `core.callLater` or `wx.CallLater` runs a function later on the main thread: a continuation after an act, a toggle-key report, a fake focus, a settle delay. `core.py:1206`; `browseMode.py:1806` and 2049; `IAccessibleHandler/__init__.py:988` and 796; `globalCommands.py:2561`; `keyboardHandler.py:742`; `NVDAObjects/behaviors.py:279`; `NVDAObjects/window/winConsole.py:90`; `ui.py:46`; `appModules/excel.py:100`.
- Verbatim: `cx.queue_after(delay, job)` for `core.callLater`, its ticket in the variant of the record that owns the behaviour; when it fires, the reducer queues the job, which leaving the variant removes ([the state plan](state.md)). No newer job replaces it. Putting a ticket in place of another cancels the older one, which `callLater` does not, so waits that must all happen need a place each. A job never waits on time. A settle delay that should end early on an event is a second transition of the same variant. Chosen over a stage waiting for the settling event with a due, which would hold the queue for the delay (Claude, 2026-12-03). A live range captured for the delay becomes an anchor id the record names. `wx.CallLater`, which runs outside NVDA's event queue, is `cx.run_ahead_after(delay, job)`: the job runs once no job runs, ahead of what waits, or inside the next drain ([Core's pump, drain and waits](../../books/dev/src/explanation/design/pump.md)).
- Trap: a timer in a reader or host that speaks on firing is a second speaker outside Core's order; a sleep in a job holds the queue, so `cx.sleep` is only for a loop NVDA itself runs with `time.sleep` on its main thread, such as the caret wait.

```rust
/// browseMode.py 1777 to 1806: report the chosen element and move to it, 100 ms after the list closes
enum ElementsList { Closed, Open { dialog: DialogId }, Moving { item: NodeRef, due: Ticket } }
// the dialog's answer, in turn, takes Open to Moving { item, due }
cx.queue_after(Duration::from_millis(100), || Job::Move).keep(move |core, due| core.features.elements_list.moving(item, due));
// Job::Move, at its turn, takes Moving to Closed, then reports the item and moves to it
```

### Restartable or cancellable one-shot timer

- NVDA: a timer restarted on each input, or stopped when the work it reports on completes. `virtualBuffers/__init__.py:558` and 593; `braille/brailleHandler.py:719` (`_resetMessageTimer`); `audioDucking.py:123`.
- Verbatim: a due's `Ticket` inside the waiting variant; replacing it restarts it, and leaving the variant drops it, so it cannot fire late.
- Trap: a timer held apart from its state fires after the state moved on.

### Repeating poll while a state holds

- NVDA: re-runs work on a timer or at each pump while a state holds. `contentRecog/recogUi.py:228`; `_magnifier/magnifier.py:217`; `winAPI/sessionTracking.py:123` and 69.
- Verbatim: a periodic read of the application is allowed only when all three hold, with the reasons in the parity entry: NVDA polls that fact at that rate; no event or tell reports the change; and a state that ends it bounds the poll, a repeating due in a record's variant or an outpost watch's bound. Core's own facts are never polled. Each periodic read is listed in the performance ledger with its calls per second (Claude, 2026-12-03, the rule the audits lacked). The magnifier's caret follows existing tells and answers; the session's lock state is a system notification arriving as a shell input.
- Trap: a polling thread keeping "the previous value" holds a second copy of a fact; a 12 ms poll into the application costs calls and wakes on the event path.

### Debounce or stabilise delay

- NVDA: batches change notifications behind a short timer, or waits for text to stop changing. `nvdaHelper/vbufBase/backend.cpp:85`; `NVDAObjects/behaviors.py:381` and 479 (`LiveText.STABILIZE_DELAY`).
- Verbatim: the process that receives the raw changes first and in order keeps the debounce: the injection helper keeps its own; Core keeps LiveText's stabilise delay as a due in the terminal's reading state, because Core orders the change signals (Claude, 2026-12-03).
- Trap: a debounce in two places doubles the delay; one in a process that sees the changes after a crossing loses their order.

### Pending value with two consumers

- NVDA: stores a value spoken either by a 250 ms timer or by the next gain focus, whichever comes first. `eventHandler.py:343` to 376 (the virtual desktop name).
- Verbatim: one value, consumed by whichever transition comes first, so it is spoken once.
- Trap: a timer and a focus handler each holding the value speak it twice or not at all.

```rust
enum DesktopName { Idle, Pending { name: String, due: Ticket } }
```

### Notify once after start

- NVDA: registers on `postNvdaStartup` and unregisters inside the handler. `screenCurtain/_screenCurtain.py:175`.
- Verbatim: a variant recording the debt; Core's start transition queues the job that pays it.
- Trap: a self-unregistering callback fires before Core can speak, or never.

### Connection retry and blocking wait for a connection

- NVDA: a thread sleeps and retries; the secure-desktop instance blocks its main thread up to a second for the connection. `_remoteClient/transport.py:705` and 738; `_remoteClient/client.py:85` to 91.
- Verbatim: `Link::Connecting { attempts, retry: Ticket }`; the start does not wait, and speech that needs the connection follows the link's transition.
- Trap: a sleeping thread holds connection state no one can see or end; a blocking wait at start delays all speech.

## Threads, foreign callbacks and cross-thread reads

### Background work with its result posted to the main thread

- NVDA: a thread does slow work and posts completion with `wx.CallAfter`, `callLater` or `queueFunction`. `updateCheck.py:377` and 428; `addonStore/network.py:118`; `virtualBuffers/__init__.py:556` and 590; `speech/manager.py:590`.
- Verbatim: a job on a worker, or a request whose `Ticket` a record's variant holds; the completion is an input stamped with the worker's generation, with one ending, and it becomes a job, which advances the record in turn, as NVDA's posted completion runs on its main thread.
- Trap: a worker writing into shared state or speaking runs outside Core's order; without a generation, a late completion is applied to its successor.

### Foreign-thread callback calling straight into an object

- NVDA: a hook or RPC callback calls an object's event method on its own thread. `winConsoleHandler.py:173`; `displayModel.py:319`; `NVDAHelper/__init__.py:442`.
- Verbatim: the callback records a fact and posts a tell in an `UnopenedElement`; the reader's reducer orders it and Core judges it in order. A callback makes no decision and keeps no record.
- Trap: a callback that judges or speaks on its own thread is a second writer.

```rust
// the reader's reducer, not the callback
fn step(&mut self, input: Input) -> Effects { /* Callback(transit) -> coalesce, then send within the window */ }
```

### Background monitor thread with an event flag and a sleep

- NVDA: a thread waits on an event, sleeps to stabilise, reads text and queues speech. `NVDAObjects/behaviors.py:468` (`LiveText._monitor`).
- Verbatim: a read the terminal monitor owns, with "told, not yet read" as its variants and the stabilise delay a due. It is one of Core's two monitors: its handler takes the change tells, the answers and the due out of turn, as NVDA's monitor thread reads as changes come, and queues only the speech job. No thread holds state. A port never adds a monitor of its own.
- Trap: the thread's last-read text is a copy of the record's; a flag with no owner is hand-written concurrency.

### Hook-thread read of main-thread state at the press

- NVDA: the keyboard hook or gesture executor reads the focus, sleep mode, say-all state or a sending flag on its thread. `inputCore.py:565` to 581; `_remoteClient/client.py:546` (set at 638); `browseMode.py:446`; `scriptHandler.py:129`.
- Verbatim: the hook names the gesture and Core resolves it in its own thread as the key arrives, `commands::resolve`, against the focus committed then, as NVDA binds against its committed focus (ADR 0003, "Keys and commands"). Core judges anything that speaks at the key's turn, against its current records. A fact is stamped at the press only where NVDA judges it at the press, as `wasInSayAll` ([ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), "Values that go stale across a wait"), which the command's `Pressed` carries. The hook's lock-free load of held-key mode stays the one listed exception.
- Trap: the hook thread reading Core's live state is a race; a hook that resolves the script itself is a second judge.

```rust
// commands.rs: say-all's state at the press, held in the command's own `Pressed`
pub enum SayAllAtPress { NotRunning, Running(SayAllMode) }   // inputCore.py 571 to 581, wasInSayAll
```

### Event-thread read of main-thread state at arrival

- NVDA: UI Automation's callback thread reads the focus, the last queued focus and pending events to drop or redirect before queueing. `UIAHandler/__init__.py:772`, 809 and 902.
- Verbatim: the rules of the job's kind, which the reducer gives it ([`job_kinds.rs`](../../crates/deterministic/verbatim-core/src/machinery/commands_and_events/job_kinds.rs)), or a stamp made at its arrival; never a copy of Core's focus in a reader.
- Trap: a listener-side copy of the focus is the readers' ancestry-cache failure the design principles cite (`books/dev/src/explanation/principles-in-code.md`).

### Map shared between two threads with no owner

- NVDA: the main thread writes a context-to-rectangle map that the drawing thread reads. `visionEnhancementProviders/NVDAHighlighter.py:520`, 570 and 187.
- Verbatim: the drawing root owns the map; Core sends it effects, and it changes the map in its own step.
- Trap: a shared map behind a lock is a second writer and a lock on the event path.

```rust
struct Overlay { rects: BTreeMap<Context, Rect> }   // changed only by the overlay root's step
```

### Job for a dedicated COM thread with a live re-check

- NVDA: queues a registration to the multithreaded apartment's thread, which re-checks that the element is still the focus. `UIAHandler/__init__.py:697` and 701 to 711.
- Verbatim: a `Register` effect of the outpost's reducer, carried out by its registration thread, which asks UI Automation for the focused element itself and registers on it only when its runtime id is the one the follow names. The follow is opened only by the commit's transition, so never for a focus Core has already replaced.
- Trap: an element the worker found may answer on the worker's thread alone, so it is named to the registration thread, never handed over.
- Example: ["Registration or monitor bound to the focus"](idioms-state.md#registration-or-monitor-bound-to-the-focus).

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

## Event acceptance, filtering and coalescing

### Callback-thread prefilter or veto hook

- NVDA: drops an event on the callback thread before queueing it, by fixed tests or by asking the app module. `UIAHandler/__init__.py:763` to 798; `appModuleHandler.py:786` and 791; `UIAHandler/__init__.py:1100`; `appModules/1password.py:12`.
- Verbatim: the listener makes only NVDA's fixed callback drops, which need no rule (`crates/deterministic/verbatim-listener-logic/src/lib.rs`); a module's veto is a `refuse` rule. The author does not choose who judges it, since the facts it names do: the listener, for a built-in rule that names only window classes, an MSAA event's ids or an element's class and automation id, as `console-notifications`; Core as the event arrives, by what the event carries; Core once it has read an MSAA focus's object; or Core at the event's turn, for a change of the focus or an ancestor, by anything else a rule can name ([the rules of extensions](../design/extension-rules.md), "When each rule is judged"). No module code runs in a reader.
- Trap: extension code called from the listener's callback puts a host call on the event path and makes the listener a judge.

### Requested events

- NVDA: an app module or overlay asks for background events of a kind from its process, removed when the process ends. `appModules/outlook.py:129`; `appModules/zoom.py:12`; `eventHandler.py:451`; `NVDAObjects/UIA/__init__.py:2737`.
- Verbatim: for a module, an `allow-any-source` rule, which Core judges as the event arrives (`machinery/commands_and_events/event_judging.rs`) and which goes with its module. The listener filters nothing by it. For a behaviour of Core's own, a request in `Requested` (`machinery/commands_and_events/acceptance.rs`), which nothing makes yet.
- Trap: a registration made as a side effect of building an object and undone by a clean-up function has two writers and leaks when the clean-up is missed.

```toml
[[event-rules]]
id = "date-picker-window-is-heard"   # appModules/outlook.py 125 to 129
[event-rules.match]
kind = "focus"
window-class = "rctrl_renwnd32"
[event-rules.action]
event = "allow-any-source"
```

### Pump flush with a newest-first focus run

- NVDA: each pump flushes the limiter and runs focus candidates newest first. `IAccessibleHandler/__init__.py:1019`; `IAccessibleHandler/orderedWinEventLimiter.py:82`.
- Verbatim: `Queue` placement with its caps and the menu slot; each focus is a job of its own, grouped in rounds ([Core's pump, drain and waits](../../books/dev/src/explanation/design/pump.md), "The pump").
- Trap: limiting in the listener by its own cycle and again in Core gives two coalescers with different windows.

### Coalesce to the newest and act at the next cycle

- NVDA: a mouse hook records the newest position; the pump acts on it once. `mouseHandler.py:109` and 277.
- Verbatim: a kind of its own, not built yet, so that the newest replaces a queued one past the current round. Two can be queued at once, so at its turn the job reads the newest queued position.
- Trap: a shared "latest position" written by the hook and read by Core is a flag with no owner.

### Latest-wins slot with acknowledgement

- NVDA: queues braille writes in one slot under a lock, written by an APC with a waitable timer for the display's acknowledgement. `braille/brailleHandler.py:599` and 1092.
- Verbatim: the reducer host's reducer.
- Trap: a lock and an APC across processes is hand-written concurrency.

### In-process callback that filters and extracts at the event

- NVDA: a helper inside the application filters live-region events and extracts text that exists only then. `nvdaHelper/remote/ia2LiveRegions.cpp:109`.
- Verbatim: the injection helper applies Core-sent filters on the event's own facts, extracts what exists only then, stamps live window facts and tells; Core judges everything else.
- Trap: a helper that also judges against the focus holds a copy of Core's state inside the application.
