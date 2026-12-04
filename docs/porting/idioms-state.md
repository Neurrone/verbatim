# Idioms: state, caches, lifecycles and reads

Part of [the porting guide](readme.md). 34 of NVDA's recurring patterns, each as NVDA's shape with its pinned citation, Verbatim's one expression with a sketch, and the trap a literal translation falls into. Where the area audits proposed two expressions, the one chosen is marked "(Claude, 2026-12-03)" with its reason. The records named are [the state plan](state.md)'s; the sketch conventions are in [the guide's index](readme.md#sketch-conventions).

## Caches and memos

### Property memoised on the object

- NVDA: caches a property for one core cycle (`AutoPropertyObject`, cleared by the pump) or for the object's life by assignment. `api.py:394`; `NVDAObjects/IAccessible/__init__.py:2399` to 2403; `NVDAObjects/window/winword.py:1707` to 1723; `NVDAObjects/UIA/__init__.py:1148`; `UIAHandler/__init__.py:1459` and 1488; `browseMode.py:2445`; `NVDAObjects/behaviors.py:198`; `eventHandler.py:204`; `NVDAObjects/__init__.py:1134`.
- Verbatim: read it again in the job's batch, whose per-read type holds what that batch asked. A value used beyond one job lives in the record of the owner it describes, usually the committed focus's `FocusKind`. A memo on the outpost's element only where it saves calls, cannot change speech and a measurement shows a missed budget, marked `PERF(port)` and as a guess (Claude, 2026-12-03: whether the memo can change speech decides).
- Trap: a memo on a reader's element that changes speech is a copy Core cannot see expire; a memo in Core keyed by an object's identity outlives the object.

```rust
/// NVDAObjects/__init__.py 1134: the protected latch lives with the focus it describes
struct EditFacts { selection: Selection, ime: Ime, protection: Protection }
```

### Time-bounded cache

- NVDA: caches a value for a fixed time. `NVDAObjects/IAccessible/sysListView32.py:405` (0.25 s); `UIAHandler/__init__.py:1368` (0.5 s, `isUIAWindow`); `NVDAObjects/__init__.py:1450` (`_basicText`, 0.5 s).
- Verbatim: read live at the decision. A cache becomes a record value with a `Due` only after a measurement shows a budget missed without it, marked `PERF(port)` until then (Claude, 2026-12-03: a cache is a second representation, paid for only with a measurement). The exception is `isUIAWindow`, whose verdicts are kept as [the design](../design/rewrite/design.md#the-listener) says.
- Trap: a cache in the listener and another in Core give two answers for one window at one moment.

```rust
// PERF(port): NVDAObjects/__init__.py 1450 caches _basicText for 0.5 s; read live until a measurement says otherwise
```

### Weak table of live objects reused by event address

- NVDA: a weak dictionary maps an event's window, object and child ids to a live object. `IAccessibleHandler/__init__.py:73` and 586.
- Verbatim: the outpost's elements keyed by node, with the MSAA creation-identity check; held views decide each element's life, not a garbage collector.
- Trap: lifetime by garbage collection across processes cannot be known, and the release runs on whatever thread drops the last reference.

```rust
enum Element { Live { node: NodeId, runtime_id: RuntimeId, window: WindowHandle, route: Route, backing: Backing, sent: Sent, text: Text }, Lost { node: NodeId } }
```

### Fallback recorded by mutating an attribute

- NVDA: after a failure, swaps the object's text class or caches an API level on the instance. `NVDAObjects/window/edit.py:1095` to 1100; `NVDAObjects/UIA/winConsoleUIA.py:371`.
- Verbatim: a probe verdict in the `Application`'s backends, one value per window, dying with its owner.
- Trap: a verdict kept in the outpost and in Core diverges after either restarts.

```rust
enum Backend { Probed { by: Api, at: Instant }, ProbeFailed { at: Instant, error: ProbeError } }
```

## Global, module and class state

### Module or class-level mutable state

- NVDA: keeps state in a module global, a class attribute shared by instances, or an app module's attributes. `NVDAObjects/behaviors.py:42`, 553 and 786; `NVDAObjects/window/edit.py:1069`; `winConsoleHandler.py:28`; `speech/speech.py:85`; `NVDAHelper/__init__.py:69`; `appModules/totalcmd.py:13`; `appModules/winamp.py:47`; `appModules/vipmud.py:30`; `appModules/calculator.py:46`; `appModules/soffice.py:455`; `appModules/outlook.py:375`; `appModules/explorer.py:78`.
- Verbatim: no statics. A field of the record that owns the fact (`Versions`, `Features`, `Application`, the last where NVDA's slot is process-wide in effect). In an extension, the instance's memory, one per process, which loses sharing across an application's processes: a difference the parity ledger states.
- Trap: a static in a process that serves several applications or generations shares state across owners.

```rust
/// speech/speech.py 85, curWordChars
enum TypedWord { Empty, Word(NonEmptyString) }
```

### Global map keyed by an owner, or state per application

- NVDA: a global dictionary keyed by a window, process or virtual machine id, never pruned, or state on the app module. `IAccessibleHandler/internalWinEventHandler.py:273`; `JABHandler.py:546`; `browseMode.py:1839`; `globalCommands.py:283` (sleep mode on the app module).
- Verbatim: a field of the owner's record (`ListenedApp`, `Application`, the outpost's root), dropped with the owner.
- Trap: a global map outlives its owner, and its stale key matches a reused id.

```rust
struct Application { sleep: Sleep, /* .. */ }   // sleep mode, a field of the application
```

### Global written by one module and read by another

- NVDA: the GUI writes a global (a three-state sentinel, the settings dialog's profile and window) that an app module reads. `gui/__init__.py:768`; `gui/settingsDialogs.py:6662` and 6714.
- Verbatim: the GUI tells Core the fact as an input, and Core's record owns it as one enum.
- Trap: the GUI and Core each holding the fact are two writers.

```rust
enum Gui { Running { menu: Up, settings: Open, shell_list: ShellList, boxes: Vec<BoxId> }, ShuttingDown }
```

### Process-wide mode flag or guard repeated at every site

- NVDA: reads `globalVars.appArgs.secure` or checks `objectBelowLockScreenAndWindowsIsLocked` at each use, about 30 and 60 sites. `utils/security.py:155`; `addonHandler/packaging.py:49`.
- Verbatim: the instance's mode is parsed once at start into a type that decides which roots, commands and menu entries exist, held by an allowlist test; the lock-screen guard is one filter at Core's send and arrival boundary, with a simulator invariant.
- Trap: a flag read in every process is a copy per process, and a guard missed at one of sixty sites leaks content.

```rust
enum Instance { Normal, SecureDesktop }   // parsed once; decides what exists
```

### Library with process-global state

- NVDA: MathCAT's document and preferences, saved and restored around a call; liblouis's tables. `mathPres/MathCAT/MathCAT.py:267` to 269 and 285.
- Verbatim: one record holds the one instance, and no other code calls it.
- Trap: two callers on different threads interleave set-preference and render.

```rust
enum Maths { Inactive, Interacting { source: Source, document: MathDocument } }
```

### Process identity read lazily

- NVDA: reads the product version, the host application or the platform version when first needed and gates behaviour on it. `appModules/excel.py:112`; `appModules/msedgewebview2.py:12`; `appModules/javaw.py:35`; `UIAHandler/__init__.py:298`; `NVDAObjects/UIA/wordDocument.py:912`.
- Verbatim: the listener resolves the identity once per process and sends `Process { process, identity }` before the first item naming it; Core's rules and matchers read it, and a recording keeps it in its header.
- Trap: each process resolving the identity itself can reach different answers during an update.

```rust
struct Application { identity: Identity, serving: Serving<()>, /* .. */ }   // created with its identity
```

## State encoding

### Several flags or sets forming one lifecycle

- NVDA: keeps one lifecycle as several flags, optional fields, sets, or a count beside a list. `addonHandler/__init__.py:115`; `gui/message.py:31` to 32 and 402; `globalCommands.py:4959` to 4960; `api.py:235` and 294; `browseMode.py:771` to 795.
- Verbatim: one enum per owner whose variants carry what is valid in them; counts computed from the one list; a value derived from another is an accessor.
- Trap: flags updated one at a time pass through combinations that never existed.

```rust
/// browseMode.py 771 to 795: passThrough and disableAutoPassThrough as one value
enum Mode { Browse, Focus(Why) }
enum Why { Auto, Sticky }
```

### Ad hoc encodings of several outcomes

- NVDA: a tri-state `bool | None`, a tuple of a flag and an optional value, sentinels and error defaults. `editableText.py:63` and 83; `NVDAObjects/UIA/__init__.py:1155`; `UIAHandler/customAnnotations.py:54` (an id of 0 before Windows 11).
- Verbatim: an enum with named variants, each carrying only what is valid; a read is parsed at the boundary into given, absent and not supported.
- Trap: a sentinel sent across a process boundary is read as a valid value.

```rust
/// editableText.py 63, _supportsSentenceNavigation: True, False or None
enum SentenceNavigation { Supported, Unsupported, Unknown }
```

### Ids registered by GUID at run time

- NVDA: registers custom properties and annotation types by GUID and caches the id. `UIAHandler/customProps.py:63`.
- Verbatim: table entries by GUID, resolved by each reader at its start; an unresolved entry is its own variant.
- Trap: an id resolved in one process and used in another is wrong where the ids differ.

```rust
enum CustomProperty { Resolved(PropertyId), Unavailable(RegisterError) }
```

### Worker kept alive by references in queued work

- NVDA: say-all's reader lives only while queued callbacks reference it; the handler holds a weak reference. `speech/sayAll.py:75`, 106 and 140.
- Verbatim: a record with explicit variants; its end is a transition, never a collection.
- Trap: an end that depends on references dropping in another process arrives at an unknown time, or never.

```rust
enum SayAll { Never, Idle(LastRun), Running { mode: Mode, node: Named<NodeId>, reader: HeldRange, caret: Follows, trigger: Trigger, held: Held, spoken: BTreeMap<UtteranceId, Units> }, Finishing { last_run: LastRun, node: Named<NodeId>, spoken: BTreeMap<UtteranceId, Units> } }
```

### Reference count with a lock and an event wait

- NVDA: counts ducking holders under a lock and waits on events. `audioDucking.py:64`, 115 and 141.
- Verbatim: one state value in the audio root naming its holders; delays as `Due`s; no blocked thread.
- Trap: a count across processes loses a decrement when a holder ends without releasing.

```rust
enum Ducking { Off, Ducking, Ducked, Releasing { due: Due } }
```

### Speech priority queues and priority chosen by event data

- NVDA: queues per priority with preempt and resume; the priority chosen from a notification's processing or a live region's politeness. `speech/manager.py:115`; `NVDAObjects/UIA/__init__.py:2544`; `NVDAObjects/__init__.py:1244`.
- Verbatim: the speech process's one `Output` value with `preempted` resume points; the job chooses the `Say`'s priority from a parsed enum.
- Trap: Core tracking which priority is preempted copies the speech process's state.

```rust
enum Output { Silent, Speaking { current: Current, preempted: BTreeMap<Priority, Resume> }, /* .. */ }
```

## Lifecycles bound to an owner

### Registration or monitor bound to the focus

- NVDA: starts a registration or monitor on gain focus and stops it on lose focus, often with a side list of registered objects. `appModules/mirc.py:15`; `NVDAObjects/UIA/__init__.py:1623`; `UIAHandler/__init__.py:697`; `displayModel.py:199` and 296; `winConsoleHandler.py:83`.
- Verbatim: a `Follow` standing request whose `Call` sits in the committed focus's record, asked by the commit's transition, which replaces the old value and so drops the old `Call`, whose `Cancel` goes in the same step ([the design](../design/rewrite/design.md#what-each-ask-means), Dickson, 2026-12-04); the registration's state lives only in the outpost's `Request::Following`. A module never holds a follow.
- Trap: add and remove calls paired by hand in two processes leave a registration behind when a lose focus is missed.

```rust
cx.apply(|core| {
    let follow = core.call(outpost, step::Follow::of(target), RecordKey::Focus, Ends::Never);
    core.versions.commit(focus, follow)   // the old committed value, and its follow's Call, dropped here
}).await;
```

### Liveness polled at every focus

- NVDA: checks tree interceptors' and objects' liveness by COM calls at each focus. `api.py:155`; `virtualBuffers/gecko_ia2.py:316`.
- Verbatim: the owner's record ends by tells (destroy, defunct, the peer's end, the process's exit); a check that must poll rides as a `Test` step in the focus walk's batch.
- Trap: a liveness poll from Core is a call per focus on the event path.

```rust
let mut p = Plan::new();
let (line, live) = (p.add(step::Ancestors { .. }), p.add(step::Test { .. }));
cx.ask(Stage::Walk /* aborted by Focus */, outpost, p).await;
```

### Liveness override

- NVDA: marks a process alive for ever when it cannot wait on its handle. `appModules/csrss.py:17`; `appModuleHandler.py:629`.
- Verbatim: the listener's `Unwaitable { created }` target, ended by its identity; an addition the extensions phase decides.
- Trap: an owner that never ends keeps its records for ever.

```rust
enum Target { Waitable(ProcessHandle), Unwaitable { created: Instant } }
```

### Object reference held across events

- NVDA: keeps an object (the focus at a popup, a status bar, a navigation origin) and reads it later. `gui/__init__.py:154` and 184 (`prevFocus`); `appModules/code.py:84`; `appModules/eclipse.py:143`; `globalCommands.py:2880` (`_annotationNav`).
- Verbatim: a record holds a `Named<NodeId>`, kept by the held view, only when a later read needs the object itself; otherwise it keeps a runtime identity, which the held view does not keep, and a later read of a gone object answers "not there" (Claude, 2026-12-03: whether a later read needs the object decides).
- Trap: a copy of the object's values taken once and read later is stale; a handle held outside every record leaks the element.

```rust
enum Menus { None, Noted { prev_focus: RuntimeId }, FakeFocusDue { due: Due } }
```

### Changes applied at restart

- NVDA: records add-on changes as pending and completes them at the next start. `addonHandler/__init__.py:391`.
- Verbatim: applied at once through the `Extension` record's transitions, a call in flight finished or cancelled on its one ending.
- Trap: pending state persisted outside the record is a second owner of the instance's state.

```rust
enum Reload { None, HaveRules(Rules), HaveCode(Code) }
```

## One-shot expectations and multi-press

### Expectation set by an action and consumed by the next event

- NVDA: sets a flag or saved value before an action and reads it in the next event's handler. `browseMode.py:761`, 2060 and 2182; `NVDAObjects/IAccessible/winword.py:53`; `NVDAObjects/behaviors.py:352`, 774 and 786 (`_savedColumnNumber`).
- Verbatim: one `Expecting` variant in the owner's record, set by the transition that acts, consumed by the matching event's job, and ended by any other commit or a `Due`. Where a second step must follow in another record, the first returns an obligation token. Never a separate intent record (Claude, 2026-12-03: the expectation is a state of its owner).
- Trap: a flag set in one process and consumed in another has no single owner; without an ending it survives to an unrelated event.

```rust
enum Expecting { Nothing, TableMove { from: Cell, due: Due } }
```

### Multi-press command

- NVDA: counts repeats of a script by time and acts differently on a second press. `scriptHandler.py:302`; `globalCommands.py:4959` to 4960; `NVDAObjects/UIA/wordDocument.py:1163`.
- Verbatim: the `Tally`, applied at the command job's start, as NVDA counts at execution (`scriptHandler.py:292`); the hook judges only whether a press waits for a binding with more presses (Claude, 2026-12-03: one count, at NVDA's point).
- Trap: counting in the hook and again in Core gives two counts that disagree after a dropped key.

```rust
/// globalCommands.py 3210 to 3230, script_title
let count = cx.apply(|core| { let now = core.now(); core.tally.script_started(Script::Title, now) }).await;
```

## Modes, profiles, settings and gating

### Enter and exit pairs for profiles

- NVDA: enters and exits profile triggers by hand, with a suspended list; say-all exits its trigger in its final callback. `config/__init__.py:514`, 822 and 883; `speech/sayAll.py:246` and 394 to 415.
- Verbatim: the active stack is derived from the records that decide it (the settings, the committed application, say-all's run, the manual choice) and sent to the speech process by the transitions that change them, in order with speech; nothing is paired (Claude, 2026-12-03).
- Trap: an exit missed on an error leaves a profile active; a switch in Core while old speech plays changes its voice.

```rust
fn active_profiles(settings: &Settings, app: &Identity, say_all: &SayAll, manual: &Manual) -> ProfileStack { /* derived, never stored */ }
```

### Refuse a command while a mode holds

- NVDA: blocks scripts while a modal dialog is open, and allows only safe scripts on the lock screen. `scriptHandler.py:101` to 108.
- Verbatim: data on the command table, judged by one function in Core; the hook's view carries what the hook needs to pass the key.
- Trap: a check in each script repeats the guard at every site.

```rust
fn may_run(command: &Command, core: &Core) -> bool { /* the lock screen and modal rules, once */ }
```

### Toggle a setting and say it

- NVDA: flips a boolean setting and speaks the new state. `globalCommands.py:147`.
- Verbatim: a `Settings` transition and a phrase; other processes get the value in their requests or by the next publication.
- Trap: a process that keeps its own copy and toggles it locally disagrees with Core.

```rust
cx.apply(|core| {
    let on = core.settings.toggle(Setting::ReportLinkType);
    core.say(if on { msg!("link-type-on", "Report link type on") } else { msg!("link-type-off", "Report link type off") })
}).await;
```

### Setting-gated behaviour

- NVDA: an app module branches on a configuration value. `appModules/excel.py:134`; `appModules/winword.py:63`.
- Verbatim: in Core, the job reads the `Settings` record at its turn. In an extension, the settings it declared in `reads-settings` arrive in the context, and a rule takes `when`; both are extension API additions.
- Trap: a guest reading its own copy of the settings reads them at a time Core did not choose.

```rust
let mode = cx.read(|core| core.settings.get(Setting::ParagraphStyle)).await;
```

## Reads into the application

### Walk whose next call depends on the last answer

- NVDA: walks ancestors, flow or ranges, each call depending on the previous answer, sometimes up to 100,000 iterations. `NVDAObjects/UIA/__init__.py:726` and 2605; `UIAHandler/__init__.py:1383`; `globalCommands.py:4616` and 1880; `browseMode.py:2989`.
- Verbatim: one reader step, run whole by the reader with its predicate as data, when the walk needs no fact of Core's between calls; a loop of asks in one job only when Core must judge between calls (Claude, 2026-12-03). The listener walks a kept element's ancestors by plain calls, never a remote program.
- Trap: a crossing per call multiplies latency by the walk's length.

```rust
let found = cx.ask(Stage::Find /* aborted by Command */, outpost, step::Descendants { .. }).await?;
```

### Fetch in one request

- NVDA: prefetches many properties or text attributes in one cache request. `NVDAObjects/UIA/__init__.py:1186`; `UIAHandler/utils.py:259`.
- Verbatim: one batch step whose answer is the feature's per-read type, generated from the property table.
- Trap: a request per property costs a crossing each.

```rust
property_set! {
    pub struct FocusRead { name: props::Name, role: props::Role, states: props::States, value: props::Value }
}
let read: Result<FocusRead, StepMiss> = cx.ask(Stage::Read, outpost, step::Read::of(node)).await?;   // a lone step: the request's ending, then the step's
```

### Remote program that resumes after the instruction limit

- NVDA: runs a UI Automation remote operation again until it finishes within the limit. `UIAHandler/_remoteOps/operation.py:308`.
- Verbatim: the loop inside one outpost job, as a resumable program kind with its case in the contract suite.
- Trap: resuming from Core crosses once per resume.

```rust
// the executor's run_segment loops the program to completion inside one job
```

### Identity that needs a call

- NVDA: compares objects by a call (the Java bridge's `isSameObject`, Excel's address, IAccessible reads). `JABHandler.py:637`; `NVDAObjects/window/excel.py:1773`; `NVDAObjects/IAccessible/__init__.py:906`.
- Verbatim: an identity key minted by the reader and parsed into the identity type; where none exists, as in the Java bridge, a compare step asked at the decision.
- Trap: comparing by a call per comparison puts crossings in every duplicate test.

```rust
let same = cx.read(|core| core.versions.committed_runtime_id() == read.runtime_id()).await;
```

### One object read through two APIs

- NVDA: an MSAA object whose properties come from UI Automation, a root whose child is a Java object, a child carrying its parent's name. `NVDAObjects/IAccessible/sysTreeView32.py:229`; `NVDAObjects/IAccessible/__init__.py:2354`; `NVDAObjects/IAccessible/msOffice.py:67`.
- Verbatim: the outpost reads one node through whichever backing its executor's row names; a child in another backing is navigation inside the outpost; composing from two nodes is Core's announcement code.
- Trap: two readers each serving half the object give Core two identities for one node.

```rust
// the executor's row for the class names the backing; Core sees one node
```

### State persisted in the application

- NVDA: stores Word's header cells in bookmarks and document variables. `NVDAObjects/IAccessible/winword.py:73`.
- Verbatim: read and written by named object-model programs; Core keeps no copy, and a write is an act step skipped after a `Cancel`. Decided in detail by the office phase.
- Trap: a cached copy in Core drifts from the document.

```rust
// a header-cell write is an act step in the same batch as the read it depends on
```

### Position corrected by the content's owner

- NVDA: after an update, the buffer moves its selection to the deepest surviving ancestor. `nvdaHelper/vbufBase/storage.cpp:653`.
- Verbatim: Core's position is an anchor of identifiers and a relative offset, resolved by the content's owner at each read; decided in detail by the browse document's design.
- Trap: Core and the buffer each correcting the position are two writers.

```rust
// the browse document's position: identifiers and an offset, resolved by the owner at each read
```
