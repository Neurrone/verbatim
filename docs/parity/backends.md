# Backends

Deliberate differences in how the MSAA, UIA and other accessibility backends are read and their events taken in.

### The UIA provider probe

NVDA asks `UiaHasServerSideProvider`, which connects to the window, and keeps its verdict for half a second, timed from before the probe; a cancelled probe counts as "no provider" ([The UIA client](../nvda/uia.md), "The per-window UIA decision").

Verbatim: each outpost alone probes its application's windows, with one raw `WM_GETOBJECT` for `UiaRootObjectId`, counting only the answer `0x10000` as a provider and waiting at most 3 seconds, unless a rule that names the program's version decides the window, whose answer the probe then gives with no message sent. It is one raw message because `UiaHasServerSideProvider` answered "no" falsely beside another process's queued remote operation and on new console and File Explorer windows ([the listener without connections](https://github.com/Neurrone/verbatim/blob/legacy/books/dev/src/explanation/design/listener-without-connections.md), decision 2). No connection to the window follows the probe, so a new File Explorer window gets no UI Automation connection at Verbatim's first sight of it. Core keeps each window's verdict for half a second from its probe's start, keyed by the window's handle as NVDA does, writing every probe it is told as the tell or answer carrying it arrives, and sends those standing with every walk, so a reader probes only a window with none standing; the listener also keeps its own probes for the half second, and a UI Automation focus is judged by the one its tell carries ([When a focus's window is judged](#when-a-focuss-window-is-judged)); a window that does not answer within 3 seconds is read through MSAA by the job that probed it, and its verdict, older than half a second when it arrives, stands for no later one.

What users hear: on a busy machine, an ancestor whose probe times out is read from its MSAA client where NVDA reads its UI Automation element, so it can be announced again or under another name.

**Approved**.

### When a focus's window is judged

NVDA judges whether a focus's window is UI Automation's once, as the event arrives and before it is queued: a UI Automation focus by `isNativeUIAElement` on its UI Automation thread (`UIAHandler/__init__.py` 887), an MSAA focus by `isUIAWindow` in `processFocusWinEvent` (`IAccessibleHandler/__init__.py` 577, before `queueEvent` at 782), each against the verdict standing then ([The UIA provider probe](#the-uia-provider-probe)).

Verbatim: a UI Automation focus is judged as its tell arrives, from the tell alone (`native`, `machinery/focus/last_queued_focus/arrival.rs`): the rules on its window, else the probe of that window, or the answer there of a rule that names the program's version, which the listener attached as it received the event, its standing one or a fresh one, as NVDA's check at receipt consults its cache or probes. One with no found window, or which no rule decides and which carries no probe, is not native, as NVDA's check answers "no provider" when its call fails; one that is not native is dropped there and never waits as a focus, so it ends no caret key's wait. An MSAA focus is judged at its job's first turn, NVDA's pump point (`IAccessibleHandler/__init__.py` 1019 to 1036): the rules on its window, else the verdict standing then, else a probe it asks for. Core's verdicts are the reducer's own record, keyed by window handle alone as NVDA's cache is, written as every tell and answer carrying a probe arrives, so the MSAA focus's job sees the probes of UI Automation tells that arrived before its turn, as NVDA's pump sees what its UI Automation thread cached.

Limit: two records hold window checks, the listener's, of its own checks alone, and Core's, of every check, the outposts' included. A UI Automation focus is judged by the check its tell carries, which can repeat a check an outpost has just made, and can disagree with that outpost's newer check of the same window inside the half second, where one of the two timed out, or alone failed to read the program's version that a rule names, or was made by the rules before a reload (the last two Claude, 2026-12-30): the UI Automation focus is then judged by the listener's check, and an MSAA focus by the verdict standing in Core's record at its job's first turn, else by the probe its job asks for, so the two focuses of one change can each be taken by a different check, where NVDA's one cache would judge both by its first answer. A probe made during a walk reaches Core only with the walk's whole answer, where NVDA's cache has it as soon as the probe returns. **Approved** as a limit.

What users hear: as NVDA. A UI Automation focus whose window is not UI Automation's, told during a caret key's wait, no longer ends the wait, so the key's character or line is said, as NVDA says it; a focus whose listener's check found a provider is announced though another check of its window timed out just before, as "beta 2 of 4", as NVDA says it. They differ only when two checks of one window disagree inside its half second, as the limit says.

**Approved** to match NVDA.

### UIA timeouts

NVDA leaves UI Automation's transaction timeout at its default of 20 seconds, and its flusher thread speaks a focus's full ancestry when an application resumes from any hang ([Main loop and watchdog](../nvda/main-loop-and-watchdog.md), "What a live capture shows").

Verbatim: the transaction timeout is 10 seconds (`UIA_TRANSACTION_TIMEOUT`), the connection timeout UIA's default of 2 seconds as in NVDA, and a focus read is bounded by its due time ([the listener without connections](https://github.com/Neurrone/verbatim/blob/legacy/books/dev/src/explanation/design/listener-without-connections.md), section 5).

What users hear: a hang longer than that due time right after a focus loses the focus, where NVDA speaks it when the hang ends.

**Approved**.

### Focus elements an outpost cannot find

NVDA builds the focus object from the event's sender, in its own process, and never looks for it.

Verbatim: the event's element is in the focus listener's process and cannot cross to the outpost, so the outpost finds its own copy for its subscriptions, text and navigation. It takes the application's focused element, or else the element of the event's own window, when its runtime id is the event's. The search below the nearest window by the runtime ids the listener read is not built ([ADR 0001](../../books/dev/src/reference/adr/0001-focus.md), "The outpost's own element").

What users hear: an element inside a larger window that neither read gives, as when the focus has moved on before the first, is announced from the listener's read without its text, and its caret keys are not spoken. Review and navigation start from the nearest ancestor found, where NVDA's start from the element.

**Approved** (Dickson, 2026-12-28) until [the focus phase](../roadmap/focus.md) builds that search. An element a real program still hides from it, being in no tree, comes back to Dickson as an entry of its own.

### A focus whose ancestors take longer than 11 seconds

NVDA reads a focus's ancestors until they meet the previous focus's chain. Its watchdog cancels the main thread's COM calls once the thread has made no progress for 10 seconds, or for half a second when the focus is in another window (`nvda/source/watchdog.py` 133 to 240), counting afresh at each ancestor it compares (`nvda/source/api.py` 127). A cancelled call raises `CallCancelled` (`nvda/source/monkeyPatches/comtypesMonkeyPatches.py` 37 to 40). `accParent` catches it, as every error, and answers that there is no parent (`nvda/source/IAccessibleHandler/__init__.py` 472 to 490), so the walk goes on from the parent window (`nvda/source/NVDAObjects/IAccessible/__init__.py` 1242 to 1261). Where no one catches it, as in the read of a name, which catches `COMError` alone (961 to 975), it ends the focus's event with nothing said (`nvda/source/eventHandler.py`, `executeEvent`). A UI Automation call is not cancelled so (`uia-facts/nothing-cancels-a-uia-call/`), and NVDA waits for its answer or UI Automation's own timeout.

Verbatim, in the rewrite's Core: reads them the same way, but every request the focus's job makes before it commits the focus shares one due time, 11 seconds from the job's first (`HANDLING_DEADLINE`). Past it the job is given up and the focus is not committed. What is read after the commit is described in [the focus announcement](focus-announcement.md), "Dialog text, which NVDA reads on entering a dialog".

What users hear: when the ancestors take longer, nothing of that focus. NVDA announces the focus late, when its calls answer or when its watchdog cancels only calls for an MSAA parent, whose ancestors it then lacks. It says nothing when the call cancelled is one that it does not catch. Nothing is said until [the recovery from hung programs](../roadmap/resilience.md#hung-and-flooding-applications) is built (Dickson, 2027-01-01).

**Approved** (Dickson, 2026-12-16; with this text, 2027-01-02).

### Two UIA events of one element in one flush

NVDA's UIA event limiter keeps one event per element and kind per flush. Of two such events it keeps the older one in its place: `queueEvent` (`nvdaHelper/local/UIAEventLimiter/rateLimitedEventHandler.cpp` 46 to 51) means to erase the older record, but erases through a reference into the map entry it has just overwritten with the newer record's position, so the newer record goes.

Verbatim: the focus listener keeps the newer one, at the newer position (`Waiting::merged`), as NVDA's code intends.

What users hear: of two changes of one element raised close together, Verbatim speaks the newer where NVDA can speak the older.

**Approved**.

### The window a followed element's events are judged by

NVDA judges a UI Automation event by a window. For an event of its focus object, that is the window the object stored when it was made (`nvda/source/UIAHandler/__init__.py` 809 to 825 and 1011 to 1026). For any other sender, it finds the sender's nearest window afresh for each event (`getNearestWindowHandle`, 1383), on the callback's new wrapper of the element.

Verbatim matches NVDA: the focus's events are judged by the window stored when its follow opened, and every other sender's by its nearest window found again for each event, a read made off the event callback. The rewrite's outposts follow the focus alone, so any other sender's event comes by the listener's desktop-wide registrations, whose check finds that window.

### What ends an MSAA event run

NVDA's pump ends a run of focus and foreground events at any other event it accepts, including a menu end, a switch end and the generic changes (state, name, description, value, the selection events, alert, show, hide and the caret's), and drops MSAA change events from a window read through UIA only after its acceptance test (`IAccessibleHandler/__init__.py` 577, 1061 to 1092). It hooks events the listener never hooks (`internalWinEventHandler.py` 34 to 63).

Verbatim matches NVDA: Core's drain ports the run, and any accepted event that is neither an MSAA focus nor a foreground ends it (`crates/deterministic/verbatim-core/src/machinery/commands_and_events/msaa_events.rs`). The listener's hook hands its root every kind NVDA's pump hooks, after those of NVDA's callback drops that need no class (`listened`, `crates/deterministic/verbatim-reader-process/src/win_event.rs`), and the root tells Core each that no built-in rule refuses, and the drain makes the reads, the hung window's drop and the UI Automation window's drop in NVDA's order. Entries NVDA's pump never receives, such as UIA events, focus reads and Core's queries, neither join a run nor end it.

What users hear: focus A, then a state change in the same foreground application, then focus B, within one pump: "A, B", as NVDA.

### A parent that cannot be read

Where an object's parent cannot be had from the application, NVDA goes on by window, to the parent window `GetAncestor(GA_PARENT)` gives (`nvda/source/NVDAObjects/window/__init__.py` 287 to 293): when `accParent` fails or gives no `IAccessible` (`nvda/source/IAccessibleHandler/__init__.py` 472 to 490, `nvda/source/NVDAObjects/IAccessible/__init__.py` 1242 to 1261), and when UI Automation fails to give a parent or gives none (`nvda/source/NVDAObjects/UIA/__init__.py` 2136 to 2145). A window whose MSAA object cannot be fetched is a plain `Window` (`nvda/source/NVDAObjects/__init__.py` 262 to 270), said by its title when it has one, and the windows above it follow.

Verbatim's readers do the same (`Finder::above` and `Finder::step_up`, `crates/deterministic/verbatim-reading/src/node/relations.rs`), with these differences:

- An application that does not answer in time is asked nothing more, so the walk ends there. NVDA takes UI Automation's time-out as any failure, and goes on by window. What users hear: the containers read before it, and not those above.
- An MSAA parent that names no window is left out, and the walk goes on by window. NVDA first takes the window at the parent's location on the screen (`nvda/source/NVDAObjects/IAccessible/__init__.py` 813 to 819), so it can say that parent; but where another window covers that place, it takes the wrong one. To be built when a real program shows NVDA saying something useful by it.
- A window above read through UI Automation whose own element cannot be fetched ends the walk. NVDA's call for it is unguarded (`nvda/source/NVDAObjects/UIA/__init__.py` 1554 to 1557), so the focus event fails before anything is said. What users hear: the focus and the containers below that window, where NVDA says nothing.
- A walk that fails in another call than one for a parent, as when a window's object cannot be fetched to compare with (`Finder::met`, `crates/deterministic/verbatim-reading/src/node.rs`), loses the containers it had read. NVDA compares with objects it holds and goes on. What users hear: the focus without its containers, which the next focus there can say. **Approved** for now (Dickson, 2027-01-02).

However a walk fails, a focus in a child window of the window that held the last one is no change of window, so older speech that is still current goes on and the window in front is not read again. NVDA is the same: going on by window, its walk meets the last focus's ancestors above the desktop (`nvda/source/api.py` 111 to 147, `nvda/source/eventHandler.py` 402 to 413). For a control of the top-level window itself, the desktop is next in both, and older speech is stopped.

No capture shows these.

**Approved** (Dickson, 2026-12-27), but for the one approved apart, above.

### An edit field whose parent does not answer

An edit field in a combo box that has a name has none of its own, so the name of an MSAA edit field is read after its parent. NVDA reads the parent first (`nvda/source/NVDAObjects/IAccessible/__init__.py` 961 to 971). When the application hangs in that call, NVDA's watchdog cancels it, and `accParent` takes the error as no parent (`nvda/source/IAccessibleHandler/__init__.py` 472 to 490). NVDA then goes on by window, and reads the field's own name unless a named combo box is there. If that read is cancelled too, the focus's event ends with nothing said, since the read catches `COMError` and not `CallCancelled` (`nvda/source/NVDAObjects/IAccessible/__init__.py` 973 to 976, `nvda/source/monkeyPatches/comtypesMonkeyPatches.py` 37 to 40).

Verbatim does the same for a parent that fails at once (`in_named_combo_box`, `crates/deterministic/verbatim-reading/src/facts/name.rs`). A parent call that is cancelled ends the read of the name, as it ends the walk in "A parent that cannot be read", since a call is cancelled only once its worker has been given up.

| Case | NVDA | Verbatim |
|---|---|---|
| Focus on an edit field named Search, in no combo box, whose application leaves the call for its parent unanswered for over 11 seconds, and then answers | "Search edit", late | nothing |
| The same, and the application goes on hanging | nothing | nothing |

Verbatim says nothing in the first case because its time for the focus has passed, as "A focus whose ancestors take longer than 11 seconds" has it. Going on by window would change only what the abandoned worker asks, which nobody hears.

**Pending** (Claude, 2027-01-02): Dickson rules; recommended, since a hung application is asked nothing more and nothing heard would change. Both sides are read in the source and not heard.

### Which correction wins, and which hooks a refusal stops

NVDA lets global plugins change an object after the application module has (`NVDAObjects/__init__.py`), and calls each handler of an event until one does not pass it on.

Verbatim: not built. The more specific module will win: an extension installed for one application comes after one for every application. A `refuse` rule from any module will stop the event before any hook, those NVDA would still call included.

What users hear: with no extension installed, no difference. With two that correct the same property, NVDA says the global plugin's text and Verbatim the application extension's.

**Approved** (Dickson, 2026-12-28).

### Class names wrapped by Windows Forms or ATL

NVDA takes a control's real class from the wrapped name by two patterns (`NVDAObjects/window/__init__.py` 25, 26, 338 to 356).

Verbatim: the rules `windows-forms-class` and `atl-class` also unwrap a name with other characters than digits after `WindowsForms`, and one holding a line break.

What users hear: a control with such a name is read by NVDA as a plain window and by Verbatim as its inner class. No program with one is known. [The rules of extensions](../design/extension-rules.md), "Wrapped class names", has the comparison.

**Approved** (Dickson, 2026-12-28).
