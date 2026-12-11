# Backends

Deliberate differences in how the MSAA, UIA and other accessibility backends are read and their events taken in.

### The UIA provider probe

NVDA asks `UiaHasServerSideProvider`, which connects to the window, and keeps its verdict for half a second, timed from before the probe; a cancelled probe counts as "no provider" ([The UIA client](../nvda/uia.md), "The per-window UIA decision").

Verbatim: each outpost alone probes its application's windows, with one raw `WM_GETOBJECT` for `UiaRootObjectId`, counting only the answer `0x10000` as a provider and waiting at most 3 seconds, because `UiaHasServerSideProvider` answered "no" falsely beside another process's queued remote operation and on new console and File Explorer windows ([the listener without connections](../../books/dev/src/explanation/design/listener-without-connections.md), decision 2). No connection to the window follows the probe, so a new File Explorer window gets no UI Automation connection at Verbatim's first sight of it. Core keeps each window's verdict for half a second from its probe's start, keyed by the window's handle as NVDA does, writing every probe it is told as the tell or answer carrying it arrives, and sends those standing with every walk, so a reader probes only a window with none standing; the listener also keeps its own probes for the half second, and a UI Automation focus is judged by the one its tell carries ([When a focus's window is judged](#when-a-focuss-window-is-judged)); a window that does not answer within 3 seconds is read through MSAA by the job that probed it, and its verdict, older than half a second when it arrives, stands for no later one.

What users hear: on a busy machine, an ancestor whose probe times out is read from its MSAA client where NVDA reads its UI Automation element, so it can be announced again or under another name.

**Approved** (Dickson, 2026-10-20, 2026-10-30 and 2026-11-27).

### When a focus's window is judged

NVDA judges whether a focus's window is UI Automation's once, as the event arrives and before it is queued: a UI Automation focus by `isNativeUIAElement` on its UI Automation thread (`UIAHandler/__init__.py` 887), an MSAA focus by `isUIAWindow` in `processFocusWinEvent` (`IAccessibleHandler/__init__.py` 577, before `queueEvent` at 782), each against the verdict standing then ([The UIA provider probe](#the-uia-provider-probe)).

Verbatim: a UI Automation focus is judged as its tell arrives, from the tell alone (`dropped_on_arrival`, `machinery/focus.rs`): its window's class, else the probe of that window the listener attached as it received the event, its standing one or a fresh one, as NVDA's check at receipt consults its cache or probes. One with no found window, or whose class decides nothing and which carries no probe, is not native, as NVDA's check answers "no provider" when its call fails; one that is not native is dropped there and never waits as a focus, so it ends no caret watch. An MSAA focus is judged at its job's first turn, NVDA's pump point (`IAccessibleHandler/__init__.py` 1019 to 1036): its window's class, else the verdict standing then, else a probe it asks for. Core's verdicts are the reducer's own record, keyed by window handle alone as NVDA's cache is, written as every tell and answer carrying a probe arrives, so the MSAA focus's job sees the probes of UI Automation tells that arrived before its turn, as NVDA's pump sees what its UI Automation thread cached.

Limit: two records hold window checks, the listener's, of its own checks alone, and Core's, of every check, the outposts' included. A UI Automation focus is judged by the check its tell carries, which can repeat a check an outpost has just made, and can disagree with that outpost's newer check of the same window inside the half second, where one of the two timed out: the UI Automation focus is then judged by the listener's check, and an MSAA focus by the verdict standing in Core's record at its job's first turn, else by the probe its job asks for, so the two focuses of one change can each be taken by a different check, where NVDA's one cache would judge both by its first answer. A probe made during a walk reaches Core only with the walk's whole answer, where NVDA's cache has it as soon as the probe returns. **Approved** as a limit (Dickson, 2026-12-09).

What users hear: as NVDA. A UI Automation focus whose window is not UI Automation's, told during a caret key's wait, no longer ends the wait, so the key's character or line is said, as NVDA says it; a focus whose listener's check found a provider is announced though another check of its window timed out just before, as "beta 2 of 4", as NVDA says it. They differ only when two checks of one window disagree inside its half second, as the limit says.

**Approved** to match NVDA (Dickson, 2026-12-08).

### UIA timeouts

NVDA leaves UI Automation's transaction timeout at its default of 20 seconds, and its flusher thread speaks a focus's full ancestry when an application resumes from any hang ([Main loop and watchdog](../nvda/main-loop-and-watchdog.md), "What a live capture shows").

Verbatim: the transaction timeout is 10 seconds (`UIA_TRANSACTION_TIMEOUT`), the connection timeout UIA's default of 2 seconds as in NVDA, and a focus read is bounded by its due time ([the listener without connections](../../books/dev/src/explanation/design/listener-without-connections.md), section 5).

What users hear: a hang longer than that due time right after a focus loses the focus, where NVDA speaks it when the hang ends.

**Approved** (Dickson, 2026-11-07).

### Focus elements an outpost cannot find

NVDA builds the focus object from the event's sender, in its own process, and never looks for it.

Verbatim: the event's element is in the focus listener's process and cannot cross to the outpost, so the outpost finds its own copy by the runtime ids of the chain the listener read, from the nearest window, for its subscriptions, text and navigation ([ADR 0001](../../books/dev/src/reference/adr/0001-focus.md), "The outpost's own element").

What users hear: an element that path does not reach, such as a Windows Terminal tab's focus element, which is in no tree, is announced from the listener's read, its changes are followed from its window until its own event brings the element, and review and navigation start from the nearest ancestor found, where NVDA's start from the element.

**Pending**: follows from the decisions of record for one outpost per application and the focus listener, in [Architecture](../../books/dev/src/explanation/architecture.md), D9 and D13; no ruling on the speech is recorded.

### A focus's ancestors read for at most two seconds

NVDA reads a focus's ancestors until they meet the previous focus's chain, and waits for them however long the application takes.

Verbatim: reads them the same way, but gives up after two seconds.

What users hear: when the ancestors take longer, the focus is announced without them, where NVDA announces it late with them.

**Pending**: built with no recorded decision.

### Two UIA events of one element in one flush

NVDA's UIA event limiter keeps one event per element and kind per flush. Of two such events it keeps the older one in its place: `queueEvent` (`nvdaHelper/local/UIAEventLimiter/rateLimitedEventHandler.cpp` 46 to 51) means to erase the older record, but erases through a reference into the map entry it has just overwritten with the newer record's position, so the newer record goes.

Verbatim: the focus listener keeps the newer one, at the newer position (`Waiting::merged`), as NVDA's code intends.

What users hear: of two changes of one element raised close together, Verbatim speaks the newer where NVDA can speak the older.

**Approved** (Dickson, 2026-11-28).

### The window a followed element's events are judged by

NVDA judges a UI Automation event by a window. For an event of its focus object, that is the window the object stored when it was made (`nvda/source/UIAHandler/__init__.py` 809 to 825 and 1011 to 1026). For any other sender, it finds the sender's nearest window afresh for each event (`getNearestWindowHandle`, 1383), on the callback's new wrapper of the element.

Verbatim matches NVDA: the focus's events are judged by the window stored when its follow opened, and every other sender's by its nearest window found again for each event, a read made off the event callback (Dickson, 2026-12-07). Until that is built (`docs/roadmap/skeleton.md`), the rewrite's readers judge every followed element by the window found when its follow opened.

### What ends an MSAA event run

NVDA's pump ends a run of focus and foreground events at any other event it accepts, including a menu end, a switch end and the generic changes (state, name, description, value, the selection events, alert, show, hide and the caret's), and drops MSAA change events from a window read through UIA only after its acceptance test (`IAccessibleHandler/__init__.py` 577, 1061 to 1092). It hooks events the listener never hooks (`internalWinEventHandler.py` 34 to 63).

Verbatim: Core's drain ports the run, and any accepted event that is neither an MSAA focus nor a foreground ends it (`crates/verbatim-core-rewrite/src/machinery/drain.rs`). Entries NVDA's pump never receives, such as UIA events, focus reads and Core's queries, neither join a run nor end it. Further:

- The listener tells Core only of the kinds Core's filters name: the MSAA focus, the foreground, menu start and end, popup start and end, switch end, desktop switch and the UIA focus (`tell_filters`, `crates/verbatim-core-rewrite/src/machinery/reducer.rs`). It drops the generic changes and an object's destroy after their reads, so none of them ends a run.
- The listener drops an event from a window Windows calls hung, but for a destroy, an end of a menu, a popup or the task switcher, a system caret and a desktop switch (`hang_tested`, `crates/verbatim-listener-logic-rewrite/src/lib.rs`).
- The listener does not hook the IA2 caret, document-load, attribute and page events, live region changes or scrolling start (`LISTENER_KINDS`, `crates/verbatim-reader-rules-rewrite/src/win_event.rs`).

What users hear: focus A, then a state change in the same foreground application, then focus B, within one pump. NVDA says "A, B", because the state change ends its run. Verbatim says "B", and A is skipped. No such sequence is captured from NVDA.

**Pending** (Claude, 2026-12-11): the generic changes are left out of Core's filters until the features that handle them are ported; until then they end no run.

### MSAA menu events in one flush

NVDA's limiter keeps its newest menu event in one slot for all four of its menu events, menu start and end and popup start and end (`MENU_EVENTIDS`, `orderedWinEventLimiter.py` 12 to 17; `_lastMenuEvent`, 76 to 78), and its one limiter covers every application.

Verbatim: an outpost's intake keeps a batch's newest popup start, per application.

What users hear: a popup start followed in one flush by a popup end, a menu end or a menu start of any application, or by another application's popup start, is announced by Verbatim and not by NVDA, whose slot keeps only the later event (`IAccessibleHandler/__init__.py` 1093 to 1103). Each needs two menu events within one flush, so they are rare.

**Approved** (Dickson, 2026-10-21).

### An MSAA object's parent when `accParent` gives none

NVDA's `accParent` answers `None` when the call fails, by a bare `except`, and when the parent it gives is not an `IAccessible` (`nvda/source/IAccessibleHandler/__init__.py` 472 to 490). For either, `IAccessible._get_parent` falls back to its window's parent (`nvda/source/NVDAObjects/IAccessible/__init__.py` 1242 to 1261), which is `GetAncestor(GA_PARENT)` (`nvda/source/NVDAObjects/window/__init__.py` 287 to 293).

Verbatim, in the rewrite's readers (`verbatim-core-rewrite`'s pipeline): an MSAA object whose parent is not an `IAccessible` is the top of its walk (`Parent::Top`, `crates/verbatim-reader-rules-rewrite/src/node.rs`), and a failed `accParent` fails the step. Neither falls back to the window's parent.

What users hear: for an object whose `accParent` fails or gives no `IAccessible`, NVDA goes on to the window's parent and the ancestors above it, while Verbatim stops there: fewer ancestors in a focus's context, and "No containing object" where NVDA moves to the parent window. No capture shows it yet.

**Pending**: a gap found on 2026-12-08, with no decision recorded.
