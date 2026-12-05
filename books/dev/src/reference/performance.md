# Performance: the operation ledger

How fast Verbatim answers depends mostly on how many times it waits for
another process. A call into an application's process is a round trip
through that application's message loop, and a busy application makes
every one slow, so the number of such calls is the cost that matters and
the one Verbatim controls. Call counts do not vary between runs, so CI
enforces them exactly; times vary, so they are judged against a floor
measured in the same run.

The ledger records costs on the event or speech path and costs measured
to be slow: calls into other processes, wake-ups, waits, timers and
locks, work that grows with the application, and work that takes
milliseconds. A command's own calls are pinned by a call-count test
(`crates/mockapp/tests/call_counts.rs`), not written here. A single
allocation, a type's size or a local call of microseconds is not
recorded.

- `crates/mockapp/tests/call_counts.rs` pins every operation's calls by
  kind and its failed cached reads (a cached read of a property or
  pattern the cache request did not hold, which costs no call but makes
  UI Automation raise an error inside itself,
  `books/dev/src/explanation/design/uia-shapes.md`). No pinned operation makes a failed
  cached read. What mockapp's providers answer is checked only where it
  is the behaviour under test: the messages a window across the process
  boundary receives, the raw probe, a dialog's title bar, and a
  subscription's move to the element it already follows.
- `crates/mockapp/tests/instruction_limit.rs` pins remote programs'
  instruction counts.
- An exact count is a ratchet: a change that adds a call fails CI, and a
  change that removes one lowers the number in the test. An entry below
  names the test that pins its operation and gives the minimum and the
  reasoning, never the count. A provider cannot tell its callers apart, so each ratchet
  test runs alone in a process on a desktop of its own
  (`books/dev/src/reference/crates/mockapp.md`).

Every other figure is a measurement and gives its build and conditions,
and its date where that matters to reading it. "This machine" is the
development machine: x64, a QEMU virtual machine with 12 virtual
processors of an AMD Ryzen 7 5700G and 16 GB of memory under Proxmox,
running Windows 11 Pro 25H2, build 26200. Its display adapter, a VirtIO
display-only driver, has no 3D acceleration, so the Desktop Window
Manager composes on the processor.

## What counts as a call

A call counts when it reaches the application's process. There are three
kinds, counted separately (`verbatim_model::CallKind`):

- A UIA call: a UI Automation client method the application's provider
  answers: the fetches (`GetFocusedElementBuildCache`,
  `ElementFromHandleBuildCache`, `FindFirstBuildCache`,
  `BuildUpdatedCache`), a tree walker's `*BuildCache` steps,
  `NormalizeElementBuildCache`, `CurrentControllerFor`,
  `GetCurrentPattern`, and a pattern's methods. A text pattern's and a
  text range's methods are one each, since a range is a provider object
  in the application, so even copying one is a round trip. Each `Execute`
  of a remote operations program is one; importing its elements and
  asking which instructions are supported are local.
- An MSAA call: an `IAccessible` method, `IAccIdentity`'s identity
  string, the acquisitions `AccessibleObjectFromEvent`,
  `AccessibleObjectFromWindow`, `AccessibleChildren` and
  `WindowFromAccessibleObject`, and a `QueryInterface` for any interface
  but `IUnknown` on an object from the application.
- A window message answered by the application's window procedure: the
  arbitration probe (one `WM_GETOBJECT` with wParam 0, the outposts' and
  the listener's alike, where `UiaHasServerSideProvider`, which Verbatim
  does not call, sends two and connects), a list view's or tree view's
  `LVM_` and `TVM_` messages, and an edit control's `EM_` messages and
  `WM_GETTEXT`. Writing a rich edit control's structures into the
  application's memory (`VirtualAllocEx`, `WriteProcessMemory`,
  `ReadProcessMemory`) is a call into the kernel and is not counted.

UIA calls that connect to a window by its handle (`ElementFromHandle`,
`ElementFromHandleBuildCache` and `GetFocusedElementBuildCache`) are also
counted apart as connections (`CallCounts::connections`), each still
once under its kind. The probe is not one: an outpost's probe that finds
a provider is the raw probe alone, and no connection follows
(`an_outposts_probe_that_finds_a_provider_makes_no_connection`). The
focus listener makes no connection
(`books/dev/src/explanation/design/listener-without-connections.md`, section 2;
`the_listener_makes_no_connection`).

The rules for the edge cases, each with its reason:

- One API call counts once, however many round trips it makes inside,
  because the count is what Verbatim decides.
- `QueryInterface` for anything but `IUnknown` counts every time, because
  COM answers it from its proxy or with a round trip and Verbatim cannot
  tell which; `IUnknown` is always local.
- Local work is not counted: cached reads, `GetRuntimeId`, creating a
  client, cache request, condition or tree walker, setting a timeout,
  reading an element array, agile references, and the window functions
  that read the window manager's state rather than the application's
  message loop (`IsWindow`, `GetClassName`, `GetAncestor`, `GetWindow`,
  `GetWindowThreadProcessId`, `IsWindowVisible`, `IsChild`,
  `GetGUIThreadInfo`, `InternalGetWindowText`).
- Reference counting is not counted, because COM batches it outside
  Verbatim's control.
- Event subscriptions are not counted, because they run on their own
  threads and belong to no one event.

`verbatim-uia` and `verbatim-ia2` count calls per thread at the call. An
outpost's worker is the only thread that calls into the application, so
its count is exactly its current entry's. A dialog's
text is gathered on the worker's own client, its calls counted with the
rest of its program's.

Every counted call an outpost's worker makes first consults its call gate
(`verbatim_win32::calls`), which takes the worker's charge's lock, as
naming the program's window does, and refuses only an abandoned worker's
calls; the outpost makes no hang check of its own before a call. No call
into an application and no wake-up is added.

Core's shell checks a request's window live before sending it and every
half second for each request out and each window Core watches for
recovery (`verbatim-app`'s `hang_check`): the ghost mapping, `IsWindow`,
the ghost lookup and `IsHungAppWindow`, all local. Measured 2026-11-16,
release, over 13 visible top-level windows: one check at the median 1.3
µs, at the 99th percentile 2.0 µs, at most 48 µs; a round of five
windows at the median 6.2 µs, at the 99th percentile 11.1 µs. The round
adds no wake-up of its own: it rides Core's half-second due time, armed
only while a request is out or a window is watched.

UIA's connection timeout is 2 seconds and its transaction timeout 10 in
every Verbatim process (`verbatim_uia::UIA_CONNECTION_TIMEOUT` and
`UIA_TRANSACTION_TIMEOUT`); only an unanswered call is affected.

## Cold and steady state

- Cold: the first focus in a window after its outpost started. The
  window's backend has no verdict yet, so it is probed, and there is no
  previous focus, so the ancestor walk goes to the root.
- Steady state, also called warm: a focus in a window already
  arbitrated, after a focus whose ancestors are kept; the walk stops at
  the first ancestor already held. Moving within one group or one list is
  the steady state.

## Cancelled traces

A trace is cancelled when the outpost handles its entry and publishes
nothing: a focus whose element no longer has the keyboard focus, a focus
in a window the other backend owns, an MSAA focus where nothing has the
focused state, an older focus superseded in its run, or a request Core
stopped waiting for. The ledger counts completed traces
only.

- A cancelled trace's calls, and calls made after an entry's last
  publish, are logged at debug level on the worker's "handled" line (the
  `unpublished` field) with the trace id, never shown in the latency
  ledger and never added to the next entry's count.
- A request Core stopped waiting for has its late answer dropped by
  number, and its counts with it. A request withdrawn before it started
  made none.
- A run of several focus candidates is tried newest first, one request
  per candidate ([How focus works](../explanation/design/focus.md)). A
  candidate Core refuses from its stored facts costs no request. A
  candidate refused after its read costs one more crossing to its
  outpost and back: 1.0 to 1.5 ms, and 3.0 ms once, when the outpost's
  worker had events queued, measured with the outpost logging at debug;
  Core's turn is 0.20 to 0.27 ms of it, the rest the pipes and the
  outpost's queue. It also costs one wake each of Core and the outpost's
  worker. Its calls into the application are those the read would have
  made anyway. Each request counts its own calls.

## The floor and the ratio

- An operation's floor is its minimum call count from this ledger times
  the cost of one cross-process call, calibrated against the same
  application in the same run.
- The ratio is the measured outpost read time divided by the floor. Near
  one, the time went to unavoidable round trips; a large ratio means
  extra calls, calls slower than a round trip (a fetch that builds a large
  cache), or work between calls.
- The end-to-end suite calibrates against each scenario's target and
  reports each stage as a ratio, saved with its artifacts. It is a report,
  not a gate.

## verbatim.exe's relay

Every fact the listener sees and every request Core makes passes through
verbatim.exe. Budget: verbatim.exe's own share at most 1 to 2 ms,
and its added hop no worse than the platform's floor for crossing
processes, every exception attributed.

- The reducer parses every outpost frame on its own thread, whatever its
  size, with no wake-up of its own: a few microseconds for the common
  messages. A terminal read's answer carries its text and colours in the
  frame's raw section (`docs/design/communication.md`, section 4.2), so a
  whole-document read of 9,031 rows takes 0.07 to 0.09 ms for 0.29 MB of
  Latin text and 0.09 to 0.13 ms for 0.36 MB of Cyrillic, and an ordinary
  read with its screen's 30 rows of 120 colour runs 0.03 to 0.04 ms
  (release, parsing alone, mean of 50, six runs of the ignored
  `measure_conversion`, measured 2026-11-17); keys and other outposts'
  frames posted after it wait for it.
- The relay's owner thread copies each outpost frame it hands on out of
  the reader's buffer, the frame having been lent: a 4.0 MB frame, a
  terminal's whole document over a buffer of the console's greatest
  height, takes 0.35 to 0.41 ms (release, the heap's pages reused, median
  of 31, two runs, 2026-11-01), and fresh pages add about 0.12 ms a
  megabyte. verbatim.exe holds the frame twice, 4.0 MB more, from the copy
  until the reader gives its buffer back as the frame's turn ends.
- A fact held while its outpost starts is reported as "waiting for the
  outpost to start". An application's outpost is usually a spare started
  ahead of need ([ADR 0001](adr/0001-focus.md), "Spare outposts"), so the wait
  is the assignment and the hook, a P50 of 1.4 to 3.6 ms in a debug build;
  starting an outpost from nothing takes 36 to 118 ms, about 40 ms typical,
  in a debug build before it takes its first event.
- Nothing on the relay's path logs: stamps travel in the messages.

## The ledger

Each entry gives the fewest calls the operation can be done in (the
minimum), the count today as the ratchet measures it, the target, and
what bounds the count. The fixture is mockapp's
`tests/fixtures/counts.json` unless named: a window with a named group of
two buttons and a list of three items, the first selected. Counts are UIA
calls, MSAA calls and window messages; a kind not mentioned is zero.

How a UIA focus is measured: the listener reads it from the event's own
element the classic way, with no remote operation or connection
(`books/dev/src/explanation/design/listener-without-connections.md`, sections 2 and 3): after
NVDA's checks, the cache refreshed, the selected item that is a combo
box's or a looping selector's value, and one
`GetParentElementBuildCache` per ancestor up to a known one, the
desktop's root or the process boundary. The test runs the listener's
reader and a real outpost in its process, so the figures are both
together. After reporting a focus without text the outpost finds its own
copy of the element, one `ElementFromHandle` and one remote operation or
classic walk, outside the worker's count but inside the test's, as are
the subscriptions' moves. Each is measured with remote operations, the
default, and with the classic walk (`uia.remote_operations = false`).

Rules that hold for every UIA focus:

- The calls before the read are NVDA's focus handler's, in its order,
  made by the listener's check thread as the event is delivered and
  judged by Core
  ([ADR 0003](adr/0003-readers-tell-core-asks.md), "Readers tell, Core asks"): the sender's nearest
  window (`NormalizeElementBuildCache`, answered from the event's cache
  for a sender that is a window); and the sender's keyboard focus read
  plainly (`CurrentHasKeyboardFocus`, NVDA's last check). The listener makes no duplicate test: Core judges a
  repeat (`books/dev/src/explanation/design/ownership.md`). A menu opening is compared
  with its thread's last read while that read is current, one call. The
  keyboard focus is read plainly because inside a remote program
  Windows Terminal's second focus identity answers that it has the focus
  where NVDA's plain read answers that it has not (section 16.8).
- A repeated focus on the element that still has the keyboard focus
  costs the listener's check alone, 3 UIA calls
  (`uia_repeated_focus_costs_exactly`): the nearest window, the kept
  element's keyboard focus and the sender's. Core drops the repeat with no read; the
  window's verdict is in Core's cache, so the window is asked nothing.
- A focus on a console window's own element is dropped after the
  console's provider check, made once per console window by the listener
  from the held sender: four calls from the console window's element and
  two from the text area, whose text pattern the event's cache holds
  (`a_console_windows_own_focus_is_never_reported`,
  `a_console_text_areas_focus_is_checked_from_the_text_area`).
- A menu item that no pattern makes checkable has its legacy MSAA state
  read, as NVDA 2027.1 reads it for menu items only: one UIA call more in
  the listener's read, the focus-now answer and a navigation step
  (`a_menu_items_legacy_state_is_read_with_its_focus`: 6 calls for a menu
  item two steps below the previous focus's window), and none in the
  outpost's remote program
  (`a_windows_forms_menu_item_is_checked_from_the_remote_read`). It is
  not cached for every element, because that doubled every focus's
  provider work.
- The classic walk compares each child it passes by runtime id alone and
  fills only the element found, because filling a window's title bar has
  UIA send its thread `WM_GETTITLEBARINFOEX`, which Windows answers for
  one window at a time across the desktop.
- The steady state's `WM_GETOBJECT`s come from the outpost's
  `ElementFromHandle` and the listener's and outpost's separate clients
  each connecting; recorded as a follow-up, not changed.

### A focus change, UIA, steady state

- Minimum: 4 UIA calls for a sender without a window of its own, as
  mockapp's are, and 3 for a sender that is a window: the nearest window,
  the keyboard focus, the sender's cache refreshed (`BuildUpdatedCache`),
  and one step up to the previous focus's group, whose own ancestors are
  reused. The listener makes no remote operation,
  because only the application's outpost may send one into it
  (`books/dev/src/explanation/design/listener-without-connections.md`, section 2).
- Today: 7 UIA calls and 1 connection with the outpost's remote walk
  and 11 UIA calls and 1 connection with its classic walk: the
  listener's 4, the minimum, met, and the rest the outpost's completion
  of the focus. The outpost's lookup of the route's window caches the
  provider description for the proxy rule
  (`books/dev/src/explanation/design/listener-without-connections.md`, section 5).
- Beside the calls, local work only and no wake-up: a read that finds
  its top-level window takes the listener's schedule lock once more, to
  tell the schedule (`Placed`), and each held process's exit costs two
  pipe writes, the exit and its answer, and a wake of each side. When the
  new focus is inside the old, Core judges the old focus's waiting state
  changes before taking it ([How focus works](../explanation/design/focus.md),
  "One UI Automation focus, end to end"), with no call.
- Bound: one step per ancestor until a known one, so the count grows only
  with how far the focus moved up the tree.

### A WinEvent focus no UIA focus answers

Dropped, as NVDA drops it ([ADR 0001](adr/0001-focus.md), "A focus UI Automation does
not deliver"): no wait, no timer and no read in its place.

- Per event the worker judges a window for, an MSAA event, a foreground
  change, a menu opening, a UIA selection, or a listener's read: the check
  that its application serves the window (`served_by`), local calls and
  no call into any application; an event naming another application's
  window is dropped there, before any probe
  (`a_focus_event_naming_another_applications_window_is_not_read`).

### A return between top-level windows

A return to an application after another application's focus was
committed walks its ancestry to the top live, since the readers' last
focus was emptied when the user left
([How focus works](../explanation/design/focus.md), "A return to an
application"): the classic walk of the element at full depth, about 6 to
15 calls into the application, NVDA's own cost on such a return.

- Latency, debug, `cargo xtask measure` (2026-11-08), a return walked
  live: key or action to speech queued median 0.8 ms and 99th percentile
  11.6 ms, the listener's handling median 14.0 ms.

### A value change anywhere on the desktop, in the listener

Each `EVENT_OBJECT_VALUECHANGE` wakes the listener's WinEvent thread
once, a typed character in a classic edit control included, as NVDA's one
hook does, for local calls only: each fact of the event's windows read
where it is needed, and the window in front, the active window and the
relations to them read when each is judged. A value change costs what a
tooltip's show costs, the hook's class read included and a hang test
counted as its calls (`a_flood_events_window_facts_are_read_once` counts
them by read), and the listener reads nothing for it unasked. Core asks
the listener to read a classic bar's value change that is accepted, read
through MSAA and in the foreground or reported in the background: one
request and answer, one wake of the application's reading thread and
about five MSAA calls, the acquisition, role, value, states and location;
a value change on the readers' last focus whose role is known and no bar
asks nothing, an unknown role counting as unknown (Claude, 2026-11-21) (call_counts `msaa_focus_changes_cost_exactly`). Each UIA
range value change anywhere wakes the listener's UIA thread, and its
cache holds two properties more for a bar, its rectangle and whether it
is off the screen; a progress bar's then wakes its application's check
thread for NVDA's native-element calls, the nearest window, its probe and
the window's acceptance facts, and costs no call to read it. A classic
bar has one read out at a time, so a flood of one bar's changes costs one
request out however long it runs
(`a_flood_of_one_classic_bars_changes_keeps_one_read_out`).

### The listener's reads in a window the outpost judges MSAA

The listener makes no backend verdict and no probe; it skips a focus only
when its nearest window's class is on NVDA's MSAA class list, and reads
every other one (Dickson, 2026-10-30; [ADR 0001](adr/0001-focus.md), "One judge per
fact").

- A UI Automation focus in an MSAA window, as UIA's MSAA proxy delivers
  it. The listener's check thread walks to the nearest window and probes
  it, one window message, unless its record answered within half a
  second. It then reads the keyboard focus of the element and of every
  element it keeps with the event's runtime id that can be the readers'
  last focus, reads the window's acceptance facts, and sends the tell.
  Core drops the focus by the window's verdict, asking nothing
  (`a_focus_in_a_window_with_no_uia_provider_is_dropped_by_its_probe`),
  and the held view written after that pass lets its element go.
  - Calls: 1 or 2 keyboard-focus calls: the element's own, and one kept
    element whose view is still in flight (the replay of
    `measure_focus_text_box`'s recording,
    `refused_text_box_focuses_are_let_go_so_each_check_reads_its_own_focus`).
    Before Core's held view released told elements, the count grew from 1
    to 22 over 20 returns (measured 2026-11-18, release, at about 0.3 ms
    per call).
  - The held view: about one `ElementsHeld` per listener tell Core does
    not hold, plus one per focus read whose entry ends without becoming
    the last focus, a notification flood sending one per notification.
    Each wakes the supervisor's owner thread, then the listener's pipe
    thread, takes the kept elements' lock once and the writer's lock
    once, and queues one release on the application's check thread, a
    wake of it, which needs no new thread or UI Automation client while
    the check thread runs. A view left for the next command, one for each
    handled listener tell Core holds, wakes the owner thread too
    (`OwnerEvent::ListenerHeld`), and nothing in the listener. The view lists every
    token Core holds: the waiting and front entries' and the last focus's,
    a handful. Measured 2026-11-19 (debug, info logging, an 8 second
    window of `msaa_flood_then_focus`): the listener's check threads,
    which run the releases, woke 109 times for 9.5 ms on a processor,
    against 31,311 wakes and 1,340 ms of its event thread and 18,928 and
    694 ms of its reading thread handling the flood itself; Core's
    reducer woke 4,934 times for 729 ms. The releases started no thread
    beyond those the run had before the flood. On `measure_keys_text_box`
    (8 seconds of typing) the listener woke 6,706 times for 249 ms in
    all.
  - Speech is not delayed, since Core speaks the MSAA focus. The
    application's later UI Automation events wait behind the check.
  - NVDA makes none of these keyboard-focus calls for a non-native
    element (`UIAHandler/__init__.py` 887 to 899).
  - Probes per such focus change: at most one, the check thread's, as
    NVDA makes one.
- A focus in a window on the class lists: the class verdict, local calls
  only, and the drop.
- The listener's exposure to a busy MSAA application: its read through the
  proxy calls into the application's `IAccessible`, one call per proxied
  property and per ancestor of the walk. UIA's transaction timeout bounds
  the proxy's calls: with mockapp's MSAA window stalled for 12 seconds,
  the listener's read returned after 5,008 and 5,016 ms, its keyboard
  focus read failing by the timeout and the focus let through from its
  event (measured 2026-10-30 with a scratch mockapp test, `--backend
  msaa` under `stall`, not kept), with the transaction timeout then 5
  seconds. Each read is bounded by `FOCUS_READ_DEADLINE`, 13 seconds
  (the handling deadline of 11 and two seconds for the checks),
  and the
  application's reading threads by `ABANDONED_LIMIT`; each application has
  its own reading thread, so no other application waits.

### A focus behind other objects' events

The outpost handles events in the order they arrive, as NVDA does, so an
MSAA focus waits behind the events queued before it, as NVDA's does; a
UIA focus is judged by the listener as it arrives
([How focus works](../explanation/design/focus.md), "One MSAA focus"). How long the wait
can be: in mockapp with every provider call answered 20 ms late, a focus
behind ten selections was taken up about 610 ms after the query before it
was answered (measured 2026-10-07).

### A focus change, UIA, cold

- Minimum: 1 window message and 4 UIA calls for a windowless sender, 3
  for a sender that is a window, plus one step per ancestor up to the
  desktop's root: the nearest window, the window's provider probed while
  Core holds no verdict for it (the outpost's raw probe), the keyboard focus, the cache
  refreshed, and the steps; no comparison, since no focus was taken
  before.
- Today: 9 UIA calls, 1 connection and 1 window message with the
  outpost's remote walk and 12 UIA calls, 1 connection and 1 window
  message with its classic walk, the rest beyond the minimum the
  outpost's completion of the focus. The minimum, 6 UIA calls and 1
  window message: the listener's
  nearest window, keyboard focus, cache and three steps (to the group, the
  window and the desktop's root), and the outpost's raw probe of the
  window, the one verdict, before it reports the listener's read
  ([ADR 0001](adr/0001-focus.md), "One judge per fact"), while Core holds no verdict for it; the listener makes
  no probe.
- Probes per new window: in a UIA window, the outpost's 1; in an MSAA
  window not on the class lists, the outpost's 1 at its first MSAA focus,
  then none while its "no" lasts, 500 ms, from the probe's end, for events
  observed until then; the listener makes none.
- Target: the minimum. The walk could stop at the desktop's root, which
  is known locally, instead of asking for its parent.
- Bound: the depth of the focus below the desktop.

### A focus below the process boundary, UIA

The focus is in a window whose parent belongs to another process, as a
Settings page is inside `ApplicationFrameHost`'s frame. The ratchet makes
it a cold focus with two mockapps, one's UIA window a child of the
other's MSAA window (`uia_focus_chains_stop_below_the_process_boundary`).

- Minimum: the listener's calls of a cold focus, none a step into the
  parent's process, and no call of the outpost's into the parent's
  process, the parent and the windows above it being described from
  Windows' own state ([ADR 0001](adr/0001-focus.md), "Object identity").
- Today: the listener's 5 UIA calls and no window message, its two steps
  ending at the child's window. The outpost makes no call into the parent,
  with or without a UIA provider
  (`uia_focus_chains_name_a_parent_with_a_provider_as_a_plain_window`).
  It probes the child's window, its own application's,
  once: 1 window message. A parent stalled for 4 seconds does not delay the
  report (`a_window_above_the_process_boundary_is_a_plain_window_with_no_call`).
  UIA's client side still connects to that parent when a read returns the
  child window's element, with `UiaRootObjectId` `WM_GETOBJECT`s, and
  nothing else reaches it; a parent without a provider receives the
  message with a nonzero wParam alone, an owner nothing. The listener's
  read sends the parent's process such messages too. The tests above pin
  each read's messages by kind.
- Target: no message to the parent, which UIA's client side does not
  allow while the child window's element is held; accepted as a known
  limit (`books/dev/src/explanation/design/listener-without-connections.md`, decision 13).
- Bound: none above the boundary; local calls, about four per plain
  window.

### A focus below a hung window, UIA

The focus is in a UIA child window of its application whose top-level
window's thread has hung, judged so by the test's readability seam
(`focus_reports.rs`'s `a_hung_window_above_a_uia_focus_ends_the_listeners_walk`
and `a_hung_window_above_a_focus_now_is_a_plain_window_remote` and
`_classic`).

- Minimum: NVDA's, the one step into the hung window's element and no
  call after it, the window being a plain window read from Windows' own
  state.
- Today: the listener makes 5 UIA calls, its two steps ending with the
  one into the host's element. A focus-now query makes 3 UIA calls with
  the classic walk and 4 with remote operations on, which then reads by
  the classic walk, the focus's keyboard focus read first. Either way the
  hung window takes only the 3 `UiaRootObjectId` messages with a zero wParam that UIA's client side
  sends it for reads of the child window's elements and the step, and
  the outpost 1 window message, the child window's probe.
- Target: met for the walk.
- Cost on the steady path: the hung check (`IsWindow`,
  `GhostWindowFromHungWindow`, `IsHungAppWindow`) of each window whose
  own element a UIA step reaches, a few local calls, and for a
  focus-now query read by a remote program, the same check of each
  window above the focus's own to the process boundary.

### A focus whose application is slow or hung

A read waits for the application at every call, up to UI Automation's
timeout per request and its thread's deadline ([How focus works](../explanation/design/focus.md), "Slow and
hung applications").

- While a request is out, Core's shell asks Windows whether its window
  is hung every half second, one `IsHungAppWindow` and, for a ghost, one
  `HungWindowFromGhostWindow`, local calls on the reducer thread's one
  timer; a window in the recovery set is checked the same way until it
  answers. Nothing while no request is out.
- A failed walk step goes on from the parent window's own object, read
  live, making the calls NVDA makes there; only a failure pays it.
- Bound: the event queue waits behind a focus read until Windows reports
  its window hung, its due time of 13 seconds passes, or the foreground
  leaves its window ([ADR 0003](adr/0003-readers-tell-core-asks.md),
  "Limits accepted").

### A focus read in a dialog not yet shown

A focus read is answered with its dialog's window when the dialog is
hidden, which Core postpones and reads again at its show ([How focus works](../explanation/design/focus.md),
"A dialog read once it is shown").

- Every focus read Core asks to check first takes its window's
  top-level window and whether it is visible, two local calls with no
  message to the application. Only a hidden top-level window adds its
  client object's acquisition and role, two MSAA calls (pinned by
  verbatim-outpost's `the_check_costs_nothing_for_a_shown_root_and_two_calls_for_a_hidden_one`).
- The added silence is the time left until the dialog's show, plus one
  tell, measured from the foreground to the show
  in the recordings of 2026-11-19: Notepad's Save As 15 to 32 ms,
  Verbatim's Import a Theme 93 to 221 ms, a message box 16 ms and the
  Run dialog 17 to 22 ms when hidden, File Explorer's Properties 14 to
  30 ms; a dialog shown at its foreground waits for nothing. NVDA's
  first speech for Import came 716 to 1021 ms after Enter.
- After the show, the read of the dialog is where the time goes. In the
  five recordings of Import of 2026-11-19 (`dsb-import`), Enter to the
  first speech was 325 to 484 ms, 219 to 276 ms after the show; inside
  the read, 57 to
  89 ms acquired and walked the dialog while its application's own thread
  was building its shell view, then 134 to 175 ms gathered its text, 340
  MSAA calls in all: the state and role of every child, going into each
  pane and window, the walk NVDA's `getDialogText` makes
  (`NVDAObjects/behaviors.py` 93 to 194); speech followed 1 to 3 ms after
  the answer. The field's read after it took 25 ms and speaks behind the
  dialog. Not avoidable work: the walk is NVDA's, and each call waits on
  the dialog's busy thread; Verbatim's first speech still comes 230 to
  540 ms before NVDA's.
- The listener's hook reads `GetForegroundWindow` for each window
  object's show and tells Core only of one in front: none in 120 s idle,
  and 9 of 128 in 240 s holding about 118 s of five scenarios opening
  applications and dialogs (measured 2026-11-20), about one tell per 13 s
  of heavy activity. Each told show is a tell, a wake of Core and a queue
  entry with its checkpoint, which asks nothing unless a dialog is
  postponed. A foreground report that reaches its turn after the
  postponement asks the hidden check once more.
- A dialog never shown holds nothing; it is read when a key other than a
  caret key meets it.

### Focus changes measured across the pipeline

Debug builds, 2026-11-08.

- Wake-ups and processor time in all of Verbatim's processes, `cargo
  xtask trace scenario` with `--after 5 --seconds 20`, the first run of
  each series left out: `measure_focus_windows_terminal` 13,534 to
  16,664 wake-ups and 1,258 to 1,606 ms, the listener's share 4,619 to
  6,207 wake-ups and the outposts' 4,815 to 5,576;
  `measure_focus_new_application` 8,429 and 8,599 wake-ups and 804 and
  816 ms.
- Latency, `cargo xtask measure`, the whole measure set, key or action to
  speech queued: median 2.3 ms, 99th percentile 47.5 ms, most 277.0 ms
  over 2,578 announcements. The listener's handling of a focus: median
  27.0 ms, 99th percentile 104.4 ms (41 reads), a read waiting for every
  call into the application.
- Per case: `measure_focus_flood`, a burst of focuses over ten buttons of
  one window, median 0.3 ms and 99th percentile 1.3 ms, the listener's
  handling median 11.9 ms; `measure_focus_windows_terminal_tabs` 0.4 ms
  (two announcements), the listener's handling 43.6 ms. Returns are in
  "A return between top-level windows".

Release and debug, 2026-11-18, `cargo xtask measure` at info level. Each
figure runs from the listener's callback receiving the event to the
speech being queued, and gives the median (P50), P99 and maximum in ms.

- A focus whose newest candidate is valid: `settings_dialog_keys`, Tab
  and Alt+letter in the settings dialog.
  - Release: P50 4.9, P99 10.9, max 11.1, over 100 focuses. Debug: 6.0,
    12.2 and 12.8.
  - Control+Tab: release P50 14.0, P99 18.5, max 18.7, over 15 focuses.
    Core first serves the requests for events queued ahead of the focus,
    5 to 10 ms.
  - The time is the outpost's read: 36 MSAA calls for a plain control,
    and 99 to 103 for one that enters a group or a page. The listener's
    part is P50 0.2 and P99 0.5. Speech is queued P50 0.1 and P99 0.3 ms
    after the answer.
- A focus whose newest candidate is refused after its read: the settings
  dialog closing onto File Explorer's desktop list.
  - Release: P50 45.5, P99 51.3, max 51.3, over 25 focuses. Debug: max
    57.5.
  - The refused candidate's request takes 8 to 40 ms. It waits 3.6 to
    24.8 ms behind the events Explorer raises as the foreground returns,
    and Explorer answers its 10 MSAA calls in 3.8 to 20.3 ms. The valid
    candidate's read follows: 87 MSAA calls, 10.5 to 14.5 ms.
  - Before and after the focus validity build, release, 5 runs each: 54.5,
    79.7 and 81.4 at 17e50fce; 49.0, 75.0 and 76.3 at 7ee82b09. The tails
    come from File Explorer in both builds: its answers and its outpost's
    queue take up to 45 ms, and the listener sometimes delivers its
    focuses 33 to 40 ms after it observed them. The run's extra crossing
    per refused candidate is about 1 ms.
- A foreground change between two Windows Forms text boxes
  (`measure_focus_text_box`): release P50 34.9, P99 54.1. The
  foreground's read is 34 MSAA calls, which take 30 to 45 ms in the
  PowerShell window as it activates. The 2026-11-08 figure for this
  workload began after the read and is replaced, not compared.

### A focus change into a list, UIA

The focus lands on the list. Its selected item is not read, since a
focused list's selected item is not spoken (Dickson, 2026-11-17).

- Minimum and today: 4 UIA calls, all the listener's, a steady-state
  focus's; met. 7 UIA calls and 1 connection with the outpost's remote
  walk, 10 with its classic walk, pinned by
  `uia_focus_changes_cost_exactly_remote` and `_classic`.

### A focus change onto a combo box without the Value pattern, UIA

The focus lands on a combo box whose value is its first selected item's
name (`verbatim_uia::map::value_from_selection`,
`crates/mockapp/tests/combo_box.rs`); then another item is selected.
Pinned by `uia_combo_box_costs_exactly`, both ways.

- Minimum: 6 UIA calls for the focus, as for a list; 1 for the
  selection, the search that finds the item among the combo box's
  children with its name and keyboard focus.
- Today: the focus 7, all the listener's: a steady-state focus's four and
  the selected item's three through the `Selection` pattern, since
  mockapp's combo box has no `SelectionPattern2`. A combo box with the
  `Value` pattern reads no selected item (`FocusQuery::value_available`);
  a looping selector, a list with `SelectionPattern2`, 6. The selection 2, in the
  outpost: the controlled-list test every selection is given first, as
  NVDA's `event_selection` reads `ControllerFor` first, and one
  `FindFirstBuildCache` over the children.
- Target: the minimum for the focus, met by a provider with
  `SelectionPattern2`; for the selection, the test and the search in one
  remote operation, 1.
- Bound: one search per selection, over the combo box's children.

### Arrowing through a list, UIA

- Minimum: 4 UIA calls, a steady-state focus on a windowless element;
  the walk stops at the list.
- Today: 7 UIA calls and 1 connection with the outpost's remote walk
  and 12 UIA calls and 1 connection with its classic walk: the
  listener's 4, the minimum, met, and the rest the outpost's completion
  of the focus.

### A focus change, MSAA, steady state

MSAA has no cache requests or remote operations, so each property is a
call: reading an object is 7 calls (name, value, role, state,
description, keyboard shortcut, location), 6 for an ancestor, whose
location is not read (`books/dev/src/explanation/design/uia-shapes.md`, decision 9), and
reaching a parent 3 more (`accParent`, the `QueryInterface` for its
`IAccessible`, and `WindowFromAccessibleObject`).

- Minimum: 18 MSAA calls: the acquisition from the event's address (1),
  `accFocus` for a focused child to report instead (1,
  `docs/parity/windows-and-processes.md`, "A control's own focus with a
  focused child"), the read (7), and one ancestor hop (9) that recognizes
  the previous focus's container.
- Today: 20: the focus 9 (its
  role and state, read first for NVDA's checks, kept for the read) and one
  ancestor hop (9), whose new sighting of the group, oleacc's new wrapper,
  passes the equality's first steps against the group of the focus before
  it, so its location and the kept group's are read live (2) and it is
  given the group's id; the walk stops there, the group being in the
  followed chain. Each `accLocation` on an object reached through
  `accParent`, as both groups are, has oleacc walk that object's parents
  in the provider, so a location read's work in the application grows
  with the object's depth. A focus
  that is itself a sighting compared with a candidate reuses the location
  its read made, so it costs no second read.
- Target: 18, the two location reads being the cost of comparing as NVDA
  does; an ancestor recognized by its address and identity string, as
  for objects acquired at an address, costs none.
- Bound: the depth of the focus below its window's root; with the
  candidates capped to Core's line and the newest unjudged focus, at most
  324 calls, the walk's 64 hops each reading a location and each of up to
  130 candidates read live twice. In the provider, each of those 194
  location reads may walk its object's parents, which grows with the
  object's depth.

### The outpost's reducer

Counted from the code (`books/dev/src/explanation/design/ownership.md`), but for the wake-ups
measured per input-hook wake.

- Wake-ups: an event a program handles wakes the reducer's thread for
  the event, the worker for its program, and the reducer's thread for each
  of the program's posts. Every `Commit` and the `Finished` are separate
  posts, so an event with a commit usually costs four wakes (the event,
  the program, the commit and the finish); posts that arrive while the
  shell is awake share its wake.
  Each verdict probe is posted in its own commit,
  so a walk that probes adds a post for each. An event the push drops
  wakes nobody; one the reducer drops wakes only its thread.
  Each check of a caret key's watch wakes the worker on its
  high-resolution timer, every 10 ms, or 5 ms in the console host, to the
  key's bound.
- Latency: two thread hand-offs per program, each an `SetEvent` and a
  wait's return, expected at tens of microseconds.
- Locks: the reducer's thread takes the mailbox's lock to drain it, the store's for
  a commit's writes, and the
  backlog's with the store's inside it for a release; a worker takes its
  charge's lock for each step of a walk and for each text write, with the
  store's inside it.
- Memory: one more thread's stack, the parked event objects, each held
  until its entry is handled, and the reducer's copies.

### The outpost's object store

Counted from the code (`books/dev/src/explanation/design/ownership.md`), not measured.

- Each node a walk issues or looks up takes the store's lock with the
  registry's inside it. A UIA element's agile reference is made before
  either lock.
- A walk tags the lines it copies in one hold of the store's lock: the
  previous focus's chain, up to about ten entries, and for an MSAA focus
  the reports' MSAA lines.
- Sending a message takes no registry's lock for the nodes and anchors it
  names.
- A text call copies under the store's lock only the anchors its
  operation names, at most two, and those of the kept carets, with the
  kept selection, the same however many anchors the node has, so a long
  say-all costs no more per call. It puts the copy back under its
  worker's charge and the store's lock, its displaced positions released
  after both. No text lock is held across the call.
- A release reads every kept node's and anchor's tags, and also frees
  nodes and anchors no message carried once their request ends.

### A focus change, MSAA, cold

- Minimum and today: 28 MSAA calls and 1 window message, the probe;
  met. The steady state makes 20 and no message
  (`msaa_focus_changes_cost_exactly`). `WindowFromAccessibleObject` answers no window for mockapp's
  ancestors, and the walk keeps the window it is in.

### A focus entering a Windows Forms window, MSAA

A focus on a button in a child window of a top-level window whose client
area is reached through `accParent` from the child window's window object
with no identity string, its window object offering none either, as a
Windows Forms form's (`tests/fixtures/form.json` with `form-client`,
`msaa_form_focus_costs_exactly`).

- Today, cold: 57 MSAA calls and 2 window messages, one of them the
  acquisition of the form's client area at its own address, read there
  rather than as the object `accParent` gave
  (`docs/parity/focus-context.md`, "Top-level windows in the ancestry").
- Today, steady state: 25: a second focus in the window meets
  the first's chain below the client area and reads it no more.
- Bound: one acquisition per walk that reaches a top-level window's client
  this way.

### A focus change into a list, MSAA

- Minimum: 18 MSAA calls: the focus (8), `accFocus` on the list (1,
  NVDA's check whether a list's focus moves to its focused item), and the
  first ancestor recognized (9). Its selected item is not read, since a
  focused list's selected item is not spoken (Dickson, 2026-11-17).
- Today: 30, pinned by the MSAA focus ledger in `call_counts.rs`.
- Target: 18.

### Arrowing through a list, MSAA

- Minimum: 18 MSAA calls. Today: 20, as for a steady-state focus and for
  the same reason. Target: 18.

### A focus on a tree view item, MSAA

A nested item of a real comctl32 tree view under a Windows Forms class
name (`tests/fixtures/tree_view.json`, `msaa_tree_view_costs_exactly`),
after a focus on another root item. Only the client's calls are pinned,
since the provider is comctl32's.

- Today: 35 MSAA calls and 12 window messages: the item's position
  (mapping its child id to its item and counting its siblings both ways),
  its check state from its state image (`TVM_GETITEMSTATE`, as NVDA reads
  it), and its logical parent through the control's messages, read as an
  ancestor, so its siblings and location are not. The focused-state check
  comes first, as in NVDA; the test gives the control no keyboard focus,
  so the check reads the tree view's, its window's and mockapp's root
  state, and the roles that tell it which window it is in, 9 MSAA calls a
  real focused item does not need.
- Bound: the item's depth in the tree.

### A focus on a report view item, MSAA

An item of a real list view in report view
(`tests/fixtures/list_view.json`, `msaa_list_view_costs_exactly`), after
another item, named by its four columns as NVDA names it.

- Today: 30 MSAA calls and 14 window messages: the view, the header and
  its item count, the column order, each column's rectangle (4), each
  shown column's text (3), the header of each but the first (2), and the
  item count for the position; and 2 roles of the focused-state check,
  which the test's list view, without the keyboard focus, makes, telling
  it which window it is in.
- Bound: the number of columns.

### The identity check of an MSAA focus

A later MSAA focus with no key since the readers' last focus, held by a
child id above 0, is asked unless it is that focus
(`docs/parity/focus-events.md`, "Duplicate focus suppression";
`msaa_identity_check_costs_exactly`,
`msaa_list_view_identity_check_costs_exactly`). One silent request for
the second focus of a split pair; every other focus is read as before.

- Today, a generic MSAA object that reads as named: 6 MSAA calls, the
  acquisition, its focused state, role, name and value, and one
  `accFocus` of the wider redirect's test, with nothing more read, and
  the window's probe, since the request carries "probe first". One
  whose name differs stops there and is read in full (24 calls, against
  23 for the full read alone); one whose value alone differs reads its
  value too (25).
- Today, an item of a one-column report-view list view that reads as
  named: its states and role, its set's size (`LVM_GETITEMCOUNT`) and its
  name by its column, 6 window messages and the window's probe, with the 10 MSAA calls of the
  focused-state check the test's list view without the keyboard focus
  makes and a focused item does not. The same item named with a set one
  larger stops at the size, 1 window message, and is read in full.
- A focus read asks the position and the set's size whatever the
  position-reporting setting: one `LVM_GETITEMCOUNT` more per list view
  item's focus with the setting off.
- Latency, release, `settings_dialog_keys`, 2026-11-18: the split pair's
  second focus answered "same" and was silent. It took 0.8 and 1.7 ms
  from the answer before it, in 2 of 5 runs.
- Bound: a list view item's columns, as its full read.

### A tree view item expanded or collapsed, MSAA

- Today: 2 MSAA calls, the acquisition and the item's state, and 7 window
  messages for an expand of the focus (its child count, 5, and its check
  state and item, 2); 2 window messages for a collapse. A change on an
  object that is not the focus is not read.
- Bound: the item's children.

### An event on an object that is not the focus, MSAA

NVDA speaks a name, value, description or state change only for the
focus, so the outpost tells the object from the focus by identity before
reading anything.

- Today: the outpost's acquisition and nothing more for an object that
  is none of the focus's line; for a value change, the listener's read of
  the object's role, value, states and location at Core's ask, what
  NVDA's progress bar behavior reads, unless the object is the readers'
  last focus whose role is known and no bar. The focus's own change costs
  2 MSAA calls, the acquisition and its value
  (call_counts `msaa_focus_changes_cost_exactly`).
- Bound: one property per event.

### A name, description, or state change on the focus, MSAA

NVDA reads only the property its event names. So does the outpost once
the object is the focus or an ancestor, applying the role-dependent rules
of a full read from the role it was last read with
(`msaa_state_change_costs_exactly`).

- Today: 2 MSAA calls each, the acquisition and the one property.
- Bound: one property per event.

A window's verdict is renewed every half second, as NVDA renews it, by
Core's cache, because nothing tells a client that a window began to
answer the probe. A focus whose window's verdict has run out costs the
probe again, 1 window message more; an outpost
keeps a verdict only within one request. The ratchet's
outpost reads time from the test, so no count depends on the test's
speed. The two focuses it pins this way are arrows between list items
whose previous focus was itself reached by an arrow, 31 MSAA calls each:
one `accRole` more than an arrow whose previous focus was reached from
the list, for a reason not yet known. The ratchet's outpost stamps the
probes it reports on the test's time too (`Outpost::set_observation_clock`).
A probe that times out after 3 seconds is kept as "no" by an outpost for
the rest of its request, so a request sends the window one probe at
most.

### A selection, MSAA

Core speaks a selection only inside a focused list or tab control, and a
selection of the focus or an ancestor as a change of its state
(mockapp's `a_selection_beside_the_focus_says_nothing` and
`msaa_state_change_costs_exactly`).

- Today: outside a focused container, the acquisition alone; inside one, a full
  read; the focus selected, 2 MSAA calls, the acquisition and its states.
- Bound: one item per selection event.

### A selection inside a list the focus controls, UIA

A search box whose ControllerFor relation names a list, and an item of
the list selected (`crates/mockapp/tests/controller_for.rs`).

- Minimum and today: 1 UIA call, one remote operation, whatever the
  number of controlled elements; met.
- Bound: the controlled list's elements, walked inside the provider (see
  "The instruction limit").

### An event from a window not related to the foreground window, MSAA

The outpost applies NVDA's acceptance test against the foreground window
before anything else (`docs/parity/focus-events.md`, "Event acceptance";
`msaa_state_change_costs_exactly`).

- Today: an event from an unrelated window is dropped before any call.
  With the focus's window in front, a state change costs the probe, the
  acquisition and the focus's states, 2 MSAA calls and 1 window message.

### A repeated or unfocused focus event, MSAA

- A focus event at the address of the focus last reported, a whole
  object, with no foreground change and no other application's focus
  queued since, is NVDA's duplicate: only its role (for NVDA's list
  redirect) and `accFocus` are read.
- A focus event on an object neither focused nor inside a focused one:
  its role, `accFocus`, and its and each ancestor's state are read, as
  NVDA reads the states first, and each one's role, which tells the test
  the step that leaves a window, so that it never steps into a window it
  reads as a plain window.

### Entering a dialog, MSAA

A focus moves into a message box from outside it, so the dialog's own
text is gathered as its description (`docs/nvda/object-model.md`, "A
dialog's own text"; `tests/fixtures/dialog.json`).

- Minimum and today: 42 MSAA calls and 1 window message, met: a cold
  focus's 28 MSAA calls and 1 window message, and 14 for the text: the
  child count and children (2), each of three children's `IAccessible`
  and role (6) and states (3), and the question's name, value and
  description (3). A focus moving
  within a dialog with its own window does not read it again; mockapp's
  dialog has none, so it is a new node each time.
- Bound: the dialog's children.

### A dialog's text, UIA

The same message box through UIA, from a dialog element the outpost holds
as the `Kept` shape, of which nothing is read
(`books/dev/src/explanation/design/uia-shapes.md`, section 6).

- Minimum and today: 1 UIA call per container, met: its children with
  every property the rules read cached, in one `BuildUpdatedCache` scoped
  to the children alone, as NVDA's is.
- A top-level message box's first child is the title bar UIA adds, read
  without whether it is off the screen, because that read has UIA send
  `WM_GETTITLEBARINFOEX`, about 6 ms alone and seconds under load
  (`uia_dialog_window_text_reads_nothing_of_its_title_bar`).
- Bound: one call per container read.

### The shell's tray and taskbar list, UIA

File Explorer's outpost walks the notification area or the taskbar for
Core's list dialog, one `Descendants` of each window in the control view
(`verbatim_core::outside::shell`), by calls, since a program's walk is of
the raw view: one call for each window's element and one per walker
step, each element filled with the `ShellButton` shape, which holds
whether it is off the screen, the rectangle only for a click
(`books/dev/src/explanation/architecture.md`, "Bulk reads carry only
cheap properties"). A button's own subtree is walked too, one more call
per button, and the taskbar's walk leaves out the notification area's
subtree by its class name. A click walks again and reads the place of
each button with the item's runtime id or name, normally one.

- Bound: the surface's elements, at most the walk's node cap.

### A key through the keyboard hook

- Minimum and today: no call into an application. Every key but one
  Verbatim passes on makes one lock-free load of Core's `ForegroundView`;
  a key Verbatim passes on reads nothing. `GetForegroundWindow` is read
  for every transition while the view says the focus has text in a
  window that may hold keys, or while a key waits in the decision
  machine's line, and otherwise only for a press that may type, whose
  translation needs it; one read serves both. Nothing on the hook thread
  waits. The hook posts each
  report, a gesture's included, to the reducer's completion port
  (`books/dev/src/reference/crates/verbatim-input-windows.md`), and a key that cancels or
  pauses speech posts once to the speech queue's port: no lock is taken
  on the hook thread (`books/dev/src/explanation/design/ownership.md`). A bound
  gesture wakes the reducer once; a lock key wakes the reducer for its
  press and for its deadline, which applies the announcement in the same
  step. A test's gesture is pressed as keys, each key event a call of the
  hook procedure as a person's is, and an idle waiter wakes only the
  reducer, never the hook thread.

### A notification from an application with no outpost

Core speaks a UIA notification only from the focus's application, the
shell's window-snap results excepted, so the supervisor starts no outpost
for one (`policy::may_start_outpost` in the supervisor); the snap results still
start one.

### A window opened anywhere, UIA

The focus listener's window-opened callback runs on UIA's callback thread,
once per window opened anywhere on the desktop, and wakes nothing else
unless the window is a toast (`docs/parity/alerts.md`, "Toasts").

- Minimum and today: no call into an application for a window that is no
  candidate: the control type and automation id come from the event's
  cache.
- A candidate: at most two calls on its application's reading thread, its
  nearest window and what the cache request leaves out, and the window's
  class, a local call.
- From the design's costs; not measured.

### A progress bar's change, UIA

A foreground window's progress bar that is not the focus
(`docs/parity/changes-and-selection.md`, "Progress bars that are not the
focus"), in the attended application only.

- Per change: no call to read it, its `Place` held in its event's
  cache; its check thread's native-element calls, as for every UI
  Automation event. The focused bar is read again by its own
  subscription, and Core's one-percent rule keeps the second silent.
- Per foreground change: one element lookup in a worker program and one
  registration, paid by a window with no progress bar too.
- From the design's costs; not measured.

### Speech only the reducer makes

Every utterance and earcon comes from the reducer (`books/dev/src/explanation/architecture.md`,
section 2), and the speech pipeline reports an utterance with index marks
that ends unheard.

- An utterance with index marks cut off or failed costs one post to the reducer and one recorded step, two or three per key that cuts say-all or terminal output.
  The time, the clipboard's result, a shell item gone, the theme page's
  previews and the start, exit, error and "not responding" sounds take
  one thread hop to the reducer and one step; a lock key takes the
  hook's report and one deadline of the reducer's, a step each; a menu
  or the task switcher ending is one step.

### A flight-recorder dump

A dump takes the recorder's lock, which the reducer takes for every
input, only to clone one `Arc` per segment of the window, at most three
(`FlightSnapshot`, in `books/dev/src/reference/crates/verbatim-core.md`,
"The flight recorder"), so the reducer waits at most that step however
many entries or bytes the window holds. Reading, serializing and writing
the entries run on the dumping thread after the lock is released. Each
recorded input allocates one link, where the window's list grew in place
before.

### Threads after the output build

Debug builds, 2026-10-31, after the output ownership build
(`books/dev/src/explanation/design/ownership.md`), wakes and processor time per trace.

- `measure_speech_real` with audible output, traced over 60 s: the audio
  thread 12,467 wakes and 805 ms; the synth thread 1,346 and 1,400 ms; the
  reducer 2,615 and 591 ms; the speech queue thread 1,524 and 136 ms; the
  audio events thread 1,155 and 130 ms.
- `measure_keys_notepad`, traced over 80 s: the audio thread 11,995 and
  1,034 ms; the reducer 4,760 and 1,106 ms; the synth thread 1,967 and
  1,980 ms; the audio events thread 1,317 and 198 ms.
- Every push of a synth chunk wakes the audio thread, against the rule
  not to raise wake-ups on the speech path, roughly twice the wake-ups of
  a mixer woken only when the device waits for audio ([the product phase](https://github.com/Neurrone/verbatim/blob/main/docs/roadmap/product.md), "Speech and audio").
  These traces ran in test audio mode, whose silent device wakes the
  audio thread every 10 ms while playing.
- Warnings "the device ran dry" per scenario run, three runs:
  `settings_dialog_keys` 0, 0, 0; `theme_panel` 1, 1, 1;
  `switch_to_onecore` 0, 0, 0; `menu_and_settings_dialog` 0, 0, 0;
  `terminal_settings_page` 0, 0, 2; `crash_recovery`'s synthesizer host
  step 0, 0, 0; `notepad_say_all` 1, 0, 2.

### A caret move, UIA

A caret key the application has already handled (Right Arrow), answered
with the caret's line, its offset in it and the character with its
formatting under the default theme, which reports spelling and grammar
errors and links, against mockapp's `tests/fixtures/text.json`, whose
"beta" is a spelling error.

- Minimum and today: 1 UIA call, the wait's poll that finds the caret
  moved, one program: the check, then the batch's later steps, the caret
  and its line with its formatting (`watch_checks_cost_exactly`); met.
  The program makes inside the provider the classic reads' provider
  calls and the import of the element and its text pattern.
- Classically each step's calls, the check's caret read again with its
  comparison among them, because the application can move the caret
  between classic calls (the console host writes a typed character
  between them). A theme with font, its attributes or colour on adds one
  attribute read each classically and nothing remotely.
- Bound: one line per key.

### A caret key's reads, UIA

A caret key at its turn asks one starting read, then its watch
(`books/dev/src/explanation/design/key-holding.md`): the outpost checks
the caret against the starting point at once and then every 10 ms, every
5 ms in the console host, until the key's effect shows or its bound
passes, then reads the caret, its line and the key's unit, the wait
batch's later steps. Core alone judges what the key says.

- Minimum and today: one round trip per check; met
  (`watch_checks_cost_exactly`, `wait_polls_execute_exactly`). Through UI
  Automation each poll is one program, the check followed by the wait
  batch's later reads, the caret, its line and the key's unit with their
  formatting, gated on the caret or the selection having moved or the
  bound, so the poll that ends the wait costs one round trip.
- A key that moves nothing pays every check to its bound: 10 in a text
  field, 20 in the console host, 30 in Windows Terminal.
- In a UI Automation text field other than a terminal, a caret or text
  change event of the watched node within 60 ms of the pass brings a
  check forward, one round trip more than the polls; a key whose event
  comes with no move still pays every check to its bound.
- The unit's formatting, which the key says: read by the batch's later
  reads in the poll that ends the wait, at no call of its own; a poll
  that finds nothing pays its gated reads' tests (139 instructions, 303
  for a moved line key reading its line's formatting, 2,294 at the bound
  for 17 mixed stretches, and the 64-stretch worst runs under the limit
  as one program). Classically a poll that finds nothing costs 14 calls,
  and the one that ends the wait 30 with the caret and the line's
  formatting. A check that finds the effect only by the text runs the
  later reads in one more round trip.

### A caret report, UIA

The caret reported without a key (`CaretMoved`), after every typed
character, compared with the selection of the outpost's last report for
the node, for a selection no key made. Measured with the caret moved one
character with nothing selected, then "al" selected from the caret.

- Minimum: 1 UIA call remotely; classically 8, a caret move's without the
  comparison or the formatting, when nothing is selected before or after;
  with a selection, the comparison and the change's text.
- Today: 1 remotely in either case, met: the comparison, the change's
  text, and the new selection's text up to 513 units, read only when the
  selection's ends moved, are in the program.
- Classically 8 with nothing selected; with a selection, two
  comparisons of the ends with the old caret's (a selection from nothing
  is one whole change, as NVDA speaks it, with no comparison placing it),
  the change's text (a copy, its two ends moved, its text), the
  selection's text, and, at its line's start, whether it is the text's
  start (2): 23 for "alpha" selected, the batch's steps by calls
  (`caret_tell_reads_cost_exactly`).
  The caret is the selection's start, so where the selection starts costs
  nothing more. When the last
  selection held something, what its ends now hold is not read: Core
  judges whether the text changed from its own text facts, so a
  selection extended costs only the comparison and the texts it speaks
  (`uia_text_requests_cost_exactly`, "UIA selection extended").

### A caret key's starting read

A caret key pressed while the focus has text is held by the hook until
its turn and its starting read
(`books/dev/src/explanation/design/key-holding.md`), which takes the
caret and the key's unit (`starting_reads_cost_exactly`).

- Today: 1 UIA call remotely, the starting batch's `Caret` and the
  caret's line in one program; 9 classically, each step's calls; in a
  Win32 edit control the caret's messages and the line's, read as NVDA's
  `_getLineOffsets` reads it (`starting_reads_cost_exactly`).
- Backspace's and Control+Backspace's, which read the character or the
  word around the character before the caret, the text the key would
  delete: 1 UIA call remotely, the unit read in the same program; 17 and
  20 classically, the caret's copy moved back a character, expanded, and
  its text and its part before the caret read; in a Win32 edit control,
  the character before the caret and the unit around it each found from
  its line's messages (`starting_reads_cost_exactly`).
- Wake-ups: two more of the hook's thread per held key, and the read's
  round trip: roughly 8 to 13 wake-ups and 0.7 to 1.5 ms of processor time
  per held key in the terminals, measured with the read before each key
  that the starting read is (debug; `books/dev/src/explanation/design/key-holding.md`,
  "Costs"). A transition deferred behind a held key joins Core's stroke
  line and is sent with it in one `SendInput`.
- Each foreground change costs the listener the integrity check's local
  calls and one message to Core, which publishes the hook's view with one
  lock-free store; the hook's thread is not woken.
- A held key costs Core at most one wake-up for its 150 ms release, none
  when its turn comes sooner.

### A caret key's confirmation of a focus behind it

An MSAA focus behind a caret key, which no read has yet confirmed, is
confirmed with one request for its facts. The request is made only while
the key waits.

- Calls: the candidate's facts, its focused state over it and its
  ancestors; there is no full read.
- Latency, `stale_focus_behind_a_caret_key`, 2026-11-18, from the focus
  reaching Core to its facts answer: release P50 2.0, max 2.5 (10 runs);
  debug P50 2.2, P99 6.9, max 7.8 (20 runs).
- The confirmation runs inside the key's watch bound, so it adds nothing
  to the key's latency. The arrow's "blank" in the empty field is spoken
  at the bound: release P50 101.5 ms, max 102.2. NVDA's capture of the
  same steps gives about 105 ms.
- Bound: one request for each candidate entry raised before the key's
  bound. Behind a hung candidate application, the hang check, about 5 s.

### The shell's staging windows

On Alt+Tab, Task View and the Windows+X menu, File Explorer gives the
focus or the foreground to windows that only stage the switch
(`docs/parity/windows-and-processes.md`, "The shell's staging windows").
Core decides what is said for them (decision D6), so they are read like
any window.

- Minimum: NVDA reads each as its focus object and says nothing.
- Today: an MSAA focus there costs 13 or 14 MSAA calls and one window
  message, a foreground change's read 8 MSAA calls and one window
  message, and the listener judges and reads a UIA focus there. Only a
  focus change's window facts carry the window's class
  (`WindowFacts::class`).
- Target: the minimum. The staging reads take 1.5 to 14 ms, and up to
  about 540 on a slow File Explorer (debug, 2026-10-24); such a read can
  delay the switcher's own focus past the target's, so the switcher is
  announced after it closed. Switching between two console host windows,
  the target was in front 450 to 890 ms after Alt's release for a quick
  switch and 18 to 33 ms with Alt held, against 525 to 811 and 22 to 28
  with no Verbatim.

### Tells and Core's requests

Every event a reader hears is told to Core, and every call into an
application is made for Core's request
([ADR 0003](adr/0003-readers-tell-core-asks.md)).

- Per event-driven read, two more crossings than a reader reading on its
  own: the tell to Core and the request back before the first call, and
  one more wake of Core per UI Automation focus, which is read in two
  requests. For the console flood's 1,911 reads, about 3,800 more
  crossings and 1,900 more wakes of Core (derived).
- Every background event the listener's drops and merge let through is a
  tell and a step of Core's reducer: about 1,100 a second for a File
  Explorer window in the background (derived). Measured on 2026-11-14,
  before the build, Core kept up at every load, so the listener's limiter
  only merges.
- `NodesHeld` is written after each change of the node set Core holds in
  an outpost: one pipe write and the outpost's reader wake. Text anchors
  are released the same way, an outpost keeping those minted since Core's
  last list.

### A window's destruction

Every destroy of a window object anywhere on the desktop reaches Core
(`ListenerToCore::Destroyed`), with no process when its raising thread
cannot be opened, and goes on to the raising process's outpost when one
runs.

- Paid before the destroy reached Core: the listener's hook wake and its
  local calls (`OpenThread`, `GetProcessIdOfThread`), one pipe message to
  verbatim.exe and one wake of Core for a destroy whose thread could be
  opened; one whose thread could not now costs the same message and wake.
- Added in Core: removals from its maps (the recovery set, the probe
  verdicts, the followed node, the plain object), and one `Follow`
  naming nothing only when the followed node's window is destroyed.
- Added per destroy, only when the raising process has a running outpost:
  one effect, one pipe write and the outpost's reader wake.
- Added per drain of the outpost's mailbox that holds destroys: one
  forget program on its worker for all of them, with no call into the
  application; its releases are the ones the held-node list makes, made
  earlier. A burst whose destroys arrive across several drains takes one
  forget program per drain, not one per burst.
- A File Explorer folder window's close is about 50 destroys in a burst,
  all into Explorer's outpost but 0 to 2 of exited helper threads
  (recorded 2026-11-19). Measured on `explorer_folder_window` (release,
  9-second windows, the build before routing destroys and the build
  after, traced alternately, 2026-11-19; the 7 of 10 traces whose
  scenario passed, about 58 destroys each, 23 forget programs in one
  recorded run): the outpost woke 1,341 to 1,559 times before and 1,193
  to 1,625 after, for 123 to 149 ms and 111 to 123 ms of processor time;
  Core 2,584 to 2,654 and 2,225 to 2,451 times; every process together
  538 to 598 ms and 499 to 532 ms. The destroys' cost does not show above
  the spread between runs, so their effects are not batched. Not
  measured: a browser's or a dialog-heavy application's destroy rate.

### The task switcher's frame

Core refuses the UI Automation focus of the task switcher's frame in File
Explorer (`docs/parity/windows-and-processes.md`, "The Alt+Tab switcher's
pane"), by the element's class and the focus's application.

- Minimum and today: no cross-process call; the class comes from the
  element's cache (the listener's
  `ListenerEvent` shape and the outpost's `Node` shape). The
  application's name is read once per application and console client with
  `QueryFullProcessImageNameW` and kept with its process held open, so it
  never outlives the process; per focus change, one map lookup under a
  lock, `GetExitCodeProcess` and a zero-wait `WaitForSingleObject`.

### The task switcher's items, and a grid item's row and column

Core drops the containers of a switcher item reached with Alt held, and
speaks a grid item's row and column (`docs/parity/focus-announcement.md`,
"Table cell coordinates").

- Minimum: the parent's automation id from its cache, Alt with one
  `GetAsyncKeyState`, and the row and column as two properties.
- Today: the minimum. Every ancestor's request holds
  its automation id (`verbatim_uia::Ancestor`). The requests of an element
  read alone (the focus, its value's selected item, a navigation step's
  neighbour) hold the `GridItem` pattern's availability, row and column
  (`verbatim_uia::Cell`), which costs provider work inside the
  application for each such element; no read of many elements asks for
  them. One
  `GetAsyncKeyState` per reported focus change. A cell read for a focus or
  the review also reads its containing grid: one more call in the focus
  listener's classic read, only for a cell, and none in a remote program,
  which asks a neighbour whether it is a cell, about ten instructions,
  and reads the table only of a cell.

### Core's meeting of chains

Core joins each focus's chain to the previous focus line where they meet
and cuts speech when they share nothing below the desktop
(`docs/parity/focus-context.md`, "Focus-ancestry context"); every reader
whose walk fails goes on from the parent window's own object, read
live, as NVDA's does; each UI Automation
ancestor carries its class name; and MSAA's invisible state is carried.

- Minimum and today: the class name is in the role's cache group every
  UIA ancestor is read with (`RoleCore`); the plain windows of a chain
  at the depth limit are local calls, about four per window.
- Core: the meeting compares each entry of the new line with the previous
  line's, from the focus outward, until one matches, so at most the
  product of the two lines' lengths, a few dozen comparisons for chains of
  ten; the previous line's ancestors to the meeting point are cloned into
  the new line, and the focus request names the ancestors Core already
  knows, so a focus step allocates in proportion to the focus's depth and
  no faster
  (`a_focus_step_allocates_no_more_than_in_proportion_to_the_ancestor_chain`). The
  role-and-name match of the entered containers compares at most as many
  pairs as there are entered containers. A duplicate of the focus makes a
  new line only when it carries a newer reading of a node of the line,
  compared by id, at most the line's length times the duplicate chain's.

### A focus whose parent is a SensitiveSlider, UIA

The outpost follows a UIA `SensitiveSlider` for its value changes while
its thumb is the focus (`docs/parity/focus-context.md`, "A slider that
focuses its thumb"). The cost is accepted (Claude, 2026-10-30).

- Today: for a focus whose parent is such a slider, one connection call
  and one remote operation find the slider's element by the focus's path,
  when the outpost keeps none for it, and one `AddEventHandlerGroup` call
  gives it the value group; the focus leaving it removes that group with
  one `RemoveEventHandlerGroup`. All of it runs on the worker after the
  focus is reported, so none is on the speech path. A repeated focus on
  the thumb, while the outpost keeps the slider's element, makes no call.
- Any other parent: no call. The class name is in each UI Automation
  ancestor's snapshot, so the check reads the focus chain the outpost
  last reported.
- Minimum: the same. UIA delivers no ancestor's event to a registration
  on the thumb (`docs/parity/backends.md`, "UIA event registration"), and
  the listener cannot hand the outpost the slider's element, since a UI
  Automation element cannot pass to another process.

### The system caret's events

The system caret's location change or show (`OBJID_CARET`), handled as a
caret event on the focus (`docs/parity/text.md`), measured from the
outposts' logs over three runs each of `notepad_editing` and
`conhost_editing` (2026-10-20).

- Minimum: no call for an event about a focus that reports its own moves;
  otherwise the caret report's, 1 UIA call remotely.
- Today: each event wakes the outpost's event thread, which drops it while
  the focus has caret events of its own (a UIA focus once it raised one, a
  focused console host terminal); any other wakes the worker, which makes
  NVDA's acceptance test and the readability check with local calls only,
  then reads the caret unless a read since covers it. In `notepad_editing`
  the hook delivered 47 to 52 a run and 3 woke the worker, so 16 to 18
  caret reads a run against 16 with each move read once; in
  `conhost_editing` it delivered 7 and none woke the worker.
- Target: the minimum, met but for the first move after a focus in an
  application that raises both, whose system caret's event comes first.

### The focus-now answer on a text field

The focus-now query's answer for a text field, asked for at Core's start,
after a replaced outpost, and after a menu closes or Alt+Tab, carries the
caret read (`FocusedControl::text`), so the field's line is spoken.
Pinned in `text_field_focuses_cost_exactly`, mockapp's UIA document with
nothing selected. The MSAA edit control's answer is not pinned, because
the MSAA read takes the system's keyboard focus, which no test on its own
desktop can give mockapp.

- Minimum and today: the query's read, 2 UIA calls and 1 window message,
  plus the text pattern's fetch and one program remotely, or the fetch
  and the classic reads; the figures are the test's; met. A selection adds what it adds to a
  reported focus. A terminal's follow-up read is outside the answer's
  count.

### The caret report after a focus, UIA

The caret read of a text focus with its line's formatting: mockapp's
first line has four stretches (bold "alpha", a space, the misspelt "beta",
the line feed). It is counted in the focus's message ("A focus on a text
field"); this entry is the read alone.

- Minimum and today: 1 UIA call remotely, met; classically the calls of
  the generated read's three steps (`caret_line` in the verbatim-outpost
  crate guide), with the default theme or every indication on: the caret,
  a collapsed copy of it, the selection's start compared with the text's
  start when text is selected, the line, the selection between two
  points when text is
  selected, and the line's
  formatting: a collapsed copy of the line (2), for each stretch a copy, `MoveEndpointByUnit`, a
  comparison with the line's end, its text and its attributes in one
  `GetAttributeValues` (5 each), the walk moved on after each but the
  last (3), a `MoveEndpointByRange` to cut the last stretch at the line's
  end, and one call asking the line for its annotation types and the
  attributes whose support is not yet known ("Text attributes").
- The provider's attribute reads with the default theme: the line's
  annotation types and link, then two per stretch, 10, the first time;
  once mockapp's text is known not to support links, 5. With every
  indication on, eleven attributes: 11 asked of the line and 44 of the
  stretches the first time, then 1 and 28 once the four unsupported ones
  are known.
- Time against mockapp, debug build, 200 reports, three runs: classically
  3.16 to 3.46 ms at the median, remotely 0.40 ms (0.50 with every
  indication).
- Bound: the line's stretches, at most 64 a span.

### A focus on a text field

The whole cost of a focus on a text field, its caret read carried in the
focus's one message (`FocusChanged`'s `text`), each the first focus in its
window (`text_field_focuses_cost_exactly`). It is paid for every text
focus the outpost handles, superseded or not, as NVDA reads an object's
text for every focus it queues. A UIA focus's parts:

- the listener's read: 5 UIA calls;
- the outpost's search for its element, made before the report for a focus
  that may have text: 2 UIA calls and 1 connection remotely, 4 calls and
  the connection classically;
- the enrichment: 1 UIA call;
- the caret read: 1 remotely; classically the generated read's calls, its
  line's formatting read in the same program remotely and by calls
  classically, with the default theme's details as with every attribute,
  the same count either way (`text_field_focuses_cost_exactly`);
- the selected text, only when something is selected, a protected field's
  too: 1 remotely, 4 classically.

Counts, with the outpost's verdict on the window made before the focus,
as it is once any event of the window has been handled; at a cold focus
its probe adds 1 window message (above):

- Minimum: each part's own: 9 UIA calls and 1 connection remotely with
  nothing selected, 10 with a selection.
- Today: a UIA document (`text.json`) 9 remotely and 10 with a selection,
  protected or not, each with 1 connection and no window message, so the
  minimum is met remotely; classically 46, and 54 with a selection. A UIA
  terminal (`terminal_reading.json`), its caret read with its focus and
  its baseline read after it, 11 remotely and 64 classically, the
  baseline's generic steps each making their own calls (57 with the old
  read's classic implementation), each with 1
  connection and no window message. A classic edit control through
  MSAA 40 MSAA calls and 6 window messages, 2 of them the roles of the
  focused-state check of a control without the keyboard focus; one of the
  calls is the acquisition of its top-level window's client at its own
  address (`docs/parity/focus-context.md`, "Top-level windows in the
  ancestry"). A focus without text is
  reported before its search.
- A focus that no route finds, such as a windowless one whose walk up
  the listener cut: the application's focused element is read after the
  search, 1 UIA call and 1 connection, and the element found is read as
  any other. The read is made before the focus is reported, so
  in an application slow but not hung the report can wait up to the
  transaction timeout of 5 seconds; the same holds when the listener's
  read of the sender failed; mockapp's "Notes" in `ancestry.json`, which has no
  text pattern, costs the outpost 3 UIA calls and 1 window message, where
  without the read it was not found and its text not read
  (`a_windowless_text_focus_whose_walk_failed_is_found_as_the_focused_element`).
- Measured on 2026-10-22 with `cargo xtask measure` (debug, info level,
  five runs; minimum, P50, P95, P99 and maximum in ms). mockapp's field as
  the first focus in a new application (`measure_focus_new_application`):
  first word event to queued 28.0, 34.2, 44.1, 46.6, 46.6; outpost read
  18.9, 20.7, 25.8, 28.2, 28.2 with 4 calls; the line follows by 0 to 1.
  Of the read, the search for the outpost's element, its first connection
  to a new application, takes 19.0 to 24.3 ms and the caret read 0.8 to
  1.0: a defect against the costing. `measure_focus_text_box` (Windows
  Forms edit controls through MSAA, 8 or 9 calls): first word 14.1, 20.5,
  51.7, 55.9, 56.8, its tail the wait for the reducer.

### A caret key that selects, UIA

Shift with Right Arrow, from a collapsed caret at the start to "alpha"
selected, answered with the line, the character and the text newly
selected.

- Minimum and today: 1 UIA call, met: the caret read's program compares
  the selection's ends with the old ones and reads each change's text
  when they moved. Classically 30: the caret read's calls and the same
  comparisons and text reads, only when the selection moved. A selection
  from nothing or to nothing is one whole change, as NVDA speaks it.

### Say-all, UIA

Reading mockapp's three lines from the caret and moving the caret as each
is reached.

- Minimum and today: 1 UIA call for every twenty units read ahead (one
  `ReadText` of count 20), its end found in the same program, and 2 per
  caret move, a program ends after its act, `Select`, and the `Caret`
  that holds the next baseline is read in the next
  (`uia_text_requests_cost_exactly`, `uia_say_all_batches_cost_exactly`).
  The minimum for a caret move is 1; the second run is the cost of a
  program ending at its act (Claude, 2026-11-21, the request list's
  fallback rule).
- A batch of twenty lines classically, against mockapp's text replaced by
  forty-five short lines (`uia_say_all_batches_cost_exactly`): 109 for the
  first batch and 108 for each later one. Each line after the first costs
  5 (a copy of the line before, collapsed, moved, expanded, its text), since
  UIA keeps a collapsed range collapsed when it moves and expanding
  normalizes from the start alone. The language is read once a batch over
  its whole range (3 calls), and line by line only when that read answers
  "mixed": 33 for `languages.json`'s four lines in three languages.
- Time, debug build against mockapp in its own process, 200 runs, three
  runs: classically 10.0 to 10.6 ms at the median (11.7 to 13.0 at the
  95th percentile), remotely 1.0 to 1.6.

Say-all reads the next batch once fewer than 10 pieces are left to speak
(Dickson, 2026-10-07; `books/dev/src/reference/crates/verbatim-core.md`, "Say-all"), since
ten pieces last far longer than a batch's read. Against Windows 11
Notepad (debug, a 300-line document, eSpeak NG at 376 words a minute, a
piece a line) a batch read in 3.3 ms at the median remotely and 21.1
classically, and the gaps between pieces were 1.5 ms at the median and 14
at the 95th percentile either way, against NVDA's 1.2 and 30.2.

### Wall-clock gain

What remote operations save, measured on 2026-10-07 on this machine,
release build, against mockapp in its own process, 200 runs of each
operation as the worker makes it, with other builds loading the machine.
Medians held within about 0.2 ms across three runs; the worst cases vary
with load, and the process's first program is slower, since it creates
the remote operations machinery. mockapp's providers run on one window
thread, so a real application gains more. Median, 95th percentile and
worst in ms, remote against classic:

- Say-all's caret move: 0.29, 0.35 and 4.4 against 0.40, 4.9 and 9.2.
- A caret key that selects: 0.45, 0.55 and 1.1 against 2.5, 21.5 and 56.8.
- A caret move: 0.41, 0.45 and 0.96 against 1.34, 19.4 and 34.8.

Say-all's batch is timed under "Say-all, UIA".

### A caret move, Win32 edit control

- Minimum: the selection (`EM_GETSEL`), the line as NVDA's
  `_getLineOffsets` reads it (`EM_LINEFROMCHAR`, `EM_LINEINDEX`,
  `EM_LINELENGTH`, `EM_LINEFROMCHAR` at its end and the next line's
  `EM_LINEINDEX`, the text's length at the last line), and `EM_GETLINE`.
  A rich edit control from version 2.0 takes the same with
  `EM_EXGETSEL`, `EM_EXLINEFROMCHAR` and `EM_GETTEXTRANGE`.
- Today: one more, the selection read again before answering, because read by
  parts the caret can be read before the control handles the key and its
  line after (a Backspace said nothing); when the two differ, the
  control's caret event answers instead.
- Target: one fewer, which needs a message reading the caret and its line together;
  none exists.

A word in a rich edit control from version 2.0 is found with two
`EM_FINDWORDBREAK` messages, three when the first word found ends at or
before the offset, and the text's length (`EM_GETTEXTLENGTHEX`) once per
request, to find no word at the end, as NVDA does.

An answer that compares selections is judged in Core: a value change of
the control waiting in the event queue when the answer arrives makes the
difference general terms, with no call and no wake.

### A caret report, Win32 edit control

- Minimum and today: 5 window messages with nothing selected before or
  after, the comparison of offsets being local; 7 for a selection no key
  made, its text read with `WM_GETTEXTLENGTH` and `WM_GETTEXT`; met. A
  comparison in general terms reads the new selection's text with the
  same two messages instead.
- Beside the calls: the two offsets kept and, for a report that compares a
  selection, one sync, one scan of the reducer's waiting entries, and a
  second program, two more wakes. Each value change of the focused
  control locks the edit controls' anchors once.

### Typed-character echo

The echo itself makes no call: the hook translates the key locally
(`ToUnicodeEx`). The caret event the typing causes is one caret report.

### A terminal output line

A focused terminal's text changed: the outpost reads it and sends the read
to Core, whose rules judge it (`books/dev/src/explanation/design/terminal-model.md`, "The read"
and "Where it runs"): the window batch of Core's terminal reader
(`verbatim_core::terminal::reader`), one program
of the text from a screen above the last read's screen to the document's
end in one `GetText`, with the screen, where the next read starts, the
document's first row, and the caret and its line. Measured against
mockapp's `tests/fixtures/terminal.json` (`tests/terminal.rs`).

- Minimum and today: 1 UIA call for every read, the first after the
  focus included (`new_output_is_said_line_by_line_remote`), and for a
  read that takes a plain screen's colours once a colour read has found
  the screen's size; the worst case's colours take five more. A colour
  read with no size kept or at another size than the one kept, a
  terminal's first or the first after a resize, makes one call more, and
  a screen wider than 300 cells always does
  (`terminal_reader_colours_execute_exactly`, and `mockapp`'s
  `colours_are_read_as_exact_runs_both_ways` for the resize). The size is
  kept for each terminal, so two panes of different sizes read by turns
  cost one call a read
  (`two_terminals_read_by_turns_each_keep_their_own_size_both_ways`).
  Classically, one call per provider method of each step's calls.
- Inside the application, the read's program calls the provider as often
  as a purpose-built program would, 47 times for a read from a start
  (`terminal_reader_reads_call_the_provider_exactly`): the text's element
  is imported once, and its pattern, its document range and the
  comparison of the two starts are read once. Each import of an element
  is 5 calls to the provider, and Windows Terminal answers a call slowly
  while it echoes a key.
- Bound: one call whatever the history and however many lines changed; the
  text read grows only with the output since the last read.
- A caret key is held for a read before it is sent on, which in a terminal
  is a snapshot. A terminal's text change forgets no selection and takes no
  lock on the anchors.

### A terminal's caret

A terminal raises no caret event for every character echoed, so every
read takes the caret and its line in the same program (the window
batch's `Caret` step and its line), and Core takes it as its
caret. A caret event of either terminal reads the terminal itself.

### A terminal flood

What a flood costs the terminal, measured on 2026-10-07 on this machine,
debug build, ten thousand lines written as fast as PowerShell writes them
into a full scrollback of 9,001 lines, each time one flood's stopwatch:

- The console host takes 1.6 to 1.9 seconds with no screen reader. It
  raises about 13,600 text change and caret events per flood at about 40
  µs each to a listening client, so merely subscribing makes it 2.2 to 2.6
  seconds, a cost every subscriber pays. About 0.15 seconds of that is the
  subscription's base cache request; a one-property request stalled the
  console host for minutes, so it is not used.
- Windows Terminal takes 1.4 to 1.6 seconds with no screen reader and 1.5
  to 1.7 with Verbatim; it raises about 60 text events per flood.

The outpost reads whenever the text changed, coalesced with no fixed delay
(`books/dev/src/explanation/design/terminal-model.md`, "Reading rules", rule 1), and logs each
read's time, calls and size at debug level; reads and bytes per scenario
are under "A terminal's reads, live". Core asks for new output as it hands
a group's last line to speech, so "skipped" starts within 1 ms of that
line ending in both terminals. A starved machine slows a flood far more
than reading it does: twelve busy threads made the flood 75 to 99 seconds
in Windows Terminal with no screen reader. Core's flood policy keeps a lost read's
kind on each waiting line, so handing a line on walks nothing; a lost
read counting none walks the queue once.

### A terminal's rotation

How far a full history rotated between two reads is settled by the read
itself (`books/dev/src/explanation/design/terminal-model.md`, "The read" and "The rules in
detail"): every read starts a screen above the last read's screen, so that
screen stays inside it for a rotation of up to two screens less a row. A
rotation past that keeps no row of the last read and is a lost read,
handled within itself; nothing more is read.

Measured on 2026-10-24 on this machine, release build, 120 by 30, a full
history of 9,001 rows: in the console host the read program's snapshot
takes 0.45 to 1.06 ms for a rotation of 0 to 1,000 rows, 7,318 UTF-16
units. A terminal's first read takes only the
screen; when the document goes on above it, it is read again at once with
a screen of rows above, one such snapshot each time the outpost begins
reading a terminal.

The memory's and rules' time from a read's text to its speech, by
`crates/verbatim-text/tests/terminal_cost.rs`, an ignored test (`cargo
test --release -p verbatim-text --test terminal_cost -- --ignored
--nocapture`): a 120 by 30 terminal of each kind with a full history,
every read timed 31 times with a fresh reader. Measured on 2026-10-26 on
this machine, medians over both terminals and two runs, moving by up to
0.3 ms between runs and 0.6 for cases marked bimodal (the heap handing
back pages or not). These figures are for the alignment's lookups by row
hash in hashed maps; with the `BTreeMap`s and `BTreeSet`s it uses now
(`books/dev/src/reference/testing.md`, "The crates on a reducer's path"), measured on
2026-11-01 over six runs, the lost reads cost 12 to 26% more, the
overflow 30 to 31% more, the clear and reprint 26 to 28% more, and the
bimodal wide lines 36 to 62% more:

- A rotation of 58 rows, settled in one read: 37 to 42 µs.
- Since 2026-11-27 a lost read is handled within its own read, of two
  screens ("A terminal's count read"); one run that day, medians over both
  terminals: a rotation of 61 rows, and of 1,000 rows, each a lost read: 30
  to 36 µs; the same 1,000 rows of lines one cell short of the width 36,
  of Cyrillic text 50 to 51; over a 32,766-row history 30.
- An overflow of 10,000 lines keeping nothing of the last read, 60 lines
  spoken, one run on 2026-11-27: numbered lines 31 to 32 µs; lines one
  cell short 34 to 35; Cyrillic 46 to 48; lines of two rows 30 to 31.
- A clear and a reprint of 8,905 rows, the read and its count read, one
  run on 2026-11-27: 48 to 49 µs.
- 1,000 lines of one repeated line, an ordinary read: 46 to 49 µs.
- 1,000 lines walking through the last screen's texts, so only the screen
  is aligned: 1.0 ms.
- 8,000 lines drawn from the last screen's texts then 60 new lines, which
  was the subsequence's worst case over a whole document, 1.7 to 1.9 ms: a
  read of two screens, 30 µs (one run, 2026-11-27).
- A screen of 29 rows of Chinese text each rewritten with its last
  character changed, every row paired with its old row by likeness: 1.0
  ms.

The bound is what the work must touch: hashing and copying every row's
text once (about 0.1 ms a megabyte each), the vectors kept per row, and in
the subsequence each of the last read's rows compared with each row
sharing its text. No case allocates a block of a megabyte or more, because
such a block takes pages of its own at about 120 µs a megabyte to fill and
free; a read's rows share strings of about 64 KB or 1,024 rows
(`books/dev/src/reference/crates/verbatim-text.md`, "`Text`").

### A terminal's count read

After a start that shrank under a clear, a lost read is read once more as
a count read, whose next start's probe moves to the text's start in one
`Move`, counting the rows above the read
(`books/dev/src/explanation/design/terminal-model.md`, rule 6). The
provider walks every row above the read in that call, holding the
console's lock in the console host and the terminal's lock against its
output thread in Windows Terminal, so the program's output waits while it
walks. Measured on 2026-11-27 on this machine by a probe outside
Verbatim, the managed UI Automation client's `MoveEndpointByUnit` by
lines from a collapsed range at the document's end to its start, against
`GetText` of the whole document, 25 runs each: the walk took under 1 ms
in a full console history of 9,001 rows, in one enlarged to 32,766 rows,
and in Windows Terminal's full history, where the whole document's
`GetText` took 24 ms, 93 ms and 6.4 ms at the median. No test pins these
figures. In the replay of the Claude Code and Pi recordings
(`crates/verbatim-core/tests/terminal_transcripts.rs`, counted once in a
scratch run on 2026-11-27), 0 to 3 reads a recording have their start
refused and none asks a count read, as none asked the whole document
before.

### A full-screen program's exit

Measured on 2026-10-25 on this machine by a probe outside Verbatim (a
release build making the read program's calls one at a time), 120 by 30
with a full history of numbered lines.

- The read after a full-screen program closes starts at the range kept at
  the alternate screen's top, which lies above the next read's start, so
  it is the whole document: 1,098,120 UTF-16 units in the console host and
  1,101,779 in Windows Terminal, its `GetText` 28.6 to 30.5 ms and 11.3 to
  11.6 ms while the terminal's writer waits, against 0.44 to 0.60 and 0.77
  to 1.29 for two screens. It is paid once per close over a full history,
  and stays (Dickson, 2026-10-25), because a start no higher than two
  screens above the end would miscount a fresh or cleared screen's output.
- The console host's scroll update counts rows the text moved up in its
  window, which equals the rotation only with a full buffer outside a
  scroll region (8,950 events while 9,000 lines filled the buffer with the
  first row unchanged), so Verbatim does not use it (Dickson, 2026-10-25).

### What Core last spoke of the focus

Core keeps, beside the reading of the focus it holds, what it last spoke
of it (`SpokenRecord` in `crates/verbatim-core/src/state.rs`), against
which name, value, description and state changes are compared
([verbatim-core](crates/verbatim-core.md), "Focus"). Its bound: per focus change, each new ancestor searches
the previous focus line's entries, as the entered containers already
search the previous chain, so the work grows with the depth of the
application's focus line.

### A terminal's reads in Core

Each read crosses the pipe as the outcomes of its batch's steps, is read
back as a snapshot by Core's terminal reader and is aligned on the reducer
(`books/dev/src/explanation/design/terminal-model.md`, "Where it runs"). Measured through
`reduce` by `crates/verbatim-core/tests/terminal_cost.rs`, an ignored test
(`cargo test --release -p verbatim-core --test terminal_cost -- --ignored
--nocapture`): a 120 by 30 terminal of each kind with 9,001 numbered rows,
each input carrying a read timed 31 times from a clone of the state
before. The reducer's time is the whole step; the parse, of the input's
JSON, runs on the reducer's thread before the step and is timed apart;
sizes are the unpadded snapshot's JSON. Measured on 2026-11-26 on this
machine, three runs, medians in µs over both terminals:

- An ordinary read of one new line: 1,329 to 1,354 bytes, of which the
  screen 264 to 272; reducer 73 to 76; parse 7.
- A rotation of 61 rows, and a lost read after 10,000 lines, each read
  alone since 2026-11-27: 1,347 to 1,462 bytes; reducer 60 to 63; parse 8
  (one run, 2026-11-27).
- A full-screen program's exit, its read the whole document: 72.0 to 72.2
  KB; reducer 1,460 to 1,697; parse 125 to 130.
- A clear and a reprint of 8,905 rows, and `clear; dir`, a clear and 100
  lines: the read, 2,061 to 2,279 bytes, 42 to 44, then the count read of
  as many bytes, 57 to 64 (one run, 2026-11-27).

Every case is within the reducer's budget of 2 ms a step
(`docs/design/communication.md`, decision 9) at the median; the
full-screen program's exit, its read the whole document, comes nearest
(1,838 to 1,855 µs on 2026-11-27, its slowest runs 2.2 to 2.3 ms).
The alignment of a whole document stays on the reducer (Dickson,
2026-10-26, who would rather optimize than move it off as an effect, when
every case measured 1.1 to 1.9 ms). The read's form is not the cost: the
same benchmark on the old read's answers, run the same day on the commit
before Core read by batches, gives 1,422 to 1,547 for the rotation, 2,916
to 3,109 for the lost read, 1,466 to 1,878 for the exit and 2,645 to 2,981
for the clear and reprint, and 2 to 7 µs less for a small read. What
raised the whole documents' times since 2026-10-26 has not been found.

Where a whole document's time goes (2026-10-26, median µs, three runs a terminal):
making the rules' read 2 to 37, the text taken unpadded and copied once;
the split into rows 265 to 350; the alignment 321 to 460; the rules' pass
with the speech of 9,000 lines 469 to 689, each line's speech sharing the
read's text (`Speech::Line` holds a `Text`); handing speech to the flood
policy nothing, every text moved; freeing the step 30 to 270; the flood
policy 123 to 178, a line past the backlog's bound never made a string.
Page faults: 330 to 400 for the lost read, 16 to 390 for the clear and
reprint. What remains is the memory's and rules' work on every row ("A
terminal's rotation") and the page faults of the heap taking pages back;
Core's own part is about 0.2 to 0.5 ms.

The outpost's conversion of a read's text, in one pass into buffers made
for each read, its text sized up front, and its writing in the answer
sent to Core (`text::trim::unpadded_utf16`; the ignored
`measure_conversion` in `crates/verbatim-outpost/src/conversion_measure.rs`,
which now builds the batch answer of a read; release, 2026-11-01, eleven
runs, on the terminal's own reply that the batch answer replaced): a whole document of 9,031 rows of 120
cells 1,947 to 2,128 µs with 78 to 80 page faults in Latin text, 2,036
to 2,180 µs with 95 to 98 in Cyrillic; an ordinary read of two screens
20 to 27 µs; 64 KiB, the write buffer, kept after a whole document. Paid
in the outpost, once per whole-document read.

### A terminal's reads, live

Measured on 2026-10-26 on this machine, release build, every read sent to
Core, one run of each scenario, before a terminal's text moved to the
frame's raw section.

- Messages: one per read; a flood sent 1,911 in the console host and 252
  in Windows Terminal, a full-history flood 3,906 and 154, the key
  scenarios 2,420 and 2,991.
- The reducer's time per input carrying a read: a live read 101 to 116 µs
  at the median and 182 to 406 at the 99th percentile, an answer to
  Core's request 53 to 83. Over the 2 ms budget: the whole document after
  a lost read, 2.0 to 2.3 ms, a read no longer taken since 2026-11-27, and 3 of the 1,822 reads of `conhost_flood`,
  the largest 4.7 ms; no key scenario's step (the largest 1.35).
- Wake-ups: sending every read to Core costs 2.6 percent more wake-ups of
  all processes over the console host's flood and 2.5 percent over Windows
  Terminal's than keeping reads in the outpost (Dickson, 2026-10-26). A
  clock rewriting one line once a second for 30 seconds: the console host
  read 117 times, the second identical read of each tick not sent; Windows
  Terminal 58; the reducer woke 94 and 101 times. Pi and a streaming
  Claude Code reply were not measured.

Colours: in `measure_keys_conhost` 439 of 911 keys found a read ended
after the key without colours and read again at once, about one remote
operation and message more for every other key; 39 of 911 in Windows
Terminal. A key costs as many coloured reads as its window holds: 1.0 to
1.33 in the console host and 0.90 to 2.09 in Windows Terminal.

A read by the reader's batch costs more than the purpose-built read
program that Core sent before it.
Measured on 2026-11-26 on this machine, debug build, three runs of each
of `measure_keys_conhost` and `measure_keys_windows_terminal` together: a
key's time to its speech queued is a median of 9.1 to 9.3 ms against 7.6
to 7.8 ms, its 99th percentile 54 to 57 ms against 52 to 56 ms; the
outpost's time for a request is a median of 3.4 to 3.5 ms in the console
host against 3.1 ms, and 2.6 to 2.7 ms in Windows Terminal against 2.1
ms. A coloured read's round trip as Core sees it, from the request
written to its answer parsed, is 4.5 ms in the console host against 3.9
ms, and 4.8 to 4.9 ms in Windows Terminal against 4.3 to 4.4 ms. Where
the 0.6 ms goes, by the timestamps of Core's and the outpost's logs:

- 0.2 ms from the request written to the outpost having parsed it: the
  batch is 13 to 15 steps of JSON where the old request was one small
  operation.
- 0.2 ms in the outpost's handling in the console host, and none
  measurable in Windows Terminal. The program executes about 300
  instructions without the colours where the old one executed 90, at
  about 0.7 µs an instruction in the console host, and the outpost
  plans and reads back 13 to 15 steps.
- 0.1 ms writing the answer and parsing it in Core.

A key takes two such reads. The parsing and the planning are Rust code,
built without optimization in this measurement; the cost in a release
build has not been measured.

From the last key the hook saw to the speech queued, announcements of one
character, a space or "blank", minimum, P50, P95, P99 and maximum in ms:

- The typing echo: `measure_keys_conhost` (752) 1.3, 4.1, 6.4, 10.0, 17.8;
  `measure_keys_windows_terminal` (623) 0.8, 21.4, 54.3, 58.2, 59.3.
  Windows Terminal's median of about 21 ms is one frame.
- Windows Terminal's caret keys and Backspace (74): 3.7, 5.5, 44.9, 262.2,
  288.0. Its tail is Backspace at 33 ms a key: each held key waits for the
  result of the key ahead (`books/dev/src/explanation/design/key-holding.md`, "Keys behind a
  held key"), answered only when it draws 20 to 80 ms later, so the keys
  queue; the tail varies from run to run. The console host's caret keys
  are under "A caret key's reads, UIA".

### A terminal's upward search

Moving to a command mark above the rows Core keeps searches for the mark's
line's first row, unpadded (Dickson, 2026-10-26), each way from the mark's
place: one batch of Core's terminal reader
(`verbatim_core::terminal::reader::search_batch`), two moves and a
`FindText` toward the text's end and one toward its start, one remote
operation. Each way takes at most 20 matches that start a row, and Core
keeps at most 20 of the two ways', each checked by its line's hash,
because the console host's `FindText` also matches a longer row with the
same start. A failing call ends that way, and the program makes none of
the calls on the range Windows Terminal returns for nothing found that
would end it ([verbatim-uia-rops](crates/verbatim-uia-rops.md), "The
generic text operations added for a terminal"). A hit within a row is
passed over and counts as a call, and each way makes at most 100 `FindText`
calls (`SEARCH_CALLS`; Dickson, 2026-11-26), because a one-letter needle
would otherwise walk the whole history.

- Calls: a line found once at its place makes 5 `FindText` calls by the
  program, the search of the whole text that the two ways share, the
  search for text no terminal holds, the line, and a miss each way. At
  most 202: 100 each way and the two over the whole text. A press, at
  most three searches, makes at most 606.
- Instructions: pinned in `instruction_limit.rs`'s
  `searches_execute_exactly`, one program at the bound, under half the
  limit.
- Time against mockapp, debug, the median of 20 runs: a line found once
  0.6 to 0.9 ms by the program and 2.6 to 3.4 by calls; at the bound,
  with 40 matches taken, 3.7 ms by the program and 121 by calls. The
  search program this batch replaced, bounded at 100 calls for both ways
  together, took 0.4 ms for a line found once and 0.9 at its bound.
- Time in a real terminal: one `FindText` costs 0.1 to 0.2 ms by calls
  wherever the text is, and about 3 inside a program, against either
  terminal with a full scrollback of 9,001 lines, so a search at the
  bound is estimated at about 600 ms. On GitHub's runner one search of at
  most 100 calls in Windows Terminal took 6.4 s
  (`docs/flaky-tests.md`); at that rate a search at both ways' bounds
  outlasts a press's due time of 11 s, and the press says nothing
  (`books/dev/src/explanation/design/terminal-model.md`, "Limits").

The reading itself never searches: its read program keeps a range where
the next read starts.

### A terminal review command above the last read

Figures in this entry and the next follow from the code and were not
measured. Nothing in either is on the event or speech path.

- A review command whose place lies above the rows a terminal's memory
  keeps makes at most one history read, one remote operation
  (`review::History`, the terminal reader's `history_batch`) from two
  screens above the place to the document's end (Dickson, 2026-10-25).
- The second screen above lets up to a screen of output scroll while the
  read is out without a second read, at about 0.12 ms.

### A terminal's command marks

- Setting a mark makes no call and no wake-up; numbering a read is one
  counter in the outpost (Dickson, 2026-10-26).
- A move between marks costs one fresh read per press and a walk over the
  marks and rows in the reducer; a mark above the rows Core keeps adds one
  search per mark tried ("A terminal's upward search"), an estimated 60 ms
  when its line is the nearest of 20 rows starting with its text and
  about 600 at both ways' bounds, by the estimate of 3 ms a call; the
  time GitHub's runner took is under "A terminal's upward search". A
  press makes at most three searches (`review::MARK_SEARCHES`) under its
  one due time, and never asks for the same answer twice.

### A terminal's status bar

"Report status bar" costs one fresh read per press and a walk up the
memory's last screen in the reducer; the third press's copy is the
shell's clipboard write (Dickson, 2026-10-26).

### A terminal's colours

Every read of a focused terminal that begins in a key's window, the 300
ms after it, reads the screen's colours too, each row's runs of one
foreground and background (`books/dev/src/explanation/design/terminal-model.md`, "Lists and
colours"; `books/dev/src/reference/crates/verbatim-uia-rops.md`, "The colours").

Each row is checked whole, a row of several colours in chunks of 16
cells (`verbatim_uia_rops::COLOUR_CHUNK`, the fastest of 8, 16, 30 and
120 on Pi's screen), and a chunk of several cell by cell, so a plain row
costs one check (`books/dev/src/reference/crates/verbatim-uia-rops.md`, "The colours", gives
why). Reading every cell separately would cost about 18,000 instructions
and 55 to 70 ms in the console host for any screen.

Measured on 2026-10-24 on this machine, debug build, 120 by 30, in the
console host and the pinned Windows Terminal 1.24.12741, medians of 20
reads against the same read without colours:

- A plain shell screen (bash's, 30 rows, 30 runs): 1,349 instructions in
  the read's own program; 2.6 ms more in the console host (2.9 against
  0.35) and 1.6 in Windows Terminal (2.1 against 0.48).
- PSReadLine's coloured command line (2 rows, 4 runs): 555 instructions;
  1.9 ms more in the console host and 1.2 in Windows Terminal.
- Claude Code's screen (8 rows, 8 runs): 425 instructions; 1.0 and 0.7 ms
  more.
- Pi's colourful screen (30 rows and 39 runs in the console host, 23 rows
  and 32 runs in Windows Terminal): two programs, 3,451 and 457
  instructions, and 3,451 and 163; 8.0 ms more in the console host (8.3
  against 0.35) and 4.9 in Windows Terminal (5.4 against 0.46).
- The worst case, every cell's colours differing from its neighbours',
  reverse video on every other cell and true colour throughout (3,600
  runs): six programs, the read's of 4,151 instructions and five of
  4,099 or fewer (24,644 in all), 72 ms in the console host and 31 in
  Windows Terminal.

So colours cost 1 to 3 ms on an ordinary screen and up to 8 on a
colourful one, on each read in a key's window ("A terminal's reads, live"
gives the reads a key), after the key reached the program. Each check or
cell is a provider call inside the program, about 2 to 6 µs; no wake-up
is added.

## Newer UIA features

The UIA features newer than Verbatim's first UIA code, measured on
2026-10-07 on this machine, release build, against mockapp in its own
process; the counts are pinned by `call_counts.rs`.

### Event handler groups

Every `verbatim_uia::Registration` registers its subscriptions as one
`IUIAutomationEventHandlerGroup`, one `AddEventHandlerGroup` per element of
its scope, as NVDA does, so the focus listener's three desktop-wide
subscriptions (an element selected, a menu opened, notifications) are one
registration with one thread and one client. A registration runs on the
process's registering thread and makes no counted call
(`uia_event_registrations_cost_exactly`), the same with remote operations
on or off.

- Registering the listener's group takes 9.9 ms at the median (11.9 at
  the 95th percentile, 30 runs).
- The outpost's focus-following property subscription is registered on the
  focus alone (`docs/parity/backends.md`, "UIA event registration"),
  because the reducer acts only on the focus's own changes, and UIA
  delivered no ancestor's event under NVDA's scope of the focus with its
  ancestors either. Moving it to a focus inside a group takes 0.75 ms at
  the median (1.14 at the 95th percentile, 30 runs). That is the warm
  cost, with UI Automation's copy of the element's runtime id fresh. The
  outpost moves the registration to elements it keeps
  (`crates/verbatim-outpost/src/outpost/shell.rs`), and one held past UI
  Automation's periodic sweep is cold: registering on it reads the
  runtime id from the provider again, and so does moving the registration
  to the element it already follows, which warm costs the application
  nothing (`books/dev/src/reference/uia-bugs.md`, "UI Automation's copy of an element's runtime
  id lapses").
- A text focus's caret, text and active text position changes as one
  group on the focus, as browse mode (the browse phase) will register them
  (`uia_active_text_position_costs_exactly`):
  registering it on mockapp's text takes 0.89 ms at the median. An active
  text position change is
  kept as a position without reading anything.

### Event caches

UIA fills an event registration's cache request inside the application
for every event, so each request holds only what is read from it.

- The listener's desktop-wide registrations carry NVDA's base cache
  request, thirteen properties and the Text pattern, as the
  `verbatim_uia::ListenerEvent` shape with two more; the rest is read from
  the sender. An element selected also carries what Core speaks of an
  item selected in a focused list, 25 properties more
  (`verbatim_uia::ListenerSelection`: the value, states, description,
  keyboard shortcut, grid row and column, position in set and level, not
  the rectangle), whatever the theme (Dickson, 2026-10-29): a property
  read more inside the application for each, per selection event, paid
  for every selection on the desktop, spoken or not.
- The outpost's text registration asks for 3 properties (`TextEvent`),
  since the worker reads the text itself, and its property registration
  for 25 (`PropertyEvent`), without a node's details or its off-screen
  state (`books/dev/src/explanation/design/uia-shapes.md`, decision 9);
  its automation id, with the Text pattern, tells Core whether a
  suggestions change off the focus is a suggestions field's, one property
  read more inside the application per property event and no call across
  processes.
- A help text change and a `ControllerFor` change on the focus each read
  what they need when handled, one call, as NVDA does
  (`a_focus_s_help_text_and_suggestions_are_followed`); the first after
  Enter in Settings' search box waits 138 to 164 ms in that call while
  Settings lays out the page.

### Text attributes

The classic reads fetch a stretch's attributes in one
`IUIAutomationTextRange3::GetAttributeValues` call; the provider's work is
one `GetAttributeValue` per attribute either way. The caret's read reads
the attributes the theme asks for among those the control supports
(`docs/parity/speech-audio.md`, "Which text attributes are fetched"):
while an attribute's support is unknown the line is asked for it once,
and "not supported" stops it being asked again for that control. The
line is asked for its annotation types first, and its stretches only when
it has some, so a line with nothing to read is not walked. The counts are
pinned in `call_counts.rs` ("The caret report after a focus, UIA") and
the learning in `crates/mockapp/tests/text.rs`.

- A line of 14 stretches without spelling errors, as a terminal's line
  is, with the default theme: 9 calls classically and no walk either way.
  In Windows Terminal, which supports neither annotations nor links, the
  caret's read costs 0.43 ms remotely on a line of one stretch
  (`experiments/the-terminals-report-no-language-links-or-annotations/readme.md`,
  "What reading them costs").
- Medians, release, against mockapp, 200 reports after 20 to warm up,
  three runs: `text.json`'s line 0.35 to 0.55 ms remotely and 3.4 to 4.6
  classically (every indication on 0.43 to 0.70 and 3.4 to 4.0); the
  14-stretch line 0.30 to 0.37 and 0.82 to 1.3 (every indication on 0.47
  to 0.61 and 9.2 to 10.6, 94 calls).

### A value's selected item

The selected item that is a focus's value
(`verbatim_uia::map::value_from_selection`) is read through
`SelectionPattern2`'s `FirstSelectedItem` where the provider has it, and
through the `Selection` pattern where it does not, classically and in the
focus's program (`books/dev/src/reference/crates/verbatim-uia.md`). Pinned over
`tests/fixtures/combo_box.json`, whose looping selector has
`SelectionPattern2` and whose combo box does not
(`uia_selected_children_cost_exactly`). Classically one
`BuildUpdatedCache` on the container caches both the property and the
pattern, so a provider without `SelectionPattern2` costs no extra call.

- With `SelectionPattern2` classically: 2 UIA calls; without it, 3 (the
  cache, `GetCurrentSelection` on the cached pattern, the item's cache).
- Inside the focus's program: 1 call either way.

## Text range conformance

Verbatim's text range code follows Microsoft's guidance ("Using
IUIAutomationTextRange", "Understanding Performance Issues When Using the
Text and TextRange Control Patterns", and the reference pages of
`ITextRangeProvider` and `IUIAutomationTextRange`); each rule is pinned
by `call_counts.rs` on both paths.

- A stretch whose attribute is "mixed" is read again by its words, and a
  mixed word by its characters, as NVDA does, up to 64 stretches a span,
  because a format unit that does not end where italics change, as both
  terminals' do, would lose them. `italic.json`, every indication on: 82
  calls classically; 1 remotely, twelve stretches and 84 attribute reads.
- A range is expanded without collapsing it first, and not collapsed after
  a move, because `ExpandToEnclosingUnit` normalizes from the start alone
  and a collapsed range stays collapsed when it moves.
- `GetText` is given a length except in a terminal's reads, bounded by
  lines (Dickson); a failed attribute read is "not supported", told apart
  from "mixed"; a backward move answered with a positive count is
  corrected, as NVDA does (`docs/parity/speech-audio.md`, "Text range
  moves").
- Left for a decision: a provider without a unit silently uses the next
  larger one, which no call detects; only the terminals' paragraph and page
  are refused.
- Not used yet: `FindAttribute`, `GetChildren`, `RangeFromChild`,
  `GetVisibleRanges`, annotation objects, `IsHidden` and
  `ShowContextMenu`.

## The instruction limit

UIA stops a remote operation that executes too many instructions, with
`InstructionLimitExceeded` (2). The limit is not published; measured on
this machine against mockapp, it is exactly 10,000: a loop of 2,498
passes runs, and one more instruction stops it
(`the_instruction_limit_is_measured`). A run that exceeds it is answered
classically for that call (`Path::Fallback`), at hundreds of calls;
programs are not made resumable (Dickson, 2026-10-07).

A count is taken by running the program's counting form
(`verbatim_uia_rops::counting`), which executes twice as many
instructions, so only programs under half the limit can be counted.
Pinned exactly in `crates/mockapp/tests/instruction_limit.rs`, worst case
first, the share of the limit in brackets:

- The focus ancestry: 3,072 (31 percent) for a list sixty groups deep,
  every ancestor returned under the depth limit of 64, with the selected
  item, whose read in a try block costs 3; 2,237 at a depth limit of 30;
  1,276 for a list whose group is known. A deeper tree adds about a dozen
  a level beyond the depth limit.
- The outpost's path walk 1,219 down sixty-two levels, 233 down one, and
  218 to an element not found.
- Object navigation, a `Related` step with its nearest window, and a
  node's `Read`: `batch_object_shapes_execute_exactly`, about 10 percent
  at its worst, sixty-two levels below its window.
- The tree dump, a `Descendants` walk of the raw view, each run at its
  sixty children (`CHILDREN_PER_RUN`) or sixty-four waiting elements:
  `batch_object_shapes_execute_exactly`, about a third of the limit a
  run, each element read alive at the run's end.
- A focus's states with its dialogs' children: 2,233 (22 percent) for a
  run stopped at its sixty children (`DIALOG_CHILDREN_PER_RUN`) in
  `wide.json`'s hundred items, 442 for a button with its dialog window's
  four children.
- The controlled selection, a `Related` controller-for and a
  `Descendants` of every node it found, fused: pinned by
  `batch_object_shapes_execute_exactly` for a controlled list of a
  hundred items, its runs about a third of the limit each. The
  controlled list is the one bound the application sets (Settings'
  search suggestions were 25).
- The caret read (`caret_reads_execute_exactly`): 4,446 (45 percent) for
  a line of 64 stretches reached by walking a mixed stretch by words and
  characters, eleven attributes, and ten characters selected; 131 for the
  report after a focus on plain text with the default theme, nothing
  selected, so the selection is not read. Where every stretch is mixed
  (`mixed.json`, `densely_mixed_formatting_executes_exactly`), each adds
  249: 2,195 for 17 stretches and 4,187 for 33,
  so 64 come to about 8,000 (80 percent), under the limit but uncountable.
  It is the one program that can come within a factor of two of the limit,
  bounded by the 64 stretches.
- Say-all's twenty lines (`say_all_batches_execute_exactly`), about 7
  percent, in three languages from a held position or from the caret. It
  does not grow with the lines' length.
- The review copy's selection, two programs, the reads before the act
  with the act, then the reads after it
  (`range_selections_execute_exactly`).
- A batch's text shapes at their caps
  (`batch_text_shapes_execute_exactly`): the caret tell with 64 format
  stretches and every attribute, the largest at about 45 percent, a
  caret key's starting read for Delete, review's next word, review
  select, a copy and say-all's 32 lines, each under a tenth of the limit
  but the caret tell.
- A terminal's colours: a program reads rows while a worst-case row (887
  at 120 cells) fits its budget of 4,600, so a row wider than about 300
  cells is read alone, and one wider than about 1,300 is answered
  classically. The programs' counts on a 120 by 30 screen are pinned with
  the reader's batches, below.
- A search each way from a row, two moves and two `FindText` steps: one
  program, pinned in `instruction_limit.rs`'s `searches_execute_exactly`
  at a typical size and at its bound, a hundred calls and twenty matches
  each way, under half the limit.
- The generic text operations composed as a read of a terminal's window,
  which only tests send until the terminal's redesign: one program, pinned
  in `instruction_limit.rs`'s `generic_window_reads_execute_exactly`, a
  first read and one naming both marks, with no loop; and `ReadColours`'
  programs after it on a 120 by 30 screen, pinned in
  `generic_colours_execute_exactly`, six in the worst case, read with no
  size kept, and a plain screen's colours in the read's own program.
- The batches of Core's terminal reader (`verbatim_core::terminal::reader`),
  which carry a focused terminal's full reads and history reads: each one
  program with no loop,
  pinned in `instruction_limit.rs`'s
  `terminal_reader_batches_execute_exactly`, and a coloured read's
  programs on a 120 by 30 screen in
  `terminal_reader_colours_execute_exactly`: a plain screen's read is one
  program, colours and all, and the worst case's is six, the read's own,
  which stops at the colours' budget under half the limit, and five
  colour programs; a read with no size kept runs the read's program and
  then the colour programs, one for a plain screen and six in the worst
  case.

## Memory use

Measured on 2026-10-24 on this machine, release build, default settings,
eSpeak NG, before Core kept any terminal memory: every process sampled
four times a second with `Get-Process`. Private bytes (the commit) is the
figure to compare, since outposts share most of their working set's
pages. Workloads: idle at Verbatim's Settings dialog; the console host and
Windows Terminal, 120 by 30 with 9,001-row buffers, with a small then a
full history; a 10,000-line flood in each with output reported; both
closed. Private bytes and working set, steady, in MB:

- `verbatim.exe`: 7.5 and 33.4 idle, 8.2 and 32.5 at the end; no terminal
  workload moved it by more than 0.3.
- The focus listener: 3.6 and 19.8 idle, 4.0 to 4.1 private with Windows
  Terminal.
- The outpost for Verbatim's own window: 2.2 and 13.1.
- The console host's outpost: 3.4 to 3.6 and 18.9 to 19.5; Windows
  Terminal's 3.0 to 3.2 and 17.6 to 18.0.
- Spare outposts, two at a time: 1.9 to 2.1 and 12.3 to 12.9 each.
- The synthesizer host: 2.5 and 9.3 to 9.4, floods included.

In total about 23 MB private idle, 28 MB with both terminals open, and 24
MB after; neither a full history nor a flood moved a terminal's outpost by
more than 0.3 MB.

### The terminal memory's cost, estimated

Core keeps a terminal memory (`TerminalMemory`,
`crates/verbatim-text/src/terminal_rows.rs`) and the reading rules'
per-row state (`TerminalReader`, `terminal_reading.rs`) for every terminal
it has read, each Windows Terminal tab its own, at most 16, the least
recently read forgotten first (`SrState::terminals`;
`books/dev/src/explanation/design/terminal-model.md`, "Where it runs").

Once a read is handled only the screen, the rows written below it and the
screen above are kept (`TerminalMemory::trim`), so the memory does not
grow. Measured on 2026-10-25 with a counting allocator, release, 120 by 30
in the simulated console host with a full history: 21 KB after 100,000
numbered lines read 20 at a time, 20 KB after a flood of 10,000 numbered
lines read whole, 27 KB after a flood of lines one cell short of the
width. A whole-document read raises the rules' peak by 3.6 MB for numbered
lines and 5.6 MB for lines one cell short, an ordinary read by 27 and 36
KB. Core also holds the snapshot while aligning it, 72 to 160 KB; the
outpost holds the 2.2 MB UTF-16 string UI Automation returned until the
read is written, and the read's converted text, made new for each read,
until it is written, keeping the pipe's write buffer to 64 KiB. The
flight recorder's 8 MiB byte bound holds fewer than its 1,024 inputs only
after several whole reads (an ordinary read about 1.1 KB).
