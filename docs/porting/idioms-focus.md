# Idioms: focus, output and extension points

Part of [the porting guide](readme.md). NVDA's recurring patterns, each as NVDA's shape with its pinned citation, Verbatim's one expression, with a sketch where no other example shows it, and the trap a literal translation falls into. Where the area audits proposed two expressions, the one chosen is marked "(Claude, 2026-12-03)" with its reason. The sketch conventions and stand-ins are in [the guide's index](readme.md#sketch-conventions), and the records' shapes are in [the state plan](state.md).

## Focus judgement

### Last queued focus against the focus executed

- NVDA: keeps the last focus queued apart from the focus executed; some rules judge one, some the other. `eventHandler.py:40` and 183; `UIAHandler/__init__.py:902`.
- Verbatim: two named facts, and each rule says which it judges.
  - The committed focus is the focus's record, written by the machinery's focus job's commit in turn. A feature reads it through `core.focus()`, and reacts to it with entries in the `FocusEntered` and `GainFocus` lists of `features/events.rs`, which the focus job runs after the commit, outermost ancestor first, as NVDA's `event_focusEntered` and `event_gainFocus`; the items of its watch are events about `On::Focus`. A late result about the focus is asked with `cx.call_focus` and kept with `keep_for(slot)`, so the commit of another control drops it. uTorrent's acceptance judges it (`appModules/utorrent.py:26`).
  - The last queued focus is `LastQueuedFocus` (`machinery/focus/last_queued_focus.rs`), NVDA's `lastQueuedFocusObject`, written by the reducer as a focus joins the queue, through `Shared::join_focus` alone, so the judgement and the write are one step. Both tests for a repeated focus judge it, as NVDA's do, and so does the event limit's exemption (`IAccessibleHandler/__init__.py:1025`). A foreground never empties it, so a return to a window whose focus did not change is silent, as NVDA's.
- Trap: remembering the last focus read for the test. A control whose event comes before it has the focus is refused, and its next event is then taken for a repeat, so nothing is said.
- Trap: a reader holding either is guessing.

```rust
/// IAccessibleHandler/__init__.py 773, an MSAA focus, judged against the last queued focus:
let repeated = last_focus.repeated_by(identity.as_ref());
/// UIAHandler/__init__.py 911, a UI Automation focus: the last one's element still has the focus
let repeated = kept.of(token) == Some(Ok(true));
```

### Focus redirect property before the commit

- NVDA: an object names another as the real focus, followed in `executeEvent` before the pre-gain-focus work. `eventHandler.py:330` to 332; `appModules/mmc.py:17`; `NVDAObjects/IAccessible/qt.py:56`; `NVDAObjects/IAccessible/__init__.py:2344`; `NVDAObjects/window/excel.py:893`.
- Verbatim: a stage of the focus job reads the target and commits it in place of the told node. For a class or application, an event rule with `redirect-focus`, judged on that read, with the target named by a path from the control: `qt-client-with-one-widget`.
- Trap: a reader that redirects before telling Core hides the told node from Core's judgement.
- Trap: giving up when there is no target. The told node is then the focus, as in NVDA. The read is the one under ["Property computed by reading when asked"](#property-computed-by-reading-when-asked).

### Focus bounce: a focus handler hands focus to another object

- NVDA: in `event_gainFocus`, executes or queues a gain focus on a child or another object, sometimes unless a focus is pending. `appModules/explorer.py:101`; `appModules/logonui.py:27`; `appModules/spotify.py:26`; `NVDAObjects/IAccessible/hh.py:45`; `NVDAObjects/IAccessible/sysListView32.py:254`; `NVDAObjects/JAB/__init__.py:689`; `NVDAObjects/window/excel.py:2159`.
- Verbatim: where NVDA executes the focus (`eventHandler.executeEvent("gainFocus", obj)`), `cx.focus_now(node)?` inside the handler: it reads the node and its ancestors, commits it and runs its `FocusEntered` and `GainFocus` lists in the calling job, with neither the acceptance nor the repeat test, as `executeEvent` has neither. Once it has committed it returns `Err(Ended::Refocused)`, so `?` ends the handler, every event that ran it, and the replaced focus's remaining lists. Where the class or application decides it and a path names the target, a `redirect-focus` rule does it before the commit, as `help-keyword-list-focus`; where NVDA first asks more, an extension's hook calls `hand-on` for a focus, which does the same as `cx.focus_now`. Where NVDA queues the focus, `cx.queue_focus`, whose focus job takes it at its turn; where NVDA does so only with no focus pending, a test of `queue::focus_waits` comes first.
- Trap: matching away `Ended::Refocused` lets a list go on with a control that is no longer the focus.

```rust
/// appModules/explorer.py 98 to 105: the notification area toolbar hands focus to its focused child
match cx.focus_now(child).await? {}
```

### Event re-raised or promoted to another event

- NVDA: a handler queues or executes a different event: a selection promoted to focus, a text change queuing a caret event unless one is pending, a script re-queued, a fake gain focus after an action. `appModules/mmc.py:31`; `appModules/powerpnt.py:448`; `appModules/explorer.py:484` to 497; `NVDAObjects/UIA/wordDocument.py:1055`; `NVDAObjects/UIA/__init__.py:2786`; `UIAHandler/__init__.py:1491`; `browseMode.py:2042`; `globalCommands.py:2561`.
- Verbatim: where NVDA executes the other event (`executeEvent`), `cx.run_event::<E>(on)` runs its kind's list from the top in the same job; where it calls a handler directly (`obj.event_x()`), `cx.run_control_handlers::<E>(on)` runs only the control's handlers and the default, skipping hooks and the document. Core makes the new event's data when it runs, and a failure inside `run_event` ends only that event, as `executeEvent` catches it, where a direct call's reaches its caller. Where NVDA queues the event (`queueEvent`), `cx.raise::<E>(on)` queues an ordinary entry at the back of the queue, whose data is read at its turn. The focus or an ancestor is found again then, by its identity once another focus was committed, and the event is dropped when it is neither; an ancestor no outpost keeps gives up an event with values. "Unless one is pending" is a test of `cx.event_waits::<E>(Some(&on))` before the raise (`NVDAObjects/UIA/wordDocument.py` 1060, `winConsoleHandler.py` 169). A `gainFocus` NVDA queues is no event of these: `cx.queue_focus` makes an object Core read the last queued focus and queues its focus job. Of `eventHandler`'s queue, a job has these two operations, queuing an event or a focus and asking whether one waits, and no others are approved (Dickson, 2026-12-25). An extension's hook calls `hand-on` for either of the first two and `raise` for the queue, before it answers.
- Trap: a pushed job where NVDA executes the event runs it after the events queued meanwhile; an event re-raised in a reader is a second source Core cannot tell from the application's.

```rust
/// appModules/mmc.py 31 to 33: a selection on another object runs its focus now
match cx.focus_now(node).await? {}
/// NVDAObjects/UIA/__init__.py 2786: an item selected in a WinForms combo box's list
/// calls the focused combo box's value change handler directly
cx.run_control_handlers::<ValueChange>(&focus).await?;
```

### Redirect an event to the existing focus object

- NVDA: when the sender equals the focus by `compareElements`, or the MSAA object is the focus by `liveNVDAObjectTable` or NVDA's equality, routes the event to the focus object. `UIAHandler/__init__.py:809`; `IAccessibleHandler/__init__.py:583` and 687.
- Verbatim: Core compares the event's identity with the committed focus's, with `is`. For a UI Automation element that is the whole test. For an MSAA object, where `is` says no or the focus has no identity, it asks `IsOneOf`. An MSAA caret event (`OBJID_CARET`) names no control: it is sent to the last queued focus (`IAccessibleHandler/__init__.py:634` to 667), and at its turn runs only when that is the committed focus or the same control (`FocusView::is_control`, `machinery/focus/record/commits.rs`). The announcement's data comes from the committed record.
- Trap: a reader doing the compare holds a copy of the focus. Two MSAA objects have no runtime id, so comparing runtime ids takes them as one.

```rust
let is_focus = identity.is(focus)
    || matches!(tell.object, Told::Msaa(_))
        && cx.ask(&tell, step::IsOneOf { subject, equal: Some(focus_node), at_address: Vec::new() }).await?.is_some();
```

### Re-reading the system focus

- NVDA: an app module asks the system for the focused object and executes a focus on it. `appModules/excel.py:90` and 100.
- Verbatim: Core's focus job reads the system focus by asking the reader of the window in front for the program's focus (`Subject::<CoreRef<UiaNode>>::focus`), and judges it, once a listener was replaced or its rules changed (`machinery/focus/with_focus.rs`, `retake`). No feature can ask for it yet, so a port that needs it is `TODO(port)`. For an extension, the effect that has Core ask again, with [the extension host](../roadmap/extension-host.md).
- Trap: an extension that reads the system focus and acts on it is a second focus judge.

### Focus acceptance override and duplicate test

- NVDA: a class or app module forces, refuses or conditionally allows a focus event, sometimes reading the current focus or the system; duplicates are judged by a method of the previous focus's class. `IAccessibleHandler/__init__.py:767` to 782; `NVDAObjects/IAccessible/__init__.py:874`; `NVDAObjects/IAccessible/msOffice.py:20`; `NVDAObjects/IAccessible/winword.py:561`; `UIAHandler/__init__.py:911`; `NVDAObjects/UIA/__init__.py:1632`; `appModules/calc.py:26`; `appModules/outlook.py:209`; `appModules/explorer.py:51`; `appModules/searchui.py:32` to 43; `appModules/instantbird.py:15`; `appModules/utorrent.py:21` to 26.
- NVDA drops a UI Automation focus in this order (`UIAHandler/__init__.py` 873): its window isn't read through UI Automation (`class::by_class`, or else `Checked::probe`); it repeats the last one; its window isn't accepted; `Checked::keyboard_focus` is `Some(Read::Answered(false))`. A read that failed drops nothing (`NVDAObjects/UIA/__init__.py` 1632).
- Verbatim: for a class or application, `refuse`, `trust-focus` and `allow-repeat` rules ([the table](extensions.md#from-nvdas-pattern-to-a-rule)), all judged before the focus is committed:
  - *A UI Automation focus* by what the event carries alone, so no relative and no state.
  - *An MSAA focus* by its object too, `acrobat-document-before-its-field`. What the rules still possible name beyond the role and states is a request of their own.
  - *A repeat:* the rule is asked of the new focus, where NVDA asks the last one's class.

  What Core's own test needs beyond that is a property that `cx.read_event` reads for UI Automation, never a second ask after the tell.
- Trap: a veto in the listener that reads the focus needs Core's focus there; a veto in Core that asks the reader again after the tell is the "Core corrects a reader by asking again" shape the design principles forbid (`books/dev/src/explanation/principles-in-code.md`).

### A kept object compared with the focus

- NVDA: keeps an object across a wait and compares it with the focus when it decides, `obj == api.getFocusObject()`, whose `==` holds again once the same object is focused again. `NVDAObjects/__init__.py:397` (`__eq__`); `eventHandler.py:229` (`isLastFocusObj`).
- Verbatim: a fact the focus record owns leaves it only as an `AsOf<Focus, T>`, stamped with the focus's `Generation<Focus>` (`machinery/focus/still_current.rs`; [the state plan](state.md), "Shared shapes"), which has no `==`. A job asks `cx.is(&kept)`, NVDA's `==`: the same commit, or the committed focus's identity is the kept one's. It asks `cx.still(&kept)` of a value that means something only in its commit, such as an `AncestorNode`'s place in the ancestry, which has no identity, so `cx.is(&ancestor)` does not compile. Each is a recorded read, so acting on an answer given before a wait is logged.
- Trap: keeping the answer of `cx.is` across a wait; ask again after it.

```rust
/// eventHandler.py 229 to 232: the object announced is still the focus.
cx.drain(Drain::Flush(press.may_flush())).await;
if cx.is(&kept) {
    cx.say_about(&kept, speech);
}
```

### Live system read at judgement time

- NVDA: reads the foreground window, the focused window or a key state live while judging. `IAccessibleHandler/__init__.py:835`; `NVDAObjects/IAccessible/msOffice.py:23`; `eventHandler.py:403`; `NVDAObjects/__init__.py:1263`; `NVDAObjects/window/__init__.py:295`.
- Verbatim: read the record that owns the fact (`Keys`) at the job's turn. Core keeps no copy of the window in front: the event carries it, as `WindowFacts.foreground`, `None` where NVDA has 0. A live read by the shell only for the facts ADR 0003 lists: the hang check, and the window in front after a menu, popup or switcher ends (Claude, 2026-12-03). A fact is stamped at arrival only where NVDA judges at arrival.
- Trap: a live system read from Core is a blocking call on the event path.

```rust
/// IAccessibleHandler/__init__.py 835: a foreground event on a window that is not in front is dropped
let TellWindow::Found(facts) = &tell.window else { return Ok(()) };
let in_front = facts.foreground == Some(facts.window.handle);
```

### Application switch

- NVDA: on a focus in another process, runs the old module's lose and the new one's gain, and switches the profile. `appModuleHandler.py:392` (`handleAppSwitch`).
- Verbatim: a stage of Core's focus job before the commit, calling the `application-lost` and `application-gained` hooks; the profile stack is derived from the deciding records at each read of a setting, and told to no one.
- Trap: hosts told separately of the switch each act on their own view of what is in front.

```rust
/// appModuleHandler.py 392 to 446: a stage of the machinery's focus job, not built yet. The committed
/// focus's program is its ancestry's first `AppName`, which the commit copies from `Shared.programs`.
if committed_app != read_app {
    /* application-lost, application-gained hook stages; the profile stack follows from the commit */
}
```

### Navigator write from a module

- NVDA: an app module sets the navigator object. `appModules/outlook.py:338`.
- Verbatim: the navigator is Core's `Navigator` record; a module asks with `navigate` ([the extension system](../design/extensions.md), "Handing an event on"), with the extension host.
- Trap: an extension that holds and writes the navigator is a second writer of a Core fact.

## Time windows and remembered output

### Time-window suppression

- NVDA: compares `time.time()` with a remembered time to drop a repeat or treat an event as caused by NVDA's own action. `browseMode.py:2373`; `NVDAObjects/UIA/__init__.py:1641` and 2823; `NVDAObjects/UIA/VisualStudio.py:64` to 72; `appModules/soffice.py:455` and 466; `speech/speech.py:1420`; `braille/input/inputHandler.py:434`; `braille/brailleHandler.py:905`.
- Verbatim: judge against the time NVDA takes: the tell's arrival stamp where NVDA judges on its event thread, `Core::now` at the job's run where NVDA judges on its main thread, and the `clock()` import in a guest. The window is a `Window<T>`, written in turn at the job's run (Claude, 2026-12-03, choosing by NVDA's thread for each check).
- Trap: judging by run time where NVDA judges at arrival changes the outcome under load; a window kept in a reader and in Core is two copies.

```rust
/// NVDAObjects/UIA/__init__.py 1641 to 1650: a repeated live region within 0.5 s is dropped
let heard = (self.text.clone(), self.tell.at);
let repeat = cx.read_for(|core, (text, at)| core.features.live_region.is_repeat(text, *at), heard.clone());
cx.change(move |core| core.features.live_region.note(heard));   // written whatever the outcome, as NVDA
```

### Last reported value kept for diffing speech

- NVDA: remembers what was last spoken (tree level, table, language, pass-through state, last text) and speaks only the change. `speech/speech.py:125`, 131 and 2199; `browseMode.py:63`; `NVDAObjects/IAccessible/sysTreeView32.py:216`; `NVDAObjects/window/excel.py:1246`; `appModules/vipmud.py:45`; `appModules/lync.py:19`.
- Verbatim: a `LastReported<T>` field of the consumer's Core record, written where NVDA writes it, at composition rather than delivery, and keyed by the committed node or document, never by an object's identity. In an extension, instance memory, written after the read so a cancellation loses nothing.
- Trap: the value kept on a reader's object, or written at delivery by the speech reducer, diverges from what Core composed.

### Spoken-state cache copied for work in flight

- NVDA: keeps a speak-text-info state on the object, copies it for say-all's lines in flight, and commits at each line reached. `speech/speech.py:1494`; `speech/sayAll.py:372`.
- Verbatim: the committed version in the record that names the object, the in-flight version in say-all's record, and the commit one transition at the mark.
- Trap: one copy updated at composition and read at delivery has no single meaning.

```rust
// say-all's mark job: move the in-flight state into the committed one in one transition
cx.change(move |core| core.features.say_all.commit_line_reached(mark));
```

### Speech switched off around an action

- NVDA: sets the speech mode off, executes a focus or speaks to prime a cache, then restores it. `NVDAHelper/__init__.py:366` to 390, 425 and 465; `browseMode.py:2313` (`ONLYCACHE`).
- Verbatim: a commit transition that emits no `Say`; for a synthetic object, the commit of its node. No flag (Claude, 2026-12-03: silence is the absence of a `Say`).
- Trap: a global speech-off flag silences unrelated speech queued meanwhile, and a restore lost on an error leaves speech off.
- Trap: another commit for silence. It is the same commit, its follow included, with no `cx.say(..)` after it.

## Overlays and class choice

### Overlay as a static property patch

- NVDA: an overlay class or `event_NVDAObject_init` sets a role, name, state or flag by window class, control id and role. `appModules/explorer.py:158`; `appModules/notepad.py:81`; `appModules/mplayerc.py:12`; `appModules/audacity.py:12`.
- Verbatim: a control rule in the module's `module.toml`, applied by Core to answers with its provenance: [the table](extensions.md#from-nvdas-pattern-to-a-rule) has the action for each getter.
- Trap: patching in the outpost makes the outpost class-aware and gives Core's announcement a second source.

```toml
[[control-rules]]
id = "goto-line-is-edit"   # appModules/notepad.py 81 to 84
backend = "uia"
[control-rules.match]
automation-id = "LineNumberBox"
[control-rules.action]
set.role = "editable-text"
```

### Overlay chosen by predicates

- NVDA: composes an object's class at run time from predicates over its properties, with a static map and per-API `findOverlayClasses`. `NVDAObjects/__init__.py:110`; `NVDAObjects/IAccessible/__init__.py:581` and 2840; `NVDAObjects/UIA/__init__.py:1221`.
- Verbatim: a control rule where the predicates are facts a rule can name, a window's class above all: `msi-dialog` is one entry of the static map. What is left, a choice by a role in every program or by what no rule can ask, is `behaviours::choose`, a pure function over the read's typed answer, with any extra property declared in the read type; the rules' `add-behaviours` and `remove-behaviours` apply to what it chose. The outpost keeps only a navigation table saying how to walk a class, which is executor data, and the test of which objects a class's own property is read of ([its recipe](changes.md#a-property-that-a-behaviour-overrides)) (Claude, 2026-12-03: anything that changes speech is classified in Core).
- Trap: classifying in both the outpost and Core gives two answers for one node.

```rust
/// NVDAObjects/UIA/__init__.py 1221, findOverlayClasses
fn choose(read: &ClassRead) -> Behaviours { /* NVDA's predicates, in NVDA's order */ }
```

### Property computed by reading when asked

- NVDA: an overlay's getter makes calls when read, sometimes to a relative. `appModules/winamp.py:107`; `appModules/poedit.py:241`; `appModules/openwith.py:16`.
- Verbatim: declared in the read type, a relative's property as a `PathFrom` or `Ancestors` step in Core's own batch, so one request fetches it. A fact that only one class has, and what a getter makes of it: [A property that a behaviour overrides](changes.md#a-property-that-a-behaviour-overrides). For an application, a rule that matches the relative or copies its text, `drop-down-is-named-by-its-label`; an `on-node` hook only for logic no rule can state (Claude, 2026-12-03: data first).
- Trap: a lazy read per property access is a round trip each.

```rust
let mut p = Plan::new();
let read = p.add(step::Read::<FocusRead>::of(node));
let target = p.add(step::PathFrom::<TargetRead> { .. });
let mut got = cx.ask(node, p).await?;
let read = got.get(read)?;                 // the job cannot go on without it
let Ok(PathAnswer::Node(target)) = got.get(target) else { .. };   // it can without this one
```

### Object that rewrites another's presentation

- NVDA: a worksheet's parent getter sets its parent's flags and states. `NVDAObjects/UIA/excel.py:555`.
- Verbatim: a control rule about the other object itself, which finds it by its neighbour: `excel-sheet-is-not-selected` knows the sheet by its child, the grid. No record is written by another control's rule.
- Trap: one node's code writing another's record is a second writer.

### Flags read by NVDA's own reading code

- NVDA: an app module sets flags that NVDA's reading code reads. `appModules/itunes.py:25` to 31.
- Verbatim: by what the flag means. That a description holds the position is a behaviour a rule adds once Core has it, `list-items-carry-their-position`; how a text is read is `read-text-with`, with [the text phase](../roadmap/text.md); a fault of one relation or call is met in the reader, for every program.
- Trap: the outpost caching the flag holds a copy of an extension's rule.

### Gestures bound per object class

- NVDA: binds gestures in `initOverlayClass`. `appModules/miranda32.py:199`.
- Verbatim: commands scoped by a matcher on the committed focus, published with the gesture map at each commit.
- Trap: a per-object binding table outside Core's gesture map gives the hook two maps.

```toml
[[commands]]
id = "change-item"   # appModules/miranda32.py 199 to 201, initOverlayClass
gestures = ["upArrow", "downArrow", "leftArrow", "rightArrow", "home", "end", "pageUp", "pageDown"]
when-focus = { window-class = "CListControl" }   # the scope key's name is the extension host phase's to decide
```

### Default behaviour switched off for a class

- NVDA: an app module removes a behaviour class, here the progress bar, from an object's classes. `appModules/systemsettings.py:26`.
- Verbatim: a control rule with `remove-behaviours`: `output-volume-meter`, whose match finds the meter by the control beside it.
- Trap: switching it off in the outpost hides events from Core instead of Core deciding not to act.

### Module hook run as a stage of a Core loop or command

- NVDA: a Core loop or command calls a module's method: say-all and caret movement call `turnPage`, the status bar command calls `_get_statusBar`. `speech/sayAll.py:274`; `appModules/code.py:84`.
- Verbatim: a holding hook called as a step of Core's own job, which a command does not end; the `status-bar` hook returns a node or none.
- Trap: a module that drives say-all's page turns itself becomes a second say-all owner.

## Handler chains and extension points

### Handler chain with `nextHandler`

- NVDA: an event passes through global plugins, the app module, the tree interceptor and the object; each may drop it by not calling `nextHandler`, replace the report, or add work after it. `eventHandler.py:140`; `appModules/explorer.py:428` to 451; `appModules/totalcmd.py:41`; `appModules/thunderbird.py:34`; `appModules/wlmail.py:53`.
- Verbatim: an event's handlers run in its job, once no rule refused the event, as it arrived (`machinery/commands_and_events/event_judging.rs`) or at its turn: the extensions' hooks, highest layer first, for every kind but the caret's, then the kind's list in `features/events.rs`, top to bottom: browse mode's document, the control's behaviours, the default, then built-in handlers ordered after the default. Each entry answers `Verdict::Pass` or `Verdict::Stop` with its reason. A hook answers `pass` or `handled`, and calls `hand-on`, `raise` or `navigate` before it answers ([the extension system](../design/extensions.md), "Handing an event on"); replacing the report is a hook that speaks and answers `handled`. Work after the default is a built-in entry placed after it, and extensions have no form for it; the tree-interceptor layer is Core's document record.
- Trap: calling the next layer from inside a hook in another process nests crossings and holds the job across them.
- Hosts are not built yet, so how a job asks one has no form.

### Action registry run in the notifier's flow

- NVDA: `extensionPoints.Action.notify` calls weakly held handlers synchronously; `pre_speech` listeners. `extensionPoints/__init__.py:48`; `speech/speech.py:1137` to 1153.
- Verbatim: inside a process, the owning record's transition and its effects; for an extension, a hook Core calls as a request, or a rule as data; an output observer is a tap in the shell after the speech fence. No stored closures.
- Trap: synchronous callbacks across processes block the notifier on every listener.

### Decider chain

- NVDA: `Decider.decide` stops at the first `False`. `extensionPoints/__init__.py:151`; `tones.py:45` and 71.
- Verbatim: a holding hook's verdict, highest layer first, where `handled` ends the event and no layer below undoes it; on the hot path, data only (a rule or a declaration).
- Trap: a decider call per key or beep puts a host round trip on the hot path.

### Filter chain over the speech sequence

- NVDA: `filter_speechSequence.apply` inside `speech.speak`. `speech/speech.py:1137`.
- Verbatim: the speech-text stage, a step of the speech reducer's pipeline in a host of its own, each transform owned by that utterance's record and cancelled by its cut.
- Trap: a filter call that outlives a cut delivers text for an utterance that no longer exists.

```toml
kind = "speech-text-stage"   # module.toml
```

## Synthetic and fake objects

### Fake object committed as the focus

- NVDA: creates an NVDA-side object (an OCR result, maths interaction, an input composition, a candidate list) and executes a gain focus on it. `contentRecog/recogUi.py:95`; `mathPres/__init__.py:130`; `NVDAHelper/__init__.py:425` and 465; `NVDAObjects/inputComposition.py:154`.
- Verbatim: a node a reader makes, committed as the focus, while the feature's own mode record keeps the real focus to return to. An object whose facts are NVDA's own, as the recognition result and the maths interaction, is the plain node of the focus's window, which the focus listener makes, with a Core behaviour holding Core's facts; an object NVDA shapes over an application's data is a node kind of the outpost that reads that application (`books/dev/src/explanation/design/focus-in-core.md`, "Objects no application serves") (Claude, 2026-12-10).
- Trap: a fake focus that replaces the real one loses the real focus for the return.
- Example: recognition's record. Entering `Showing` commits the result's node, and leaving it restores the focus the record kept.

### Synthetic child objects from a parent and an index

- NVDA: makes child objects from a parent and a column or candidate index. `NVDAObjects/behaviors.py:898`; `NVDAObjects/inputComposition.py:154`.
- Verbatim: a node reference `{ parent, index }` named by the record that holds it, its reads the parent's; no reader id is minted for a child. The reference's shape is undecided.
- Trap: minting a reader id per synthetic child makes the reader keep elements that do not exist.

```rust
// the reference names the parent as a `NodeRef` and an index: shape undecided
```

### Object model with an event sink, and the registration dance

- NVDA: uses the application's COM object model with an event sink, and shows a dialog to make the application register its object. `appModules/powerpnt.py:77` and 1620; `appModules/outlook.py:133`.
- Verbatim: elements with `Backing::ObjectModel` and a standing request for the sink, registered again when its worker is replaced; the registration dance is a shell action, not a module's. Decided in detail by the office phase's design.
- Trap: a sink held by an extension host makes the host a second reader of the application.

## Speech output pipeline

### Late validity check on queued speech

- NVDA: a speech command checks at speaking time whether the focus it was for is still current. `eventHandler.py:186` and 208 (`FocusLossCancellableSpeechCommand._checkIfValid`).
- Verbatim: the focus's announcement is said with `cx.say_about(&focus, speech)`, which keeps its subject in the utterance's record ([the state plan](state.md), "Core: the focus"). Core judges it at the `Say`, by `Focus::mark`, which drops and logs speech about a control that is no longer the focus, one of its ancestors or an item of the popup menu focused, and at each commit, in `Core::commit`, against the ancestry it has just written, not in a `GainFocus` entry and not at a foreground change; the focus job sends the speech reducer a `DropStaleSpeech` of the expired utterances before any list runs. The speech reducer holds only ids and order. NVDA judges a waiting utterance at its turn and Core at each commit, a difference approved in [the parity ledger](../parity/focus-events.md).
- Trap: the speech reducer checking the focus itself needs a copy of Core's focus.

```rust
// eventHandler.py 208 to 218 and 388 to 400: judged by the commit, against the ancestry it has just written.
let lent = self.focus.commit(next, commit, reach);
let expired = self.focus.expired(&self.utterances, &self.foreground);   // what DropStaleSpeech names
```

### Callback at a speech position

- NVDA: a callback command becomes an index whose callback runs when reached. `speech/manager.py:332` and 699.
- Verbatim: a mark in the utterance, given the job it becomes: `cx.say_marked(Speech::at_mark(job).then(text))`. The speech reducer reports the mark, and Core queues the job, as NVDA queues its index callbacks. The record keeps the utterance's ticket until the job of its last mark.
- Trap: a closure sent to the speech reducer runs Core's logic outside Core.
- Example: `crates/deterministic/verbatim-core/src/lib.rs`, "Speech can queue jobs as it is spoken".

### Composition that reads the output device

- NVDA: reads the current synthesizer while composing (spelling, language, maths). `speech/speech.py:597`; `speech/languageHandling.py:23`.
- Verbatim: Core emits semantic segments; the speech reducer renders them against its synthesizer.
- Trap: Core reading the synthesizer's capabilities holds a copy of the speech reducer's state.

```rust
// cx.say(..) carries segments (text, spelling, language marks), never synthesizer commands
```

### Queuing speech to the event queue from a handler

- NVDA: queues `speakMessage` with `queueFunction` from a handler or a background thread. `NVDAObjects/behaviors.py:80`; `NVDAObjects/inputComposition.py:88`.
- Verbatim: a `Say` from a job; when a record's answer produces speech, its transition queues a speech job, so the speech takes its place in Core's order.
- Trap: speech emitted from a reader or a worker bypasses the queue's order.

```rust
// the progress bar's value change: its queued job reads the bar at its turn and speaks the percent, as NVDA's handler queues speakMessage
```

### Mirroring output and injecting into another pipeline

- NVDA: the Remote follower taps `pre_speechQueued`; the leader calls `speech._manager.speak` directly, past filters and modes. `_remoteClient/session.py:346`; `_remoteClient/localMachine.py:227`.
- Verbatim: the tap is on `Say` effects after the fence, in the shell; injected output is an input to Core, leaving through the one emitter with a source mark.
- Trap: injecting at the speech reducer skips Core's rules and cancellation.
