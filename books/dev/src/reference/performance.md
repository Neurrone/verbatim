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
milliseconds. A figure a test pins is written only in that test; an
entry here names the test and says what it bounds.

- legacy:crates/mockapp/tests/call_counts.rs pins every operation's calls by
  kind and its failed cached reads (a cached read of a property or
  pattern the cache request did not hold, which costs no call but makes
  UI Automation raise an error inside itself,
  `legacy:books/dev/src/explanation/design/uia-shapes.md`). No pinned operation
  makes a failed cached read.
- legacy:crates/mockapp/tests/instruction_limit.rs pins remote programs'
  instruction counts.
- `crates/verbatim-live/src/program/tests.rs` bounds the
  rewrite's programs: each kind of step's declared worst case in the
  emitter table holds what its costliest shapes build, and the contract
  suite (legacy:crates/verbatim-api-matrix/src/contract/) checks each program run
  against the worst cases of its steps.
- An exact count is a ratchet: a change that adds a call fails CI, and a
  change that removes one lowers the number in the test. A provider
  cannot tell its callers apart, so each ratchet test runs alone in a
  process on a desktop of its own
  (legacy:books/dev/src/reference/crates/mockapp.md).

Every other figure is a measurement and gives its build, conditions and
date. "This machine" is the development machine: x64, a QEMU virtual
machine with 12 virtual processors of an AMD Ryzen 7 5700G and 16 GB of
memory under Proxmox, running Windows 11 Pro 25H2, build 26200. Its
display adapter, a VirtIO display-only driver, has no 3D acceleration,
so the Desktop Window Manager composes on the processor.

## What counts as a call

A call counts when it reaches the application's process. There are three
kinds, counted separately (`verbatim_model::CallKind`):

- A UIA call: a UI Automation client method the application's provider
  answers: the fetches, a tree walker's `*BuildCache` steps,
  `NormalizeElementBuildCache`, `CurrentControllerFor`,
  `GetCurrentPattern`, and a pattern's methods. A text pattern's and a
  text range's methods are one each, since a range is a provider object
  in the application. Each `Execute` of a remote operations program is
  one; importing its elements and asking which instructions are
  supported are local.
- An MSAA call: an `IAccessible` method, `IAccIdentity`'s identity
  string, the acquisitions `AccessibleObjectFromEvent`,
  `AccessibleObjectFromWindow`, `AccessibleChildren` and
  `WindowFromAccessibleObject`, and a `QueryInterface` for any interface
  but `IUnknown` on an object from the application, which crosses into
  it the first time the object's proxy is asked, as the query for
  `IAccIdentity` does. The query for `IAccessible` on an object an MSAA
  call answered (`accParent`, `accFocus`, `AccessibleChildren`) is
  answered in Verbatim's process, since the call brings the interface
  with it, and is not counted: measured over mockapp's objects, it took
  no longer than a local call, where the query for `IAccIdentity` took as
  long as `accChildCount` and waited while mockapp's thread was held.
- A window message answered by the application's window procedure: the
  arbitration probe (one `WM_GETOBJECT` with wParam 0), a list view's or
  tree view's `LVM_` and `TVM_` messages, and an edit control's `EM_`
  messages and `WM_GETTEXT`. Writing a rich edit control's structures
  into the application's memory is a call into the kernel and is not
  counted.

UIA calls that connect to a window by its handle are also counted apart
as connections (`CallCounts::connections`). An outpost's probe that
finds a provider makes no connection
(`an_outposts_probe_that_finds_a_provider_makes_no_connection`), and the
focus listener makes none (`the_listener_makes_no_connection`).

The rules for the edge cases, each with its reason:

- One API call counts once, however many round trips it makes inside,
  because the count is what Verbatim decides.
- `QueryInterface` for anything but `IUnknown` counts every time, because
  COM answers it from its proxy or with a round trip and Verbatim cannot
  tell which.
- Local work is not counted: cached reads, `GetRuntimeId`, creating a
  client, cache request, condition or tree walker, element arrays, agile
  references, and the window functions that read the window manager's
  state rather than the application's message loop.
- Reference counting is not counted, because COM batches it outside
  Verbatim's control; nor are event subscriptions, which run on their
  own threads and belong to no one event.

An entry's count is its worker's `Platform`'s, which the worker takes with
`take_counts` around each entry. `verbatim-uia` and `verbatim-ia2` also
count calls per thread at the call, a count that grows over its thread's
life. Every counted call a worker makes first asks its `Platform`'s gate,
which reads one atomic count, takes no lock, and refuses only an abandoned
worker's calls, adding no call and no wake-up.

Core's shell checks a request's window live before sending it, and every
half second for each request out and each window Core watches for
recovery (`verbatim-app`'s `hang_check`), with local calls only.
Measured 2026-11-16, release, over 13 visible top-level windows: one
check at the median 1.3 µs, at the 99th percentile 2.0 µs, at most 48
µs. The round rides Core's half-second due time, armed only while a
request is out or a window is watched.

UIA's timeouts are `verbatim_uia::UIA_CONNECTION_TIMEOUT` and
`verbatim_uia::UIA_TRANSACTION_TIMEOUT`, the readers' call limit `verbatim_model::READER_CALL_LIMIT`, set in every Verbatim
process; only an unanswered call is affected.

## Cold and steady state

- Cold: the first focus in a window after its outpost started. The
  window has no verdict yet, so it is probed, and there is no previous
  focus, so the ancestor walk goes to the root.
- Steady state, also called warm: a focus in a window already
  arbitrated, after a focus whose ancestors are kept; the walk stops at
  the first ancestor already held.

## Cancelled traces

A trace is cancelled when the outpost handles its entry and publishes
nothing. The ledger counts completed traces only.

- A cancelled trace's calls, and calls made after an entry's last
  publish, are logged on the worker's "handled" line (the
  `unpublished` field), never added to the next entry's count.
- A request Core stopped waiting for has its late answer dropped by
  number, and its counts with it.
- A run of focus candidates is tried newest first, one request per
  candidate ([How focus works](https://github.com/Neurrone/verbatim/blob/legacy/books/dev/src/explanation/design/focus.md)). A
  candidate refused after its read costs one more crossing to its
  outpost and back and one wake each of Core and the outpost's worker:
  1.0 to 1.5 ms, and 3.0 ms once with the worker's events queued; Core's
  turn is 0.20 to 0.27 ms of it (debug, the outpost logging at debug,
  2026-11-18).

## The floor and the ratio

- An operation's floor is its minimum call count times the cost of one
  cross-process call, calibrated against the same application in the
  same run.
- The ratio is the measured outpost read time divided by the floor. Near
  one, the time went to unavoidable round trips; a large ratio means
  extra calls, slow calls, or work between calls.
- The end-to-end suite reports each stage as a ratio, saved with its
  artifacts. It is a report, not a gate.

## verbatim.exe's relay

Every fact the listener sees and every request Core makes passes through
verbatim.exe. Budget: verbatim.exe's own share at most 1 to 2 ms, and
its added hop no worse than the platform's floor for crossing processes.

- The reducer parses every outpost frame on its own thread, with no
  wake-up of its own. A terminal read's answer carries its text and
  colours in the frame's raw section
  ([verbatim-process](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-process/src/lib.rs)): a whole-document read
  of 9,031 rows parses in 0.07 to 0.09 ms for 0.29 MB of Latin text and
  0.09 to 0.13 ms for 0.36 MB of Cyrillic, an ordinary read with 30 rows
  of 120 colour runs in 0.03 to 0.04 ms (release, the ignored
  `measure_conversion`, 2026-11-17). Frames posted after it wait for it.
- The relay's owner thread copies each outpost frame out of the reader's
  buffer: a 4.0 MB frame, a terminal's whole document over the console's
  greatest height, takes 0.35 to 0.41 ms (release, pages reused, median
  of 31, 2026-11-01), fresh pages adding about 0.12 ms a megabyte; the
  frame is held twice until the reader's buffer is given back.
- Nothing on the relay's path logs: stamps travel in the messages.

## The ledger

The fixture is mockapp's `tests/fixtures/counts.json` unless named: a
window with a named group of two buttons and a list of three items. Each
UIA focus is measured with remote operations, the default, and with the
classic walk (`uia.remote_operations = false`); the tests run the
listener's reader and a real outpost in one process, so their figures
are both together.

### A focus change, UIA

The listener reads the focus from the event's own element, with no
remote operation or connection
(`books/dev/src/explanation/design/listener-without-connections.md`,
sections 2 and 3): NVDA's checks (the nearest window and the sender's
keyboard focus), the cache refreshed, and one parent step per ancestor up
to a known one, the desktop's root or the process boundary. After
reporting it the outpost finds its own copy of the element.

- Pinned by `uia_focus_changes_cost_exactly_remote` and `_classic`, cold
  and steady state, into a list and arrowing through it.
- A repeated focus on the element that still has the keyboard focus
  costs the listener's check alone, and Core drops it with no read
  (`uia_repeated_focus_costs_exactly`).
- A console window's own focus is dropped after the console's provider
  check, made once per console window
  (`a_console_windows_own_focus_is_never_reported`,
  `a_console_text_areas_focus_is_checked_from_the_text_area`).
- A menu item that no pattern makes checkable has its legacy MSAA state
  read, as NVDA 2027.1 does, one UIA call in the listener's read and
  none in the outpost's program
  (`a_menu_items_legacy_state_is_read_with_its_focus`,
  `a_windows_forms_menu_item_is_checked_from_the_remote_read`).
- The classic walk fills only the element it finds, because filling a
  window's title bar has UIA send `WM_GETTITLEBARINFOEX`, which Windows
  answers for one window at a time across the desktop.
- Probes per new window: the outpost's one; the listener makes none. An
  MSAA window's "no" lasts half a second from the probe's end.
- Bound: one step per ancestor until a known one, so the count grows
  only with how far the focus moved up the tree; cold, with the depth of
  the focus below the desktop.

### A WinEvent focus no UIA focus answers

Dropped, as NVDA drops it ([ADR 0001](adr/0001-focus.md), "A focus UI
Automation does not deliver"): no wait, no timer and no read. Each event
the worker judges a window for first checks, with local calls, that its
application serves the window; an event naming another application's
window is dropped before any probe
(`a_focus_event_naming_another_applications_window_is_not_read`).

### A return between top-level windows

A return to an application after another application's focus walks its
ancestry live to the top
([How focus works](https://github.com/Neurrone/verbatim/blob/legacy/books/dev/src/explanation/design/focus.md), "A return to an
application"), NVDA's own cost on such a return. Latency, debug, `cargo
xtask measure` (2026-11-08): key or action to speech queued median 0.8
ms and 99th percentile 11.6 ms; the listener's handling median 14.0 ms.

On the rewrite, a window brought forward has its foreground object's ancestry
read at its job's turn, NVDA's order, kept at its cost of about 25 ms at the
median over reading it before the queue, a median of
51 MSAA calls for a Windows Forms text box's window, in the reader's ask
that the job waits on; its ancestors are read without a shortcut or a
level, a list's shortcut aside. From the foreground event to the first
sound, release, `cargo xtask measure --reader rewrite` over
`measure_focus_text_box`, 23 announcements (2026-12-11): median 93.1 ms and
maximum 114.2 ms, of which the job's reads are a median 8.3 ms; to speech
queued, median 63.2 ms and maximum 89.4 ms. The same measurement with the
ancestors read as the focus gave 54 calls, 85.2 ms and 151.0 ms to the
first sound, and 64.6 ms and 88.7 ms to speech queued; the time from speech
queued to the first sound is the speech process's, which this read does not
touch. Before that read moved to the job's turn it gave 72.5 ms and 111.8 ms
to the first sound and 49.6 ms and 90.4 ms to speech queued.

### A value change anywhere on the desktop, in the listener

Each `EVENT_OBJECT_VALUECHANGE` wakes the listener's WinEvent thread
once, a typed character in a classic edit control included, as NVDA's one
hook does, for local calls only, each window fact read once
(`a_flood_events_window_facts_are_read_once`). Core asks the listener to
read a classic bar's accepted value change, one request through MSAA on
the application's reading thread; a value change on the readers' last
focus whose role is known and no bar asks nothing
(`msaa_focus_changes_cost_exactly`). A classic bar has one read out at a
time, so a flood of one bar's changes costs one request out however long
it runs (`a_flood_of_one_classic_bars_changes_keeps_one_read_out`). Each
UIA range value change wakes the listener's UIA thread; a progress bar's
then wakes its application's check thread for NVDA's native-element
calls, with no call to read it.

### The listener's reads in a window the outpost judges MSAA

The listener skips a focus only when its nearest window's class is on
NVDA's MSAA class list, and reads every other one
([ADR 0001](adr/0001-focus.md), "One judge per fact").

- A UI Automation focus that UIA's MSAA proxy delivers: the check thread
  probes the nearest window unless its record answered within half a
  second, reads the keyboard focus of the element and of each kept
  element with the event's runtime id, and tells Core, which drops the
  focus by the window's verdict
  (`a_focus_in_a_window_with_no_uia_provider_is_dropped_by_its_probe`,
  `refused_text_box_focuses_are_let_go_so_each_check_reads_its_own_focus`).
  NVDA makes none of these keyboard-focus calls for a non-native element
  (`UIAHandler/__init__.py` 887 to 899). Speech is not delayed, since
  Core speaks the MSAA focus.
- The held view (`ElementsHeld`): about one message per listener tell
  Core does not hold, each a wake of the supervisor's owner thread and
  the listener's pipe thread and one release queued on the application's
  check thread. Measured 2026-11-19, debug, info logging, an 8-second
  window of `msaa_flood_then_focus`: the check threads woke 109 times
  for 9.5 ms, against 31,311 wakes and 1,340 ms of the listener's event
  thread and 18,928 and 694 ms of its reading thread handling the flood;
  Core's reducer woke 4,934 times for 729 ms. On `measure_keys_text_box`
  (8 seconds of typing) the listener woke 6,706 times for 249 ms.
- A busy MSAA application: the proxy calls its `IAccessible` once per
  property and ancestor, bounded by UIA's transaction timeout; each read
  by Core's due time, `HANDLING_DEADLINE`, and each application's reading threads by
  `ABANDONED_LIMIT`. Each application has its own reading thread, so no
  other application waits.

### A focus behind other objects' events

The outpost handles events in arrival order, as NVDA does, so an MSAA
focus waits behind the events queued before it; a UIA focus is judged by
the listener as it arrives. In mockapp with every provider call answered
20 ms late, a focus behind ten selections was taken up about 610 ms after
the query before it was answered (2026-10-07).

### A focus below the process boundary, UIA

The focus is in a window whose parent belongs to another process, as a
Settings page is inside `ApplicationFrameHost`'s frame. The listener
steps into no parent's process, and the outpost makes no call into it,
the parent being described from Windows' own state
(`uia_focus_chains_stop_below_the_process_boundary`,
`uia_focus_chains_name_a_parent_with_a_provider_as_a_plain_window`); a
stalled parent does not delay the report
(`a_window_above_the_process_boundary_is_a_plain_window_with_no_call`).
UIA's client side still sends the parent `UiaRootObjectId`
`WM_GETOBJECT`s when a read returns the child window's element, which the
tests pin by kind; accepted as a known limit
(`books/dev/src/explanation/design/listener-without-connections.md`,
decision 13).

### A focus below a hung window, UIA

The focus is in a UIA child window whose top-level window's thread has
hung (`a_hung_window_above_a_uia_focus_ends_the_listeners_walk`,
`a_hung_window_above_a_focus_now_is_a_plain_window_remote` and
`_classic`, in legacy:crates/mockapp/tests/focus_reports.rs). The walk ends
with the one step into the hung window's element, as NVDA's does; the
hung window receives only the `UiaRootObjectId` messages UIA's client
side sends. Each window a UIA step reaches costs a hang check of a few
local calls.

### A focus whose application is slow or hung

A read waits for the application at every call, up to UI Automation's
timeout per request and its thread's deadline
([How focus works](https://github.com/Neurrone/verbatim/blob/legacy/books/dev/src/explanation/design/focus.md), "Slow and hung
applications"). While a request is out, Core's shell asks Windows
whether its window is hung every half second ("What counts as a call");
nothing while no request is out. The event queue waits behind a focus
read until Windows reports its window hung, `HANDLING_DEADLINE`
passes, or the foreground leaves its window
([ADR 0003](adr/0003-readers-tell-core-asks.md), "Limits accepted").

### A focus read in a dialog not yet shown

A focus read answered with a hidden dialog's window is postponed and read
again at its show ([How focus works](https://github.com/Neurrone/verbatim/blob/legacy/books/dev/src/explanation/design/focus.md), "A
dialog read once it is shown").

- The check costs nothing for a shown root and two MSAA calls for a
  hidden one
  (`the_check_costs_nothing_for_a_shown_root_and_two_calls_for_a_hidden_one`,
  in legacy:crates/verbatim-ia2/src/hidden_root_tests.rs).
- The added silence, from the foreground to the show, in the recordings
  of 2026-11-19: Notepad's Save As 15 to 32 ms, Verbatim's Import a
  Theme 93 to 221 ms, a message box 16 ms, the Run dialog 17 to 22 ms
  when hidden, File Explorer's Properties 14 to 30 ms.
- After the show, the dialog's read is where the time goes. In five
  recordings of Import (2026-11-19, `dsb-import`), Enter to the first
  speech was 325 to 484 ms: 57 to 89 ms acquired and walked the dialog
  while its thread built its shell view, then 134 to 175 ms gathered its
  text, 340 MSAA calls, the walk NVDA's `getDialogText` makes
  (`NVDAObjects/behaviors.py` 93 to 194). Verbatim's first speech still
  came 230 to 540 ms before NVDA's.
- The listener tells Core only of a window shown in front: none in 120 s
  idle, and 9 of 128 shows in 240 s of five scenarios opening
  applications and dialogs (2026-11-20).

### Focus changes measured across the pipeline

Debug, 2026-11-08, `cargo xtask trace scenario` with `--after 5
--seconds 20`, the first run of each series left out:
`measure_focus_windows_terminal` 13,534 to 16,664 wake-ups and 1,258 to
1,606 ms of processor time in all of Verbatim's processes, the
listener's share 4,619 to 6,207 wake-ups and the outposts' 4,815 to
5,576; `measure_focus_new_application` 8,429 and 8,599 wake-ups and 804
and 816 ms.

`cargo xtask measure` at info level, 2026-11-18, from the listener's
callback receiving the event to the speech queued, P50, P99 and maximum
in ms:

- A focus whose newest candidate is valid (`settings_dialog_keys`, Tab
  and Alt+letter): release 4.9, 10.9 and 11.1 over 100 focuses; debug
  6.0, 12.2 and 12.8. Control+Tab, release: 14.0, 18.5 and 18.7, Core
  first serving the requests for events queued ahead, 5 to 10 ms. The
  time is the outpost's read: 36 MSAA calls for a plain control, 99 to
  103 for one entering a group or a page; the listener's part P50 0.2.
- A focus whose newest candidate is refused after its read (the settings
  dialog closing onto File Explorer's desktop list): release 45.5, 51.3
  and 51.3 over 25 focuses. The refused request takes 8 to 40 ms, most
  of it waiting behind the events Explorer raises as the foreground
  returns; the valid candidate's read follows, 87 MSAA calls in 10.5 to
  14.5 ms.
- A foreground change between two Windows Forms text boxes
  (`measure_focus_text_box`): release P50 34.9, P99 54.1; the read is 34
  MSAA calls taking 30 to 45 ms while the PowerShell window activates.

### A focus onto a combo box without the Value pattern, UIA

The focus lands on a combo box whose value is its first selected item's
name (`verbatim_uia::map::value_from_selection`); then another item is
selected (`uia_combo_box_costs_exactly`, both ways). A combo box with the
`Value` pattern reads no selected item. The selection costs the
controlled-list test every selection is given first, as NVDA's
`event_selection` reads `ControllerFor` first, and one search over the
combo box's children. Bound: one search per selection.

### A value's selected item

The selected item that is a focus's value is read through
`SelectionPattern2`'s `FirstSelectedItem` where the provider has it, and
through the `Selection` pattern where it does not, one call inside the
focus's program either way (`uia_selected_children_cost_exactly`, over
`tests/fixtures/combo_box.json`).

### A focus change, MSAA

MSAA has no cache requests or remote operations, so each property is a
call. Pinned by `msaa_focus_changes_cost_exactly`: after Core's start,
steady state, into a list, and arrowing between list items with the
probe kept and renewed.

- A steady-state walk recognizes the previous focus's container by its
  location, role and name, as NVDA's `IAccessible._isEqual` compares
  objects, so an ancestor reached through `accParent` costs its location
  and the kept one's. Each `accLocation` on such an object has oleacc
  walk its parents in the provider, so a location read's work in the
  application grows with the object's depth.
- A window's verdict is renewed every half second, as NVDA renews it;
  the ratchet's outpost reads time from the test
  (`Outpost::set_observation_clock`), so no count depends on the test's
  speed. A probe that times out is kept as "no" for the rest of its
  request, so a request sends a window one probe at most.
- Bound: the depth of the focus below its window's root, the walk
  capped by its depth limit and the candidates to Core's focus ancestry and
  the newest unjudged focus.

### A focus entering a Windows Forms window, MSAA

A button in a child window of a form whose client area offers no
identity string (`tests/fixtures/form.json`,
`msaa_form_focus_costs_exactly`). The walk acquires the form's client
area at its own address, rather than reading the object `accParent`
gave (`docs/parity/focus-context.md`, "Top-level windows in the
ancestry"); a second focus in the window meets the first's chain below
it. Bound: one acquisition per walk that reaches a top-level window's
client this way.

### Tree view and report view items, MSAA

- A nested item of a real comctl32 tree view
  (`msaa_tree_view_costs_exactly`): its position, its check state from
  its state image (`TVM_GETITEMSTATE`, as NVDA reads it) and its logical
  parent through the control's messages; an expand reads its child
  count, a collapse nothing more. Bound: the item's depth and children.
- An item of a real list view in report view, named by its columns as
  NVDA names it (`msaa_list_view_costs_exactly`). Bound: the number of
  columns.
- Only the client's calls are pinned, since the providers are
  comctl32's. The tests give the controls no keyboard focus, so their
  counts include the focused-state check's reads, which a focused item
  does not make.

### The identity check of an MSAA focus

A later MSAA focus with no key since the readers' last focus, held by a
child id above 0, is asked unless it is that focus
(`docs/parity/focus-events.md`, "Duplicate focus suppression";
`msaa_identity_check_costs_exactly`,
`msaa_list_view_identity_check_costs_exactly`): one silent request for
the second focus of a split pair, stopping at the first property that
differs. A list view item's focus read asks its set's size whatever the
position-reporting setting. Release, `settings_dialog_keys`, 2026-11-18:
the split pair's second focus answered "same" 0.8 and 1.7 ms after the
answer before it, in 2 of 5 runs. Bound: a list view item's columns.

### Events on the focus and off it, MSAA

NVDA speaks a name, value, description or state change only for the
focus, so the outpost tells the object from the focus by identity
before reading anything, and reads only the property its event names
(`msaa_state_change_costs_exactly`, `msaa_focus_changes_cost_exactly`).
An event from a window not related to the foreground window is dropped
before any call (NVDA's `shouldAcceptEvent`, `eventHandler.py` 481 to 599). A
selection is read only inside a focused list or tab control, and a
selection of the focus or an ancestor as a change of its state
(`a_selection_beside_the_focus_says_nothing`, in
legacy:crates/mockapp/tests/msaa_events.rs). A focus event NVDA treats as a
duplicate reads only its role and `accFocus`. Bound: one property per
event, one item per selection.

### A selection inside a list the focus controls, UIA

A search box whose ControllerFor relation names a list, and an item of
the list selected: one remote operation whatever the number of
controlled elements
(`a_selected_result_is_found_only_inside_the_list_the_search_box_controls`,
in legacy:crates/mockapp/tests/controller_for.rs). Bound: the controlled
list's elements, walked inside the provider ("The instruction limit").

### A dialog's text

- MSAA: a focus entering a message box from outside gathers the
  dialog's text, NVDA's walk of its children's states and roles
  (`docs/nvda/object-model.md`, "A dialog's own text";
  `msaa_dialog_text_costs_exactly`). Bound: the dialog's children.
- UIA: one `BuildUpdatedCache` per container, scoped to its children
  (`uia_dialog_text_costs_exactly`). A top-level message box's title bar,
  which UIA adds, is read without whether it is off the screen, because
  that read has UIA send `WM_GETTITLEBARINFOEX`
  (`uia_dialog_window_text_reads_nothing_of_its_title_bar`).

### A key through the keyboard hook

No call into an application. Every key but one Verbatim passes on makes
one lock-free load of Core's `ForegroundView`; `GetForegroundWindow` is
read only while the view says the focus has text in a window that may
hold keys, while a key waits among the decision machine's unsent keys, or for a
press that may type. Nothing on the hook thread waits or takes a lock:
it posts each report to the reducer's completion port
(`crates/verbatim-input-windows/src/lib.rs`), and a key
that cancels or pauses speech posts once to the speech queue's port. A
bound gesture wakes the reducer once; a lock key wakes it for its press
and for its deadline.

- Hook to Core takes over 1 ms for 22 to 30 percent of keys, since on
  two processors the reducer, readied by the same key as the synthesizer
  thread and the host, waits for a processor. In release, in the
  console, a key to its sound has a median of 2.5 ms. Raising the
  reducer would need its own measurement, since raising the threads that
  compute made typed echoes slower
  ([verbatim-process](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-process/src/lib.rs), `scheduling`);
  accepted as it is.

### Window and progress events, UIA

- The listener's window-opened callback runs on UIA's callback thread
  once per window opened anywhere, and wakes nothing else unless the
  window is a toast (NVDA's `Toast_win10`, `NVDAObjects/UIA/__init__.py` 2815 to 2834); a window that is
  no candidate costs no call, its control type and automation id coming
  from the event's cache.
- A foreground window's progress bar that is not the focus
  (NVDA's `ProgressBar`, `NVDAObjects/behaviors.py` 41 to 86) costs no call per change, its place held in the event's
  cache, and one element lookup and one registration per foreground
  change.

### An event a rewrite reader's callback hears

A reader's callback (`verbatim-live`) makes no call into an application:
its sender's properties come from the event's cache, and a follow's
window is the one its registration was given
([verbatim-live](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-live/src/lib.rs), "Callbacks
and hooks"). Each event of a followed element still makes these local
calls, to Windows in this process or the kernel:

- Its API, `CallbackCalls`: the thread's join of the apartment, with no
  client and no lock.
- The follow's window's acceptance facts
  (`verbatim_reader_rules_rewrite::event::acceptance`): seven window
  reads (`WinPlatform::window`: `IsWindow`, the class, the owner thread
  and process with its top-level window and root owner, `IsWindowVisible`,
  a topmost read and a hidden-frame read) of the window, its parent, its
  top-level window and its root owner; three `GetAncestor` calls and the
  desktop window; and what is in front (`Front::read`:
  `GetForegroundWindow`, `GetAncestor` and `GetGUIThreadInfo`).
- The sender's own window's hang check
  (`verbatim_win32::window::hang_state`: the ghost lookup and
  `IsHungAppWindow`).
- Its process's read (`verbatim_process::run::read_process`:
  `OpenProcess`, `GetExitCodeProcess`, `GetProcessTimes`,
  `QueryFullProcessImageNameW` and `CloseHandle`).
- A window read of the nearest window for each nearest-window property
  its kind caches.

Measured on this machine on 2026-12-07 in a release build by
`measure_a_followed_events_local_calls`
(`crates/verbatim-live/src/reader/platform/tests.rs`, ignored, its
comment giving the command), on Notepad's document window and process,
each part the mean of 20,000 runs after 1,000 to warm up, over three runs:
the acceptance facts 17.3 to 18.9 µs,
the hang check 0.85 to 1.9 µs and the process read 29.2 to 30.2 µs,
about 48 to 51 µs an event on the callback's thread. Making the API took
30 ns (2026-12-16, one run).

### Speech only the reducer makes

Every utterance and earcon comes from the reducer
(`books/dev/src/explanation/architecture.md`, "Standing rules without a number"). An utterance
with index marks cut off or failed costs one post to the reducer and
one recorded step; the time, the clipboard's result, sounds and a menu's
end each take one thread hop and one step.

### The audio pass

Each pass of the mixer's audio thread must fit one 10 ms device period.
Its worst case, the largest format the mixer accepts with the speech
source full, is measured in release by
`the_audio_pass_fits_a_device_period_at_its_worst`
([verbatim-audio](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-audio/src/lib.rs)), which pins the budget.

### A flight-recorder dump

A dump takes the recorder's lock, which the reducer takes for every
input, only to clone one `Arc` per segment of the window, at most three
(`FlightSnapshot`, in legacy:books/dev/src/reference/crates/verbatim-core.md,
"The flight recorder"); reading, serializing and writing run on the
dumping thread after the lock is released.

### The outpost's reducer and object store

Counted from the code (`legacy:books/dev/src/explanation/design/ownership.md`).
An event a program handles wakes the reducer's thread for the event, the
worker for its program, and the reducer's thread for each of the
program's posts, a commit and the finish each one; posts that arrive
while the shell is awake share its wake. The reducer's thread takes the
mailbox's lock to drain it and the store's for a commit's writes; a
worker takes its charge's lock for each step of a walk and each text
write, with the store's inside it. A text call copies under the store's
lock only the anchors its operation names and the kept carets, so a long
say-all costs no more per call, and holds no text lock across the call.

### Tells and Core's requests

Every event a reader hears is told to Core, and every call into an
application is made for Core's request
([ADR 0003](adr/0003-readers-tell-core-asks.md)): per event-driven read,
two crossings more than a reader reading on its own, the tell and the
request back, and one more wake of Core per UI Automation focus.
`NodesHeld` is written after each change of the node set Core holds in
an outpost, one pipe write and the outpost's reader wake.

### A window's destruction

Every destroy of a window object anywhere on the desktop reaches Core
(`ListenerToCore::Destroyed`) and goes on to the raising process's
outpost when one runs: the listener's hook wake and local calls, one
pipe message and one wake of Core, removals from Core's maps, and per
destroy for a running outpost one pipe write and its reader wake. Each
drain of the outpost's mailbox holding destroys runs one forget program
with no call into the application. A File Explorer folder window's close
is about 50 destroys in a burst (2026-11-19). On
`explorer_folder_window` (release, 9-second windows, the builds before
and after routing destroys traced alternately, 2026-11-19), every
process together used 538 to 598 ms before and 499 to 532 ms after: the
destroys' cost does not show above the spread between runs, so their
effects are not batched.

### The task switcher and grid items

Core refuses the task switcher's frame by the element's cached class and
the focus's application (NVDA's `appModules/explorer.py` 290 to 311), with no cross-process call; the application's
name is read once per process and kept with its process held open. A
grid item's row and column (`docs/parity/focus-announcement.md`, "Table
cell coordinates") are held in the requests of elements read alone
(`verbatim_uia::Cell`), which costs provider work for each; a cell's
containing grid costs one more call classically and none in a remote
program (`a_cells_table_costs_exactly`).

### Core's meeting of chains

Core joins each focus's chain to the previous focus ancestry where they meet
(NVDA's `api.setFocusObject`, `api.py` 80 to 194), comparing
each new entry with the previous ancestry's until one matches, at most the
product of the two ancestries' lengths. A focus step allocates in proportion
to the focus's depth and no faster
(`a_focus_step_allocates_no_more_than_in_proportion_to_the_ancestor_chain`,
in legacy:old/verbatim-core/tests/alloc.rs). What Core last spoke of the
focus (`SpokenRecord`) is compared per focus change the same way, so the
work grows with the depth of the application's focus ancestry.

### The system caret's events

The system caret's location change or show (`OBJID_CARET`) wakes the
outpost's event thread, which drops it while the focus raises caret
events of its own (a UIA focus once it raised one, a focused console
host terminal); any other wakes the worker, which reads the caret unless
a read since covers it.

### A caret key's starting read and caret wait

A caret key pressed while the focus has text is held by the hook until
its turn and its starting read, then waited for, pass by pass, until its
effect shows or its bound passes (`books/dev/src/explanation/design/key-holding.md`,
whose "Costs" gives the wake-ups and the poll's period).

- The starting read, Backspace's and Control+Backspace's included: the
  caret and its line, in a Win32 edit control as NVDA's
  `_getLineOffsets` reads its line, with the sends
  [classic edit text](../explanation/design/classic-edit.md) gives ("A
  caret key").
- The wait for the key's effect is NVDA's, a pass of Core's at a time,
  each one request to the outpost, and a key that moves nothing pays
  every pass to its bound. Its measured figures, the pipe's round trip
  among them, are in "The measurements" of
  [Core's pump, drain and waits](../explanation/design/pump.md).
- In a classic edit control each starting read and pass reads the
  caret's line by itself, with no whole text, so its time does not grow
  with the text: `a_caret_pass_reads_no_whole_text`. The same section
  gives it measured in the Windows Forms text box at 32,000 and 1,000,000
  UTF-16 units: no P95 at 1,000,000 more than 0.6 ms above its figure
  at 32,000, single keys or held. NVDA's reads are in
  [classic edit text](../explanation/design/classic-edit.md).

### A caret report

The caret reported without a key, after every typed character, compared
with the outpost's last selection for the node.

- UIA: one program remotely, the comparison, the change's text and the
  new selection's text read only when the selection's ends moved
  (`caret_tell_reads_cost_exactly`, `uia_text_requests_cost_exactly`).
  Core judges whether the text changed from its own text facts, so an
  extended selection costs only the comparison and the texts it speaks.
- Win32 edit control: the selection's offsets compared locally, and the
  text read only for a selection no key made. Each value change of the
  focused control locks the edit controls' anchors once.
- Typed-character echo makes no call: the hook translates the key
  locally (`ToUnicodeEx`).

### A focus on a text field

The caret read is carried in the focus's one message, and is paid for
every text focus the outpost handles, superseded or not, as NVDA reads an
object's text for every focus it queues
(`text_field_focuses_cost_exactly`: a UIA document with and without a
selection, protected or not, a UIA terminal, and the focus-now answer
asked at Core's start, after a replaced outpost, a menu's close or
Alt+Tab). The MSAA edit control's focus-now answer is not pinned, because
the MSAA read takes the system's keyboard focus, which no test on its
own desktop can give mockapp.

- The caret read with its line's formatting reads, while an attribute's
  support is unknown, the line once for it, and the line's annotation
  types before its stretches, so a line with nothing to read is not
  walked (`docs/parity/speech-audio.md`, "Which text attributes are
  fetched"; the learning in legacy:crates/mockapp/tests/text.rs). A stretch
  whose attribute is "mixed" is read again by its words, and a mixed word
  by its characters, as NVDA does. Bound: the line's stretches, at most
  64 a span.
- A focus that no route finds is found as the application's focused
  element before it is reported, so in an application slow but not hung
  the report can wait up to UI Automation's transaction timeout
  (`a_windowless_text_focus_whose_walk_failed_is_found_as_the_focused_element`).

### Say-all, UIA

One program for every batch read ahead and two per caret move, a
program ending after its act (`uia_text_requests_cost_exactly`,
`uia_say_all_batches_cost_exactly`; Claude, 2026-11-21, the request
list's fallback rule). The language is read once a batch over its whole
range, and line by line only when that read answers "mixed". When
say-all reads the next batch is in
legacy:books/dev/src/reference/crates/verbatim-core.md, "Say-all".

### A terminal output line

A focused terminal's text changed: the outpost reads it in the window
batch of Core's terminal reader (`verbatim_core::terminal::reader`), one
program from a screen above the last read's screen to the document's
end, with the screen, the caret and its line, and sends it to Core
(`legacy:books/dev/src/explanation/design/terminal-model.md`, "The read").

- One UIA call per read (`new_output_is_said_line_by_line_remote`, in
  legacy:crates/mockapp/tests/terminal.rs), its colours in the same program
  once a colour read has found the screen's size
  (`terminal_reader_colours_execute_exactly`,
  `colours_are_read_as_exact_runs_both_ways`,
  `two_terminals_read_by_turns_each_keep_their_own_size_both_ways`).
- Inside the application, the program calls the provider as often as a
  purpose-built one would
  (`terminal_reader_reads_call_the_provider_exactly`).
- Bound: one call whatever the history and however many lines changed;
  the text read grows only with the output since the last read.

### A terminal flood

What a flood costs the terminal itself, 2026-10-07, this machine, debug,
ten thousand lines written as fast as PowerShell writes them into a full
scrollback of 9,001 lines:

- The console host takes 1.6 to 1.9 seconds with no screen reader. It
  raises about 13,600 text change and caret events per flood at about 40
  µs each to a listening client, so merely subscribing makes it 2.2 to
  2.6 seconds, a cost every subscriber pays.
- Windows Terminal takes 1.4 to 1.6 seconds with no screen reader and 1.5
  to 1.7 with Verbatim; it raises about 60 text events per flood.

The outpost reads whenever the text changed, coalesced with no fixed
delay (`legacy:books/dev/src/explanation/design/terminal-model.md`, "Reading
rules"). A starved machine slows a flood far more than reading it does:
twelve busy threads made the flood 75 to 99 seconds in Windows Terminal
with no screen reader.

### A terminal's rotation

Every read starts a screen above the last read's screen, so a rotation
of up to two screens less a row is settled by the read itself; past that
it is a lost read, handled within itself
(`legacy:books/dev/src/explanation/design/terminal-model.md`, "The read"). In
the console host the read program's snapshot takes 0.45 to 1.06 ms for a
rotation of 0 to 1,000 rows (2026-10-24, release, 120 by 30, a full
history of 9,001 rows).

The memory's and rules' time from a read's text to its speech, by the
ignored `crates/verbatim-text/tests/terminal_cost.rs`: a 120 by 30
terminal of each kind with a full history, each read timed 31 times,
release, one run on 2026-11-27, medians over both terminals:

- A lost read, of a rotation of 61 or 1,000 rows: 30 to 36 µs; lines one
  cell short of the width 36, Cyrillic text 50 to 51.
- An overflow of 10,000 lines keeping nothing of the last read: 30 to 48
  µs.
- A clear and a reprint of 8,905 rows, the read and its count read: 48
  to 49 µs.
- 8,000 lines drawn from the last screen's texts then 60 new lines: 30 µs.

The alignment's lookups by row hash use ordered collections, which cost
12 to 62% more on those lookups' cases than hashed maps (2026-11-01, six
runs; `books/dev/src/reference/testing.md`). The bound is what the work
must touch: hashing and copying every row's text once and comparing each
of the last read's rows with each row sharing its text; no case
allocates a block of a megabyte or more
(`crates/verbatim-text/src/lib.rs`, "`Text`").

### A terminal's count read

After a start that shrank under a clear, a lost read is read once more
as a count read, whose probe moves to the text's start in one `Move`
(`legacy:books/dev/src/explanation/design/terminal-model.md`, rule 6); the
provider walks every row above the read holding the terminal's lock, so
the program's output waits. Measured on 2026-11-27 by a probe outside
Verbatim, 25 runs: the walk took under 1 ms in a full console history of
9,001 rows, one of 32,766 rows, and Windows Terminal's full history,
where `GetText` of the whole document took 24 ms, 93 ms and 6.4 ms at
the median.

### A full-screen program's exit

The read after a full-screen program closes starts at the range kept at
the alternate screen's top, so it is the whole document. Measured on
2026-10-25 by a probe outside Verbatim, release, 120 by 30 with a full
history: 1,098,120 UTF-16 units in the console host and 1,101,779 in
Windows Terminal, its `GetText` 28.6 to 30.5 ms and 11.3 to 11.6 ms while
the terminal's writer waits, against 0.44 to 0.60 and 0.77 to 1.29 for
two screens. It is paid once per close over a full history, and stays, because a lower start would miscount a fresh or
cleared screen's output.

### A terminal's reads in Core

Each read is aligned on the reducer
(`legacy:books/dev/src/explanation/design/terminal-model.md`, "Where it runs").
Measured through `reduce` by the ignored
legacy:old/verbatim-core/tests/terminal_cost.rs, release, 120 by 30 with
9,001 numbered rows, each read timed 31 times from a clone of the state
before, medians in µs over both terminals (2026-11-26, three runs, and
2026-11-27, one run, where marked):

- An ordinary read of one new line: 1,329 to 1,354 bytes; reducer 73 to
  76; parse 7.
- A rotation of 61 rows, and a lost read after 10,000 lines: 1,347 to
  1,462 bytes; reducer 60 to 63; parse 8 (2026-11-27).
- A full-screen program's exit, the whole document: 72.0 to 72.2 KB;
  reducer 1,838 to 1,855, its slowest runs 2.2 to 2.3 ms (2026-11-27).
- A clear and a reprint of 8,905 rows: the read 42 to 44, then the count
  read 57 to 64 (2026-11-27).

Every case is within the reducer's budget of 2 ms a step at the median,
the full-screen program's exit nearest. The alignment of a whole
document stays on the reducer (who would rather
optimize than move it off as an effect).

### A terminal's reads, live

Debug, 2026-11-26, three runs each of `measure_keys_conhost` and
`measure_keys_windows_terminal` together: a key's time to its speech
queued is a median of 9.1 to 9.3 ms, its 99th percentile 54 to 57 ms; the
outpost's time for a request a median of 3.4 to 3.5 ms in the console
host and 2.6 to 2.7 ms in Windows Terminal; a coloured read's round trip
as Core sees it 4.5 ms and 4.8 to 4.9 ms. A key takes two such reads.

Sending every read to Core rather than keeping reads in the outpost
costs 2.5 to 2.6 percent more wake-ups of all processes over a flood
(2026-10-26, accepted by Dickson the same day).

### A terminal's upward search

Moving to a command mark above the rows Core keeps searches for the
mark's line's first row each way from the mark's place, one remote
operation (`verbatim_core::terminal::reader::search_batch`), each way at
most `SEARCH_CALLS` `FindText` calls, because a
one-letter needle would otherwise walk the whole history.

- Instructions: `searches_execute_exactly`, one program at the bound,
  under half the limit.
- Time against mockapp, debug, the median of 20 runs (2026-11-26): a line
  found once 0.6 to 0.9 ms; at the bound, with 40 matches taken, 3.7 ms.
- On GitHub's runner one search of at most 100 calls in Windows Terminal
  took 6.4 s (`docs/flaky-tests.md`); at that rate a search at both
  ways' bounds outlasts a press's due time, and the press says nothing
  (`legacy:books/dev/src/explanation/design/terminal-model.md`, "Limits").

### A terminal's command marks

Setting a mark makes no call and no wake-up. A move between marks costs
one fresh read per press, and a mark above the rows Core keeps one
search per mark tried, at most `MARK_SEARCHES` a press under its one due
time ("A terminal's upward search").

### A terminal's colours

Every read of a focused terminal that begins in a key's window reads
the screen's colours too, each row's runs of one foreground and
background (`legacy:books/dev/src/explanation/design/terminal-model.md`, "Lists
and colours"). Each row is checked whole, a row of several colours in
chunks of `verbatim_uia_rops::COLOUR_CHUNK` cells, the fastest of 8, 16,
30 and 120 on Pi's screen, and a chunk of several cell by cell
(`crates/verbatim-uia-rops/src/lib.rs`, "The colours").

Measured on 2026-10-24, debug, 120 by 30, in the console host and
Windows Terminal 1.24.12741, medians of 20 reads against the same read
without colours:

- A plain shell screen: 2.6 ms more in the console host and 1.6 in
  Windows Terminal.
- PSReadLine's coloured command line: 1.9 and 1.2 ms more.
- Claude Code's screen: 1.0 and 0.7 ms more.
- Pi's colourful screen: 8.0 and 4.9 ms more.
- The worst case, every cell's colours differing from its neighbours':
  six programs, 72 ms in the console host and 31 in Windows Terminal.

Each check or cell is a provider call inside the program; no wake-up is
added. The programs' instruction counts are pinned
(`terminal_reader_colours_execute_exactly`).

### The terminal memory's cost, estimated

Core keeps a terminal memory (`TerminalMemory`,
`crates/verbatim-text/src/terminal_rows/memory.rs`) and the reading rules'
per-row state for every terminal it has read, at most 16. Once a read is
handled only the screen, the rows written below it and the screen above
are kept (`TerminalMemory::trim`), so the memory does not grow. Measured
on 2026-10-25 with a counting allocator, release, 120 by 30 in the
simulated console host with a full history: 20 to 27 KB after floods of
10,000 lines and after 100,000 lines read 20 at a time; a whole-document
read raises the rules' peak by 3.6 to 5.6 MB, an ordinary read by 27 to
36 KB.

## Newer UIA features

### Event handler groups

Every `verbatim_uia::Registration` registers its subscriptions as one
`IUIAutomationEventHandlerGroup`, one `AddEventHandlerGroup` per element
of its scope, as NVDA does, and makes no counted call
(`uia_event_registrations_cost_exactly`).

- The outpost's focus-following property subscription is registered on
  the focus alone (NVDA's `addLocalEventHandlerGroupToElement`, `UIAHandler/__init__.py` 697 to 739),
  and moved with each focus: 0.75 ms at the median (1.14 at the 95th
  percentile, 30 runs, release, 2026-10-07). That is the warm cost; an
  element held past UI Automation's periodic sweep is cold, and
  registering on it reads the runtime id from the provider again
  (`books/dev/src/reference/uia-bugs.md`, "UI Automation's copy of an
  element's runtime id lapses").
- A text focus's caret, text and active text position changes are one
  group on the focus (`uia_active_text_position_costs_exactly`):
  registering it on mockapp's text takes 0.89 ms at the median
  (2026-10-07).

### Event caches

UIA fills an event registration's cache request inside the application
for every event, so each request holds only what is read from it.

- The listener's desktop-wide registrations carry NVDA's base cache
  request as the `verbatim_uia::ListenerEvent` shape; an element selected
  also carries what Core speaks of an item selected in a focused list
  (`verbatim_uia::ListenerSelection`), whatever the theme, paid for every selection on the desktop, spoken or not.
- The outpost's text registration (`TextEvent`) and property registration
  (`PropertyEvent`) carry no node's details or off-screen state
  (`legacy:books/dev/src/explanation/design/uia-shapes.md`, decision 9).
- A help text change and a `ControllerFor` change on the focus each read
  what they need when handled, one call, as NVDA does
  (`a_focus_s_help_text_and_suggestions_are_followed`).

## The instruction limit

UIA stops a remote operation that executes too many instructions, with
`InstructionLimitExceeded`. The limit is not published; it is measured
against mockapp (`the_instruction_limit_is_measured`). A run that
exceeds it is answered classically for that call (`Path::Fallback`), at
hundreds of calls; programs are not made resumable.

A count is taken by running the program's counting form
(`verbatim_uia_rops::counting`), which executes twice as many
instructions, so only programs under half the limit can be counted. Each
program is pinned at its worst case in
legacy:crates/mockapp/tests/instruction_limit.rs:

- The focus ancestry and the outpost's path walk, at the depth limit of
  64.
- Object navigation, a node's read, the tree dump at its
  `CHILDREN_PER_RUN` children a run, and the controlled selection over a
  hundred items (`batch_object_shapes_execute_exactly`). The controlled
  list is the one bound the application sets.
- A focus's states with its dialog's children, a run stopped at
  `DIALOG_CHILDREN_PER_RUN` children.
- The caret read (`caret_reads_execute_exactly`) at 64 stretches and
  every attribute, and a line whose every stretch is mixed
  (`densely_mixed_formatting_executes_exactly`), which at 64 stretches
  runs under the limit but cannot be counted: the one program that can
  come within a factor of two of the limit, bounded by the 64 stretches.
- Say-all's batch (`say_all_batches_execute_exactly`), which does not
  grow with the lines' length; the review copy's selection
  (`range_selections_execute_exactly`); a batch's text shapes at their
  caps (`batch_text_shapes_execute_exactly`); the wait's polls
  (`wait_polls_execute_exactly`).
- A terminal's reads and colours: `terminal_reader_batches_execute_exactly`,
  `terminal_reader_colours_execute_exactly`,
  `generic_window_reads_execute_exactly` and
  `generic_colours_execute_exactly`. A colour program reads rows while a
  worst-case row fits its budget (`verbatim_uia_rops::COLOUR_BUDGET`), so
  a very wide row is read alone, and one too wide for a program of its
  own is answered classically.
- A terminal's search each way, at a typical size and at its bound
  (`searches_execute_exactly`).
