# verbatim-model-old

The old product's share of the model: the modules of
[verbatim-model](verbatim-model.md) that only the old crates in `old/` and
the shared crates' old paths use, kept apart so that `verbatim-model`
holds the vocabulary the rewrite speaks. It re-exports `verbatim-model`
whole, and the old crates name it as `verbatim-model` through a renamed
dependency (`verbatim-model = { package = "verbatim-model-old", ... }`),
so their `verbatim_model::` paths are unchanged. The shared crates whose
old paths use it (`verbatim-ia2`, `verbatim-uia-rops`, `verbatim-process`,
`verbatim-win32`, `verbatim-input-windows`, `verbatim-e2e` and the xtask)
name it as `verbatim_model_old` in those paths, and mockapp, which drives
the old crates, renames it as they do. It is in the vocabulary tier and is
deleted with the old crates (Dickson, 2026-12-12). Its API is in its
rustdoc (`cargo doc -p verbatim-model-old --no-deps --open`).

## The reducer's contract

- `Input` and `Effect`: the reducer's contract. `Input::trace_id` is the
  trace an input carries, for those that carry one: the trace the shell
  executes the input's effects under.
  - Inputs are `Queue` (an input to Core's event queue, ADR 0003, a `QueueInput`
    below, with the trace it runs under; every key and command arrives
    this way, as a press), `ToggleKeyPressed` (a lock key reached the
    operating system, its arrival stamped at its press), timer ticks, the speech inputs under "The text protocol",
    `Settings` and `Reported` (the reader settings, and the details the
    active theme reports, from which Core chooses each read's details),
    and what the
    shell's threads learn, since only the reducer speaks: `Started`,
    `Exiting { replaced }`, `ErrorLogged`, `LockKeyToggled` (a `LockKey`
    and its state), `ClockRead` (with the gesture's key number),
    `ClipboardCopied`, `ShellItemGone`,
    `ShellItemUnclickable`, `PreviewSpeech` and `PreviewEarcon`.
  - Effects are `Speak` (an utterance and the number of the key that
    caused it: an event-queue entry's fence, or the number the time's
    read and a terminal's output handed on carry); `StopSpeech`; `Queue` (what Core's event
    queue asks of the shell, a `QueueEffect` below); `DropExpiredSpeech` (carrying a `FocusNow`); `PlayEarcon`;
    `CopyToClipboard` (routed through the shell's clipboard helper, its
    result back as `Input::ClipboardCopied`); `KeepDisplayOn` (while
    say-all reads); `SettingsChanged` (a toggle key changed a reader
    setting, which the shell saves); `ForKey` (an effect on behalf of
    another key's trace); `ReadClock { repeat, key }` (read the time and
    date into `Input::ClockRead`, with the gesture's key number); `Show(GuiRequest)` (the menu, or the list of
    a `ShellItemKind`'s items); and `Observed` (an event Core took, with
    its trace, process, backend and window facts, for the control plane's
    event stream). A lock key's read and the terminal's quiet-period timer
    are not effects: the shell reads their due times from Core's state
    after each step.
- `Input::UtteranceCancelled { marks }`,
  `Input::UtteranceFailed { marks }`: what the speech pipeline reports of
  the marks the reducer placed.
- `Input::Settings(ReaderSettings)` and
  `Input::Reported(ReportedDetails)`: at startup and whenever they
  change.
- `Input::TerminalTimer { trace_id, at_ms }`: the focused terminal's
  quiet-period timer came due, at the due time Core's state gave.
- Every input reaches the reducer as an `Arrival { at_us, input }`,
  stamped on the run's shared clock where it was made: the one time Core
  takes for its handling.
- The shell sends the speech side's reports and its timers as queue
  inputs (`Input::Queue`), handled at once by Core:
  `QueueInput::SpeechCut { key }` (the press of key `key`, a modifier
  included, cut speech off),
  `QueueInput::UtteranceCancelled` and `QueueInput::UtteranceFailed`,
  `QueueInput::Due` (the time Core last asked to be woken at came, with
  the window Windows names in front, `LiveFront`, while a check after a
  menu, popup or switcher end waits),
  `QueueInput::TerminalDue { at_ms }` for `TerminalTimer`, and
  `QueueInput::LockKeyRead { key, on }` for `LockKeyToggled`; a mark
  reached is `QueueInput::MarkReached`, which joins the event queue.

### Effects for the shell

- `Effect::Queue(QueueEffect)`: a text request sent to the node's
  outpost (`Send`) or cancelled (`Cancel`), a held key's stroke sent
  (`SendStrokes`), and the wake Core asks for (`WakeAt`).
- `Effect::ForKey(trace_id, effect)`: an effect executed on another key's
  trace.
- `Effect::KeepDisplayOn(bool)`: keep the display on while say-all reads;
  every true is followed by a false.
- `Effect::SettingsChanged(ReaderSettings)`: a toggle key changed a
  setting; save it.

## Tells, requests and batches

The types of [ADR 0003](../adr/0003-readers-tell-core-asks.md), "Readers
tell, Core asks", as the old product carries them.

- `tell`: `Event`, the one tell for both readers: its kind, process,
  raising thread, callback time, object (`EventObject`, a kept element's
  `ElementToken` with its runtime id, the runtime id alone of an element
  its reader keeps nothing for, a followed element Core names back by its
  committed node or a progress bar, or MSAA ids), cached properties, a
  kind's `Payload` (a property's new value, a notification, a desktop
  switch, or a progress bar's percentage and place), the window it is judged by (`TellWindow`, found with
  its `AcceptanceFacts`, none, or failed; the facts mark Verbatim's
  hidden frame and a window it owns through its owner chain, and
  `AcceptanceFacts::in_foreground` is the one test of their relation to
  the foreground) and what the
  listener's check thread found at delivery (`Checked`).
- `batch`: the request list, closed (ADR 0003, "A new command adds no
  kind of request"). A `Batch` is at most sixteen `Step`s, each an `Op`
  of twenty-one (`OpKind`) with an optional `Condition`: a `Test` of one
  earlier step (`Check::Matched` of a `Test` operation, `Check::Found`),
  or of two points of the step's own text (`Test::NotAfter`, whether one
  lies at or before the other, which only an outpost runs; Dickson,
  2026-11-26), either one negated or not
  (`Condition::gate` gives the condition table: a skipped step skips its
  dependants, a refused, missing or failed one makes the test false; for
  two points it answers `Gate::Compare` once the steps they name are
  done, and the executor that makes the calls compares them, a failed
  comparison false and an anchor no longer held the step's own outcome;
  `Step::gate` adds that every step it takes a result from,
  `Step::references`, is done, the one gate each reader runs. Both are
  `Step::judge` over `[StepOutcome]`: the rule is written once there,
  over any `Outcomes`, a view that says of each step named whether it is
  done, skipped, unrun (refused, missing or failed) or, under the
  executor's own name, `Known::Pending`, run with the step in one remote
  program. It answers a `Gate` for what is decided and a `Pending` for
  what the program is left to test where the step runs; a view of
  outcomes alone has `Infallible` for its pending name, so nothing is
  left. `Subject::earlier_nodes` gives the nodes an earlier result names, by
  `Done::nodes`),
  its `Placement` in the reader's order and a `spare` node and anchor
  held while it is out. An operation names its object by a `Subject`: a
  node, a listener's `Kept` element with its `keep` mark, an `Msaa`
  object with its `Redirect` (`No`, or the event's `ListChild` to a list's
  focused child), a `Route`, a `Window` by
  `WindowOf` with its backend and `visible`, the application's `Focus`
  (UI Automation's focused element),
  or an earlier step's `Result` or `Item` by `Place`; a text operation
  starts at a `Point`, one Core names or `Point::Of` an earlier caret or
  chunk start. Each step answers a `StepOutcome`: `Done` with its kind's
  result (`Done`: today's `NodeRead`, `FocusRead` and `SentenceMoved`
  among them, and `Tested`, `Ancestry`, `Descended`, `CaretAt`, `Chunks`,
  `RangeText`, `SelectionCompared`, `Selected`, `Located`, `Waited`).
  An `Ancestors` walk may include its subject first, and carries Core's
  standing `Verdict`s, each a window's API, which a typed walk does not
  hold; a `Descendants` walk's `Walk.windows` is `Windows::Raw`, reading
  child windows as the tree gives them (the tree dump), or
  `Windows::Cross` with the verdicts, reading each in its own API as
  NVDA's children are (the dialog's text), and its `Descended` answer
  carries the probes it made crossing: `Prepared::with_verdicts` gives
  them to every walk of a request that may cross a window as Core sends
  it (and `Prepared::parsed` turns a request's answer
  further, finding a rule of its own broken as `Malformed`, as the tree
  dump's one root is); its `Ancestry` ends at a
  `WalkEnd`, `Msaa(window)` among them where the listener stops for the
  program's outpost to complete it, and returns the `Probe`s it made of
  windows no verdict or class decided. `plan::completion` is that
  completion with the program's focus, `plan::of_msaa_event` the read of
  an MSAA focus's object alone and `plan::of_plain` that of a plain
  window, neither walking),
  `Refused` (`StepRefusal`), `NotThere` (`Missing`), `Failed` or
  `Skipped`. `parse` turns a batch as it arrives into a `Parsed` one for
  a `ReaderKind`, or refuses it whole with a `Malformed` reason: more than
  `MAX_STEPS` steps, a reference not to an earlier step or to one of the
  wrong kind, a `Bound` broken (depth, node cap, limit, count, poll, wait),
  a caret wait not first, a matcher value of another type, two `keep`
  marks on one element, an operation the reader does not run (the
  listener reads only `LISTENER_MSAA_SET` of an MSAA object, and runs
  its other operations only on kept elements), a subject
  the operation does not take, or an anchor on a subject that is no node.
  `Batch::visit_nodes` and `visit_outcomes` are the one walk each over the
  node ids (and the outcomes' anchors) Core stamps and an outpost keeps;
  `Batch::anchors` lists each text step's node with the anchors it names,
  the spare's last; `Batch::reads_focus_first` is the shell's test for the
  answer in front.
- `matcher`: `Matcher`, a test on one node's properties (a value, absent,
  any of a list, a state, `All`, `Any`, `Not`), and its one evaluator,
  `Matcher::evaluate`, which reads through a callback lazily in the
  matcher's order, each property once, stopping at the first value that
  decides. The property table holds the five a batch's reads add:
  `FocusedWithin`, `MsaaAddress` (`PropertyValue::MsaaAddress`, a
  `HeldIds`), `WindowShown`, `IsContent` and `UiaProvider`
  (`PropertyValue::Probe`), the probe of the object's window for a usable
  UI Automation provider, with its start, read alone.
- `request`: the shared request list's envelope. `Ask` is a request as
  Core sends it, numbered (`RequestNumber`) and naming its window,
  asking a `Question`, which is a `Batch`, answered `Reply::Steps`, one
  outcome per step, and refused `Refusal::Malformed` when it does not
  parse. The
  focus reads are batches: a `FocusRead` of an MSAA candidate, the
  application's focus or a `Route`, the outpost's own copy of an element
  the listener read, which carries the route's steps, where its walk
  ended and what the listener read of each element (`Route::read`).
  Each answers a `FocusRead`, which carries what Core keeps with the
  committed focus and its `FocusCaret`: no text, text not read, or the
  caret read (`FocusCaretRead`), its line with the formatting the
  read's `details` name, and the selection baseline the outpost minted
  from it, which a focus read becomes silently. Each `Ask` carries its
  window's `WindowVerdict`, "probe first" when Core has none in force,
  and each `Answer` the `Probe`s the request made. A probe's answer
  stands for `PROBE_LIFE_US` (half a second) from its start
  (`probe_stands`), the one rule Core's backend cache and the
  listener's probe record judge by. `Answer` carries one
  of the five outcomes (`Outcome`: a `Reply`, `Refused` with a
  `Refusal`, not there, not responding, or the reader ended), a
  diagnostic detail, and when the reader's worker began and ended the
  request (`began_us`, `ended_us`, both 0 when no worker ran it). `Cancel` carries a `CancelReason`: foreground, hung,
  due time or withdrawn; only the first abandons a running call.
- The event queue's inputs and effects (`QueueInput`, `QueueEffect`). A
  key or command arrives as a `Press`, its action chosen at the press
  (`PressAction`: a command, a script, a caret key, text typed, a
  clearing key, an editing chord or a control character); a
  caret key's `PressAction::CaretKey` carries the `HeldStroke` the hook
  held, if it held one, and the `CaretBinding` it was bound to: the
  committed focus's node, window, role and `TextProvider`;
  `PressAction::Control` is a control character a key typed, after the
  key's other actions. A transition
  the hook deferred arrives as `QueueInput::Deferred`; Core names what to
  send in `QueueEffect::SendStrokes` (each a `SentTransition`) and, at
  `QueueInput::Exit`, the keys to release in `QueueEffect::ReleaseAtExit`.
  A window that came to the foreground arrives once, as
  `QueueInput::Foreground`, a `ForegroundReport`: the window attention
  and the foreground test judge, the ghost window in front when one
  stands in for that hung window (the keyboard hook's window), its root
  owner, process, thread and class, whether it is a console host window,
  and its process's and Verbatim's integrity levels.
  The session's lock state arrives as `QueueInput::Lock`, a
  `SessionLock`: unlocked, locked or unknown. The supervisor's owner
  thread reports its process facts for Core's outpost generation record
  as `QueueInput::Process`, a `ProcessFact`, and carries out
  `QueueEffect::StartOutpost` and `QueueEffect::EndOutpost`;
  `QueueEffect::StaleFrame` logs a frame of an instance that is not its
  reader's current one. A listener's window destroyed arrives as
  `QueueInput::WindowDestroyed { from, window, process }`, its process
  `None` when the listener could not open the raising thread, and Core
  passes it on in `QueueEffect::WindowDestroyed` to the outpost of that
  process when one is ready. A reader's report of a hung window arrives
  as `QueueInput::WindowHung { from, hung }`, admitted only from the
  reader's current instance.
- `tell::Hung` is that report: the hung window's `WindowFacet`, its
  top-level window's and its root owner's, and when the reader observed
  the event it found the window hung at. `hung::Marks` is the pure
  reducer both readers keep of the threads they have reported hung (ADR
  0003, "A frozen window"): `step` takes an event's window as read, a
  `hung::WindowState` (`Responsive { thread }`, thread 0 for no window,
  or `Hung(Hung)`), and returns the report to send when the thread was
  not marked, marking it, while a responsive window's thread is
  unmarked; `foreground` clears every mark. So a stall of one thread is
  reported once, however many of its windows' events arrive.
  The `stroke` module holds `Stroke`, `HeldStroke` with its `Modifier`s,
  and `SentTransition`.

## The wire protocol

`protocol` holds the messages between verbatim.exe and its children, the
focus listener and the outposts, and the types they carry
(`books/dev/src/explanation/design/ownership.md`). They are pure data; the framing
that carries them on the pipes is
[verbatim-process](verbatim-process.md)'s.

- One enum per direction and role, so a receiver cannot be sent what it
  does not take: a frame of another direction fails to decode, and its
  child is ended as failed.
  - `CoreToOutpost`: `Ping`, `NodesHeld` (the nodes, text anchors and
    caret tells' tokens Core holds, and the position acknowledged), `IdleQuery`, `Shutdown`,
    `Assign`, `Request` (an `Ask` of the shared list, its node ids
    stamped with the outpost generation, which the outpost clears with
    `Ask::unstamp`), `Cancel` (a request's `Cancel` with its reason) and
    `WindowDestroyed` (a window of the outpost's application destroyed:
    the outpost answers "not there" the queued reads whose MSAA ids name
    it and the watches waiting on it, and forgets its MSAA nodes, text
    facts and classic-read mark before any later work).
  - `CoreToListener`: `ApplicationExited` (answered by `ExitHandled`),
    `Ping`, `IdleQuery`, `Shutdown`, `Request`, `Cancel` and
    `ElementsHeld { generation, tokens, acknowledged }`, the told elements
    Core holds, with the position of the last message carrying tokens it
    handled; a batch names a kept element by the subject
    `Subject::Kept { listener, token, keep }`, the listener's generation
    beside its token, since each listener mints its tokens from 1.
  - `OutpostToCore`: `Ready`, `Pong` (with `parked_count`, the abandoned
    workers not yet returned), `Fault`, `TargetExited`, `SpareReady`, `IdleAnswer`, `Tell` (a tell its
    `Follow` registration or a console host's hook delivered, with the
    value it carried) and `Answer` (one per `Request`; its node ids are
    stamped by `Answer::assign_outpost`, named by `Answer::named`, and it
    counts toward `NodesHeld`'s positions when it carries a result) and
    `Hung` (a window of its application read hung as one of its events
    arrived, sent before that event's tell).
  - `ListenerToCore`: `Ready`, `ExitHandled`, `Foreground`,
    `Tell` (a tell, `tell::Event`, which the supervisor hands to Core),
    `Destroyed { window, process, at_us }` (a window destroyed, with the
    raising thread's process or none, which the supervisor hands to Core
    too), `Hung` (a window whose event it dropped as hung, handed to Core
    likewise), `Answer`, `Pong`, `Fault` and `IdleAnswer`.
- The module denies wildcard matches over its enums, and `samples` gives
  one sample of each `OutpostToCore` variant, from a chain whose matches
  name every variant, for the tests that must cover each.
- `ListenerToCore::carried_token` names the kept element's token a
  listener tell carries (`carries_tokens`), and the listener and
  verbatim.exe count the positions `ElementsHeld` acknowledges with this
  one function.
- `OutpostToCore::carries_nodes` says which messages carry what the
  outpost keeps for Core, an answer with a result and a tell naming an
  element by its token, and the outpost and verbatim.exe count
  the positions `NodesHeld` acknowledges with this one function.
  `assign_outpost` stamps the arriving generation on every node id, and
  `named` lists the node ids and text anchors a message names (`Named`),
  which an outpost records as carried by it; `written` stamps the write.
  `Urgent` is what an outpost sends ahead of its queue (`Pong`, `Ready`,
  `TargetExited`, `SpareReady`), none of which carries a node.
- `Front`, `GhostFront` and `DesktopFront`: what the shell read in front
  when it answered a read of an application's current focus unsent, as
  `QueueInput::InFront { number, front }`, its window hung or, for the
  check after a menu, popup or switcher end, no window in front: the
  desktop window with its owner; a ghost window with its text, the hung
  window it stands for with that window's application and thread, and
  its disabled style; a hung window with no ghost; a responsive one; or
  one gone. Every other request the shell refuses as hung is
  `QueueInput::RefusedHung`.
- `EventTiming` records each point of an event's way through the
  listener and the outpost, in microseconds; `hop_us` is the time between
  two stamps.

The completion's types live here too: `UiaSnapshotFact`, what a reader
read of an element, and `DumpedTree`.

## A terminal's asks

- `TerminalScope`: which read of a terminal the old Core owes its
  reading rules, taken with the next read it sends: `Fresh`, a `Count`
  read from the start a lost read named, or a first read again
  (`HistoryBlock`) counted up from the document's end.
- `TerminalMatch`: a row a terminal's command search found, in rows
  above where the next read starts, with the text read from it.
