# Idioms: state, caches, lifecycles and reads

Part of [the porting guide](readme.md). NVDA's recurring patterns, each as NVDA's shape with its pinned citation, Verbatim's one expression, with a sketch where no other example shows it, and the trap a literal translation falls into. Where the area audits proposed two expressions, the one chosen is marked "(Claude, 2026-12-03)" with its reason. The records named are [the state plan](state.md)'s; the sketch conventions are in [the guide's index](readme.md#sketch-conventions).

## Caches and memos

### Property memoised on the object

- NVDA: caches a property for one core cycle (`AutoPropertyObject`, cleared by the pump) or for the object's life by assignment. `api.py:394`; `NVDAObjects/IAccessible/__init__.py:2399` to 2403; `NVDAObjects/window/winword.py:1707` to 1723; `NVDAObjects/UIA/__init__.py:1148`; `UIAHandler/__init__.py:1459` and 1488; `browseMode.py:2445`; `NVDAObjects/behaviors.py:198`; `eventHandler.py:204`; `NVDAObjects/__init__.py:1134`.
- Verbatim: read it again in the job's batch, whose per-read type holds what that batch asked. A value used beyond one job lives in the record of the owner it describes, usually a behaviour's facts in the focus ancestry entry's `Composed` ([the state plan](state.md#core-the-focus)). A memo on the outpost's element only where it saves calls, cannot change speech and a measurement shows a missed budget, marked `PERF(port)` and as a guess (Claude, 2026-12-03: whether the memo can change speech decides).
- Trap: a memo on a reader's element that changes speech is a copy Core cannot see expire; a memo in Core keyed by an object's identity outlives the object.

### Time-bounded cache

- NVDA: caches a value for a fixed time. `NVDAObjects/IAccessible/sysListView32.py:405` (0.25 s); `UIAHandler/__init__.py:1368` (0.5 s, `isUIAWindow`); `NVDAObjects/__init__.py:1450` (`_basicText`, 0.5 s).
- Verbatim: read live at the decision. A cache becomes a record value with a `Due` only after a measurement shows a budget missed without it, marked `PERF(port)` until then (Claude, 2026-12-03: a cache is a second representation, paid for only with a measurement). The exception is `isUIAWindow`, whose verdicts the reducer keeps ([`verdicts.rs`](../../crates/deterministic/verbatim-core/src/machinery/processes/verdicts.rs)).
- Trap: a cache in the listener and another in Core give two answers for one window at one moment.

```rust
// PERF(port): NVDAObjects/__init__.py 1450 caches _basicText for 0.5 s; read live until a measurement says otherwise
```

### Weak table of live objects reused by event address

- NVDA: a weak dictionary maps an event's window, object and child ids to a live object. `IAccessibleHandler/__init__.py:73` and 586.
- Verbatim: the outpost's elements keyed by node; held views decide each element's life, not a garbage collector.
- Trap: lifetime by garbage collection across processes cannot be known, and the release runs on whatever thread drops the last reference.

### Fallback recorded by mutating an attribute

- NVDA: after a failure, swaps the object's text class or caches an API level on the instance. `NVDAObjects/window/edit.py:1095` to 1100; `NVDAObjects/UIA/winConsoleUIA.py:371`.
- Verbatim: a probe verdict in the reducer's own record, `core.verdicts`, one value per window handle, standing half a second from its probe's start and dropped at the next write once it no longer stands.
- Trap: a verdict kept in the outpost and in Core diverges after either restarts.

## Global, module and class state

### Module or class-level mutable state

- NVDA: keeps state in a module global, a class attribute shared by instances, or an app module's attributes. `NVDAObjects/behaviors.py:42`, 553 and 786; `NVDAObjects/window/edit.py:1069`; `winConsoleHandler.py:28`; `speech/speech.py:85`; `NVDAHelper/__init__.py:69`; `appModules/totalcmd.py:13`; `appModules/winamp.py:47`; `appModules/vipmud.py:30`; `appModules/calculator.py:46`; `appModules/soffice.py:455`; `appModules/outlook.py:375`; `appModules/explorer.py:78`.
- Verbatim: no statics. A field of the record that owns the fact (`core.focus`, `Features`, `Application`, the last where NVDA's slot is process-wide in effect). In an extension, the instance's memory, one per process, which loses sharing across an application's processes: a difference the parity ledger states.
- Trap: a static in a process that serves several applications or generations shares state across owners.

### Global map keyed by an owner, or state per application

- NVDA: a global dictionary keyed by a window, process or virtual machine id, never pruned, or state on the app module. `IAccessibleHandler/internalWinEventHandler.py:273`; `JABHandler.py:546`; `browseMode.py:1839`; `globalCommands.py:283` (sleep mode on the app module).
- Verbatim: a field of the owner's record (`ListenedApp`, `Application`, the outpost's reducer), dropped with the owner.
- Trap: a global map outlives its owner, and its stale key matches a reused id.

### Global written by one module and read by another

- NVDA: the GUI writes a global (a three-state sentinel, the settings dialog's profile and window) that an app module reads. `gui/__init__.py:768`; `gui/settingsDialogs.py:6662` and 6714.
- Verbatim: the GUI tells Core the fact as an input, and Core's record owns it as one enum.
- Trap: the GUI and Core each holding the fact are two writers.

### Process-wide mode flag or guard repeated at every site

- NVDA: reads `globalVars.appArgs.secure` or checks `objectBelowLockScreenAndWindowsIsLocked` at each use, about 30 and 60 sites. `utils/security.py:155`; `addonHandler/packaging.py:49`.
- Verbatim: the instance's mode is parsed once at start into a type that decides which reducers, commands and menu entries exist, held by an allowlist test; the lock-screen guard is one filter at Core's send and arrival boundary, with a record test.
- Trap: a flag read in every process is a copy per process, and a guard missed at one of sixty sites leaks content.

```rust
enum Instance { Normal, SecureDesktop }   // parsed once; decides what exists
```

### Library with process-global state

- NVDA: MathCAT's document and preferences, saved and restored around a call; liblouis's tables. `mathPres/MathCAT/MathCAT.py:267` to 269 and 285.
- Verbatim: one record holds the one instance, and no other code calls it.
- Trap: two callers on different threads interleave set-preference and render.

### Process identity read lazily

- NVDA: reads the product version, the host application or the platform version when first needed and gates behaviour on it. `appModules/excel.py:112`; `appModules/msedgewebview2.py:12`; `appModules/javaw.py:35`; `UIAHandler/__init__.py:298`; `NVDAObjects/UIA/wordDocument.py:912`.
- Verbatim: the listener resolves the identity once per process and sends `Process { process, identity }` before the first item naming it; Core's rules and matchers read it, and a recording keeps it in its header.
- Trap: each process resolving the identity itself can reach different answers during an update.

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

### Reference count with a lock and an event wait

- NVDA: counts ducking holders under a lock and waits on events. `audioDucking.py:64`, 115 and 141.
- Verbatim: one state value in the audio reducer naming its holders; delays as `Due`s; no blocked thread.
- Trap: a count across processes loses a decrement when a holder ends without releasing.

### Speech priority queues and priority chosen by event data

- NVDA: queues per priority with preempt and resume; the priority chosen from a notification's processing or a live region's politeness. `speech/manager.py:115`; `NVDAObjects/UIA/__init__.py:2544`; `NVDAObjects/__init__.py:1244`.
- Verbatim: the speech reducer's one `Output` value with `preempted` resume points; the job chooses the `Say`'s priority from a parsed enum.
- Trap: Core tracking which priority is preempted copies the speech reducer's state.

## Lifecycles bound to an owner

### Registration or monitor bound to the focus

- NVDA: starts a registration or monitor on gain focus and stops it on lose focus, often with a side list of registered objects. `appModules/mirc.py:15`; `NVDAObjects/UIA/__init__.py:1623`; `UIAHandler/__init__.py:697`; `displayModel.py:199` and 296; `winConsoleHandler.py:83`.
- Verbatim: the focus's watch is the machinery's: the focus job's commit opens it and puts its ticket in the committed focus's record, `core.focus`, replacing the old value and so dropping the old ticket, whose `Cancel` goes in the same step ([ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), "Where state lives"); the registration's state lives only in the outpost's `Request::Following`. Its group is `FollowGroup::Base`. A feature takes the watch's items as events about `On::Focus`, through its entries in the kinds' lists in `features/events.rs`, and never opens a watch: `cx.watch` exists only for the machinery's tests and the replay.
- Trap: add and remove calls paired by hand in two processes leave a registration behind when a lose focus is missed.

```rust
// The machinery's commit, one transition of the focus job's step (machinery/focus/commit.rs):
let watch = self.watch(&node, FollowGroup::Base, each);   // each item becomes an event job about `On::Focus`
self.core.commit(generation, commit, Reach::Watched { node, watch });   // the old committed value, and its follow's ticket, dropped here
```

### Liveness polled at every focus

- NVDA: checks tree interceptors' and objects' liveness by COM calls at each focus. `api.py:155`; `virtualBuffers/gecko_ia2.py:316`.
- Verbatim: the owner's record ends by tells (destroy, defunct, the peer's end, the process's exit); a check that must poll is a `Test` step in the focus job's question for the program's node, since `cx.read_event` carries no `Test`.
- Trap: a liveness poll from Core is a call per focus on the event path.
- Example: ["Focus acceptance override and duplicate test"](idioms-focus.md#focus-acceptance-override-and-duplicate-test). The check's answer is `StepFailed::NotThere` once the object has gone.

### Liveness override

- NVDA: marks a process alive for ever when it cannot wait on its handle. `appModules/csrss.py:17`; `appModuleHandler.py:629`.
- Verbatim: the listener's `Unwaitable { created }` target, ended by its identity; an addition [the extension host's phase](../roadmap/extension-host.md) decides.
- Trap: an owner that never ends keeps its records for ever.

### Object reference held across events

- NVDA: keeps an object (the focus at a popup, a status bar, a navigation origin) and reads it later. `gui/__init__.py:154` and 184 (`prevFocus`); `appModules/code.py:84`; `appModules/eclipse.py:143`; `globalCommands.py:2880` (`_annotationNav`).
- Verbatim: a record that reads the object later keeps a reference, a `NodeRef`, which the held view keeps, and a read of a gone object answers "not there". One that only compares it keeps an `Identity`, which the held view does not keep (Claude, 2026-12-03: whether a later read needs the object decides).
- Trap: a copy of the object's values taken once and read later is stale; a handle held outside every record leaks the element.

### Changes applied at restart

- NVDA: records add-on changes as pending and completes them at the next start. `addonHandler/__init__.py:391`.
- Verbatim: applied at once through the `Extension` record's transitions, a call in flight finished or cancelled on its one ending.
- Trap: pending state persisted outside the record is a second owner of the instance's state.

## One-shot expectations and multi-press

### Expectation set by an action and consumed by the next event

- NVDA: sets a flag or saved value before an action and reads it in the next event's handler. `browseMode.py:761`, 2060 and 2182; `NVDAObjects/IAccessible/winword.py:53`; `NVDAObjects/behaviors.py:352`, 774 and 786 (`_savedColumnNumber`).
- Verbatim: one `Expecting` variant in the owner's record, set by the transition that acts, consumed by the matching event's job, and ended by any other commit or a due. Where a second step must follow in another record, the first returns an obligation token. Never a separate intent record (Claude, 2026-12-03: the expectation is a state of its owner).
- Trap: a flag set in one process and consumed in another has no single owner; without an ending it survives to an unrelated event.

### Multi-press command

- NVDA: counts repeats of a script by time and acts differently on a second press. `scriptHandler.py:302`; `globalCommands.py:4959` to 4960; `NVDAObjects/UIA/wordDocument.py:1163`.
- Verbatim: `core.presses`, which the machinery alone writes as a command's entry starts, as NVDA counts at execution (`scriptHandler.py:292`), and forgets at a press bound to nothing; a command's job only reads it. The hook judges only whether a press waits for a binding with more presses (Claude, 2026-12-03: one count, at NVDA's point).
- Trap: counting in the hook and again in Core gives two counts that disagree after a dropped key; a feature writing the count would be a second writer.

```rust
/// globalCommands.py 3210 to 3230, script_title
let count = cx.read(Core::press_count);   // NVDA's getLastScriptRepeatCount: 0 on the first press
```

## Modes, profiles, settings and gating

### Enter and exit pairs for profiles

- NVDA: enters and exits profile triggers by hand, with a suspended list; say-all exits its trigger in its final callback. `config/__init__.py:514`, 822 and 883; `speech/sayAll.py:246` and 394 to 415.
- Verbatim: the stack is derived at each read from the facts that decide it, never stored, and a commit that changes it emits it to the speech reducer in order with speech; nothing is paired (Claude, 2026-12-03). Its order and its write rule are in [`machinery/settings_apps_and_rules/settings.rs`](../../crates/deterministic/verbatim-core/src/machinery/settings_apps_and_rules/settings.rs).
- Trap: an exit missed on an error leaves a profile active; a switch in Core while old speech plays changes its voice.

```rust
// machinery/settings_apps_and_rules/settings.rs: each key a type; the read walks the derived stack.
let follows = cx.read(Core::setting::<FollowCaret>);
```

### Refuse a command while a mode holds

- NVDA: allows only safe scripts on the lock screen (`scriptHandler.py:101` to 108, `findScript` against `utils.security.getSafeScripts`), and refuses some of its own scripts in the contexts each names with `@gui.blockAction.when(..)`, a decorator on the script and not part of `findScript`: one of NVDA's own modal message boxes open, secure mode, Windows locked, and others (`gui/blockAction.py:49` to 110, `gui/message.py:35`; for example `globalCommands.py:2635`). An application's dialog blocks nothing.
- Verbatim: data on the command table, its `Flags`, judged once by `commands::may_run` as the press is resolved; the hook's view carries what the hook needs to pass the key. A command's blocking contexts join its `Flags` when Verbatim's own message boxes are built.
- Trap: a check in each script repeats the guard at every site.

```rust
fn may_run(flags: Flags, gate: Gate) -> Result<(), Refused> { /* the lock screen rule and each command's blocking contexts, once */ }
```

### Toggle a setting and say it

- NVDA: flips a boolean setting and speaks the new state. `globalCommands.py:147`.
- Verbatim: `Cx::set_setting`, which only a command can call, writes into the stack's newest layer unless the stack already gives the value, then a phrase; other processes get the value in their requests or by the next publication.
- Trap: a process that keeps its own copy and toggles it locally disagrees with Core.

```rust
/// globalCommands.py 3166, script_toggleMouseAudioCoordinates
let on = !cx.read(Core::setting::<MouseAudioCoordinates>);
cx.set_setting::<MouseAudioCoordinates>(on, &press);
cx.say(Span::message(if on { Message::MouseAudioOn } else { Message::MouseAudioOff }));   // "Mouse audio coordinates on", "Mouse audio coordinates off"
```

### Setting-gated behaviour

- NVDA: an app module branches on a configuration value. `appModules/excel.py:134`; `appModules/winword.py:63`.
- Verbatim: in Core, the job reads the setting through `Core::setting` where it uses it, at its turn, and keeps it in no record. In an extension, the settings it declared in `reads-settings` arrive in the context, with [the extension host](../roadmap/extension-host.md). A rule cannot ask for a setting, so a correction that depends on one is code.
- Trap: a guest reading its own copy of the settings reads them at a time Core did not choose.

```rust
let mode = cx.read(Core::setting::<ParagraphStyle>);
```

## Reads into the application

### Walk whose next call depends on the last answer

- NVDA: walks ancestors, flow or ranges, each call depending on the previous answer, sometimes up to 100,000 iterations. `NVDAObjects/UIA/__init__.py:726` and 2605; `UIAHandler/__init__.py:1383`; `globalCommands.py:4616` and 1880; `browseMode.py:2989`.
- Verbatim: one reader step, run whole by the reader with its predicate as data, when the walk needs no fact of Core's between calls; a loop of asks in one job only when Core must judge between calls (Claude, 2026-12-03). The listener walks a kept element's ancestors by plain calls, never a remote program.
- Trap: a crossing per call multiplies latency by the walk's length.

```rust
let found = cx.ask(node, step::Subtree::<ChildRead> { .. }).await?;
```

### Fetch in one request

- NVDA: prefetches many properties or text attributes in one cache request. `NVDAObjects/UIA/__init__.py:1186`; `UIAHandler/utils.py:259`.
- Verbatim: one batch step whose answer is the feature's per-read type, generated from the property table.
- Trap: a request per property costs a crossing each.
- Example: the set is declared as in `crates/deterministic/verbatim-protocol/src/peer/questions/set.rs`, and `cx.ask(&node, step::Read::<Button>::of(&node)).await?` answers it.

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
- Example: ["Redirect an event to the existing focus object"](idioms-focus.md#redirect-an-event-to-the-existing-focus-object).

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
