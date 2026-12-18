# Core's jobs and queue as NVDA's pump: design

The design of record for Core's pump, its drain and NVDA's waits, built with live focus ([the live focus design](live-focus.md); the roadmap's live focus item in `docs/roadmap/skeleton.md`). It ports NVDA's pump whole: the unsorted events with NVDA's limiter, a pump job that drains them, the drain as a wait any job may make (`cx.drain`), a timed wait (`cx.sleep`) with the job's clock (`cx.now`), two kinds of delayed work (`cx.queue_after` and `cx.run_ahead_after`), the caret key's wait run from Core as NVDA's `_hasCaretMoved`, and the porting guide's update. Every decision in it is ruled (section "Decisions").

Citations to NVDA are to the pinned submodule, commit `732d1ce2f0f051da3ef1e6a6247c64cf04596337`, under `nvda/source/` unless another path is given. Citations to Verbatim are to `crates/verbatim-core-rewrite/src/` unless another path is given, and to `docs/design/rewrite/design.md` by line; each was read or grepped on 2026-12-10 against commit d020dcd6e.

Terms used here:

- The raw stage: NVDA's buffers that hold events before they become queued events (the MSAA limiter, the UI Automation rate limiter, the mouse position, the Java bridge's internal queue).
- A drain: emptying the raw stage into the event queue, judging each event on the way.
- A pump: one run of `CorePump.Notify` (`core.py` 1016 to 1046): drains, then runs the event queue, then the end-of-cycle work.
- A round: Verbatim's unit inside which waiting entries are no longer replaced (design.md 495 to 499; `Queue` and `Queue::next` in `machinery/queue.rs`).
- The unsorted events, `Unsorted` in code: the MSAA events Core has heard and no pump has yet sorted into events or dropped. Its non-empty variant is `Heard`, after the glossary's readers that hear events. The name avoids "pending", which NVDA uses for queued events; "batch", the glossary's request of the request list; "inbox", the glossary's Core's inbox; and "held" and "holding", which the glossary and the hook use for keys and held objects (Claude, 2026-12-09).

## Summary

Core's async job model (one front, `cx.ask` and the approved waits, dues as tickets, record-owned requests, two monitors, speech marks as jobs) expresses the scheduling patterns NVDA's features use: queue to the main thread, synchronous calls inside a handler, timers, background work posting its result, speech callbacks, a nested pump, and the watchdog's cancel. What it lacked is one stage: NVDA keeps raw events in buffers apart from its event queue and decides at a pump, over the whole batch and with calls into applications, which of them become events. The same stage carries menu ends and the fake focus, the menu start, the limiter's caps and its exemption for the focus, show and hide cancelling each other, the desktop switch, mouse moves, the Java bridge's queue, and braille's end-of-cycle update. This design gives Core that stage, as NVDA has it, rather than a rule per feature in the queue.

- MSAA tells wait in one record, the unsorted events, with the pump's due: a focus, a key or a key's speech cut asks for a pump at once, anything else within 10 ms, counted from the request when Core is idle and from the round's end when it is busy, as NVDA's `requestPump` and `Notify`. A round starts only at a pump.
- At a pump, a machinery job drains the unsorted events: #3831's deferral first, then the limiter's flush, acceptance by window facts read live, the run tried newest first with calls, all under one deadline; the reducer queues what it chooses at the back, writing the last queued focus as `queueEvent` does.
- Any job may drain inside its own turn, `cx.drain`, with or without running the queue, so every `processPendingEvents` caller is one line. The front never has two requests out.
- A job may sleep, `cx.sleep`, as NVDA's main thread does, so each of NVDA's loops reads as written. The caret wait is `_hasCaretMoved` line for line: a key test, a drain, a focus test, an event test, one read of the caret through the outpost each pass, the bound judged from Core's clock, and a 10 ms sleep after each pass from the fourth. A wait a focus ended says the unit at the caret, as NVDA.

It replaces the planned per-feature rules (replacement of MSAA entries at arrival, the `Told` version of the last queued focus, `drop_entry`, the caps, the menu slot and the mouse rule on waiting entries), the old Core's confirmation read behind a caret key, the caret watch in Core and in the outpost, and the listener's foreground hold. It reverses ADR 0003's rejection of Core polling on a new fact, that matching NVDA needs a drain between checks, within Dickson's bound of about 1 to 2 ms per round trip; the measurements that check the bound are in "The measurements". Apart from when an event reaches Core, what still differs from NVDA is in "What still differs from NVDA".

## Why Core needs NVDA's pump

The root differences between NVDA's pump and Core's queue before this design, each a difference in kind:

- Core made a job of each tell at arrival (`machinery/reducer.rs`, `Reducer::event` and `arrive`); NVDA keeps MSAA, Java and mouse input in a raw stage and decides over a batch at a pump. Every batch rule (the run, the menu slot, the fake focus's "this pump", the caps and exemption, show and hide) became, in Core, a rule over waiting entries judged at each arrival, each with edges where the order of arrivals differs from the batch.
- NVDA's batch choice makes calls into applications and falls back to an older candidate when a newer one fails; Core makes calls only from the running job (ADR 0003; design.md rule 1, 452), so a choice made at arrival cannot fall back.
- NVDA's pending counts include only queued events; Core counted every waiting entry, so MSAA input was pending earlier in Core, and a handler's test (`event_alert`'s, explorer's) and the caret watch's test saw MSAA focuses NVDA would not count yet, or would refuse.
- NVDA's batch boundary is the main thread being free plus an immediate or 10 ms request; Core's was a job's start or pause, with one boundary (the focus job's narrow watch pump) NVDA lacks.
- NVDA queues a chosen MSAA event at the drain, behind UI Automation events that arrived meanwhile; Core placed it at arrival.
- NVDA has an end of cycle (braille, the cache invalidation); Core has an end of step, which is finer.

A rule per feature in the queue was tried for the live focus slice and stopped at its second fix, a second version of a fact (`Told`) and a new drop (`drop_entry`), because it approximated a stage Core lacked.


## NVDA's pump

### The core pump: `requestPump`, `CorePump`, `PUMP_MAX_DELAY`

What it does:

- `PUMP_MAX_DELAY = 10` (`core.py` 55).
- `requestPump(immediate)` (`core.py` 1180 to 1199) acts only when no pump is pending, or an immediate one is asked while a delayed one is pending. So a delayed pump is at most 10 ms after the first request, never pushed back by later requests: a maximum delay, not a debounce.
- `CorePump.processRequest` (`core.py` 1006 to 1013) stops any timer and pumps at once for an immediate request, or starts the 10 ms one-shot timer for a delayed one. It returns at once while a pump runs (`isPumping`, 1007 to 1008): the pump is not re-entrant.
- `Notify` (1015 to 1046) runs, in order: touch, `JABHandler.pumpAll`, `IAccessibleHandler.pumpAll`, `queueHandler.pumpAll`, `mouseHandler.pumpAll`, `braille.pumpAll`, `vision.pumpAll`, `sessionTracking.pumpAll`, then `AutoPropertyObject.invalidateCaches`. A request made during the pump runs after it: an immediate one at once, a delayed one by starting its 10 ms then (1039 to 1046).
- NVDA runs on one main thread, so no pump runs while a script or event handler runs, except through `api.processPendingEvents` (below).

Who asks for which:

- An MSAA focus winEvent asks for an immediate pump; every other winEvent, the foreground included, for a delayed one (`IAccessibleHandler/internalWinEventHandler.py` 192 to 193).
- `eventHandler.queueEvent` asks for an immediate pump for `gainFocus` and a delayed one for anything else (`eventHandler.py` 60 to 67, through `queueHandler.queueFunction`, `queueHandler.py` 43 to 53).
- A script is queued with `_immediate` from the gesture, true by default (`scriptHandler.py` 241 to 253; `inputCore.py` 583); a key's speech cut likewise (`inputCore.py` 585 to 605).
- A mouse move asks for a delayed pump (`mouseHandler.py` 119 to 121).
- `callLater` queues its callable through `queueFunction` when its `wx.CallLater` fires (`core.py` 1206 to 1227), so a delayed pump follows it.

Which outcomes depend on the timing:

- Which MSAA events are judged together (the drain, below): two events within one pump's gathering compete; two in different pumps do not.
- When idle, a foreground is held up to 10 ms, so a focus arriving within that time competes with it and wins.
- After a busy pump, a delayed request starts its 10 ms only once the pump ends (1039 to 1046), so everything that arrived during the busy run, and up to 10 ms more, is gathered.

### `IAccessibleHandler`: the limiter, the drain and the focus run

The winEvent callback (`internalWinEventHandler.py` 83 to 195), before the limiter:

- drops location changes other than the caret's (93 to 100), handles a destroy at once (101 to 103), maps window 0 and some invalid windows to the desktop window (112 to 136);
- drops Excel's proxied events (145 to 150), IME menu events (157 to 163), the foregrounds of `Progman` and `Shell_TrayWnd` (164 to 172), and `MSNHiddenWindowClass` (183 to 187);
- records the foreground deferral of #3831 (173 to 182);
- adds the event to the limiter, and asks for a pump (192 to 193).

The limiter, `OrderedWinEventLimiter` (`orderedWinEventLimiter.py`):

- A focus on a menu bar's own object is dropped (59 to 62). Focus and foreground events are kept by key (event, window, object, child, thread); a repeat of a key takes a newer counter, so it moves to the newest place (63, 67). A foreground removes a focus of its key (66).
- A show removes a waiting hide of its key and a hide a waiting show (68 to 75).
- Menu start, menu end, popup start and popup end keep only the newest one of all of them, in one slot (76 to 78).
- Every other event is kept by key, the newest place winning (79).
- `flushEvents` (82 to 128) keeps the newest ten generic events per thread, `MAX_WINEVENTS_PER_THREAD` (10), except for the objects always allowed, and the newest four focus events, `maxFocusItems` (31, 115), and returns all of them in counter order.

The drain, `pumpAll` (`IAccessibleHandler/__init__.py` 1019 to 1103):

- Does nothing while the foreground deferral holds (1020 to 1021; `internalWinEventHandler._shouldGetEvents` 233 to 263, up to `MAX_FOREGROUND_DEFERS = 2` pumps, line 30). So every MSAA event, not just the foreground, waits then.
- Always allows the events of the last queued focus's own object (1025 to 1031).
- Judges `shouldAcceptEvent` for each flushed event but a caret show or hide (1038 to 1060). NVDA's comment at 1049 to 1050 says judging it in the callback instead "causes focus issues when starting applications" (#4001).
- Gathers focus and foreground events into a run. Any other accepted event first ends the run: the run is tried newest first and stops at the first that returns true (1061 to 1075). The pump's end tries the last run the same way (1087 to 1092).
- Then handles the other event: a desktop switch at once (1076 to 1077), a show (1080 to 1081), a menu or switch end kept as the possible fake focus (1082 to 1084), anything else through `processGenericWinEvent` (1085 to 1086).
- After everything, the fake focus (1093 to 1103): a menu start or popup start is handled with whether this pump had a valid focus (`processMenuStartWinEvent`, 942 to 973, which reads the menu's role, a call); any other menu or switch end, only when this pump had no valid focus, schedules `_fakeFocus` 50 ms later (976 to 1006).

What each candidate's try does, all on the main thread, with calls:

- A focus (`processFocusWinEvent` 692 to 759, `processFocusNVDAEvent` 762 to 783): the SDM child rule (706 to 720), Java (723 to 735), `winEventToNVDAEvent` with no cache (737), the list redirect through `accFocus` (741 to 759), the duplicate test against the last queued focus (772 to 778), `shouldAllowIAccessibleFocusEvent` (778 to 781), then `queueEvent("gainFocus")` (782).
- A foreground (`processForegroundWinEvent` 816 to 895): not in front, the focus within it, the same ids (835 to 867), Java (870 to 878), the object (881 to 893), then `queueEvent` (894).
- A generic event (`processGenericWinEvent` 618 to 689): a caret event is redirected to the last queued focus (635 to 667); otherwise `winEventToNVDAEvent` (669), a call, and the event goes to the existing focus instance when equal (679 to 687).

Features that rely on it: focus and foreground speech; menus (start, end, popups, the fake focus); the task switcher's end; the secure desktop (the desktop switch, 786 to 813, and `winAPI/secureDesktop.py` 35 to 70, run inside the drain, not queued); every MSAA change event's merging and flood bound; the system caret's routing to the focus.

Outcomes that depend on the drain's timing are listed under the core pump, and on its batch: only the newest valid focus of a run is spoken; a run ends at another accepted event; a menu end fakes the focus only if no focus was valid in the same pump.

### `queueHandler`: the event queue and the pump's drain of it

- One `SimpleQueue`, `eventQueue` (`queueHandler.py` 18). `queueFunction` puts and asks for a pump (43 to 53).
- `flushQueue` runs `qsize() + 1` items (61 to 69), so a pump runs what was queued before it, the raw stage's output included, and possibly one more.
- `pumpAll` first steps every registered generator once and asks for another pump while any remain (80 to 101). A grep for `registerGeneratorObject` callers in `nvda/source` finds none but `queueHandler.py` itself, so it is unused in NVDA's own code.
- The event queue merges nothing and drops nothing.

### `eventHandler.queueEvent`, the last queued focus and the pending counts

- `queueEvent` (`eventHandler.py` 46 to 68) first writes `lastQueuedFocusObject` for a `gainFocus` (`_trackFocusObject`, 173 to 183), then counts the event by name, by object and by both (51 to 57), then queues it.
- `_queueEventCallback` (71 to 89) uncounts it as it runs.
- `isPendingEvents(name, obj)` (90 to 106) reads those counts. So an event is pending only between `queueEvent` and its run. An MSAA event in the limiter is not pending until a drain queues it; a UI Automation event is pending from its arrival, since its handler calls `queueEvent` on the UI Automation thread (`UIAHandler/__init__.py` 868, 958, 1061).
- Readers of `lastQueuedFocusObject`: the UI Automation repeat test (902 to 922), the MSAA duplicate test (772 to 778), the foreground's rules (843 to 867), the limiter's exemption (1025 to 1031), the caret redirect (635), the menu start (952), the Word NetUI focus (`UIAHandler/__init__.py` 1499 to 1514).

### `api.processPendingEvents` and its callers

`processPendingEvents(processEventQueue=True)` (`api.py` 381 to 396): `wx.Yield()`, `JABHandler.pumpAll()`, `IAccessibleHandler.pumpAll()`, the cache invalidation, then, only when `processEventQueue`, `queueHandler.flushQueue(eventQueue)`. So with `False` it drains the raw stage, with its calls, and makes MSAA events pending without running anything.

Callers with `False`, each followed by a pending test:

- the caret watch, `EditableText._hasCaretMoved` (`editableText.py` 92 to 99): each retry checks `isScriptWaiting`, drains, then ends on `isPendingEvents("gainFocus")`; it also returns early on a pending caret or text change (104 to 120) and sleeps between retries (160);
- `reportSelectionChange` (`editableText.py` 474) and `script_caret_changeSelection` (487);
- `Taskbar.event_gainFocus` (`NVDAObjects/IAccessible/__init__.py` 2732 to 2736);
- Excel's selection wait (`NVDAObjects/window/excel.py` 1215 to 1241, a poll like the caret watch) and 1658, and `appModules/excel.py` 36;
- MSHTML (`NVDAObjects/IAccessible/MSHTML.py` 295 to 298).

Callers with the default `True`, which run the event queue inside the caller:

- `event_alert` (`NVDAObjects/IAccessible/__init__.py` 2033 to 2035), an event handler;
- browse mode's pass-through script (`browseMode.py` 768);
- the rich edit's handling (`NVDAObjects/window/edit.py` 1076 to 1079);
- the WebView2 refocus loop (`NVDAObjects/IAccessible/wx.py` 51 to 59);
- app modules: `miranda32.py` 184, `msimn.py` 100, `outlook.py` 144, `powerpnt.py` 1631, `winamp.py` 80, 92 and 139, `wlmail.py` 72, `mscandui.py` 133 and 143;
- the settings dialog (`gui/settingsDialogs.py` 5045).

What depends on it: the caret watch ends at a focus NVDA has judged with calls, not at any raw focus event; the Taskbar's transient focus is dropped only when a valid newer focus exists; an alert inside a pending focus is not spoken.

### UI Automation's own coalescing and how it reaches the queue

- UI Automation's client coalescing is switched on where available (`UIAHandler/__init__.py` 538 to 539, `CoalesceEvents`).
- With "enhanced event processing" on, its default (`config/configSpec.py` 310), every handler is wrapped in NVDA's rate limiter (`UIAHandler/__init__.py` 557 to 563). It keeps waiting events by a key of runtime id and event id, plus the property id for a property change, plus kind, processing and activity id for a notification (`nvdaHelper/local/UIAEventLimiter/eventRecord.h` 34 to 93), the newest replacing an older one and taking its place at the back (`rateLimitedEventHandler.cpp` 30 to 62), and a flusher thread emits the batch to NVDA's Python handlers (65 to 100, 245 to 260). It is not tied to the core pump: it coalesces only while the flusher is busy with the batch before.
- The Python handlers then judge at arrival, with calls, and call `queueEvent` (`UIAHandler/__init__.py` 758 to 868 for automation events, 975 to 1061 for property changes, 874 to 958 for focus). One of them judges the event queue's pending counts at arrival: a menu-opened event is dropped while a focus is pending (772).
- So UI Automation events have no raw stage on the main thread: they are queued as they arrive, and wait in the event queue for the next pump (a delayed one unless a focus).

### `callLater` and `wx` timers

- `core.callLater` puts the callable through the event queue when its timer fires (`core.py` 1206 to 1227), so it runs in queue order, and never while the main thread is busy.
- `wx.CallLater` used directly runs its callable outside the event queue, between pumps: braille's message timeout and auto scroll (`braille/brailleHandler.py` 730, 757), browse mode's search clear (`browseMode.py` 1710), the virtual buffer's load progress (`virtualBuffers/__init__.py` 558), the debounce helper (`utils/debounce.py` 54 to 63, which restarts a pending timer), and the mouse shape report (`mouseHandler.py` 50 to 58, restarted on each change).
- `browseMode.py` 1804 to 1806 and `cursorManager.py` 156 to 158 say why they use `core.callLater`: a `wx.CallLater` callback that yields could start the pump inside itself.
- Pump-related `callLater`s: the fake focus, 50 ms (`IAccessibleHandler/__init__.py` 988); the return to the user's desktop, 200 ms (796); the virtual desktop name, 250 ms (`eventHandler.py` 347).

### Other event families with limiter or coalescing rules

- Typed characters: queued by `queueEvent("typedCharacter", focus)` from the keyboard hook thread, with the focus read there (`keyboardHandler.py` 327 to 355), or from the in-process helper (`NVDAHelper/__init__.py` 672 to 675), or the console handler (`winConsoleHandler.py` 186). A delayed pump; no merging. `EnhancedTermTypedCharSupport` holds characters until the next text change or a flushing key (`NVDAObjects/behaviors.py` 572 to 620).
- Live regions: an MSAA `liveRegionChange` (`internalWinEventHandler.py` 58) is a generic limiter event, merged by key and capped per thread; a UI Automation one passes the rate limiter, then `_shouldAllowUIALiveRegionChangeEvent` (`UIAHandler/__init__.py` 857). The handler speaks the name read at its turn (`NVDAObjects/__init__.py` 1238 to 1252).
- Name, value, description and state changes: limiter merging by key for MSAA, by element and property for UI Automation; the handlers read the property at their turn (`NVDAObjects/__init__.py` 1403 to 1419).
- Caret events: the console queues one only if none of that object is pending (`winConsoleHandler.py` 169 to 170); Word's text change queues a caret only if none is pending for it (`NVDAObjects/UIA/wordDocument.py` 1060 to 1061). Both judge pending by object at arrival.
- Mouse: the hook records the newest position and asks for a delayed pump (`mouseHandler.py` 109 to 123); `mouseHandler.pumpAll` acts on it once per pump, after the event queue (277 to 282).
- Braille: region updates are put in a set (`braille/brailleHandler.py` 849, 949, 962) and written once at the end of each pump (`braille/__init__.py` 30 to 32; `brailleHandler.py` 856 to 890).
- Java: the bridge's callbacks queue into `internalFunctionQueue`, bounded at 1000 with the oldest evicted (`JABHandler.py` 547 to 592), drained at each pump before the MSAA drain (1244 to 1246).

## The requirements

Each is a behaviour of NVDA's, cited, that the mechanism must give exactly, or a rule of Core's that must survive, with its reason.

**The pump's timing.**

- Immediate and delayed requests. A pump is asked for at once by an MSAA focus (`IAccessibleHandler/internalWinEventHandler.py` 192 to 193), a queued focus event (`eventHandler.py` 66), a script (`scriptHandler.py` 252) and a key's speech effect (`inputCore.py` 583 to 604, `_immediate` defaulting to true); every other request is delayed: other WinEvents, other queued events, `queueFunction`'s default (`queueHandler.py` 43 to 53) and therefore `callLater` (`core.py` 1204 to 1227). A delayed pump runs at most `PUMP_MAX_DELAY`, 10 ms, after its timer starts (`core.py` 55, 1013); an immediate request stops it and pumps now (1005 to 1011). Later delayed requests do not move it (1190 to 1199): a maximum, not a debounce.
- A delayed request made while a pump runs starts its timer when that pump ends: `processRequest` returns while `isPumping` (1006), and `Notify` calls it again at its end for a delayed request still pending (1047 to 1048). So the 10 ms are counted from the request when NVDA is idle, and from the pump's end when it is busy.
- One pump at a time. A pump runs only when the main thread is free, is not re-entrant (1006), and drains the raw stage before it runs the queue (1025 to 1027); the queue's run takes `qsize() + 1` items (`queueHandler.py` 61 to 69). An immediate request made during a pump pumps again after it (1042 to 1046).

**A drain's batch.** NVDA's WinEvent hook is out of context (`internalWinEventHandler.py` 217, flags 0), so its callback runs on the main thread only when that thread handles messages. `processPendingEvents` calls `wx.Yield()` before it drains (`api.py` 389), and the pump runs from the message loop. So a drain takes, as one batch, everything delivered since the previous drain, and the batch rules (the limiter, the run newest first) apply across it: a list's focus F1 and its item's focus F2 1 ms apart are one batch, and only F2 is tried unless it fails.

**The drain.** `IAccessibleHandler.pumpAll` (1019 to 1103) over the limiter's flush (`orderedWinEventLimiter.py` 82 to 128):

- It does nothing while a foreground event's window is not yet the foreground window, asking for a delayed pump instead, at most twice (`_shouldGetEvents`, `internalWinEventHandler.py` 233 to 263, `MAX_FOREGROUND_DEFERS = 2` at line 30; the deferral begins in the callback, 164 to 182). This is #3831.
- Acceptance with live reads at the drain (`eventHandler.py` 481 to 599): the window's class and process (491, 494), its parent's class (518), the desktop window (529), the active window (`GetGUIThreadInfo`, 535 to 537), the foreground (540), root owners (544 to 546), `IsChild` relations (549 to 552) and topmost styles (557 to 562).
- Focus and foreground events gathered into a run that any other accepted event closes; the run tried newest first; the first valid candidate ends it, the older ones skipped.
- A candidate is valid by calls (`processFocusWinEvent` 692 to 759, `processFocusNVDAEvent` 762 to 783, `processForegroundWinEvent` 816 to 895). In `processFocusNVDAEvent`, a candidate that repeats the last queued focus (`isDuplicateIAccessibleEvent`, `NVDAObjects/IAccessible/__init__.py` 863 to 872, false whenever the last queued focus has a child id above 0) returns true without being queued: it is valid, ends the run and stops the fake focus. A candidate neither of whose own states nor any ancestor's has the focused state is refused (`shouldAllowIAccessibleFocusEvent`, 874 to 892).
- The desktop switch handled in its place inside the drain; menu events kept as the fake focus; other events through `processGenericWinEvent` (618 to 689), whose caret redirect sends an MSAA caret event to the last queued focus unless that focus is a UI Automation Word document or an IAccessible2 object (635 to 667).
- After the loop, the last run, then the menu start with `validFocus`, or the fake focus when no focus was valid.
- The limiter, exactly: a focus on a menu bar's own object is dropped (59 to 62); focus events keyed by event, window, object, child and thread, the newest counter winning (63 to 64); a foreground removes the focus event of its key and is then added to both the focus cache and the generic cache, each with its own counter (65 to 67, falling through to 79), so it can come out of the flush twice; a show removes a waiting hide of its key and a hide a waiting show, each then added itself (68 to 75); the newest menu event of the four kinds in one slot for the whole desktop (76 to 78); at the flush, the menu slot uncapped (93 to 95), generic events newest ten per thread except for the always-allowed objects (99 to 112), focus events the newest four (113 to 116), all in counter order.

**Each drain has one deadline.** NVDA's watchdog is told the core is alive at a pump's start and at `processPendingEvents`'s (`core.py` 1021; `api.py` 388). If the core stays busy past 0.5 s with the foreground thread frozen or the user moved to a system menu, or past 10 s otherwise (`watchdog.py` 133 to 145, 206 onward), it cancels every call from then until the core is alive again (76 to 81, 178 to 198). So a slow candidate eats the time of the candidates after it in the same drain.

**The last queued focus and the pending counts.** `queueEvent` writes the last queued focus and the counts as the event is queued (`eventHandler.py` 46 to 68, 173 to 183); the counts include queued events only (90 to 106).

**The fake focus.** `callLater(50)` from the drain, judged at its turn against the focus object's identity (`IAccessibleHandler/__init__.py` 976 to 1006, 991 to 993).

**The desktop switch.** Handled inside the drain in its place among the events (1076 to 1077): the secure desktop clears the modifiers, cancels speech, says "Secure Desktop" and sets the focus object to a sleeping object (786 to 806; `winAPI/secureDesktop.py` 35 to 70), before any queued event runs; the user's desktop queues its focus 200 ms later (796, 809 to 812). Dickson's ruling stands: it becomes a queued focus that ends a caret wait as any focus does (design.md 527).

**The caret wait's retry loop** (`editableText.py` 86 to 161). On each retry, in this order: return if a script waits (94); drain without running the queue (96); return "moved, no position" if a focus is pending (97 to 99); within 60 ms of the start, take a pending caret or text change as evidence and read the caret (101 to 120); read the caret and compare its bookmark (121 to 137), and after 30 ms the word (138 to 149); stop once the elapsed time reaches the bound (150 to 152); sleep 10 ms, except on the first three retries, which spin (153 to 161). After it, the script says the unit at the caret unless a script waits, reading the caret afresh when the wait returned no position (`_caretScriptPostMovedHelper`, 165 to 179): a wait a focus ended still says the unit, then the focus runs.

**Nested drains, at every caller.** `processPendingEvents(processEventQueue)` drains the Java bridge and the MSAA stage, with their calls, and runs the event queue only when its argument is true (`api.py` 381 to 396):

| NVDA caller | What it does | What Core must give |
|---|---|---|
| The caret wait (`editableText.py` 86 to 161) | The retry loop above | A drain before each check, with each check's batch what arrived since the last drain |
| `Taskbar.event_gainFocus` (`NVDAObjects/IAccessible/__init__.py` 2732 to 2736) | Drain, then return if a focus is pending | A drain inside the focus job, then the pending test |
| `reportSelectionChange` (`editableText.py` 474) | Drain, then read the selection | A drain inside a command before a read |
| `script_caret_changeSelection` (`editableText.py` 480 to 489, the test at 487) | Send the key; return if a script waits or a focus is pending; no drain of its own | The pending tests alone, which exist (`Queue::focus_waits` and `Queue::command_waits` in `queue.rs`) |
| `event_alert` (`NVDAObjects/IAccessible/__init__.py` 2033 to 2035) | If a focus is pending, run the whole pump, then judge the focus ancestors | A full nested pump inside an event handler |
| Excel's selection wait (`NVDAObjects/window/excel.py` 1215 to 1226), its dropdown wait (1653 to 1662) and its cell edit's redirect (`appModules/excel.py` 34 to 40) | A poll that drains on each retry and stops on a pending focus or a waiting script | The caret wait's form, for a later phase's poll |
| MSHTML's line by key presses (`NVDAObjects/IAccessible/MSHTML.py` 295 to 298) | Send a key, drain, read a bookmark, twice | A drain inside a command between a key and a read |
| Browse mode's pass-through (`browseMode.py` 768), the rich edit (`NVDAObjects/window/edit.py` 1076 to 1079), the WebView2 refocus (`NVDAObjects/IAccessible/wx.py` 51 to 59), the app modules and the settings dialog listed under "`api.processPendingEvents` and its callers" | Run the whole pump inside a script | `cx.drain(Drain::Flush)`, `run_pending` before this design |
| Say-all (`speech/sayAll.py` 364) | No drain: queues its next line so that a key can stop it | A job queued at the back, which `cx.queue` gives, under the delayed pump like any other queued function |

**Core's rules that must survive, and why.**

- One front: only the front entry has an entry-owned request out (design.md rule 1, 452), so every fact a request answers is judged in input order.
- Jobs wait only through `cx.ask` and the approved waits, and each wait takes `&mut self`, so a job has one wait at a time and cannot join two (design.md 417, 423 to 438).
- No fact is carried across a wait (rules 3 and 4, design.md 454 to 465): fact types are `!Send`, and the world-change check catches a value carried across one.
- One ending per request (rule 5, design.md 466 to 471): a ticket resolves once, so no answer is lost or given twice.
- Checkpoints are the entry's start plus the inputs since (rule 6), so a paused entry replays.
- Kinds are given by the reducer (rule 7), so a feature cannot get its effect on other jobs wrong.
- Rounds: nothing replaces what a pump waits for, and a stream of replacements never starves a queued job (design.md 495 to 499).
- "Run what's pending" nests (design.md 419).
- The narrow watch pump of ADR 0003's narrow ordering rule (design.md 421), the focus job's alone.
- Input is taken at once and applied in turn (design.md 522 to 529); the held keys are reset at a desktop switch's arrival (`Shared::event` in `reducer.rs`).
- Blocking work ends through one ticket (design.md 440 to 445).

## The old counterparts, mapped

The current Core (legacy:old/verbatim-core) approximates the pump without one. Each of its inputs and outputs, and what replaces it:

| Old behaviour | Where | Under this design |
|---|---|---|
| MSAA focus and foreground entries merged into runs tried newest first, a run ended by an accepted MSAA entry | legacy:old/verbatim-core/src/event_queue/limiter.rs 1 to 21, 161 to 289; tests `focus_and_foreground_tells_join_one_run_tried_newest_first_across_other_entries`, `an_accepted_msaa_tell_ends_a_run_and_a_refused_one_does_not`, `a_repeated_candidate_moves_to_the_newer_place_in_its_run` (`limiter_tests.rs` 440 to 485) | The drain's run over one batch; each test becomes a unit test of the drain over a batch |
| `FOCUS_CAP` 4 and `THREAD_CAP` 10 on waiting entries, the last focus exempt, a foreground dropped only when neither cap keeps it | `limiter.rs` 23 to 27, 290 to 403; tests at `limiter_tests.rs` 510 to 641 | The limiter's flush caps, with the foreground's two copies as NVDA keeps them; the same tests over the flush |
| `PUMP_WINDOW_US`, 10 ms by arrival times, standing in for a pump | `limiter.rs` 28 to 33; tests at 526 to 587 | Removed: the real pump decides what is one batch; the window tests become "events of different pumps are not capped together" |
| The menu slot, newest menu entry, moved once behind the runs | `limiter.rs` 404 to 425; tests at 642 to 676 | The limiter's one desktop-wide slot, handled after the drain's loop as NVDA |
| A show removes a waiting hide and the reverse | test at `limiter_tests.rs` 677 | The limiter's add, the newer one then added itself |
| Merges of waiting entries of one key | tests at 367 to 439 | MSAA: the limiter's caches; UI Automation: `Kind::replaces`, unchanged |
| A foreground ending waiting entries outside it, with a marker | test at 704 | Already removed by ADR 0003 (the marker and its companions) |
| One menu-end check per pump window | legacy:old/verbatim-core/src/focus/menus.rs 114 to 128 | One fake focus per drain, from the menu slot |
| The approved difference "MSAA menu events in one flush": a newest popup start kept per application | `docs/parity/backends.md` 88 to 96 | Matched: one slot for the whole desktop, as NVDA; the parity entry ends |
| The approved limit of 10 ms grouping by arrival | ADR 0003 223 ("For the dialog: ok") | Matched: NVDA's own grouping, by its load, with the delayed request timed as "The requirements" says; the limit ends |
| A hidden dialog's focus read postponed to its show | legacy:old/verbatim-core/src/focus/shown.rs 1 to 13, under the same ruling | Not part of the pump. It answered the grouping difference; whether NVDA's grouping alone gives the Import a Theme dialog's speech needs a capture of that dialog. Dropped by Dickson's ruling (2026-12-09): the rewrite matches NVDA and reads a hidden dialog's focus when its event is processed; [the live focus design](live-focus.md) records it (its section 4) |
| Confirmation of an MSAA focus behind a caret key by a read of its facts | `books/dev/src/explanation/design/key-holding.md` 56; `books/dev/src/reference/performance.md`, "A caret key's starting read and watch"; end to end `stale_focus_behind_a_caret_key` (`crates/verbatim-e2e/src/registry.rs` 454); stand-in legacy:crates/mockapp/tests/focus_reports.rs 733 | The drain at each retry of the caret wait, NVDA's rule; the scenario stays and must pass |
| The held keys reset at a desktop switch's arrival | `Shared::event` in `crates/verbatim-core-rewrite/src/machinery/reducer.rs` | Kept at arrival, before the tell enters the unsorted events: the keys were not for the desktop in front, as NVDA clears its modifiers |
| The listener's 20 ms foreground hold, #3831 | verbatim-listener-logic-rewrite's foreground.rs (removed) 11, 15 to 80 | Replaced by NVDA's deferral in the drain, approved |

## The design: the drain as a wait of the running job

NVDA's model: one main thread, where the pump at the top and `processPendingEvents` inside a script run the same `pumpAll`. Here the drain is one machinery function run inside whichever job asks for it, as one of Core's approved waits. The top-level pump is a machinery job whose body is that drain. A nested drain runs inside the caller's own turn: its asks are the caller's asks, made one at a time like any other, its output joins the back of the queue, and the caller goes on afterwards. Nothing preempts a job, and the front never has more than one request out.

### The records

One value in `Queue`:

```rust
pub(crate) enum Pump {
    Idle,                                        // no pump asked for, nothing unsorted
    Asked { by: By, unsorted: Unsorted },        // a pump is due
}
pub(crate) enum By {
    Now,                                         // an immediate request
    At(Due),                                     // a delayed request made while the queue was free: its timer's ticket
    AfterRound,                                  // a delayed request made while a round ran: 10 ms from its end
}
pub(crate) enum Unsorted {
    Empty,
    Heard { of: PeerGeneration, limiter: Limiter, defer: Defer },   // the MSAA tells of one listener generation
}
pub(crate) enum Defer {
    None,
    Until { window: WindowId, tries: DeferTries },   // #3831: a foreground's window not yet in front
}
pub(super) enum Round {                          // replaces `Queue::round: EntryId`
    Open { last: EntryId },                      // the current round's last id
    Claimed { last: EntryId },                   // entries joined while nothing ran, claimed for the round the coming pump begins: none is replaced meanwhile
    Pumping,                                     // the pump job is the front: the round closes at its end
}
pub(super) enum Placed { Back, Front }           // on each `Waiting`: where it joined
```

`By::At` holds a `Due`, the timer's ticket, as the half-second check keeps its next check (`reducer/check.rs` 40 to 48): dropping it cancels the timer, so a pump that runs early, at an immediate request, leaves no timer behind. `AfterRound` holds no timer; the round's end turns it into `At` with a new ticket.

`Idle` with unsorted events cannot be written, as `addEvent` is always followed by `requestPump` (`internalWinEventHandler.py` 192 to 193). `DeferTries` holds 0, 1 or 2 and no other value. `Limiter` is NVDA's limiter, given below under "The limiter".

### What asks for a pump

Every arrival, as NVDA: an MSAA tell entering the unsorted events (immediate for a focus, delayed otherwise); a UI Automation focus entry, a key's command entry and a key's speech-cut job (`Shared::pressed` in `reducer/presses.rs`), each immediate; every other entry that joins, a due's job and a job a job queues included, delayed. An immediate request sets `By::Now`. A delayed one, from `Idle`, sets `By::At(now + 10 ms)` if nothing runs and `By::AfterRound` if a round runs; it never moves a due already set. When a round ends with `AfterRound`, it becomes `At(end + 10 ms)`.

The sequence that shows the rule: Core busy with a job until 50 ms; an MSAA foreground FG at 10 ms; an MSAA focus F at 55 ms. NVDA: FG's delayed request finds the pump running, its timer starts at 50 ms for 60 ms; F's immediate request pumps at 55 ms; FG and F are one batch; F, the newest, is valid; FG is skipped. Only F is spoken. Timing from the request would have drained FG alone at 50 ms and spoken both.

### When a round starts

Only at a pump: when nothing runs and nothing is paused, and the pump is `Asked` with `By::Now` or its `Due` fired. The pump sets `Pump::Idle`. If the unsorted events were `Heard`, the pump job becomes the front and the round becomes `Round::Pumping`, which is how the reducer knows the front is the pump job; when that front ends, the round becomes `Open` with the last id given then, so it holds what the pump queued and what joined while it ran, as `flushQueue` counts after the drain. An entry that joins while nothing runs is claimed for the coming round at its join, `Round::Claimed { last }`, so nothing replaces it before the pump begins that round. Otherwise the round becomes `Open` at once, as `Queue::next` sets it today (`queue.rs`). A `Flush` begins a round as `run_pending` does today, after its drain. An immediate request made while a round runs makes the next pump run as soon as the round ends, as NVDA re-pumps (`core.py` 1042 to 1046).

The whole pump is delayed, not only the drain. A drain-only delay gives a different order: with Core idle, a UI Automation name change at 0 ms, an MSAA show at 5 ms and a UI Automation focus at 12 ms. NVDA runs the name change and the show at its 10 ms pump and the focus at 12 ms. With only the drain delayed, the focus's immediate request at 12 ms drains the show behind the focus.

Entries waiting for a pump are not merged. `Queue::replace` replaces only entries past the current round (`queue.rs`). An entry that joins while nothing runs and the pump is not yet due is claimed for the coming round at its join (the round becomes `Open` with its id), as today an idle queue begins its round at once (`Queue::next` in `queue.rs`), so the delay adds no merging. While the round is `Pumping`, nothing is past it, so nothing is replaced: what joins then is part of the round the pump closes. What merges is what merges today: UI Automation entries that join while an `Open` round runs, standing for NVDA's UI Automation rate limiter (design.md 495 to 499). MSAA entries the drain queues carry no merge key, since NVDA replaces nothing once an event is queued (`queueHandler.py` 61 to 69).

The pump job needs no kind of its own. `Round::Pumping` holds the one fact the reducer needs about it, that the round closes at its end, so rule 7's kinds are unchanged and no `Kind::Pump` is added. Only the reducer starts the pump job, and only at a pump.

### The drain as a wait

`cx.drain(Drain::Only)` and `cx.drain(Drain::Flush)`, NVDA's `processPendingEvents(False)` and `(True)`:

- `Only` first judges the deferral. When `Defer::Until` is set, it reads the foreground window (`Shell::ForegroundWindow`, an existing work kind, `machinery/work.rs` 28 to 29); if that window is not yet in front and fewer than two tries were counted, it counts one, asks for a delayed pump and returns, taking nothing, as `_shouldGetEvents` returns before the limiter is flushed (`internalWinEventHandler.py` 233 to 263; `IAccessibleHandler/__init__.py` 1020 to 1021). The events stay where they are, and tells that arrive meanwhile join the same limiter as NVDA's `addEvent` does, so nothing is put back and nothing merges twice. The count is in `Unsorted`, so a nested drain and the pump's drain count against the same two tries, as NVDA's `_foregroundDefers` is one global for both callers of `pumpAll`. Otherwise it takes the unsorted events whole, leaving `Unsorted::Empty` and the pump's due as it was, as `processPendingEvents` leaves `_pump.pending`.
- Its deadline: a drain starts a chain of requests at its own start, and the caller goes on in that chain after it, as NVDA's watchdog is told the core is alive at `processPendingEvents` and at a pump's start and counts every later call from there (`api.py` 388; `core.py` 1021). Its blocking work ends a chain by today's rule (`Waits` in `queue/run.rs`; `take_work` sets `Nothing { chain: None }`, 164 to 168), so after each of its works the drain sets the chain back to the drain's start, one machinery-only call, `Cx::chain_from(start)`, which only the drain makes. No chain of the caller's is saved and put back, so no held value is added. The difference from NVDA's `alive()`: NVDA's watchdog acts on the core as a whole after 0.5 s in a frozen foreground or a system menu and after 10 s otherwise, cancelling every call until the core is alive (`watchdog.py` 76 to 81, 133 to 145, 178 to 198, 206 onward); Core ends one chain's requests at `HANDLING_DEADLINE` and ends a request to a window the user has left at the half-second check (`reducer/check.rs` 150 to 175). That is ADR 0003's ruled model for frozen applications ("A frozen window"), which this design does not reopen: what is said differs only while an application hangs.
- A failed ask is that candidate's false; the drain never fails its caller and returns nothing. What it chooses it hands to the reducer as `Drained` ("The drain's output has a kind", below), which joins it at the back and writes the last queued focus at a focus's join.
- Its reads of Core's state, the last queued focus and the unsorted events, are machinery reads made afresh before each use and kept out of the caller's read set (`cx.rs` 165 to 175), so the world-change check does not judge the caller by them; the drain is a wait, so the caller's own reads before it are judged as before any wait.
- `Flush` is `Only` followed by today's `run_pending` pause (`cx.rs` 553 to 558), which keeps counting the time other jobs run in the pause into the paused job's `running_others_us` (`Asks` in `queue/turn.rs` and `Queue::resume` in `queue.rs`), logging's figure. It replaces `run_pending`, and takes a `MayFlush` token that the machinery makes only for a command's job (from its `Pressed`) and an event's job, so the focus job and the pump job cannot call it. Today only a command's job pumps (design.md 439, Claude, 2026-12-05); event jobs are added for `event_alert`.

### Window facts read at the drain, as NVDA

NVDA reads them in `shouldAcceptEvent` for each event in turn, so an event judged after a run's candidates were tried is judged by reads made after those calls (`IAccessibleHandler/__init__.py` 1052 to 1092). The drain reads them through one new blocking work kind, `Shell::Acceptance { windows }`, in segments: one work for every remaining event's window, with the foreground and the active window (`GetGUIThreadInfo(0)`); it judges the events in order until one closes a run; it tries the run's candidates; then one more work reads the remaining events' facts again. So a drain makes one work, plus one per run it tries, and events between two sets of calls are read with no call between them, as in NVDA's loop. The facts per window: its class, process, parent's class, root, root owner and the topmost styles of it and its root, and whether it is the foreground or a child of it; all user32 reads of window handles, which Core's shell can make from its own process. The listener's facts at delivery are kept only for what they are already used for, the tell's routing and the callback's drops (`crates/verbatim-listener-logic-rewrite/src/lib.rs` 170 to 238); acceptance judges the drain's reads alone. Core's shell answers the work inline on Core's thread, `verbatim-core`, as it answers its check's hang and in-use reads (`crates/verbatim-core-shell/src/windows.rs`), since every read is a user32 read of a window handle that sends no application a message. Cost per work: no hop and no wake beyond the step's own, and about 17 to 19 µs per window by the listener's measurement of the same reads (`books/dev/src/reference/performance.md` 558 to 560). A drain with nothing unsorted reads nothing.

### The drain's failures

Each ends in one logged fate:

- A window gone by its read: the work answers that window `Gone`, and its events are dropped, logged `Dropped(WindowGone)`, as NVDA's object for an event of a destroyed window is not made and the event goes no further (`processGenericWinEvent` and `processFocusWinEvent` return when `winEventToNVDAEvent` gives nothing, 671 and 738).
- The acceptance work not started by its `not_after` (design.md 440 to 445): Core was past its due before the shell's worker took it. Every event of the batch not yet judged is dropped, logged `Dropped(Unread)`. Acceptance work is not given up when the user leaves the focus's window, since it is about no window the user is in; only its `not_after` ends it.
- `WorkFailed::Failed`: user32's reads of a window that exists do not fail, so this is a defect, logged `Defect` with the batch dropped as above.
- A candidate's failed ask: that candidate's false, as before; the drain's due passed: every later candidate false, logged `Refused(Due)`.

### The desktop switch at the front

A `Drained::DesktopSwitch` joins with `Placed::Front`, ahead of every waiting entry. `Queue::next` begins a round when the entry it takes is past the current one (`queue.rs`); a front-placed entry would then sweep every entry that joined after the round into a new round. So `next` never begins a round for a `Placed::Front` entry, and a paused job's `Runs` take it as part of its round, since NVDA handles the switch inside the drain, before the queue and outside any count of it. In the pump job's drain it runs right after the pump job, inside the round the pump closes; in a `Flush`, ahead of the round's other entries; in a nested `Only`, next, when the caller's job ends.

### The caret redirect's exclusions, judged where NVDA judges them

NVDA's `processGenericWinEvent` turns an MSAA caret location change or show into a `caret` event on the last queued focus, and drops it instead when that focus is a UI Automation Word document or an IAccessible2 object (`IAccessibleHandler/__init__.py` 634 to 667). It judges the last queued focus object as it stands at the drain, by its NVDA class, which was fixed when the object was made. Core therefore records, when a focus joins, the one fact the drain needs: `QueuedFocus` carries `caret: CaretTarget`, `Takes` or `IgnoresWordDocument`. The drain reads it and sends the caret event to the focus or refuses it there, as NVDA; with no last queued focus it is refused. The event sent to the focus is an event job that, at its turn, runs on the committed focus: every focus queued before it has been committed or refused by then, so that is the last queued focus unless its commit failed, and with no committed focus whose node is found it is dropped and logged (`Dropped::NoFocus`).

| Exclusion | NVDA's test | Facts about the last queued focus it needs | Held by Core before this design | Cost to hold |
|---|---|---|---|---|
| A UI Automation Word document | `isinstance(focus, WordDocument)` (`IAccessibleHandler/__init__.py` 649), the class chosen when the object was made: it offers the text pattern (`_TextInfo` is `UIATextInfo` when `UIATextPattern` is set, `NVDAObjects/UIA/__init__.py` 1802 to 1804); its UI Automation class name or its window's class is `_WwG`, or its automation id starts with `UIA_AutomationId_Word_Content` (1265 to 1268); its role is document (1271 to 1273) | Whether it offers the text pattern; its class name; its window's class; its automation id; its role | No. The planned `QueuedFocus::Element { token, root }` held none of them, though each is a property Verbatim already defines: `HasTextPattern`, `ClassName`, `WindowClass`, `AutomationId`, `Role` (`PropertyId` in `crates/verbatim-model/src/property.rs`) | Read with the focus tell's arrival read on the listener's check thread, where the other arrival judgements are read: four cacheable UI Automation properties in the same cache request, so no further call into the application, and the window's class from Windows with no call into it. Held as one variant of `CaretTarget` in the one `LastQueuedFocus` value: no second record and no lifecycle |
| An IAccessible2 object | `isinstance(focus.IAccessibleObject, IA2.IAccessible2)` (655 to 660). NVDA's object holds `IAccessible2` when, made at child 0, its `IServiceProvider` answered `QueryService` for `IAccessible2` (`normalizeIAccessible`, 326 to 348); at a child id above 0 it never does | Whether the object, at child 0, answers `QueryService` for `IAccessible2` | No. `QueuedFocus::Object { ids, root }` holds no such fact, and the rewrite reads nothing through IAccessible2 yet (`Ia2Read` is an empty enum, `crates/verbatim-reader-rules-rewrite/src/api_reads.rs`) | Two calls into the application, `QueryInterface` for `IServiceProvider` and `QueryService`, made by the reader in the chosen candidate's read during the drain, only for a candidate at child 0, so no round trip of Core's is added; none at a child id above 0. Held as the other variant of `CaretTarget`. If the request list cannot carry the test as a property read, it needs a new step kind, which is Dickson's ("Who decides" item 4) |

A UI Automation focus that is not a Word document, and every MSAA focus, are `Takes`. The IAccessible2 exclusion is not built: no reader reads `IAccessible2` yet (`Ia2Read` is an empty enum), so an IAccessible2 focus takes MSAA caret events that NVDA drops; this waits for the IAccessible2 read's phase, a port marker on `CaretTarget`. The object with the focus that the startup, the desktop's return and the fake focus queue is judged from its read, which holds the window's class, the text pattern and the role but not the element's class name or automation id, so there only Word's window class names a Word document. A desktop switch writes no last queued focus, as today.

### The limiter and the drain's choice

`Limiter`, inside `Unsorted::Heard`, is NVDA's `OrderedWinEventLimiter` (`orderedWinEventLimiter.py` 36 to 41):

```rust
struct Limiter {
    focus: Keyed,                    // focus and foreground events by (event, window, object, child, thread), newest counter wins
    generic: Keyed,                  // every other event by the same key, newest counter wins
    menu: Option<(Counter, Event)>,  // the newest of menu start, menu end, popup start, popup end; never capped
    next: Counter,
}
```

Its parts are NVDA's exactly: a focus cache, a generic cache, a single menu slot (`_lastMenuEvent`, 41, 76 to 78), and the counter. At the flush (82 to 128) the menu slot goes straight into the result with no cap (93 to 95); the generic events are kept newest ten per thread, but for the objects always allowed (99 to 112); the focus events newest four in all, with no thread cap (113 to 116); the result is in counter order. A show removes a waiting hide of its key from the generic cache and a hide a waiting show, and the newer one is then added itself (68 to 75, falling through to 79); a foreground removes the focus event of its key and is added to both caches (65 to 67, 79), so it can come out of the flush twice. A focus on a menu bar's own object is dropped at the add (59 to 62). An MSAA tell that passes the callback's drops (the listener's, `crates/verbatim-listener-logic-rewrite/src/lib.rs` 225 to 238 for the shell foregrounds) is added to the limiter by the reducer at its arrival, as `addEvent` runs in the callback (`internalWinEventHandler.py` 192). The Java queue and the mouse position are not the limiter; each becomes its own field of `Heard` when its phase ports it.

**The drain's output has a kind.** `cx.queue` gives every job `Kind::Other` (`cx.rs` 342 to 346; `Shared::queue` in `reducer/calls.rs`), and rule 7 says a job does not know its kind (design.md 474 to 476). So the drain does not call `cx.queue`. It hands, through a machinery-only call `cx.queued_event(Drained)`, a typed value the reducer classifies, as it classifies a tell in `Reducer::event` (`Shared::pressed` and `Shared::comes_to` in `reducer/presses.rs`):

```rust
pub(in crate::machinery) enum Drained {
    DesktopSwitch(desktop::Job),                      // `Kind::Focus`, joined with `Placed::Front`, no `LastQueuedFocus` change
    Event { job: lists::Job, teller: Teller, key: Option<MergeKey> },   // `Kind::Event`; an MSAA event carries no merge key
}
```

A focus is handed apart, through `Shared::join_focus`, with the rule it joins by ([live focus](live-focus.md), section 6.2).

**Each drained entry's cause.** Logging and latency gives every queued entry a cause (`logging-latency.md` 4.1). A tell's cause is made at the step it arrives in, and an MSAA tell that goes into `Unsorted` keeps it beside the tell in the limiter's entry, no new record; each `Drained` variant, and each focus joined, carries the `Cause` of the tell it was chosen from, and the reducer joins the entry with it. A tell the limiter drops or merges takes its cause with it, its decision logged under that trace. The trace is begun at the tell's own step, `Began::Event`, and `Reducer::arrive` takes the `Cause` (`reducer/arrivals.rs`), so a drained entry's cause is its tell's: its trace and the tell's arrival stamp, carried from the hook or the listener. A UI Automation focus refused or dropped at its arrival (acceptance, the repeat, the keyboard focus) logs its `Refused` or `Dropped` decision on that same trace and makes no entry ([the live focus design](live-focus.md), section 6.2). The fake focus and every job of `cx.queue_after` or `cx.run_ahead_after` begin their own trace, `Began::Core` at their timer's step.

The pump job is machinery, not a feature, like the focus job that already calls `run_watch_pending` alone (`cx.rs` 565). `LastQueuedFocus` has one writer, the reducer, at a focus's join, which is where `_trackFocusObject` writes it (`eventHandler.py` 52, 173 to 183). The `QueuedFocus` is the chosen object's ids after the list redirect, as NVDA keeps the redirected object (`IAccessibleHandler/__init__.py` 741 to 759), with its `CaretTarget`.

**The drain's choice.** NVDA's `pumpAll`, in order: the limiter's flush; acceptance for each event in turn from the window facts read at the drain; focus and foreground events gathered into a run that any other accepted event closes, the run tried newest first with the calls NVDA makes (the SDM rule, the object made with `isUIAWindow`, the list redirect, the repeat test, `shouldAllowIAccessibleFocusEvent`, and for a foreground its rules), falling back to the next older on false; a repeat of the last queued focus is valid, ends the run and queues nothing; then the desktop switch in its place, other events through `processGenericWinEvent` with the caret redirect; after the loop, the last run, then the menu start with `validFocus`, or the fake focus when no focus was valid. The drain reads the last queued focus afresh before each candidate's repeat test, so an emptying of it at a foreground's arrival during one of the drain's asks applies to the candidates after it.

**Each candidate's fate, and its log.** Every tell that enters `Unsorted` ends in one logged decision, using the existing `Decision` variants where they fit (`reducer/decisions.rs`):

| Fate | Where | Logged as |
|---|---|---|
| A menu bar focus | the add | `Decision::Refused(MenuBar)` |
| Replaced by a newer one of its key, a show by a hide or a hide by a show, a menu event by a newer menu event | the add | `Replaced(Teller::Listener)`, as today's replacement |
| Beyond the caps at the flush | the drain | `Decision::Capped` |
| Refused by acceptance, the SDM rule, a foreground's rules, or a failed ask | the drain | `Refused(why)` |
| A candidate without the focused state on itself or an ancestor | the drain | `Refused(NotFocused)` |
| A repeat of the last queued focus: valid, not queued; ends the run, the older candidates skipped, no fake focus | the drain | `Decision::Repeat` |
| A candidate older than the one that returned true | the drain | `Decision::Skipped` |
| The drain's due passed | the drain | `Refused(Due)` for each later candidate |
| Its window gone by the acceptance read | the drain | `Dropped(WindowGone)` |
| The acceptance work not started by its `not_after` | the drain | `Dropped(Unread)` for each event not yet judged |
| A UI Automation tell whose window read broke the reader's rule, `Err(Defect)` | the arrival | `Dropped(ReaderBroke)` on the tell's trace; the reader logged its defect ([the live focus design](live-focus.md), section 6.1) |
| The acceptance work failed on a window that exists | the drain | `Defect`, the batch dropped |
| Chosen | the reducer, at its join | the entry's own log, as any entry |
| Left in `Unsorted` when its listener generation ends | the reducer's handling of the end | `Heard { of, .. }` with that generation becomes `Empty`, each tell logged `Dropped` with the end; so no record names an ended generation's tells |

The log alone tells these fates: the control plane's event stream tells only of entries that run (Dickson, 2026-12-18).

**Checkpoints.** A dump's window starts at the oldest unfinished entry's checkpoint, the entry's start plus the inputs since (design.md rule 6). The pump job's input is the batch it took, so the `Pump` value goes in the snapshot, and the pump job's batch is its entry data, as a parsed tell is today. Replay then rebuilds a paused pump job from that.

**The fake focus.** A menu or switch end held to the drain's end, with no valid focus in that drain, is logged `Decision::Faked`, and the drain asks `cx.queue_after_focus(50 ms, focus, focus::Job::fake)` about the committed focus, keeping its ticket there with `keep_for(FocusSlot::FakeFocus)`. NVDA's test is `oldFocus is not api.getFocusObject()` (`IAccessibleHandler/__init__.py` 991 to 993): the committed focus. The ticket in the committed focus is dropped by the commit of another control, and kept when the same object is committed again, which design.md rules as the counterpart of that identity test. At its turn the job reads the object with the focus as the startup focus does, puts an MSAA one through `processFocusNVDAEvent`'s tests with no force (the repeat, then `shouldAllowIAccessibleFocusEvent`, 767 to 772) and a UI Automation one through none, and joins it with no test against a focus told meanwhile, `JoinRule::Unjudged` ([live focus](live-focus.md), section 6.2). A limit: with no focus committed, or one whose node is not found, there is nothing to keep the ticket in, so no fake focus is read and `NotFocused(Late(FakeFocus))` is logged; NVDA always has a focus object to compare.

**The mouse shape.** In the drain NVDA turns a name change of `OBJID_CURSOR` into a mouse shape update (`processGenericWinEvent` 673 to 677). It becomes a `Drained::Event` for the mouse record's job when mouse tracking is built; NVDA's shape report is itself a restarted 100 ms timer (`SHAPE_REPORT_DELAY`, `mouseHandler.py` 47, 50 to 58), so only its start differs by the drain's time.

### What it changes in the approved rules

- Rule 7, "every new job joins the back" (design.md 492): two front-placed joiners, the pump job, which starts at a pump ahead of what waits, as `pumpAll` runs before `flushQueue`, and a desktop switch.
- Rounds: a round begins only at a pump; while the pump job is the front the round is `Pumping`, and it closes at the pump job's end; a front-placed entry begins no round.
- "Only a command pumps" (design.md 439): `run_pending` becomes `cx.drain(Drain::Flush)`, with the same pause, for a command's or an event's job; `cx.drain(Drain::Only)` for any job.
- The approved waits gain the drain and the sleep; a drain's chain of requests is carried on by its caller.
- ADR 0003, "Flood limiters and the merge": the limiter runs on the unsorted events, not on waiting MSAA entries; the planned caps, menu slot and mouse rule on entries are not built.
- D1 of the live focus design: an MSAA focus's call-based judgements are made at the drain, before the chosen focus is queued.
- The caret wait's rules are those of "The caret wait, ported", below.

### Latency, wake-ups, calls and size

- Latency: up to 10 ms on a non-focus, non-key entry while Core is idle, or 10 ms after a busy round's end, as NVDA.
- Wake-ups: one timer wake per pump delayed while idle, which includes non-focus UI Automation events and dues, so about one more wake of Core for each such event that arrives with Core idle; per drain with events, one shell work plus one per run tried, each answered inline with no wake of its own.
- Calls: a candidate's reads, made at the drain; replaced candidates' reads saved; an older candidate read only when a newer one fails; acceptance's user32 reads in Core's shell instead of the listener.
- Size, an estimate to report, not a gate: about 420 lines net in Core for the pump, the unsorted events, the drain and the acceptance work, before what the outpost loses with its watch lifecycle, against about 520 of NVDA's (the limiter 128, `pumpAll` 85, the core pump and `requestPump` 77, `processPendingEvents` 16, the fake focus, menu start and desktop switch 120, the foreground deferral 31, `_hasCaretMoved` 76, less what both put in the focus job). Existing code changed: `queue.rs`, `kinds.rs`, `reducer.rs`, `runner.rs`, `cx.rs`, `check.rs`, `failure.rs`, `focus.rs`, `work.rs` (the acceptance work), `features/editable_text.rs` (the unit after a focus); the outpost's watch; the listener's foreground hold.

## NVDA's waits, ported as written

Dickson's direction (2026-12-09): replicate NVDA's logic. The caret wait is not the only NVDA mechanism that waits on the main thread or relies on a delay, so Core gets one general capability for all of them, and the caret wait is ported with it.

### Inventory

Every place NVDA's main thread waits in a loop, or orders work by a delay against the pump, found in the pinned source. "Drains" means `processPendingEvents`; "pending" means `isPendingEvents`; "script waits" means `isScriptWaiting`.

| Where | Waits for | Timing | Reads each pass |
|---|---|---|---|
| The caret wait, `EditableText._hasCaretMoved` (`editableText.py` 70 to 162) | The caret's move, a script, a focus, or the bound | Four passes back to back, then a 10 ms sleep after each (`retries` from 0, sleeping once above 2, 92 and 156 to 161); bound `caretMoveTimeoutMs`, 100 ms, times `_caretMovementTimeoutMultiplier` (86 to 88), judged after each pass's reads from `time.time()` (150 to 152) | Script waits (94); drains without the queue (96); pending focus (97); while the elapsed time as of the previous pass's end is within 60 ms (0 at the first pass), any pending `caret` or `textChange` event, then the caret (101 to 120); the caret and its bookmark, a failed read leaving the loop running (121 to 137); the word at the caret once that elapsed time reaches 30 ms, for the delete scripts only (138 to 149, 340) |
| The consoles' multipliers (`NVDAObjects/UIA/winConsoleUIA.py` 374 to 376, 470, 486) | As the caret wait | Bound times 3 in Windows Terminal's two classes; in the console host times 1, or 1.5 below API level `IMPROVED` | As the caret wait; `caretMovementDetectionUsesEvents` is false in the terminal behaviour (`NVDAObjects/behaviors.py` 527 to 530), so no event test |
| Excel's selection wait (`NVDAObjects/window/excel.py` 1213 to 1241) | The selection's change, a script, a focus, or 150 ms | Four passes back to back, then a 10 ms sleep after each, as the caret wait (1235 to 1241) | Script waits; drains without the queue; pending focus; the selection |
| Excel's value wait, `_WaitForValueChangeForAction` (`excel.py` 1250 to 1261) | A value's change, or 150 ms | 10 ms sleeps | The value; no drain |
| Excel's dropdown (`excel.py` 1645 to 1662) | The dropdown, a script, a focus, or 250 ms | 25 ms sleeps | Script waits; pending focus; the dropdown; drains without the queue |
| Excel's cell-edit redirect (`appModules/excel.py` 31 to 40) | The UI Automation cell edit, a focus, or ten passes | 50 ms sleeps from the second pass | Drains without the queue; pending focus; the last focused UI Automation element, `UIAHandler.handler.lastFocusedUIAElement`, which Core does not hold: its port needs the listener's last UI Automation focus as a Core fact, planned with the Excel app module |
| Word's value wait (`NVDAObjects/window/winword.py` 1745 to 1753) and its case change (1846 to 1866) | A value's change, or 150 ms; the case change first sleeps 150 ms | 10 ms sleeps | The value |
| Word's cell move (`winword.py` 2155 to 2182) | The selection's change, a script, or 150 ms | 10 ms sleeps | Script waits; the selection |
| Java's entry (`JABHandler.py` 1164 to 1177) | The focused context, a focus, or 200 ms | 10 ms sleeps | Pending focus; the bridge's focused context |
| The WebView2 refocus (`NVDAObjects/IAccessible/wx.py` 28 to 59) | The render window, or a focus | No sleep and no bound: each miss runs the whole pump | Pending focus; the render window's search; drains with the queue. Ported as written it would busy-loop Core: each pass is a round trip to the outpost for the window search plus a drain, with nothing to wait on between them. It is ported with `cx.sleep(10 ms)` between passes and a bound of 2 s, a departure from NVDA's timing listed with the tuning knobs below; NVDA's own loop pins its main thread to one processor while the window is missing |
| The taskbar, `reportSelectionChange`, `event_alert`, MSHTML, browse mode's pass-through and the app modules of "`api.processPendingEvents` and its callers" | One drain, then a pending test or a read | None | As that section |
| The pump itself (`core.py` 990 to 1048, 1180 to 1199) | A request | Immediate, or at most 10 ms; from a busy pump's end | "The requirements" |
| `core.callLater` users: the desktop switch's 200 ms (`IAccessibleHandler/__init__.py` 796), the fake focus's 50 ms (988), the desktop name's 250 ms (`eventHandler.py` 347), the toggle key's 30 ms (`keyboardHandler.py` 742), the spelling error's 50 ms (`NVDAObjects/behaviors.py` 301), Excel's close 100 ms (`appModules/excel.py` 100), browse mode's 100 ms (`browseMode.py` 1806, 2049), the tree interceptor's 50 ms (`globalCommands.py` 2561), the console's reconnect 200 ms (`NVDAObjects/window/winConsole.py` 95) | A time, then a queued function | `wx.CallLater` then `queueFunction`, so each runs at its time plus up to the delayed pump's 10 ms, in the event queue's order (`core.py` 1204 to 1227) | None |
| `wx.CallLater` users, outside the queue: braille's message and auto-scroll (`braille/brailleHandler.py` 730, 757), browse mode's search text (`browseMode.py` 1710), a buffer's load progress (`virtualBuffers/__init__.py` 558), Excel's state change (`NVDAObjects/window/excel.py` 2315), `utils/debounce.py` 62 | A time | Runs on the main thread at its time once it is free, not through the event queue, ordered against a pending pump by which wx event came first; `wx.Yield` inside `processPendingEvents` runs it too (`api.py` 389) | None |
| Speech's callbacks and say-all (`speech/manager.py` 595, 722; `speech/sayAll.py` 364) | An index reached, speech done, the next line | Queued functions under the delayed pump | None |
| The watchdog (`watchdog.py` 47 to 238) | The core's next `alive()` | 0.5 s when the foreground thread is frozen or in a system menu, else 10 s; then cancels every call | Not a main-thread loop: its own thread |
| The mouse click's release delay (`mouseHandler.py` 333 to 341) | A time between button down and up | A sleep on the main thread | None |

Not on the main thread, so not in scope: LiveText's stabilising sleep (`NVDAObjects/behaviors.py` 475 to 481, its monitor thread), Bluetooth and Remote's sleeps, `utils/schedule.py`.

### The capability

Three parts, each a literal port of one NVDA construct:

- **A timed wait, `cx.sleep(d)`**, NVDA's `time.sleep` on the main thread. The job stays the front and nothing else of the queue runs, as nothing else runs on NVDA's main thread; the speech thread, the hook and the reducer's inputs go on, as NVDA's other threads do. Its state is one variant, `Waits::Sleep { due: Due, slept_at: Time }`, whose timer ticket's firing is its one ending; `slept_at`, the step it began sleeping, is added by this build for logging and latency's "sleeping" figure (`logging-latency.md` 4.2), with that figure's test; dropping the job drops the ticket. The world-change check treats it as a wait, so reads made before it are run again at the next call that acts. `cx.sleep` never blocks the reducer's thread: the job's future yields, the reducer emits the timer effect, and the timer's firing arrives as an input that resumes the job; the reducer keeps taking inputs meanwhile, and only the queue's other jobs wait. The form is approved: `cx.sleep` with `Waits::Sleep { due }` and `cx.now`, the sleep on a high-resolution waitable timer for that wait only, and delayed work in two kinds, `cx.queue_after` queued and `cx.run_ahead_after` direct, the direct kind built now.
- **The job's own clock, `cx.now()`**, NVDA's `time.time()`: the time stamped on the input whose step resumed the job, read from the step, not from a clock. It is not a logged read for the world-change check (design.md 462 to 463): it is the job's input from that step, as the entry's own data is, and a later step gives a later value by construction. Replay runs on simulated time, so "the same value" means the recording's stamp for that input: a replay gives each pass the elapsed time the live run had, and so the same number of passes.
- **Two kinds of delayed work**, matching NVDA's two, named by Dickson (2026-12-09): `cx.queue_after(delay, job)`: after the delay, the job joins the back of Core's queue and runs in turn, as NVDA's `core.callLater`; and `cx.run_ahead_after(delay, job)`: after the delay, the job runs as soon as no job is running, ahead of everything waiting, and inside a drain, as NVDA's `wx.CallLater`. `cx.queue_after` is today's `due_in`, renamed by the build (`crates/verbatim-core-rewrite/src/machinery/cx.rs` 481, its callers and docs, and design.md 316 to 321), a job queued at its time under the delayed pump; and `cx.run_ahead_after`'s job runs at its time at the next point where nothing runs, ordered against a pending pump by which of the two inputs came first, and run inside a drain too, as `wx.Yield` runs it (`api.py` 389), as a nested round of those jobs alone. Built with the rest of this design, so that Core's machinery covers every NVDA pattern of waits, jobs and the pump before a feature needs it; its first users will be braille's messages and browse mode's search. Its record: each direct job is `Direct { Timed { due: Due }, Ready }`, held in Core's direct table; `Timed`'s ticket firing moves it to `Ready`; a `Ready` job runs at the next point where no job runs, ahead of the waiting entries, or inside the next drain; dropping the table's owner drops its tickets. Its tests, which need no feature, each shown failing first against a reducer that runs a direct job as a queued one:
  - a direct job due while no job runs runs at its time, ahead of entries already waiting;
  - a direct job due while a job runs, which then drains, runs inside that drain as a nested round of direct jobs alone, and no waiting entry runs in it;
  - a direct job and a pump both due while a job runs run in the order of their inputs, the direct one first when its timer fired first, and the pump first when its request came first.

### The timer's resolution

 Core's shell waits on its completion port with a timeout in milliseconds (`CoreShell::wait` in `crates/verbatim-core-shell/src/shell.rs`), rounded up (`wait_milliseconds` in `crates/verbatim-process/src/overlapped/port.rs`), at the system's default timer resolution of 15.6 ms, so a 10 ms sleep there would end between 10 and about 16 ms. NVDA pins Python 3.13 (`nvda/pyproject.toml` 12), whose `time.sleep` documentation says: "On Windows 10 and newer the implementation uses a high-resolution timer which provides resolution of 100 nanoseconds" (https://docs.python.org/3.13/library/time.html), a waitable timer made with `CreateWaitableTimerExW` and its high-resolution flag; NVDA's source calls `timeBeginPeriod` nowhere. So NVDA's 10 ms caret sleeps are about 10 ms. The port: `cx.sleep` waits on a high-resolution waitable timer of its own, used for that wait only, never a process-wide `timeBeginPeriod`. Its cost: one timer handle in Core's shell, either signalled into the completion port or waited beside it; one system call to set it per sleep and none to cancel it at the job's end; and no wake beyond the sleep's own. Core's other timers keep the port's millisecond timeout.

With these, every loop of the inventory reads as NVDA's, one line per line: `cx.sleep`, `cx.read(Core::command_waits)`, `cx.drain(Drain::Only)`, `cx.read(Core::focus_waits)`, then an ask for the read.

### The caret wait, ported

Inside `send_key_then_ask`, the key's holding and the starting read stay as they are, with their fates before the loop: a key the 150 ms release already sent before it could be asked says nothing, `KeyEffect::KeySent`, and a key dropped says nothing, `KeyEffect::NeverSent` (`crates/verbatim-core-rewrite/src/machinery/failure.rs` 15 to 25; `machinery/reducer/runner.rs` 250 to 261). Only `KeyEffect::Ended` goes. Then the machinery runs `_hasCaretMoved`, `retries` counting from 0:

1. A command waits: end with no position, and say nothing (94; the helper's first test, 166).
2. Drain without running the queue (96).
3. A desktop switch was drained in this pass: end the wait and say nothing; the switch's entry, at the front, then runs and says "Secure Desktop". A focus waits: end "moved, no position" (97 to 99). The feature then runs the whole `_caretScriptPostMovedHelper` (165 to 179): if a command waits, nothing; else read the caret, and if that read fails, nothing; else the review cursor follows, the typed word is forgotten and the unit at it is said.
4. While the elapsed time, as of the previous pass's end and 0 at the first pass, is at most 60 ms, and the control uses events: if a `caret` or `textChange` event of any object waits in the queue, read the caret and end moved (101 to 120). Core's queue keeps, for an event entry, its teller and merge key only (`Kind::Event`); the test needs a new read, `Queue::events_waiting(&[Caret, TextChange])`, over the entries' event kinds, which `Kind::Event` must then carry.
5. Ask the outpost for one pass's read, every pass, ungated, as NVDA reads every pass (121 to 137): the caret's range and the comparison of its start with the starting read's, a `ComparePoints` against the baseline the outpost holds from the starting read, standing for NVDA's bookmark compare; and, for the delete scripts once the elapsed time as of the previous pass's end reaches 30 ms, the word at the caret (138 to 149). Core compares the word with the starting word.
6. Moved, or the word changed: end with this read.
7. Set the elapsed time from `cx.now()`; at or past the bound, end with this read (150 to 153). So the reads at the bound are the last pass's, by NVDA's own rule.
8. If `retries` is above 2, `cx.sleep(10 ms)` (156 to 160). So passes 1 to 4 run back to back and the first sleep follows the fourth.
9. Add one to `retries`, and go to step 1.

The bound is `caretMoveTimeoutMs`, 100 ms, times the control's multiplier: 3 in Windows Terminal's two classes, 1 in the console host, or 1.5 below its API level `IMPROVED`, a fact the console host's outpost reads once per control (`winConsoleUIA.py` 374 to 376).

After the loop, the script's speech is `_caretScriptPostMovedHelper` with the returned position: if none was returned, it reads the caret again and says nothing if that fails (168 to 172). A measurement decides whether a pass's read also carries the unit's text, saving that request at the cost of more reads per pass.

#### Each failure of a pass, and its fate

 NVDA's loop catches a failed caret read and goes on (123 to 126); the helper's read after the loop is its last chance (168 to 172).

| Failure of a pass's ask | Fate | NVDA's |
|---|---|---|
| `NotThere`, the element gone or the read refused | The pass found nothing; the loop goes on to its bound, then the helper's read, which fails the same way and says nothing. `a_wait_the_application_cannot_answer_says_nothing` is kept: its silence holds; its logged reason changes from `GaveUp(Key(Unanswered(NotThere)))` to the bound with no read | 123 to 126, 168 to 172 |
| Refused as hung, the request's due passed | End, and say nothing: the next pass and the helper's read would hang the same way | The watchdog cancels the call after 0.5 s or 10 s (`watchdog.py`); the elapsed time is then past any bound, so the loop ends, and the helper's read is cancelled too and says nothing |
| The chain's deadline passed | As refused as hung | As above |
| `Left`, the foreground left the request's window | The pass found nothing; the loop goes on, and the next pass's drain or focus test sees the focus that caused it | The read fails or answers; a pending focus ends the loop at its next pass |
| The reader's end, the outpost's generation ended | End, and say nothing: the baseline it held dies with the generation, so no later pass can compare; `GaveUp(ReaderEnded)` | NVDA's bookmark lives in its own process; its reads fail, and the helper says nothing |

#### A command during a pass's ask

Dickson's ruling (2026-12-09): A command that joins while a caret pass's ask is out cancels that ask at once, and the caret job ends silently, as step 1 would end it at the next pass. One answer path: the pass's request is the front's `Waits::CaretPass { number, began }`, the narrowed successor of `Waits::CaretWatch`; the command's join cancels the request, and the request's reply token is answered once, `Withdrawn`, which resumes the caret job to its silent end; the outpost's late result for that number is dropped as for any cancelled request. A command that joins during a sleep is seen at the next pass, up to 10 ms later, as NVDA sees it. NVDA waits on a hung call until the watchdog cancels it, 0.5 s when the foreground thread is frozen, else 10 s (`watchdog.py` 47 to 238); Verbatim does not wait. A timing difference with the same words: NVDA too says nothing for the key once a command waits. Without it, a command typed during a hang would wait for the pass's due, about 11 s, where today's withdrawn watch waits nothing.

#### What the outpost's watch takes in and gives out, mapped

| The watch's | Under the port |
|---|---|
| `CaretWait.from`, the starting selection (`crates/verbatim-protocol/src/peer/batch.rs` 634 to 636) | The baseline held in the outpost from the starting read, compared by each pass's `ComparePoints` |
| `line` and `offset`, the starting line and the caret in it | Kept for the approved rule that Backspace and Delete count a change of the caret's line (`docs/parity/text.md` 33): each pass's read carries the line for those keys |
| `word` | NVDA's `origWord`, for the delete scripts only (340), read once the elapsed time reaches 30 ms (`_hasCaretMoved_minWordTimeoutSec`, `editableText.py` 54) |
| `effect.unit`, `effect.line` (`batch.rs` 263 to 268), and `had_effect`'s selection and neighbouring-character evidence (`crates/verbatim-model/src/text.rs` 501 to 507; `docs/parity/text.md` 33, **Pending**) | Kept, beside NVDA's evidence (the caret's bookmark, the word for the delete scripts, the events within 60 ms): each pass's request also compares the selection's far end with the baseline's and reads the caret's line, so a key that changes only the selection or the characters beside the caret is said at the change. The parity note's "Pending" becomes approved at the build |
| `TORN_READS`, a read made again when the caret moved while it read | Dropped: NVDA reads once and judges that read; a read the application tears is said as read, as NVDA says it |
| `poll_us`, 10 ms, and 5 ms in the console host | `cx.sleep(10 ms)` from the fourth pass, NVDA's; the console host's 5 ms, Verbatim's own, ends |
| `bound_us`, 100 ms, times 3 in Windows Terminal | Core's elapsed against the bound, with NVDA's multipliers |
| `MIN_POLL_US` and `MAX_BOUND_US` (`batch.rs` 63 to 65), `listener_takes` (`batch.rs` 1168) for a watch's step | Go with the step |
| `events`: a caret or text-change event of the node within 60 ms brings a check forward and counts only if the caret moved (approved) | NVDA's rule in step 4. The approved difference ends unless Dickson keeps it |
| MSAA text's position-only test, a pending difference | Ends: MSAA caret events reach the queue through the drain, and step 4 counts them |
| The batch's reads after the wait, run in the outpost (`key-holding.md` 66) | The helper's read after the loop |
| An edit control's selection read again before answering (`books/dev/src/reference/performance.md`, "A caret key's starting read and watch") | Each pass's read of an edit control reads the selection and its line together |
| `Waited::Effect` and `Waited::Bound` (`batch.rs` 1373 to 1379), `KeyEffect::Ended` | The loop's own ending; `KeySent`, `NeverSent` and `Unanswered` stay |
| `AbortedBy`, `ends_watch` and rule 7's table (design.md 571, "Ending a caret watch") | Rule 7 narrows: its one wait a newer job ends is `Waits::CaretPass`, and only a command ends it; a focus or switch is seen at the next pass (steps 1 and 3). `AbortedBy` goes, the ending being the request's `Withdrawn` |
| `Waits::CaretWatch` (`Waits` in `crates/verbatim-core-rewrite/src/machinery/queue/run.rs`), narrowed to `Waits::CaretPass` for a pass's ask; the dump's arm for it (190), `give_up`'s arm for it (`machinery/reducer/check.rs` 164), `send_key_then_ask`'s `WaitsFor` (`runner.rs` 252 to 256) | A pass's ask is `Waits::CaretPass`, keeping the dump's and `give_up`'s arms and the `WaitsFor` with `Withdrawn` as the command's ending; a sleep is `Waits::Sleep` with its own dump line, "Run(sleeps)" |
| The outpost's `Request::Waiting` and `Request::Looking`, `Watch` with its poll and bound timers (`crates/verbatim-outpost-logic-rewrite/src/lib.rs` 74 to 76, 273 to 274, 337 to 338; `Watch` in `watch.rs`) | Gone: no outpost wait remains. A pass is an ordinary request |
| The outpost's `Barrier`, answered once no caret watch is out (design.md 187) | Answered between passes, since a pass leaves no outpost work. The idle report waits for Core's queue to be done as well (`docs/design/rewrite/scenarios.md` 79), and a sleeping or waiting caret job is the queue's front, so the report stays busy through the whole wait |
| design.md 131 (the outpost's worker and its watch) and 187 (`Barrier`'s list) | Lose the caret watch |
| A terminal's key, whose final read goes to the terminal's reading rules (`key-holding.md` 56) | The same, with no event test, as NVDA's terminal behaviour |
| The 150 ms release of a held key (`docs/parity/text.md`, approved 2026-11-13) and keys held behind it | Unchanged: the hook's and the reducer's timers, outside the job; a key released behind the caret key becomes a command, which step 1 sees at the next pass |
| The tests `a_caret_watch_is_the_one_wait_a_newer_job_ends`, `a_caret_watch_with_reads_after_it_is_ended_by_a_command`, `a_command_is_named_before_a_focus`, `a_caret_watch_a_resumed_job_asks_behind_a_command_is_never_sent` (`crates/verbatim-core-rewrite/src/tests/kinds.rs` 83, 143, 175, 191) | Rewritten for a pass: a command or focus that joins during a pass's ask ends the wait at the next pass; a new row, a command that joins during a sleep ends it at the sleep's end |
| `a_command_or_focus_during_the_wait_leaves_the_key_silent` (`tests/caret.rs` 81) | Splits: a command leaves the key silent; a focus now says the unit at the caret |
| The "ask 40 WaitForCaret" expectations in `tests/front.rs`, `gives_up.rs`, `requests.rs`, `review.rs` and `settings.rs` | Become the pass's read asks |
| The outpost's `crates/verbatim-outpost-logic-rewrite/tests/reads.rs` watch cases and the API matrix's verbatim-api-matrix's uia/step_wait_for_caret.rs (removed) | Replaced by a matrix case for one pass's read and comparison, run against the same applications |
| `watch_checks_cost_exactly`, `wait_polls_execute_exactly` | Replaced by a test of one pass's read cost; `starting_reads_cost_exactly` stays; `stale_focus_behind_a_caret_key` stays end to end |

#### States, and the six tables

States added: `Waits::Sleep { due, slept_at }`, one waiting state with one timer; the pass loop's own values, `retries`, the elapsed time and the starting read, held in the caret job's future, not in a record; `cx.now` adds none. `Waits::CaretWatch` becomes `Waits::CaretPass`, the same shape for a pass's ask, counted as neither. States removed: the outpost's `Request::Waiting` and `Request::Looking`; `Watch` with its poll and bound timers; `AbortedBy`; `Waited`. Waiting states: one added, two removed. Timers: one added, two removed. Lifecycles held in two places: one removed, the caret key's wait held by Core's front and the outpost's table.

| What types must hold | `Waits::Sleep` holds the `Due` whose firing is its end; a pass holds its request number as `Waits::Answer` does; the baseline is a `Held` in the outpost's arena, named in the request, never a number Core compares |
|---|---|
| States | The caret job: sending, passing (`Waits::Answer`), sleeping (`Waits::Sleep`), saying; the outpost: answering a pass, or idle |
| Order | Per pass: command test, drain, desktop switch and focus tests, event test, read, elapsed, sleep; the drain's entries join behind the caret job, a desktop switch's at the front, run when the caret job ends |
| Threads | Core's reducer thread runs the loop; the outpost's worker makes each read; no new thread |
| Lifetimes | The sleep's ticket dies with the job; the baseline dies with the job's end, a cancel, or the outpost's generation |
| Failures | The table above |
| Test tools | Core's rig with a scripted clock for the passes; the API matrix for one pass's read; the end-to-end suite's live runs, compared with NVDA's live reference, for the speech of a key in each application |

#### The desktop switch during a caret wait, a difference from NVDA

 NVDA's drain handles a desktop switch inside `pumpAll` (`IAccessibleHandler/__init__.py` 786 to 813): the secure desktop's object is set as the focus directly, no `gainFocus` is queued (`winAPI/secureDesktop.py` 68 to 70), and the return to the user's desktop comes through `callLater(200)` (796), a queued function. So a switch never ends NVDA's caret wait, which goes on to its move or bound and then says the key's unit. Verbatim keeps Dickson's ruling (design.md 527, 2026-12-03; upheld 2026-12-09): a desktop switch drained in a pass ends the caret wait, as a waiting focus does, but says no unit; it is one rule of the caret job, step 3. The switch's entry joins at the front and runs when the caret job ends. Speech: NVDA says "Secure Desktop", then the key's unit; Verbatim says "Secure Desktop" only.

#### Costs against exactness

 NVDA pays a call into the application on every pass, as the port does; what the port adds is the pipe. Per pass: a message to the outpost and its answer; two wakes of the outpost's root thread, at the request and at the worker's result; a wake of the outpost's worker; a wake of Core at the answer; and from the fourth pass a wake of Core at the sleep's end. With a round trip of about 1 ms, a key that moves nothing makes four passes back to back and then one about every 11 ms: about 13 passes in a text field at 100 ms, about 18 in the console host at 150 ms, and about 30 in Windows Terminal at 300 ms, its worst case, about 150 thread wakes for that key. Keeping the selection and neighbouring-character evidence adds to each pass's request one more `ComparePoints` call into a UI Automation application, for the selection's far end (none in a classic edit control, whose pass already reads both ends), and, for keys other than Backspace and Delete, one line read, in UI Automation a range expanded to its line and its text; no message or wake is added. A key seen at the first pass pays one request more, the helper's read of the unit, unless the pass carries it.

The new fact that answers ADR 0003's rejection of Core polling (line 211, under Dickson's "we want to minimize core traffic", line 45): NVDA drains its MSAA events between checks and judges a pending focus there, and that drain needs Core's own facts, the unsorted events, the last queued focus and the queue, which an outpost cannot see; so a wait that matches NVDA cannot run beside the application. The rejection weighed only the round trips.

#### Dickson's rulings on the per-pass cost (2026-12-09)

- Core needs an equivalent of NVDA's sleep in a job, since other functionality needs it too ("Inventory"): the timed wait is approved as a capability of jobs, with its form, `cx.sleep` with `Waits::Sleep { due, slept_at }` and `cx.now`, `slept_at` added for logging's "sleeping" figure.
- A round trip to the outpost per retry is acceptable if it costs about 1 to 2 ms. If the measurement shows more, the traffic is reduced rather than the port abandoned; the sleep between later retries is a tuning knob, such as 20 ms instead of NVDA's 10, since users will not notice 10 ms.
- The measurement of the pipe's round trip and of checks per key per application is part of the design's evidence, in "The measurements" below.

#### The change to ADR 0003

 ADR 0003 rejected Core polling for a caret key's effect because each check would be a round trip to Core and a wake of Core (line 211), under Dickson's ruling to minimise Core's traffic (2026-11-13, line 45). The change reverses that rejection: matching NVDA needs a drain between checks, which needs Core's own facts, so the checks run from Core; and the cost is bounded by Dickson's ruling of 2026-12-09, about 1 to 2 ms per round trip, with the sleep between later retries tuned to reduce traffic if the measurement shows more. The outpost's table of waiting requests keeps its other requests; the caret key's watch leaves it, and no outpost wait remains. ADR 0003's line on what an outpost tells Core of text and caret events (line 43) is unchanged.

#### Departures from NVDA's timing, as tuning knobs

 Each is listed with its effect on speech; none is used unless a measurement calls for it, except the WebView2 sleep, which the port needs:

| Knob | NVDA | Verbatim, if tuned | Effect on speech |
|---|---|---|---|
| The sleep between later passes | 10 ms (`editableText.py` 70, `retryInterval`; 156 to 160) | 20 ms | None to the words. A move seen at a sleeping pass is said up to 10 ms later; a focus or key arriving during the wait is judged up to 10 ms later, in the same order. The bound, the word's 30 ms and the events' 60 ms stay timed by the clock, so the passes that judge them may fall up to 10 ms past them, as NVDA's own passes fall where its reads end |
| The four passes with no sleep | Four (92, 156) | Unchanged | None |
| The WebView2 refocus's loop | No sleep, no bound | 10 ms sleeps, 2 s bound | The refocus happens up to 10 ms later; a window that never appears ends the loop at 2 s, where NVDA loops until a focus arrives |
| A command during a pass's ask | Waits for the call, up to the watchdog's 0.5 s or 10 s | Cancels the ask at once | None: the key is silent in both |

### The measurements

The caret wait is measured on the rewrite alone and judged against the costing above and Dickson's bound of about 1 to 2 ms a round trip. Notepad is measured first; the Windows Forms text box once classic edit is built, since its worst case, Down Arrow on the last line, decides classic edit's read per pass; the console host and Windows Terminal with the terminals phase. Each figure is at most 20 runs of a scenario, release build, with the desktop otherwise idle, and is given as the minimum, P50, P95, P99 and maximum in milliseconds:

1. **The pipe's round trip per pass,** from Core's `send` of a pass's request to the step that `take`s its answer, read from a `detailed` recording's lines on the run's clock, with no request made for the purpose; and the outpost worker's job within it (`Worked.took_us`), so that the rest is the transport's.
2. **Passes per caret key, and key to the caret job's answer,** for Left, Right, Up, Down, Home, End, Backspace and Delete, each also where it moves nothing: at the start or end of the text, Up on the first line, Down on the last.
3. **Thread wake-ups per held key** of Core, the outpost's root and worker threads and the hook thread, by `cargo xtask trace scenario` at the `info` level.
4. **Key to first sound,** from the hook's key-down to the first audio of the key's speech, from the latency line ([logging and latency](logging-latency.md), section 4.3).
5. **Processor time per key** of Core and the outpost, from the same traces.
6. **Core's wake latency on its 10 ms sleeps:** each sleep's due against the step that took it, from the caret waits' own sleeps, the passes from the fourth.

Measured in Notepad (2026-12-19, release build, NVDA not running): `measure_caret_keys_notepad`, 39 presses a run of Left, Right, Up, Down, Home, End, Control+Home, Control+End, Delete and Backspace, each also where it moves nothing. Of 17 runs recorded at the `detailed` level, 11 are counted: five ran while another build held the processors 58 to 100 percent busy, and one failed before its first key reached Core. Every caret press of every counted run, 429 in all, was held by the hook under a view naming the window in front. Delete and Backspace are held but have no caret job yet (`features/editable_text.rs`, the deleting scripts' TODO), so Core sends them at once and they say nothing; the figures below are of the other keys. A pass makes one call into Notepad, its remote program: the starting read keeps the starting selection's two ends as it finds them, so no pass makes them again.

1. The pipe's round trip, from Core's `send` of a request to the step that `take`s its answer, with the outpost worker's job within it and the rest, the transport:

| Request | Part | Min | P50 | P95 | P99 | Max |
|---|---|---|---|---|---|---|
| A key's first pass (319) | Round trip | 0.8 | 1.6 | 3.9 | 4.5 | 4.9 |
| | The worker's job | 0.6 | 1.3 | 3.5 | 4.2 | 4.7 |
| | Transport | 0.1 | 0.3 | 0.5 | 1.0 | 2.6 |
| A later pass (1,306) | Round trip | 0.7 | 1.0 | 1.6 | 2.1 | 6.3 |
| | The worker's job | 0.5 | 0.8 | 1.2 | 1.5 | 5.2 |
| | Transport | 0.1 | 0.2 | 0.4 | 0.6 | 2.5 |
| A starting read, or the caret read after a caret event (341) | Round trip | 0.6 | 1.6 | 3.5 | 10.4 | 18.9 |
| | The worker's job | 0.5 | 0.9 | 1.8 | 8.9 | 17.4 |
| | Transport | 0.1 | 0.4 | 2.5 | 2.7 | 2.9 |

A later pass is inside the bound of about 1 to 2 ms to its 99th percentile. A key's first pass passes it from its 95th percentile, an overrun Dickson accepted on 2026-12-19. The tail is each key's first pass, sent as Notepad handles the key just sent, whose one call waits for it: before this change, when a pass also made four classic calls, the first passes' worker job was P50 1.43, P95 9.07, at most 9.34 ms, and the later passes' at most 2.47.

2. Passes per key, and the press to the take of the key's last answer: a key that moves the caret is found at its first pass, 3.5 to 9.1 ms after its press, P50 4.7 to 7.1 by key. A key that moves nothing makes 12 or 13 passes, and is answered at the bound, P50 108.6 to 112.2 ms, at most 129.0. Up on the first line is the exception: Notepad raises a caret event for it, which NVDA's event test finds after the first pass and ends the wait, the caret then read once (`editableText.py` 104 to 120), 4.2 to 9.1 ms.
3. Thread wake-ups, measured before this change, when a pass made five calls, over a 7.9 s trace at the `info` level holding 21 held caret presses (12 that moved, 9 that moved nothing), per held key: Core's thread 24.4, its I/O thread 12.9, the hook thread 8.9; the outpost's root thread 35.8 and its worker 41.7. These are totals over the window, Notepad's events and the key's speech included, not the cost of holding alone.
4. Key to first sound, from each key step's latency record, 319 keys: 6.3, 30.9, 138.1, 139.9, 152.5. The figures mix keys that move the caret, answered by 9.1 ms, with the keys that move nothing, a third of them, answered at the 100 ms bound, from which the P95 and above come.
5. Processor time per held key, from the same trace as the wake-ups, before this change: Core 7.5 ms (its own thread 2.3, the rest mostly speech and audio), the outpost 9.1 ms (its worker 5.0).
6. Core's lateness on its 10 ms caret sleeps, the step that took the sleep's due against the due, 884 sleeps: 0.0, 0.1, 0.4, 1.1, 8.9.

Press to injection, from the hook's press to Core's shell handing the stroke to `SendInput`, which comes before any pass, over the 39 held presses of one run recorded before this change: 0.1, 1.5, 3.7, 16.2, 16.2, the low end Delete and Backspace, sent at once, and the maximum the run's first key; against [holding caret keys](../../books/dev/src/explanation/design/key-holding.md)' "Costs" for Notepad, 1.5, 2.0, 9.0, 12.7, 44.8, taken on a debug build.

Measured in the Windows Forms text box (2026-12-19, release build, NVDA not running, 10 runs of each size at the `detailed` level, all counted): a text of lines of 78 characters, its caret at the end of the last line; Control+End, then six rounds of Down Arrow that moves nothing, Up Arrow and Down Arrow, then Up Arrow held for 20 presses and Down Arrow held for 20 twice, the second where it moves nothing. Two sizes: 31,998 UTF-16 units, under the 32,767 characters a classic edit control lets a user type by default and a Windows Forms text box's default `MaxLength`; and 999,998 units, a text loaded past that limit or under a limit raised by `EM_SETLIMITTEXT`. A pass and a starting read each read the caret's line through the whole text (`WM_GETTEXT`), once per request. The text box raises the system caret's event at every key, so every key, Down Arrow on the last line included, is answered at its first pass by NVDA's event rule; none waits to the bound.

| Request | Size | Part | Min | P50 | P95 | P99 | Max |
|---|---|---|---|---|---|---|---|
| A starting read | 32,000 | Round trip (1,071) | 0.2 | 1.4 | 1.7 | 2.1 | 11.8 |
| | | The worker's job | 0.1 | 1.1 | 1.4 | 1.7 | 11.5 |
| A key's first pass | 32,000 | Round trip (790) | 1.0 | 2.4 | 5.6 | 6.1 | 6.8 |
| | | The worker's job | 0.8 | 2.1 | 5.4 | 5.9 | 6.5 |
| A later pass | 32,000 | Round trip (17) | 0.9 | 1.0 | 1.2 | 1.3 | 1.3 |
| A starting read | 1,000,000 | Round trip (1,310) | 0.3 | 15.6 | 20.3 | 32.6 | 113.2 |
| | | The worker's job | 0.1 | 15.2 | 19.5 | 29.0 | 110.4 |
| A key's first pass | 1,000,000 | Round trip (231) | 15.4 | 18.0 | 20.2 | 27.0 | 46.5 |
| | | The worker's job | 15.1 | 17.5 | 19.8 | 26.4 | 44.6 |

Key to speech queued and to first sound, from each key's latency record: at 32,000 units, 760 utterances, queued 4.8, 7.3, 9.4, 11.1, 22.2 and first sound 6.6, 29.1, 32.8, 33.6, 49.6. At 1,000,000 units the `detailed` recording itself adds to each whole read, since the worker writes the 2 MB answer into it: a single key's press to speech queued has a P50 of 52.2 ms recorded at that level and 39.2 ms in 5 runs recorded `off`, which give, over 125 utterances that reached audio, queued 24.0, 39.0, 42.7, 43.7, 45.1 and first sound 43.1, 61.6, 62.1, 62.3, 62.3. Recorded `off`, Up Arrow held for 20 presses says all 20 lines in every run, as NVDA's two reference runs of the same scenario do; recorded `detailed`, 14.3 on average, since a held key's two reads then pass the 33 ms between repeats.

NVDA's poll sends only `EM_GETSEL` (`editableText.py` 70 to 163, `edit.py` 422 to 432), and it reads the line and the whole text once, to say the line, so it reads the whole text once per key where Verbatim reads it twice, in the starting read and in the pass. At the default limit the whole read adds about half a millisecond: the later pass is inside the bound, and the first pass's tail is the text box handling the key, as in Notepad, 1.7 ms past Notepad's accepted P95. At a million units a pass is about 17 ms, far past the bound, a budget overrun reported with NVDA's one `EM_GETSEL` a poll beside it; the slowest requests there wait on the text box's own thread, busy with the key and the reads (one starting read waited 32 ms on `EM_GETSEL` and 38 ms on `WM_GETTEXT`). The read stays whole (Claude, 2026-12-19): NVDA reads no line by itself in a version 0 control, its line being a slice of `windowText` (`edit.py` 469 to 472, 623 to 644), so a read by line would be a read NVDA does not make, `EM_GETLINE`, which needs a design of its own; and what users hear matches NVDA's at both sizes.

### The caret cases

A wait a focus ended says the unit, as NVDA. NVDA's script reads the caret and says the unit at it unless a script waits (`editableText.py` 165 to 179, 189 to 192). Core's caret job returned silently before this design (`features/editable_text.rs` 152, the `?` on `send_key_then_ask`; `key-holding.md` 56). Under the port, "moved, no position" goes back to the feature, which reads the caret and says its unit unless a command waits; Backspace keeps NVDA's own helper (`editableText.py` 293). That silence had no parity entry: a difference built without a record, fixed by this design.

The caret cases, worked under the port:

- A list re-fires its focus on the list window while a caret key waits, the last queued focus being its item at a child id above 0. NVDA: the redirect makes the item (741 to 759); the duplicate test is false, since the last queued focus has a child id above 0 (863 to 866); the item has the focused state, so it is queued; the wait ends on the pending focus and the script says the unit, then the focus runs. Core: the next retry's drain does the same reads and queues it; the job ends as "moved, no position"; the unit is said; the focus job runs.
- A repeat while the last queued focus is at child 0, its window, object and child ids equal: NVDA's duplicate test is true, so the candidate is valid and not queued; nothing is pending; the wait goes on and says the caret's movement. Core: the same, logged as a repeat.
- An MSAA focus where neither the object nor any ancestor has the focused state: refused (874 to 892); the wait goes on. Core: the drain walks the states the same way.
- F1 on a list and F2 on its item 1 ms apart, during a wait: one batch in both; F2 tried first.
- The old stale-focus case: judged by the drain at the next retry, as NVDA.

## States added and removed

Added, all in Core:

| State | Variants | Kind | Held where |
|---|---|---|---|
| `Pump` | `Idle`, `Asked { by, unsorted }` | The pump's request, one lifecycle | `Queue` |
| `By` | `Now`, `At(Due)`, `AfterRound` | When it is due; `At` holds the one new timer ticket | Inside `Asked` |
| `Unsorted` | `Empty`, `Heard { of, limiter, defer }` | The unsorted events, dropped with their listener generation | Inside `Asked` |
| `Defer` | `None`, `Until { window, tries }`, `tries` 0, 1 or 2 | #3831's deferral | Inside `Heard` |
| `Limiter` | Data: the focus cache, the generic cache, the menu slot, the counter | No lifecycle | Inside `Heard` |
| `Round` | `Open { last }`, `Claimed { last }`, `Pumping` | Replaces `Queue::round: EntryId`; two variants more | `Queue` |
| `Placed` | `Back`, `Front` | Where an entry joined | Each `Waiting` |
| `CaretTarget` | `Takes`, `IgnoresWordDocument` | A fact of the last queued focus, no lifecycle | The planned `QueuedFocus` |
| `FocusSlot::FakeFocus` | One variant | A record-owned due's slot, dropped by the commit of another control | `features.rs` 84, the committed focus |
| The pump job | An entry's own lifecycle | A machinery job | The queue's front |
| `Drained` | `Focus`, `DesktopSwitch`, `Event` | A value handed to the reducer, no lifecycle | Nowhere |
| `Drain`, `MayFlush` | `Only`, `Flush`; a token | Types, no state | Nowhere |
| `Shell::Acceptance` | One work kind | Blocking work through its one ticket | The front's `Waits::Work` |
| New logged fates | `Refused(MenuBar)`, `Refused(NotFocused)`, `Refused(Due)`, `Capped`, `Skipped`, `Repeat`, `Dropped(WindowGone)`, `Dropped(Unread)`, `Dropped(ReaderBroke)` | Log entries | The log |

Waiting states: one, the pump's request. Timers: one, `By::At`'s; the fake focus's due was already planned. Lifecycles held in two places: none added.

Removed:

| State | Where |
|---|---|
| `LastQueuedFocus::Told`, `FocusFrom`'s replacement arm, `Queue::drop_entry`, the MSAA arms of `MergeKey` replacement | The live focus design's plan, none in code |
| `FOCUS_CAP`, `THREAD_CAP`, `MenuSlot` on waiting entries, the mouse kind's two-queued rule | The plan (design.md 346, 505, 508; `docs/porting/state.md` 213) |
| The listener's foreground hold, `Pending { Clear, Holding }` with its 20 ms timer, a lifecycle the listener held for a fact Core judges | verbatim-listener-logic-rewrite's foreground.rs (removed) 11, 15 to 80, approved |
| `Queue::round` as a bare id | Replaced by `Round` |

Changed, not added: `run_pending` becomes `drain(Flush)` with the same pause.

With the caret wait's port ("States, and the six tables", above), and `cx.run_ahead_after`'s record, the whole design adds three waiting states (the pump's request, `Waits::Sleep`, a direct job's `Timed`) and one list (the direct table's `Ready` jobs), and removes three (the outpost's `Waiting` and `Looking`, the listener's `Holding`), `Waits::CaretWatch` narrowing to `Waits::CaretPass`; adds two timers and one per direct job (`By::At`, the sleep's, each `Timed`'s) and removes three (the watch's poll and bound, the listener's 20 ms hold); and removes two lifecycles held in two places (the caret key's wait in Core and the outpost; the foreground held by the listener for a fact Core judges), adding none.

## What still differs from NVDA

- **Where an event is heard.** NVDA's callback runs in its own main thread; Core hears MSAA events from the listener, another process, through a pipe (ADR 0003, the readers). Which retry or pump an event falls into is decided by when it reaches Core, not by when NVDA's thread would handle its message. That cannot be matched without hearing WinEvents in Core's process, which ADR 0003's process split rules out; it changes timing, not the rules applied to a batch.

Apart from when an event reaches Core (above), these still do not, each with what would close it:

- **`flushQueue`'s one more item**, the approved difference of design.md 419, not one this design adds.
- **Hangs.** NVDA's watchdog cancels every call after 0.5 s or 10 s; Core ends one chain's requests at its due and a left window's at half a second (ADR 0003, "A frozen window"). Speech differs only while an application hangs; ruled. 
- **A command during a caret pass's ask** cancels the ask at once and the key is silent; NVDA waits on the call until it returns or its watchdog cancels it, 0.5 s with the foreground frozen, else 10 s, then says nothing for the key. A timing difference, the same words.
- **The tuning knobs** of "The capability", if a measurement calls for them; the WebView2 loop's sleep and bound always.
- **A desktop switch during a caret wait** ends the wait silently, by Dickson's ruling (2026-12-03, upheld 2026-12-09): NVDA says "Secure Desktop" then the key's unit; Verbatim says "Secure Desktop" only ("The capability").
- **The selection and neighbouring-character evidence**, approved: a key that changes only the selection or the characters beside the caret, with no caret event, has its unit said at the bound in NVDA and at the change in Verbatim. `TORN_READS` stays dropped.
- **The approved caret differences** that Dickson may keep: the event that counts only with a move (2026-11-17), and Backspace's and Delete's line rule (2026-10-26).
- **Excel's cell-edit redirect** until the last UI Automation focus is a Core fact.
- **The rest of the pump's cycle:** the Java bridge's queue, the mouse's move, braille's update, vision and session tracking after the queue (`core.py` 1023 to 1031), each ported with its phase into the pump job and the drain.
- **UI Automation's own merging:** NVDA's C++ rate limiter flushes on its own thread (`nvdaHelper/local/UIAEventLimiter/rateLimitedEventHandler.cpp` 245 to 260); Core stands for it by replacing entries past an open round, as ruled (design.md 495 to 499), not as a port.
- **Acceptance's rule 13**, UI Automation's, a `TODO(port)` in the live focus design.
- **The acceptance reads' moment:** read for a segment of the batch at once, where NVDA reads each event's in turn; the reads of one segment are microseconds apart in both, with no call between them, so this changes nothing a capture could show.

## Tests

The pump's tests, chosen before the code (design.md, "Three kinds of test"). Unit tests, with no recording, for the limiter's add and flush, the pump's timing and the drain's rules, and for these worked examples, each with the speech NVDA's rules give and, where the rule is about candidates, each candidate's fate as logged:

| Example | Sequence | NVDA's rules | Expected speech and fates | Also shown by a live run or a capture |
|---|---|---|---|---|
| Alt+Tab to Notepad | Core idle; an MSAA foreground on Notepad's window, then its edit control's focus 2 ms later | The foreground asks for a delayed pump, the focus for an immediate one (`internalWinEventHandler.py` 192 to 193; `core.py` 1180 to 1199), so both are one batch; the run is tried newest first and the focus is valid, so the foreground is skipped (`IAccessibleHandler/__init__.py` 1061 to 1092) | Only the focus, with Notepad's window said as an entered ancestor. Fates: the focus chosen; the foreground's two copies `Skipped` | Live: `switching_windows.scenario` brings Notepad forward (`crates/verbatim-core-rewrite/src/features/focus/scenarios/switching_windows.scenario`), its speech held to its snapshot beside NVDA's live reference |
| Core busy, then MSAA focus F, then UI Automation focus U | A job runs; F arrives, then U; the job ends | F waits in the unsorted events; U is queued at its arrival (`eventHandler.py` 46 to 68); at the pump the drain queues F after U (`core.py` 1025 to 1027) | U's focus, then F's | Live, if File Explorer's `explorer_focus.scenario` shows the order; otherwise a capture to make with `verbatim-event-record` |
| A list's focus, then its item's, 1 ms apart, while Core is busy | F1 on the list at child 0, F2 on its item at child 3, one batch | The run is tried newest first; F2 is valid, so F1 is skipped (1061 to 1092) | Only the item. Fates: F2 chosen, joined as a focus, the last queued focus now the item; F1 `Skipped`, never asked about | A capture of a `SysListView32` list with `verbatim-event-record`, `experiments/a-list-view-raises-its-focus-then-its-items/`, then a live run |
| The delayed request timed from the round's end | Core busy with a job until 50 ms; an MSAA foreground FG at 10 ms; an MSAA focus F at 55 ms | FG's delayed request starts its timer at the pump's end (`core.py` 1006, 1047 to 1048); F's immediate request pumps at 55 ms with both in one batch | Only F. Fates: F chosen; FG's two copies `Skipped`. With the timer counted from FG's arrival, FG would be drained alone at 50 ms and both said, which the test is first shown to give | Unit only: the timing is Core's |
| The whole pump delayed | Core idle; a UI Automation name change at 0 ms, an MSAA show at 5 ms, a UI Automation focus at 12 ms | The name change asks for a delayed pump, due at 10 ms; that pump runs it, then drains the show and runs it; the focus pumps at once at 12 ms (`queueHandler.py` 43 to 53; `core.py` 1005 to 1013, 1025 to 1027) | The name change's speech, then the show's, then the focus's, in that order. With only the drain delayed, the show comes after the focus, which the test is first shown to give | Unit only |
| A deferral counted in a nested drain | An MSAA foreground FG on window W while the foreground is still another window; the taskbar's focus job drains; then two pumps | Each `pumpAll`, whether from the pump or from `processPendingEvents`, checks `_shouldGetEvents` and counts one deferral against the same global (`internalWinEventHandler.py` 233 to 263; `IAccessibleHandler/__init__.py` 1020 to 1021) | The taskbar's drain takes nothing and counts one; the next pump counts the second; the third drains, and FG is judged then. A tell arriving between them joins the same limiter, the newest of its key kept. No event is lost or judged twice | Unit only |
| The taskbar drains, then stays silent | The taskbar's MSAA focus runs while an MSAA focus on the Start menu waits unsorted | `Taskbar.event_gainFocus` drains, finds a focus pending and returns (`NVDAObjects/IAccessible/__init__.py` 2732 to 2736) | Nothing for the taskbar; the Start menu's focus | A capture of the Start menu opening with `verbatim-event-record`, `experiments/the-start-menu-opens-with-its-search-box-focused/`; legacy:crates/mockapp/tests/fixtures/taskbar.json is a stand-in, not a capture |
| The caret key while the application re-fires its focus | Down Arrow in an edit control at child 0; the control re-fires an MSAA focus with the same window, object and child ids before the caret moves | The drain at the next retry finds the candidate a repeat of the last queued focus, valid and not queued (`IAccessibleHandler/__init__.py` 772 to 777; `NVDAObjects/IAccessible/__init__.py` 863 to 872); nothing is pending; the wait goes on to the caret's move | The new line. Fate: the candidate `Repeat`. The expected speech holds because the caret job drains at each pass | A capture of an MSAA focus during a caret key with `verbatim-event-record`, `experiments/a-caret-key-in-a-classic-control-raises-no-repeated-focus/` |
| The caret key while an MSAA focus without the focused state arrives | As above, the candidate neither focused itself nor below a focused ancestor | Refused (874 to 892); the wait goes on | The new line. Fate: `Refused(NotFocused)`. As the row above, it holds because the caret job drains at each pass | With the row above |

The row of a list item re-fired at a child id above 0 is dropped: no capture shows one. Each unit test is first shown failing with its rule removed: the run's newest-first order, the drain's place before the queue, the delayed request's timing from the round's end, the delay on the whole pump, the shared deferral count, the repeat test, the focused-state test, and the taskbar's drain. A live run checks the same speech against a real application where a scenario shows the sequence and its fixture's opening can be said, and a capture made with `verbatim-event-record` shows each sequence a unit test takes from NVDA's source ([the live focus design](live-focus.md), section 8.3, says which runs each build completes). `stale_focus_behind_a_caret_key` stays end to end. Captures made with `verbatim-event-record`: an MSAA focus during a caret key, in a plain edit control and in a list, `experiments/a-caret-key-in-a-classic-control-raises-no-repeated-focus/`; a `SysListView32` list's focus and item, `experiments/a-list-view-raises-its-focus-then-its-items/`; and the Start menu opening, `experiments/the-start-menu-opens-with-its-search-box-focused/`. The Import a Theme dialog needs none: it served the postponement of a hidden dialog's focus, which is dropped.

## Planned features that use it

- Menus: `menuStart` from WinEvents (`docs/roadmap/events-objects.md` 62), the fake focus after a menu or switcher end (523), the run ended by another kind of event (536).
- The limiter's caps and exemption (ADR 0003, "Flood limiters and the merge"; design.md 346 and 505) and the flood item of "Hung and flooding applications" (design.md 900 to 904).
- The desktop switch (the skeleton's "Out-of-turn input as NVDA") and the last queued focus (the skeleton's "The slice's foundation").
- Mouse tracking (design.md 508), whose position NVDA reads once per pump (`mouseHandler.py` 277 to 282).
- The nested drains: the caret wait, the taskbar, the selection scripts, `event_alert`, and later Excel's polls and MSHTML.
- MSAA caret events as a caret key's evidence, a pending difference today (`docs/parity/text.md`, "What counts as a caret key's evidence"), which the caret job's drain lets Core judge as NVDA does; not proposed here, since it has its own entry.
- Java's bridge events (`docs/roadmap/java.md` 31 to 37), whose queue NVDA drains in the same pump and in `processPendingEvents` (`api.py` 390; `JABHandler.py` 1244 to 1246), as a second part of the unsorted events.
- Braille's end-of-cycle region update ("Core's job model against NVDA's feature families", Braille), if the braille phase takes the pump's end as its flush point.

Typed characters, live regions, notifications and UI Automation changes do not use the drain: NVDA queues them at arrival. They do take the delayed pump, as NVDA's do.

## Core's job model against NVDA's feature families

Each family: the patterns NVDA uses, whether Core expresses them, and the gap.

### Focus and foreground

- Patterns: the raw stage and pump ("NVDA's pump"); `isPendingEvents("gainFocus")` in handlers (`NVDAObjects/IAccessible/__init__.py` 2724, `appModules/explorer.py` 111 and 434); `focusEntered` and the foreground steps synchronously inside `doPreGainFocus` (`eventHandler.py` 380 to 418); `_fakeFocus` by `callLater`.
- Core: the focus job, the commit, the watch pump (`gain`, `gain_element` and `gain_object` in `machinery/focus.rs` and `Focus::commit` in `machinery/focus/record/commits.rs`; `cx.rs` 565); the reducer's arrival judgements (`focus.rs`, `drops` and `repeats`).
- Gap: every root difference of "Why Core needs NVDA's pump". Covered by this design.

### Caret and selection

- Patterns: the caret watch's poll with drains and sleeps (`editableText.py` 85 to 160); a pending caret or text change ends it (104 to 120); `reportSelectionChange` drains first (474); the console's and Word's pending-by-object tests at arrival (`winConsoleHandler.py` 169; `wordDocument.py` 1060).
- Core: the caret watch as one outpost request ended by the reducer (`Waits` in `queue/run.rs` and `Queue::ends_watch` in `queue.rs`; design.md "Ending a caret watch"); `command_waits` in `features/editable_text.rs` 157.
- Gap: the focus test counts unjudged MSAA focuses; under this design the caret job drains at each pass and then judges the queued focus, as NVDA; a pending-by-object predicate is not built (`Queue` offers kind tests only, `Queue::focus_waits` and `Queue::command_waits` in `queue.rs`), though the porting guide already plans predicates over `Queue`. The by-object test is a missing predicate, not a model gap. Excel's selection poll (`excel.py` 1215 to 1241) has the caret watch's shape and needs the same request step, which only `WaitForCaret` is today (design.md 494), and the same drain while it is out; deeper look at the office phase.

### Typing echo

- Patterns: `queueEvent("typedCharacter", focus)` from the hook thread with the focus read there (`keyboardHandler.py` 327 to 355); terminals hold characters until a text change or a flushing key (`behaviors.py` 572 to 620).
- Core: a key becomes an entry with arrival stamps (design.md 509 to 516); a terminal's holding is a record.
- Gap: the focus NVDA reads on the hook thread is its committed focus, `api.getFocusObject()` (`keyboardHandler.py` 327; `NVDAHelper/__init__.py` 674), not the last queued focus, and the event runs on that object even if the focus has moved. Design.md 516 says a stamp is a value, never an id; `docs/roadmap/keys.md` 601 plans typed characters judged against the focus they were typed in. A value naming Core's committed focus at the key's arrival, such as the commit's number with the facts the echo judges, fits rule 8; whether a value suffices is the typing design's question, not a queue gap.

### Say-all and continuous reading

- Patterns: `CallbackCommand`s at speech marks run on the main thread through the event queue (`speech/manager.py` 595, 670 to 715); say-all queues `nextLine` "to allow the user a chance to stop say all" (`speech/sayAll.py` 355 to 368) and puts callbacks in utterances (203, 333, 399 to 405); the key's cut is queued immediate (`inputCore.py` 585 to 605).
- Core: `cx.say_marked` and the mark's job as an entry (`cx.rs` 333; design.md 299 to 302: "the job of a call, a time or a mark is of the kind `Other`"); say-all as a record (design.md "Behaviour that outlives one job").
- Gap: none in the queue model. Spri.NOW's interrupt and resume is the speech reducer's (`docs/roadmap/speech-reducer.md` 613).

### Review cursor and object navigation

- Patterns: synchronous reads in scripts; the multi-press count by time (`scriptHandler.py` 273 to 311); review follows the caret only when the focus has no pending focus (`NVDAObjects/__init__.py` 1425; `review.py` handleCaretMove 159 onward).
- Core: command jobs with `cx.ask`; the stamps at a key's arrival; pending predicates.
- Gap: none in kind.

### Browse mode and virtual buffers

- Patterns: a load on a background thread posting `_loadBufferDone` to the event queue (`virtualBuffers/__init__.py` 556 to 595); the helper's change notification queued (861 to 868); events ignored or replayed until ready (`browseMode.py` 2221 to 2228); `callLater(100)` for moves and expansions (1806, 2049); a pending-focus test before reporting pass-through (1979 to 1987); the pass-through script pumps with `True` (768).
- Core: a record-owned request for background work and its late result (design.md "Who owns a request"); `cx.queue_after`; `run_pending` from a command; design.md "The browse phase".
- Gap: none found in kind; the browse phase's design (helper channel, where the reading position lives) is open and Dickson's. Deeper look then.

### Live regions and notifications

- Patterns: UI Automation's rate limiter keys by activity id (`eventRecord.h` 62 to 85); an `ImportantMostRecent` or `MostRecent` notification cancels speech and speaks at `NOW` (`NVDAObjects/UIA/__init__.py` 2547 to 2556); MSAA live regions in the limiter.
- Core: no merge of notifications in Core (ADR 0003); transit coalescing planned (`docs/roadmap/resilience.md` 629); the speech reducer's priority (613).
- Gap: none in the queue model; MSAA live regions join the unsorted events under this design.

### Value, name and state changes

- Patterns: merge by key in both limiters; the handler reads the value at its turn (`NVDAObjects/__init__.py` 1403 to 1419).
- Core: `MergeKey` replacement; the job reads at its turn (design.md "Who owns a request", "A changed value that the event does not carry").
- Gap: an MSAA show removing a waiting hide and the reverse, the newer kept (`orderedWinEventLimiter.py` 68 to 75) and the per-thread cap are not expressed today; covered by the limiter on the unsorted events.

### Progress bars

- Patterns: `event_valueChange` reads the value and judges intervals against the last percentages (`NVDAObjects/behaviors.py` 44 to 85).
- Core: an entry reading at its turn, a record of the percentages (design.md "A classic progress bar asks nothing outside the queue").
- Gap: none.

### Mouse tracking

- Patterns: newest position, acted on once per pump after the event queue (`mouseHandler.py` 109 to 123, 277 to 282); a shape report on a restarted timer (50 to 58); a click queues a speech cut (122 to 123).
- Core: planned replacement kind with "two can be queued, the job reads the newest" (design.md 508); `cx.queue_after` with ticket replacement for a restarted timer (design.md 321: "Putting a ticket in place of another cancels the older one").
- Gap: the once-per-pump read is approximated by a rule; covered by the pump. The restarted timer is expressed.

### Braille

- Patterns: region updates collected in a set and written at the end of each pump (`braille/__init__.py` 30 to 32; `brailleHandler.py` 849 to 890); `wx.CallLater` message timeout and auto scroll (730, 757); cell writes by an APC with acknowledgement (1093 to 1128).
- Core: `Show(region)` as an effect, the display's state a Core record, gestures as items of a standing request (design.md "The braille phase"); the reducer's end-of-step `write` (`machinery/reducer/calls.rs`).
- Gap: Core has no end-of-cycle point. An end of step is finer than NVDA's end of pump, since one job spans several steps where NVDA's handler runs inside one pump, so flushing per step could show intermediate regions. Under this design the end of a round is NVDA's end of pump. Deeper look in the braille phase.

### Input help and key handling, including scripts that wait on events

- Patterns: scripts and cuts queued with an immediate pump (`scriptHandler.py` 241 to 253; `inputCore.py` 583 to 612); `isScriptWaiting` counts queued scripts (`scriptHandler.py` 333 to 334); a script-less key queued behind an intercepted command script keeps its order (`inputCore.py` 642 to 646); input help's captor is queued (671 to 678); polls that wait until a focus is pending, with drains or sleeps (`JABHandler.py` 1170 to 1177; `NVDAObjects/IAccessible/wx.py` 51 to 59; `excel.py` 816).
- Core: `Command` kind, the unsent keys, stamps at arrival (design.md 476 to 492, 509 to 516); the outpost's bounded poll inside one request (`docs/porting/dont-translate.md`, `core.callLater` row).
- Gap: a poll that ends when a focus becomes pending is expressed only for the caret watch (root 3 applies to each); the Java bridge's entry poll and the WebView2 refocus loop each need the same ending, a deeper look at their phases.

### Speech commands with callbacks and indexing

- Patterns: index callbacks queued from the synthesizer's thread (`speech/manager.py` 595) and done speaking (722); `CallbackCommand` run in the main thread at its index (670 to 715).
- Core: speech marks become jobs of the kind `Other`, ending with their utterance (design.md 299 to 302; `reducer/arrivals.rs`, `speech_progress`).
- Gap: none.

### App modules' and plugins' event hooks and their chaining

- Patterns: the handler chain global plugins, app module, tree interceptor, object, each passing on by calling `nextHandler` synchronously (`eventHandler.py` 140 to 165); handlers that test or pump the queue (`explorer.py` 111, 434; `event_alert`).
- Core: layered rules and holding hooks (`docs/design/rewrite/extensions-design.md` 257, 314); "Hold ended by causes" with `ends-on` including `pending-focus` (353 to 383).
- Gap: the wait by which a holding call's entry takes its items and verdict is open (design.md "Open", last items), and Dickson's at the extensions phase. Handlers that pump with `True` are a ruled difference (design.md 439). Not a pump gap; deeper look at the extensions phase.

### Timers and `callLater` work

- Patterns: those of "`callLater` and `wx` timers".
- Core: `cx.queue_after` with its ticket in the owning record; the reducer the one judge of firing (design.md 316 to 321).
- Gap: none. `wx.CallLater` callbacks that run outside the event queue (braille, browse search) become entries in Core, which is the porting guide's choice (`dont-translate.md`).

### The watchdog and frozen applications

- Patterns: the core-alive timer, recovery after 0.5 s when the focus has moved out of the frozen thread, else 10 s (`watchdog.py` 47 to 56, 151 to 169, 201 to 232); `CoCancelCall` on the main thread every 50 ms until alive (235 to 238, 199); keys pass to Windows while recovering (`keyboardHandler.py` 324 to 325); UI Automation events dropped for a hung window at arrival (`UIAHandler/utils.py` 438 to 459).
- Core: the hang refusal before sending, the half-second check, giving up when neither the job's window nor the focus's is in use, the recovery set (design.md rule 5, 466 to 472, and "The front window", 578 to 591; ADR 0003 "A frozen window"); held keys released at 150 ms.
- Gap: none in kind.

### Secure desktop

- Patterns: the switch handled inside the drain: clear modifiers, cut speech, say "Secure Desktop", set a sleeping focus without a queued event (`winAPI/secureDesktop.py` 35 to 70); the return 200 ms later through a queued focus (`IAccessibleHandler/__init__.py` 791 to 820).
- Core: a desktop switch as a queued focus entry (design.md 522 to 529); the sleeping focus committed by Core (ADR 0003, 101).
- Gap: NVDA acts ahead of the queued events of that pump, from the drain; Core queues it at the back. ADR 0003's "handled at once, ahead of the event queue" and design.md's "a queued focus" say different things. Under this design the drain returns it as a queued focus, keeping the later ruling and the focus record's one writer, and it joins at the front of the queue, NVDA's place. Deeper look at the installation phase.

### The mismatches, grouped by cause

1. No raw stage and no pump: the focus run, the menu slot and fake focus, the caps and exemption, show and hide, mouse moves, Java's queue, braille's end of cycle. Covered by the unsorted events and the pump; the desktop switch's place by its joining at the front.
2. Calls only at a job's turn: the fallback, and the drains inside handlers and the caret wait. Covered by the drain as a wait of the running job.
3. Pending means different things: handlers judge queued entries alone, as NVDA, and callers that drain first drain and then judge them, as NVDA; by-object predicates still to build.
4. Not about the queue: the extension hooks' wait (open, Dickson's); the typed character's focus as a stamp; the polls that end on a pending focus beyond the caret watch.

The job model itself, async jobs with one front, approved waits, dues, record-owned requests and monitors, covered every other pattern found.

## The porting guide's update

Once the Core changes are built, the build updates the porting guide, so that a porter writes NVDA's pump and waits as written. The pages, each checked against its text today:

| Page | Today | The change |
|---|---|---|
| `docs/porting/mappings.md` | 152: `lastQueuedFocusObject` to "the last queued focus or the last focus accepted"; 156 and 157: `isPendingEvents` and `isScriptWaiting` to a predicate over `Queue`, "or nothing inside a caret watch"; 158: `processPendingEvents()` to `cx.run_pending(&press)`; 160: `core.callLater` and `wx.CallLater` both to `cx.due_in`; 170: a key then a caret poll to `send_key_then_ask` with `WaitForCaret` | The mapping table: `processPendingEvents(processEventQueue=False)` and `(True)` to `cx.drain(Drain::Only)` and `cx.drain(Drain::Flush)`; `time.sleep` to `cx.sleep`; `time.time` to `cx.now`; `core.callLater` to `cx.queue_after(delay, job)`: after the delay, the job joins the back of Core's queue and runs in turn, as NVDA's `core.callLater`; `wx.CallLater` to `cx.run_ahead_after(delay, job)`: after the delay, the job runs as soon as no job is running, ahead of everything waiting, and inside a drain, as NVDA's `wx.CallLater`; `isPendingEvents` and `isScriptWaiting` to their Core reads, `Core::focus_waits`, `Queue::events_waiting` and `Core::command_waits`, with no caret-watch exception; `lastQueuedFocusObject` to the last queued focus, written by the drain as `queueEvent` writes it; `_hasCaretMoved` to the caret job inside `send_key_then_ask` |
| `docs/porting/dont-translate.md` | 7: a nested pump is "the run what's pending wait"; 9: `core.callLater`, `wx.CallLater`, `wx.Timer` and `time.sleep` to `cx.due_in` "or the outpost's bounded poll inside one request"; 10: `isScriptWaiting` and `isPendingEvents` to a predicate "or nothing inside a caret watch" | Row 7 points at `cx.drain`; rows 9 and 10 are replaced: these are now translated line for line through the mapping table, and nothing sends a poll to the outpost; `wx.Timer`, a repeating timer, stays here, pointing at the repeating-poll idiom |
| `docs/porting/idioms-flow.md` | "Send a key, then poll until the value changes" (7 to 11): Core sends the key and asks the outpost's watch, with the trap that a poll loop in a job wakes Core per poll; "Nested pump inside a handler" (128 to 135): `cx.run_pending(&press)`; "Is anything of this kind pending" (141 to 146): nothing inside a caret watch; "One-shot delayed call" (156 to 164): `cx.due_in` for both kinds | The first idiom becomes the loop as written, one line per NVDA line, with its sleep and its pass's read, its trap replaced by the per-pass cost Dickson accepted; the nested pump becomes `cx.drain` in its two forms; the pending predicates lose the caret-watch exception; the delayed call splits into `cx.queue_after(delay, job)`: after the delay, the job joins the back of Core's queue and runs in turn, as NVDA's `core.callLater`, and `cx.run_ahead_after(delay, job)`: after the delay, the job runs as soon as no job is running, ahead of everything waiting, and inside a drain, as NVDA's `wx.CallLater`, with when each runs against the pump |
| `docs/porting/readme.md` | 47: the waits list `cx.run_pending(&press)` and `cx.send_key_then_ask` | The waits list `cx.drain`, `cx.sleep` and the caret job; `cx.now` and the two delayed calls join the list of `Cx`'s tools |
| `docs/porting/state.md` | 14: a due made by `cx.due_in`; 210: `Waits` with `CaretWatch`; 214: the planned `LastQueuedFocus` with `Told` | `cx.queue_after`; `Waits` with `CaretPass` and `Sleep`; `LastQueuedFocus` without `Told`, with its `CaretTarget` |
| `docs/porting/readers.md` | 44: Core asks "the outpost's watch, `WaitForCaret`" | Core asks one pass's read per pass |
| `docs/porting/idioms-focus.md` | 13 to 14: the last queued focus and the last focus accepted held apart because Core queues a focus before judging it | Rewritten: the drain judges an MSAA focus before queuing it, as NVDA does, so the last queued focus is NVDA's `lastQueuedFocusObject` for MSAA |
| `docs/porting/map.md` | 62: "Where Verbatim's model changes a step (a wait, a read that crosses, a timer), the step becomes the idiom's one expression" | Unchanged in rule; its example gains a waiting loop written line for line |
| `docs/porting/research.md` | "Work across a process or thread boundary" (32 onward): what a design states when work crosses | Unchanged in rule; it gains one line: a per-retry read through the outpost is a crossing a port may make, at the cost Dickson accepted (about 1 to 2 ms a round trip), stated in the design |
| `docs/porting/idioms-flow.md`, further entries | "Deferring for the system to catch up" (the listener's `Pending::Holding`); "Pump flush with a newest-first focus run" (the caps and menu slot); "Coalesce to the newest and act at the next cycle" (the mouse rule); "Wait loop on NVDA's own state" ("no form, because Core's own facts are never polled"); "Unbounded wait ended only by a pending focus"; "Repeating poll" | Each rewritten onto the drain, `cx.sleep` and `cx.now` as NVDA writes it, or removed where the redesign removes its mechanism; Excel's wait (`appModules/excel.py` 31 to 48) stays a difference until Core keeps the last UI Automation focus heard (`docs/roadmap/office-second-set.md`) |
| `docs/porting/readme.md`, "Undecided" | Its first item: watching a probe other than the caret after a key | Removed: NVDA's loops for it (`NVDAObjects/window/excel.py` 1205 to 1240, `NVDAObjects/window/winword.py` 1746 to 1755, `JABHandler.py` 1166 to 1176) ask, check what is pending and sleep, which the redesign's primitives write directly |
| `docs/porting/readers.md`, "What a reader may decide" | Lists the pending-foreground hold | The hold removed, as the drain replaces it |
| `docs/porting/state.md` | The listener's `Pending<T>` | Removed with the hold |

The build also renames `due_in` in `crates/verbatim-core-rewrite/src/machinery/cx.rs` 481, its callers and docs, and design.md 316 to 321, as "The capability" says.

## Decisions

None is open: Dickson approved the design's seven original decisions, the ADR 0003 reversal on Core polling the caret, and his later rulings, on 2026-12-09. Stated simply, for the drain as a wait of the running job with NVDA's waits ported as written:

1. **A new waiting state in Core's queue: the unsorted events and the pump.** MSAA events wait in one record until a pump sorts them, as in NVDA. A focus, a key or a key's speech cut asks for a pump at once; anything else within 10 ms, counted from the request when Core is idle and from the end of the work in hand when it is busy. So a non-focus, non-key event waits up to 10 ms, as in NVDA. The pump job, and a desktop switch, start ahead of the waiting entries, exceptions to "every new job joins the back". "Who decides" item 4 and ADR 0003. Approved.
2. **A new wait: a job may drain inside its own turn.** `cx.drain` replaces `run_pending`, in NVDA's two forms, without and with running the queue. The front still has one request out at a time. Item 4. Approved.
3. **A timed wait, `cx.sleep`, and two kinds of delayed work.** Approved, with its form: a job may sleep as NVDA's main thread does, keeping its turn, as one waiting state with one timer; it reads its own clock to judge a bound. Delayed work comes in NVDA's two kinds: queued, as `core.callLater` (today's `due_in`, renamed `cx.queue_after`; the direct form `cx.run_ahead_after`; both names Dickson's, 2026-12-09), and direct, as `wx.CallLater`, run at its time before the queue and inside a drain, built now. The sleep uses a high-resolution waitable timer for that wait only, and never blocks the reducer's thread.
4. **The caret wait runs from Core, as NVDA's loop.** Each pass reads the caret through the outpost, and between passes Core drains and checks for a waiting key or focus. This reverses ADR 0003's rejection of Core polling and its caret watch in the outpost (2026-11-13), and the key-holding design's watch (2026-10-22); the `WaitForCaret` step goes from Core's protocol, the passes using existing read steps (item 4). The new fact: matching NVDA needs a drain between checks, which only Core can make. Cost per pass: two pipe messages and one or two wakes of Core beyond NVDA's own call. Approved, with the ADR 0003 reversal on Core polling, at his bound of about 1 to 2 ms a round trip.
5. **Two approved caret differences end, as Verbatim matches NVDA:** the event that counted only with a move (2026-11-17) becomes NVDA's rule, and the console host's 5 ms poll becomes NVDA's 10 ms. Matching NVDA needs no decision; he may keep either.
6. **D1 changes.** An MSAA focus's call-based checks are made at the drain, before the chosen focus is queued. Approved.
7. **Amend "Flood limiters and the merge" (ADR 0003, 2026-11-13).** The limiter runs on the unsorted events; the planned caps, menu slot and mouse rule go; two approved differences end, menu events per application (2026-10-21) and the 10 ms grouping (2026-11-20). Approved.
8. **#3831 moves from the listener into the drain.** Item 3, which process does the work. Approved.
9. **The desktop switch at the front of the queue,** NVDA's place, in decision 1. Approved.
10. **A command during a caret pass's ask cancels it at once**, the key silent. Approved; a timing difference from NVDA, recorded in "What still differs from NVDA".
11. **The selection and neighbouring-character evidence is kept**, read in each pass's request: one more `ComparePoints` call per pass in UI Automation, none in a classic edit control, and one line read per pass for keys other than Backspace and Delete. `docs/parity/text.md` 33's "Pending" becomes approved at the build; `TORN_READS` stays dropped.
12. **No new kind of step:** the caret redirect's IAccessible2 test fits as a property read; settled (2026-12-09).

What still differs from NVDA beyond these, apart from when an event reaches Core, is in "What still differs from NVDA".

Decisions taken here, each his to reverse (Claude, 2026-12-09): the name "the unsorted events"; the drain inside its caller over the pump as a job above its caller; `Round::Pumping` in place of a kind of its own for the pump job; one deadline per drain, carried on by its caller; the drain never failing its caller; the drain's reads kept out of the caller's read set; deferral without putting events back; acceptance facts read in segments by one new blocking work kind; the drain's failure fates; the caret target recorded on the last queued focus at its join; the script's unit read as its own request unless the measurement favours carrying it in the pass; the narrow watch pump not a drain point.

## Options not taken

Each met the requirements less well; they are listed for the decision record the build writes.

- Per-feature rules on today's queue: MSAA focus and foreground entries replacing each other at arrival, with a second version of the last queued focus for MSAA tells not yet sorted, a drop of a waiting entry, and the caps, menu slot and mouse rule on waiting entries. Not taken: four ways to merge where NVDA has one, two versions of one fact, and NVDA's batch outcomes not met (the run's fallback, the order of mixed MSAA and UI Automation events, the 10 ms grouping).
- A pump stage whose drain is a reducer step, with a job per run to make the calls: it chooses only after the entries ahead of it have run, and needs the second version of the last queued focus back.
- Run entries without a raw stage: a waiting run entry for MSAA focus and foreground tells. A fourth per-feature rule, not a model; it leaves the mixed order and the grouping.
- The pump as a job above its caller for every drain: two ways to drain, and a pause and resume of the caller per nested drain.
- The caret wait's checks reported by the outpost to Core, or the outpost polling alone until an MSAA event is heard: the check precedes the drain that judges it, so the batch boundary is not NVDA's.

## Fixes counted against the stop rule

The stop rule counts a fix per finding that changes a mechanism's rules or states (`.claude/skills/orchestrate/references/main-session.md`, "When a build stops"). The build carries these counts:

- The caret wait's meeting with the drain reached its third fix in design and was replaced, by Dickson's direction, with NVDA's loop ported as written ("The caret wait, ported"). The port has had no fix.
- The pump's timing: two fixes, the delayed request timed from the round's end and `By::At` holding its timer's ticket. A third stops the build.
- The rounds: two, entries waiting for a pump claimed at their join, and `Round::Pumping` with the front-placed switch beginning no round. A third stops the build.
- The drain: its deadline twice (one per drain; carried on by the caller), its deferral twice (moved from the listener; judged before anything is taken, so nothing is put back), and once each its read set, its failures, its window reads (in segments) and the repeat's meaning. The deadline and the deferral are at their second fix: each was asked whether it should exist, and each does, since NVDA has both (`api.py` 388; `internalWinEventHandler.py` 233 to 263).
