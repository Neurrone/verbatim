# The live focus slice's NVDA ports: acceptance, the last queued focus, the foreground, focus speech and out-of-turn input, with Core's pump, drain and waits

The design of record for the skeleton's live focus item (`docs/roadmap/skeleton.md`, "Live focus spoken" and the items it builds). The order: the guardian, then a failed call saying why, then logging and latency (`docs/roadmap/skeleton.md` 43, Dickson, 2026-12-09), all built; then live focus, built before the run recording's writers under Dickson's instruction of 2026-12-10 to move to the next item when one is blocked; its first builds have landed, and the recording's writers' build records its scenarios (`recording.md`, "The three builds") (section 2). So nothing in live focus relies on a recording: its end-to-end runs are live and unrecorded, compared by hand with NVDA's live reference, and its captures are made with `verbatim-event-record` (section 8.3). It is built in three builds, each merged whole (section 8.1), and a follow-up build after them (section 13).

A design for these items of `docs/roadmap/skeleton.md`, and the Core work the jobs and pump design adds to them:

- "Event acceptance as NVDA";
- from "The slice's foundation": the foreground record, the last queued focus, and focus speech itself, with the speech of the presentable ancestors the focus enters (Dickson, 2026-12-09);
- "Out-of-turn input as NVDA";
- from "The slice's foundation": a fact one record owns and other code keeps is handed out only as `AsOf<Owner, T>` (Dickson, 2026-12-10), section 6.10;
- the redesign of Core's jobs and queue as NVDA's pump, [the jobs and pump design](jobs-and-pump.md): NVDA's pump and limiter as the unsorted events and a pump job, the drain as a wait, the timed wait and delayed work, the caret key's wait run from Core, the outpost watch's removal and the listener's #3831 move, and the porting guide's update (Dickson, 2026-12-09).

Where the jobs and pump design states a mechanism at length, this design names its section rather than repeat it.

Classic edit text through window messages is not in scope. Every NVDA citation is to the pinned commit under `nvda/source/`. Every claim about Verbatim's code was checked with a grep at the stated file and line against main at d020dcd6e (2026-12-10).

Terms:

- The arrival: the reducer taking a tell into Core's queue (`machinery/reducer.rs` 1277 onward, `Reducer::event`). It is out of turn, and the reducer writes only its own records there.
- NVDA's queue point: the moment NVDA calls `eventHandler.queueEvent` for an event (`eventHandler.py` 46 to 68). Everything NVDA judges before that point is judged before the event can count as pending.
- The last queued focus: NVDA's `lastQueuedFocusObject` (`eventHandler.py` 40, written at 177 to 183).
- The foreground object: NVDA's `api.getForegroundObject()` (`api.py` 47 to 74), which NVDA writes only at a focus's execution. It is not the window Windows has in front.

## 1. Summary

1. Acceptance becomes a pure function, `should_accept`, in a new `machinery/acceptance.rs`. It ports `shouldAcceptEvent` (`eventHandler.py` 481 to 599) rule for rule. It is judged where NVDA judges it: a UI Automation event's at the arrival, from the facts the listener read at delivery, as NVDA's UI Automation thread judges it before its queue point; an MSAA event's at the drain, from window facts Core's shell reads then, as NVDA's `pumpAll` judges each event in turn ([jobs and pump](jobs-and-pump.md), "Window facts read at the drain, as NVDA"). The window a tell is judged by is already parsed, `Result<Option<Box<WindowFacts>>, NoAnswer>`; each caller maps each of its four shapes to NVDA's behaviour before `should_accept` runs, and a reader's defect is logged and the event dropped, never taken as an answer.
2. `LastQueuedFocus` is the reducer's bookkeeping in `Queue`, written as a focus joins the queue, as `queueEvent` writes `lastQueuedFocusObject`. A UI Automation focus is judged at the arrival in NVDA's order, the repeat test included, and joins at once. MSAA focus and foreground tells enter the unsorted events, NVDA's limiter; the drain judges them at a pump, newest first, with the calls NVDA makes there, and queues the one it chooses ([jobs and pump](jobs-and-pump.md), "The design: the drain as a wait of the running job").
3. `Foreground` holds NVDA's foreground object. Only the focus commit's foreground steps write it, when the focus difference level is at most 1 (`eventHandler.py` 402 to 413): read the object in front, store it, then cut speech as `event_foreground` does (`NVDAObjects/__init__.py` 1382 to 1388). The commit's stale-speech judge keeps the foreground object's speech (`isForegroundObject`, `eventHandler.py` 240 to 242).
4. Focus speech is ported as `getObjectPropertiesSpeech` (`speech/speech.py` 693 to 841), `_objectSpeech_calculateAllowedProps` (937 to 1022), `getPropertiesSpeech` (2013 to 2223) and `processAndLabelStates` (`controlTypes/processAndLabelStates.py`). `announcement::speak` then says what today it only remembers. `FocusRead` and `ControlRead` gain the keyboard shortcut, the position in set, the set size and the level.
5. Out-of-turn input: the key's cut as a queued job is built already. What this design adds:
   - A desktop switch is handled by the drain in its place among the MSAA events and joins at the front of the line, as NVDA handles it inside `pumpAll`. Its job ports `processDesktopSwitchWinEvent` (`IAccessibleHandler/__init__.py` 791 to 813). One drained during a caret key's wait ends that wait and says no unit, by Dickson's ruling (2026-12-03, upheld 2026-12-09).
   - The scenario replay's speaker gains NVDA's pause, so the replay of `mockapp_dialog` no longer stops at Shift.
6. The presentable ancestors the focus enters are spoken, as NVDA's `event_focusEntered` speaks each with `isPresentableFocusAncestor` (`NVDAObjects/__init__.py` 1358 to 1363, 1164 to 1178, `presentationType` 909 to 979, with the UI Automation and MSAA overrides). The ancestors' read gains UI Automation's content and control flags (`IsContent`, built) and one new MSAA window fact, whether the window has a system menu (section 6.7).
7. NVDA's pump is ported whole ([jobs and pump](jobs-and-pump.md), "The design: the drain as a wait of the running job"): the unsorted events with NVDA's limiter, a pump asked immediately for a focus, a key or a key's speech cut and within 10 ms otherwise, a pump job that drains them, and `cx.drain(Only | Flush)` for every `processPendingEvents` caller. So NVDA's newest-first choice among one pump's focus and foreground events, with its fallback to the next older, is made as NVDA makes it, and no per-feature replacement rule, `Told` version or `drop_entry` is built.
8. Core gains NVDA's waits ([jobs and pump](jobs-and-pump.md), "NVDA's waits, ported as written"): `cx.sleep` on a high-resolution timer, `cx.now`, `cx.queue_after(delay, job)`: after the delay, the job joins the back of Core's queue and runs in turn, as NVDA's `core.callLater` (today's `due_in`, renamed); and `cx.run_ahead_after(delay, job)`: after the delay, the job runs as soon as no job is running, ahead of everything waiting, and inside a drain, as NVDA's `wx.CallLater`; all approved, the names too (Dickson, 2026-12-09). The caret key's wait becomes `_hasCaretMoved` line for line in Core, one read of the caret through the outpost per pass, and the outpost's watch is removed. The listener's foreground hold goes: #3831's deferral moves into the drain. The porting guide then maps each NVDA pattern to its Core form ([jobs and pump](jobs-and-pump.md), "The porting guide's update").
9. A fact the focus record owns and other code keeps, across a wait or in another record, is an `AsOf<Focus, T>`: the value stamped with the focus's `Generation<Focus>`, made and opened only by the focus's record module, `machinery/focus/record.rs`, which holds no job, with no equality. A job judges it only through `Cx::is`, NVDA's `obj == api.getFocusObject()`, which holds again once the same object is committed again, or `Cx::still`, unchanged since, each recorded as a read. The last queued focus and the foreground object hand out no value at all: their readers judge through the records' own methods at the moment of deciding. So a stale focus cannot be compared as the current one, nor opened outside its record; what the types leave open is listed with the check that catches each (section 6.10, "What the types cannot stop").
10. Verbatim's own program gets NVDA's own app module's two focus rules (`appModules/nvda.py` 198 to 210): a focus on an invisible object of unknown role there says nothing, and its tray menu is named "Verbatim", as NVDA names its own "NVDA" (section 6.11). Verbatim's hidden frame needs no mark of its own: ADR 0003's "Verbatim's own windows have no exception" holds.

Size against NVDA's lines for the same behaviour: NVDA's code is about 1,280 lines, the sum of these:

- `shouldAcceptEvent`: 119 lines.
- The UIA focus handler up to its queue point: 85.
- `processForegroundWinEvent` and the foreground half of `pumpAll`: 95.
- `_trackFocusObject` and `isPendingEvents`: 30.
- `doPreGainFocus`'s foreground steps and `isForegroundObject`: 20.
- `getObjectPropertiesSpeech`: 150.
- `_objectSpeech_calculateAllowedProps`: 86.
- `getPropertiesSpeech`: 210.
- `processAndLabelStates`: 210.
- `executeGesture`'s speech effect and `_get_speechEffectWhenExecuted`: 45.
- `presentationType`, `isPresentableFocusAncestor` and its overrides in the non-web classes, `event_focusEntered` and `doPreGainFocus`'s loop: 125.
- the focus half of `pumpAll` and the limiter's focus rules: 40.
- `_setInitialFocus` and `_handleUserDesktop`: 20.
- `NVDAObject.__eq__`, `__ne__` and `__hash__`, the comparison every kept object is judged by (`NVDAObjects/__init__.py` 397 to 411): 12. The `_isEqual` overrides behind it are ported by the built `Identity::is` and left out of both counts.
- NVDA's own app module's menu name and silenced focus (`appModules/nvda.py` 198 to 210): 13.
- The parent fallbacks a walk that ends early goes on by, `Window._get_parent` and the UI Automation and MSAA `_get_parent` arms that fall back to it (`NVDAObjects/window/__init__.py` 287 to 293; `NVDAObjects/UIA/__init__.py` 2136 to 2145; `NVDAObjects/IAccessible/__init__.py` 1242 to 1261, less the Skype hack): 20.

Beside these, the jobs and pump design's NVDA lines: about 520 for the limiter, `pumpAll`, the core pump, `processPendingEvents`, the fake focus, menu start and desktop switch, the foreground deferral and `_hasCaretMoved`, less the focus half of `pumpAll` counted above, so about 1,800 in all, before the `objectWithFocus` chain: with it (`objectWithFocus`, the window's `kwargsFromSuper` focus arm, the MSAA `accFocus` loop and the `Desktop` overlay, about 50), about 1,850; with the plain `Window` NVDA makes of the desktop window and a ghost (`getPossibleAPIClasses`' plain arms, `Window`'s name, role, states and parent, `getWindowText`, about 40), about 1,890.

The rewrite's code is estimated at about 2,355 lines without tests, counting what it removes (`LastAccepted` with `drops` and `repeats`, about 90 lines) against what it adds, by the build that adds it (section 8.1):

- Kept facts, about 165 in Core: `as_of.rs`, with `FactOwner`, `Generation`, `AsOf`, the two judging traits, `Judging` and the `Debug` and `Clone` impls, about 60; seven stamped kinds (`Handled`, `Located`, `Place`, `Held`, `WatchPump`, `NodeWindow`, `Announced`), each with its stamp where the record makes it and its opening where the record judges it, about 6 lines each, about 45; `JudgesIs` for two kinds and `JudgesStill` for four, about 20; `Cx::is` and `Cx::still` recorded as reads, about 30; `Focus::mark` at the Say, about 15; less `FocusGeneration` and its comparisons, about 5. Moving the record into `focus/record.rs` moves lines and adds none. Apart from Core, the sealing check's two rules and their tests add about 40 lines to `xtask/src/sealing.rs`.
- NVDA's pump, waits and startup, about 1,000 in Core:
  - acceptance: 160, the window's shape having come with the failed-calls build (section 6.1);
  - the UI Automation arrival chain and `LastQueuedFocus`: 120;
  - the pump, the unsorted events, the drain and the acceptance work: about 420 net ([jobs and pump](jobs-and-pump.md), "Latency, wake-ups, calls and size");
  - `cx.sleep`, `cx.now`, the high-resolution timer and `cx.run_ahead_after`: about 120;
  - the caret job: about 110, less what the outpost loses with its watch;
  - the desktop switch job: 60;
  - the startup focus job and `object_with_focus`: 60;
  - the listener's added kinds and `Named`'s `ElementSelected` and `Untested`: 10;
  - each tell's and drained entry's trace at the arrival and the drain: 30;
  - less `LastAccepted`, `drops`, `repeats` and their accessors: minus 90.

  Outside the comparison with NVDA, since NVDA has no counterpart: the scenario verbs and the harness's requests behind them, about 150 across `verbatim-scenario` and Core's shell; the harness's `Reader` choice, the image table, the rewrite's exit and process checks, the `reference none` rules of the files check and the NVDA command, the `NvdaScenario` type and the name check, about 210 across `verbatim-e2e`, `verbatim-scenario` and the xtask; the sounds' copy in `build.rs`, about 15; the interface language's read at start, about 25.
- Focus speech, about 1,190 in Core:
  - speech: 520;
  - presentable ancestors: 160, with the outpost's system menu read;
  - the foreground record and steps, with the walk's continuation window judged: 160;
  - the window in front read on every commit path: 30;
  - Verbatim's own program's two rules: 30;
  - the replay's pause: 40;
  - objects no application serves, the desktop window and a ghost read plain by the listener, across the model, the reader rules, the listener and Core: 250 (section 8.5).

That is about 1.25 times NVDA's lines (2,355 against 1,890). Left out of both counts: the tests; the reused machinery (`cx.ask`, `focus_of`, the shell works); NVDA's other app modules and the `Dialog` item. The figure is a figure to report, not a gate.

## 2. Rules that apply

- ADR 0003:
  - "Acceptance judged in Core" (Dickson, 2026-11-12): a pure rule over facts the listener gathers at the event's arrival.
  - "The ancestors Core already knows and leaving a window" (Dickson, 2026-11-13) is replaced by NVDA's record: `LastQueuedFocus`, NVDA's last queued focus, is never emptied by a foreground, so a return to a window whose focus did not change is silent, as NVDA's (Dickson, 2026-12-10); the rewrite's `LastAccepted` is removed (section 5, C2).
  - The rule that "no other tell makes a call into the application" than a UI Automation event's ("Terms", "Tell").
- ADR 0007:
  - "Input handled out of turn": a key's cut is a queued job; a desktop switch becomes a queued focus that ends a caret watch and no other wait (Dickson, 2026-12-03). Under the jobs and pump design the switch ends the caret job's wait at the pass that drains it (section 6.6).
  - "Values that go stale across a wait": queue first, and only the reducer writes its own records out of turn.
- The state plan:
  - `LastQueuedFocus` is planned in `Queue`, written by the reducer at arrival.
  - `Foreground` is planned among Core's records outside `Application`.
  - "One fact, one version" applies.
- The fact tables (`docs/design/rewrite/facts.md`), rows "The foreground applied ...", "The last focus accepted" (removed by this build, its row folded into the next), "NVDA's last queued focus, planned", and "Which window is in front": Core keeps no copy of the window in front.
- The focus idioms:
  - "Last queued focus against the focus executed" (Claude, 2026-12-05): the repeat tests judge `LastAccepted`. This design moves both repeat tests to `LastQueuedFocus`, as NVDA judges both, and removes `LastAccepted` (section 5, change C2); the idiom is rewritten by step 8.
  - "Live system read at judgement time": the event carries the window in front.
- The parity ledger:
  - `focus-events.md`: "Duplicate focus suppression", whose three differences are approved, and "When speech is cut off", which is approved and to be fixed by the speech reducer.
  - `focus-context.md`: "Window announcement on switching applications", approved 2026-11-08 and 2026-10-30.
  - `focus-announcement.md`: "Focus announcement content and property order" and "Text on focus", both pending.
  - `text.md`: "A caret show is tested for acceptance as a location change is", pending.
- The failed-calls build (9bb8d1bbd): a call with no answer is `NoAnswer { Gone, Failed(AppFailure), Defect }` (`crates/verbatim-model/src/peer/failure.rs` 140 to 148); the tell's window is `TellWindow = Result<Option<Box<WindowFacts>>, NoAnswer>` (`peer/window.rs` 67); the listener's checks are `Result<bool, NoAnswer>` (`peer/tell.rs` 157 to 199), which Core keeps as `event::Found` (`machinery/event.rs` 34 to 78); a property read is `Result<Option<T>, AppFailure>` (`peer/read.rs` 14), used through `or_empty()` (`features/announcement.rs` 56 to 61); a walk may end `WalkEnd::ParentFailed { why, from }` (`peer/batch.rs` 207). `NoAnswer::Defect` is a reader's broken rule, already logged at its defect target, and is never read as an answer.
- Logging and latency (eb9aab1b7, `docs/design/logging-latency.md`): every decision is logged on a trace (`Effect::Log(Traced, Decision)`, `reducer.rs` 891 to 917); a tell begins its trace with `Began::Event { at, check }` (`reducer.rs` 1291 to 1295); `Reducer::arrive` takes the entry's `Cause` (`reducer.rs` 1347); a paused job's wait while others run is `running_others_us` (`queue.rs` 245, 791); `Waits::Sleep` carries `slept_at` for the "sleeping" figure (`logging-latency.md` 222); its measurements and the removal of the readers' debug filter directives are handed to this design (`logging-latency.md` 59 to 60, 500 to 506, 543).
- The shell's tray and sounds (a10f1e666, [its design](shell-tray-and-sounds.md)): Verbatim's menu and its two scenario files are this design's to finish (section 8.3), and the speech they expect is NVDA's own app module's (section 6.11).
- The roadmap item `AsOf` (`docs/roadmap/skeleton.md`, "The slice's foundation", Dickson, 2026-12-10): a fact one record owns and other code keeps is handed out only as `AsOf<Owner, T>`, made only by the owner's private generation field and with no `==`, judged only by asking the owner when deciding (`is` or `still`), for the committed focus and its line, the foreground, the last queued focus, the navigator once built, and an application's run; values used within one step stay plain. ADR 0006's one owner per fact, and CLAUDE.md's "The principles in code" (a copy of a fact another record owns, judged later; a late result kept by a record that does not own its subject), are the rules it makes a type keep.
- Dickson's: a new batch step, or a new kind of request or reply, and which process runs which work.
- Dickson's rulings on this design (2026-12-09), each checked against the jobs and pump design in section 10:
  - an MSAA focus's judgements that need calls stay at its job's turn, the difference recorded as pending (D1); changed by the jobs and pump design to the drain, approved (Dickson, 2026-12-09);
  - the identity-check approval is withdrawn: an MSAA item that raises its focus twice is said twice, as NVDA says it (D3);
  - the listener carries the window in front's class and serving process on the focus tell, provided its calls cannot hang (section 6.1 confirms them);
  - a focus and a foreground in one pump cycle are taken as NVDA takes them;
  - the presentable ancestors' speech is ported in this design (section 6.7).
- Dickson's rulings on the jobs and pump design (2026-12-09), recorded there:
  - the 10 ms delayed pump is kept, as NVDA's;
  - Core needs NVDA's sleep in a job: `cx.sleep` with its own waiting state, `Waits::Sleep { due, slept_at }` (`slept_at` added for logging's figure), and `cx.now`, on a high-resolution waitable timer for that wait only, and delayed work in two kinds, `cx.queue_after` and `cx.run_ahead_after`, approved with their form; the direct kind is built now;
  - a round trip to the outpost per caret pass is acceptable at about 1 to 2 ms; if measured higher, the traffic is tuned, such as a 20 ms later sleep, not the port abandoned;
  - a command arriving while a caret pass's ask is out cancels the ask, and the key is silent;
  - a desktop switch drained during a caret wait ends it and says no unit (his ruling of 2026-12-03 upheld);
  - today's selection and neighbouring-character evidence for a caret key is kept;
  - the porting guide is updated once the Core changes are built.
- The order of builds: the guardian, then a failed call saying why, then logging and latency (Dickson, 2026-12-09, `docs/roadmap/skeleton.md` 43); then live focus, before the recording's writers and the recording process, under Dickson's instruction of 2026-12-10 to move to the next item when one is blocked; its first builds have landed, and the recording's writers' build records its scenarios (`recording.md`, "The three builds"). So nothing here relies on a recording; the replay over recordings stays a later build.

## 3. NVDA's causal paths

### 3.1 Acceptance

Where the raw event starts, and what drops it before acceptance:

- MSAA: `internalWinEventHandler.winEventCallback` drops an invalid window, and maps window 0 and an invalid window of a menu end, popup end or switch end to the desktop window (112 to 133). It drops `Progman` and `Shell_TrayWnd` foregrounds (164 to 172), and `MSNHiddenWindowClass` (184 to 188). Then the limiter (`orderedWinEventLimiter.py`) runs.
- The pump, `IAccessibleHandler.pumpAll` (1019 to 1101), calls `shouldAcceptEvent` for every flushed event but a caret show or hide (1049 to 1059) before any object is made.
- UI Automation: `HandleAutomationEvent` judges acceptance after the redirect-to-focus check and the native check, with the focus object's window or the nearest window (`UIAHandler/__init__.py` 822 to 838). `HandleFocusChangedEvent` judges it after the native check and the repeat test (925 to 930). `HandlePropertyChangedEvent` judges it at 1033.
- The notification handler (1063) and the active text position handler (1158) call no `shouldAcceptEvent`: the grep of `UIAHandler/__init__.py` finds the call only at 832, 925 and 1033.

The rule itself (`eventHandler.py` 481 to 599). The first rule that decides ends it:

1. No window: accept.
2. An entry in `_acceptEvents` for the event's name, process and class: accept. Filled by `requestEvents`, which app modules call (`appModules/outlook.py` 129, `appModules/zoom.py` 16) and one of NVDA's own classes: `_NetFrameworkWinFormsComboBox`'s `initOverlayClass` requests `UIA_elementSelected` from the program's `ComboLBox` windows (`NVDAObjects/UIA/__init__.py` 2734 to 2743).
3. A `valueChange` with background progress bars reported: accept.
4. A `hide`: refuse.
5. A `show`: accept only for six classes.
6. An `alert` whose parent window's class is `ToastChildWindowClass`: accept.
7. A `menuEnd`, `switchEnd` or `desktopSwitch`: accept.
8. The desktop window: accept.
9. A class starting `Windows.UI.Core` whose window descends from the foreground thread's active window: accept.
10. A window sharing the foreground window's root owner: accept.
11. A window, or its root owner, that descends from the foreground window: accept.
12. A topmost window, or a topmost root: accept.
13. A `Chrome_RenderWidgetHostHWND` while the real focus is a `Chrome_WidgetWin_0` that the document's UIA tree reaches: accept. This needs UI Automation calls.
14. Otherwise: refuse.

On menu ends, `MENU_EVENTIDS` maps `EVENT_SYSTEM_MENUPOPUPEND` to `menuEnd` as well (`internalWinEventHandler.py` 34 to 63), so rule 7 covers the popup end too.

Classed:

- Preserve: rules 1 and 3 to 12, and 14.
- Omit or defer:
  - Rule 2: its app module callers wait for the extensions phase. Its core caller is a behaviour NVDA chooses for a classic WinForms combo box, which Verbatim's behaviours do not yet choose (`features/behaviours.rs`). The rule is ported now as an input to `should_accept`, `requested: &Requested`, a set of (event, process, class) that Core derives at the arrival from the behaviours of the committed focus's line, each behaviour naming the events it requests; with no behaviour requesting any, it is empty. The WinForms combo box behaviour is written `TODO(port)` with its request, and the old Core's exception (`crates/verbatim-core/src/announcements/selection.rs` 107 to 114, 207 to 218) is listed in `docs/porting/regressions/` so it is not lost. NVDA keeps a request until the program ends; deriving it from the committed line drops it once the focus leaves the combo box, which differs only for a `ComboLBox` selection while the focus is elsewhere in that program; listed in section 11.
  - Rule 13 needs live UI Automation reads at arrival, and no recording or supported application uses it. It is written `TODO(port): needs a design for the windowless Chromium rule`, as the old Core omitted it (`crates/verbatim-core/src/focus/acceptance.rs` 7 to 8).

### 3.2 The last queued focus and the repeat tests

Writing:

- `queueEvent` calls `_trackFocusObject` before anything else (`eventHandler.py` 52). It writes `lastQueuedFocusObject` for every `gainFocus` not below the lock screen while locked (177 to 183).
- Only an event that reached its queue point writes it.

Readers:

- The UI Automation repeat test, at arrival on the UIA thread (`UIAHandler/__init__.py` 902 to 922). It holds only when the last queued focus is a UIA object and its element compares equal to the sender and still has the keyboard focus. A `COMError` drops nothing.
- The MSAA repeat test, in the pump (`IAccessibleHandler/__init__.py` 772 to 778). It holds only when the last queued focus is an `IAccessible` object with its own child id 0 (`NVDAObjects/IAccessible/__init__.py` 863 to 872), and the new object's event ids equal its own.
- The foreground drops (843 to 865).
- The limiter's always-allowed objects (1025 to 1031).
- App modules: `explorer.py` 65 and `powerpnt.py` 463.

Order at NVDA's UIA focus arrival (`UIAHandler/__init__.py` 874 to 958), each step before the queue point:

1. not initialised;
2. the hung window;
3. the native check, 887;
4. the repeat test against the last queued focus, 902 to 922;
5. acceptance, 924 to 930;
6. the object's creation;
7. `shouldAllowUIAFocusEvent`, which reads `currentHasKeyboardFocus` (`NVDAObjects/UIA/__init__.py` 1632 to 1636);
8. `queueEvent`.

The listener's check thread makes the calls of steps 2, 3, 4 and 7 at delivery and puts their results in the tell (`Checked`: `probe`, `keyboard_focus` and `kept`, each check a `Result<bool, NoAnswer>`, with `worked`, the worker job's figures, `crates/verbatim-model/src/peer/tell.rs` 157 to 171). So Core can make every step at the arrival.

Order at NVDA's MSAA focus, in the pump (`IAccessibleHandler/__init__.py` 692 to 787):

1. acceptance;
2. the SDM child rule;
3. Java;
4. the object made through `winEventToNVDAEvent`, which drops a hung window, a ghost, and a window `isUIAWindow` claims (521 to 575), all calls;
5. the list redirect through `accFocus` (746 to 763), a call;
6. the repeat test;
7. `shouldAllowIAccessibleFocusEvent`, a walk of states (`NVDAObjects/IAccessible/__init__.py` 874 to 892);
8. `queueEvent`.

Steps 4 to 7 need calls. The drain makes them, inside the pump job or the job that drains, as NVDA's pump does (section 6.8).

Order at NVDA's foreground, in the pump (816 to 895):

1. acceptance;
2. the window is not `GetForegroundWindow()`: drop;
3. the last queued focus is a window object whose window descends from the foreground window: drop ("If there is a pending gainFocus, it will handle the foreground object");
4. the last queued focus is an `IAccessible` object with the same event ids: drop;
5. Java;
6. `winEventToNVDAEvent` with no cache, so hung, ghost and UIA windows are dropped, all calls;
7. `queueEvent("gainFocus", obj)`, with no repeat test and no `shouldAllowIAccessibleFocusEvent`.

`EVENT_SYSTEM_FOREGROUND` maps to `gainFocus` (`internalWinEventHandler.py` 36), so a foreground is queued as a focus on the window's object.

Coalescing: `pumpAll` runs only the newest valid focus or foreground of one pump cycle (1061 to 1093). Section 6.8 ports it as NVDA runs it, in the drain.

### 3.3 The foreground object

- `doPreGainFocus` (`eventHandler.py` 380 to 413): `setFocusObject`, then the removal of cancelled speech, which judges `isForegroundObject` against the old foreground object. Then, if `getFocusDifferenceLevel() <= 1`:
  - `objectInForeground()`, a live read of `GetForegroundWindow`'s object through the API NVDA picks for it (`NVDAObjects/__init__.py` 368 to 378);
  - failing that, `ancestors[1]`, else the focus itself;
  - `setForegroundObject`;
  - `executeEvent("foreground", ...)`, whose default `event_foreground` calls `speech.cancelSpeech()` and the vision handler (`NVDAObjects/__init__.py` 1382 to 1388).
  - Then `focusEntered` for the ancestors from the difference level (414 to 418), then the event's own `gainFocus`.
- `cancelSpeech` stops say-all first (`speech/speech.py` 217 to 233).
- Readers of the foreground object in NVDA's core:
  - `isForegroundObject` (`eventHandler.py` 240 to 242);
  - the title command, report status line and others in `globalCommands.py`, which are product-phase commands;
  - the watchdog's recovery (`watchdog.py`), which is not ported.

### 3.4 Focus speech

The path:

- `event_gainFocus` calls `reportFocus` (`NVDAObjects/__init__.py` 1204 to 1206 and 1365 to 1370).
- `speakObject(FOCUS)` calls `getObjectSpeech` (`speech/speech.py` 850 to 934).
- That calls `_objectSpeech_calculateAllowedProps` (937 to 1022), then `getObjectPropertiesSpeech` (693 to 841).
- That fetches each allowed property, drops a description equal to the name unless the reason is a change (752 to 757), and updates `_speakObjectPropertiesCache` (770 to 773).
- For a change it keeps only what changed, with the states split into gained and lost (777 to 786).
- For a focus it drops "selected" when one item is selected (797 to 816).
- Then `getPropertiesSpeech` (2013 to 2223), and a `FocusLossCancellableSpeechCommand` for a focus (824 to 830).
- Then the line of text for a focus with navigable text (905 to 923).

`getPropertiesSpeech` orders its output as follows:

1. name;
2. the role, unless it is a focus whose role is in `silentRolesOnFocus` (`controlTypes/role.py` 538 to 551) and which has a name, value or cell;
3. the value, unless the role is in `silentValuesForRoles` (554 to 561);
4. the states through `processAndLabelStates`;
5. the description;
6. the keyboard shortcut;
7. the cell's coordinates and headers;
8. the row and column counts;
9. current;
10. has details;
11. the placeholder;
12. "N of M" when `0 < index <= total`;
13. the level, put first for a tree or list item whose level differs from the last put first, and otherwise appended after the position, as "level N" (`speech/speech.py` 2191 to 2203);
14. the error message.

Classed:

- Preserve:
  - the name, role, value, states, description, keyboard shortcut, position, level and their order;
  - the allowed properties by reason;
  - the description-equals-name drop;
  - the cache;
  - the change diff;
  - the role and value silences;
  - the state rules.
- Omit, each because Verbatim's read carries no such property yet, written `TODO(port)` beside the allowed-props table: `roleText`, `errorMessage`, `current`, `hasDetails`, `detailsRoles`, `descriptionFrom`, the placeholder, the cell coordinates and headers, and the row and column counts.
- Omit the "only one item selected" rule (797 to 816), which needs `selectionContainer.getSelectedItemsCount(2)`, a read the batch has no step for. It is written `TODO(port): needs a design for the selection container's count`. Its absence says nothing extra: NVDA's rule removes "selected" and "selectable", and `_processPositiveStates` already removes "selected" for a selectable list item, tree item, menu item, row or check box on a focus (`controlTypes/processAndLabelStates.py` 73 to 86). Only another role, such as a selectable cell, can differ.
- Deferred to other items:
  - The line of text spoken for a focus with text (905 to 923), already a `TODO(port)` in `features/announcement/default.rs` 15. It is the text build's.
  - The `focusEntered` speech of presentable ancestors (`TODO(port)` in `default.rs` 24 to 30), which needs `isPresentableFocusAncestor`. The allowed properties for `FOCUSENTERED` are ported here, so that it only needs the presentability rule.

### 3.5 Out-of-turn input

- `KeyboardInputGesture._get_speechEffectWhenExecuted` (`keyboardHandler.py` 719 to 738): Shift alone pauses or resumes; every other key cancels, but for volume keys, unknown keys and the interrupt settings.
- `executeGesture` queues `cancelSpeech` or `pauseSpeech` in the event queue (`inputCore.py` 584 to 612), before the script. A modifier then raises `NoInputGestureAction` (629 to 630), so it runs no script.
- `isScriptWaiting()` (`scriptHandler.py` 333 to 334) counts queued scripts only. The caret watch ends at a queued script or a pending `gainFocus` (`editableText.py` 92 to 99). So a modifier's cut, which is no script, does not end it.
- A desktop switch (`IAccessibleHandler/__init__.py` 791 to 813):
  - When the input desktop is the user's, `_handleUserDesktop` runs 200 ms later and queues `gainFocus` on `objectWithFocus()` (809 to 813).
  - Otherwise `_handleSecureDesktopChange` (`winAPI/secureDesktop.py` 35 to 70) clears the modifiers, calls `cancelSpeech`, says "Secure Desktop" and focuses a sleeping object.

## 4. What the replaced code does

The new Core's partial versions, each with what replaces it:

| Today | Where | Becomes |
|---|---|---|
| `dropped_on_arrival`: a UIA focus with no keyboard focus, not native, or followed; an MSAA focus whose class says UIA | `machinery/focus.rs` 1149 onward | for UI Automation, the arrival chain (section 6.2), which keeps its three and adds acceptance and the repeat test; for MSAA, the drain (section 6.8), which keeps the class rule and adds acceptance, the menu bar and SDM rules, the foreground rules, the repeat and `shouldAllowIAccessibleFocusEvent` |
| The UIA repeat test at the job's turn against `LastAccepted` (`drops`) | `machinery/focus.rs` 1256 to 1263 | judged at the arrival against the last queued focus (change C2). `drops`' keyboard-focus half is already judged at arrival, so `drops` is deleted |
| The MSAA repeat test at the job's turn against `LastAccepted` (`repeats`) | `machinery/focus.rs` 1269 to 1274 | judged at the drain against the last queued focus's identity, as NVDA's `isDuplicateIAccessibleEvent` ([jobs and pump](jobs-and-pump.md), "The design: the drain as a wait of the running job"), by the built `Identity::repeats` (`crates/verbatim-model/src/peer/identity.rs` 137); `repeats` is deleted |
| `LastAccepted`, its writes at the commit and its readers: `Focus::held()` passing it to `drops` and `repeats`; `held_ids`' leak check; `accepted_id` and `accepted_object`, read by `tests/focus.rs` 49 and `tests/msaa.rs` 858 | `machinery/focus.rs` 64, 203 to 225, 585 to 600, 630, 774 to 778, 900 to 901 | removed: after the build no rule reads it, since both repeat tests judge `LastQueuedFocus`. `held_ids` takes the last queued focus's token instead; the two tests read `LastQueuedFocus` through a `sim` accessor. ADR 0003's "readers' last focus" is `LastQueuedFocus` (section 2) |
| Port markers in `machinery/focus.rs` at d020dcd6e: acceptance, 1825; the repeat at arrival, 1826; the foreground entry that empties the last focus accepted, 1918 to 1921; the foreground object's speech, 1437; the SDM and Java rules, 1934; a failed walk committing without its ancestors, 1841, 1983 and 2168; the speech itself, `announcement.rs` 260; `reportObjectDescriptions`, 342; the foreground as a focus, `what.rs` 879 | | each built here (the failed walk's by section 6.4's rule for a walk that read no line), except `reportObjectDescriptions`, which waits for the settings file's format (`commands.rs` 633) |
| `Job::Cut`, queued as `Kind::Other` ahead of a press's job; say-all stops in it | `machinery/commands.rs` 970 to 1010; `reducer.rs` 995 | kept as is: already NVDA's |
| A desktop switch away resets the key line at the arrival; the tell otherwise becomes nothing | `reducer.rs` 1282 to 1288; `what.rs` 892 | the reset is kept; the tell enters the unsorted events and the drain hands it on as `Drained::DesktopSwitch`, joining at the front (section 6.6) |
| `commit_and_run` cuts all speech when the walk met nothing, in place of dropping stale speech | `focus.rs` 2098 to 2108 | the foreground steps' cut on the same condition, after the stale drop (section 6.4) |
| The replay stops at a Shift that pauses | `crates/verbatim-scenario-replay/src/keys.rs` 70 to 75 | the speaker pauses (section 6.5) |
| The tell's `hidden_frame` and `hidden_frame_owned`, built by the listener from the platform's window read and carried, read by no rewrite code | `crates/verbatim-model/src/peer/window.rs` 52 to 59; `crates/verbatim-reader-rules-rewrite/src/event.rs` 642 and 658 to 659, `platform.rs` 240; `crates/verbatim-reader-windows/src/platform.rs` 584 | dropped (C3), with the rewrite platform's read of the mark; Verbatim's own windows are judged as NVDA judges its own (section 6.11). The GUI's mark (`crates/verbatim-gui/src/lib.rs` 561 to 566) stays while the old app, whose readers read it, is not deleted |

The old Core's behaviour, from the inventory traced through `verbatim-core`, `verbatim-app`, `verbatim-listener`, `verbatim-listener-logic`, `verbatim-input`, `verbatim-input-windows` and `verbatim-speech`. Each item is mapped to new code, a roadmap item, or a reason.

| Old behaviour (where) | Mapped to |
|---|---|
| A WinForms combo box's `ComboLBox` selection accepted whatever the foreground (`announcements/selection.rs` 107 to 114, 207 to 218) | rule 2's `requested` set, filled by the combo box behaviour, a `TODO(port)`; a regression case |
| Acceptance rules C8, in order (`focus/acceptance.rs` 107 to 180) | `should_accept`, the same rules, with its tests carried over (section 8) |
| Acceptance applied to candidates, UIA focus, caret, changes, progress, alerts, shows and selections (validity.rs 777, 802, 897, and the C9 sites) | the arrival, for every tell kind (section 6.1) |
| `exempt_from_foreground`, which keeps entries accepted other than by the foreground relation from the foreground stop (acceptance.rs 66 to 77; inbox.rs 532 to 591) | not needed. The rewrite has no foreground stop of waiting entries: it frees a reader by the half-second check ("Freeing a reader", design.md) and keeps what arrived, as NVDA keeps what it queued |
| Limiter caps and merges C6 and C7 (`event_queue/limiter.rs`) | NVDA's limiter ported whole on the unsorted events: the focus cache with its key and newest place, a foreground's two copies, the generic cache's merge, show and hide, the menu slot, and the caps of four focus items and ten per thread with the last focus's exemption ([jobs and pump](jobs-and-pump.md), "The requirements" and "The limiter and the drain's choice"). The UI Automation merge stays `Kind::replaces` (`machinery/kinds.rs` 80 to 86) |
| Stale frame drop C1 | the transport's generations (built) |
| System caret dropped while a console terminal is focused, C4 | the terminal's intake, a product-phase item (`what.rs` 895 is its marker) |
| UIA menu opening dropped while a focus is pending, C5 (`UIAHandler/__init__.py` 772 to 776) | not in the slice's items: the menus are a `TODO(port)` in `what.rs` 879. When ported, it judges `Core::focus_waits` |
| Focus validity rows C10 and C11: console element, `EXCEL6`, `MultitaskingViewFrame` overrides, hidden frame, `NoReader`, `NotInFront`, `LastFocusWindow`, `SameIds`, `OnMenu` | `NotInFront`, `LastFocusWindow` and `SameIds` become the foreground arrival rules (section 6.3). The overrides are app-module behaviour (extensions phase). The hidden frame's own object follows ADR 0003's "Verbatim's own windows have no exception": NVDA's own app module's rule silences a focus on it as on any invisible object of unknown role in Verbatim's own program (section 6.11). The menu rows go with the menus |
| Repeat test C12, MSAA by ids with `held_child <= 0`, UIA by runtime id and token focus (`focus/duplicate.rs` 22 to 63) | MSAA: `Identity::repeats` (built). UIA: the arrival test against `LastQueuedFocus` |
| The identity check, `UnlessSame`, with the speech fence (`versions.rs` 149 to 164) | Not carried: Dickson withdrew its approval (2026-12-09). Its parity bullet ("Duplicate focus suppression", third) is deleted, and two MSAA focuses on the same item say it twice, as NVDA does |
| Ignored processes' focus dropped at its answer, C13 | the protocol's change 5 (built: the ignored processes are read by Core's shell) and the listener's `Watch`; not this design's |
| The foreground report: queue record, focus record, outpost start, startup focus read, recovery set, foreground stop, `ForegroundMarker` emptying `versions.last` (inbox.rs 532 to 591) | Outpost start is the protocol's change 1 (built). The startup read is the start of live focus (roadmap item "Live focus spoken"). The recovery set is the reducer's hang check (built). The foreground stop is "Freeing a reader" (built). The marker's emptying is obsolete: NVDA's last queued focus is never emptied by a foreground (Dickson, 2026-12-10). The startup focus read is designed here (section 6.9) |
| Hook view from the foreground (`state.rs` 736 to 749) | the change 5 item ("Change 5's hook view integrity part, once the rewrite's Core has a hook view and a foreground record"), which reads this design's `Foreground` (section 6.4, "Open for change 5") |
| Title rule and entered window rule (`reduce.rs` 595 to 664), with the approved parity rows "Window announcement on switching applications" | Replaced by NVDA's own path: a foreground passing its arrival rules is a focus on the window's object, which says the window. The approved difference "a return ... is always spoken" ends: a return to a window whose focus did not change is silent, as NVDA's (Dickson, 2026-12-10). The approved "title always said when the focus enters a top-level window it was not in" holds through NVDA's two paths: the foreground focus on the window, or the window entered as a presentable ancestor (section 6.7) |
| Nameless whole-window focus says nothing; shell staging windows say nothing (`reduce.rs` 426 to 431; applications.rs 12 to 29) | NVDA has no such rule: a nameless window says its role. Listed in section 11 |
| Desktop name after the title (`desktop.rs` 56 to 61) | `handlePossibleDesktopNameChange` (`eventHandler.py` 361 to 375) is a separate behaviour; not in the slice's items, and not mapped here. Proposed as a follow-up |
| Properties read for a focus (`focus/mod.rs` 25 to 46) | `FocusRead` and `ControlRead` gain `KeyboardShortcut`, `PositionInSet`, `SetSize` and `Level`. `Cell`, `TableCounts` and `ValueFromSelection` stay with tables and combo boxes (product phase) |
| Spoken order, silent roles, silent values, state removal and negation, the level first (reduce.rs 2005 to 2299) | `speech.rs` in `features/announcement/`, ported from NVDA's source, not from the old code (the rewrite's rule), with the old tests' cases re-expressed (section 8) |
| `ReportedDetails.node` settings: description, keyboard shortcut, position, level, cell (details.rs 12 to 55) | NVDA's `reportObjectDescriptions`, `reportKeyboardShortcuts` and `reportObjectPositionInformation`: written as `TODO(port)` reading their schema defaults (all true in NVDA's `config/configSpec.py`) until the settings file's format carries them. Cell coordinates go with tables |
| `last_tree_level` (reduce.rs 728) | NVDA's `_speechState.oldTreeLevel`: a `LastReported<u32>` in the announcement's record (section 6.4). It is the "last tree level" the state plan lists as a plain last reported value |
| Entered containers' speech, the menu cut (`reduce.rs` entered-container rules) | `focus_entered` ported from NVDA (section 6.7), not from the old code |
| A dialog's own text spoken as the focus enters it (`verbatim-reader-rules/src/dialog.rs`; parity "Dialog text, which NVDA reads on entering a dialog", `docs/parity/focus-announcement.md` 36) | NVDA speaks it as the entered dialog's description (`NVDAObjects/behaviors.py` 189 to 194, `getDialogText` 92 onwards), and a group box's label text likewise (`NVDAObjects/IAccessible/__init__.py` 2389 to 2398). Both are the product phase's `Dialog` item (`docs/roadmap/product.md` 107), written `TODO(port)` in `presentation.rs`'s description; until it builds, an entered dialog says its name and role only, listed in section 11. The old code's dialog text is kept as the item's source of cases, not deleted by this build |
| Stale speech with `FocusNow.foreground` (reduce.rs 513) | `Core::expired` keeps the foreground object's speech (section 6.4) |
| Silent re-read after an outpost replacement | `reattach` (built) |
| Key speech effect rules (`verbatim-input/src/state.rs` 867 to 891) | kept: the hook's decision, carried as `KeySpeech` |
| `SpeechCut{key}` to Core, the fence, the terminal cut | `Job::Cut` (built). The fence is the speech reducer's `latest_key` drop (state plan, "The speech reducer"). The terminal cut is the terminal monitor's (product phase) |
| A key withdraws a caret key's watch; a lone modifier marks nothing | the caret job: a command that joins cancels the pass's ask at once (Dickson, 2026-12-09) and is seen at the next pass otherwise; a focus or a desktop switch is seen at the next pass. A modifier's `Cut` is no command, so it ends nothing, as NVDA's `isScriptWaiting` counts no cut |
| Alt reported as `QueueInput::Alt`, read by the UIA focus | the task switcher's port (`what.rs` 879); not this design's |
| Switch away from the user's desktop: stop speech, sleeping focus, strokes dropped, the terminal left; return: a focus read 200 ms later (input_desktop.rs 71 to 133) | Section 6.5: the stop and the return's read, as NVDA. The sleeping focus is the state plan's planned `Sleeping { restore }` and the secure desktop's item; written `TODO(port)` |
| Lock state (`QueueInput::Lock`) | the state plan's `Lock` record, not in these items |
| A hidden dialog's focus read postponed to its show (`crates/verbatim-core/src/focus/shown.rs` 1 to 13, its 20 tests in `shown_tests.rs`), under the rulings of 2026-11-19 and 2026-11-20 (`docs/parity/focus-context.md`, "A dialog's text") | Dropped: the rewrite matches NVDA, and a dialog focused while hidden is read when its event is processed, with no wait for the show (Dickson, 2026-12-09). `shown.rs` and its 20 tests are obsolete under that ruling. This build makes it so, since the drain reads a hidden dialog's focus when it takes it and the presentable ancestors say an entered dialog; so the parity entry's Verbatim paragraph and every approved bullet are replaced with NVDA's behaviour in step 8, the dialog's text itself still waiting for the `Dialog` item |

The rewrite's own code the jobs and pump design replaces, each mapped there:

| Today | Where | Becomes |
|---|---|---|
| `cx.run_pending(&press)` | `machinery/cx.rs` 553 to 558 | `cx.drain(Drain::Flush)`, with `cx.drain(Drain::Only)` beside it ([jobs and pump](jobs-and-pump.md), "The design: the drain as a wait of the running job") |
| `cx.due_in` | `machinery/cx.rs` 481; design.md 316 to 321 | renamed `cx.queue_after(delay, job)`: after the delay, the job joins the back of Core's queue and runs in turn, as NVDA's `core.callLater`; `cx.run_ahead_after(delay, job)`: after the delay, the job runs as soon as no job is running, ahead of everything waiting, and inside a drain, as NVDA's `wx.CallLater`, beside it ([jobs and pump](jobs-and-pump.md), "The caret wait, ported") |
| `Queue::round` as a bare id; the round begun at `Queue::next` and `hold` | `machinery/queue.rs` 711 to 720, 751 onward | `Round { Open { last }, Claimed { last }, Pumping }` and `Placed`, a round begun only at a pump ([jobs and pump](jobs-and-pump.md), "The design: the drain as a wait of the running job") |
| The caret watch: `WaitForCaret` and its step, `Waited`, `MIN_POLL_US`, `MAX_BOUND_US`, `Waits::CaretWatch`, `AbortedBy`, `KeyEffect::Ended`, the outpost's `Request::Waiting` and `Request::Looking` with `Watch`, `TORN_READS` | `crates/verbatim-model/src/peer/`; `machinery/queue.rs` 134; `crates/verbatim-outpost-logic-rewrite/src/lib.rs` 74 to 76, 397 to 421, and `watch.rs` 17; verbatim-reader-rules-rewrite's execute/look.rs (removed) 15 | the caret job and `Waits::CaretPass` and `Waits::Sleep`; every input and output is mapped in [jobs and pump](jobs-and-pump.md), "What the outpost's watch takes in and gives out, mapped", with each test |
| The listener's foreground hold, `Pending { Clear, Holding }` with its 20 ms timer | verbatim-listener-logic-rewrite's foreground.rs (removed) 11, 15 to 80 | #3831's deferral in the drain, `Defer::Until` ([jobs and pump](jobs-and-pump.md), "The design: the drain as a wait of the running job") |

Tests and scenarios that covered the old code are mapped in section 8.

## 5. Changes to standing records and rulings

- C1, `Foreground`'s meaning (Claude, 2026-12-09). The state plan's `Foreground { window, owner, kind }` is "the newest foreground item applied". The rewrite has no foreground item apart from tells: the protocol's design turns the listener's `Foreground` into an event (`docs/design/protocol.md` 55). This design makes `Foreground` NVDA's foreground object, written only by the focus commit's foreground steps. The input desktop and lock state stay planned beside it. The state plan and the fact tables' row are edited to say so. What the hook view's integrity part derives from is change 5's to decide; section 6.4 names the two choices.
- C2, both repeat tests judge the last queued focus, as NVDA does: the UI Automation one at the arrival, the MSAA one at the drain. This replaces the focus idioms' "Last queued focus against the focus executed" (Claude, 2026-12-05), whose trap (a focus refused after it was remembered) cannot arise: every judgement NVDA makes before its queue point is made before `LastQueuedFocus` is written, at the arrival or the drain, so only a focus NVDA would queue is written. With no reader left, `LastAccepted` is removed, and ADR 0003's "readers' last focus" are carried by `LastQueuedFocus`, whose 2026-11-13 ruling NVDA's record replaces (Dickson, 2026-12-10). `docs/porting/state.md` 69, which names `LastAccepted` as a third fact both tests judge, is rewritten by step 8 to say the last queued focus is the fact both tests judge.
- C4, changes to the rewrite design's approved queue plan (`docs/design/rewrite/design.md`, item 7): those of [jobs and pump](jobs-and-pump.md), "What it changes in the approved rules" and "States added and removed". In short: rule 7's back of the line gains two front-placed joiners, the pump job and a desktop switch; a round begins only at a pump; "only a command pumps" becomes a drain in two forms; the approved waits gain the drain and the sleep; the planned caps, menu slot and mouse rule are replaced by NVDA's limiter on the unsorted events. The per-feature alternative (a `FocusFrom` tag, MSAA replacement through `Kind::replaces`, `Told` and `Queue::drop_entry`) is not built.
- C5, D1's change: an MSAA focus's call-based judgements move from its job's turn to the drain (Dickson, 2026-12-09).
- C6, kept facts (Claude, 2026-12-10, under the roadmap item of Dickson, 2026-12-10). The state plan's "Shared shapes" gains `AsOf<O, T>` and `Generation<O>`, and its rules gain the roadmap item's: a fact a record owns and other code keeps, across a wait or in another record, leaves the record only as an `AsOf` stamped by it; values used within one step stay plain, read through `cx.read` so the world-change check judges them, and each record's plain getters are listed and narrowed (section 6.10). An owner's fields, `FactOwner` impl and `Seal` live in one record module that holds no job. The trait is `FactOwner`, not `Owner`, since `links::Owner` (`machinery/links.rs` 804), who awaits a request, is already imported by `reducer.rs`. The focus record moves to `machinery/focus/record.rs`; its `FocusGeneration` becomes `Generation<Focus>`, and its kept values become `AsOf<Focus, _>`. The state plan's "Focus speech" paragraph is rewritten so an utterance's subject is an `AsOf<Focus, Announced>`, marked at every Say and judged by `Focus::expired`; the speech module's `Subject` is renamed `Announced`, the name `focus.rs` already imports it by, since the model's `Subject` names a step's subject. The links' record of one `PeerGeneration`, `Generation` (`machinery/links.rs` 912 onward), is renamed `GenerationRecord`, so that it and `Generation<O>` are not two types of one name.
- C3, the window facts (`crates/verbatim-model/src/peer/window.rs`) are reshaped so that no relation exists without the window it relates to and no class is an empty string, and the hidden frame's two facts are dropped (section 6.1). The failed-calls build already made the tell's window a `Result<Option<Box<WindowFacts>>, NoAnswer>` and the parent's class an `Option<String>`; what remains is the facets, `Class`, `InFront`, `Active` and `Topmost`. This is a change to a message between Core and the listener. It adds no kind of message, so it is Claude's, recorded in the protocol's design. The tell's facts serve a UI Automation event's acceptance, a tell's routing and the callback's drops; an MSAA event's acceptance judges the drain's own reads ([jobs and pump](jobs-and-pump.md), "The design: the drain as a wait of the running job").

## 6. The design

### 6.1 Acceptance (`machinery/acceptance.rs`)

```rust
pub(crate) enum Acceptance { Accepted(Why), Refused(WhyNot) }
pub(crate) enum Why { NoWindow, BackgroundProgress, ShowClass, Toast, AnyWindow, DesktopWindow, CoreWindowActive, SharesRootOwner, InForeground, Topmost }
pub(crate) enum WhyNot { Hide, ShowClass, WindowGone, Unrelated }

pub(crate) fn should_accept(event: Named, window: Option<&WindowFacts>, background: Background, requested: &Requested) -> Acceptance
```

- `Named` is NVDA's event name a tell maps to, the input to `shouldAcceptEvent` and the key of rule 2's requests, as NVDA keys `_acceptEvents` by its event name. It is a closed enum (`GainFocus`, `ValueChange`, `Hide`, `Show`, `Alert`, `MenuEnd`, `SwitchEnd`, `DesktopSwitch`, `ElementSelected`, `Other`, `Untested`), made from `EventKind` by one total `match`:
  - `UiaProgress` maps to `ValueChange`, as NVDA maps a UIA progress bar's range value change (`UIAHandler/__init__.py` 227 to 239).
  - `PopupEnd` maps to `MenuEnd`.
  - `Foreground` and `MsaaFocus` map to `GainFocus`, and so does `UiaMenuOpened`, as NVDA names a UI Automation menu's opening `gainFocus` (`UIAHandler/__init__.py` 261).
  - `UiaElementSelected` maps to `ElementSelected`, NVDA's `UIA_elementSelected` (260), the name `_NetFrameworkWinFormsComboBox` requests, so rule 2 can match it.
  - `UiaPropertyChanged` is named by its payload's property, NVDA's `UIAPropertyIdsToNVDAEventNames` (`UIAHandler/__init__.py` 227 to 239): `Value` and `RangeValue` map to `ValueChange`, so rule 3 accepts them with background progress bars reported; the others to `Other`.
  - `SystemCaret` maps to `Other` and is tested, whatever winEvent it came from. The tell does not say whether it came from a caret show or a location change (`crates/verbatim-ia2/src/hook.rs` 127 to 128), and NVDA skips the test only for the show (`IAccessibleHandler/__init__.py` 1039 to 1059). So the pending row "A caret show is tested for acceptance as a location change is" (`docs/parity/text.md` 81) stays as it is.
  - Every kind NVDA tests at no point maps to `Untested`, which `should_accept` accepts without reading the window: `UiaNotification` (no call in `HandleNotificationEvent`, `UIAHandler/__init__.py` 1063), `Destroy` (handled before any test, `internalWinEventHandler.py` 101 to 103), the console kinds, `TerminalChanged` and `HungWindow`.
- `Background` is `Reported | NotReported`, read by the reducer at the arrival through `Core::setting`, as the fact tables plan the background-setting stamp (row "Settings values": "the background-setting stamp (reducer, at arrival)"); it is a read of an in-turn record, not a write, and nothing stamps it on the entry, since nothing reads it later.
- `window: None` is NVDA's event with no window: `Accepted(NoWindow)`, rule 1. `Some(facts)` runs rules 3 to 12 in order.
- `should_accept` takes only a window that was found or truly absent. The tell's window is `TellWindow = Result<Option<Box<WindowFacts>>, NoAnswer>` (`peer/window.rs` 67). A UI Automation event's caller maps its four shapes first, by one total `match`, since what a miss means differs by API; an MSAA event never reaches acceptance with its told window:

  | The window | A UI Automation event, at the arrival |
  |---|---|
  | `Ok(None)`: the walk found no window, a notification's walk failed, or the window found no longer exists, its facts read as none (`crates/verbatim-reader-rules-rewrite/src/event.rs` 471 to 477, 495, 637 to 640) | `should_accept(.., None, ..)`: accepted, rule 1 |
  | `Ok(Some(facts))` | `should_accept(.., Some(&facts), ..)` |
  | `Err(Gone)` or `Err(Failed(_))`: the walk to the event's window had no answer (`event.rs` 479 to 482) | `should_accept(.., None, ..)`: accepted as having no window, as NVDA's failed nearest-window walk gives none and its handler skips the test (`UIAHandler/__init__.py` 822 to 838, 925 to 930) |
  | `Err(Defect)`: the reader broke its own rule, which it logged as its defect | not judged: the tell's fate logged on its trace as `Dropped(ReaderBroke)`, and the tell makes no entry |

  An MSAA tell whose window is not `Ok(Some)` is dropped by the listener at its callback (`crates/verbatim-listener-logic-rewrite/src/lib.rs` 170 to 172), as NVDA's callback drops an invalid window (`internalWinEventHandler.py` 112 to 133), but for a `Destroy`, which it takes whatever its window (167 to 169) and which is `Untested`. At the drain an MSAA event is judged with the facts `Shell::Acceptance` reads for its window, which answers them or `Gone`: `Gone` is `Refused(WindowGone)`, logged `Dropped(WindowGone)`, as NVDA makes no object for an invalid or destroyed window and the event goes no further (`IAccessibleHandler/__init__.py` 671 and 738); its failure on a window that exists is the drain's `Defect`, the batch dropped ([jobs and pump](jobs-and-pump.md), "The drain's failures").

  `Dropped(ReaderBroke)` joins the logged fates `Dropped(WindowGone)` and `Dropped(Unread)` ([jobs and pump](jobs-and-pump.md), "Each candidate's fate"): Core's own log names only the tell's fate, since the reader logged the defect where it broke its rule (Claude, 2026-12-10). It is never taken for an absent window or a gone one, so a reader's bug can neither let an event through acceptance nor pass as NVDA's refusal.
- Its callers: `judge_arrival`, for a UI Automation event, with the tell's facts; and the drain, for each MSAA event in turn, with the facts `Shell::Acceptance` read for its window ([jobs and pump](jobs-and-pump.md), "The design: the drain as a wait of the running job").

The window facts, reshaped (C3) so that each miss is a variant and no relation exists without its window:

```rust
pub struct WindowFacts {
    pub window: Facet, pub parent_class: Option<Class>, pub root: Facet, pub root_owner: Facet,   // parent_class None: no parent, or it has gone, as today
    pub topmost: Topmost,                       // enum Topmost { Neither, Window, Root, Both }
    pub foreground: Option<InFront>,            // None: Windows names no foreground window
    pub active: Option<Active>,                 // None: the foreground thread has no active window
    pub desktop: bool,
}
pub struct InFront { pub window: WindowHandle, pub class: Class, pub process: Option<Pid>, pub window_is: Relation, pub root_owner_is: Relation, pub same_root_owner: bool }
pub struct Active { pub window: WindowHandle, pub window_is: Relation }
pub struct Facet { pub handle: WindowHandle, pub class: Class, pub process: Option<Pid>, pub thread: u32 }   // the rewrite's own facet: `WindowFacet` (`tell.rs` 63) is the old Core's too, and is left as it is
pub enum Class { Named(NonEmptyString), Unnamed }   // GetClassName failed or gave ""
```

- `InFront`'s window, class and process come from the same `Platform::window` the listener already calls for each facet (`facet`, `crates/verbatim-reader-rules-rewrite/src/event.rs` 602 to 610, the Windows side in `crates/verbatim-reader-windows/src/platform.rs` 562 to 587), on the window `Front::read` names (`event.rs` 147 to 158, `GetForegroundWindow` through `verbatim_win32::window::foreground_window_handle`). Every call it makes is a call to Windows only, and none sends the window or its thread a message, so none can wait on the application:
  - `IsWindow` (`crates/verbatim-win32/src/window.rs` 58 to 61);
  - the class, `GetClassNameW` (`window.rs` 116 to 123), which reads the window's class from Windows' own record; the window's text, which would send `WM_GETTEXT` through `GetWindowText`, is not read (where the code reads text it uses `InternalGetWindowText`, `window.rs` 63 to 72);
  - the serving process, `node_window` (`crates/verbatim-win32/src/window_facts.rs` 246 to 261): `GetWindowThreadProcessId` (`window_owner`, `window.rs` 593 to 599), `GetAncestor` for the top-level window and root owner (`window.rs` 323 to 336), `GetDesktopWindow` (100 to 102), and `Owner::serving` (`window_facts.rs` 96 to 128), which for a console window only reads the console host with `NtQueryInformationProcess` (`crates/verbatim-win32/src/provider.rs` 284 to 304) or the event thread's process with `OpenThread` and `GetProcessIdOfThread` (266 to 277), both calls on processes, not windows;
  - and, read by the same function but not needed by `InFront`, `IsWindowVisible` (`window.rs` 78 to 80), `GetWindowLongW` for the extended style (641 to 647) and `GetPropW` (238 to 242).

  So `InFront` adds no call that could hang to the listener. Its cost is these local calls once per tell whose window differs from the one in front.
- `Relation` stays `Equal | Under | Outside`.
- `desktop` is a yes-or-no fact of the window, so it stays `bool`. `hidden_frame` and `hidden_frame_owned` (`peer/window.rs` 52 to 59) are dropped, with the rewrite platform's read of the frame's mark (`crates/verbatim-reader-rules-rewrite/src/platform.rs` 240; `crates/verbatim-reader-windows/src/platform.rs` 584): no rewrite code reads them, only carries them (`event.rs` 642, 658 to 659), and ADR 0003 rules that Verbatim's own windows have no exception (line 107). A focus on Verbatim's hidden frame is judged as NVDA judges a focus in its own process (section 6.11).
- The listener's `verbatim-reader-rules-rewrite/src/event.rs` builds the new shape. The old Core's `AcceptanceFacts` and `WindowFacet` (`verbatim-model/src/tell.rs` 63 to 143) are not touched, since the old Core is deleted later; the rewrite's window facts stop importing `WindowFacet` from it (`peer/window.rs` 10) and keep importing `Relation`, which is unchanged.

### 6.2 The arrival chain and `LastQueuedFocus`

The reducer's `event` (`reducer.rs` 1277 onward) calls one function in place of `dropped_on_arrival` (`machinery/focus.rs` 1149):

```rust
pub(in crate::machinery) fn judge_arrival(tell: &Tell, last: &LastQueuedFocus, background: Background, requested: &Requested) -> Arrival
pub(in crate::machinery) enum Arrival {
    Dropped(Refusal),                 // logged as Decision::Refused(refusal) on the tell's trace; no entry is made
    Broken,                           // the tell's window is Err(Defect): logged Dropped(ReaderBroke) on the tell's trace; no entry is made
    Event,                            // queued as today's Kind::Event
    Focus(QueuedFocus),               // Kind::Focus; the reducer writes it into LastQueuedFocus as the entry joins
    Unsorted,                         // an MSAA tell: into the unsorted events, judged at the drain (section 6.8)
}
```

`judge_arrival` (named so as not to clash with `Reducer::arrive`, the queue's join) is pure: it reads the tell, the last queued focus and the setting, and returns a value. The reducer applies it. The tell's probe is written into `core.verdicts` before `judge_arrival` is judged, for a dropped tell too, as today (`reducer.rs` 1306 and 1332) and as NVDA's `isUIAWindow` cache keeps a probe whatever becomes of its event.

Every listener tell's trace begins at the tell, before `judge_arrival`, as today's trace of a joined tell begins: `Began::Event { at: tell.at, check }`, `check` being `Check::Checked(worked)` from the tell's `Checked` or `Check::Unchecked` (`reducer.rs` 1291 to 1295), made by `begin_trace` into the tell's `Cause`. The reducer then applies the arrival on that trace: `Dropped` and `Broken` log their one decision there (`log_of`, `reducer.rs` 900 to 903), so a refused tell's trace is its refusal alone; `Event` and `Focus` join with the `Cause` through `Reducer::arrive`, which takes it (`reducer.rs` 1347); `Unsorted` keeps it beside the tell in the limiter's entry, the tell's fate at the drain is logged on it, and a chosen tell's entry joins with it ([jobs and pump](jobs-and-pump.md), "Each drained entry's cause"). A follow's tell keeps today's path, its trace begun as it joins its watch's result (`reducer.rs` 1297 to 1314).

Per kind, in NVDA's order:

- `UiaFocus` (`UIAHandler/__init__.py` 874 to 958):
  1. Followed: dropped, as today.
  2. Not native: `Refused(NotNative)`.
  3. The repeat: `last.uia_repeat(&checked.kept)`, which holds when `last` is `Element { token, .. }` and `kept.of(token) == Some(Ok(true))` (`Kept::of`, `peer/tell.rs` 183): `Refused(Repeat)`. A read with no answer, `Some(Err(_))`, drops nothing, as NVDA's `COMError` drops nothing; an `Err(Defect)` there was logged by the listener at its defect target and is not read as an answer.
  4. Acceptance with `GainFocus`, the window mapped as section 6.1's table: `Refused(Acceptance(why))`, or `Broken`.
  5. The keyboard focus read `Ok(false)`, by the built rule `event::unfocused` (`machinery/event.rs` 48 to 50), the one rule for the tell as it arrives and the event it becomes: `Refused(NoKeyboardFocus)`. An `Err` drops nothing.
  6. Otherwise `Focus(QueuedFocus::Element { token, root })`, an immediate pump asked ([jobs and pump](jobs-and-pump.md), "What asks for a pump").

  The checks are the tell's `Checked`, whose `kept` and `keyboard_focus` are the values `event::Found` keeps for the job (`machinery/event.rs` 34 to 78); `judge_arrival` reads them before the tell is parsed into its event, and nothing of `Checked` is copied into a record. The listener keeps nothing of its own for a token beyond what Core holds, so the token in `LastQueuedFocus` joins the held view. Excel's `shouldAllowDuplicateUIAFocusEvent` is a `TODO(port)` for the extensions phase.
- Every MSAA tell, `MsaaFocus`, `Foreground`, `DesktopSwitch` and the generic kinds: `Unsorted`, after the callback's drops the listener already makes (`crates/verbatim-listener-logic-rewrite/src/lib.rs` 170 to 238, `takes_of_class` at 225, `ShellForeground` included). Its acceptance, the menu bar and SDM rules, the class that says UI Automation, the foreground rules, the repeat and `shouldAllowIAccessibleFocusEvent` are the drain's (section 6.8), judged against the last queued focus as it stands at the drain, as NVDA's `pumpAll` judges them.
- Only the listener's tells take these arms. A follow's tell (`Teller::Follow`, `reducer.rs` 1161 and 1297 to 1314) is routed to its watch before `judge_arrival` and keeps its kind; it never enters the unsorted events or writes `LastQueuedFocus`.
- Every UI Automation kind other than the focus: acceptance; `Event` when accepted, `Dropped` or `Broken` otherwise.

The listener tells only the kinds Core's filters name (`crates/verbatim-listener-logic-rewrite/src/lib.rs` 492). `tell_filters` (`reducer.rs` 2351 to 2357) inserts, beside the focus kinds and `DesktopSwitch`, as the machinery's own, `Foreground` and the kinds the drain's foreground rules, menu slot and fake focus read: `MenuStart`, `MenuEnd`, `PopupStart`, `PopupEnd` and `SwitchEnd` (section 8.2, step 3).

```rust
// in `Queue`, beside the line: the reducer's bookkeeping, written as a focus joins
pub(crate) struct LastQueuedFocus(Option<QueuedFocus>);       // None at start, and after the listener whose token it held ended
pub(crate) enum QueuedFocus {                                 // what a focus that joins writes
    Element { token: IdRef<Token>, root: RootWindow, caret: CaretTarget },   // a UI Automation focus, by the listener's token
    Object { identity: Option<Identity>, root: RootWindow, role: Option<Role>, caret: CaretTarget },  // an MSAA focus or a foreground the drain queued, or the object with the focus: its event ids and the object's own child id, as its read gave them
}
pub(crate) enum RootWindow { Known(WindowHandle), Unknown }    // Unknown: the tell had no found window
```

- `Object` holds the object's `Identity`, whose MSAA arm carries the event ids and `held_child`, the object's own child id after the drain's read and list redirect, which NVDA's repeat test judges (`isDuplicateIAccessibleEvent`, `NVDAObjects/IAccessible/__init__.py` 863 to 872: never a repeat when the queued object's own child id is above 0). The built `Identity::repeats` judges exactly that (`crates/verbatim-model/src/peer/identity.rs` 137). A foreground the drain queues holds its window object's identity, child 0.
- `CaretTarget` (`Takes`, `IgnoresWordDocument`) is the fact NVDA's caret redirect judges of its last queued focus, recorded at the join; NVDA's IAccessible2 exclusion waits for a reader that reads whether an object answers for `IAccessible2`, a port marker on the type ([jobs and pump](jobs-and-pump.md), "The caret redirect's exclusions, judged where NVDA judges them").
- The reducer is the one writer: as a UI Automation focus joins at its arrival; as a `Drained::Focus` joins at the drain's hand-over; as the desktop return's focus and the startup focus join (sections 6.6 and 6.9), since NVDA's `_handleUserDesktop` and `_setInitialFocus` each queue `gainFocus` (`IAccessibleHandler/__init__.py` 809 to 813; `core.py` 422 to 435); and at the listener's end, which sets a value of that generation to `None`, so no record names an ended generation's id (the state plan, "Invariants no type holds").
- It and its methods live in `machinery/queue/last_focus.rs`, the one module that reaches its fields; the drain, `machinery/drain.rs`, is not that module. Its readers judge it only through its methods, each made at the moment of deciding: `uia_repeat(&Kept)` at the arrival, `repeated_by(&Identity)`, `drops_foreground(window, ids)`, `always_allowed(..)`, `caret_target()` at the drain, `is_set()` at the startup job's turn, and the held view's token. No method returns the value or a copy of it, so no reader can keep it across a wait (section 6.10).
- No `Told` version is built: with the limiter ported, an MSAA event waiting in the unsorted events is outside the record, as in NVDA's limiter, so one value is NVDA's record.
- The state plan's planned `Told { token, place, role, since: Fence }` carried the old Core's identity check and menu rule. Neither has a reader, so they are dropped from the plan.
- A focus refused at the arrival or at the drain never counts as waiting: it makes no entry, so `Queue::focus_waits` never sees it. This is NVDA's `isPendingEvents("gainFocus")`, which counts only queued events (`eventHandler.py` 90 to 106).
- Below the lock screen: NVDA skips writing an object below the lock screen while Windows is locked (`eventHandler.py` 177 to 183). Core has no lock record yet (state plan, planned `Lock`). Written `TODO(port)` at the reducer's write, judged when the lock item builds `Lock`.

### 6.3 The foreground taken as a focus

NVDA's `processForegroundWinEvent` (816 to 895) runs in the drain: acceptance, not in front, the focus within it, the same ids, Java, and the object made with its `isUIAWindow` judgement, all with the calls NVDA makes there ([jobs and pump](jobs-and-pump.md), "The design: the drain as a wait of the running job"). A foreground the drain chooses is handed to the reducer as `Drained::Focus` with the window's object already read, and joins as a focus job on that object, as NVDA queues `gainFocus` on it.

That focus job is the MSAA focus job entered for a drained foreground, which:

- Empties nothing at a foreground, as NVDA's `lastQueuedFocusObject` is never emptied once set (Dickson, 2026-12-10).
- Skips the repeat test and `shouldAllowIAccessibleFocusEvent`, as `processForegroundWinEvent` queues with neither (893).
- Walks to the line held, commits and runs the lists as any focus. The window's object is spoken by `gain_focus` for reason `Focus`.

So the focus inside a window brought to the front meets the window, the committed focus, in its walk, and enters only what lies below it.

### 6.4 The foreground object (`machinery/foreground.rs`)

```rust
pub struct Foreground { object: ForegroundObject }
enum ForegroundObject {
    Unset,                                                        // before the first commit at difference level 1 or less
    Object { identity: Option<Identity>, window: NodeWindow },     // identity None: nothing tells it from another, as for a line entry
}
```

The commit's foreground steps, in `commit_and_run`, after `Core::commit` and its `DropStaleSpeech`, before the `FocusEntered` lists, when the commit's difference level is at most 1:

1. The difference level. NVDA's is the number of old line entries kept, counting the desktop at index 0 (`api.py` 120 to 139), so it is at most 1 exactly when the new focus's line shares nothing with the old below the desktop. Verbatim's held line holds no desktop entry; its outermost place is the top-level window (the held line's places, `Focus::held`, `machinery/focus.rs` 774 to 817). A walk that ends at the top (`WalkEnd::Top`) having met nothing gives that level directly. A walk can also end early with nothing met: at a process boundary below its top-level window (`WalkEnd::ProcessBoundary`), at a plain window or at its depth (`WalkEnd::PlainFrom`), or at a parent read with no answer (`WalkEnd::ParentFailed { why, from }`, `crates/verbatim-model/src/peer/batch.rs` 207, made by `after_failed_parent`, `crates/verbatim-reader-rules-rewrite/src/node.rs` 303 to 311, the other ends by `walk_step`, 259 to 287; `met()` meets nothing at each, `machinery/focus.rs` 2074 to 2091), where NVDA's walk would go on: past a process boundary or a plain window by windows, and past a failed parent from the window, as NVDA's chain goes on from the window when an object's parent cannot be read. NVDA's chain goes on by windows from each of these: past a process boundary or a plain window by `Window.parent`, `GetAncestor(GA_PARENT)` (`NVDAObjects/window/__init__.py` 287 to 293), and past a failed parent read by the same fallback, since a UI Automation object whose parent read fails, or an MSAA object whose `accParent` gives nothing, returns `super().parent`, the window's parent (`NVDAObjects/UIA/__init__.py` 2136 to 2145; `NVDAObjects/IAccessible/__init__.py` 1242 to 1261). Core decides without walking on, from the continuation window the walk carries (Claude, 2026-12-10):

   - None, or the desktop: NVDA's next ancestor is the desktop, which every old line holds at index 0, so the level is 1 and the steps run. A `ParentFailed` with `from: None` is this case, and so is a `from` that is the parent of a top-level window, which Core tells from the walk's last entry read: its window is its own top-level window (`NodeWindow::top_level`, `GA_ROOT`, `crates/verbatim-model/src/peer/program.rs` 156 to 157), so its parent is the desktop. No new read and no new fact.
   - A window below the desktop (`ProcessBoundary`, `PlainFrom`, or `ParentFailed` from a window that is not a top-level window's parent): NVDA's chain reaches that window's top-level window, the focus's `NodeWindow::top_level`. If it differs from the committed focus's top-level window, or there is no committed focus, NVDA's walk meets nothing but the desktop, level 1, and the steps run; if it is the same, it meets that window, level 2 or more, and they do not. The same comparison is exact for a walk that ended at the top having met nothing.

   So the steps run when the walk met nothing and either its continuation is the desktop or none, or the top-level window changed. Each case compares handles already held, with no read. Where NVDA's top-level window object differs while the handle is the same (a window whose object NVDA reads through another API between two focuses) the two may differ; no capture shows it.

   A walk that read no line at all, whose ancestors step failed (the three `TODO(port)` markers, `machinery/focus.rs` 1841, 1983 and 2168, where `line?` ends the job today), is resolved by its failure, each by one arm of a total `match` on the `StepFailed`, in place of the `?`:
   - `NotThere` or `Failed(Failure::Call(_))`: the focus's own parent read had no answer and the walk had no window to go on from, since the focus's window is its own top-level window (`after_failed_parent` gives none only then, `crates/verbatim-reader-rules-rewrite/src/node.rs` 303 to 311, called at 866). NVDA's fallback is that window's parent, the desktop (the sources above), so its walk meets the desktop: Core commits the focus with no walked ancestors and `met: None`, at level 1, and the foreground steps run, by the first case above. This replaces the markers' "commits the focus without its ancestors".
   - `Failed(Failure::PastDue)`: the chain's due passed; the job ends with nothing committed, the approved loss of `docs/parity/focus-events.md`, "A focus whose element is gone before its read", first bullet (Dickson, 2026-11-07).
   - `Failed(Failure::Defect)`, `Failed(Failure::NoUnit)` or `Refused(_)`: a reader's broken rule, or an answer no ancestors step gives; logged as the job's `GaveUp` with its failure, as any failed step is, and the job ends. Never taken for an empty line.

   With the commit made, nothing in steps 2 to 8 differs for it.
2. The window in front, from one source on every commit path (`gain` for a UI Automation or drained focus, `execute` and `Cx::focus_now` for a focus a feature names, `machinery/focus.rs` 2144 to 2155, the fake focus, the desktop return and the startup focus): a live read made by the steps themselves, `cx.blocking(Shell::focus_window(Relation::Foreground))` (section 8.5; today's `Shell::foreground_window`, `machinery/work.rs` 234), at the commit, as NVDA's `doPreGainFocus` reads `objectInForeground()` live when the focus executes. The work's answer gains the window's serving process, a call to Windows only, as the desktop return needs too. Core keeps no copy of it, and no outpost reads `GetForegroundWindow` for Core. The tell's `InFront` stays for acceptance only. Cost: one shell work, a hop and two wakes, per commit that reaches the top, which is a window switch.
3. Its API: the class rule, else the standing verdict, else a probe, exactly as an MSAA focus's window is judged (`api_at_first_turn` and its probe), which is NVDA's `isUIAWindow` in `findBestAPIClass(relation="foreground")` (`NVDAObjects/__init__.py` 368 to 378).
4. Read the object in front: `cx.ask(thing, ReadStep::<ForegroundRead>::of(Subject::Window { which: WindowOf::Handle(window), backend, visible: false }))`, with `thing` made from that window and its serving process. `ForegroundRead` is a new `property_set!` in `features.rs` beside `FocusRead`, holding what `ForegroundObject::Object` keeps: the object's identity, which every read carries, and its `NodeWindow`, read as the line entries' are; no property beyond those is read. The request names the window it reads, so Core's shell's hang check sees it (ADR 0003, "A frozen window"), and the outpost of that window's own program makes the call. No new step.
5. A read that failed: the line's entry just below the desktop, else the focus, as NVDA's fallback (405 to 410). With no window in front, the shell's read answers the desktop window, as NVDA's `objectInForeground` does, and a desktop window, a ghost or a hung window in front is read plain by the listener (section 8.5), so this fallback serves only a failed read.
6. NVDA reads the window in `doPreGainFocus`, as the focus executes; the steps read it at the commit, the same moment.
7. Write `Foreground` through `cx.change`, the record's one writer.
8. `event_foreground`: NVDA's `cancelSpeech`, the existing `Shared::stop_all_speech` (`reducer.rs` 2272 to 2275), which stops say-all and emits `Effect::StopAllSpeech`.

This replaces `commit_and_run`'s cut when the walk met nothing (`focus.rs` 2098 to 2108), which stands in for the same cut on the same condition: the cut now comes after the stale drop and the foreground read, as NVDA's does.

`Core::expired` keeps an utterance whose subject is the foreground object, judged by the record's one method, `Foreground::is(&Identity)`, NVDA's `isForegroundObject` (`eventHandler.py` 240 to 242: `is` or `==`). The record hands out no value (section 6.10). It judges against `Foreground` as it stands before the steps, as NVDA's removal runs before `setForegroundObject`.

Its reader for this phase is `Core::expired` alone. Open for change 5: the hook view's integrity part needs the program in front. Its two candidates are this record's `window.program` (NVDA's foreground object, which changes only at a focus) and the window in front that each tell carries (`facts.foreground`). Change 5's design chooses, with its own facts table; this design does not.

A desktop return's tell is no focus tell and carries no focus's window; its read is section 6.6's.

### 6.5 Focus speech (`features/announcement/speech.rs`)

Ported from NVDA's functions named in section 3.4, in their order and names:

- `allowed(reason, reports_text, role) -> Allowed`, NVDA's `_objectSpeech_calculateAllowedProps`. `Reason` gains `FocusEntered` and `OnlyCache` (NVDA's `OutputReason`). `Allowed` is a struct of `bool`s, one per property Verbatim reads, each an independent permission as NVDA's dict is.
- `properties_speech(reason, values: &Values) -> Speech`, NVDA's `getPropertiesSpeech`, over `Span`s: `label`, `role`, `value`, `state` and `lacks`, `description`, `shortcut`, `position`, `level`.
- `label_states(role, states, reason, gained, lost) -> Vec<Span>`, NVDA's `processAndLabelStates`.
  - It is sorted by NVDA's state order: a const table mapping each `State` to the position NVDA's `State` value has in `controlTypes/state.py`, since Verbatim's `State` declaration order differs.
  - NVDA states Verbatim's `State` lacks have no rule written for them: `EDITABLE`, `DEFUNCT`, `MODAL`, `INDETERMINATE`, `DRAGGING`, `DRAGGABLE`, `CLICKABLE`, `HALFCHECKED` (Verbatim's `Mixed` is mapped to it), `HALF_PRESSED`, `ON`, `SORTED`, `DROPTARGET` and `INTERNAL_LINK`. A `TODO(port)` lists them for when the state set grows.
- `object_properties_speech(cx, on, presented, reason, allowed)`, NVDA's `getObjectPropertiesSpeech`. It fetches from `Presented` only what `allowed` allows, applies the description rule, and caches it in `Reported` (built). For a change it keeps only what changed, against the cache. It then calls `properties_speech`. The tree level first is judged against a `LastReported<u32>` "level put first", NVDA's `_speechState.oldTreeLevel`, a field of the announcement's own record in `Features`.
- `speak` becomes: `allowed(reason, TextContent::of(..), role)` for `Said::Object`, or the one property for a change; then `object_properties_speech`; then `utter` (built). `remember` is `OnlyCache`.

`Presented` gains `shortcut`, `position: Option<Position>` and `level: Option<u32>`. Each property read is `Result<Option<T>, AppFailure>` (`crates/verbatim-model/src/peer/read.rs` 14), so `Presented::read` takes each new one through `or_empty()`, as it takes the name, role, value, states and description (`features/announcement.rs` 56 to 61): a failed read of the shortcut, the position in set, the set size or the level is absent, and nothing is said of it.

- `Position { index: NonZeroU32, of: Option<NonZeroU32> }`.
- NVDA speaks "N of M" only when `0 < index <= total` (`speech/speech.py` 2183 to 2192). A position with no total, or with an index above it, is held as read and not spoken.

`Reported` caches them as NVDA's cache does.

### 6.6 Out-of-turn input

- A `DesktopSwitch` tell enters the unsorted events; the drain hands it on in its place among the events as `Drained::DesktopSwitch`, which joins with `Placed::Front`, ahead of every waiting entry, as NVDA handles it inside `pumpAll` ([jobs and pump](jobs-and-pump.md), "The desktop switch at the front"). Drained during a caret key's wait, it ends that wait and says no unit (the caret job's step 3, [jobs and pump](jobs-and-pump.md), "The caret wait, ported"), Dickson's ruling of 2026-12-03 upheld on 2026-12-09: NVDA's wait goes on and says the key's unit after "Secure Desktop" (section 11). It ends no other wait. The arrival's key line reset stays (`reducer.rs` 1282 to 1288).
- Its job, `machinery/desktop.rs`, ports `processDesktopSwitchWinEvent`:
  - `Payload::DesktopSwitch { input_desktop_open: true }`: a due of 200 ms, NVDA's `callLater(200, ...)`, made by `cx.queue_after`, its ticket held in a `DesktopReturn { Idle, Due(Ticket) }` field of the input desktop's record, the state plan's planned record beside `Foreground`, since a due's ticket lives in the variant that waits for it. No commit cancels it: NVDA's `_handleUserDesktop` always runs and queues `gainFocus` with no repeat test, so the focus is said again even when a focus was committed in the 200 ms, and Verbatim does the same. A second switch back within the 200 ms replaces the ticket, where NVDA runs both calls and says the focus twice; listed in section 11. The due's job runs `object_with_focus` (section 6.9), as NVDA's `_handleUserDesktop` calls `objectWithFocus()` when its timer runs, and the focus joins as a queued focus, writing `LastQueuedFocus`, as NVDA queues `gainFocus` on it with no repeat test (`IAccessibleHandler/__init__.py` 809 to 813). The outcomes ADR 0003 rules for this read ("A frozen window", Dickson, 2026-11-19) hold: a ghost in front commits NVDA's plain window, spoken; no window in front commits the plain desktop, "Desktop window"; a hung or gone window says nothing. Both plain outcomes are read as plain nodes by the listener in the focus speech build (section 8.5; Dickson, 2026-12-10); until then each gives no object, logged as `NoObject::Plain` (section 6.9).
  - `input_desktop_open: false`: `Shared::stop_all_speech`, then `cx.say(Message::SecureDesktop)`, at normal priority until speech has priorities, where NVDA's is `NOW` (section 11). The message is new, NVDA's string "Secure Desktop". Then `TODO(port)`: the sleeping focus, the state plan's planned `Now::Sleeping { restore }`, built with the secure desktop and lock item.
- The replay's speaker (`crates/verbatim-scenario-replay/src/speaker.rs`) gains `enum Playback { Speaking, Paused { since: Time } }`:
  - `TogglePause` flips it, as NVDA's `pauseSpeech`.
  - A `Cancel` ends a pause, as `cancelSpeech` sets `isPaused` false (`speech/speech.py` 233).
  - While paused, no utterance's time to be heard runs.
  - `keys.rs` 70 to 75 then calls the speaker in place of `self.stop(pause)`.

### 6.7 The presentable ancestors the focus enters

NVDA (`eventHandler.py` 417 to 419): after the foreground steps, `focusEntered` runs on each ancestor of the new focus line from the difference level on, outermost first. Its default handler (`NVDAObjects/__init__.py` 1358 to 1363) cuts speech and says nothing for a menu bar, a popup menu or a menu item, and otherwise speaks the ancestor with reason `FOCUSENTERED` when `isPresentableFocusAncestor` holds.

The rewrite already runs the `FocusEntered` list for each entered ancestor, outermost first (`machinery/focus.rs` 2111 to 2121, with `Entered` lent each), and today's default handler says nothing (`features/announcement/default.rs`, the `TODO(port)` above `focus_entered`). This design fills it:

```rust
pub async fn focus_entered(cx: &mut Cx, on: &On, ancestor: &Entered) -> Result<Verdict, Ended> {
    if ancestor.presented().role.is_menu() { cx.stop_all_speech(); return Ok(Verdict::Pass) }   // Role::MenuBar, Role::Menu (NVDA's POPUPMENU), Role::MenuItem
    if presentable(ancestor.presented(), ancestor.shape()) { speak(cx, on, ancestor.presented(), Reason::FocusEntered, Said::Object) }
    Ok(Verdict::Pass)
}
```

`presentable` and `presentation` live in a new `features/announcement/presentation.rs`, ported rule for rule:

- `presentation(..) -> Presentation { Unavailable, Layout, Content }`, NVDA's `_get_presentationType` (909 to 979):
  1. `Invisible` among the states: `Unavailable`.
  2. A landmark or region role, or a landmark, with landmarks not reported: `Layout`. The landmark and the custom role text (`_get_roleText`, 503 to 511) are set only by NVDA's web classes (`NVDAObjects/IAccessible/ia2Web.py`, `MSHTML.py`, `NVDAObjects/UIA/web.py`), so for this phase only the role half is judged, and the web half is a `TODO(port)` for the web phase.
  3. Static text: content only if its text is not blank. NVDA reads the whole text (`makeTextInfo(POSITION_ALL)`); a static text is a leaf in every capture the scenarios make, so it is never an entered ancestor there. Written as its name not blank, with a `TODO(port)` for the whole-text read, and listed in section 11.
  4. The layout roles (`UNKNOWN`, `PANE`, `TEXTFRAME`, `ROOTPANE`, `LAYEREDPANE`, `SCROLLPANE`, `SPLITPANE`, `SECTION`, `PARAGRAPH`, `TITLEBAR`, `LABEL`, `WHITESPACE`, `BORDER`): `Layout`. A role Verbatim's `Role` lacks has no arm; a `TODO(port)` lists them as the state rules' does.
  5. With neither name nor description (each blank counted as none, #15324): the container roles (`WINDOW`, `PANEL`, `PROPERTYPAGE`, `TEXTFRAME`, `GROUPING`, `OPTIONPANE`, `INTERNALFRAME`, `FORM`, `TABLEBODY`, `REGION`) are `Layout`; a table with tables not reported, and a row, column or cell with tables or cell coordinates not reported, are `Layout`. The three settings are NVDA's `reportLandmarks`, `reportTables` and `reportTableCellCoords`, read as their schema defaults, all true (`config/configSpec.py` 267, 271 and 283), as a `TODO(port)` until the settings file carries them, like this design's other speech settings.
  6. Otherwise `Content`.
  7. UI Automation's override (`NVDAObjects/UIA/__init__.py` 2121 to 2128): `Content` becomes `Layout` unless UI Automation counts the element both a control and a content element, the built `IsContent` property, read from the same cache request as the rest (`crates/verbatim-model/src/property.rs` 1064 to 1069), so no call is added.
- `presentable(..) -> bool`, NVDA's `_get_isPresentableFocusAncestor` (1164 to 1178): false for `Layout` and `Unavailable`, and for the roles `TREEVIEWITEM`, `LISTITEM`, `PROGRESSBAR` and `EDITABLETEXT`; else true. The overrides that apply outside the web and app modules:
  - MSAA's top-level client (`NVDAObjects/IAccessible/__init__.py` 2095 to 2106): an object of MSAA role `CLIENT` at `OBJID_CLIENT`, child 0, whose window has a system menu, is presentable whatever its presentation. This is how NVDA says a classic window's title as the focus enters it. Verbatim's role map merges `ROLE_SYSTEM_CLIENT` and `ROLE_SYSTEM_PANE` into `Role::Pane` (`crates/verbatim-ia2/src/map.rs` 72), so the rule reads `Role::Pane`, and an MSAA pane at that place is taken for the client: listed in section 11, since a window whose client object reports the pane role is rare.
  - MSAA's window objects: an object of role `WINDOW` at child 0 is given `WindowRoot` at `OBJID_WINDOW` and `GenericWindow` at any other object id (753 to 754); `WindowRoot` is a `GenericWindow` (2306), whose `isPresentableFocusAncestor` is false (2302 to 2303), so it is never presentable at any object id. `WindowRoot`'s own `presentationType` (2317 to 2323) then decides nothing here and is not ported.
  - The task list (2479 to 2480, the classes `#32771` and `TaskSwitcherWnd` with role list, 2875 to 2876): never presentable.
  - The desktop (`NVDAObjects/window/__init__.py` 409 to 410): never presentable. The held line has no desktop entry, so no arm is needed.
  - The dialog and group box overrides of `isPresentableFocusAncestor` (`NVDAObjects/behaviors.py` 198 to 202; `NVDAObjects/IAccessible/__init__.py` 2399 to 2404) only cache the answer, so they port as nothing. Their descriptions are speech, though: a dialog's description is its dialog text when it has none of its own (`behaviors.py` 189 to 194), and a group box's is the static text after it (`IAccessible/__init__.py` 2389 to 2398). Both are the product phase's `Dialog` item (`docs/roadmap/product.md` 107), written `TODO(port)`; until then an entered dialog or group says its own description only (section 11).
  - The overrides of app modules and web and Office classes (`appModules/explorer.py`, `itunes.py`, `lockapp.py`, `logonui.py`, `nlnotes.py`, `nvda.py`, `powerpnt.py`, `taskmgr.py`, `tween.py`; `NVDAObjects/IAccessible/ia2Web.py`, `MSHTML.py`, `mozilla.py`, `msOffice.py`, `mscandui.py`, `winword.py`; `NVDAObjects/UIA/excel.py`) are behaviours of their phases: each is a `TODO(port)` naming its file. NVDA's `ContentGenericClient` (2288 to 2290) is chosen only for an object with no children, so it is never an ancestor.
- The speech, through section 6.5's functions with `Reason::FocusEntered`: `_objectSpeech_calculateAllowedProps` removes the value, the shortcut but for a list, and the level (`speech/speech.py` 969 to 975); no text content is reported (878); then it is spoken as a focus (892 to 894), so the silent roles on focus apply (`controlTypes/role.py` 538 to 551) and its name, role, states and description are cached in `Reported` as for a focus. That fills the existing marker's note that a later change of an ancestor is diffed against nothing cached.
- `ShapeRead`, what the rules read beyond `Presented`: the MSAA role and address the line entry already holds (`MsaaAddress`, built, read with no call), whether UI Automation counts it content (`IsContent`, built), and one new fact, its window's style. That is `PropertyId::WindowStyle`, read through `MsaaRead::OfWindow(WindowRead::Style)` by `GetWindowLongW(GWL_STYLE)`, a call to Windows only, as the extended-style read is (`window.rs` 641 to 647), and judged for `WS_SYSMENU`; a general style keeps later rules on window styles from each adding a property. `ControlRead` gains `IsContent` and `WindowStyle`; each is absent for the other backend, and a failed read of either is absent through `or_empty()`, as `Presented::read`'s are (`features/announcement.rs` 56 to 61): an absent `IsContent` is not "both a control and a content element", so the UI Automation override leaves the ancestor `Layout`, and a failed `WindowStyle` holds no system menu, so the top-level client rule does not apply. This is a property added to the request list, not a new kind of request (ADR 0003, "A new command adds no kind of request"), so it is Claude's (Claude, 2026-12-09).
- Its cost: the ancestors' reads already run at each commit; the two facts add no call into the application (one cached UI Automation property, one local window read per MSAA ancestor). Speech adds at most one utterance per entered ancestor, as NVDA's.

### 6.8 The pump, the drain and NVDA's waits

This is [the jobs and pump design](jobs-and-pump.md), the drain as a wait of the running job with NVDA's waits, built in this design's build. Its mechanisms are stated there and not repeated:

- the records, `Pump`, `By`, `Unsorted`, `Defer`, `Limiter`, `Round` and `Placed` ([jobs and pump](jobs-and-pump.md), "The records");
- what asks for a pump, immediate for a focus, a key or a key's speech cut and within 10 ms otherwise, timed from the round's end when Core is busy (6.3, "What asks for a pump");
- when a round starts, only at a pump, and why entries waiting for a pump are not merged (6.3);
- the pump job, a machinery job whose body is the drain, held by `Round::Pumping` with no kind of its own (6.3);
- the drain as a wait, `cx.drain(Drain::Only)` and `cx.drain(Drain::Flush)`, with #3831's deferral first, one deadline, and `Flush` only from a command's or an event's job through `MayFlush` (6.3, "The drain as a wait");
- the window facts read at the drain by one `Shell::Acceptance` work plus one per run tried (6.3);
- the drain's choice, NVDA's `pumpAll`: the limiter's flush, acceptance in turn, the focus and foreground run tried newest first with its calls (the SDM rule, the object made with `isUIAWindow`, the list redirect, the repeat, `shouldAllowIAccessibleFocusEvent`, and for a foreground its rules), falling back to the next older on false; a repeat ends the run with nothing queued; the chosen one handed to the reducer as `Drained::Focus`, which joins at the back and writes the last queued focus ([jobs and pump](jobs-and-pump.md), "NVDA's pump" and "The limiter and the drain's choice");
- the drain's failures, each a logged fate (6.3, "The drain's failures");
- the desktop switch at the front (6.3);
- the caret redirect's exclusions judged at the drain from `CaretTarget` (6.3);
- the fake focus, `cx.queue_after_focus(50 ms, focus, focus::Job::fake)` from the drain, its due in the committed focus's `FocusSlot::FakeFocus` ([jobs and pump](jobs-and-pump.md), "States added and removed");
- `cx.sleep`, `cx.now`, `cx.queue_after` and `cx.run_ahead_after` (6.11.2, "The capability" and "The timer's resolution");
- the caret job, `_hasCaretMoved` line for line, with each pass's failures, the command that cancels a pass's ask, the desktop switch's silent ending, the kept selection and neighbouring-character evidence, and the outpost watch's inputs and outputs mapped (6.11.2).

The sequences a per-feature rule could not take as NVDA does, and how the drain takes them:

| Sequence | A per-feature rule on waiting entries | Under the drain |
|---|---|---|
| An MSAA focus F in window W, then W's foreground G, in one busy period | resolved by `Told` | NVDA's: one batch; the newest valid taken |
| Core busy, then MSAA focus F, then UI Automation focus U | F, then U; differed | NVDA's: U at its arrival, F at the pump; U, then F |
| MSAA focus F, another accepted MSAA event E, then MSAA focus F2, in one busy period | E and F2; differed | NVDA's: E ends the run, so F, E and F2 |
| Core idle, a foreground G, then within 10 ms a focus inside its window | G and the focus; differed | NVDA's: G's delayed pump takes both in one batch; only the focus, the window said as an entered ancestor |
| A foreground G, then a UI Automation focus U in its window, in one busy period | resolved by `drop_entry` | NVDA's: U queued first; G refused against it at the drain |
| Two MSAA focuses during the focus job's narrow pump of its own watch | both; differed | NVDA's: they wait in the unsorted events, and the next drain takes the newer |
| A refused newer MSAA focus with a valid older one | nothing; D1 | NVDA's: the older is tried and taken (D1's change, Dickson, 2026-12-09) |
| A caret key while the application re-fires its MSAA focus | nothing; D1 | NVDA's: the drain at the next pass finds a repeat, the wait goes on, the line is said |
| A foreground whose window is not yet in front | refused | NVDA's: deferred up to two pumps (#3831) in the drain |

What still differs is when an event reaches Core, a fact of the process split ([jobs and pump](jobs-and-pump.md), "What still differs from NVDA"), and the rows of section 11.

### 6.9 The startup focus and NVDA's `objectWithFocus`

In this build's scope (Dickson, 2026-12-09); the harness's environment variables it was ruled with are already built (82b9b6464). Starting with no window in front is handled here, not left as a difference (Dickson, 2026-12-09).

NVDA (`core.py` 422 to 435, queued at 983): once its handlers are up, `_setInitialFocus` is queued as a function in the event queue. It does nothing if `lastQueuedFocusObject` is set; otherwise it queues `gainFocus` on `api.getDesktopObject().objectWithFocus()`, with no repeat test, and logs an exception. `objectWithFocus` (`NVDAObjects/__init__.py` 351 to 368) is not a read of the window in front: it is `findBestAPIClass(relation="focus")` then the object's `focusRedirect`, and that goes:

1. The window (`NVDAObjects/window/__init__.py` 165 to 173): `GetForegroundWindow()`, else `GetDesktopWindow()` when there is none; then that window's thread's focus window, `GetGUIThreadInfo(thread).hwndFocus`, if it names one.
2. The API for that window (`getPossibleAPIClasses`, 84 to 113): none, so a plain `Window`, for the desktop window (class `#32769`), a ghost or a hung window (88 to 98); otherwise the window's own API, UI Automation for a UI Automation window, else MSAA.
3. The object: for UI Automation, the system's focused element, `getFocusedElementBuildCache` (`NVDAObjects/UIA/__init__.py` 1531 to 1545); for MSAA, the window's client object, then `accFocus` followed until it names nothing new (`NVDAObjects/IAccessible/__init__.py` 542 to 560); for a plain window, the `Window` object, which for the desktop window is the `Desktop` overlay, named "Desktop" with the window role (`NVDAObjects/window/__init__.py` 126 to 127, 193 to 194, 409 to 413), so NVDA says "Desktop window".
4. `focusRedirect`, applied when the object names one.

Verbatim's need: `say_ready` says Core is ready only once a focus is committed (`machinery/reducer.rs` 1831 to 1845, `Readiness` at 426), and the end-to-end runs start with every window minimized, so no focus event may come.

Verbatim's `objectWithFocus`, ported literally as one routine, `object_with_focus(cx)`, used by the startup job and by the desktop return, which NVDA's `_handleUserDesktop` reads by the same call (`IAccessibleHandler/__init__.py` 812):

1. The window, in Core's shell: a shell work `Shell::focus_window`, calls to Windows only, answering the foreground window or else the desktop window, then its thread's `hwndFocus` if any, with that window's class, serving process and thread, and whether it is the desktop window, a ghost or hung. It replaces the desktop return's `Shell::foreground_window` read (section 6.6), one way for one job.
2. The API: the class rule, the standing verdict, else a probe, as every window's API is judged (`api_at_first_turn`); the desktop window, a ghost and a hung window are plain, as NVDA's step 2.
3. Which reader answers:
   - a UI Automation window: the outpost of the program serving the focus window, asked `Subject::Focus`, whose reader rules call the system's focused element (`crates/verbatim-reader-rules-rewrite/src/execute.rs` 739), the read `reattach` asks (`focus_of`, `machinery/focus.rs` 1777 to 1795);
   - an MSAA window: the same outpost, asked for the window's client object with `accFocus` followed as NVDA's loop does. The reader rules already call `accFocus` for a list's redirect (`node.rs` 203 to 220); the loop is ported beside it, reached through the existing focus subject with the window and API Core judged, a field of an existing request, not a new kind (Claude, 2026-12-09);
   - the desktop window or a ghost: no program is asked. The listener reads the window as NVDA's plain `Window`, with calls to Windows alone: the desktop as "Desktop window", a ghost as the plain window with its text, as ADR 0003 rules ("A frozen window", Dickson, 2026-11-19). Built in the focus speech build (section 8.5; Dickson, 2026-12-10); until then this arm logs `NoObject::Plain`;
   - a hung window: nothing is said and nothing joins, ADR 0003's ruling, where the pinned NVDA reads it as a plain window (98); ADR 0003's ruling stands as the approved difference it already is.
4. The list redirect then applies as it does to any MSAA focus, NVDA's `focusRedirect` for these classes.

The startup job, `focus::Job::initial()`, a new arm of the focus job beside `Reattach`:

- Queued once by the reducer, at the back, when its readiness facts other than the committed focus hold (`Readiness::Waiting { hooked: true, filtered: true }`, Core's own outpost up and the pool filled; `reducer.rs` 1831 to 1845), as NVDA queues it once its handlers are up. A focus tell arriving before then joins ahead of it, as in NVDA.
- At its turn: if `LastQueuedFocus` is not `None`, it ends, as NVDA returns.
- Otherwise `object_with_focus`; the found object joins as a queued focus, writing `LastQueuedFocus`, and is committed and spoken through the focus job, with no repeat test.
- With every window minimized, the foreground is the shell's window or none: the first gives File Explorer's focus there (the desktop's list or the taskbar), the second "Desktop window", each as NVDA's read gives it, and Core says ready after either.
- Failures: a gone window or a failed read ends the job with nothing said, as NVDA logs the exception; readiness then waits for the first focus event. A hung window is the ruled case above.

Cost: once per Core start, one shell work, at most one outpost launch for the program serving the focus window, and one read with its walk, or none for a plain answer; nothing on the event path. The desktop return pays the same once per return from the secure desktop. The plain arms: section 8.5.

Tests (rig): no focus tell before readiness, so the startup job reads the focus and Core says ready; a focus tell first, so the job ends with nothing read; no foreground window, or a ghost in front, gives no object, logged, until the focus speech build's plain arm (section 8.5, with its tests); a foreground thread naming a focus window, that window's program asked, not the foreground's; an MSAA window's `accFocus` followed to its end and stopping on a repeat; the desktop return taking the same routine. Each first shown failing with its arm removed. End to end: every live run starts through it.

### 6.10 Kept facts: `AsOf` (`machinery/as_of.rs`)

The bug this makes unwritable: code keeps a fact another record owns, across a wait or in a record of its own, and later judges the kept value as if it were current, such as an old focus taken for the focus now. NVDA keeps object references and compares them with `==` (`NVDAObject.__eq__`, `NVDAObjects/__init__.py` 397 to 411, with `_isEqual` in `NVDAObjects/IAccessible/__init__.py` 906 to 950, `NVDAObjects/UIA/__init__.py` 1615 to 1620 and `NVDAObjects/window/__init__.py` 187 to 188) when it decides. Its handlers' `self is api.getFocusObject()` is the same `==`, since NVDA hands an event the focus's own instance whenever the event's object equals it (`IAccessibleHandler/__init__.py` 678 to 681; `UIAHandler/__init__.py` 808 to 818). Verbatim keeps values, not objects, so the rule is a type, and the module that may judge it is one small file per owner.

```rust
// machinery/as_of.rs
/// A record of Core's that owns a fact other code keeps. Its `Seal` is a
/// struct with a private field, made only in the owner's record module.
pub trait FactOwner: Sized { type Seal; }

/// The owner's count of its writes of the fact: one private field of the
/// owner, and the stamp in every `AsOf` it makes.
pub struct Generation<O: FactOwner> { number: NonZeroU64, owner: PhantomData<fn() -> O> }
impl<O: FactOwner> Generation<O> {
    pub(crate) fn first(_: &O::Seal) -> Self;
    pub(crate) fn bump(&mut self, _: &O::Seal);   // at every write of the fact; `checked_add(1).expect(..)`
    pub(crate) fn stamp<T>(&self, value: T, _: &O::Seal) -> AsOf<O, T>;
    pub(crate) fn still<T>(&self, kept: &AsOf<O, T>, _: &O::Seal) -> bool;
}

/// A value of the fact `O` owns, as of one of its generations.
pub struct AsOf<O: FactOwner, T> { value: T, at: Generation<O> }
impl<O: FactOwner, T> AsOf<O, T> {
    pub(crate) fn open(&self, _: &O::Seal) -> &T;
}

/// What `Cx::is` asks: whether a kept value is the owner's current one.
/// Implemented only for the `T` that carry an identity. `Judging` is made
/// only in `machinery/cx.rs`, so only `Cx::is` calls it.
pub(crate) trait JudgesIs<T>: FactOwner { fn record(core: &Core) -> &Self; fn is(&self, kept: &AsOf<Self, T>, _: &Judging) -> bool; }
/// What `Cx::still` asks: whether the owner has written nothing since.
pub(crate) trait JudgesStill<T>: FactOwner { fn record(core: &Core) -> &Self; fn still(&self, kept: &AsOf<Self, T>, _: &Judging) -> bool; }
```

The trait is `FactOwner` and the focus node's kind `Located` (Claude, 2026-12-10), since `links::Owner` (`machinery/links.rs` 804), who awaits a request, is imported by `reducer.rs`, and `event::Found` (`machinery/event.rs` 34) is what Core keeps of a tell's checks.

#### Who can make, open and judge one

- Each owner's fields, its `FactOwner` impl and its `Seal` live in one record module, which holds the record and its named transitions and no job: `machinery/focus/record.rs` for `Focus` (moved out of `machinery/focus.rs`, which keeps the focus job, the walk, `pumped_watch`, `reattach`'s job, `commit_and_run`, `Core::commit` and the `Cx` methods, and so cannot stamp, open or bump); `machinery/queue/last_focus.rs` for `LastQueuedFocus`; `machinery/foreground.rs` for `Foreground`, whose steps run in `commit_and_run`, not there. The drain is `machinery/drain.rs`, in none of them.
- Made by the compiler's privacy: a `Seal`'s field is private to its record module, so only that module makes one. `stamp`, `open`, `first`, `bump` and the owner's `still` all take it, so only the record module stamps, reads or judges a kept value. `Judging`'s field is private to `machinery/cx.rs`, so a `JudgesIs` or `JudgesStill` method is called only by `Cx::is` and `Cx::still`: `cx.read_for(.., |core, kept| core.focus().is(kept, ..))` does not compile, and there is one way to judge.
- Kept by an xtask rule, `cargo xtask ci`'s sealing check (`xtask/src/sealing.rs`), since privacy stops a value being made but not a module that holds one lending it: only a record module names its own `Seal` type or `<O as FactOwner>::Seal`, and only `machinery/cx.rs` and the record modules name `Judging`. Its test, in the style of the `KeptNode` rule's (`xtask/src/sealing.rs` 634 to 673), runs it over a tree broken on purpose, `focus.rs` naming `record::Seal` in a function's signature, and shows it failing.
- Derives (Claude, 2026-12-10): `Debug` on both; `Clone` on `AsOf` when `T` is `Clone`, written by hand since `O` is not, as a clone carries the same stamp and is judged the same way (`FocusHandle` is cloned today, `machinery/focus.rs` 1362). No `PartialEq`, `Eq`, `Hash`, `Ord` or `PartialOrd`, so two kept values are never compared or keyed without the owner; no `Copy`, `Default`, `Deref`, `From` or `Serialize`. `Generation` has no `Clone`: `stamp` copies the number inside `as_of.rs`.
- `AsOf`'s `Debug` prints the owner and the kind of `T` only, never the generation or an identity (Claude, 2026-12-10). So `format!("{kept:?}")` cannot serve as a key or a comparison, and a read whose answer is an `AsOf` finds the same text before and after a wait, so the world-change check never logs a job for keeping one (`machinery/reads.rs` 31 to 44, 56 to 57): the keeper is judged where it decides, by `Cx::is` or `Cx::still`, which are recorded. Dumps lose nothing they use: the rig's focus dump prints the owner's own `Generation` (`tests/focus.rs` 44), and the control report prints the commit's number from the record.
- `Send` when `T` is (Claude, 2026-12-10). Core's records hold `NotSend` so no record leaves `cx.read` (`crates/verbatim-core-rewrite/src/lib.rs` 72 to 80); a kept value is the opposite case, made to leave the record, and a waiting job that keeps one must be `Send` to show it holds no `Cx` (`machinery/focus.rs` 2186 to 2196, which asserts a waiting focus job and `FocusHandle` are `Send`). Sending is not the hazard; comparing without the owner is, and that has no path.
- `bump`'s overflow is an `expect`, "a 64-bit count of commits is not exhausted within a run" (one commit a microsecond would take about 580,000 years), in place of today's `saturating_add` (`focus.rs` 764), since a saturated count would make a stale value `still`.

#### The two judgements, and the one way to ask

- `is`: the owner compares the kept value's identity with its current value, NVDA's `obj == api.getFocusObject()`. It holds after the same object is committed again, as NVDA's `==` does, and after the focus left the object and came back to it.
- `still`: no write of the fact since the stamp. It serves a value that means something only in the version it came from, such as a place in one commit's line.

`is` needs the owner to hold identity and the kept value to carry it; generations cannot answer it (Claude, 2026-12-10). Equal generations imply `is`, but not the reverse: every commit bumps the generation, the same object committed again included, so a count cannot tell "committed again" or "left and came back" from "another object". The focus's line entries already hold each control's `Identity`, so `Focus::is` is `still`, or else the kept identity `Identity::is` the committed focus's (`crates/verbatim-model/src/peer/identity.rs` 120). A kept value with no identity, which nothing tells from another, is `is` only while `still`. `Identity::is` answers "no" for an MSAA object reached by other ids, where NVDA's `_isEqual` would call the object; that limit is the built `Identity::is`'s.

Meaning per `T` for the focus (Claude, 2026-12-10), with seven stamped kinds:

| `T` | What it holds | `JudgesIs` | `JudgesStill` |
|---|---|---|---|
| `Handled` (in `FocusHandle`) | the focus's identity, and its node if found | yes: the committed focus is that control | yes |
| `Located` (in `FocusNode`) | the focus's identity and node | yes, as `Handled` | yes |
| `Place` (in `AncestorNode`) | an entry's place in one commit's line | no: a place has no identity, so `cx.is(&ancestor)` does not compile | yes |
| `Held` | the held line's stopping points, for a walk | no | no: judged only inside `Focus::commit` |
| `WatchPump` | the watch's mark before the narrow pump | no | yes |
| `NodeWindow` | the detached commit's window, for the reattach job | no | no: judged only inside `Focus::reattach` |
| `Announced` | a focus utterance's control | no | no: judged only inside `Focus::expired` and `Focus::mark`, by NVDA's whole validity test |

`Cx::is` and `Cx::still` return a `bool` and are recorded as reads, keyed by their call site (`#[track_caller]`), so the world-change check logs a job that acts on an answer after a wait without asking again (Claude, 2026-12-10). This is the one way, not a non-async `cx.when_is(&kept, |cx| ..)`: a closure does not close the hole, since what it sets in a captured variable outlives it, and a recorded read is the check every other read of Core's records already has.

#### Owners in this build

- The committed focus: `Focus`'s one `generation: Generation<Focus>` field, outside `Now`, replaces the per-variant `FocusGeneration` (`machinery/focus.rs` 84, 97, 330). It is bumped where `next` mints a number today (758 to 764): at each commit and at a reattach. A detach writes no new focus and keeps the line, so it bumps nothing, as today's `Detached` keeps its commit's number.
- The last queued focus and the foreground object hand out no value: every reader judges through the record's own methods at the moment of deciding (sections 6.2 and 6.4). Neither gains a `Generation` in this build (Dickson, 2026-12-10; section 10).
- The navigator, when it is built, judged by `is` (NVDA's `obj != api.getNavigatorObject()`, `review.py` 175).
- An application's run: no code keeps an `Application` record's fact across a wait (`Applications` is read only by `runs()` for the listener's watch, `machinery/applications.rs` 15 to 27). It becomes an owner with its first such reader, the app modules of the extensions phase, whose NVDA comparisons are `self.appModule != api.getFocusObject().appModule` (`NVDAObjects/UIA/__init__.py` 2542). `ProcessRun` is Windows' identity of a run, not a fact of Core's, and keeps its `==`.

#### Where a kept fact is judged later

From this design's text, the jobs and pump design's, and a grep of `crates/verbatim-core-rewrite/src/machinery` and `src/features` for `Generation`, `identity`, `last_focus`, `.of`, `== of`, `held_generation` and the focus record's public methods (2026-12-10):

| Where | Owner, and the module that judges | The kept fact | Judgement | NVDA |
|---|---|---|---|---|
| The UI Automation repeat test, at the arrival | `LastQueuedFocus`, `queue/last_focus.rs` | none: the reducer judges its own record in the arrival's step | `uia_repeat`, at once | `UIAHandler/__init__.py` 902 to 922 |
| The MSAA repeat test, in the drain | `LastQueuedFocus`, `queue/last_focus.rs` | none: judged per candidate after that candidate's asks | `repeated_by`, at once | `IAccessibleHandler/__init__.py` 772 to 778; `NVDAObjects/IAccessible/__init__.py` 863 to 872 |
| The foreground rules, in the drain | `LastQueuedFocus` | none | `drops_foreground`, at once | `IAccessibleHandler/__init__.py` 843 to 865 |
| The limiter's always-allowed objects, at the flush | `LastQueuedFocus` | none | `always_allowed`, at once | `IAccessibleHandler/__init__.py` 1025 to 1031 |
| The caret redirect, in the drain | `LastQueuedFocus` | none: `redirect` makes the caret event about its object, as `processGenericWinEvent` makes the event on it; the object is then the event's own data | `caret_target`, at once; at the event's turn its object is judged against the committed focus as every event's is | `IAccessibleHandler/__init__.py` 634 to 667; `NVDAObjects/__init__.py` 1425, `self is api.getFocusObject()`, an `==` after 678 to 681 |
| The startup focus job, at its turn | `LastQueuedFocus` | none | `is_set`, at once | `core.py` 427 |
| Dropping stale speech, at a commit | `Focus`, `focus/record.rs`, which asks `Foreground::is` | each focus utterance's subject, `AsOf<Focus, Announced>`, from its Say to its end, in `core.utterances` | `Focus::expired`: the control `is` the focus or an ancestor, or the foreground object, or the kept menu item | `eventHandler.py` 208 to 218, with 229 to 232 (`==`), 237 to 238 (`in`, so `==`) and 240 to 242 |
| Speech at the Say (`Cx::say_about`) | `Focus`, `focus/record.rs` | the handler's `On::Focus` handle, from the event's turn across the handler's waits | `Focus::mark`: the speech is always marked with its subject, since a handle names a control that was committed and announced; if the subject is already stale by `expired`'s test, the speech is dropped at the Say and logged | `eventHandler.py` 196 to 206: an object announced while it was the focus keeps `wasGainFocusObj` set on it (204), so `previouslyHadFocus` (234 to 235) holds for it after; the speech manager drops an utterance whose command is cancelled as it reaches it (`speech/manager.py` 501) |
| A handler's reads of its control's line entry (`presented_at`, `behaviours_at`, `reported`, `machinery/what.rs` 566, 574, 616) | `Focus`, `focus/record.rs` | the place its handle or `AncestorNode` names | `still`, inside `Focus::entry`; the three become `cx.read_for` reads, so they are recorded | none: NVDA holds the object; the reshape's own |
| A result kept for the focus (`Cx::call_focus`, then `keep_for`) | `Focus`, `focus/record.rs` | the asked node's stamp | `Focus::keep`: `still` and `Live`, in the step of the ask, since a ticket is kept before the job waits (`lib.rs` 174 to 186) | the slot it lands in is the next row |
| A late result in the committed focus's slot, the fake focus's due among them | `Focus`, its own record | not kept outside: the ticket is in the committed focus | `is`, by the commit's own rule: the same object committed again keeps the slots (`machinery/focus.rs` 823 to 849) | `IAccessibleHandler/__init__.py` 992, `oldFocus is not api.getFocusObject()`, an `==` after 678 to 681 |
| The caret job | `Focus` | `on`, the focus at the press (Dickson, 2026-11-13), across every pass | none for its asks, as NVDA's script asks `self` at each retry; each pass judges the queue's `command_waits` and `focus_waits` at once; its review write is `still`, below | `editableText.py` 94 to 137 |
| The review write (`Cx::review_to`) | `Focus`, `focus/record.rs` | the focus the range or the unset position was made for | `still` | `review.py` 175 compares with `==`; `still` gives the same result here, since every commit starts the review position unset (`tests/review.rs` 67) and a range is anchored in the reader's text under one commit's node (`machinery/text.rs` 1 to 4; `machinery/focus.rs` 166 to 181) |
| A queued focus's walk | `Focus`, `focus/record.rs` | the held line, `AsOf<Focus, Held>`, from the walk's start across its asks to the commit | `Focus::commit` refuses a stale one, and the walk starts again | NVDA's walk makes no wait (`api.py` 98 to 147); the reshape's own |
| The narrow pump of the committed focus's watch | `Focus` | the walk's mark, `AsOf<Focus, WatchPump>` | `cx.still` | ADR 0003's narrow ordering rule; no NVDA line |
| The reattach job | `Focus`, `focus/record.rs` | the detached commit, `AsOf<Focus, NodeWindow>`, across the read of the program's focus | `Focus::reattach`: `still`, then the read compared with the committed focus by `Identity::is` | none: the rewrite's own |
| Say-all's node, `KeptNode` (`FocusNode::keep`, `focus.rs` 1536; `features/say_all.rs` 35, 44, 52) | none | a node with no stamp, read whatever is focused since | not converted: say-all never judges its node as the focus, as NVDA's `_TextReader` holds its object and never compares it with the focus (`speech/sayAll.py` 217 to 417). Only `FocusNode::keep` makes one, by the sealing check's `KeptNode` rule (`xtask/src/sealing.rs` 20 to 22, 357 to 400) | `speech/sayAll.py` 217 to 417 |
| The settings' hold, `Hold::Held { names, say_all }` (`machinery/settings.rs` 200 to 208, written by `committed`, 471 to 486) | `Settings` | the program names of the line before the focus entered Verbatim's own program | not converted: it records that past line on purpose and is never judged as the focus now; only `Settings::committed`, called by `Core::commit` in the commit's own step, writes it | |
| A drained foreground's focus | | none: it skips the repeat test | | `IAccessibleHandler/__init__.py` 893 |
| The desktop return's due | the input desktop's record | none of the focus: no commit cancels it | | `IAccessibleHandler/__init__.py` 809 to 813 |
| An application's run | `Applications` | none in this build | `is`, with its first reader | `NVDAObjects/UIA/__init__.py` 2542 |
| The navigator | its record, once built | its object | `is` | `review.py` 175 |

The focus record's methods that return a plain value, each decided (Claude, 2026-12-10), under the roadmap item's rule that values used within one step stay plain:

| Method | Today | Decided |
|---|---|---|
| `Focus::report()` (`focus.rs` 723 to 742; `Committed::Live(u64, ..)`, with `PartialEq`, 230 to 237), read for the control report (`reducer.rs` 851, in `focus_report`, 826) | `pub` | renamed `control_report`, `pub(in crate::machinery)`, and the sealing check allows its call only in `machinery/reducer.rs`, so no job keeps the number |
| `Focus::window()` (413) | `pub`, a borrow | `pub(in crate::machinery)`: its one reader is the reducer's half-second check (`reducer/check.rs` 117), in its own step; a borrow cannot leave `cx.read`, which takes `'static` answers |
| `Focus::composed()` (531) | `pub`, a borrow | kept: read by `features::focus_text` in the step that publishes the hook's filter (`features.rs` 189 to 192); a borrow cannot leave `cx.read` |
| `Focus::review()` (922 to 936) | `pub`, a stamped node and a plain `Review` | `#[cfg(any(test, feature = "sim"))]`: only the rig reads it (`tests/review.rs` 22) |
| `Focus::node()` | `pub`, a `FocusNode` | kept: its answer is stamped |
| `committed_window()`, `app_names()` | `pub(in crate::machinery)`, `pub(crate)` | kept: the sim dump (`dump.rs` 233) and the settings' stack in turn (`settings.rs` 505 to 520) |

The existing rewrite code that keeps a fact:

| Code | Today | Becomes |
|---|---|---|
| `FocusGeneration` (`machinery/focus.rs` 330) | public, `Copy`, `PartialEq`, `Ord`; one per `Live` and `Detached` | `Generation<Focus>`, one private field of `Focus` in `focus/record.rs` |
| `FocusNode` (335 to 340) | the node and the commit's number | `FocusNode(AsOf<Focus, Located>)`, the identity added |
| `FocusHandle` (343 to 348) | the commit's number and the node, if found | `FocusHandle(AsOf<Focus, Handled>)`, the identity added for `is` |
| `AncestorNode` and `LineAt` (351 to 368) | `Copy`, `PartialEq` | `AncestorNode(AsOf<Focus, Place>)`, `Clone` only |
| `UnkeptFocus` (`machinery/cx.rs` 123 to 127) | the commit's number | the asked node's stamp; `Focus::keep` (`focus.rs` 909 to 916) judges `still` and requires `Live`, as today |
| `Focus::subject` (433 to 439) | marks only while `still`, else plain | `Focus::mark`, as the table above: a correction |
| `pumped_watch` (2054 to 2057) and the focus job's `!=` on two generations (1892 and 2009) | the job compares two commit numbers itself | `AsOf<Focus, WatchPump>`, judged by `cx.still` |
| `Focus::held` (774 onward) and `commit` (823) | the held line's places used after the walk's waits, with nothing judging them | `AsOf<Focus, Held>`; `commit` takes it and refuses a stale one |
| `detached_on` and `detached_is` (956 to 974) | the number and window returned to the reattach job, compared with `==` | `AsOf<Focus, NodeWindow>`, judged inside `Focus::reattach` |
| `Sent::Focus(Subject)` in `core.utterances` (`machinery/speech.rs` 224, 237 to 239), imported into `focus.rs` as `Announced` (49) | a copy of a line entry's identity | `Sent::Focus(AsOf<Focus, Announced>)`; the speech module's `Subject` is renamed `Announced`, since the model's `Subject` names a step's subject |
| `kept_behaviours`, `reported` and the kept `presented_at` (`machinery/what.rs` 564 to 576, 616) | judged in `cx.with`, outside the world-change check | `cx.read_for` reads of `Focus::entry`, recorded |
| `Focus::generation` for the rig (649 to 654) | returns the number | returns `Option<&Generation<Focus>>`, for dumps by `Debug` |
| `LastAccepted` | | removed by this build (section 4) |
| The links' `Generation` (`machinery/links.rs` 912 onward) | the record of one `PeerGeneration`, with everything out to it: the owner's own state, not a stamp | not converted; renamed `GenerationRecord`, so that `Generation<O>` and it are not two types of one name |
| `PeerGeneration` in `IdRef`, `Unsorted::Heard`, `Kinds::Listener`, `Focus::ended` (`machinery/peers.rs` 45) | a peer run's identity, a field of the protocol | not converted: it names a run rather than versioning a Core fact; each record keyed by it is dropped at that run's end in the same step (state plan, "Invariants no type holds"), and an ask of an ended run is answered `ReaderEnded`. Its type is the protocol's, Dickson's |
| `ProcessRun` and window handles | Windows' identities | not converted: values of the system |
| A waiting entry's `of` against a ticket (`machinery/queue.rs` 107, 605) | the queue's own ticket id | not converted: judged by its owner |
| `latest_key` stamps (`KeySeq`) | an order fence sent to the speech process | not converted: judged as newer or older, not as the same version, and a field of the speech messages |
| A tell's element and identity stored by the probe feature (`features/probe.rs` 117 to 146) | kept in the probe's record, which exists under `test` and `sim` only | not converted: a test feature's record of what it was told, never judged as the focus |

#### Correction to the rewrite's code

`Focus::subject` marks a handler's speech as the focus's only while the handle's commit is held, and otherwise sends it plain, never dropped. NVDA marks it whenever its object had been announced as the focus, and drops it once it is stale. So after the build (Claude, 2026-12-10), matching NVDA and needing no ruling: speech said through `Cx::say_about` after the same object was committed again during the handler's wait is marked as the focus's; speech about a control the focus left during the wait, and which is neither an ancestor nor the foreground object, is dropped at the Say. No sequence of section 7 changes: none commits during a handler's wait.

#### What the types cannot stop

Each remaining hole, and what catches it:

| Hole | Caught by |
|---|---|
| A record module lending its `Seal` or a `Judging` reaching a third module | the sealing check's rule above, shown failing on a broken tree |
| An answer of `Cx::is` or `Cx::still` kept across a wait and acted on | the world-change check, since both are recorded reads (`Defect::Carried`, `reducer/runner.rs` 396 to 400), in every rig test |
| A plain value read through `cx.read` or `cx.read_for` and judged after a wait | the world-change check, as for every read |
| A `cx.decide` answer used after a wait | by design: a decision at the job's first turn is the job's input, as NVDA's handler decides on entry and acts after its calls; `cx.decide` after a wait is logged `Defect::DecidedLate` (`machinery/cx.rs` 249 onward; `reducer/runner.rs` 384 to 391) |
| A machinery `cx.with` that returns a plain value of a record | review only: the three in `what.rs` become recorded reads; `Cx::focus` (`events.rs` 455) returns a stamped `On`; the rest return the machinery's own facts |
| The drain's answers from `LastQueuedFocus`'s methods, which are outside the world-change check because the drain's reads are kept out of its caller's read set ([jobs and pump](jobs-and-pump.md), "The drain as a wait") | the rig's tests of a write made while a drain's ask is out (its tests of each method), and review of the one module, `machinery/drain.rs` |
| A plain value copied into another record through `cx.change` | review only: the state plan's rule (C6) and `REVIEW.md`'s facts table, checked with a grep for a second holder |
| A method in a record module that returns a copy of its fact | review only, of that record module, against the state plan's rule (C6) |
| Two reads at one call site in a loop over kept values share a key, since an `AsOf`'s `Debug` is the same for each, so only the last is checked | review only; no such loop exists today |
| `Focus`'s derived `Debug` prints its generation and every line entry's identity, so a read whose answer is the record's text changes at every commit, and its text could serve as a key | review only: no job reads the record whole; the rig's focus dump and the replay's are its only readers |
| `Walk.accepted`, a copy of the last focus accepted that the focus job keeps across its asks to judge the repeat test (`machinery/focus/record.rs`, `Focus::held`) | a known hole until build 2, which judges the repeat test against the record at the job's turn |
| A handle whose control was never the focus as its speech was made is taken as announced, where NVDA never cancels such speech (`eventHandler.py` 196 to 206, 211), and no menu item is kept at the Say (216, 244 to 293) | a limit until build 3, with a port marker in `Focus::mark` |

The compiler's own part, as `compile_fail` doctests in `crates/verbatim-core-rewrite/src/lib.rs` beside the existing ones: two kept focuses compared with `==` (`E0369`); a kept focus put in a `BTreeSet` (`E0277`); `cx.is(&ancestor)` on an `AncestorNode` (`E0277`, no `JudgesIs<Place>`). A plain doctest shows the one way: a job keeps `FocusHandle` across a wait, then decides by `cx.is(&kept)`. The seal itself is proved by the sealing check, not a doctest: a doctest compiles outside the crate, where every `pub(crate)` item is out of reach anyway, so it would prove only the crate boundary. The unit tests in Core's rig that prove the judgements are in section 8.2, "Before step 1".

#### The doc comments

The porting guide asks that a reshape the model forces be described in the doc comment that cites NVDA's lines (`docs/porting/map.md` 64; `docs/porting/dont-translate.md` 3). So:

- `AsOf`: NVDA keeps the object and compares it with `==` when it decides (`NVDAObjects/__init__.py` 397 to 411; the substitutions in `IAccessibleHandler/__init__.py` 678 to 681 and `UIAHandler/__init__.py` 808 to 818); Verbatim keeps a value stamped with its owner's generation, which only the owner's record module opens; `is` ports `==`, and `still` serves a value that exists only within one version, which NVDA never needs since it holds the object.
- `Focus::is`: `isLastFocusObj` (`eventHandler.py` 229 to 232). `Foreground::is`: `isForegroundObject` (240 to 242). `LastQueuedFocus`'s methods: the lines of the table above.
- Each `still` site that reshapes NVDA says so: `Focus::commit` refusing a stale held line (NVDA's walk, `api.py` 98 to 147, has no wait to go stale across); `Focus::entry`, behind `presented_at`, `behaviours_at` and `reported` (NVDA reads its held object's properties; Verbatim reads what one commit's line kept, by place); the narrow watch pump's mark (ADR 0003's ordering rule, no NVDA counterpart); `Focus::reattach` (the rewrite's own); `Cx::review_to` (NVDA's `==` with the navigator, `review.py` 175, which `still` matches since every commit starts the position unset).
- `Cx::say_about` and `Focus::mark`: NVDA's `FocusLossCancellableSpeechCommand` (`eventHandler.py` 186 to 232), `wasGainFocusObj` (204), and the manager's drop of a cancelled utterance (`speech/manager.py` 501); the speech is marked at the Say, and dropped there when already stale, where NVDA's manager finds it cancelled as it reaches it.

#### Against the design principles

- One owner per fact (ADR 0006): each kept value is opened and judged only by its owner's record module, and the copies that were judged elsewhere are gone: the utterance record's copy of a line entry's identity, now a value only the focus opens, and the focus job's own comparison of two commit numbers.
- A late result kept by its owner's record: unchanged. The focus's slots and the fake focus's due stay in the committed focus (CLAUDE.md, "The principles in code", the last pair); `AsOf` is for a value kept outside the owner, never a replacement for a late result's slot.
- Lifecycle states: none added. `AsOf` and `Generation` are values; `Focus` loses a field per variant and gains one.

### 6.11 Verbatim's own program (`features/own_program.rs`)

NVDA's own app module, `appModules/nvda.py`, read at the pinned lines:

- `event_NVDAObject_init` (198 to 202) names NVDA's tray menu `buildVersion.name`, "NVDA" (`buildVersion.py` 65), when `isNvdaMenu` holds. `isNvdaMenu` (184 to 196) takes the first `POPUPMENU` object met after the tray icon's `onActivate` set its flag to `True` (`gui/__init__.py` 763 to 775), and from then on that object's IAccessible identity.
- `event_gainFocus` (204 to 207) calls no next handler for an object of role `UNKNOWN` with the state `INVISIBLE`, so a focus on one says nothing; `event_stateChange` is the same handler (209 to 210).

Verbatim's port, for Verbatim's own program, Core's own process (`own`, `machinery/reducer.rs` 406 to 407), judged by the control's `NodeWindow` program against it, as NVDA loads this module for its own process:

- The silence: Verbatim's own program's `GainFocus` and `StateChange` rules run first in their lists, as NVDA's app module handler runs before the object's (`eventHandler.py` 140 to 165), and pass nothing on for a control whose role is `Role::Unknown` and whose states hold `State::Invisible`. A role read that failed is `None` through `or_empty()`, which is not `Role::Unknown`, so a failed read is never silenced by this rule.
- The name: a `Role::Menu` object (NVDA's `POPUPMENU`) in Verbatim's own program is presented with the name "Verbatim", by a node rule of its own program applied where `Presented` is made, as NVDA sets `obj.name` at the object's creation. Verbatim's exit-only GUI has one popup menu, its tray menu ([the shell's tray and sounds](shell-tray-and-sounds.md), section 4.3), so naming every popup menu of its own program "Verbatim" is NVDA's rule exactly, with no state kept and no message from the GUI's thread (Claude, 2026-12-10). NVDA's identity of its menu is written `TODO(port)` for when Verbatim's own windows gain a second popup menu: the rule then reads the menu's owner chain from Windows, the root owner being the hidden frame, as the tell's `hidden_frame_owned` once did (`crates/verbatim-model/src/peer/window.rs` 55 to 59).
- The program-rule layer for loaded modules is not built (`features/behaviours.rs`, `Rules::loaded`, a `TODO(port)` for the extensions phase), so these two rules are written as Verbatim's own program's built-in module in one file, `features/own_program.rs`, chosen by that one test; the extensions phase's layer takes the file as its first module.

What this gives the hidden frame: the GUI raises it as its menu pops, as NVDA's `prePopup` raises NVDA's (`gui/__init__.py` 170 to 188), so a foreground on it reaches the drain. It is taken as any foreground is, and its focus, an invisible object, says nothing when its read gives the unknown role, as NVDA's own frame's does. The frame needs no mark and no fact on the tell (C3).

Cost: two comparisons per focus or state change, no read and no call. Tests (rig, pure): a focus on an invisible unknown-role object in Core's own process says nothing, one in another process is spoken, and one whose role read failed is spoken; a popup menu in Core's own process is named "Verbatim", one in another process keeps its own name. Each first shown failing with its rule removed.

## 7. Speech in each sequence this changes

NVDA's speech below is derived from the cited rules over what each read returns. The scenarios' snapshots of live NVDA (ADR 0008) are not made yet. Each scenario file says "its snapshot awaits its first NVDA runs and live run", and each derivation is checked against NVDA's live reference run of the scenario in the build that makes its speech real (section 8.1). Property values a read returns are named, not guessed.

### `mockapp_dialog`

| Step | NVDA | Verbatim today | Verbatim after |
|---|---|---|---|
| Tab to Cancel | "Cancel button": name, role (`BUTTON` is not silent on focus); focusable and focused removed (`processAndLabelStates.py` 50 and 63) | nothing (`speak` says nothing) | "Cancel button" |
| Shift+Tab to OK | Shift pressed first pauses speech (`keyboardHandler.py` 735 to 737); the Tab's cut ends the pause (`speech/speech.py` 233); "OK button" | the replay stops at the Shift | "OK button" |
| Tab to Cancel | "Cancel button" | nothing | "Cancel button" |

### `explorer_focus`

Each item is a UI Automation list item with a name and the states selectable, selected, focusable and focused.

| Step | NVDA | Verbatim after |
|---|---|---|
| Down to alpha | "alpha" (`LISTITEM` silent with a name); "selected" removed for a selectable list item on a focus (73 to 86); then "N of M" from the item's position and set size when the item reports them | the same, from `PositionInSet` and `SetSize` |
| Each other arrow, Enter into Inner, Backspace | likewise per item. Enter's new folder window keeps the same top-level window, so no foreground steps run. Each ancestor of the new item not in the old line is entered: the items list, a UI Automation list that is a content element with a name, is presentable and says its name and "list"; the panes between are layout and say nothing. Which ancestors are new is what the live run reads, compared with NVDA's live reference | the same |
| A repeated UI Automation focus on the same item while it keeps the keyboard focus | dropped at arrival; never pending | dropped at the arrival; before this design it was dropped at its job's turn and ended a caret watch while it waited |

### `switching_windows`

| Step | NVDA | Verbatim after |
|---|---|---|
| The text box closes and File Explorer comes forward | The foreground and the item's focus wait in one batch when they come within one pump, the foreground's own request being delayed by 10 ms; the run is tried newest first, so the item's focus is taken and the foreground skipped: the window is an entered ancestor, presentable as a client with a system menu, so "Inner - File Explorer", then the item, "Inner", with its position. The foreground alone, when the focus comes after its pump: speech is cut (`event_foreground`), then the window's object as a focus, its role `PANE` silent on focus, so its name alone, then the item's focus enters only what is below the window. A UI Automation item's focus is queued as it arrives; a foreground in the same batch is then refused at the drain as the focus within it | the same, by the drain (section 6.8) |
| Down held 3 times to gamma | each item as in `explorer_focus`. A repeated focus of one item is dropped at arrival | the same |
| Notepad brought to the front | after a cut, the window's name, "alpha beta.txt - Notepad", by the foreground's focus or, when the editor's MSAA focus is newer in the same cycle, as the entered top-level client (a role `WINDOW` object is never presentable, so the title is said once); then each presentable ancestor below it and the text editor's focus, "Text editor" and its role, with the line read by the text build | the same, but the line, which is the text build's |

### `dialog_in_notepad`

Notepad's Open dialog (`crates/verbatim-core-rewrite/src/features/focus/scenarios/dialog_in_notepad.scenario`). NVDA's speech is derived from the rules over what each read returns, as above; the names and roles are the reads' values, not guessed.

| Step | NVDA | Verbatim after |
|---|---|---|
| Control+O, until the focus is on "File name:" | The dialog's foreground and its field's focus come within one pump, the foreground's request being delayed: the run is tried newest first and the field's focus is taken (section 6.8). The dialog is entered as an ancestor: a dialog is presentable, so its name and "dialog", then its dialog text as its description (`NVDAObjects/behaviors.py` 189 to 194); the panes between are layout and silent; then the field's name and role, with its states. Should the pump take the foreground alone first, speech is cut and the dialog is said as a focus, then the field enters below it | The same, without the dialog text, the `Dialog` item's (section 11) |
| Tab held 8 times | Each control's focus: name, role and states, with the position where the control reports one; an ancestor not in the old line, such as a group, is said when presentable | the same |
| Alt+N, until the focus is on "File name:" | the field's focus again | the same |
| Left Arrow | the caret script: the character at the caret after the move (section 6.8, the caret job) | the same |
| Escape, until the focus is Notepad's text editor | the dialog closes; Notepad's foreground and its text editor's focus come together, and the newest is taken: the editor, with Notepad's window as an entered ancestor, presentable as a client with a system menu, so "… - Notepad", then "Text editor" and its role | the same |

No capture of Verbatim's Import a Theme dialog is needed: it served the postponement, which is dropped (Dickson, 2026-12-09), and this build says no dialog text to compare. The live `dialog_in_notepad` run, beside live NVDA's reference, is the evidence for a dialog's focus.

### `notepad_caret`

The focus speech of Notepad's text area comes before the body. The caret keys' speech is the editable text feature's, now through the caret job (section 6.8): each key's words are unchanged. A key whose wait a focus ends now says the unit at the caret, as NVDA's `_caretScriptPostMovedHelper` does; no step of this scenario has a focus during a wait. A key that moves nothing is said at the bound, as today.

## 8. The build: scope, steps and tests

### 8.1 Scope, in three builds

Three builds, in this order, each on its own branch and merged once its steps pass. Each is whole: nothing one builds is deleted by a later one, as the rewrite's rule for gaps between builds asks, and each says what becomes real when it lands.

**Kept facts.** Kept facts as `AsOf`, with the focus as their first owner (section 6.10): `machinery/as_of.rs`; the focus record moved into `machinery/focus/record.rs`; `Cx::is` and `Cx::still`; the correction at the Say; the sealing check's two rules in `xtask/src/sealing.rs`. About 165 lines in Core and 40 in the xtask. Its step is 8.2's "Kept facts". What becomes real: the judgements, proved in the rig only, since `speak` says nothing yet (`features/announcement.rs` 260 to 266), so no speech changes. Documents: the state plan's "Shared shapes" and rules (C6) and its "Focus speech" paragraph; the focus idioms' `is` and `still`; `verbatim-core-rewrite`'s crate guide on `as_of.rs`.

**NVDA's pump, waits and startup.** About 1,000 lines in Core, and about 400 outside the comparison with NVDA. Its steps are 8.2's steps 1 to 7:

- `cx.sleep`, `cx.now`, `cx.queue_after` (the rename of `due_in`) and `cx.run_ahead_after`, with the high-resolution timer in Core's shell;
- acceptance, its window facts (C3) and the `Shell::Acceptance` work;
- the pump, the unsorted events with NVDA's limiter, the pump job and the drain, with the MSAA arrival rules in it, and the foreground taken as a focus through today's commit and its cut on a walk that met nothing;
- the UI Automation arrival chain and `LastQueuedFocus`, removing `LastAccepted`, `drops` and `repeats`; each tell's trace at the arrival and each drained entry's;
- the commit of a walk that read no line (section 6.4, step 1), resolving the three markers;
- the listener's #3831 move into the drain;
- the caret job, and the outpost watch's removal with the protocol's `WaitForCaret`: in this build, since an MSAA focus waiting in the unsorted events would otherwise not end the outpost's caret watch;
- the desktop switch's job, since the drain otherwise hands `Drained::DesktopSwitch` to a job that does nothing;
- the startup focus job with `object_with_focus` (section 6.9); its desktop and ghost arms are the focus speech build's, after a short design of their own (section 8.5; Dickson, 2026-12-10);
- the end-to-end harness able to launch the rewrite, unrecorded, chosen per scenario by a typed `Reader` until the deletion, with the rewrite's images, sounds and exit checks, and with the readers' debug filter directives removed for a scenario on the rewrite (`docs/design/logging-latency.md` 3.6 and 543); every scenario not declared `reader rewrite` keeps the old app, so CI's `e2e` job stays green;
- the interface language, the `locale` setting, read by Core's shell at start with its strings loaded from the `locale` folder beside the executable, ported from the old app's `load_locales` (`crates/verbatim-app/src/main.rs` 673 to 685), since Core's shell reads none (Dickson, 2026-12-07);
- the scenario verbs and the harness's handling of them, and the two scenario files of Verbatim's menu (section 8.3);
- the measurements of 8.4.

What becomes real: the rewrite runs live and says ready after its startup focus; acceptance, the pump and the caret job decide what is queued and when, and the caret keys' speech comes from the caret job; Verbatim's menu scenarios run live and check the start and exit sounds and the exit code (8.3 says which runs complete in each build). Focus speech still says nothing. Documents: the porting guide's update ([jobs and pump](jobs-and-pump.md), "The porting guide's update"); the rewrite design's queue rules, approved waits and protocol rows (design.md item 7, 131, 187, 316 to 321, 527 to 571); ADR 0003's change on Core polling ([jobs and pump](jobs-and-pump.md), "The change to ADR 0003") and on the limiter; the state plan's `LastQueuedFocus`, `Waits` and planned `Told`; `docs/porting/state.md` 69 and the focus idiom "Last queued focus against the focus executed"; ADR 0003's "readers' last focus"; `docs/design/rewrite/facts.md`'s "The last focus accepted" row; the other pages naming the last focus accepted or `drops`, each rewritten for `LastQueuedFocus`: `docs/design/rewrite/design.md` 347, `books/dev/src/reference/uia-bugs.md` 573, the doc of `held_ids` in `crates/verbatim-scenario-replay/src/lib.rs` 316 to 318 and `books/dev/src/reference/crates/verbatim-scenario-replay.md` 18; the idiom's live-read sites, where the porting guide gives "a live read Core needs at a time", for the startup job's and the desktop return's `Shell::focus_window`; the crate guides of `verbatim-core-rewrite`, `verbatim-outpost-logic-rewrite`, `verbatim-listener-logic-rewrite`, `verbatim-model`, `verbatim-scenario` and `verbatim-e2e`; `docs/design/rewrite/scenarios.md`'s verbs and its rule for `reference none` (191), no longer planned, and the header field `reader`; the parity rows of section 11 that this build ends or adds (the caret rows, the desktop return, the 10 ms grouping and the menu events); and `books/dev/src/reference/test-coverage.md`'s rows.

**Focus speech.** About 1,190 lines in Core. Its step is 8.2's step 8: focus speech (section 6.5); the presentable ancestors with `WindowStyle` (section 6.7); the `Foreground` record and the foreground steps, which replace today's cut on a walk that met nothing, with the window in front read on every commit path (section 6.4); Verbatim's own program's two rules (section 6.11); the replay speaker's `Playback` (section 6.6); the desktop window and a ghost read plain by the listener (section 8.5). What becomes real: what a focus says; `mockapp_dialog` and `explorer_focus` run against NVDA's live reference, the three that open Notepad or a text box waiting for the text work (8.3); the D3 and "said twice" tests at the speech; Verbatim's menu says its name and item. Documents: the idiom's live-read sites for the foreground steps' `Shell::foreground_window` on each commit path; the remaining parity rows of section 11; `docs/parity/focus-context.md`, "A dialog's text", its Verbatim paragraph and every approved bullet replaced with NVDA's behaviour (Dickson, 2026-12-09), the dialog's text noted as the `Dialog` item's; the test-coverage rows of focus speech.

Not in scope: menus beyond the menu slot and fake focus the drain needs and Verbatim's own menu's two rules, the sleeping focus, the lock record, classic edit text, the recording's writers and the recording process, and the replay over recordings (a later build). `cargo xtask docs` checks each build's links and paths.

### 8.2 Steps, in dependency order, with the tests of each

Tests are chosen from the rewrite's verification strategy: unit tests through Core's rig, in its domain terms, for logic; the API matrix for what Windows does; live end-to-end runs for speech against real applications, compared with NVDA's live reference (8.3). Each test is first shown failing with its rule removed or broken, as named. No recording is written by hand, and no test relies on one.

**Kept facts, the first build.** `machinery/as_of.rs` with `FactOwner`, `Generation`, `AsOf`, `JudgesIs`, `JudgesStill` and `cx.rs`'s `Judging`; `Cx::is` and `Cx::still`, recorded as reads; the focus record moved into `machinery/focus/record.rs` as the first owner, with every row of section 6.10's tables of existing code and plain getters done, and the links' `Generation` renamed; the correction at the Say; the sealing check's two rules. Depends on nothing new; every later step writes its kept facts and its records' readers in this form, and step 3 builds `LastQueuedFocus` and step 8 `Foreground` with judgement methods only.

- The `compile_fail` doctests of section 6.10 (`==`, a `BTreeSet`, `cx.is(&ancestor)`), each first shown compiling with the derive or impl it forbids added, then failing without it.
- The sealing check's rules (`xtask/src/sealing.rs` tests): `focus.rs` naming `record::Seal` or `<Focus as FactOwner>::Seal` in a signature, a file other than `cx.rs` or a record module naming `Judging`, and a call of `control_report` outside `machinery/reducer.rs`, each in a tree broken on purpose, each failing the check; the real tree passing.
- The world-change check (rig): a job that reads an `AsOf` and keeps it across a commit is not logged; one that keeps `cx.is`'s answer across a commit and then acts is logged `Defect::Carried`. Shown failing with the `AsOf`'s `Debug` printing its generation, and with `Cx::is` not recorded.
- `is` and `still` (rig): the same object committed again, `is` true and `still` false; the focus moved to another control, both false; moved away and back, `is` true and `still` false; no write between, both true; a kept value with no identity, `is` equal to `still`. Shown failing with `is` answered from the generation alone.
- The generation (unit, in `focus.rs`): bumped by a commit and a reattach, not by a detach, so a handle made before a reader's end is `still` while the detached line is held.
- The walk: the existing `a_pumped_focus_now_starts_the_focus_job_again_without_a_second_pump` (`tests/pump.rs` 231) passes through `still`; `commit` given a held line whose generation moved refuses it. Shown failing with `commit` not judging.
- Speech (rig): a handler that waits while the same object is committed again says its speech marked as the focus's, and the next commit of another control drops it; one whose control the focus left during its wait, for a control that is neither an ancestor nor the foreground object, says nothing, the drop logged at the Say, as NVDA's manager drops an utterance whose command is cancelled (`wasGainFocusObj` stays set on the announced object, `eventHandler.py` 204, 234 to 235; `speech/manager.py` 501); one whose control is now an ancestor is said. Shown failing with `mark` judging `still` and sending stale speech plain.
- The handler's line-entry reads (rig): `presented_at`, `behaviours_at` and `reported` made by `cx.read_for` are logged as carried when the line changed across a wait and the job acts without reading again. Shown failing with them back in `cx.with`.
- The existing tests of stale speech (`tests/stale_speech.rs`), the review position (`tests/review.rs`) and kept results (`tests/results.rs`) pass unchanged.

Steps 1 to 7 are the second build, NVDA's pump, waits and startup.

**Step 1: the timed wait and delayed work.** `cx.now`; `cx.sleep` with `Waits::Sleep { due, slept_at }` on a high-resolution waitable timer in Core's shell, with logging's "sleeping" figure from `slept_at` and its test (`docs/design/logging-latency.md` 222); the rename of `due_in` to `cx.queue_after` across its callers, its docs and design.md 316 to 321; `cx.run_ahead_after` with its `Direct { Timed, Ready }` table. Depends on nothing new.

- A sleep keeps the job the front: a command that joins during it runs only after the job ends; the reducer takes inputs meanwhile, shown by a tell's arrival judged during the sleep. Shown failing with the sleep made a blocking wait of the reducer's thread.
- Dropping a sleeping job drops its timer: no wake follows. Shown failing with the ticket leaked.
- A read made before a sleep is judged by the world-change check at the next call that acts. Shown failing with the sleep not counted a wait.
- `cx.now` is the resuming input's stamp: two passes resumed by inputs stamped 3 ms apart read 3 ms apart; a live run gives the hook's and the listener's stamps.
- `cx.run_ahead_after`'s three tests ([jobs and pump](jobs-and-pump.md), "The caret wait, ported"): at its time ahead of waiting entries; inside a drain as a nested round of direct jobs alone; ordered against a pending pump by its input's order. Each shown failing against a reducer that runs a direct job as a queued one.
- The rename: the existing `due_in` tests pass unchanged under the new name.
- The shell's timer: a unit test of the shell's wait that a 10 ms sleep is answered by the timer handle, not the port's millisecond timeout. Shown failing with the timer handle left out of the wait.

**Step 2: acceptance and the window facts.** `should_accept`, the reshaped `WindowFacts` (C3), and the `Shell::Acceptance` work. Depends on nothing new; step 3 uses it.

- Each rule accepts and refuses at its boundary; the rules decide in order; a failed window is refused; an untested kind is accepted from a background window.
- The 16 tests of `crates/verbatim-core/src/focus/acceptance.rs` 221 to 425, re-expressed on the new facts, each first run with one rule's arm removed.
- `Shell::Acceptance` reads each window's facts and the foreground and active window, and a gone window as `Gone`; a matrix case on the API matrix for the reads against real windows.

**Step 3: the pump, the unsorted events, the limiter, the drain and the UI Automation arrival chain.** Step 3's tests assert commits, each tell's fate on its trace and each candidate's fate in the drain's log, never speech, since focus speech, the presentable ancestors and the foreground steps are the third build's; `repeats` and `drops` are deleted here, as the drain's repeat test and this step's UI Automation arrival chain replace them, and a drained foreground commits its window as a focus through today's commit, with today's cut on a walk that met nothing, which the third build's foreground steps replace. Contents: `judge_arrival` with `Arrival` and each tell's trace begun at the tell (section 6.2), `Pump`, `By`, `Unsorted`, `Defer`, `Limiter`, `Round`, `Placed`, the pump job, `cx.drain(Only | Flush)` replacing `run_pending`, `Drained` with each entry's cause, the MSAA arrival rules and foreground rules in the drain, `LastQueuedFocus` written at a focus's join with its `CaretTarget`, the removal of `LastAccepted`, the fake focus, the desktop switch at the front, and the commit of a walk that read no line (section 6.4, step 1). Depends on steps 1 and 2.

- The UI Automation arrival chain (rig): a repeat of the last queued focus while its element keeps the keyboard focus is dropped at the arrival, makes no entry, and a caret wait in progress goes on; a check with no answer, `Err(Gone)`, `Err(Failed(_))` or `Err(Defect)`, drops nothing; a focus refused by acceptance does not become the last queued focus; the order of the four checks; a refused tell's decision is logged on its own trace, begun at the tell, and makes no entry; a tell whose window is `Err(Defect)` is logged `Dropped(ReaderBroke)` on its trace and makes no entry, shown failing with it mapped to no window.
- A walk that read no line (rig): the ancestors step answered `NotThere` commits the focus with no ancestors (its foreground steps are the third build's tests); `PastDue` ends the job with nothing committed; `Defect` ends it logged. Each of the three paths (`gain_element`, `gain_object`, `execute`), shown failing with the `?` put back.

- The limiter's add and flush: a key's newest place, a foreground's two copies, show and hide, the menu slot, the four focus items and ten per thread with the last focus's exemption, each against `orderedWinEventLimiter.py`'s rule.
- The pump's timing: an immediate request; a delayed one while idle; a delayed one while busy, timed from the round's end; the whole pump delayed, not only the drain.
- The worked examples of [jobs and pump](jobs-and-pump.md), "Tests", with each candidate's logged fate: Alt+Tab to Notepad; Core busy then MSAA focus F then UI Automation focus U; a list's focus then its item's 1 ms apart; the delayed request timed from the round's end; the whole pump delayed; a deferral counted in a nested drain; the taskbar drains, then stays silent. Each shown failing with its rule removed: the newest-first order, the drain's place before the queue, the request's timing, the whole-pump delay, the shared deferral count, the taskbar's drain.
- The sequences of section 6.8's table, as tests of the drain: an MSAA focus then a foreground of another window in one batch, only the window; a foreground then an MSAA focus inside it, the window as an entered ancestor then the focus; two MSAA focuses, the newer a repeat of the last queued focus, nothing said and the older skipped; a newer foreground not in front, refused, the older focus taken; the newer refused at its object read, the older taken (D1's change, Dickson, 2026-12-09); a UI Automation focus never in the unsorted events; a desktop switch between two MSAA focuses, F, the switch and F2 all handled.
- The drain's failures: a gone window, `Dropped(WindowGone)`; work not started by its `not_after`, `Dropped(Unread)`; a candidate's failed ask, that candidate's false; the due passed, `Refused(Due)`.
- Rounds: an entry that joins while idle is claimed at its join; nothing is replaced while `Pumping`; a front-placed switch begins no round.
- `MayFlush`: the focus job cannot call `Flush` (a compile-fail test).
- The listener's filters: `tell_filters` (`machinery/reducer.rs` 2351 to 2357) also inserts `Foreground`, `MenuStart`, `MenuEnd`, `PopupStart`, `PopupEnd` and `SwitchEnd` (section 6.2), the kinds the drain's foreground rules, menu slot and fake focus read, as NVDA's hook takes every winEvent; a test that the listener is told them with no feature asking. The effect on the per-thread cap of ten: NVDA's limiter keeps menu events in their own one-item slot and foregrounds and focuses in the focus items (`IAccessibleHandler/orderedWinEventLimiter.py` 59 to 79), so none of these counts against the cap, which applies only to the generic events; switch ends are generic, at most one per key in their window, so they count as in NVDA. Today none of them is told unless a feature asks, so before the build a menu's start never reached Core; after it, each menu opening adds at most two tells.
- `LastQueuedFocus`: written at a join, by UI Automation at the arrival and by a drained focus at the hand-over; the listener's end empties an `Element` of its generation. Each reader judges through the record's methods of section 6.2, and a test per method shows it judging the record as it stands at the call, after a write made during the caller's wait.

- The pause inside a narrow pump: `Runs::Of { of, before }` (`machinery/queue.rs` 589 to 597, 754 to 757) holds the `Round` value in force when the focus job's watch pump paused, in place of today's bare `EntryId`, and sets it back when the job resumes; since the pump job alone runs under `Round::Pumping` and the focus job never pumps inside it, the value held is always `Round::Open { last }`, which `Runs::Of` types as `before: EntryId` of that `Open` round, so `Pumping` cannot be saved. Test (rig): a watch pump inside an `Open` round restores that round's `last` at the resume, and an entry joined during the pump is not replaced by the outer round's rule, first shown failing with the restore removed.
- An idle drain makes no work: `cx.drain(Drain::Flush)` with `Pump::Idle` and nothing unsorted asks nothing, queues nothing and logs nothing before its pause, so the tests that call `run_pending` today (`tests/cx.rs`, `front.rs`, `gives_up.rs`, `keys.rs`, `kinds.rs`, `latency.rs`, `pump.rs`, `queue.rs`, `requests.rs`, `results.rs`) keep their expected asks once they call `drain(Flush)`. Test (rig): one such drain's asks, queue and log are unchanged against a run with no drain, first shown failing with the drain made to start a pump job when idle.
- The rewrite's own MSAA focus tests that judge at the job's first turn (`tests/msaa.rs`), each re-expressed at the drain's candidate or ruled obsolete:

  | Test | Fate |
  |---|---|
  | `both_focuses_of_one_change_are_taken_when_the_outposts_probe_times_out` (332) | re-expressed: a probe that times out is that candidate's failed ask, its false, and the older candidate is tried; "both taken" is obsolete, since NVDA's run chooses one (`IAccessibleHandler/__init__.py` 1061 to 1092) |
  | `an_msaa_focus_in_a_ui_automation_window_ends_at_its_provider_read` (364) | re-expressed: the candidate's `isUIAWindow` call, the provider probe, refuses it at the drain |
  | `a_verdict_that_ends_while_a_focus_is_read_leaves_its_judgement_as_it_arrived` (403) and `a_verdict_that_ends_while_the_programs_focus_is_asked_leaves_its_judgement_as_it_arrived` (429) | re-expressed: the verdict is read at the drain for the candidate; one that ends after the candidate is chosen does not reopen it |
  | `a_provider_read_answered_without_its_probe_ends_the_job_and_writes_no_verdict` (457) | re-expressed: a malformed answer is the candidate's false, logged, with no verdict written |
  | `an_msaa_focus_is_taken_only_if_it_or_an_ancestor_read_up_to_the_top_is_focused` (648) | re-expressed: `shouldAllowIAccessibleFocusEvent` at the drain, `Refused(NotFocused)` |
  | `an_msaa_focus_that_meets_the_line_held_reads_its_ancestors_states_live` (669) | re-expressed: the drain's state walk reads each ancestor's states live |
  | `an_msaa_focus_judged_at_its_first_turn_is_taken_though_its_verdict_ends_during_its_walk` (718) | re-expressed: a verdict that ends during the chosen focus's walk does not refuse it; the "first turn" judgement is obsolete, the drain having judged it |
  | `an_msaa_focus_ends_at_its_turn_on_the_verdict_its_windows_ui_automation_focus_brought` (805) | re-expressed: the probe a UI Automation tell wrote at its arrival is the verdict the drain reads for a later MSAA candidate in that window |
  | `a_burst_of_msaa_focuses_in_a_program_not_told_of_asks_one_provider_read` (827) | re-expressed: a burst is one drain, which asks one provider read per window, the later candidates judged by the verdict it wrote |

**Step 4: the listener's #3831 move.** The listener's `Pending { Clear, Holding }` and its 20 ms timer go; foreground tells pass at once. Depends on step 3's `Defer`.

- The listener's tests of the hold are replaced by one that a foreground whose window is not yet in front is told at once; Core's deferral test of step 3 covers the rule.
- An old test of the hold is listed in `docs/porting/regressions/` if its case is not re-expressed in step 3.

**Step 5: the caret job.** `_hasCaretMoved` in `send_key_then_ask`, `Waits::CaretPass`, the pass's read with the kept selection and neighbouring-character evidence, `Queue::events_waiting` and the event kind on `Kind::Event`, the multipliers, the command's cancel, the desktop switch's silent end, the helper's speech. Depends on steps 1 and 3.

- The pass order: a command, then the drain, then a switch or focus, then the events within 60 ms, then the read, then the elapsed time, then the sleep from the fourth pass; each shown failing with its line moved.
- The bound from `cx.now` with each multiplier; the 60 and 30 ms windows judged by the previous pass's elapsed time.
- Each failure's fate ([jobs and pump](jobs-and-pump.md), "The caret wait, ported"): `NotThere` loops to the bound and says nothing (`a_wait_the_application_cannot_answer_says_nothing` kept); refused as hung and the deadline end silently; `Left` loops; the reader's end ends silently.
- A command during a pass's ask cancels it and the key is silent, with one answer, `Withdrawn`; a command during a sleep is seen at the next pass.
- A focus that waits ends the wait and the unit is said (`tests/caret.rs` 81 split).
- A desktop switch drained in a pass ends the wait and says no unit.
- The caret re-fire and the not-focused candidate ([jobs and pump](jobs-and-pump.md), "Tests", the last two rows): the wait goes on, the line is said.
- The tests named in [jobs and pump](jobs-and-pump.md), "What the outpost's watch takes in and gives out, mapped", rewritten: `tests/kinds.rs` 83, 143, 175 and 191 with a sleep row; the "ask 40 WaitForCaret" expectations; `starting_reads_cost_exactly` kept; one pass's read cost.

**Step 6: the outpost watch's removal.** `WaitForCaret`, its step, `Waited`, `MIN_POLL_US`, `MAX_BOUND_US`, `listener_takes`' arm, the outpost's `Request::Waiting` and `Request::Looking` with `Watch`, `TORN_READS`, `AbortedBy`, `KeyEffect::Ended`. Depends on step 5, the last user.

- The outpost's `crates/verbatim-outpost-logic-rewrite/tests/reads.rs` watch cases and verbatim-api-matrix's uia/step_wait_for_caret.rs (removed) are replaced by a matrix case for one pass's read and comparison against the same applications.
- The `Barrier` is answered between passes; the idle report stays busy through a caret wait, since Core's queue is not done (a control-plane test).
- `watch_checks_cost_exactly` and `wait_polls_execute_exactly` are replaced by step 5's read-cost test.

**Step 7: the desktop switch's job, the startup focus, the harness and the scenario verbs.** The desktop switch's job (section 6.6); the startup focus job (section 6.9, with the harness's environment variables, its desktop and ghost arms left to step 8, in scope by Dickson's ruling of 2026-12-09, with its tests there); the interface language's read at start; the scenario verbs and the harness's handling of them, with the two scenario files of Verbatim's menu (section 8.3); the end-to-end harness able to launch the rewrite, unrecorded, chosen per scenario. Depends on step 3. The tests:

- Out-of-turn input (rig): Control pressed during Down's caret wait queues a `Cut` and ends nothing; the switch away cuts speech and says "Secure Desktop"; the return's due reads the focus 200 ms later and it joins as a queued focus, writing `LastQueuedFocus`; a focus committed within the 200 ms leaves the due, which reads the focus again, as NVDA's. Each first shown failing with its rule removed.
- The interface language (unit, in Core's shell): a `locale` setting with a folder beside the executable loads its strings; a tag that does not parse, or a folder that does not load, is logged and leaves the embedded English, as the old app's `load_locales` does (`crates/verbatim-app/src/main.rs` 673 to 685). Each first shown failing with the read left out.
- The scenario parser (`crates/verbatim-scenario` unit tests): each new header field, action, evidence and check parses, and each is refused where `docs/design/rewrite/scenarios.md` refuses it (`start body` outside the startup and exit scenario, `check` of a fact not on the runner's list); each first shown failing with its arm removed. The runner carries each out with what exists: `start-reader` starts the guardian as a run's start does, which `start body` moves into the body; `quit-reader` sends the control plane's built `Quit` (`crates/verbatim-control/src/protocol.rs` 105); `until exit` waits on the guardian's process; `check exit-code` compares its exit code. No request is added to the control protocol. Input in a scenario with no fixture: the runner sends input only while a fixture's window is in front (`scenario_file.rs` 262 to 272), which a scenario of Verbatim's own windows has none of. In such a scenario a gesture of Verbatim's (`press verbatim+v`), which the hook takes so no application receives it, is sent whatever is in front; any other input waits, as evidence, up to the window bound, for a window of the reader's own process to be in front (the agent's foreground window, its `image` that of Core's shell), and is refused if none comes. Tests: a no-fixture scenario's Down Arrow sent while Verbatim's menu is in front, and refused with Notepad in front, each first shown failing with the rule removed.
- `docs/porting/regressions/` gains the old acceptance tests, each re-expressed or ruled obsolete with its reason.
- The parser's two rules for the new verbs. `check exit-code <code>` stands after the body's last step with no `until`: it is the run's check, not a step, and it waits for the reader's exit itself, up to the window bound, before comparing the code, so it needs no evidence of its own; the parser refuses it anywhere else. `until` after `start-reader` takes no numbered input: `start-reader` sends none, so its `until handled` holds at the reader's readiness evidence, the ready event the harness passes (`VERBATIM_READY_EVENT`, `crates/verbatim-core-shell/src/harness.rs`) followed by Core's idle report; the parser refuses any other evidence after `start-reader`. Tests: each refusal and each wait, first shown failing with the rule removed.
- The menu scenarios' snapshots: made with `cargo xtask scenario accept` (`xtask/src/scenario.rs` 125 to 151) from a live run's `said.txt`, holding the sounds and the cut alone in this build and re-accepted in the third with the menu's speech. `Live::walk`'s check that nothing is said after the last step (`crates/verbatim-e2e/src/scenario_file.rs` 376 to 403) does not run after `until exit`, since the reader has exited and its exit sound is the step's own speech.
- `reference none` across the tools: the files check builds `docs/design/rewrite/scenarios.md` 191's planned rule, so a `reference none` scenario's snapshot stands with no `nvda.txt` and no NVDA worlds, and one with them is refused (`crates/verbatim-scenario/src/files.rs` 199 to 249); `cargo xtask scenario nvda` refuses such a scenario by name (`xtask/src/scenario.rs` 50 to 108). The NVDA path's entry takes a `NvdaScenario`, a type only a scenario parsed with `reference nvda` makes, so NVDA's capture (`crates/verbatim-e2e/src/nvda_capture.rs` 157 to 203; `nvda_run.rs`) never meets the new verbs and needs no arms for them. Tests: each refusal, and the files check passing a `reference none` snapshot, each first shown failing with its rule removed.
- One name per scenario: the second file is `quit_with_the_verbatim_menu_open.scenario`, since the registered Rust scenario `quit_inside_the_verbatim_menu` (`crates/verbatim-e2e/src/registry.rs` 108, 447) keeps its name until the deletion; and `every()` (`registry.rs` 603) gains a check, run by `cargo xtask ci`, that no registered name equals a scenario file's stem, first shown failing with the old name.
- Which reader a scenario launches, until the deletion: one typed value, `enum Reader { OldApp, Rewrite }`, declared per scenario: a scenario file's header field `reader rewrite`, absent meaning `OldApp`, and a registered Rust scenario's `ScenarioDef` field, `OldApp` for every one today. The harness's launch takes the `Reader` and nothing else picks a binary, so no scenario runs on both unless asked: `cargo xtask measure` and `trace scenario` take `--reader old|rewrite`, the explicit ask by which 8.4 measures today's code and this build on the same scenario. The two menu files say `reader rewrite`; every other scenario keeps the old app, so CI's `e2e` job stays green through this build and the next. Tests: the header parses and is refused twice; a file without it launches the old app; the launch's binary follows the value, first shown failing with the default flipped.
- The images, one table, each tool naming the old app's while its scenario is `OldApp`:

  | Old app's | The rewrite's |
  |---|---|
  | `verbatim.exe`, the launched process: `VERBATIM_E2E_VERBATIM_EXE`'s default `target/debug/verbatim.exe` (`crates/verbatim-e2e/src/scenario.rs` 202 to 207), the remote folder's `verbatim.exe` (`xtask/src/local_e2e.rs` 211 to 215), `--verbatim-exe`'s default `target\release\verbatim.exe` (`xtask/src/perf.rs` 55 to 63) | `verbatim-guardian.exe`, which starts Core, `verbatim-core-rewrite.exe` (`crates/verbatim-guardian/src/main.rs` 31) |
  | the `verbatim-app` package in `SUITE_BINARIES` and `STAGED_BINARIES` (`scenario.rs` 4265 to 4318, 4359 to 4410) | `verbatim-guardian` and `verbatim-core-shell` (binary `verbatim-core-rewrite`) |
  | the `verbatim-outpost` and `verbatim-listener` packages | `verbatim-reader-windows`, binaries `verbatim-outpost-rewrite` and `verbatim-listener-rewrite` (`crates/verbatim-core-shell/src/launch.rs` 68 to 69) |
  | `verbatim-synth-host`, `mockapp`, `verbatim-event-record` | the same, used by both |
  | `perf.rs`'s staged list and symbols (100 to 111, 507) | the rewrite's four images and their symbols, for `--reader rewrite` |

- The sounds: `crates/verbatim-core-shell/build.rs` copies the top-level `sounds` folder beside the executables, as `verbatim-app/build.rs` does (14 to 15, 45, 63), since Core's shell loads the theme's sounds from its folder (`crates/verbatim-core-shell/src/speech.rs` 88) and the menu scenarios hear the start and exit sounds; the stage copies it as today (`scenario.rs` 4436 to 4441).
- The exit and process checks (`scenario.rs` 162 to 176, 2396 to 2462, 2575, 2672 to 2745, 3185 to 3216) for a `Rewrite` scenario: the launched process is the guardian; Core, `verbatim-core-rewrite.exe` in the guardian's generation job, is counted as its child and must exit with code 0 before the guardian; the readers are `verbatim-outpost-rewrite.exe` and `verbatim-listener-rewrite.exe` under Core; "exited before Verbatim", the crash checks and `end_verbatim_process` name these images and that job. Tests: a clean menu exit passes them, and a Core killed first fails them, first shown failing with Core left out.
- The interface language's place in the start: read in Core's shell after the settings and before `SpeechStart::new` and the GUI's menu (`crates/verbatim-core-shell/src/main.rs` 191, 195), so speech and the menu are made in the user's language.

Step 8 is the third build, focus speech.

**Step 8: focus speech, the presentable ancestors, the foreground object and Verbatim's own program.** Focus speech (section 6.5), the presentable ancestors with `WindowStyle` (section 6.7), the `Foreground` record and the foreground steps on every commit path (section 6.4), Verbatim's own program's two rules (section 6.11), the replay speaker's pause (section 6.6), and the desktop window and a ghost read plain (section 8.5, with its tests there). Focus speech and the presentable ancestors depend on nothing of the second build and may be written beside it; the foreground steps replace the second build's cut. The tests:

- The foreground (rig): a first focus runs the foreground steps, one foreground read, a cut, then the lists; a focus inside the committed window runs none; a failed foreground read falls back to the line's entry below the desktop; `Core::expired` keeps an utterance about the foreground object and drops one about a left control; an MSAA item raising its focus twice with no key between is said twice (D3), re-expressing `crates/verbatim-model/src/speech.rs` 677 to 750's four cases; a return to the last focus after another window's foreground is a repeat, as NVDA's; a walk ending at a process boundary, at a plain window or at a failed parent (`WalkEnd::ParentFailed`) below the desktop in a new top-level window runs the foreground steps and one in the same top-level window runs none, each shown failing with the top-level comparison removed; a `ParentFailed` with no continuation, or continuing from the desktop, and a walk that read no line, run them even in the same top-level window, shown failing with the continuation's case removed; each commit path (UI Automation, drained, `execute`, fake focus, desktop return, startup) reads the window in front by the one shell work, shown failing with the read removed from one path; a drained foreground's focus skips the repeat test, shown failing with the repeat test called in its path.
- Speech (pure, in `speech.rs`'s tests): each of `getPropertiesSpeech`'s orderings; the silent roles with and without a name; the silent values; each state rule Verbatim's states can hold; NVDA's state order; "N of M" bounds; the level put first once; `FocusEntered` leaving out the value, the shortcut but for a list, and the level; a change saying only what changed; a failed read of the shortcut, the position, the set size or the level said as absent; the re-expressed cases of `crates/verbatim-core/src/focus_speech_tests.rs`.
- Presentable ancestors (pure and rig): each arm of `presentation` and `presentable` at its boundary; a focus entering a named group box inside a dialog says the dialog, the group, then the focus; a nameless pane says nothing; a menu bar entered cuts speech; an ancestor already in the line is not said again; an MSAA object of role window at child 0 is never said; a failed `IsContent` or `WindowStyle` read taken as absent. Each first shown failing with one arm removed.
- Verbatim's own program: section 6.11's tests.
- The replay speaker's Shift pause, cut and resume, each first shown failing with the pause removed.
- `docs/porting/regressions/` gains the old foreground tests (`crates/verbatim-core/tests/foreground.rs`, 29 tests), each re-expressed or ruled obsolete with its reason.

**The old Core's tests, mapped.** Each goes to `docs/porting/regressions/` with its fate, re-expressed in the step named or ruled obsolete with its reason, as the regressions item requires:

| Old tests | Count | Fate |
|---|---|---|
| `crates/verbatim-core/src/focus/acceptance.rs` | 16 | re-expressed in step 2 on the new facts |
| `crates/verbatim-core/src/focus/validity_tests.rs`: the console element, `EXCEL6`, the first NetUI menu item, File Explorer's switcher frames | 4 | app-module and console behaviour of later phases: listed, each naming its phase |
| `validity_tests.rs`: a UI Automation focus valid with no read, refused by the verdict, a duplicate while still focused | 3 | re-expressed in step 3's UI Automation arrival chain |
| `validity_tests.rs`: the menu opening on the committed element; a menu start needing its role; the menu check's read | 3 | `UiaMenuOpened` as `gainFocus` re-expressed in step 2; the MSAA menu start with the menu slot and fake focus in step 3; the menus' own speech is the product phase's |
| `validity_tests.rs`: an MSAA focus needing its focused state; an MSAA duplicate and the repeated item; refused by acceptance, the verdict or the hidden frame; the desktop window with no reader; a focus with no key since naming the committed item's ids; a last focus held by child 0 naming no identity; a pending focus at the committed item's ids counting; the object named a duplicate unless refused before the test; a foreground valid unless a foreground row refuses it; a recovered read of the last focus's element | 10 | re-expressed in step 3 against the drain and `LastQueuedFocus::Object`'s identity with its child id (section 6.2); the hidden frame is obsolete (ADR 0003: Verbatim's own windows have no exception); the desktop window waits for section 8.5's plain read; the recovered read is obsolete, the recovery set being the reducer's hang check |
| `validity_tests.rs`: valid counts and unconfirmed candidates, a newest duplicate hiding an older one, a duplicate behind an unconfirmed one, a valid candidate behind an unconfirmed one, stored facts deciding a waiting candidate, a candidate past the bound, a counting item winning over the queue | 7 | the old Core's confirmation of candidates across its queue, replaced by the drain's newest-first run with its fallback: the speech each pinned is re-expressed in step 3's run tests; the mechanism's own rules are obsolete |
| `crates/verbatim-core/src/focus/versions_tests.rs` | 14 | the startup rows in step 7's startup read; a reader's focus becoming both versions and the empty last re-taken, in step 3's `LastQueuedFocus` joins; the three marker rows obsolete, as no foreground empties the record (Dickson, 2026-12-10); the reader's end in step 3; the known ancestors and an ended generation's known entries in the held view's existing tests; the caret target only while committed in step 3's `CaretTarget`; the `accFocus` read kept with no event ids in step 3's identity after the list redirect; the sleeping focus waits for `Sleeping` |
| `crates/verbatim-core/src/focus/shown_tests.rs` | 20 | obsolete: the postponement is dropped and a hidden dialog's focus is read when its event is processed, as NVDA (Dickson, 2026-12-09); listed in the regressions list with that ruling |
| `crates/verbatim-core/tests/replay_validity.rs` | 13 | recordings of the old app: each case named in the regressions list against the live scenario that covers it (the Open dialog's rows by `dialog_in_notepad`; the desktop and mouse rows by `explorer_focus`; the tabs and the settings dialog's rows by Verbatim's own settings, a later scenario), re-expressed as rig tests where the sequence is NVDA's; the Import dialog's row is obsolete with the postponement (Dickson, 2026-12-09) |
| `crates/verbatim-core/tests/hung_theme_dialog.rs` | 1 | a dialog whose events arrive while its window is hung, spoken once it answers: NVDA drops a hung window's event at its object (`winEventToNVDAEvent`) and says the dialog only at a later event, so the case is re-expressed in step 3 as NVDA's, and the difference from the old Core is listed under "Returns to NVDA's speech" |

### 8.3 End-to-end evidence: live runs against NVDA's reference

Live focus is built before the recording's writers (section 2), so nothing here relies on a recording. The second build lets the end-to-end harness launch the rewrite, with no `--record`, for each scenario declared `reader rewrite` (step 7); each run's video is taken by today's mechanism (`record_audio`, `crates/verbatim-core-shell/src/harness.rs` 95, and the agent's `capture-desktop`). Its evidence:

- Unit tests through Core's rig, as above: the build's logic is proved there; end-to-end runs check speech and whole features against real applications (Dickson, 2026-12-09).
- Live end-to-end runs against the real applications, each beside NVDA's live reference run of the same scenario where it has one (`cargo xtask scenario nvda`; `docs/design/rewrite/scenarios.md` 79 to 80). Each step's speech is compared with NVDA's by hand in the build's report, which stays the comparison until the replay build exists; every difference is either a row of section 11 or a defect fixed in the build. A run is promised only in a build where it can pass. The live runner opens each fixture and waits for the line that says it is open (`crates/verbatim-e2e/src/scenario_file.rs` 346 to 361): a Notepad or text box fixture for the first line of its text (130 to 139), a mockapp fixture for its focused element's name, a folder for its first item's (158 to 187); and it takes each `then` only once the step has said something (252 to 271, 380 to 384). So:

  | Build | Runs that complete | Why the others do not |
  |---|---|---|
  | Kept facts | none | nothing a run hears changes |
  | NVDA's pump, waits and startup | Verbatim's two menu scenarios below, written with no fixture and no `then`, so they wait on evidence and Core's idle report alone; and the measure scenarios of 8.4 that wait only for windows | no fixture's opening is said: focus speech is the third build's |
  | Focus speech | `mockapp_dialog` and `explorer_focus`, whose openings wait for focus speech; the menu scenarios again, now with the menu's speech | `switching_windows`, `dialog_in_notepad` and `notepad_caret` open Notepad, whose opening waits on a rewrite run for the focus speech "Text editor document" instead of the first line of text, until the product phase's text work ports the line `speakObject` reads of a focus with text (`crates/verbatim-core-rewrite/src/features/announcement/default.rs` 15) and removes that wait (Claude, 2026-12-10) |

  No build here must run a fixture's scenario before its opening is said, so the runner gains no wait without speech: a wait on the control plane's focus report would serve only runs that cannot otherwise pass, and none is promised. The caret job's live check therefore comes with `notepad_caret` in the text work; in the second build the caret job is proved by the rig (step 5), the API matrix (step 6) and the measurements, whose `measure_keys_text_box` and `measure_keys_notepad` wait for windows, not speech.
- The captures the jobs and pump design names (an MSAA focus during a caret key, `experiments/a-caret-key-in-a-classic-control-raises-no-repeated-focus/`; a `SysListView32` list's focus and item, `experiments/a-list-view-raises-its-focus-then-its-items/`; the Start menu opening, `experiments/the-start-menu-opens-with-its-search-box-focused/`; the Import a Theme dialog is dropped with the postponement, Dickson's ruling of 2026-12-09) are made with `verbatim-event-record`, which records what the applications send with no screen reader running (`docs/design/recording.md`, "verbatim-event-record", 137 onward), before the rig tests taken from NVDA's source for those sequences are accepted, so each such test's sequence is one a capture shows can happen, as the test-tools rule asks.
- A caret pass's read against real applications is the API matrix's case (step 6); each pass's timing is the rig's scripted clock (step 5).
- The replay over recordings, and the snapshots it writes, are a later build. No replay is marked passing by these builds.
- Verbatim's menu and exit, moved here from the shell's tray and sounds build ([its design](shell-tray-and-sounds.md), section 10), which built the menu and the sounds but could not add their scenario files: the scenario parser refuses a verb it does not know (`crates/verbatim-scenario/src/scenario.rs`, `Action::parse` 149 to 175, `Evidence::parse` 221 to 237, `Scenario::header` 403 to 422), and every file it parses is registered as an end-to-end test against the old app. The second build adds the verbs they need, from `docs/design/rewrite/scenarios.md`: the header fields `reference none <reason>` and `start body`, the actions `start-reader` and `quit-reader`, the evidence `until exit`, the line `check exit-code <code>`, and the header field `reader rewrite` (step 7), each carried out by the runner as step 7 says, with the rule for input in a scenario with no fixture (step 7), and then the two files in `crates/verbatim-core-rewrite/src/features/gui/scenarios/` (planned). `verbatim_menu_exit.scenario`:

  ```
  # Verbatim's own menu, opened by Verbatim+V, and Exit chosen in it: the start
  # sound first, the menu's one item, and the exit sound last.
  reference none Verbatim's own menu, which NVDA has no counterpart of
  reader rewrite
  start body

  body
  start-reader
    until handled
  press verbatim+v
    until handled
  press downarrow
    until handled
  press enter
    until exit
  check exit-code 0
  ```

  `quit_with_the_verbatim_menu_open.scenario`:

  ```
  # Verbatim quit while its own menu is open: the menu ends with the reader,
  # which exits cleanly.
  reference none Verbatim's own menu, which NVDA has no counterpart of
  reader rewrite
  start body

  body
  start-reader
    until handled
  press verbatim+v
    until handled
  quit-reader
    until exit
  check exit-code 0
  ```

  The speech each step expects, derived from NVDA's own app module and the rules of sections 6.4, 6.5, 6.7 and 6.11 over what the menu's reads give; the names are the menu's own (Exit, "E&xit"), the roles and states the reads' values. A step heard in the second build hears its sounds and no focus speech; the third adds the focus speech:

  | Step | NVDA, for its own menu | Verbatim |
  |---|---|---|
  | `start-reader` | `start.wav`, then the focus (`core.py` 737 to 741) | the start sound, then the startup focus's speech (section 6.9) |
  | Verbatim+V | the key's cut; the pointer moved to the desktop's centre and the menu popped there (`gui/__init__.py` 202 to 207); the hidden frame raised when another process is in front (`prePopup`, 186 to 188), and a focus on it, an invisible object of unknown role, silent (`appModules/nvda.py` 204 to 207); the menu start makes the popup menu the focus (`IAccessibleHandler/__init__.py` 942 to 973), named "NVDA" (`appModules/nvda.py` 198 to 202), its role `POPUPMENU`, "menu" (`controlTypes/role.py` 233), not silent on focus (538 to 551): "NVDA menu" | "Verbatim menu" |
  | Down Arrow, until the focus is on Exit | the item's focus: its name, its role `MENUITEM` silent on focus with a name (544), its keyboard shortcut; no position, since a plain MSAA menu item reports none and `guessObjectPositionInformationWhenUnavailable` is off (`NVDAObjects/IAccessible/__init__.py` 1778 to 1816): "Exit x" | "Exit x" |
  | Enter, until exit | the Exit dialog, with `askToExit` on, its default (`gui/__init__.py` 331 to 340); NVDA exits only from the dialog | speech cancelled, the exit sound, exit code 0, with no dialog: the pending parity entry of [the shell's tray and sounds](shell-tray-and-sounds.md), sections 6 and 9 |
  | `quit-reader`, with the menu open, until exit | no counterpart | speech cancelled, the exit sound, exit code 0; the menu ends with the reader |

  Whether the frame's read gives the unknown role and the invisible state, and the menu item its shortcut, is what the third build's live run shows; a read that differs is a defect of the read, or a row of section 11 if Windows gives Verbatim's frame another role than NVDA's.

- The live end-to-end scenario `stale_focus_behind_a_caret_key` on the old Core stays as it is until the deletion; its case is re-expressed in step 5's rig tests, and live in `notepad_caret`'s run in the text work.

### 8.4 The measurements

All are taken in the second build, NVDA's pump, waits and startup, at most 20 runs each, release build, each needing the desktop.

[The jobs and pump design](jobs-and-pump.md) names six ("The measurements"), which come before the caret steps are accepted: the pipe's round trip, checks per caret key per application, thread wake-ups per held key, key to first sound, processor time per key, and Core's wake latency on a 10 ms sleep.

- The four that measure today's code (checks per key, wakes per key, key to first sound, processor time) measure the commit before this build, so they can run at any time on that commit, beside the build, and need not come before it. They must be in before step 6 is accepted, since step 6 removes the watch they count and the comparison with the caret job needs them.
- The pipe's round trip measures the transport, which the build does not change, so it can also run beside the build; it must be in before step 5 is accepted, since Dickson's bound of about 1 to 2 ms a round trip decides whether the later sleep is tuned.
- Core's wake latency on a 10 ms sleep needs step 1, so it runs once step 1 is built, before step 5 is accepted.
- Then the same four per-key figures are measured on the build, for the report, against today's.

Logging and latency hands these to live focus, since they need the rewrite to run live with the harness on it (`docs/design/logging-latency.md` 59 to 60 and 500 to 506). Each runs on the rewrite once step 7's startup read and harness move are in, where it can pass:

- `cargo xtask measure` over the measure set's `measure_` scenarios (`crates/verbatim-e2e/src/registry.rs` 579 to 598), for Core's processor time per event and the wake-ups of `verbatim-log` per announcement. The scenarios that wait only for windows (as `measure_keys_text_box`: `ready` and `in_front`, `crates/verbatim-e2e/src/scenarios/measure.rs` 130 to 142, 932 to 951) run in the second build, each figure for what the build says. Four wait for a terminal's speech (`expect_prompt_read` and `take_next` in `body_focus_tabs`, `body_stale_caret_console_host`, `body_keys_console_host` and `body_keys_windows_terminal`, `measure.rs` 244 to 256, 819 to 835, 1078 and 1097), which the rewrite has no feature for (`features/terminal` holds only its scenarios): they run with the product phase's terminal work.
- `measure_keys_text_box`, key to first sound and processor time per key, against the rewrite, in the second build.
- `conhost_flood` at the harness's `info` and `debug` filters, the outpost's event thread's processor time at each: it asserts the console's prompt and the flood's speech (`crates/verbatim-e2e/src/scenarios/terminal_flood.rs` 249 to 261), so it too runs with the product phase's terminal work, and the readers' debug filter directives are removed at the second build's harness move without it.

The binary for today's code is the current app, `crates/verbatim-app` built in release, whose old Core uses the outpost watch; the harness is `cargo xtask trace scenario` (`xtask/src/trace.rs`), as `books/dev/src/explanation/design/key-holding.md`'s Costs were measured, over `notepad_caret` and the console host's held-key scenario. The figures of a key's stages on the rewrite are read from the latency line logging built (`docs/design/logging-latency.md`, section 4.3), with no recording. The rewrite's binary cannot run live until readiness works (section 6.9), so the build's own figures are taken with the rewrite's shell once step 7's startup read is in, with the same harness.

None blocks steps 1 to 4. The four measurements of today's code and the round trip can run before the build starts, on the machine left free after logging and latency; that is the plan, with the timing above as the latest each may come.

### 8.5 Objects no application serves: the desktop window and a ghost (the third build)

Moved to the focus speech build with a short design first (Dickson, 2026-12-10), and widened the same day to every object and event NVDA makes itself, so that one mechanism serves those of the skeleton and product phases and takes the later ones without a second (Dickson, 2026-12-10). This build builds only the desktop window and a ghost. Today `object_with_focus` logs `NoObject::Plain` for both (`machinery/focus/with_focus.rs` 82 to 84), so nothing is said, and with nothing in front at start Core never reports ready.

#### What NVDA makes itself

Events. A grep of `queueEvent(` and `executeEvent(` across `nvda/source/` finds 102 call sites beside the two definitions:

| Kind | Sites | Phase | Verbatim's form |
|---|---|---|---|
| The focus read with `objectWithFocus()` and queued, which can land on a plain window | 9: `core.py` 433 (start), `IAccessibleHandler/__init__.py` 812 (desktop return), `appModules/excel.py` 91, `NVDAObjects/IAccessible/winword.py` 521, `NVDAObjects/window/excel.py` 406, 539 and 1505, `appModules/windowsinternal_composableshell_experiences_textinput_inputapp.py` 161 and 400; and the fake focus, `_fakeFocus` (`IAccessibleHandler/__init__.py` 992 to 1003), which queues through `processFocusNVDAEvent` (782) | skeleton (start, desktop return, fake focus); office (Word, Excel); the input app's module (`docs/roadmap/configurability.md`) | `object_with_focus` and a focus job on its object: built, with the plain arms below |
| Core's own steps on objects it holds: `loseFocus`, `focusExited`, `focusEntered`, `foreground`, `becomeNavigatorObject`, `typedCharacter`, `caretMovementFailed`, `mouseMove`, the focus rectangle note, and the queue running an event | 14: `api.py` 94, 193, 353; `eventHandler.py` 87, 413, 419; `globalCommands.py` 290, 292; `editableText.py` 191; `mouseHandler.py` 244; `keyboardHandler.py` 355; `NVDAHelper/__init__.py` 339, 675; `winConsoleHandler.py` 186 | skeleton and product (focus, keys, navigation), display model (the focus rectangle) | Core's steps in its jobs; no object is made |
| An event a handler, app module or behaviour raises on an object, served by an application or made by NVDA (the objects table) | the other 79 (the handlers' own queueing, `UIAHandler/__init__.py` 868 to 1201, `IAccessibleHandler/__init__.py` 688 to 939, `JABHandler.py`, `winConsoleHandler.py` 170; app modules; `NVDAObjects/` behaviours and Office classes) | product, office, java, configurability, maths, ocr | a Core job queued with the object it read, as `Job::drawn` is today: nothing new for the event; the object is the objects table's |

Objects no application serves as NVDA presents them:

| Kind | NVDA | Phase | Verbatim's form |
|---|---|---|---|
| A plain `Window` built from a handle, every fact read from Windows: the desktop (`Desktop`, `NVDAObjects/window/__init__.py` 409 to 413; `core.py` 608), a ghost or hung window (84 to 98), a window's neighbours and parent (255 to 293), screen review's root (`review.py` 73), a document's or a skipped window root (`NVDAObjects/IAccessible/MSHTML.py` 1206, `NVDAObjects/IAccessible/__init__.py` 1252) | name, role, states from the window (190 to 194, 299 to 306) | skeleton (desktop, ghost: this build); product (the `Desktop` class, `docs/roadmap/product.md` 240; object navigation, `docs/design/objects.md`); display model (screen review) | a reader's plain node, below |
| An object NVDA shapes over data it reads from the application: `GroupingItem` (`NVDAObjects/IAccessible/sysListView32.py` 396), `RowWithFakeNavigation` and `_FakeTableCell` (`NVDAObjects/behaviors.py` 713, 913), Excel's cells and drop-down items, PowerPoint's `PpObject`, Office charts, the input composition and candidates (`NVDAObjects/inputComposition.py`, `NVDAObjects/behaviors.py` 636, `NVDAHelper/__init__.py` 427, 498), the display model's nodes | read through the application or NVDA's helper in it | product (`docs/roadmap/product.md` 120, 122, 246); office; configurability; display model | a node kind of the outpost that reads that application, added by its phase |
| An object whose facts are NVDA's own: the recognition result and the maths interaction, each a `Window` of the focus's window (`contentRecog/recogUi.py` 95, 113; `mathPres/__init__.py` 130, 159); the secure desktop's sleeping object, no window (`winAPI/secureDesktop.py` 55 to 70) | NVDA's own data behind a plain window, or none | ocr, maths; the sleeping focus (state plan) | the plain node of that window, with a Core behaviour holding Core's facts in the line entry's `Composed` (`docs/porting/state.md`, "Core: the focus"); the sleeping focus is the focus record's planned `Sleeping` state, with no object |
| An object an extension makes, as an add-on's own `NVDAObject` class | an add-on's Python object | extensions | the extension design lets an instance name only nodes a reader made and it holds (`hand-on-focus(node)`, `docs/design/rewrite/extensions-design.md` 320; its held ids, 178 and 225), and a recogniser returns its text and boxes to Core (99), so an extension makes no object today. One whose facts the extension owns would be the recognition result's shape: a reader's node with a behaviour whose facts the instance gives on each read, which needs a hook of the extension API (his, "Who decides" item 1), not a second way to hold an object |

So every object, served or not, is a node a reader makes from what it reads, and NVDA's classes over it are Core's behaviours; facts Core or an extension owns ride in a behaviour, as NVDA builds those objects as `Window` subclasses. One mechanism; later phases add node kinds, behaviours and, for extensions, a hook, never a second way to hold an object. (`LockScreenObject`, `NVDAObjects/lockscreen.py` 10, is an overlay on objects an application serves, not a made object.)

#### The choice

Core decides when a plain window is read, at the start, the desktop return and the fake focus, from its shell's read of the window in front, as today. The focus listener, the reader that serves no one program, only answers: it reads the window as NVDA's plain `Window` in a slot of its own and makes the node's reference. Weighed:

- A peer with no pipe (ADR 0003's "Core's plain reader", design.md 332): Core would hold a copy of facts Windows owns, read once (the old one's `PlainObject`, `crates/verbatim-core/src/focus/plain.rs` 84 to 101), which needed its `Destroyed` state and a destruction hook to say "window invisible" as NVDA's live read does (70 to 76, 220 to 233); an arm in each of the 160 uses of `Peer::` variants in Core; and Core minting references, which only a reader may (`IdRef::sent`, `xtask/src/sealing.rs` 381). Rejected: a second holder of a fact, and a lifecycle NVDA lacks.
- A focus whose object is a window value: `Reach` and every ask about the focus would match a second shape of "the focus's object", and a command on it would still need something to answer it. Rejected: two representations of one fact.
- The listener: it already runs the shared reader rules for Core's batches (`ListenerAsk::Steps`, `crates/verbatim-listener-logic-rewrite/src/lib.rs` 322 to 325) and a window's object kept unfetched is already a node kind (`Held::Window`, `crates/verbatim-reader-rules-rewrite/src/arena.rs` 146 to 163). A plain read calls into no application, so neither a hung window nor the desktop window manager's ghost can hold it. Chosen.

This moves work Dickson gave Core (ADR 0003, "A frozen window", 2026-11-19) to the listener, and adds a listener slot, as he approved (Dickson, 2026-12-10).

#### The design

- `Subject::Plain(WindowHandle)` in `verbatim_model::peer::batch`: a window as NVDA's plain `Window`, read with calls to Windows alone. A subject of the existing `Steps` request, as `Subject::Window` is, not a new kind of request (Claude, 2026-12-10). The plan `of_plain::<S>(window, until, depth)`: a read and an ancestors step on it, shaped as `of_msaa_event`.
- Plain is a fact of the node's window, `ServedBy::Plain` in `NodeWindow::process` (`crates/verbatim-model/src/peer/program.rs` 115 to 121): no program serves it, Windows' facts alone do. Every route goes through it: `Thing::from(&NodeWindow)` (`machinery/thing.rs` 64 to 70) maps it to a new `Reader::Plain`, the listener's plain slot, with no window to judge; the ask's judged window (`machinery/reducer.rs` 1881) is taken only from a window a process serves, so the shell's hang check, which maps a ghost to its hung window, never judges a plain node; the reattach finds no outpost run serving it (`machinery/focus/record.rs` 905 to 913, 1063 to 1066), so a detached plain focus asks no one; the dump answers `DumpFailed::NoProgram` for `Reader::Plain` as for `Reader::None` (`machinery/dump.rs` 237). Each by a total `match` on `ServedBy` or `Reader`. Its reference carries its window as any node's does.
- The listener's plain slot: one slot opened by `crew.open()` at the listener's start, beside the per-application `check` and `reading` slots (`crates/verbatim-listener-logic-rewrite/src/lib.rs` 572 to 575), tied to no application and never closed. `start` (392 to 402) gives it a batch whose subjects are `Subject::Plain` or nodes it keeps, where today a batch naming no id is answered unreachable (`ids.slot`, `crates/verbatim-reader-rules-rewrite/src/ids.rs` 226 to 229). Its worker's arena keeps the plain nodes as `Held::Plain(NodeWindow)`, recorded in the root's ids as kept by that slot. So no application's worker ever runs a plain read, and the plain worker makes no call that can block.
- The reader rules: `Held::Plain` and `Reached::Plain`, kept with no check that the window still stands, since NVDA reads a dead handle as a live one. One platform call, `plain(window) -> PlainRead`, `enum PlainRead { Found(PlainFacts), Gone }`, `PlainFacts { text: String, visible: bool, disabled: bool }`, from `IsWindow`, `InternalGetWindowText` and the window's style, none sending the window a message (NVDA's `getWindowText`, `winUser.py` 652 to 655, and `_get_states`, `NVDAObjects/window/__init__.py` 299 to 306). `Gone` at a `Subject::Plain`, before any read, is the step's not-there; `Gone` at a kept plain node is NVDA's answer for a dead handle, no name and the state invisible, its text empty and its style 0.
- Its properties, one exhaustive `match` on `PropertyId` with no catch-all: the name from the text, none when empty; the role window (193 to 194); the states invisible and unavailable from the style; the window, its class and its facts as `WindowSet` reads them, but no provider probe (`WindowRead::Provider` has no value on it, so no `WM_GETOBJECT` is sent); every other property no value. Identity: none, since nothing on the paths built compares a plain object: each caller queues it with no repeat test (`core.py` 433, `IAccessibleHandler/__init__.py` 812, and `processFocusNVDAEvent` tests only an `IAccessible`, 773), and NVDA's `__eq__` makes it equal to no object of another class (`NVDAObjects/__init__.py` 397 to 403). Navigation's design adds the window identity when a rule first compares two plain windows.
- Its steps, each answered as the old plain reader answered it (`crates/verbatim-core/src/focus/plain.rs` 300 to 371) but for the ancestors:
  - `Read` and `Test`: from those properties.
  - `Ancestors`: by `GetAncestor(GA_PARENT)` alone, as `Window._get_parent` (287 to 293), with no probe: none or the desktop gives no ancestors and `WalkEnd::Top`; another window `WalkEnd::PlainFrom(it)`, which section 6.4 already judges by handles.
  - `Related`: none, and `Descendants`: none, complete; the approved difference of `docs/parity/focus-events.md`, "Reads of the focus NVDA makes itself" (Dickson, 2026-11-19).
  - `IsOneOf`: its own place among the ids named, none otherwise.
  - `TakeFocus`, `Activate`, `Visible`, `Move`, `FindText` and `ReadColours`: refused, `StepRefusal::Unsupported`; NVDA's `doAction` raises on a plain window (`NVDAObjects/__init__.py` 612 to 616).
  - `Caret`, `ReadText`, `ReadRange`, `CompareSelection`, `Select`, `Locate`, `MoveBySentence` and `ComparePoints`: refused, `NoText`.
  - A follow of it registers nothing; its watch's ticket ends with the commit, as any.
- Core: `object_with_focus`'s `Desktop` and `Ghost` arms ask `Thing::plain()` `of_plain` for the window found, and the object joins as `QueuedFocus::Object { identity: None, root: RootWindow::Known(window), role, caret: CaretTarget::Takes }`, its role taken from the read as the program arm takes it. It returns `enum Served { Api(Backend), Plain }` in place of the `Backend`, so the fake focus tests an MSAA object alone, by a total `match`. `NoObject::Plain` is removed; `Hung` stays ADR 0003's ruled silence. The test-only `thing::Desktop` is replaced by `Thing::plain()`.
- The foreground steps (section 6.4, steps 2 and 5) read the window in front by the same shell work, `Shell::focus_window(Relation)`, `enum Relation { Focus, Foreground }`, NVDA's relation argument of `kwargsFromSuper` (165 to 181): `Foreground` does not take the thread's focus window. Its `Desktop`, `Ghost` and `Hung` answers are read plain, as `objectInForeground` makes the same plain objects (84 to 98); a `Program` answer takes steps 3 and 4. So a ghost in front never sends the desktop window manager's outpost a read the hang check would refuse with the not-responding sound. This replaces `Shell::foreground_window` for the steps.
- The desktop's name: the `Desktop` behaviour, chosen from the window class `#32769` (`features/behaviours.rs` 267's marker), names it "Desktop", NVDA's string (412 to 413).

The hung window behind a ghost. ADR 0003 ("A frozen window", Dickson, 2026-11-19) has the read that finds a ghost watch the hung window, so its focus is read when it answers. NVDA keeps no watch: `_setInitialFocus` (`core.py` 422 to 435), `_handleUserDesktop` (`IAccessibleHandler/__init__.py` 809 to 813) and `_fakeFocus` (992 to 1003) queue the object and keep nothing of the window behind it, and the capture of the switcher's end over a ghost has NVDA say nothing when the application answers (`docs/parity/focus-events.md` 59, Capture 3, case 4). The rewrite has no recovery set yet (design.md 341, 377, 520 plan it). This build builds no watch, NVDA's behaviour (Dickson, 2026-12-10), to be revisited with the planned recovery set if needed. The build rewrites that pending parity entry: the switcher's end over a ghost takes the fake focus's plain read with no sound, and what it says is checked against Capture 3, case 4.

The old plain reader, inventoried: its `Ghost`, `Destroyed` and `Desktop` kinds become the live read; its `decide` rows for the menu check, the start and the return become `object_with_focus`'s plain arms, and the switcher's check the fake focus path; its re-take, recovery and afresh rows are not plain reads and are untouched; its watch (`stood_for`, 455 to 473) is the question above. Its test `the_listener_ending_under_the_plain_window_retakes_nothing` (`crates/verbatim-core/src/focus/plain_tests.rs` 899 to 909) is re-expressed: the listener ending under a plain focus detaches it, and no reader's start re-takes it, since its window is `ServedBy::Plain`.

What users hear:

| Sequence | NVDA | Verbatim |
|---|---|---|
| Start with no window in front | "Desktop window" | "Desktop window", then Core says ready |
| Start, return from the secure desktop, or a menu end with nothing focused, a ghost in front | "hungwin (Not Responding)  window", no sound (`docs/parity/focus-events.md`, "Reads of the focus NVDA makes itself") | the same, no sound |
| Return from the secure desktop with no window in front | "Secure Desktop", then "Desktop window" | the same |
| The hung application answers again after its ghost was spoken | nothing, unless its own events speak (Capture 3, case 4) | the same (Dickson, 2026-12-10) |
| A command on a focused ghost after its window is destroyed | "window invisible" (Dickson, 2026-11-19) | the same, from the dead handle's read; no command reads it in this build |

The six tables, kept short:

| Types | |
|---|---|
| `Subject::Plain` | names a window only |
| `ServedBy::Plain` | plain is a fact of the node's window, so every route (`Thing`, the judged window, the reattach, the dump) matches it; no `None` stands for it. It is also the one mark of the desktop window: `NodeWindow` has no `desktop` flag, the reader rules' place of a window decides the desktop as plain, and a walk stops at a plain window above, so a window a program serves cannot be marked the desktop (Dickson, 2026-12-10) |
| `Reader::Plain` | asks the listener's plain slot, never a program's outpost |
| `Held::Plain`, `Reached::Plain` | a plain node holds no element, so no step can call an application through it |
| `PlainRead` | gone is a variant, mapped at the call to not-there or NVDA's dead-handle answer; `PlainFacts` holds no raw style |
| `Served` | the fake focus's test is a total `match`; no `Backend` stands for "plain" |

| States | none added; `NoObject::Plain` removed |
|---|---|
| Order | the plain read is one ask of the running job, as any read; the startup job, the desktop return's due and the fake focus keep their places; the plain slot runs its jobs in order |
| Threads | the listener's plain slot's worker, one thread opened at the listener's start, runs every plain batch; no application's worker runs one, so a hung application cannot hold it |
| Lifetimes | a plain node lives in the plain slot worker's arena while Core's held view names it, is released by that slot's release job when the view leaves it out, and ends with the listener's generation; the focus is then `Detached`, and nothing re-takes it |
| Failures | the listener ended or ending: `ReaderEnded`, the job's `GaveUp`, nothing said, readiness waits for the first focus tell, as section 6.9's failed read; the window gone before the read: not there, the job ends with nothing said; gone after: NVDA's dead-handle answer |
| Test tools | the rig's scripted reader answers plain reads only from its window tree, and the world's windows gain their text and style, read from the window's record, so no plain read can name a window the tree lacks |

| Mechanisms added to save calls, round trips, wake-ups or time | none |
|---|---|

Facts: a plain window's text and style are Windows', read live at each read by the listener's plain slot, kept by no one; whether a node is plain is its window's `ServedBy`, written once by the reader that read it; its line entry is the focus record's, as any. Decisions outside Core: none; Core decides from its shell's read that the object is plain and when to read it, and the listener answers.

Tests (rig): no window in front at start, "Desktop window" committed by a plain read and Core ready, shown failing with the arm reverted to `NoObject::Plain`; a ghost in front at the start, the desktop return and the fake focus, its text and "window" said with no sound, the ghost's own program not asked, shown failing with the judged window taken from a plain window; the foreground steps with a ghost in front read it plain, shown failing with `Shell::foreground_window` restored; the fake focus on a plain object runs no MSAA test; the listener ending under a plain focus re-takes nothing, and an outpost starting later re-takes nothing, shown failing with the reattach matching the window's handle; the dump of a plain focus answers no program. Listener logic (unit): a plain batch goes to the plain slot while an application's worker is stuck, shown failing with it given to that worker. Reader rules (unit): each property of a plain node, no probe made, a gone window before and after the first read, the ancestors step's two ends, each step's answer, each shown failing with its arm removed. End to end: the startup with every window minimized and nothing in front.

Size: about 250 lines (the reader rules about 125, with the property table about 40; the listener's plain slot about 15; the model about 25; Core about 75; the shell's relation about 10), against NVDA's about 40 (`getPossibleAPIClasses`' plain arms, `Window`'s name, role, states and parent, `getWindowText`; the `Desktop` overlay is counted in section 1). The old plain reader was 576. A figure to report.

## 9. Review tables

The six tables of `REVIEW.md`, with the facts and decisions tables, for the whole build. The jobs and pump design's "States added and removed" and "States, and the six tables" are their source for its records; what they hold is repeated here where a reviewer needs it in one place.

### Facts

| Fact | Owner | Writers | Readers |
|---|---|---|---|
| The last queued focus, one value with its `CaretTarget` | `Queue.last_focus`, the reducer's own | the reducer alone: a UI Automation focus's join at its arrival; a `Drained::Focus`'s join; the listener's end | only through its own methods, at the moment of deciding: `judge_arrival` (the UI Automation repeat test); the drain (the MSAA repeat, the foreground rules, the always-allowed objects, the caret redirect); the startup job; the held view (its token). No method returns the value (section 6.10) |
| The unsorted events, the limiter and the deferral count | `Queue.pump`, inside `Pump::Asked { unsorted }` | the reducer at an MSAA tell's arrival; the drain, which takes them whole or counts a deferral | the drain only |
| Whether and when a pump is due | `Pump`, `By` | the reducer: at each arrival that asks, at a round's end, at the pump | the reducer's `next_due` and its start of a round |
| The current round | `Queue.round`, `Round` | the reducer at a pump, at the pump job's end, at a `Flush` | `Queue::replace`, `Queue::next` |
| Where an entry joined | `Placed` on each `Waiting` | the reducer at the join | `Queue::next` |
| A window's acceptance facts for an MSAA event | the `Shell::Acceptance` work's answer, a value | Core's shell at the drain | the drain, once per segment |
| A window's facts for a UI Automation event | the tell, a value | the listener at delivery | `judge_arrival` once |
| The foreground object | `core.foreground` | the focus job's foreground steps, through `cx.change` | only through `Foreground::is`: `Core::expired`; later change 5 |
| The focus's generation | `Focus`, one private field | the commit and the reattach, through `Generation::bump` | `Focus` alone, judging `is` and `still` |
| A kept value of the focus: a `FocusHandle`, `FocusNode` or `AncestorNode`, the walk's held line, the watch pump's mark, the reattach job's detached commit, a focus utterance's subject | `Focus`, whose record module, `machinery/focus/record.rs`, alone stamps and opens it | none after the stamp: it is a value | the record module alone: inside its transitions (`commit`, `reattach`, `keep`, `review_to`, `entry`, `mark`, `expired`), or for a job through `Cx::is` and `Cx::still`; its holder (a job, an event's `On`, `core.utterances`) only keeps it |
| The last focus accepted | removed; ADR 0003's "readers' last focus" is the last queued focus | | |
| A caret key's starting read and baseline | the caret job's future (Core); the baseline held in the outpost's arena under the job's requests | the starting read | each pass's read, by `ComparePoints` against the held baseline |
| A sleep's due and when it slept | `Waits::Sleep { due, slept_at }` on the front | `cx.sleep` | the reducer, as its timer fires; logging's "sleeping" figure from `slept_at` |
| A direct job's due | `Direct { Timed { due }, Ready }` in Core's direct table | `cx.run_ahead_after` | the reducer, as its timer fires and at each point where no job runs or a drain runs |
| A desktop return's due | `DesktopReturn` in the input desktop's record | the desktop switch job through `cx.queue_after`; a second switch back replaces it; no commit drops it | the reducer, as its timer fires |
| The window in front, at a commit | not held: read by the foreground steps through `Shell::focus_window(Relation::Foreground)` (section 8.5) | none | the foreground steps on every commit path |
| The window with the system's focus, for `object_with_focus` | not held: read by `Shell::focus_window` at the startup job's or the desktop return's turn | none | that job |
| The startup focus's job | the line, once | the reducer, at readiness short of a focus | its own turn, against `LastQueuedFocus` |
| The fake focus's due | `FocusSlot::FakeFocus` in the committed focus | the drain through `cx.queue_after` | the reducer, as its timer fires; the commit of another control drops it |
| The level put first | the announcement's record in `Features` | `object_properties_speech` | `object_properties_speech` |
| Verbatim's own process | `Core.own`, a `ProcessRun` (`machinery/reducer.rs` 406 to 407) | Core's start | the own-program rules (section 6.11), against the focus's run at its turn |
| Whether a window is Verbatim's hidden frame | removed: the tell's `hidden_frame` and `hidden_frame_owned` dropped (C3); a focus on the frame is silenced by its role and state (section 6.11) | | |
| A tell's trace | the reducer's trace, begun at the tell (`Began::Event`) | the reducer at the arrival; a drained entry joins it through `Reducer::arrive`'s `Cause` | `log_of`, each decision logged on the trace it belongs to |
| What was said of a line entry (`Reported`) | built | now also the shortcut, position and level | as built |

A grep for a second holder, checked 2026-12-10 against d020dcd6e: `last_focus`, `LastQueuedFocus` and `lastQueued` appear in the rewrite only in the state plan, `focus.rs`' markers and two test names of `tests/focus.rs` (367, 987); `foreground` in `crates/verbatim-core-rewrite/src` appears as tell kinds, markers, and `ShellWork::ForegroundWindow` (`machinery/work.rs` 29, 234), which keeps nothing; the listener's foreground hold (verbatim-listener-logic-rewrite's foreground.rs (removed)) is removed by step 4, so after the build nothing outside `Unsorted` holds a deferral; the caret key's wait, held today by Core's `Waits::CaretWatch` and the outpost's `Request::Waiting` or `Looking`, is held after the build by the caret job alone.

### Decisions outside the running job

| Decision | Made by | Facts it depends on | Seen in order? |
|---|---|---|---|
| Acceptance, the UI Automation repeat, keyboard focus, native: drop or queue a UI Automation focus | the reducer at the arrival | the tell's facts; the last queued focus; the background setting | yes: every write of the last queued focus is the reducer's, at earlier steps in its input order |
| An MSAA tell into the unsorted events | the reducer at the arrival | the tell; the last queued focus | yes, as above |
| When a pump is due and when a round starts | the reducer | `Pump`, `By`, whether a job runs or is paused | yes: its own records |
| `Requested`: whether rule 2 accepts an event an app module asked for | the reducer at the arrival or the drain, through `should_accept` | the requests of the loaded app modules, keyed by `Named`, process and class | yes: none is written in this build, and a later request is written by the reducer at an app module's load, in input order |
| The window in front, for the foreground steps | the running commit's job | `Shell::focus_window(Relation::Foreground)`'s live answer | yes: read in the job's turn, as NVDA's `doPreGainFocus` reads it |
| The listener's callback drops and its `kept` and `keyboard_focus` reads | the listener | the event and the element, live | yes: its own calls at delivery, as NVDA's callback and UI Automation thread make them |

The drain's choice, the caret job's passes and the foreground steps are made inside the running job (the pump job or the job that drains), from reads made in that job's turn, so they are not in this table. Every judgement of a kept fact (section 6.10) is likewise made in the running job's turn or the reducer's step, by the fact's owner, from its value at that moment.

### Mechanisms added to save calls, round trips, wake-ups or time

None. The 10 ms delayed pump is NVDA's, kept by Dickson's ruling. The foreground read at a commit of difference level at most 1 is NVDA's live read. The caret job's per-pass round trip is a cost Dickson accepted for exactness, with the later sleep a tuning knob if the measurement exceeds his bound.

### States

| Type | Invalid values it can hold | Why a type cannot remove them |
|---|---|---|
| `LastQueuedFocus::Element` | a token of a listener generation that ended | removed by the reducer's handling of the end, in the same step; tested |
| `Unsorted::Heard { of }` | events of a listener generation that ended | dropped at that generation's end, in the same step; tested |
| `Pump` | `Idle` with events unsorted | no constructor: entering events always sets `Asked` |
| `DeferTries` | a count above 2 | a type of three values |
| `RootWindow::Known` | a handle reused by another window after the first closed | handles are Windows' values; NVDA's `IsChild` has the same exposure |
| `ForegroundObject::Object` | an identity of a control that has gone | it is a value judged by `is`, as NVDA's object outlives its window |
| `Position` | an index above its total | it is the read's value; `properties_speech` speaks only within bounds, as NVDA does |
| `WindowFacts` | none of the old: no relation without its window, no class `""` | |
| `WalkEnd::ParentFailed { why, from }` | none: a walk whose parent read failed carries why, the line read below it and its continuation window | it is `Walked`'s end; the difference level is judged from `from` (section 6.4, step 1) |
| `Arrival::Broken` | none: a tell the reducer cannot judge, its `Defect` named | logged on the tell's trace and dropped |
| `Waits::CaretPass` | none beyond `Waits::Answer`'s | |
| `Waits::Sleep { due, slept_at }` | none: its ticket is its end, and `slept_at` is the sleep's start |
| `AsOf<Focus, T>` | a value of a commit no longer held | that is what it is for: it cannot be opened or compared but by the focus's record module, which judges it by `is` or `still` |
| `Generation<Focus>` | none: only the focus's seal makes or bumps one. A 64-bit count is not exhausted within a run (at one commit a microsecond, in about 580,000 years); `bump` adds with `checked_add` in place of today's `saturating_add` (`focus.rs` 764), since a saturated count would make a stale value `still` | | |

### Order

| Rule | Kept by |
|---|---|
| The last queued focus is written as a focus joins, never before its judgements | `judge_arrival` returns it only in `Arrival::Focus`; the drain hands it only in `Drained::Focus`; the reducer writes what it is handed, at the join |
| A UI Automation focus's arrival is judged before any later MSAA tell is drained | the reducer's input order; the drain judges each candidate through `LastQueuedFocus`'s methods at that candidate's turn |
| The drain judges the deferral before it takes anything | `Drain::Only`'s first step ([jobs and pump](jobs-and-pump.md), "The design: the drain as a wait of the running job") |
| A drain's candidates are tried newest first; an event after a run is judged after the run's calls | the drain's loop over segments, one `Shell::Acceptance` work per segment |
| What the drain queues joins the back, but a desktop switch, which joins the front and begins no round | `Reducer::arrive` with `Placed` |
| A caret pass: command, drain, switch or focus, events within 60 ms, read, elapsed, sleep from the fourth pass | the caret job's one loop |
| The stale-speech judge sees the foreground before the steps write it | the steps run after `Core::commit` returns, in `commit_and_run`'s sequence |
| The foreground cut comes after the stale drop and before the `FocusEntered` lists | the same sequence |
| A kept fact is judged at the moment of deciding, never before a wait that precedes the decision | `AsOf` has no accessor outside its owner's record module, and a job's one way is `Cx::is` or `Cx::still`; the last queued focus and the foreground object return no value; an answer kept across a wait is caught by the world-change check, and the holes it does not cover are listed with what catches each (section 6.10, "What the types cannot stop") |
| The startup focus's job reads `LastQueuedFocus` at its turn, after any focus that joined before it | the line's order |
| Entered ancestors are spoken after the foreground steps and before the focus | the existing `commit_and_run` sequence (`focus.rs` 2111 to 2121) |

### Threads

All new state is Core's reducer thread's. The pump job, the drain and the caret job run on it as jobs. Core's shell answers the `Shell::Acceptance` work, the window-in-front read of the foreground steps (`Shell::focus_window(Relation::Foreground)` from the focus speech build, `Shell::foreground_window` until then) and the startup job's and the desktop return's `Shell::focus_window` inline on Core's thread, `verbatim-core`, as the reducer emits each, as it answers its check's hang and in-use reads (`crates/verbatim-core-shell/src/windows.rs`), the job waiting on its ticket through `cx.blocking` (Dickson, 2026-12-10). Each calls Windows only on window handles and sends no application a message, so none can wait on an application. The high-resolution timer is one handle in Core's shell's wait, set from the reducer's timer effect. The listener loses its hold's timer. The outpost loses its watch's timers; its worker makes each pass's read as an ordinary request. No lock and no COM object is added.

### Lifetimes

| Resource | Owner | Until |
|---|---|---|
| The listener's element for the last queued focus's token | the held view, from `LastQueuedFocus` | the next focus join, or the listener's end |
| A pump's timer ticket | `By::At` | the pump, or Core's end |
| A sleep's timer ticket | `Waits::Sleep` | its firing, or the job's end |
| A direct job's ticket | `Direct::Timed` | its firing, or the table owner's end |
| The fake focus's ticket | `FocusSlot::FakeFocus` | its firing, or the commit of another control |
| The desktop return's ticket | `DesktopReturn::Due` | its job, a second switch back, or Core's end |
| A caret key's baseline in the outpost | the outpost's arena, under the caret job's requests | the job's end, a cancel, or the outpost's generation's end |
| A kept focus value's node reference (`FocusHandle`, `FocusNode`) | its holder: a job, an event's `On` | the holder's end. After its outpost's generation ends, an ask about it is answered `ReaderEnded`, and `still` and `is` judge it as any kept value |
| A focus utterance's subject, `AsOf<Focus, Announced>` | `core.utterances` | the utterance's end, its drop as stale at a commit, or its drop at the Say when already stale |
| A review range, `Review::Text`'s `HeldRange`, whose ends are anchors the reader holds under the reach's node (`machinery/text.rs` 1 to 4; `machinery/focus.rs` 166 to 181) | the committed focus's `Reach::Watched` | the commit that wrote it: `Cx::review_to` writes it only while `still`, so a range is never put on another commit's node; it goes with that commit's reach |
| A late result's ticket put by `keep_for` | the committed focus's `late` | `Focus::keep` takes it only while `still` and `Live`, as today; otherwise the result is cancelled and logged |

### Failures

| Failure | Becomes |
|---|---|
| The listener's read of a UI Automation event's window facts: none, gone or failed | `Ok(None)`, `Err(Gone)` and `Err(Failed(_))` accepted as having no window, as NVDA's failed nearest-window walk (section 6.1) |
| The listener's window read is a defect | `Err(Defect)`: the listener logs its defect; Core logs the tell's fate, `Dropped(ReaderBroke)`, on the tell's trace, and makes no entry |
| A tell's check is a defect | `Err(Defect)` in `Checked`: the reader logged its defect where it broke its rule; Core takes no repeat from it, and the check's outcome is on the tell's trace through `Began::Event`'s `check` (section 6.2) |
| The walk's parent read failed | `WalkEnd::ParentFailed`: the line read below it is committed, and the walk is judged from its continuation window as NVDA's chain goes on by the window's parent: none or the desktop gives level 1 and the foreground steps; a window below it, the top-level comparison (section 6.4, step 1) |
| The walk read no line | by its `StepFailed` arm (section 6.4, step 1): `NotThere` or a failed call committed with no ancestors at level 1, the foreground steps run, as NVDA's walk goes on to the desktop; past due ended with nothing committed; a reader's broken rule ended logged |
| A read of the shortcut, position, set size, level, `IsContent` or `WindowStyle` failed | absent, through `or_empty()` |
| `Shell::Acceptance` finds a window gone | its events `Dropped(WindowGone)` |
| `Shell::Acceptance` not started by its `not_after` | the batch's unjudged events `Dropped(Unread)` |
| `Shell::Acceptance` fails on a window that exists | `Defect`, the batch dropped |
| A drain candidate's ask fails | that candidate's false; the next older is tried |
| The drain's due passes | the later candidates `Refused(Due)` |
| `GetClassName` failed | `Class::Unnamed` |
| No foreground window, or no active window | `None` |
| The `kept` check has no answer | `Err(Gone)` or `Err(Failed(_))`: no repeat |
| No window in front, or the foreground read failed | NVDA's fallback, the line's entry below the desktop |
| A caret pass `NotThere` or `Left` | the loop goes on; at the bound the helper's read, which says nothing if it fails |
| A caret pass refused as hung, or the chain's deadline | the wait ends, nothing said |
| A caret pass's outpost ends | the wait ends, nothing said, `GaveUp(ReaderEnded)` |
| A command during a caret pass's ask | the ask answered once `Withdrawn`; the key silent |
| The desktop return or the startup read finds no window, or a ghost, in front | ADR 0003's plain desktop or plain window, read plain by the listener (section 8.5) |
| The desktop return's focus read failed | the job's `GaveUp`, with nothing said |

### Test tools

- Core's rig can arrive any tell with any `Checked`, or facts Windows cannot produce together. Tests build tells only through the rig's read builders from the shapes a capture or an API matrix case shows, and the facts builder derives relations from one window tree, so it cannot state an impossible pair.
- The rig's clock is scripted: a sleep's due, a pump's 10 ms and a caret pass's elapsed time advance only by the test's inputs, so the pass order and the timing tests are exact. A clock that let a timer fire before its due would be a defect in the rig; the step 1 tests check that one does not.
- `Shell::Acceptance` answers in the rig come from a window tree built once per test, so a window cannot be both gone and in front.
- The `is` and `still` tests commit the same object again, and move away and back, only through the shapes of focus tells a capture shows; a commit inside a handler's or a caret job's wait is made by a focus tell the rig arrives while the job waits, as the listener's tells arrive in a live run.
- Rig tests whose sequences are taken from NVDA's source are each checked against a capture made with `verbatim-event-record` (section 8.3); one no capture shows is listed in the build's report as waiting for its capture.

### Lifecycle states added and removed

Added: those of [jobs and pump](jobs-and-pump.md), "States added and removed" and 6.11.2 (`Pump`, `By`, `Unsorted`, `Defer`, `Round`'s `Pumping`, `Placed`, `CaretTarget`, `FocusSlot::FakeFocus`, the pump job, `Waits::Sleep`, `Direct { Timed, Ready }`, `Waits::CaretPass` in place of `Waits::CaretWatch`), and this design's own: `LastQueuedFocus`, 3 variants, NVDA's record; `ForegroundObject`, 2; `DesktopReturn`, 2; the focus job's `Initial` arm, the startup read; `Playback` in the replay, 2. `AsOf` and `Generation` add no lifecycle state: they are values, and `Generation<Focus>` replaces the commit number each of `Live` and `Detached` held with one field of `Focus`.

Removed: `drops`; `repeats`; `LastAccepted`, 3 variants; the planned `Told`, `FocusFrom` and `drop_entry`, never built; the approved plan's caps, menu slot and mouse rule (C4); the planned `Told`'s `role` and `since`; `Queue::round` as a bare id; the outpost's `Request::Waiting` and `Request::Looking` with `Watch` and its two timers; `AbortedBy`; `Waited`; the listener's `Pending { Clear, Holding }` and its timer.

Waiting states: three added (the pump's request, `Waits::Sleep`, a direct job's `Timed`), three removed (the outpost's `Waiting` and `Looking`, the listener's `Holding`). Timers: the pump's, the sleep's and one per direct job added, beside the desktop return's and the fake focus's, which NVDA has; three removed. Lifecycles held in two places: two removed (the caret key's wait in Core and the outpost; the foreground held by the listener for a fact Core judges), none added. Facts judged outside their owner: two ended by `AsOf` (a line entry's identity copied into the utterance record, now a kept value only the focus opens; the focus job's own comparison of two commit numbers), none added.

## 10. Decisions for Dickson

### Dickson's rulings, and how the design keeps them

| Ruling | Holds? | How |
|---|---|---|
| D1 (2026-12-09): an MSAA focus's call-based judgements stay at its job's turn | Changed, approved (Dickson, 2026-12-09) | The drain makes them, as NVDA's pump does, before the chosen focus is queued, so a refused newer focus falls back to the older and a caret wait goes on through a re-fired focus |
| `AsOf` (Dickson, 2026-12-10): a kept fact is handed out only as `AsOf<Owner, T>` and judged only by its owner | Holds | Section 6.10: the focus is the first owner, with `is` and `still`; the last queued focus and the foreground object return no value; the navigator and an application's run become owners with their first keeping readers |
| D3: an MSAA item that raises its focus twice is said twice | Holds | The drain's repeat test is NVDA's `isDuplicateIAccessibleEvent` against the last queued focus, which never holds when that focus has a child id above 0 (`NVDAObjects/IAccessible/__init__.py` 863 to 872), so an item raising its focus twice is said twice exactly where NVDA says it twice, and the old identity check stays withdrawn |
| The presentable ancestors ported here | Holds | Section 6.7 runs in the commit, which the jobs and pump design does not touch |
| A focus and a foreground arriving together, taken as NVDA takes them | Holds | The drain takes them as `pumpAll` does (section 6.8's table) |
| The listener carries the window in front's class and serving process on the focus tell, provided no call can hang | Holds, narrowed | Kept for a UI Automation focus's acceptance and foreground steps and for a tell's routing; an MSAA event's acceptance reads its window facts at the drain through `Shell::Acceptance`, the same calls to Windows only, made in Core's shell. The listener's foreground hold goes (step 4), so the listener no longer judges a foreground's timing |
| A desktop switch ends a caret watch and no other wait (2026-12-03) | Holds, upheld 2026-12-09 | A switch drained in a caret pass ends the wait and says no unit; it ends no other wait |

### The jobs and pump design's decisions, all approved (Dickson, 2026-12-09)

None is open. Approved: the unsorted events and the pump job, with the pump job and a desktop switch at the front of the line; the drain as a wait, replacing `run_pending`; the caret wait run from Core, with ADR 0003's reversal on Core polling the caret; D1's change, an MSAA focus's checks moved into the drain; ADR 0003's flood-limiter amendment; the #3831 move from the listener into the drain; the desktop switch at the front. No new kind of step is needed: the review found the caret redirect's IAccessible2 test fits as a property read. The two approved caret differences end because Verbatim matches NVDA, which needs no decision; he may keep either.

### Ruled on the jobs and pump design (2026-12-09)

The timed wait and both delayed calls with their form; `cx.run_ahead_after` built now; the names `cx.queue_after` and `cx.run_ahead_after`; the per-pass round trip at about 1 to 2 ms; a command cancelling a caret pass's ask; the desktop switch's silent end of a caret wait; the selection and neighbouring-character evidence kept; the order of builds, the guardian, then a failed call saying why, then logging and latency, then the recording's writers and the recording process, then live focus, with live focus now built before the recording's writers as section 2 says; the porting guide's update. Each is recorded where it applies above.

### The roadmap item's scope in this build (Dickson, 2026-12-10)

The item names five owners: the committed focus and its line, the foreground, the last queued focus, the navigator once built, and an application's run. Only the focus gets a `Generation` and `AsOf` now. The last queued focus and the foreground object meet the rule by handing out no value at all: every reader judges through the record's methods at the moment of deciding, so none can keep one (section 6.10). The navigator and an application's run gain their `Generation` if a reader needs one later: the navigator is not built, and no code keeps an application's record across a wait. The bug is unwritable for all five in this build: for the focus by the type, for the two records by having no value to keep, and for the other two by having no reader.

### Proposed for Dickson: `Frame::Event`'s producer

The rewrite sends no `Frame::Event`, and six of the old app's scenario files and one measurement read it (section 12). Proposal: Core's shell sends one per event a tell carries to Core, from the reducer's arrival, to the control plane's event subscribers, as the old app does; it is a control-protocol frame, his under "Who decides" item 1, so it is proposed here and added to no roadmap. Until he decides, those scenarios run on the old app, and nothing in these builds needs it.

### The listener reads the desktop window and a ghost (Dickson, 2026-12-10)

Section 8.5 reads the desktop window and a ghost as plain nodes made by the focus listener, in a slot of its own whose one worker thread runs only plain reads; Core decides when one is read. It holds no copy of facts Windows owns, adds no peer, no lifecycle and no way for Core to make references, no hung application's worker can hold it, and it is the one mechanism by which every object NVDA makes is a reader's node. ADR 0003 ("A frozen window") and `docs/design/rewrite/design.md`'s `Core` records state it.

### No watch of the hung window behind a ghost (Dickson, 2026-12-10)

As NVDA, the read that finds a ghost in front keeps no watch of the hung window behind it, so the application's answering again says nothing unless its own events speak (section 8.5, "The hung window behind a ghost"). It may be revisited with the planned recovery set (`docs/design/rewrite/design.md` 341, 377, 520) if needed.

### Decisions taken here, each his to reverse

- `PropertyId::WindowStyle` added to the request list for the top-level client rule (Claude, 2026-12-09). The request list is shared with the extension surface; it is one property, not a kind of request.
- MSAA replacement through `Kind::replaces`, `FocusFrom`, `Told` and `Queue::drop_entry` not built (Claude, 2026-12-09).
- The three builds, their step order and the measurements' timing (section 8).
- The trait named `FactOwner` and the focus node's kind `Located`, since `links::Owner` and `event::Found` exist (Claude, 2026-12-10).
- `Dropped(ReaderBroke)`, the logged fate of a tell whose window read broke the reader's rule (Claude, 2026-12-10).
- A walk that read no line, or ended early, judged from its continuation window as NVDA's chain goes on by the window's parent; one that read no line is committed with no ancestors at level 1 when the read found nothing or a call failed, ending the three markers (section 6.4; Claude, 2026-12-10).
- Verbatim's own program judged by Core's own process run rather than the process name, since the rewrite's executable name differs from the old app's (section 6.11; Claude, 2026-12-10).
- `AsOf`'s form (Claude, 2026-12-10): each owner's fields and `Seal` in a record module holding no job (`machinery/focus/record.rs`, `machinery/queue/last_focus.rs`, `machinery/foreground.rs`; the drain in `machinery/drain.rs`); the `Seal` gating `stamp`, `open`, `first`, `bump` and the owner's `still`; `JudgesIs` and `JudgesStill` apart, each implemented only where it means something, called only with `cx.rs`'s `Judging`; the sealing check's rules for what privacy cannot keep; `Debug` and `Clone` the only derives, the `Debug` printing no generation or identity; `Send` when `T` is, unlike Core's records; `bump`'s overflow an `expect`.
- `Cx::is` and `Cx::still` returning a `bool` recorded as a read, the one way, over a non-async `cx.when_is(&kept, |cx| ..)`, whose captured result would escape it as a `bool` does (Claude, 2026-12-10).
- The focus record's plain getters narrowed as section 6.10's table decides: `control_report` for the reducer alone, `window()` to the machinery, `review()` to the rig; `composed()`, `node()`, `committed_window()` and `app_names()` kept (Claude, 2026-12-10).
- `presented_at`, `behaviours_at` and `reported` read through `cx.read_for`, recorded, in place of `cx.with` (Claude, 2026-12-10).
- Say-all's `KeptNode` and the settings' hold not converted, each with its reason in section 6.10 (Claude, 2026-12-10).
- `is` answered from the owner's identity, with the generation only as its first test, since generations cannot tell the same object committed again from another; a kept value with no identity is `is` only while `still` (Claude, 2026-12-10).
- The focus's generation bumped by a commit and a reattach and not by a detach, as today's commit numbers are (Claude, 2026-12-10).
- Speech at the Say always marked with its subject and dropped there when already stale, in place of `Focus::subject`'s plain speech once the commit moved, matching NVDA's `FocusLossCancellableSpeechCommand` (Claude, 2026-12-10). `Cx::review_to` stays `still`, which gives NVDA's result since every commit starts the review position unset and a range is anchored to one commit's node.
- The links' `Generation` renamed `GenerationRecord`, and the speech module's `Subject` renamed `Announced` (Claude, 2026-12-10).
- `Subject::Plain` as a subject of the existing `Steps` request, not a new kind of request; plain as `ServedBy::Plain` on the node's window, with `Reader::Plain`; a plain node with no identity until a rule compares two plain windows; `Relation` on the shell's focus window read, replacing `Shell::foreground_window` for the foreground steps (section 8.5; Claude, 2026-12-10).
- The jobs and pump design's own list of Claude's decisions (its "Decisions", last paragraph).
- The focus speech build (Claude, 2026-12-10): `PropertyId::SystemMenu` a typed property; the desktop window named by a `Desktop` behaviour chosen from the class `#32769`; the foreground steps' read of the window in front a `ReadStep::<()>` with its node, in place of a new property set; a failed read of it logged as `Decision::NoForeground` at debug, as NVDA's `debugWarning`; the foreground event's inline `cancelSpeech`, with no extension hook run for it; Verbatim's own program's two rules as `entry!(program: ..)` entries, which a handed-on event skips, and `Core.own` held by Core; the reader-supplied property sets' `into_fields`; a watch of a node the listener keeps sent nowhere, its ticket ending with its holder; a plain node's text steps refused `Unsupported`; the control protocol showing a plain window's server as unreadable until Dickson rules on the protocol.

## 11. Differences from NVDA

| Case | NVDA says | Verbatim says | Status |
|---|---|---|---|
| A WinForms `ComboLBox` selection while the focus has left the combo box but not its program | accepted | refused | pending |
| Two switches back to the user's desktop within 200 ms | the focus twice, one per `callLater` | the focus once, the second due replacing the first | approved (Dickson, 2026-12-10) |
| The switch away to a secure desktop | "Secure Desktop" at priority `NOW` | "Secure Desktop" at normal priority, after the cut, until speech has priorities | approved (Dickson, 2026-12-10) |
| Return from a UAC prompt's secure desktop while NVDA's focus is the sleeping consent window | the focus read once the desktop returns, as `_handleUserDesktop` | the same read, but a focus on the consent process is not slept on, since `Sleeping` is not built | approved until `Sleeping` is built in the product phase (Dickson, 2026-12-09) |
| A desktop switch drained during a caret key's wait | "Secure Desktop", then the key's unit at the bound | "Secure Desktop" only | ruled (Dickson, 2026-12-03, upheld 2026-12-09) |
| A command typed while a caret pass's read hangs | nothing for the key, after the call returns or the watchdog cancels it (0.5 s with the foreground frozen, else 10 s) | nothing for the key, at once | approved (Dickson, 2026-12-09); timing only |
| A caret key that changes only the selection or the characters beside the caret, with no caret event | its unit at the bound | its unit at the change | approved (Dickson, 2026-12-09); `docs/parity/text.md` 33's "Pending" becomes approved at the build |
| Delete, alone or with Control, deleting one of a run of the same character, such as a password field's mask | the unit at the bound | the unit at the change, by the caret's line changing | approved 2026-10-26 |
| Which pump or pass an event falls into | by when NVDA's thread takes its message | by when the tell reaches Core | the process split ([jobs and pump](jobs-and-pump.md), "What still differs from NVDA"); not a row of the ledger |
| `flushQueue`'s one more item | as NVDA | one more item | approved (design.md 419) |
| A hung application | the watchdog cancels every call | one chain's requests end at their due; a left window's at half a second | ruled (ADR 0003, "A frozen window") |
| An entered dialog or group box | its name, role and dialog text or label text as its description | its name, role and own description | pending the product phase's `Dialog` item; the old Core's dialog text is kept as that item's cases |
| An MSAA object of the pane role at a window's client place, in a window with a system menu, entered | nothing (a pane, layout) | its name, taken for the top-level client | pending; the role map merges client and pane |
| A static text entered as an ancestor whose name is blank but whose text is not | the static text | nothing | pending; no capture shows a static text holding the focus |
| An empty field's placeholder | the placeholder | nothing | pending (existing row) |
| An MSAA list or tree item's place and level (`docs/parity/focus-announcement.md`, "The place and level of an MSAA item") | "Recycle Bin 1 of 5"; "level 2" first in a Win32 tree view whose level changed | "Recycle Bin"; no level | pending; ported in the next small build |
| A keyboard shortcut (`docs/parity/focus-announcement.md`, "Keyboard shortcuts") | each key spelled, a single character as a character | the shortcut's text whole | pending |
| A selected, selectable item whose container holds only it selected (`docs/parity/focus-announcement.md`, "A single selected item on a focus") | no "selected" | "selected", unless its role's rule leaves it out | pending |

Matched by the drain, where a per-feature rule would differ: the busy MSAA-then-UI-Automation order; an MSAA focus, another event, then a focus; the 10 ms grouping after a foreground; two MSAA focuses during the narrow pump; a foreground not yet in front (#3831); the caret redirect's exclusions; the unit after a focus-ended caret wait.

Returns to NVDA's speech, where the old Core differed:

| Case | NVDA and now Verbatim | The old Core |
|---|---|---|
| A nameless whole-window focus | its role, for example "window" | nothing; the old behaviour has no parity row, and is listed as removed |
| An MSAA item raising its focus twice with no key between | the item twice | once; its approval withdrawn (Dickson, 2026-12-09, D3) |
| A focus and a foreground in one cycle | only the newer | each, in arrival order |
| A window or container entered on the way to the focus | its name and role when presentable | the old title and entered-container rules |
| A File Explorer folder window opening (`docs/parity/focus-context.md`, approved 2026-10-12) | in 2 of 29 captures, "pane" before "Items View list", from MSAA focuses on the items view while the window is still behind, which the delayed pump lets through | never "pane": an MSAA focus was judged at its job's turn, with the window behind. The drain judges it as NVDA's pump does, so the pane returns where NVDA says it, and the approval ends |
| Top-level windows in the ancestry (approved 2026-10-30) | the foreground object, the window's client, when the focus line changes just below the desktop, with or without a system menu | a top-level window without a system menu entered this way not said. The foreground steps (section 6.4) say the foreground object as NVDA does, so this approved difference ends; the row's first bullet, a window above the process boundary described from Windows' state, is not about speech order and holds |
| Window announcement on switching applications (approved 2026-11-08 and 2026-10-30) | the window only at a difference level of 1 or less, with pump timing deciding; a later foreground change dropped as a repeat | the return spoken after an unrelated foreground: ends, a return to a window whose focus did not change being silent as NVDA's (Dickson, 2026-12-10). The title always said on entering a top-level window, independent of pump timing: ends, the foreground focus and the presentable ancestors now deciding as NVDA's do. Its bullets end: the Windows Forms title within one pump (now none, as NVDA); the title said with a focus reported before its foreground (now the later foreground dropped as NVDA drops it); the pending Notepad context menu bullet (now NVDA's "Untitled - Notepad" where its pump gives it) |

The parity ledger gains the rows marked pending, and loses the third bullet of "Duplicate focus suppression".

## 12. Limits

- NVDA's whole pump runs in Core, but the moment an event reaches Core is the listener's pipe's, not NVDA's message loop's ([jobs and pump](jobs-and-pump.md), "What still differs from NVDA").
- `requestEvents`, Excel's duplicate allowance, the Chromium rule and acceptance's rule 13 wait for their phases.
- Of NVDA's object properties, only those Verbatim reads are spoken.
- The text line of a focus, the sleeping focus and the lock record are other items' work.
- The web and app-module overrides of `isPresentableFocusAncestor` and `presentationType` wait for their phases, each a `TODO(port)`.
- Excel's cell-edit redirect waits for the last UI Automation focus as a Core fact; the WebView2 refocus loop is ported with a sleep and a bound ([jobs and pump](jobs-and-pump.md), "Inventory").
- The rest of NVDA's pump cycle, the Java bridge's queue, the mouse's move, braille, vision and session tracking, is ported with each phase into the pump job and the drain.
- The replay over recordings is a later build; until it lands, live runs compared by hand with NVDA's live reference are the speech evidence (section 8.3).
- The rewrite sends the control plane's event subscribers no `Frame::Event` (only `OutpostEnded`, `crates/verbatim-control/src/plane.rs` 258 to 265), which the harness's `subscribe_events` reads (`crates/verbatim-e2e/src/scenario.rs` 935 to 946). The scenarios that need it stay on the old app: `measure_focus_flood` (`scenarios/measure.rs` 515 to 517) and the scenarios of `crash_recovery.rs`, `rapid_tabbing_in_settings.rs`, `terminal.rs`, `terminal_flood.rs` and `text_box.rs`. Its producer is proposed in section 10.
- The guardian's message box when it cannot replace a running Verbatim, `replace-failed` (`crates/verbatim-guardian/src/launch.rs` 262 to 277), stays in English: the guardian reads no settings and has no `verbatim-config` dependency, as the old app's locale read before its single-instance replacement did (`crates/verbatim-app/src/main.rs` 179 to 190). It waits for the phrases item's guardian line (`docs/roadmap/skeleton.md`, "The guardian's message box text in the interface language").

## 13. The focus follow-up build

One build after the three of section 8.1, on its own branch, merged whole; its scope was agreed by Dickson on 2026-12-10. Every NVDA citation is to the pinned source under `nvda/source/`, each line read again for this section; every claim about Verbatim's code was checked with a grep against main at d42b168e9.

### 13.1 Scope

- [ ] The foreground's object queued as NVDA queues it, its ancestors read at its job's turn (section 13.2): `processForegroundWinEvent` (`IAccessibleHandler/__init__.py` 816 to 895), `processFocusNVDAEvent` (762 to 783), `shouldAllowIAccessibleFocusEvent` (`NVDAObjects/IAccessible/__init__.py` 874 to 892), `doPreGainFocus` (`eventHandler.py` 378 to 428).
- [ ] The MSAA and UI Automation reader rules (section 13.3): `IAccessible._get_parent` (`NVDAObjects/IAccessible/__init__.py` 1229 to 1261); `_get_name` (961 to 976); `_get_next`, `_get_previous`, `_get_firstChild`, `_get_lastChild` and `_get_children` (1263 to 1421) with `WindowRoot`'s siblings (2330 to 2335); `EditBase._get_states` (`NVDAObjects/window/edit.py` 1030 to 1034, chosen at `NVDAObjects/window/__init__.py` 127 to 134) through `_get_states`' merge (`IAccessible/__init__.py` 1093 to 1095); `ComboBoxWithoutValuePattern` (`NVDAObjects/UIA/__init__.py` 1377 to 1386, 2762 to 2766); `SuggestionListItem` (1423 to 1440, 2885 to 2891); `ProgressBar` (2933 to 2950); the half-pressed toggle (2075 to 2079, `controlTypes/processAndLabelStates.py` 147); UI Automation's `correctAPIForRelation` on its relations (2130 to 2134, 2156 to 2233); `TreeViewItem._get_role` and `_get_value` (`NVDAObjects/IAccessible/sysTreeView32.py` 47 to 48, 84 to 85) and `OutlineItem._get_value` (`IAccessible/__init__.py` 2437 to 2443).
- [ ] An MSAA item's place and level (section 13.4), the pending parity entry "The place and level of an MSAA item" (`docs/parity/focus-announcement.md`): `_get_positionInfo` (`IAccessible/__init__.py` 1782 to 1816), `sysListView32.ListItem._get_positionInfo` (`IAccessible/sysListView32.py` 463 to 466), `TreeViewItem._get_positionInfo` (`sysTreeView32.py` 189 to 214, with `_get_treeview_hItem` 50 to 61 and `_get_treeview_level` 63 to 64).
- [ ] A dialog's text, with its cost measured (section 13.5): `Dialog` (`NVDAObjects/behaviors.py` 89 to 201, `getDialogText` 93 to 184), chosen for MSAA at `IAccessible/__init__.py` 2847 to 2849 and 2884 and for UI Automation at `UIA/__init__.py` 1407 to 1417. The shortcut's spelling, the pending parity entry "Keyboard shortcuts": `getKeyboardShortcutsSpeech` and the functions it calls (`speech/shortcutKeys.py` 25 to 151).
- [ ] The narrower ancestor read (section 13.6): `_objectSpeech_calculateAllowedProps`' focus-entered rules (`speech/speech.py` 969 to 976).
- [ ] Verbatim's menu said as "Verbatim menu" alone, its hidden frame never shown (section 13.7): `prePopup` and `postPopup` (`gui/__init__.py` 170 to 197); `appModules/nvda.py` 198 to 207.
- [ ] The harness's dumps and waits (section 13.8).
- [ ] Core's startup tests asserting speech (section 13.9).
- [ ] The window-switch measurement (section 13.10).

Out of scope: "blank" for an empty classic edit, the text build's; IAccessible2's group position and the encoded descriptions of Qt and two app modules, each a `TODO(port)` (section 13.4); the group box's description (`IAccessible/__init__.py` 2389 to 2398), still the `TODO(port)` in `features/announcement/presentation.rs`; the list view's columns in an item's name (`sysListView32.py` 790 to 825), the product phase's native lists.

### 13.2 The foreground's object queued as NVDA queues it

This part changes when facts are read and who holds them across the queue, so it carries the lifecycle tables of `REVIEW.md`.

#### The fault

In `dialog_in_notepad`, Escape closes the Open dialog and Verbatim says Notepad's title, then "Text editor document", cut, then the title again. The drain's `foreground` (`machinery/drain.rs` 453 to 477) judges the last queued focus's foreground rules, then awaits `focus::candidate` (`machinery/focus.rs` 974 to 1017): the window's API, then one ask that reads the object and its whole ancestor line up to `MAX_DEPTH` (`of_msaa_event`, 986). Only once that answer arrives does `try_run` hand `Drained::Focus` to `Shared::drained` (`drain.rs` 94 to 100), which writes the last queued focus and joins the job. A UI Automation focus arriving during that ask is judged at its arrival against the older last queued focus, joins at once and commits first; the foreground's focus then commits after it, an ancestor of the focus just said, which drops the document's speech as stale and says the title again. The same window holds for an MSAA focus on Notepad's client judged while the client still reported focus: it passes `unforced` (1033 to 1061) and joins behind the document by the same await.

Which ask held the 117 ms between Notepad's foreground and the document's focus is not in the faulty run's artifacts: the run logged at info level, where a latency line was written only for the first title's trace, its flight recorder holds no inputs ("no input ring in this build"), and the debug-level run of the same day did not reproduce the fault. The drain's wait for that foreground held three things: the window's facts read, the window's API (a probe only when no verdict stood), and the object read with its walk. The build's first step reproduces the fault at debug level, at most 20 runs, and reads each ask's time from the latency lines and the drain's logged decisions. If the walk held the gap, this change removes the repeated title. If the probe or the object read held it, the window left is NVDA's own, and NVDA shows the same repeat: its reference run of `switching_windows` once said Notepad's title, the document, then the title again (`docs/flaky-tests.md`, "NVDA repeats Notepad's title as it comes forward"). Then nothing that matches NVDA removes it, and judging the foreground's rules again as its focus joins, a difference from NVDA, is reported with the counts (section 13.13).

#### NVDA's path

`processForegroundWinEvent` reads `lastQueuedFocusObject` (843), applies its two rules (844 to 866), builds the object by `winEventToNVDAEvent` (880 to 886) and queues `gainFocus` (894). `processFocusNVDAEvent` tests the repeat by event ids (767 to 771) and `shouldAllowIAccessibleFocusEvent`, which reads the object's states and walks its parents only while none is focused (`IAccessible/__init__.py` 874 to 892), then queues (782). A menu start's object is built and its role tested before it is queued (940 to 974). `_setInitialFocus` (`core.py` 422 to 435), `_fakeFocus` (`IAccessibleHandler/__init__.py` 991 to 1002) and `_handleUserDesktop` (809 to 813) each queue `gainFocus` on `objectWithFocus()`. In every case the ancestors are read when the event runs: `doPreGainFocus` calls `api.setFocusObject` (`eventHandler.py` 386), which reads the focus's ancestors (`api.py` 80 to 150). NVDA keeps a narrower race of the same shape: its UI Automation thread can queue a focus between its main thread's read at 843 and its `queueEvent` at 894, while `winEventToNVDAEvent` builds the object.

#### What the replaced code does, and what relies on it

Followed from the entry points: the drain's `focus_event`, `foreground` and `menu_start` (`drain.rs` 428, 453, 588), and the focus job's paths with an object in `machinery/focus/with_focus.rs` (`initial`, `fake` and `queue_object_with_focus`, through `object_with_focus` at 89 and `plain_with_focus` at 150), each through `Drawn` (`focus.rs` 711 to 715) to `gain_drawn` (1103 to 1141).

| What the old code takes in or gives out | Who relies on it | Maps to |
|---|---|---|
| `candidate`'s one ask, the object and its line read with `ControlRead` up to the line held (`focus.rs` 984 to 990) | the drain's three candidates | the object alone read with `CandidateRead` (below); the line read at the job's turn |
| `of_msaa_event`, `of_focus` and `of_plain` with a walk (`crates/verbatim-model/src/peer/plan.rs` 451 to 480), and `Reached`'s line | `candidate`, `object_with_focus` and `plain_with_focus` only | the three read the object and its node with no walk; `Reached`'s line goes when a grep finds no other reader |
| `Drawn.object`, a `Found<ControlRead>` committed with no read at the turn | `gain_drawn`'s commit | read again at the turn with the line, as `execute` reads a node (1343 to 1380) |
| `Drawn.line`, the walk read at the drain | `gain_drawn`, `unforced`, `fake` | the turn's read; `unforced` reads ancestors' states live |
| `Drawn.held`, the `AsOf<Focus, Held>` of the line held at the drain | `gain_drawn`'s `met` and the commit's stale refusal | read at the turn, inside the read's loop, as `execute` reads it |
| `unforced`'s ancestors' states from the line, and `focused_above` only when the walk met the line held (1049 to 1056) | the drain's MSAA focus; `fake` | the object's own states, then `focused_above`'s live walk only when the object is not focused, NVDA's loop |
| `gain_drawn`'s narrow ordering rule: the committed focus's watch pumped once when the walk met it (1114 to 1121) | ADR 0003's narrow ordering rule | kept, in the one read-and-commit loop below, for a drawn focus |
| `gain_drawn`'s refused commit, read again through `execute` (1137 to 1139) | a commit that another commit replaced | the loop's next turn |
| `read_no_line` on a drawn walk's failure (818 to 831) | the three failure arms of section 6.4, step 1 | the same function, at the turn |
| The walk's window probes, written as the drain's answer arrives | Core's verdicts | written as the job's answer arrives, as for any answer |
| `QueuedFocus::Object { identity, root, role, caret }` from the drain's read | the last queued focus's methods | the same fields, from the object read |
| `CaretTarget::of_element(&read.caret())` at startup, from `ControlRead` | the caret redirect's Word rule, one typed set on both paths | `CandidateRead` holds the same `CaretRead` fields, so a path that lacks one still fails to compile |
| The candidate's failed ask, `Refused(Unread(why))`, and the drain's due on `NotResponding` (`drain.rs` 397 to 402) | the drain's fallback to the next older candidate | unchanged, for the object read |
| The latency line counting the line's asks as earlier in the trace (`crates/verbatim-core-shell/src/latency.rs` 447 to 451) | the latency report | the line's ask counted under the speaking focus job |

The old Core (`crates/verbatim-core`) is the old app's and is not changed.

#### The design

Every path that NVDA queues as `gainFocus` on an object it built reads, before the join, only what its judgements read, and reads the line at the job's turn.

```rust
property_set! {
    // What a candidate's judgements read before it is queued: the role (a menu start's test, the queued focus's role),
    // the states (shouldAllowIAccessibleFocusEvent) and the caret target's set.
    pub struct CandidateRead, CandidateReadFields { role: props::Role, states: props::States, class_name: props::ClassName,
        automation_id: props::AutomationId, text_pattern: props::HasTextPattern, window_class: props::WindowClass }
}
pub(super) enum Candidate { Valid(IdRef<Node>, QueuedFocus), Repeat, Refused(Refusal) }   // Valid carries the node alone
enum Kind { Gain(Box<Event<EventElement>>), Drawn(IdRef<Node>), Reattach(ProcessRun), Initial, Fake }
enum NarrowRule { Kept, Skipped }   // a drawn focus keeps ADR 0003's narrow ordering rule; Cx::focus_now, NVDA's executeEvent, skips it
async fn read_and_commit(cx: &mut Cx, node: IdRef<Node>, narrow: NarrowRule) -> Result<(), GaveUp>
```

- `candidate`: the window's API as today; one ask of the object with its node and `CandidateRead`, with the redirect its kind gives and no walk; for `Tests::Focus`, `unforced(cx, &object)`: the repeat, then the object's states, then, when it is not focused, `focused_above`'s live walk of the states to the top; for `Tests::MenuStart`, the role; then `Valid(node, queued)`. The drain hands `Drained::Focus` with `focus::Job::drawn(node)` as today, so the last queued focus is written as soon as the object is identified.
- `object_with_focus` and `plain_with_focus` read the object the same way and return the node, the `QueuedFocus` and how it was served; `fake` passes the object read to `unforced`.
- `read_and_commit` is `execute` (`focus.rs` 1343 to 1380) with the narrow ordering rule: in a loop, the line held read now; one ask of the node's `ControlRead` and its ancestors up to that line; `read_no_line` on a failed walk; `met`; the watch pumped when `narrow` is `Kept` and the walk met the committed focus, once per commit tried; then `commit_and_run`, and a stale commit goes round again with the flag reset, as `gain_element` resets `pumped` (`focus.rs` 937), since the commit that replaced the line has its own watch. `gain_drawn` becomes `read_and_commit(cx, node, NarrowRule::Kept)` and `Cx::focus_now` calls it with `Skipped`, so one function reads and commits a node.
- A UI Automation focus is unchanged: it joins at its arrival, and its job already reads its line at its turn (`gain_element`, 833 onward).

Cost, per MSAA focus, foreground, menu start or focus with object: one round trip more, since the object and its line are two asks where they were one; the object's role and states read twice, once to judge and once to speak, at most two MSAA calls more; `focused_above`'s walk only for an object not focused. All in the outpost of the object's program, as today. A round trip is about 1 to 2 ms, the cost Dickson accepted for a caret pass (2026-12-09); section 13.10 measures it on a window switch.

#### Speech in each sequence this changes

| Sequence | NVDA | Verbatim today | Verbatim after |
|---|---|---|---|
| `dialog_in_notepad`, Escape: Notepad's foreground drained, the document's UI Automation focus told after the foreground's object is read | the foreground joins first: speech cut, the title, then "Text editor document", entering below the window | the document's focus joins during the foreground's line read: the title, "Text editor document" cut, the title again | as NVDA |
| The same, the document's focus told before the drain takes the foreground | the foreground refused as the focus within it; the title as an entered ancestor, then "Text editor document" | the same | the same |
| The same, the document's focus told while the foreground's object is read | NVDA's narrower race: the title after the document | the same | the same, the window now one object read, as NVDA's |
| `switching_windows`, Notepad brought to the front, the foreground alone | speech cut, the window's name, then the focus enters below it | the same, the name as the drain read it | the same, the name as read at the job's turn |
| Startup, the fake focus and the desktop return | the focus with its entered ancestors | the same, the line as read before the join | the same, the line as read at the turn |
| Verbatim's menu, the menu start | "Verbatim menu" | the same | the same |

#### Facts

| Fact | Owner | Writers | Readers |
|---|---|---|---|
| A drawn focus's node, from the candidate's read to its job's end | the focus job's `Kind::Drawn`, an `IdRef<Node>` | the drain or the job with an object, once, at the join | `read_and_commit` at the job's turn |
| The candidate's role and states | a local `Found<CandidateRead>` of the step that judges it | the candidate's ask | `unforced` and the menu start's test in that step; the `QueuedFocus` fields copied once into the last queued focus at the join, as today |
| The last queued focus | unchanged (section 9) | unchanged; now written before the line is read | unchanged |
| The line held, for a drawn focus's walk | the focus record | the commit | `read_and_commit`, inside its loop |
| Removed: `Drawn.line` and `Drawn.held` | | | |

No fact is held twice: after the build, a grep for `held()` finds the line held read only inside the loops of `read_and_commit` and `gain_element`, and the candidate's read is a local of the step that made it.

#### Decisions made outside Core's running job

None is added. The drain is the pump job. Its foreground rules judge the last queued focus at its turn; a UI Automation focus that arrives while the object is read is not seen by them, as NVDA's main thread does not see its UI Automation thread's `queueEvent` between 843 and 894. That is NVDA's race, kept by the scope's ruling to match NVDA; the window it leaves is one object read, as NVDA's is one `winEventToNVDAEvent`.

#### Mechanisms added to save calls, round trips, wake-ups or time

None. The change adds a round trip, the price of NVDA's order.

#### States

| Type | Invalid values it can hold | Why a type cannot remove them |
|---|---|---|
| `Kind::Drawn(IdRef<Node>)` | a node of a reader that ended before the job's turn | the reader is another process; the turn's ask answers `ReaderEnded`, and the job ends logged as `GaveUp` |
| `Candidate::Valid` | none: it carries only the node and the queued focus | |
| `NarrowRule` | none | |
| `CandidateRead` | a failed role or states read | each is `Result<Option<T>, AppFailure>`: a failed role is no menu, as today; failed states are not focused, so the live walk decides |

#### Order

| Rule | Kept by |
|---|---|
| The last queued focus is written before any ancestor of a drawn focus is read | `Candidate::Valid` and `Kind::Drawn` hold no line, so no walk is read before the join |
| A drawn focus's line is judged against the line held at its own turn | `read_and_commit` reads `held()` inside its loop, and `commit` refuses a line another commit replaced (`Ran::Stale`) |
| The narrow ordering rule runs at most once per commit tried, and again after a stale commit | the loop's local flag, reset at `Ran::Stale`, as in `gain_element` |
| A judgement of the candidate's states comes from the same step's read | the read is a local of the step and is not kept |

#### Threads

No new thread or resource. The candidate's read and the turn's read are Core's asks, answered by the outpost of the object's program on its worker; the node's COM object stays in that outpost's arena, used, blocked on and dropped there, as today.

#### Lifetimes

| Resource | Owner | Until |
|---|---|---|
| The drawn node in the outpost's arena | the `IdRef<Node>` in the waiting focus job | the job's end, or its drop when replaced or never run; the reader then releases it, as for today's `Drawn` (`crates/verbatim-model/src/peer/ids.rs` 232 to 237) |

#### Failures

| Failure | Becomes |
|---|---|
| The candidate's object read fails | `Refused(Unread(why))`, and the next older candidate is tried, as today |
| The live states walk fails | not allowed, `Refused(NotFocused)`, as NVDA's loop ends with no focused object |
| The turn's walk fails | `read_no_line`'s three arms (section 6.4, step 1) |
| The turn's object read fails | the ask's failure, `GaveUp`, as `execute`'s today |
| The node's reader ended before the turn | `GaveUp(ReaderEnded)`, nothing committed or said: a difference from NVDA, below |

#### A reader that ends before the job's turn

NVDA reads every object in its own process, so a queued focus is always spoken when it runs; Verbatim's node lives in the outpost of the object's program. The sequence: that outpost ends, by a crash, after the drain's object read; the drawn job has joined and written the last queued focus with the object's identity; at its turn its ask answers `ReaderEnded`, and nothing is committed or said. Nothing restores the focus then: `reattach` restores only a committed focus detached on that run, and none was committed; a later foreground of the same window is refused as the focus within it (`drops_foreground`, `Drops::Within`); an MSAA focus with the same ids at child 0 is a repeat of the last queued focus. The focus is said again only when the application raises a focus that is not a repeat, a UI Automation focus included, or the user moves it. No rule is added: the smallest that restores it, reading the object again by its event ids at the program's next outpost, has no NVDA counterpart and serves a crash in the milliseconds between a drain and its job. Today the drain's read is committed and said whatever happens to the outpost after it.

The build records the difference as pending in `docs/parity/focus-events.md`, "A focus whose outpost ended before its turn": NVDA says the focus as it says any, for example "Untitled - Notepad" then "Text editor document"; Verbatim says nothing until the focus moves to a control that is not a repeat.

#### Test tools

The rig can answer the candidate's read and the turn's read with objects that disagree, a node in one window and its ancestors in another; the tests build both answers from one window tree through the existing read builders, so they cannot. The rig can tell a UI Automation focus between any two of Core's inputs, which reality does too: the faulty run's timeline shows the document's focus told about 117 ms after Notepad's foreground and spoken 3 ms before the foreground's focus. That order is captured with `verbatim-event-record`, Escape closing Notepad's Open dialog, before the rig test that uses it is accepted, as section 8.3's captures are.

#### Lifecycle states added and removed

Added: `NarrowRule`, an argument of one call, no waiting state. Removed: `Drawn`'s line with its kept `AsOf<Focus, Held>`, a kept fact judged after a wait; `gain_drawn` and `execute` as two functions. No timer, message or waiting state is added.

### 13.3 The MSAA and UI Automation reader rules

Each rule is ported as NVDA's class method writes it, in the reader rules (`crates/verbatim-reader-rules-rewrite/src/node.rs` and `values.rs`), so that the focus line, the navigator once built and every later read get it. Each runs in the outpost of the object's program, or in the listener for its own reads, and is decided by the reader that reads its facts, in the same read.

- A simple child's parent. `parent` (`node.rs` 808 to 850) takes, for an MSAA object whose child id is above 0, the same object at child 0 by `object_child(object, 0)`, which makes no call (`platform.rs` 488 to 491); only an object that cannot be made goes on to the window's parent. No `accParent` call is made for a simple child. This puts the desktop's list in the startup line, so startup on File Explorer's desktop says "Desktop list" before the item. `MsaaRead::FocusedWithin` walks by the same `parent`.
- An empty `accParent`. Where `object_parent` answers `None` (`node.rs` 837 to 839), the walk goes on from the window's parent window, as `after_failed_parent` does for a failed call, since NVDA's fallback is `super().parent` for both (`IAccessible/__init__.py` 1260 and 1261). No new call.
- The edit in a named combo box. `Msaa::read` for `Name`: an object of the editable text role has its parent read through `parent`, and the grandparent when the parent is a window object; when that is a combo box whose name is not blank, the name is empty. Up to five MSAA calls and a window class lookup per editable text (the parent's and grandparent's reads, their roles and the combo box's name), as NVDA's. `_get_name`'s whitespace rule (976) comes with it in `Msaa::text`, since the combo box's test depends on it.
- Children and siblings. `msaa_related` (`node.rs` 764 to 796): `FirstChild` and `LastChild` are `accNavigate` from the object's child id first, then, at child 0 alone, `AccessibleChildren`'s first or last, with NVDA's child id check, so that a simple child, whose `accNavigate` NVDA makes too, keeps only an object of its own, and a child in another window kept only when its window descends from the object's or the object is the desktop window (`IAccessible/__init__.py` 1311 to 1369); `NextSibling` and `PreviousSibling` are one `accNavigate` from the object's own child id, a new `Platform::object_step` implemented in `crates/verbatim-reader-windows`, with NVDA's checks on the child id it answers (1263 to 1309), and a window object steps by NVDA's usable windows (2330 to 2335); a child that is a window object becomes that window's object in its API through `in_window` (868 to 900), as `_get_children` maps it (1394 to 1416), and a child whose window is not a descendant of the object's window is dropped (1417 to 1419, `IsChild`, a call to Windows only). This replaces a read of every sibling and a comparison of each (`node.rs` 767 to 795) with one call per step. `TreeViewItem`'s own relations by `TVM_GETNEXTITEM` (`sysTreeView32.py` 87 to 180: `parent`, `firstChild`, `next`, `previous`, `children`) and the list item's row classes (`RowWithFakeNavigation`, `RowWithoutCellObjects`, `sysListView32.py` 473) are `TODO(port)` markers for the product phase's native lists and trees.
- UI Automation's relations. `related`'s element arm (`node.rs` 726 to 754) gives a sibling or child that is its own window's root element to `in_window`, as `parent` does for the parent: NVDA's `correctAPIForRelation` (`UIA/__init__.py` 2130 to 2134) on `next`, `previous`, `firstChild`, `lastChild` and `children` (2156 to 2233). A class lookup per such element, and a probe only when nothing else decides.
- "Multi line". The reader's `WindowFacts` (`platform.rs` 235 to 252) holds the window's style word in place of `system_menu`, from the same `GetWindowLongW(GWL_STYLE)`, with `system_menu()` and `multiline()` as its methods, so the style is one fact. `Msaa::read` for `States` adds `Multiline` for the client object (`OBJID_CLIENT`) at child 0 of a window whose normalized class is `Edit`, `RichEdit`, `RichEdit20`, `REComboBox20W` or `RICHEDIT50W` and whose style has `ES_MULTILINE`, since NVDA applies its window-level classes to the client object at child 0 alone (`IAccessible/__init__.py` 761 to 769), as Core's choice notes (`features/behaviours.rs` 263 to 266). No call beyond today's.
- A combo box's value from its selected item. `Uia::value` (`values.rs` 737 onward): a combo box, or a list whose class holds `LoopingSelector`, with no Value pattern, has the name of its first selected element. The `ValueFromSelection` property and its conversion go, since Core never reads it (`machinery/what.rs` 965). One refresh of the selected element, in the reader.
- Suggestion list items. `Uia::role` (`values.rs` 645 onward): an element whose raw-view parent's automation id, lowercased, is `suggestionslist` or `contextmenu` is a list item. The parent's automation id is read inside the role rule, one raw-view step per object read, the role judged once per read, as NVDA's; an event's callback judges its sender's role from the event's cache alone, so the rule applies at the object's next read, which every focus and its line make at their job's turn (Claude, 2026-12-11). The `ParentAutomationId` property stays while the old app's crates read it.
- A progress bar. `Uia::value` for a progress bar: the range value scaled to its minimum and maximum, both cached properties, rounded half to even as Python's `round`, then "%"; the Value pattern's text when there is no range value.
- "Half pressed". `State::HalfPressed` joins Verbatim's `State` (`crates/verbatim-model/src/tree.rs`); an indeterminate toggle button gets it where today it gets `Mixed` (`values.rs` 699), and `label_states` says no "not pressed" beside it, as `processAndLabelStates.py` 147; it leaves the `TODO(port)` list of section 6.5.
- A tree item's role and value. The reader rules choose NVDA's classes as `_staticMap` does, by the window class and the MSAA role (`IAccessible/__init__.py` 2840 onward), as Core's choice does today (`features/behaviours.rs` 256 to 259): `TreeViewItem` for a `SysTreeView32` window with the outline item or menu item role (2867 and 2868), and `OutlineItem` for every object of the outline item role (2854). `Msaa::read` gives a `TreeViewItem` the tree item role and no value, and drops an `OutlineItem`'s value that is an integer. `BrokenCommctrl5Item` (2869) is a `TODO(port)`. Core's `tree_view::present` and its `PRESENT` entry (`features/behaviours.rs` 405 to 406) go, so the navigator and speech read one value.

What users hear: "Desktop list" in the startup line (section 13.9); the Open dialog's field said "edit" with no name; "multi line" on a multi-line classic edit; a Settings combo box's selected item; "list item" for a Start suggestion; "45%" for a progress bar; "half pressed". Each matches NVDA.

### 13.4 An MSAA item's place and level

`MsaaRead` gains `Place(PlacePart)`, with `enum PlacePart { Index, Total, Level }`, and the `POSITION_IN_SET`, `SET_SIZE` and `LEVEL` entries (`crates/verbatim-model/src/property.rs` 719 to 766) gain their MSAA reads, which removes the three `TODO(port)` markers there. The reader rules compute one place per object read, kept for that read as the role and states are, for the classes `_staticMap` chooses by the window class and the MSAA role, never by the child id alone, so that a list view's or tree view's scroll bar part is no item:

- NVDA's `ListItemWithoutColumnSupport` and `ListItem`, which inherits its place (`sysListView32.py` 443 and 473): a `SysListView32` window with the list item, check button or menu item role (`IAccessible/__init__.py` 2862, 2864 and 2865), an `ATL:SysListView32` or `TPTShellList` window with the list item role (2870, 2886). The index is the child id, the total `LVM_GETITEMCOUNT`, one window message;
- NVDA's `TreeViewItem`, chosen as section 13.3 says, at a child id above 0 (`sysTreeView32.py` 190): the level is its `accValue` read as an integer, one MSAA call; the item by `TVM_MAPACCIDTOHTREEITEM`, or the child id itself for a tree view before comctl 6, then the index and the total counted by `TVM_GETNEXTITEM` back and forward, one message per sibling, as NVDA's loop, by the platform's existing `message` (`platform.rs` 464), as `tree_children` already counts (`values.rs` 983 onward);
- otherwise none: IAccessible2's group position waits for IAccessible2, the encoded descriptions for the Qt class and the app modules that set them, and the child id with its parent's count for `guessObjectPositionInformationWhenUnavailable`, off by default and not in the settings file, each a `TODO(port)`.

The outpost sends the messages to the application's window. A tree view's count grows with the siblings, as NVDA's does; one large tree's figure is measured in section 13.10. Speech: a desktop icon is "Recycle Bin 1 of 5", and a tree item says "level 2" first when its level changed, through the built "level put first". The parity entry is rewritten as NVDA's behaviour, with the routes not ported named.

### 13.5 A dialog's text and the shortcut's spelling

The dialog's text is NVDA's `Dialog._get_description`: the object's own description when it is not blank, else `getDialogText`. It is chosen as NVDA chooses `Dialog`: an MSAA object of role dialog, alert or property page, or a client of class `MsiDialogCloseClass`; a UI Automation element whose `IsDialog` holds, or a window element of a dialog class (`UIAHandler/__init__.py`, `UIADialogClassNames`). The behaviour is a new `Is::Dialog` in `features/behaviours.rs`.

The walk is NVDA's descent by role: each child's role, states and name; descent only into the container roles of `behaviors.py` 111 to 122; invisible and unavailable children skipped; static text, labels, links and read-only single-line edits kept, with the grouping and label-for-next rules over neighbouring children. The reader walks with the existing `Op::Descendants`, whose `Walk` gains one field, `descend: Option<Matcher>`, what a node must match for its children to be walked, beside `matcher` and `prune` (`crates/verbatim-model/src/batch.rs` 284 to 305). It is a field of an existing request, not a new kind (ADR 0003, "A new command adds no kind of request"), so it is Claude's (Claude, 2026-12-10). Core then runs `getDialogText` over the answered tree, rule for rule, in `features/announcement/dialog.rs`; Core is in the GPL tier, and the rules are speech. A read-only single-line edit's text is its value, which the MSAA edit proxy gives as its window text, the characters NVDA's `EditTextInfo` gives for one line; the text build's `makeTextInfo(POSITION_ALL)` replaces it, a `TODO(port)` there.

It is read when an entered dialog is spoken, as NVDA reads `description` when speech asks for it (`behaviors.py` 186 to 191), and at no other time: the ancestors' walk, which reads descriptions at every commit, never runs it. A line entry keeps an identity and no node (`machinery/focus/record.rs`, `LineEntry`), so the dialog is read while the job that reads the line still holds the line's nodes, with no node kept past the job (Claude, 2026-12-11): once the drawn focus's line has answered at its job's turn (section 13.2), the job compares it with the committed line, as the commit does, and for each ancestor it will enter that has `Is::Dialog` and a blank description asks the dialog's outpost for the walk, one `Op::Descendants` per dialog in one ask, before it commits; the commit speaks the dialog with the text the walk answered. The walk adds one round trip to a commit that enters a dialog, and none to any other; a job ended while it waits ends as any job ended during an ask does, and a reader ended before the answer leaves the dialog said without its text, logged. The focused dialog itself, a focus whose role is dialog, is read the same way in the same ask. NVDA caches `isPresentableFocusAncestor` because the walk is slow (`behaviors.py` 198 to 202); Verbatim's presentable judgement reads no dialog text, so nothing is cached. The walk's nodes, calls and time to answer on the Open dialog and on a message box are measured in section 13.10 and reported. Speech: "Open dialog File name:" where today "Open dialog". The roadmap's two `Dialog` items (`docs/roadmap/product.md` 109 and 210) are ticked, and the parity entries "A dialog's text" (`docs/parity/focus-context.md`) and "Dialog text, which NVDA reads on entering a dialog" (`docs/parity/focus-announcement.md`) are rewritten as NVDA's behaviour.

#### The walk down crosses into a child window by its API

The first live run of the dialog's walk, on the branch `focus-dialog-text`, said "Open dialog File name: Encoding:" where NVDA says "Open dialog File name:", and the walk took 848 ms and 3612 calls in Notepad's outpost (`dialog_in_notepad`, ask 58 of the run's recording). The fault is a rule of NVDA's children that the walk down does not have. NVDA's `IAccessible._get_children` (`NVDAObjects/IAccessible/__init__.py` 1372 to 1417) takes each object `AccessibleChildren` gives. When an object's identity is a window's own object (object id 0 and child 0), NVDA does not keep that object. It takes the window instead, through `Window.findBestAPIClass(relation="parent")` (1403 to 1414): the window's client object when MSAA reads it, or its element when UI Automation does. So NVDA never walks a child window's title bar, system menu and scroll bars, and a UI Automation child window is read through UI Automation. The walk down reads every object `AccessibleChildren` gives (`execute.rs`, `children`, 1031), so it walks into each child window's own object and everything under it.

NVDA then drops every child whose window does not descend from the subject's (1415 to 1417, `isDescendantWindow`). A child window gone between `AccessibleChildren` and the fetch of its client is dropped by that filter: `findBestAPIClass` falls back to a plain `Window` of the dead handle, which descends from nothing. UI Automation children change API the same way, through `correctAPIForRelation` (`NVDAObjects/UIA/__init__.py` 2130 to 2134, on 2222 to 2231): a child element that is another window's root is read in that window's best API.

The design: the walk down crosses into a child window as the walk up and `related` already do.
- **MSAA children.** In `children` (`execute.rs` 1031), a child whose address (`object_address`, NVDA's `getIAccIdentity`) is object id 0 and child 0 of a window other than the subject's is replaced by what `Finder::in_window` (`node.rs` 965) reaches in that window with no object reached first: its element for a UI Automation window, its client object for an MSAA one. The test is by address alone, as NVDA's (1398 to 1402), with no role read: `Finder::is_window_object` (949) also reads the role, which NVDA's walk up needs for its `WindowRoot` class but its children do not, so the walk down saves that call on every child. A child in the subject's own window, or with no address or another address, is kept as it is.
- **UI Automation children.** A child element whose own window (`own_window`, `values.rs` 898, a read of the cache) is not the subject's is replaced by what `in_window` reaches from it, as `related` does for a sibling or child (`node.rs` 758 to 770). The walk's cache request carries the native window handle when it crosses, so this read makes no call.
- **The descendant filter.** Every child, kept or crossed, whose window does not descend from the subject's window (`Finder::descends`, `node.rs` 868) is dropped, as NVDA's filter drops it. A child in the subject's own window descends with no call; another is checked by `GA_PARENT` reads, local calls.
- **The window's API** is chosen by `Finder::api` (999): by its class, else Core's standing verdict, else a probe. A probe that answers `TimedOut` reads the window through MSAA (`ProviderAnswer::backend`), as NVDA's cancelled check does.
- **A child window gone as it is crossed** (`CallError::Gone` from the probe, the client fetch or the element fetch) is dropped and logged, and the walk goes on with the next child, as NVDA's fallback and filter drop it. Sequence: the window W of the Encoding box is destroyed between `AccessibleChildren` and its client's fetch. Without this rule the step fails and the dialog is said as "Open dialog"; with it W is dropped and the rest is said, "Open dialog File name:", as NVDA says it.
- **A hung child window** is plain (`api`), so the step into it reaches no object: it is dropped and logged. NVDA's `Window` of it has no children and is not text, so a hung child yields no dialog text either way.
- The walk up's rule that the desktop ends a walk does not apply going down, since no child is the desktop.

The protocol gains two fields of existing messages, no new kind (ADR 0003, "A new command adds no kind of request"), so they are Claude's (Claude, 2026-12-11):
- `Walk` gains `windows: Windows`, one enum `Windows { Raw, Cross { verdicts: Vec<Verdict> } }`. The dialog's walk is `Cross`; the tree dump's, which reads its walk raw as a tree, is `Raw`. `Prepared::with_verdicts` (`crates/verbatim-model/src/peer/plan.rs` 229 to 260) fills the verdicts of a `Cross` walk as it fills an `Ancestors` walk's (`crates/verbatim-model/src/peer/batch.rs` 434), and leaves a `Raw` walk alone, since it has none.
- `Descended` gains `probes: Vec<Probe>`, as `Ancestry` carries them (686). `Results::probes` (1427) hands them to Core, which writes them as the answer arrives (`machinery/reducer.rs` 2940), as it writes an ancestors walk's.

##### Facts

| Fact | Owner | Writers | Readers |
|---|---|---|---|
| A window's UI Automation verdict, standing half a second | Core (`Verdicts`) | Core, from a probe an answer carries | Core, which sends the standing ones with a `Cross` walk; the outpost, which judges by the copy sent until its walk ends |
| A probe made during the walk | the outpost, until it is sent | the outpost's walk | Core, as the answer arrives |
| Which object stands for a child window in the dialog's tree | the outpost's walk, for that ask only | `in_window` | the walk, then Core's `getDialogText` port |

##### Decisions made outside Core's running job

| Decision | Facts it depends on | Does the deciding process see them, in order? |
|---|---|---|
| A child window's API, in the outpost | the window's hung state and class, read live; Core's verdicts, as sent with the ask | Yes. The class and hung state are live. The verdicts are the ones Core sent when the ask went out, as for the walk up. A verdict that lapses while the ask waits is still judged as sent, the same rule as the walk up's (`Prepared::with_verdicts`), and it can only cost a probe. |
| Whether a child is a window's own object | the child's address, read live | Yes |
| Whether a child descends from the subject's window | the window parents, read live | Yes |

The walk's answer reaches Core before the commit, which speaks the dialog's text; the probe is written on arrival. So the commit judges no verdict this walk wrote.

##### States

| New value | Invalid values it can hold | Why the type cannot remove them |
|---|---|---|
| `Walk.windows` | none: a `Raw` walk cannot carry verdicts, and an empty list in `Cross` is valid, no verdict standing | |
| `Descended.probes` | probes in the answer of a `Raw` walk | The answer is a separate message from its step. The walk pushes a probe only when it crosses, and a test of the dump's walk asserts that its answer has none. |

##### Order

| Rule | What keeps it |
|---|---|
| A walk's probes are written before any later job judges a verdict on their windows | Core writes them as the answer arrives, before it runs the job's continuation (`reducer.rs` 2940), as it does for an ancestors walk |
| Verdicts are filled once, as the ask goes out | `with_verdicts`, called from `call` (`reducer.rs` 2766) |

##### Threads and lifetimes

Nothing new. The probe is made, and the window's element or client is fetched, on the worker that runs the walk, as for the walk up. Each node the walk reads is kept in the worker's arena for the ask, as today, and released with the answer.

##### Failures

| Failure | What it becomes |
|---|---|
| A probe answers `TimedOut` or `Failed` | the window is read through MSAA (`ProviderAnswer::backend`), as NVDA's check answers no provider |
| A probe refused, or a call refused while crossing | as in the walk up (`Finder::api`): the walk's step fails, and the dialog is said without its text, logged as `NoDialogText` |
| A child window gone as it is crossed | the child is dropped and logged; the walk goes on, as NVDA's `Window` fallback and descendant filter drop it |
| A hung child window | no child, logged; the walk goes on. NVDA's plain `Window` of it gives no text either |
| A child whose window does not descend from the subject's | dropped, as NVDA's filter drops it |

##### Test tools

The scripted platform (`crates/verbatim-reader-rules-rewrite`'s tests) answers what a test scripts, and its tests script only shapes a recording shows: the Open dialog's client whose children are child windows' own objects, from the recording below. The replay of `dialog_in_notepad`'s recording checks the speech against the real dialog.

The build's first step, before any code: record a `dialog_in_notepad` run on the current main and derive the text from the Open dialog's walk. The run on the branch (ask 58) was not kept: the scenario history keeps the logs only, and its recording was overwritten by later runs. What a capture of the same dialog already shows (the NVDA run `dialog_in_notepad-nvda-1`, its window tree): "File &name:" and "Encoding:" are both static child windows of the dialog's own window, each followed by its control's window, a `ComboBoxEx32` and a `ComboBox`. NVDA's `getDialogText` skips a static text whose name equals the next child's, unless that child is a window, pane, button, graphic, static text or separator (`NVDAObjects/behaviors.py` 156 to 172). The branch's walk gave the next child as a window's own object, role window, so no label was skipped. With the crossing, the next child is the combo box's client, which MSAA names by its label, so "Encoding:" is skipped as its label. "File name:" is said if the `ComboBoxEx32`'s client is not named "File name:" or has one of those roles; and "Files of type:", which neither the branch nor NVDA said, needs the same reading. These three are read from the new recording and written into a rig test of the `getDialogText` port over the recorded tree with the swap applied, which must give "File name:" alone before the build starts; if it does not, the difference is reported, not patched.

Tests:
- a reader test: a dialog client with four children: a child window's own object of an MSAA window, which becomes its client; one of a UI Automation window, which becomes its element; a simple child, kept; and one whose window is gone as it is crossed, dropped. The test asserts no read of the title bar or the system menu, no role read for the address test, and a probe in the answer for a window with no class rule or verdict;
- a reader test: a UI Automation child that is another window's root becomes that window's best API, and a child whose window does not descend from the subject's is dropped;
- the dump's walk unchanged: a `Raw` walk reads window objects raw and its answer carries no probe;
- a Core rig test that a walk's probe is written as a verdict before the commit;
- live: `dialog_in_notepad` says "Open dialog File name:", and the walk's nodes, calls and time on the Open dialog and on a message box are reported (section 13.10).

##### Lifecycle states added and removed, and size

None added: the probe and the verdicts are the walk up's, reused. The change is about 80 lines in the reader (the crossing for both APIs, the filter and the two fields), and none in Core beyond `with_verdicts` matching one more step. NVDA's rule is the 15 lines of `_get_children` cited above and the 5 of the UI Automation correction.

##### Speech

On Notepad's Open dialog: "Open dialog File name:", NVDA's, where the branch said "Open dialog File name: Encoding:".

##### Cost

The branch's walk took 848 ms and 3,612 calls in Notepad's outpost. The capture's window tree has 52 windows under the dialog, 38 of them visible. The estimate, to be replaced by the measurement:
- Crossed windows: each visible child window the walk reaches, at most 38. For each, the walk reads its client or element where it read the window's own object, and no longer reads the window object's own children: its system menu, title bar, menu bar, two scroll bars and size grip, the non-client objects of every MSAA window object, each read with the walk's property set.
- Subtrees dropped: the non-client objects of each crossed window, six for a window with every non-client part, so up to about 230 objects for 38 windows, each read with the walk's property set. How many of the 3,612 calls they took is not in the kept logs, which give the walk's total only; the new recording of the first step gives the count per object, and the estimate is replaced by it.
- Added per crossed window: an address read in place of the role read, the API choice (a class read, local, or a probe for a window with no class rule or verdict), and one client or element fetch.

The figure is measured on the Open dialog and a message box, not assumed.

The shortcut's spelling replaces the `TODO(port)` in `features/announcement/speech.rs` (214): `getKeyboardShortcutsSpeech`, `_getKeyboardShortcutSpeech`, `_splitShortcut` and `_splitSequentialShortcut` ported as written, each key of one character said as the existing `SegmentContent::Character` (`crates/verbatim-model/src/speech.rs` 168 to 173), which the speech process says by the character table and as itself otherwise, NVDA's `processSpeechSymbol` and character mode together; a longer key is text. No call into the application, and no change to the speech messages. "Alt+n" becomes "Alt+" then the character "n", as NVDA's "Alt+ n". The pending entry "Keyboard shortcuts" closes as NVDA's.

### 13.6 The narrower ancestor read

Every focus path's walk reads `ControlRead` (`features.rs` 53 to 69) for each ancestor. Entered ancestors are spoken with reason focus-entered, which allows no value, no level and no shortcut but a list's (`speech/speech.py` 969 to 976). A new `property_set!`, `EnteredRead`, holds what the ancestors' speech, presentation, behaviours and the control report read: name, role, value (the control report's entries keep it, so the contract is unchanged), states, description, position in set, set size, `IsContent`, `SystemMenu`, the window class and the text pattern flag (behaviours). The class name and automation id `ControlRead` reads for the focus's caret target are not read of an ancestor. The walks of `gain_element`, `read_and_commit` and the UI Automation completion read it. It also holds one new property, `ListShortcut`, the keyboard shortcut of an object whose role is a list and none otherwise: the reader reads the role first in the same read, as it does today, and makes the shortcut's call only for a list, from the same cached properties for UI Automation; so the shortcut is read only where NVDA says it, in the same ask. A line entry keeps the `FocusRead` both sets share and a `Placed` value for what one place alone reads: the focus's keyboard shortcut and level, an entered ancestor's list shortcut, or nothing for a control off the line a tell is about, so that no entry holds a valid-looking value for a field it did not read. Every reader of a line entry's fields (`presented_at`, `behaviours_at`, `Entered::presented`, a told change's `read_at_mut`, the commit's `Unnamed` and the own program's naming) reads `FocusRead` and `Placed`. Cost: one MSAA call fewer per MSAA ancestor that is not a list, the shortcut, and a tree view item ancestor's level message; for UI Automation, cached properties fewer and no call. Speech: unchanged.

### 13.7 Verbatim's menu said as "Verbatim menu" alone

NVDA's user hears "NVDA menu" alone when NVDA+N opens NVDA's menu. In two captures at the pin (2026-12-11), each from a File Explorer window, the only speech NVDA queued was "NVDA  menu", 39 and 48 ms after the key. The capture records every sequence `speech.speak` receives, so NVDA queued no speech for its frame at all: its frame's focus is dropped or silenced, not cancelled before it is heard. Verbatim says "Verbatim", cut, then "Verbatim menu" (the two menu scenarios' snapshots, 40 of 40 local runs). Dickson's ruling (2026-12-10), "Verbatim menu" alone, is NVDA's behaviour. A suppression of the frame's name that NVDA does not make is ruled out.

#### Why Verbatim's frame is heard and NVDA's is not

Verbatim, from the recording of a passing `verbatim_menu_exit` run (2026-12-11):
- `pre_popup` raises the hidden frame unshown when another process holds the foreground (`crates/verbatim-gui/src/lib.rs` 697 to 707; `foreground::raise`). Windows then raises a foreground event and an MSAA focus event on the frame. The GUI thread goes on to `pop_menu` (`wxFrame::PopupMenu`), whose start raises the menu start event.
- The listener told Core the frame's foreground at 0.0 ms, its MSAA focus at 3.5 ms, and the menu start at 9.1 ms. The menu's focus came later, at 30.7 ms, after the listener's own check of a UI Automation focus.
- Core's pump is NVDA's: a foreground asks a pump within 10 ms and a focus asks one at once (`machinery/reducer.rs` 1583 to 1600, `PUMP_MAX_DELAY`), and one drain takes every tell heard by then and judges it as `IAccessibleHandler.pumpAll` does (`machinery/drain.rs`, `drain_unsorted`, 181 onwards). So the drain ran at the frame's focus, 3.5 ms in, with the foreground and the focus and without the menu start, which came 5.6 ms later. Its acceptance read (`machinery/focus.rs`, the port of `shouldAllowIAccessibleFocusEvent`, 1036) found the frame's client focused, and the job read it in 2 asks (19 calls, 9.3 ms of reads): an invisible client, which Verbatim presents as a pane named "Verbatim". It was spoken 37 ms after the foreground, and the sound started 2 ms later.
- The menu start was drained alone after. With no valid focus in its drain, `menu_start` (`drain.rs` 588) put the focus on the menu, whose speech cut "Verbatim" 8 ms after it began.
- So Verbatim's drain judges the frame's focus before the menu has started, because the GUI thread raises and pops on its own while the reducer drains each tell as it arrives.

NVDA:
- `prePopup` (`gui/__init__.py` 170 to 188) raises the frame, and `PopupMenu` runs on the same main thread. NVDA's WinEvent hook is out of context, set by that main thread (`IAccessibleHandler/internalWinEventHandler.py`, `initialize`), and Windows delivers an out-of-context hook's events through the hooking thread's message loop. So the raise's events reach `winEventCallback` only once the main thread pumps messages, inside the menu's modal loop, after the menu has started. The core pump also runs on that thread (`core.py` 1016 to 1031). The frame's foreground and focus and the menu's start are then in one `IAccessibleHandler.pumpAll` (1019 to 1094), and the frame is judged after the menu is up, whatever the timing. Check 1 below confirms this order from NVDA's log.
- In that pump the foreground and focus events are tried newest first when the menu start is met (1061 to 1075). The focus goes through `processFocusWinEvent` (692) and `processFocusNVDAEvent` (762 to 783), which drops it unless the object or an ancestor has the focused state (`shouldAllowIAccessibleFocusEvent`, `NVDAObjects/IAccessible/__init__.py` 874 to 892), read then. Had the frame's focus been queued, its `gainFocus` would have run in the same `queueHandler.pumpAll` and its speech would be in the capture. If no focus is valid, the menu start fakes the focus (1093 onwards), which reads the object with the focus, the menu: "NVDA menu".
- NVDA's app module also silences a focus on an invisible object of unknown role (`appModules/nvda.py` 204 to 207). NVDA's role for an MSAA client is a pane, as Verbatim's is (`IAccessibleHandler/__init__.py` 77, `NVDAObjects/IAccessible/__init__.py` 1060 to 1071), unless its role read fails, which gives unknown.

Which of three causes NVDA's silence is the first live check, since each needs a different port:
- **Refused:** once the menu is up, the frame's client has no focused state, so the focus is dropped by NVDA's acceptance rule.
- **Silenced:** NVDA reads its own frame in process as an invisible object of unknown role.
- **Never queued:** the foreground or focus is dropped earlier, for example by `processForegroundWinEvent` (816 to 866) or the duplicate test.

#### The live checks the build makes first

Each is made before any code changes. Each is kept as an API matrix case where it reads Verbatim's own windows, and its result is written here.
1. NVDA with debug logging and the MSAA debug category, NVDA+N from a File Explorer window, at most 5 runs. Read from its log the win events of one pump in order, whether `processFocusWinEvent` dropped the frame's focus and why, and the `gainFocus` events executed with each object's role and states. This decides between the three causes.
2. Verbatim's frame, raised by `pre_popup` with the menu open: its client's MSAA role and states read through the outpost as Core reads them, once the menu start has been raised. This gives what a read made after the menu start finds.
3. Whether Windows gives the menu the keyboard, and the menu start and the items' focuses, when the frame is raised but never shown. This is already true in the 20 passing runs above.

#### Options

- **No focus reaches the frame.** `TrackPopupMenu` needs its owner window in the foreground, or the menu neither takes the keyboard nor closes when the user clicks away (Microsoft's documentation of `TrackPopupMenu`, the remarks on a notification icon's menu). Taking the foreground raises a foreground event, and a focus event when the window takes the focus. A frame that handles `WM_ACTIVATE` without taking the focus raises no focus event but still a foreground one, which NVDA's `processForegroundWinEvent` would queue. The old GUI showed the frame and forced it forward (before commit 50e91d455), which made the frame's focus a visible window's. This option changes what Windows sends, where NVDA receives both events and drops them. It does not match NVDA and is not taken.
- **The frame's focus judged in one turn with the menu's start, after the menu is up.** This is NVDA's ordering, and it is what makes NVDA's acceptance read come after the menu is up. Verbatim's reducer and its GUI thread are two threads of Core's process. The faithful order is that the GUI's popup is one step whose tells Core judges after the popup's menu has started. Since Core's drain is already NVDA's pump, the faithful order needs only that Core does not pump while its own popup opens, as NVDA's main thread does not. The design for the refused cause:
  - The GUI thread posts the reducer one input, `Input::Popup(Popup::Opening)`, before `pre_popup` raises the frame, and `Popup::Ended` after `pop_menu` returns, whether or not the menu was shown. The reducer has no input from the GUI thread today, so this is a new hand-off between two threads of Core's process, on the existing channel the shell hands the reducer its inputs by; it is not a message of Core's protocol.
  - While the popup opens, Core's pump request (`machinery/pump.rs`, `By`, 47 to 59; merged in `machinery/queue.rs` 863 to 881) holds: tells are heard and queued as today, and no drain runs. The hold ends at the first of a menu start or popup start heard from Core's own program, `Popup::Ended`, or its deadline. Then the pump runs at once, and one drain takes the frame's foreground and focus with the menu start, as NVDA's one `pumpAll` does. The frame's focus is then read after the menu is up and refused by the ported acceptance rule if its focused state is gone, as in NVDA, and `menu_start` puts the focus on the menu: "Verbatim menu".
  - The hold is one new variant of that request, `By::Held { until: Due }`, owned by the reducer: a pump is due when the hold ends. A request made while it holds, immediate or delayed, merges into it and is answered at its end, so no ask is lost; a drain that then finds nothing unsorted does nothing, as today. Tells of other programs wait with it, as NVDA's whole core waits for its menu.
- **Silenced cause:** port the read that gives NVDA's role. If NVDA's in-process read gives unknown and Verbatim's out-of-process read gives a pane, the check names the call that differs, and Verbatim reads its own frame as NVDA does, with no hold.
- **Never-queued cause:** port the drop where check 1 finds it, with no hold.

The option taken is the one whose cause check 1 finds. The hold is built only for the refused cause, where it is the only order that matches NVDA's. It adds one state, a variant of the pump's existing one; the other two add none. The GUI's new input to the reducer is a hand-off between threads, listed for Dickson's ruling on which thread does what if the review thinks it one.

#### Tables for the hold (refused cause only)

| Fact | Owner | Writers | Readers |
|---|---|---|---|
| A popup is opening | the reducer, as the pump's `By::Held` state | the GUI thread, only through its two posted inputs; the menu start's tell; the deadline | the pump |
| The frame's focused state | the application, Core's own GUI | Windows | the focus job's live read, after the hold ends |

| Decision outside Core's running job | Facts | Seen in order? |
|---|---|---|
| None | | The GUI thread posts what it does and decides nothing about events. Ending the hold on a menu start is decided by the reducer, which sees the tells in the order the listener sent them. |

- **States:** `By::Held` carries its due time, so a hold with no end cannot be written. A second `Opening` while holding is a defect of the GUI, which opens one popup at a time (its lifecycle's `request_menu`): it is logged, and the hold keeps the first. An `Ended` with no hold is the menu start having ended it first, and does nothing.
- **Order:** the frame's tells are drained with the menu start, or after `Ended` or the deadline, kept by the pump's one state value. A menu start that arrives before the frame's focus would end the hold early and leave today's order; the recording shows the focus first (3.5 ms against 9.1 ms), and the 20 runs of check 3 count the order.
- **Threads:** the GUI thread posts. The reducer alone reads and writes the hold. No lock and no shared flag.
- **Lifetimes:** the hold lives from `Opening` to the first end. The deadline is the reducer's timer, dropped when the hold ends.
- **Failures:** the menu fails to pop (`pop_menu` returns false): `Ended` ends the hold. The GUI thread hangs inside the raise: the deadline ends the hold. The deadline is 100 ms, past the 9 ms the recording shows between the foreground and the menu start; the menu scenarios' 20 runs measure it. A held tell's reader ends, as any queued tell's does today.
- **Test tools:** Core's rig posts the inputs in any order, including a menu start before `Opening`. The live order, from the recording, is `Opening`, foreground, focus, menu start, `Ended`. The rig's tests use it, the replay of the menu scenarios' recordings checks the speech, and the deadline's test is the one order the rig makes that a recording does not show, kept for the hung GUI thread.

#### Speech per sequence

| Sequence | NVDA | Verbatim today | After |
|---|---|---|---|
| Verbatim+V or the tray, another program in front | "NVDA menu" | "Verbatim" cut, "Verbatim menu" | "Verbatim menu" |
| Verbatim's own window already in front | "NVDA menu" (its frame is not raised, `gui/__init__.py` 186 to 188) | "Verbatim menu" | unchanged |
| The menu fails to pop | nothing | "Verbatim" | nothing, or the frame as today if the deadline passes first; the GUI logs the failure |

#### Cost

For the refused cause, the hold delays every tell by the time to the menu start, 9 ms in the recording, and adds one wake-up of the reducer for each of the GUI's two inputs, and no ask or call; the frame's 2 asks and 19 calls go, since its focus is refused. "Verbatim menu" is spoken from the menu's focus as today; its latency does not change, since the frame's job no longer runs ahead of it. The two other causes add nothing on the speech path.

Both menu scenarios' snapshots lose "cut Verbatim". The parity entry "The hidden frame as the menu opens" (`docs/parity/system.md`) closes as NVDA's.

The hidden-frame marker (`crates/verbatim-gui/src/hidden_frame.rs`, `HIDDEN_FRAME_WINDOW_PROP`) has no reader in the rewrite: a grep finds its readers only in the old app's crates (`verbatim-core`, `verbatim-outpost`, `verbatim-listener`) and in `verbatim-win32`'s `window_is_hidden_frame`, `window_belongs_to_hidden_frame` and `window_facts`, which neither the rewrite's readers nor Core's shell call. The GUI is shared with the old app, which suppresses its frame by the marker and still runs every scenario not declared `reader rewrite`. So the marker, its constant and the old readers' checks are removed with the old app at its deletion (Claude, 2026-12-10); this build has no rewrite code of them to remove.

### 13.8 The harness's dumps and waits

On a wait for speech that runs out, the harness dumps Verbatim's process. On the rewrite, `verbatim_pid` is the guardian's (`crates/verbatim-e2e/src/scenario.rs` 1036 to 1041), whose state says nothing of the wait. For a rewrite run, `record_dumps` (3075 to 3114) dumps instead Core's process, `verbatim-core-rewrite.exe` (the image table `REWRITE`, 198 to 213), then the listener, then each outpost of the launch, within the dumps' shared time, a process skipped for time named by the existing line. The old app's dump is unchanged, since its `verbatim.exe` is its Core.

The waits become a bound per reader. `STEP_TIMEOUT` and `IDLE_TIMEOUT` (`crates/verbatim-e2e/src/speech.rs` 78 and 92) stay 75 s for the old app, with their check against its worst step, four focus read deadlines and a handling deadline. A rewrite run's are derived from every ask a step can make in sequence. Each of Core's jobs runs its asks as one chain under one handling deadline from the chain's start (`verbatim_model::HANDLING_DEADLINE`, 11 s; `Failure::PastDue`), and the drain carries the pump job's chain from its own start (`Cx::chain_from`, `machinery/cx.rs` 715; its due at `drain.rs` 398). So an MSAA step's worst is three chains in turn: the job running when its event arrives; the drain, whose window facts read, probe, object read and `focused_above` walk share one chain; and the drawn focus's job, whose line read is its chain: 33 s. A UI Automation focus's is the listener's checks, each request under `UIA_TRANSACTION_TIMEOUT`, 10 s, then the job running and its own job: 32 s. The rewrite's bound is 40 s, with compile-time checks that it exceeds three handling deadlines and the transaction timeout with two. It covers one job ahead of the step; a step queued behind more than one slow job is reported by the dump as what it is. Dickson's figure of 30 s holds two chains, not the job ahead, so it is raised and reported (section 13.13). The scenario's `Reader` chooses the bound, so no scenario waits by the other's, and a failure names the bound it waited.

### 13.9 Core's startup tests asserting speech

The startup tests (`crates/verbatim-core-rewrite/src/tests/startup.rs`) that commit a focus assert what is said, not only the commit or the ask: `an_msaa_window_has_its_client_objects_focus_chain_read` (188) answers the read and asserts the entered ancestors and the focus said; a new test of the desktop's list view item at child 3 asserts "Desktop list" then the item with its place, which fails on today's parent rule and passes with section 13.3's; the desktop return's and the fake focus's committing tests assert their speech the same way. Each expected line is derived from NVDA's rules over the read, as section 7's tables are.

### 13.10 The window-switch measurement

The foreground steps' cost per window switch (section 6.4: one shell work, a hop and two wakes) and section 13.2's added round trip are measured with `cargo xtask measure --reader rewrite` over `measure_focus_text_box` (`crates/verbatim-e2e/src/scenarios/measure.rs` 284 to 296), two Windows Forms text boxes brought forward by turns, which waits only for windows; release build, at most 20 runs, on the commit before the build and on the build. Figures per switch: the foreground event to the first sound, from the latency line; Core's asks and the calls into the application; Core's wake-ups; Core's processor time. The same session measures the dialog text's walk on the Open dialog and a message box, and a tree view's place on a large tree. A figure past a budget in `books/dev/src/reference/performance.md` is reported as an overrun; the window switch's event-to-sound figure joins that ledger as a speech-path cost, named by the run that gives it.

### 13.11 Tests, by item

From the rewrite's verification strategy: Core's rig for logic, the reader rules' scripted platform for the rules, the API matrix for what Windows does, and live end-to-end runs against NVDA's live reference for speech. The replay over recordings is a later build, so no replay is marked passing. Each test is first shown failing with its rule removed or broken, as named.

- Section 13.2, rig: the drain's ask for a foreground, an MSAA focus and a menu start holds no ancestors step, which fails on today's code; the last queued focus is the foreground's once its object read answers, and a UI Automation focus told then in its window joins behind it, the two committed in that order and said as the first row of the speech table, shown failing with the walk put back before the join; an MSAA focus not focused is taken only when the live walk finds a focused ancestor, and refused when the walk fails; a drawn focus's walk that reads no line commits by `read_no_line`'s arms at its turn; the narrow ordering rule runs once per commit tried for a drawn focus, again after a stale commit, and never for `focus_now`; a reader ended before the turn ends the job logged. Re-expressed with the walk answered at the job's turn: in `tests/drain.rs`, every test through `answers_object` (126) and `a_drained_focus_whose_walk_read_no_line_commits_it_alone` (669); in `tests/msaa.rs`, `an_msaa_focus_is_taken_only_if_it_or_an_ancestor_read_up_to_the_top_is_focused` (749), `the_probe_of_an_msaa_focuss_walk_is_written` (628) and `an_msaa_focuss_ancestors_are_kept_by_their_nodes` (649), with `an_msaa_focus_that_meets_the_line_held_reads_its_ancestors_states_live` (776) merged into the first, since the walk is always live; and the tests of `tests/startup.rs` and `tests/foreground.rs` that answer a walk. Live: `dialog_in_notepad` on the rewrite, at most 20 runs locally, each step's speech against NVDA's live reference, with the count of runs that repeat the title before and after.
- Section 13.3, scripted platform (`execute/steps_tests.rs`, `values_tests.rs`): a list view item at child 1's parent is the list at child 0, with no `accParent` call, beside `a_focus_on_a_list_at_child_0_is_read_as_its_focused_item`; an empty `accParent` goes on from the window above; the edit under a named combo box, directly and through a window object, has an empty name, and one under an unnamed combo box keeps its own; a simple child has no children; a sibling step is one `accNavigate`; a child window object is its window's object, and a child in another window tree is dropped; a UI Automation sibling that is its window's root changes API; `Multiline` for each class and style; the combo box, suggestion, progress bar (half to even, a range not 0 to 100, no range) and half-pressed rules; the tree item's role and value, and an outline item's integer value dropped. API matrix: `accNavigate` on a list box, a list view and a dialog's client; a multi-line edit's style.
- Section 13.4, scripted platform: a list view item's index and total; a tree item's level, index and total, and an old tree view whose child id is its item; none elsewhere. API matrix: `LVM_GETITEMCOUNT` and the tree view messages against real windows. Rig: "N of M" and "level 2" said, the level first only when it changed.
- Section 13.5, rig: `getDialogText`'s rules each at its boundary (an invisible child, a container descended, a focused descendant under a refused descent, the grouping and graphic rules, the label for the next object, a read-only multi-line edit left out), over trees built from a capture of the Open dialog and one of a message box made with `verbatim-event-record`; a dialog with its own description keeps it; the shortcut's split for "Alt+n", "Control+Shift+F1", a sequential shortcut and two shortcuts. Scripted platform: `descend` walks only matching nodes' children. Live: `dialog_in_notepad`'s Control+O step against NVDA's reference.
- Section 13.6, rig: an entered list says its shortcut and an entered group does not; the walk's set holds no value; each mapped reader of a line entry still gets its field. Shown failing with the shortcut read for every ancestor.
- Section 13.7: the live checks first; then the two menu scenarios live, each 20 times locally, with "Verbatim menu" alone in every run; rig: the hold's ends in the live order and its deadline, for the refused cause.
- Section 13.8, unit: the rewrite's bound and the old app's chosen by `Reader`, and the processes dumped for each. Shown failing with the guardian dumped.
- Section 13.9: the startup tests above, each shown failing with its spoken line changed.
- Section 13.10: the measurements, no test.

`books/dev/src/reference/test-coverage.md` gains or changes the rows of each item's feature.

### 13.12 Size against NVDA's lines

NVDA's lines for the behaviour, about 690:

- the foreground's order: none new, since `processForegroundWinEvent`, `processFocusNVDAEvent` and `shouldAllowIAccessibleFocusEvent` are counted in section 1;
- the reader rules: about 370 (`_get_parent` 15, `_get_name` 16, the MSAA relations 164, `EditBase`'s states and its choice 16, the combo box 15, the suggestion item 25, the progress bar 18, half pressed 6, the tree and outline items 11, UI Automation's relations 83);
- the place and level: about 60;
- the dialog's text: about 120; the shortcut's spelling: about 100;
- the narrower ancestor read: 8;
- the frame's popup: about 28.

The rewrite's, without tests, about 810: the foreground's order about 20 net, since `read_and_commit` replaces `gain_drawn` and `execute` and `Drawn` goes; the reader rules about 360, less Core's tree item override; the place and level about 110; the dialog's text about 180 with the walk's field, and the shortcut's spelling about 70; the narrower read about 55; the frame's popup about 10. That is about 1.2 times NVDA's lines (810 against 690). Outside the comparison: the harness's dumps and bounds, about 50 lines, and the startup tests. A figure to report, not a gate.

### 13.13 Decisions taken here

Each Claude's (2026-12-10), for Dickson to reverse:

- Every object NVDA queues as `gainFocus` after building it, not only a foreground, reads its line at its job's turn, so one function reads and commits a node (section 13.2).
- A reader ended between a drawn focus's drain and its turn says nothing, logged, and nothing restores the focus until a focus that is not a repeat: a difference from NVDA, recorded as pending in the parity ledger with both speeches (section 13.2, "A reader that ends before the job's turn").
- `Walk` gains `descend`, a field of an existing request (section 13.5).
- `Walk` gains `windows`, one enum `Windows { Raw, Cross { verdicts } }`, and `Descended` gains `probes`, fields of existing messages, so that the walk down crosses into a child window by its API, as NVDA's children do (section 13.5) (Claude, 2026-12-11).
- The window's style word replaces `system_menu` in the reader's `WindowFacts` (section 13.3).
- An entered list's shortcut is read in the walk's own ask by a role-dependent property, `ListShortcut` (section 13.6).
- The hidden-frame marker goes with the old app, not in this build (section 13.7).
- The end-to-end bound is per reader, the old app's kept until its deletion, and the rewrite's is 40 s, not the 30 s of the agreed scope, since a step's worst holds three chains of asks (section 13.8) (Dickson, 2026-12-10).

No item of "Who decides" comes up: the work stays in the processes and threads that run it today, the one change to Core's protocol is a field, and every speech change matches NVDA. Should the live runs show Escape's repeated title in the narrower window more often than NVDA's live reference does, the remedy, judging the foreground's rules again as its focus joins, is a difference from NVDA; it is reported with the counts rather than built.
