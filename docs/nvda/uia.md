# The UIA client

NVDA's UIA front end is `source/UIAHandler/__init__.py` (class
`UIAHandler`), with C++ assistance for event rate limiting
(`nvdaHelper/local/UIAEventLimiter/`). Its defining features: a dedicated
MTA thread, everything prefetched through one cache request, a
per-window "is UIA actually good here" decision, and aggressive event
filtering.

## Threading

All UIA client work happens on one dedicated thread, `MTAThread`
(`UIAHandler.MTAThreadFunc`): it calls
`CoInitializeEx(COINIT_MULTITHREADED)`, creates the `CUIAutomation8`
client object, registers every handler, and then services a small
internal queue; COM delivers event callbacks on UIA's own MTA worker
threads. Handler methods do fast filtering and then
`eventHandler.queueEvent(...)` to the main thread — no announcement
logic runs on UIA's threads. Where available (Windows 10 RS5, 1809), NVDA opts
into `CoalesceEvents` (duplicate-event batching in UIA itself) and
`ConnectionRecoveryBehavior` (UIA reconnects to crashed providers)
(`MTAThreadFunc`).

## Caching discipline

At startup the handler builds `baseCacheRequest` with the window
handle, control type, name, and the other properties every event
handler will need (`baseCachePropertyIDs`, which since commit
`6498abece`, #20608, includes `HasKeyboardFocus`), plus the Text
pattern (`MTAThreadFunc`); every event registration passes it, so each
event arrives with its element's core properties prefetched. Since the
same commit, an object built from an event sender records that its
element already caches those properties (`initialUIACachedPropertyIDs`
in `NVDAObjects/UIA/__init__.py`) and serves reads from that cache
instead of re-round-tripping, and `UIA.event_gainFocus` prefetches a
batch of further properties in one cache request
(`_focusPrefetchUIAPropertyIDs`, such as description, position in set,
value, and bounding rectangle, together with `_UIAStatesPropertyIDs`,
the properties the states are computed from). The one deliberate live
read: `shouldAllowUIAFocusEvent` asks `currentHasKeyboardFocus` rather
than the cached value (commit `3ca80a5fa`, #20764), because with the
richer cache a stale cached "has focus" let intermediate focus events
through (a container announced before the focused item in WeChat).
That read is the duplicate test: a UIA focus event is a repeat, and
dropped once the native-element check (`isNativeUIAElement`) has passed
and before the window is judged, when its element
compares equal (`CompareElements`, by runtime id) to the last focus NVDA
queued, from any application, and that element still reports
`HasKeyboardFocus` when read live; a comparison or read that fails lets
the event through. The last queued focus (`lastQueuedFocusObject`) is
set only for a focus NVDA queues, is replaced by every focus it queues,
MSAA's and a foreground change's included, and is compared only while
it is a UIA object. NVDA has no duplicate test across backends. Other
UIA events take the acceptance test in this order: whether the event is
the focus's, then the window's UIA test, then `shouldAcceptEvent` with
the nearest window (`getNearestWindowHandle`). The automation event
handler tests a text control's caret and text changes like any other
event; the notification and active-text-position handlers do not test
theirs, and the app module default drops a notification whose element
has no window. NVDA tells UIA's MSAA proxy not to raise, from
`WinEvent`s, the UIA events it subscribes to (`ignoreWinEventsMap`,
issue 7345); focus changes keep their mapping.
Tree walking and searches elsewhere in the UIA code build
purpose-specific cache requests. This is the
pattern NVDA relies on for latency; property access outside a cache is
treated as a bug to hunt.

## Event registration: global plus focus-local

Events NVDA consumes are split into two groups
(`globalEventHandlerGroupUIAEventIds` /
`localEventHandlerGroupUIAEventIds` and the property equivalents):

- The *global* group, registered tree-wide on the root element as one
  `EventHandlerGroup` (a Python-side `FakeEventHandlerGroup` emulates
  the grouping API where `IUIAutomation6` is missing). In selective
  mode it holds only three property changes, range value and the two
  drag-and-drop effects (`globalEventHandlerGroupUIAPropertyIds`), and
  the automation events live region changed, element selected, added
  to and removed from selection, menu opened, tooltip opened, window
  opened, system alert, layout invalidated, and drag start, cancel and
  complete (`globalEventHandlerGroupUIAEventIds`), plus notifications
  and active text position changed. Focus changed is registered
  separately and always, with `AddFocusChangedEventHandler`
  (`_registerGlobalEventHandlers`, `source/UIAHandler/__init__.py`,
  lines 241 to 289 and 592 to 640).
- The *local* group: every other property change NVDA maps, and the
  caret's text selection changed event, registered on the focused
  element and its ancestors (`TreeScope_Ancestors | TreeScope_Element`)
  and moved on every focus change; a second local group adds text
  changed for window classes and automation ids that need it
  (`_createLocalEventHandlerGroup`, lines 642 to 679). The move is
  queued to the MTA thread, which first checks with
  `GetFocusedElement` that the element still has the focus
  (`addLocalEventHandlerGroupToElement`, lines 697 to 739). This is
  NVDA's answer to the cost of tree-wide registrations for chatty
  events. The user-facing knob is the advanced setting "registration
  for UI Automation events and property changes"
  (`UIA.eventRegistration`: auto, selective, global; auto means
  selective on Windows 11 22H2 and later, `_shouldSelectivelyRegister`
  in `source/UIAHandler/utils.py`): *global* registers every mapped
  property and event, and text changed, tree-wide, the escape hatch
  for providers that mishandle focused-element registration at the
  cost of event-storm exposure.

## The C++ rate limiter

This is what the advanced setting "enhanced event processing"
(`UIA.enhancedEventProcessing`, a feature flag, default enabled)
gates: when on, all handlers are wrapped by a native rate-limiting
proxy created by `localLib.rateLimitedUIAEventHandler_create`
(`nvdaHelper/local/UIAEventLimiter/`) — UIA calls the C++ handler,
which coalesces/deduplicates bursts (per event type and runtime ID,
latest wins) on a background flushing thread before invoking the
Python handlers. Purpose: survive event storms (terminal output, busy
web apps) without paying the Python-side cost per event while the
main thread is busy. When off, UIA invokes the Python handlers
directly — the fallback if the C++ layer is suspected of dropping or
reordering something. This is the UIA counterpart of the MSAA ordered
winevent limiter.

## Handler-side filtering

Each handler (`IUIAutomationFocusChangedEventHandler_...`,
`IUIAutomationEventHandler_HandleAutomationEvent`,
`IUIAutomationPropertyChangedEventHandler_...`) applies, in order:
startup/shutdown guards; the hung-application check
(`_shouldSkipEventForHungWindow`, which drops the event when the
sender's cached window handle belongs to an application Windows
reports hung, and never fires for an element without a window handle
of its own; [Main loop and watchdog](main-loop-and-watchdog.md));
`isNativeUIAElement` — the element must come
from a window NVDA has *decided* is UIA (below), dropping events from
proxied-MSAA elements (those are MSAA's job) and from NVDA's own
process; and per-event special cases (for example, redundant
window-opened suppression, focus events on the desktop dropped). Events
surviving become NVDA events on `NVDAObjects.UIA` objects via
`eventHandler.queueEvent`.

## The per-window UIA decision

`isUIAWindow` / `_isUIAWindowHelper` is the heart of NVDA's mixed-stack
strategy — the function that decides, per window class, whether NVDA
treats a window through UIA or leaves it to MSAA/IA2:

1. Never for NVDA's own process.
2. Always for `goodUIAWindowClassNames` (`RAIL_WINDOW`,
   `Microsoft.UI.Content.DesktopChildSiteBridge`, and Windows
   Terminal's `CASCADIA_HOSTING_WINDOW_CLASS`, whose top-level window
   reports no server-side provider although its XAML island child
   does, #20448); app modules can force either way
   (`isGoodUIAWindow` / `isBadUIAWindow`).
3. Never for `badUIAWindowClassNames` — the documented scar tissue:
   Win32 common controls whose UIA proxies are worse than their MSAA
   (`SysTreeView32`, `ComboBox`, `Edit`, rich edit variants, progress
   bars, `Button`, …), the IME candidate window (UIA events fight the
   MSAA composition support), Foxit ([#8944](https://github.com/nvaccess/nvda/issues/8944)), and all the Mozilla window
   classes — "IA2 is still better for web content in screen readers
   for now."
4. Office `NetUIHWND` (ribbon) windows: non-UIA for Office ≤ 2013
   (event bugs), UIA for 2016+.
5. Otherwise, ask Windows: `UiaHasServerSideProvider(hwnd)` — a
   blocking cross-process call, run through
   `watchdog.cancellableExecute` because it freezes on hung apps.
6. Even with a native provider: Word documents use UIA only per
   `shouldUseUIAInMSWord` (lines 298 to 327): always when the user
   asks for always or NVDA cannot inject; otherwise, under the
   default "where suitable", only on Windows 11 with Office
   16.0.15000 or later, older Office builds having unworkable UIA
   ([Office through COM](office-com.md)). Excel `EXCEL7` prefers the
   object model whenever in-process injection succeeded, unless
   `useInMSExcelWhenAvailable` is on (lines 1302 to 1320).

The verdict is cached for 500 ms. `UiaHasServerSideProvider` reports no
provider when the window does not answer in time (three seconds for
Windows 11 Notepad's text control while Notepad was starting, measured
on 2026-10-03). From the source, NVDA takes that no as the answer for
the call that asked, and, as the cache entry is timed from before the
call, probes again at the window's next event of any kind, so it would
read the focus through MSAA ("edit") until then; the
spoken "edit" was inferred from the source and never captured, because
the NVDA captures of 2026-10-16 (60 Notepad and 60 Windows Terminal
openings) never produced a slow probe. NVDA leaves UIA's own provider
timeout at its default of two seconds, after which reading a starting
Notepad's focused element returns UIA's stand-in for the window, a
nameless edit.

The user-facing knobs for this referee live in the `[UIA]` config
section (advanced settings): `enabled` (the master switch),
`allowInMSWord` (the four-way above), `useInMSExcelWhenAvailable`,
`allowInChromium` (default / only when necessary / yes / no — the
per-engine override for Chromium's dual IA2/UIA exposure), and
`winConsoleImplementation` (auto / legacy / UIA — which console era
NVDA uses; [Editable text and terminals](editable-text-and-terminals.md)).
These settings exist because the referee's defaults are fidelity
bets that occasionally lose on specific app versions; each knob is
the user-visible escape hatch for one bet.

The net effect to remember: *NVDA runs MSAA/IA2 and UIA simultaneously,
per window*, with this function as the referee, and its defaults encode
years of per-control fidelity comparisons.

## Remoted UIA trees: Application Guard

Windows Defender Application Guard (WDAG/MDAG) ran Edge (and Office
documents) inside a lightweight Hyper-V container, with the UI
projected to the host as an RDP RemoteApp window. Accessibility
crossed the VM boundary one way only: **Windows forwarded the guest's
entire UIA tree through the host-side projection process** — nothing
else (no MSAA, no injection, no window hierarchy) crosses. The
forwarding rewrote each element's `processID` to the local host
process (`hvsirdpclient`), but left `nativeWindowHandle` as *guest*
window handles, invalid on the host, and the remote tree was not
parented into the local desktop tree.

NVDA's accommodations (added in nvaccess/nvda PR
[#7600](https://github.com/nvaccess/nvda/pull/7600), still in
`UIAHandler/__init__.py` at the pinned commit): the constants
`WDAG_PROCESS_NAME = "hvsirdpclient"` and
`WDAG_WINDOW_CLASS_NAME = "RAIL_WINDOW"`; the RAIL window is forced
UIA-native ("always native UIA, even if it doesn't report as such" —
the projection window exposes no server-side provider to the probe);
and `getNearestWindowHandle` special-cases WDAG elements — "treated
as being from a remote machine" per its comment — substituting the
*active local RAIL window* for the useless guest handles, so
everything downstream keyed on window handles keeps working. Office
inside Application Guard additionally loses the COM object model
(the cross-VM channel is UIA only), so the Word code falls back to
UIA throughout (`NVDAObjects/window/winword.py` comments;
[Office through COM](office-com.md)).

Status and why this stays documented: MDAG is deprecated and removed
from Windows 11 24H2, so the feature itself is fading — but the
*shape* recurs: any remoted or containerized UI (cloud PC app
streaming, RemoteApp, future isolation tech) presents exactly this
profile — a full-fidelity UIA tree whose process and window
identities are locally meaningless. A client that hard-assumes
window handles are dereferenceable (class-name arbitration, window
hierarchy navigation, per-window verdict caches) needs a
treat-as-remote pathway like NVDA's to survive it.

## Element wrapping

`NVDAObjects.UIA.UIA` wraps an element plus its cache; overlay
selection keys off control type, class name, and UIA properties
(automation ID, framework ID). Identity is the runtime ID array.
Navigation uses tree walkers with the control view by default. UIA
`notification` events map to `event_UIA_notification` with the
activity ID, notification kind, and display string — the modern app
announcement channel. Text is served by `UIATextInfo`
(`source/UIAHandler/utils.py` and `NVDAObjects/UIA`), a *range-based*
(not offsets-based) TextInfo built on the Text pattern
([TextInfo](text-infos.md)). The text pattern is fetched live and kept
for the object's life, and every focus event makes a new object
(`_get_UIATextPattern` and `_get_TextInfo`,
`NVDAObjects/UIA/__init__.py` lines 1766 to 1772 and 1802 to 1804). An
object without a text pattern has no navigable text, so its value is
spoken in place of its line (`_get__hasNavigableText`,
`NVDAObjects/__init__.py` lines 1590 to 1603; `getObjectSpeech`,
`speech/speech.py` lines 870 to 917). UIA reports a provider that fails
the pattern request exactly as one with no pattern. When an object has a
pattern but its text cannot be read at all, the read raises and nothing
more of the focus is spoken.

A selection container's selection is read through `SelectionPattern2`
where the provider has it: its `ItemCount` drives the rule that leaves
"selected" unsaid on a focused selectable item that is the only one
selected, and Excel's first and last selected cells come from it. A
provider without the pattern, or a selection container that raises
(Qt) or is null (Outlook's attachment list), counts as no selection,
without cutting the focus's speech short.
