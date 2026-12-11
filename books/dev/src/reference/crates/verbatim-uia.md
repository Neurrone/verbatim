# verbatim-uia

The UIA client stack (decision D1): clients
and their timeouts, typed cache reads (shapes), event registrations, the
arbitration probe, and the window checks the outposts and the focus
listener make. Its remote operations are in `verbatim-uia-rops`
(`books/dev/src/reference/crates/verbatim-uia-rops.md`).

## Clients and timeouts

- `UIA_CONNECTION_TIMEOUT` and `UIA_TRANSACTION_TIMEOUT`: two seconds,
  UIA's connection timeout (a lookup by handle, the focused element's
  lookup, the first call on an element, a new connection, the
  window-message wait inside a search, and the waits of UIA's own focus
  tracking), and ten seconds, its transaction timeout (each request on a
  held element), re-exported from `verbatim-model`, where the limits that
  nest around it are (`books/dev/src/reference/crates/verbatim-model.md`,
  "Time limits"). Both are settings of the process, not of a client
  ([ADR 0001: Focus](../adr/0001-focus.md), "Time limits"),
  so UIA's first-time setup sets them once. Each bounds one request into a
  provider, not an operation: an operation of many requests is bounded by
  the deadline of the outpost's program it runs in. The connection timeout
  stays UIA's default and NVDA's, since a hung window named in a focus
  `WinEvent` holds every UIA event of the listener for twice it.
- `Uia`: a client of the multithreaded apartment, one `IUIAutomation`,
  made per thread, or shared by `share()`, an `AddRef`, with another
  thread of the apartment, as the rewrite's UI Automation callbacks share
  their reader's client (`InMta`, below). The coclass is `CUIAutomation8`, as NVDA
  creates, because only its objects implement the newer client
  interfaces such as `IUIAutomation5`. Every client turns on
  `IUIAutomation6`'s event coalescing and connection recovery, as NVDA
  does (`books/dev/src/reference/performance.md`, "Newer UIA features"), and tells UIA's
  proxies never to raise, from an application's `WinEvent`s, the UIA
  events Verbatim subscribes to other than focus changes (the `proxy`
  module, as NVDA's `ignoreWinEventsMap`): the focus-following properties
  (`FOCUS_PROPERTIES`), the focus listener's automation events, which
  one table names (`LISTENER_EVENTS`: a selected item, a menu opened, a
  notification and a window opened), and the text events; a mapping is
  cleared with a null array, since UIA refuses an empty one.
- UIA's first-time setup: every client in the crate, and the provider
  probe, first wait for it. It creates a client and builds a cache request
  once, under a lock, on a thread of its own (so a thread that only probes
  never joins COM), and pins the multithreaded apartment
  (`CoIncrementMTAUsage`) so the setup is not undone, because a cache
  request built on one thread while the setup runs on another fails with
  `E_FAIL` (mockapp's
  `tests/uia_bugs/a_cache_request_fails_while_uias_first_time_setup_runs_on_another_thread.rs`).
  The setup is one state of the process, not done or done with the
  hold's cookie, and a setup that fails gives its hold back, so the next
  call's try takes only one. `release_mta_usage()` gives that hold back.
  A process calls it only once it is finished with UI Automation, never as
  part of a shutdown that still uses it, since it ends the registering
  thread (below) that every registration in the process shares. The
  readers of `verbatim-reader-windows` never call it: they end without
  detach code, and the hold ends with the process.
- `init_mta()` joins the multithreaded apartment, failing on a thread
  already in a single-threaded one; `leave_mta()` leaves it again, once,
  for a thread done with UIA for good. `release_thread_state()` drops the
  per-thread client and walker behind `console_reports_formatting` and
  `nearest_window_handle`; a thread that used them calls it before it
  exits, since a thread-local destructor runs under the loader lock, where
  COM work must not run.
- `InMta<T>` holds only a COM interface or one of the
  crate's wrappers of one (the sealed `Apartment`), is `Send`, and is made
  and opened only with a
  thread's `&verbatim_win32::threads::Mta`, so an element passes between the threads of the
  apartment as it is: a reader's reducer, workers and UIA's callback threads.
  It rests on the setup's hold, which making a client takes first, so `release_mta_usage` comes only once no
  `InMta` is left. Its drop, in debug builds, ends the process on a
  thread marked by `verbatim_win32::calls::forbid_com` (a reader's main
  and hook threads) unless it holds a client (`Uia`), UI Automation's own
  object in this process: the last release of an application's object can
  call into the application and wait for it.

## Fetching elements

Every fetch takes a shape's `Request` and returns its `Cached` (the
shapes, below), or a `Live` when nothing of the element is read. Each
call waits up to `UIA_CONNECTION_TIMEOUT` to connect and
`UIA_TRANSACTION_TIMEOUT` for its answer, and every one is safe to call.

- `window_element_from_root(hwnd, request)`: a top-level window's
  element, found by descending its owner chain from the desktop's root
  in the raw view, since the raw view puts an owned window under its
  visible owner, or `None` when not found: for a caller that must not
  make a new connection by handle (`verbatim-event-record`). No proxy
  rule.
- `window_element(hwnd, request)`: a window's element
  (`ElementFromHandleBuildCache`), for an outpost's own application's
  window with a provider. It is refused, by the proxy rule, when only
  `UIAutomationCore.dll`'s own proxies serve the element returned, as a
  lookup of an application busy past the connection timeout returns; the
  rule reads the provider description cached with the lookup, an empty
  one counting as answered. The description counts as served only by those
  proxies when every provider it names, whatever its role (main,
  override, nested), is from `UIAutomationCore.dll`, so File Explorer's
  child windows whose main provider is the MSAA proxy under an override
  from `DUI70.dll` are answered; that test is public as
  `served_only_by_uia_proxies(description)`, which the UIA facts'
  programs (`uia-facts/`) apply to the lookups they classify. Each
  refusal is logged at debug with its window; a refusal is never retried, the next event or query that needs
  the window looking it up again. `focused(request)` is the focused element under
  the same rule. `any_window_element(hwnd, request)` is the lookup without
  the rule, for a window with no provider.
- `Live::walk(walker, direction, request)`: one tree-walker step, its
  neighbour's cache filled by `request` and the provider description, so
  `Cached::served_only_by_uia_proxies` tells, with no call, whether only
  UIA's proxies serve an element a walk fetched, such as a window's title
  bar, which no remote operation can import; for an element fetched any
  other way it answers `None`, which is not a failed read.
- `window_live(hwnd)`: a window's element with no cache, for a caller
  that only searches under it; one call.
- `request_fixed::<S>()` and `request::<S>(gates)`: a shape's request,
  without gates or for the gates given; local.
- `children(parent, request)`: `parent`'s raw-view children, each filled
  by `request`, in one `BuildUpdatedCache` on a copy of the request scoped
  to the children, as NVDA fetches children; a dialog's own text and the
  tree dump are gathered this way.
- `find_child_by_runtime_id(parent, runtime_id, request)`: a search of
  `parent`'s children only. No search of a whole subtree by runtime id is
  offered, since one enters any child window another process serves
  ([ADR 0005](../adr/0005-calls-that-reach-another-application.md), "A node whose element is gone"). The runtime id
  condition's `VARIANT` is built by `InitVariantFromInt32Array`, so no raw
  array is handled; `windows`'s `VARIANT` clears its array on drop. A
  search that finds nothing is `Ok(None)`, and so is one that passed over
  a child window whose process did not answer within the connection
  timeout; one that fails otherwise is an error.
- A `Node` read for Report Current Object includes `GridCounts`, the
  element's own Grid pattern's row and column counts
  (`NodeGates::counts`), which no other read takes.
- `selected(container, request)`: the first element of a selection
  container's current selection, or `None`. One `BuildUpdatedCache`
  refreshes the container as the `SelectionContainer` shape, which holds
  `SelectionPattern2`'s `FirstSelectedItem` and the `Selection` pattern,
  so NVDA's preference for the newer pattern costs two calls, and three
  for a provider without it. A missing pattern or an empty selection is
  `Ok(None)`, as is any failure but two: a call that timed out
  (`timed_out`) or found the container or item gone (`element_is_gone`)
  is an error, never "nothing selected". `selected_node(container,
  request, registry)` reads the item as a `Node` snapshot.
- `activate`: NVDA's activation ladder, `Invoke`, then `Toggle`, then
  `SelectionItem`'s select, each pattern fetched live, since activation
  is infrequent, and the next tried only when the element does not
  support one. Answers an `Activation`: `Performed` with
  `ActionName::Invoke` for an Invoke and no name otherwise, or `NoAction`
  for an element with none of the three; a fetch or call that fails is
  its `CallFailure`, nothing else tried, as NVDA's COM error ends its
  `doAction`.
- `compare_elements`: UIA's `CompareElements`, counted as one call, for
  the focus listener's log of whether two focus senders are one element.
- `raw_view_walker`, `control_view_walker`, `root_element`, and
  `property_condition`: local helpers.
- `nearest_window_handle(element)`: NVDA's `getNearestWindowHandle`, the
  native window handle of `element` or of its nearest ancestor that has
  one, in one round trip (`NormalizeElementBuildCache` against a walker
  whose condition excludes every element without one). It can block on a
  hung application, and is callable from UIA event threads because each
  outpost watches a single application (decision D9), as NVDA runs the
  same walk on its UIA event thread. Its client, walker and request are
  kept per thread. `nearest_window_lookup(element)` is the same lookup
  with a call that timed out (`timed_out`) returned as an error rather
  than as no window, so the focus listener can drop such a focus for the
  application not answering.

## Ancestors

`Uia::ancestors((element, element_window, nearest), request, registry,
(max_hops, parent_automation_id), stops)` gives the chain of an element's
ancestors, each read as the `Ancestor` shape, outermost first, as
`NodeSnapshot`s, each carrying its own class name from the role's cache
(`Ancestor::parts`, `Cached<Ancestor>::snapshot`), with the automation id
of the raw-view parent put in `parent_automation_id`. It is a per-hop `GetParentElementBuildCache` walk
over the raw view, capped by the caller and stopped by `AncestorStops`:
at a window read through the other API, at an ancestor the caller
already knows (`AncestorWalk::MetKnown`), or at the caller's
`out_of_time` check, a hop the transaction timeout ended, or a parent
found past `max_hops` ancestors (`AncestorWalk::Cut`, with the window
from which the caller completes the chain by plain windows, it included:
`plain_windows_start(nearest, hwnds)`, the outermost element's nearest
window, or that window's parent window when the outermost element is the
window's own, which the walk has read). The root has no
parent, which ends the walk as complete; any other failed hop, or one that
finds no parent, below the root ends it as `AncestorWalk::Failed`, carrying
a `FailedHop` (`Error` with the code, or `NoParent`) and the window the
chain goes on from, the parent window of the outermost element's nearest
window, as NVDA reads the window hierarchy when its UIA parent read fails.
`nearest` is the element's nearest window, 0 when not known; the outermost
element's is followed by `outermost_nearest_window(nearest, hwnds)`, local
calls: an element that is its window's own has that window, one with none
above one that had its own is hosted by that window's parent window, and
one with none above one with none has the same window as it
(`parent_window` is `GetAncestor` with `GA_PARENT`). Telling the root is
two local calls, made only when a hop fails. `AncestorStops::visited`,
when set, is told of each ancestor stepped to, reported or not, by its
runtime id and its own window, unless it is the root of a window read
through the other API: the raw view's chain, by which the outpost finds
an element again from a window down its runtime ids. `ancestors_from`
and `ancestor_chain_from_parts` tell it the same way: both run one loop
over the ancestors already read, each with its own way of taking one,
and make no call.

The walk never steps across the process boundary
(`books/dev/src/explanation/design/listener-without-connections.md`, section 3): before each
hop from an element whose own window has a parent window, or visible
owner, that another process serves, it stops and answers that window as
the one to continue through the other API.

Every ancestor below the desktop is reported, layout ones included, as
NVDA's focus ancestry holds every object; the desktop's root element
ends the walk unreported, since a focus's chain ends below the desktop
(Claude, 2026-11-21). Each carries whether UI Automation counts it both a
control and content (`NodeDetails::uia_layout`) and whether it has a
description whatever the theme (`NodeDetails::described`, from the
ungated description), both set by `Cached<Ancestor>::ancestor_snapshot`
and by the chain from parts, and Core alone judges which are focus
context, by NVDA's `isPresentableFocusAncestor`, over the whole chain.

- `Uia::ancestors_from(parents, registry, stops)` gives the same result
  from ancestors already fetched as `Ancestor`s, nearest first, such as
  those `verbatim_uia_rops::focus_ancestry` returns; a fetch cut short or
  ended by a failed step is reported as complete up to there, and the
  caller, which knows how the fetch ended, completes the chain.
- `Uia::ancestor_chain_from_parts(parents, registry, stops)` does the
  same for ancestors another process read and sent as their parts
  (`AncestorParts`: the cached parts, the own window handle, and whether
  UIA counts the element both a control and content), minting each node
  from its runtime id with no element kept: the outpost reports a UIA
  focus's ancestors this way from the focus listener's read
  ([How focus works](../../explanation/design/focus.md), "One UI Automation
  focus, end to end").

## Mapping and the `map` module

A node is read from the `Node` shape (below): name, control type, value,
native window handle, enabled, focus states, toggle, expand-collapse, and
selection-item state with their pattern-availability flags; the details,
each fetched only when the theme reports it (`FullDescription` and
`HelpText`, `AccessKey` and `AcceleratorKey`, spoken joined by two
spaces as NVDA joins them, `PositionInSet`, `SizeOfSet`, and `Level`);
for an element read alone, `BoundingRectangle` and `IsOffscreen`, and,
when the theme reports cell coordinates, the grid item's row and column;
and always `ClassName`, `IsDialog` (a dialog by NVDA's rule),
`IsPassword`, `IsRequiredForForm`, `IsDataValidForForm`, and
`ValueIsReadOnly` (the protected, required, invalid entry, and read-only
states), and `RangeValueValue`, the rounded value of a control with no
`Value` pattern. The last two are read only when `IsValuePatternAvailable`
and `IsRangeValuePatternAvailable` say the pattern is there, because a
remotely filled cache stores their defaults where a local one stores "not
supported". An ancestor adds `IsContentElement` and `IsControlElement`.
`runtime_id(element)` reads an element's runtime id, local, and answers
the COM error when the read fails; `Cached::runtime_id()` and
`Live::runtime_id()` take a failed read as no runtime id and log it at
debug, so the node registry mints such an element an identity it never
deduplicates, as it does one without an id.

UIA returns default values for properties an element does not support,
so every mapping treats the default as "not reported": the toggle,
expand-collapse, and selection-item states are interpreted only when
their pattern-availability flag says the pattern is there (a plain pane's
`ToggleState` reads as indeterminate), selection-item availability maps
to `Selectable` as MSAA's selectable bit does, and the details' empty
string and zero map to `None`. Every snapshot's name, value, and
description lose their bidirectional formatting characters as they are
read (`verbatim_text::strip_bidi_controls`), as NVDA strips the direction
marks from File Explorer's dates and the clock: every shape's parts are
built by one constructor that strips them, which a selected item's name
goes through too.

`map` holds the role and state mapping, the total
`notification_kind_from_uia` and `notification_processing_from_uia`
tables, and these rules:

- `map::value_from_selection(role, class_name, value_available)`, and
  `Node::value_from_selection`: a node's value is its first selected
  item's name, as NVDA reads it, for a combo box without the `Value`
  pattern, or a list whose class name contains `LoopingSelector` (a time
  picker's) without it.
- `map::with_legacy_checked_state(element, node)`: a menu item that no
  pattern makes checkable (`map::wants_legacy_checked_state`) is
  checkable and checked when its legacy MSAA state has the checked bit, as
  NVDA reads Windows Forms menu items. The state is read live, one call,
  only for such a menu item, as NVDA reads it lazily, because caching it
  for every element made UIA ask every provider for the
  `LegacyIAccessible` pattern. `map::add_legacy_checked_state` is the
  rule alone, for a state read already. A selected radio button is
  checked rather than selected, and a toggleable element other than a
  check box or toggle button is checkable.
- `map::ignores_notifications(class, automation_id)`: a terminal
  control's and the console host's text area's (automation id "Text
  Area") notifications are all ignored, as NVDA's terminal overlays
  ignore them.
- `map::is_terminal_class(class)`: Windows Terminal's text control
  (`TermControl`) and the one embedded in .NET applications
  (`WPFTermControl`) are terminals, by their UIA class as NVDA recognizes
  them; the mapping gives them `Role::Terminal`. The console host's text
  area is recognized by its window, in the outpost.

## Safe wrappers

The `windows` crate marks every COM method `unsafe` only because its
bindings are generated; an interface value is a counted reference to a
live object, and a gone provider or unsupported property comes back as an
error. So each wrapper method holds one documented `unsafe` call and is
safe to call.

- `ElementExt`, on `IUIAutomationElement`: the live calls
  (`current_control_type`, `current_i32_ignoring_default`, `current_bool`,
  `has_keyboard_focus`, `build_updated_cache`, `current_pattern`,
  `controller_for`, `find_first`, `find_first_build_cache`), each counted
  as one UIA call; no cached read, since the shapes make every one.
  `current_pattern` is the crate's one live pattern fetch, and answers
  `Result<Option<T>, CallFailure>`: `Ok(None)` for a pattern the element
  does not support (UIA's null pointer), and `CallFailure` for a fetch
  that failed, `TimedOut` (`UIA_E_TIMEOUT`), `Gone` (`element_is_gone`)
  or `Other`, so no caller reads a failed fetch as a missing pattern. A
  test makes a fetch time out at the fault point `PatternFetchTimesOut`
  ([verbatim-faults](verbatim-faults.md)).
- The calls by UI Automation's own ids, which the rewrite's Windows
  `Platform` makes ([verbatim-reader-windows](verbatim-reader-windows.md))
  and which apply none of the old readers' rules, the proxy rule or a
  shape's gates: `raw_condition`, `control_condition`, `not_condition`
  and `walker`; and `ByIdExt` on an element: `current_value` and
  `set_focus`. Its cached reads are the shape module's by-id shape:
  `Uia::id_request(ids)` is an `IdRequest`, and `focused_by`,
  `window_element_by`, `IdRequest::fill` and `IdRequest::walk` give a
  `ById`, as does `ById::delivered(element, ids)` for an event's element
  that a handler's cache request of `ids` filled, and whose `cached(id)`
  reads only an id its request held and
  refuses any other with no read made, as `CachedRead::NotRequested`, a
  defect apart from a failed read, the guarantee a shape gives, for ids
  the reader logic chooses per step. `Variant::of` parses
  a `VARIANT` once into what it holds, UI Automation's "not supported"
  and "mixed" sentinels included.
- `WalkerExt`, on `IUIAutomationTreeWalker`: `parent`, `next_sibling`,
  `previous_sibling`, `first_child`, and `normalize`, each built with a
  cache and counted.
- `elements_of` reads an element array, locally.
- The `VARIANT` readers `variant_string`, `variant_i32`,
  `variant_i32_array` (a range's annotation types, one integer or an
  array), `variant_f64`, `variant_optional_bool`, and `variant_element`
  give `None` for a sentinel or another type; `is_not_supported` and
  `is_mixed` tell UIA's two sentinels apart. `element_is_gone(error)` is
  UIA's element not available or a disconnected provider;
  `timed_out(error)` is a call that ended at the transaction timeout
  (`UIA_E_TIMEOUT`), which says nothing about what was asked.
  `CallFailure` is a failed call's error parsed once by those two tests
  into `TimedOut`, `Gone` or `Other`, each carrying the error.

The pattern methods the crate calls are crate-private wrappers of the
same kind. `unsafe` remains only in the wrapper module (`element.rs`),
the `VARIANT` and `SAFEARRAY` helpers (`com.rs`), the event handler
registrations, the provider probe's window message, client creation, and
apartment setup. The event handlers are COM objects generated by
`windows-core`'s `#[implement]` macro, in a module that scopes lint
allowances to the generated code.

## The `text` module

Safe wrappers over the text pattern, which the outpost's text protocol
reads with. Every method is a cross-process call, counted once: a text
range is a provider object in the application, so even copying one is a
round trip.

- `text_pattern(element)` fetches a node's `TextPattern`, one call,
  `Ok(None)` for none and a `CallFailure` for a failed fetch: its
  caret is read from its selection, as NVDA reads it, never from
  `TextPattern2`; `TextPatternExt` has `selection` and `document_range`.
- `TextRangeExt` on a range: `clone_range`, `compare_endpoints`,
  `expand`, `move_by`, `move_endpoint_to` (by another range's end),
  `move_endpoint_by_unit` (both moves' counts negative for a backward
  move whatever sign the provider gave, `signed_move`, as NVDA corrects
  them), `text` (UTF-16, up to a limit), `select`, `find_text` (case
  sensitive, forward or backward, `None` when the provider returns no
  range), `bounding_rectangles`, `culture` (the `Culture` attribute as a
  BCP 47 tag, `None` when the range mixes languages or the provider does
  not say), `language` (the same read as a `Language`: one tag, mixed, or
  none, so a caller reading several units asks once), `attribute` (any
  text attribute's raw `VARIANT`, sentinels included), and `attributes`,
  several attributes in one `IUIAutomationTextRange3::GetAttributeValues`
  call (NVDA's bulk fetch), falling back to one `attribute` call each, a
  failed attribute read as "not supported" as NVDA reads it.
- `locale_name` makes a BCP 47 tag from a locale id; `Endpoint` names a
  range's start or end; `uia_text_unit` maps a model `TextUnit` to UIA's,
  `None` for the sentence, which UIA does not have.

## Event registrations

The design is [ADR 0001: Focus](../adr/0001-focus.md), "Focus-following
subscriptions".

The registering thread's registrations are not recorded: the rewrite's
readers register through the recorded `UiaEventApi` of `crates/verbatim-live` instead, whose calls this crate's
`HandlerGroup` and `FocusHandle` make (`Uia::create_event_handler_group`,
`HandlerGroup::add`, `Uia::add_event_handler_group`,
`Uia::remove_event_handler_group`, `Uia::add_focus_handler`,
`Uia::remove_focus_handler`, `Uia::root_element_by` and
`Uia::remove_all_event_handlers`), and its wrapped sinks write each
invocation. A handler logs each call at trace level with its registration's
id (`Arrival`), and a panic in it is caught and logged (`guarded`).

- `Registration::with_parts(parts, scope)`, `retarget(scope)`,
  `retarget_to(scope, group)`, and `retarget_with(scope, group, also)`:
  one registration type for every event. A
  `Subscription` is `Properties` (property ids, such as
  `FOCUS_PROPERTIES`: name, value, range value, toggle state, enabled,
  expand/collapse, help text, and `ControllerFor`), `PropertyValues`
  (the same, the callback also receiving the event's new value, for
  [verbatim-event-record](verbatim-event-record.md)), `Structure` (the
  kind of a change to the tree under the scope, also for the recorder),
  `Event` (an
  automation event id), `Events` (several event ids through one handler
  whose callback receives the id), `Notifications` (the raising element
  with kind, processing, display string, and activity id),
  `ActiveTextPosition` (`IUIAutomation6`'s event, with the range now
  active), or `Focus` (focus changes anywhere on the desktop). The
  callback types are `PropertyCallback`, `ElementCallback`,
  `EventCallback`, `NotificationCallback`, `ActiveTextPositionCallback`,
  and `FocusCallback`.
- `Registration::open_answering(key, prepare, reply)`,
  `close_key_queued(key)`, `release_queued(release)` and
  `run_queued(work)`: what the rewrite's readers ask of the registering
  thread without waiting, so that
  their main thread makes no UI Automation call and releases no COM object
  (`docs/design/protocol.md`, change 10). The thread is started through
  `verbatim_win32::threads::MayBlock::spawn`, and hands its `&MayBlock` to
  what it runs for a caller: `prepare` and a `Work`, which open and
  release a caller's objects there, or, through `run_queued`, make a
  rewrite reader's registrations, so that the reader's registrations and
  its strays' releases share this one thread. Work the thread cannot take
  is kept unrun, never dropped on the caller's thread. The thread runs `prepare` on
  itself, after everything asked before, to make the registrations' parts
  and agile references from the objects it holds, which it releases there;
  registers each `Keyed` under the caller's key, held by the thread rather
  than by a value the caller keeps; and answers `reply` once. A `Reply`
  dropped unanswered, as when the thread ends first, answers that it ended,
  so a registration has one answer path; one not sent keeps its objects
  unreleased. `start_registering_thread` starts it before a reader's reducer
  runs. `open` is the waiting form, and `close_key(key)` and
  `close_every_key()` wait for the removal. A key opened again holds both
  registrations.
- The subscriptions are registered as an event handler group
  (`IUIAutomationEventHandlerGroup`), as NVDA registers its handlers: each
  handler is added to the local group, which is registered on each
  element of the scope with one `AddEventHandlerGroup` call. Each
  subscription is a `Part` whose events' elements arrive with its shape's
  properties and patterns prefetched. `Part::by_ids(subscription, ids)`
  makes one whose elements arrive with the property ids given, for a
  caller that reads them as `ById`; `Part::shaped::<S>(subscription)`,
  for a shape with no gates, makes one whose callbacks
  receive each element as a `Cached<S>` (the subscription is
  `Subscription<Cached<S>>`, wrapped inside into one that receives the
  raw element, so a registration holds parts of several shapes), and
  their reads are counted in `Registration::failed_reads()`.
  `.extended()` marks a part held only by the extended groups,
  `.text_events()` one that delivers text or caret changes, and
  `.value_only()` one held by the value group alone. Which groups hold a
  part is one value: shared, with its two marks, or held by the value
  group alone, which carries no mark, so a part cannot be marked both
  ways.
- A `Group` is NVDA's `Base` (every part not marked extended) or
  `Extended` (every part), or `ExtendedWithoutTextEvents`, every part but
  the text events, for an element whose text and caret changes reach the
  caller another way, or `Value`, only the parts marked value-only, for an
  element only whose value changes the caller follows, such as a focus's
  parent; no other group holds those parts. Each is built once per
  registration, on first need, with handler objects of its own: UI
  Automation removes a group from an element by its handlers, so a handler
  shared by two groups would leave an element with none once a move
  replaced one group there by the other, as `Follow` does for a console's
  terminal.
- A focus subscription is not part of the groups: its handler is
  registered on the registering thread's client itself
  (`AddFocusChangedEventHandler`) before any group, as NVDA registers its
  focus handler on the client that holds its global group, because UIA
  delivers the focus events Windows Terminal raises from a second
  identity of its terminal to a client with only a focus handler, but not
  to one that also has a group on the desktop's root
  ([`experiments/windows-terminal-raises-focus-from-a-second-runtime-identity/`](https://github.com/Neurrone/verbatim/blob/main/experiments/windows-terminal-raises-focus-from-a-second-runtime-identity/readme.md)).
  The handler is
  desktop-wide, so only the focus listener registers it. The order is
  NVDA's too: the desktop's root element is fetched before the focus
  handler is registered, the group is registered on that root after it,
  and parts asking for the same properties share one cache request;
  registered in another order, the second identity reaches the client
  now and then.
- Every handler names the UI Automation thread it runs on
  `verbatim-uia-callback` at its first event, unless the thread has a
  name already (once per thread; later callbacks cost a thread-local
  read), so a trace of the processor's scheduling tells the threads
  running Verbatim's handlers from UI Automation's own, which stay
  unnamed.
- A `Scope` is nothing yet, the subtrees of given elements (`Subtrees`),
  the whole desktop, or exactly given elements. The caller looks a
  window's element up itself, so the registering thread makes no
  connection by handle.
- A move (`retarget` gives the base group, `retarget_to` the group named,
  and `retarget_with` also gives each further element, alone, the group
  paired with it) is handed to the registering thread, so the caller never waits on UIA's
  removal, which waits for running callbacks; so no callback may wait on
  any registration's moves. The thread adds the group to each element of
  the new scope that does not already have it, then removes it from each
  element no longer in the scope, as NVDA moves its local group. An
  element that already has the same group, by `CompareElements`, keeps it
  with no call; a move to the same element with the other group adds the
  new one, then removes the old. Elements that fail to resolve or to
  register (an element that has gone) are skipped. A move queued behind a
  newer move of the same registration is skipped, unless a settle or close
  comes between. Every move and each call it or a close makes is logged at
  debug level with its result and elapsed milliseconds, at warn level when
  the call took longer than `UIA_CONNECTION_TIMEOUT` or was a failed removal,
  naming the element by runtime id. `settle()` waits until every move
  asked for before it has been made, for tests.
- `close()` ends a registration for good and returns once done: every
  move already asked for is made, then the registering thread removes
  each group (`RemoveEventHandlerGroup`) and the focus handler
  (`RemoveFocusChangedEventHandler`), each waiting for a callback in
  progress. Moving or settling a closed registration does nothing, and
  dropping one closes it. Each removal is tried once: a group a move
  failed to remove is tried again at the close (`books/dev/src/reference/uia-bugs.md`, "A
  registration that times out reports success"), and one whose removal
  fails at the close stays live, calling the closed registration's
  callbacks, until the thread ends and `RemoveAllEventHandlers` removes
  it. A `close()` made on the registering thread itself is queued and
  does not wait. `calls::count` and `Cached::agile` call the debug-build
  lock check (`verbatim_win32::held_locks::check`), and the catches around
  event callbacks end the process on its panic. The removals and the focus handler's add carry fault
  points, `RemoveGroup`, `AddFocusHandler` and `RemoveFocusHandler`,
  compiled into this crate's tests and under its `faults` feature, which
  also gives `kept_for_tests()`, how many closed or failed registrations
  the registering thread keeps for a failed removal
  ([verbatim-faults](verbatim-faults.md); mockapp's `failure_paths`).
  Under the same conditions, each registration call whose time passed
  the connection timeout, the calls logged at warn level for it, reaches
  the observation point `RegistrationCallPassedTimeout`, which mockapp's
  `time_limits` tests count.
- Every registration in a process is made by one registering thread with
  one client, created on the process's first registration, in the order
  asked, because Microsoft's guidance for UIA clients is that a client
  should not add or remove event handlers from several threads at once
  ([Understanding Threading Issues](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-threading)).
  The thread waits on its commands and wakes for nothing else. No call is
  given a deadline: UIA ends a registration on an application that does
  not answer at the connection timeout, and what is asked after it waits
  for it. `release_mta_usage` ends the thread, calling
  `RemoveAllEventHandlers`, and every registration still open then hears
  nothing more; a later registration starts the thread again, once the
  old one has ended. While it ends, which waits for any callback in
  progress, the thread's slot says so without being locked, and a
  registration or release asked for then is not sent, as to an ended
  thread, so no caller waits on an application under the slot's lock and
  two threads never add and remove handlers at once. A
  registration's first command is sent while the thread's slot is locked,
  so an end never falls between the thread's start and that command.
  `registering_thread_runs()` answers whether the thread runs.

The outpost's and the focus listener's registrations, their parts and
shapes, are described in `books/dev/src/reference/crates/verbatim-outpost.md`.

## Provider checks and the process boundary

- `raw_probe(hwnd) -> RawProbe`: the arbitration probe, which the
  outposts make on their own application's windows and the focus
  listener on the windows of the focuses it reads
  (`books/dev/src/explanation/design/listener-without-connections.md`, decision 2): one
  `SendMessageTimeoutW` of `WM_GETOBJECT` with wParam 0 and
  `UiaRootObjectId` sign-extended, with
  `SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT` and
  `UIA_RAW_PROBE_TIMEOUT_MS` (3,000 ms), counted as one window message, so it
  is called only from deadline-guarded threads. It asks once, as NVDA
  does, and its answer stands for `PROBE_LIFE_US` ([verbatim-model](verbatim-model.md), `request`) ([ADR 0001: Focus](../adr/0001-focus.md), "One judge per
  fact"). Unlike `UiaHasServerSideProvider`, which NVDA calls, it
  sends only that one message and makes no UIA connection, so it answers
  correctly where a connection would meet another process's queued remote
  operation, and where `UiaHasServerSideProvider` gives a new console
  window a false "no" (`books/dev/src/reference/uia-bugs.md`). It runs UIA's first-time
  setup first. `raw_probe_verdict(sent, answer, last_error)` reads the
  outcome, a pure function: exactly `0x10000` is `RawProbe::Provider`;
  any other answer is `Answered` (no provider); a failure is `TimedOut`
  (or judged hung),
  `Gone`, or `Failed` with its error, a window of higher integrity's
  denial among them; `Abandoned` when an abandoned
  worker's gate refused it, no fact about the window, which the
  arbitrator records nothing for. `RawProbe::answer` parses it into the
  model's `ProviderAnswer` (a provider, none, a timeout, or a failed
  message), or `Unprobed` for a probe that told nothing of the window. The probe's memory cost in the application is
  risk 7 of `books/dev/src/explanation/design/listener-without-connections.md`.
- The process-boundary and provider-process functions
  (`serving`, `served_by`, `is_top_level_window`,
  `parent_across_process_boundary`, `raw_view_parent_window`) are
  `verbatim_win32::provider`'s ([verbatim-win32](verbatim-win32.md)).
- `console_reports_formatting(hwnd)`: the check NVDA makes on a console
  window with a provider before using it, whether its text area reports
  one visible range with its font. `held_console_reports_formatting(uia,
  sender, automation_id, out_of_time)` is the same check from an event's
  sender the caller holds, with no connection to the window, the focus
  listener's: the sender is the console's text area (automation id
  `CONSOLE_TEXT_AREA`), whose Text pattern is read from its cache
  (`TextAreaPattern`), or the console window's element, under which the
  text area is found. Each answers `None` when the application did not
  answer in time, and the held check also when its sender is gone or the
  caller's time ran out, so the caller asks again.
  The tests' console comes from `verbatim-test-console`.

## Counting calls

Each call is counted in `verbatim_win32::calls`' per-thread count
([verbatim-win32](verbatim-win32.md)), once the thread's call gate lets it
be made. Every call that reaches the application is counted where it
is made: the `*BuildCache` fetches and tree-walker steps,
`BuildUpdatedCache`, `FindFirst`, `CurrentControllerFor`, pattern fetches
and methods, `NormalizeElementBuildCache`, and the provider checks' text
reads as UIA calls, and the raw probe as one window message. The calls
that connect to a window by its handle (`ElementFromHandle`,
`ElementFromHandleBuildCache`, `GetFocusedElementBuildCache`) also count
as connections (`CallCounts::connections`), which the focus listener
keeps at zero (`books/dev/src/explanation/design/listener-without-connections.md`, section 2).
Cached reads, `GetRuntimeId`, and creating clients, conditions, walkers,
and cache requests are local and not counted, nor are event
subscriptions (`books/dev/src/reference/performance.md`, "What counts as a call").

Each thread also counts its failed cached reads, a cached read UIA
answers with a failure for a property or pattern the element's request
did not hold: `calls::take_failed_reads()` and
`calls::peek_failed_reads()`. Their owners gather them, including
`Registration::failed_reads()` for the callbacks on UIA's threads
(`books/dev/src/explanation/design/uia-shapes.md`, section 3.6). The shape module's unit tests
read every shape, for every combination of its gates, through the
crate-private cached-read seam against a recording source that answers
every read, and assert that the properties and patterns read, with the
prefetched patterns, equal the request for those gates exactly, so a
missing read and an over-fetch both fail.

## Shapes

The shape module is `books/dev/src/explanation/design/uia-shapes.md`, section 3. A shape is a
struct whose fields are what one purpose reads of an element; its cache
request and its read are generated from one field list by a macro
private to the crate, so a shape's read names exactly the properties and
patterns its request holds.

- `Shape`, `Ungated` and `Covers<T>`, sealed traits. `Shape` carries the
  shape's `PROPERTIES` and `PATTERNS`, `UNGATED` (the properties every
  request of it holds), `all_on()`, and its gates type, `()` for a shape
  with no gates, which `Ungated` marks. `Covers<T>` says a shape's ungated
  request holds every property and pattern of `T`'s, checked at compile
  time.
- Gates: a shape declared with gates has a gates struct of its own
  (`NodeGates`, `AncestorGates`), with a `bool` for each gated property
  and an `Option` of the group's gates for each gated group, and each
  gated field reads as an `Option`, `None` without touching the cache
  when its gate was off. The outpost maps the theme to the gates.
- The groups: `RoleCore` (control type, class name, `IsDialog`,
  `IsTogglePatternAvailable`, native window handle; `role()`, and
  `window()`, the handle an element that is its window's own carries in
  `NodeDetails::window` from every shape's `parts`, `None` for an element
  inside a window),
  `ValueSet` (the Value pattern's value and the range value with its
  availability; `value(class_name)`), `States` (every state property but
  `IsOffscreen`; `states(role, offscreen)`), `Description`, `Shortcut`,
  `Position`, `Place` (`BoundingRectangle` and `IsOffscreen`), and `Cell`
  (a grid item's availability, row and column; `position()`, one-based,
  with no table, which `Cached<Node>::table` or the program's step reads:
  `containing_grid`, one call, hashed by `table_id` over `runtime_id_key`
  so that a program's answer and a classic read's are equal). A read of many elements never holds `Place`, as NVDA's base
  cache holds neither, because for some elements, a top-level window's
  title bar among them, UIA answers either only by sending the
  application's UI thread `WM_GETTITLEBARINFOEX` (decision 9 of
  `books/dev/src/explanation/design/uia-shapes.md`). A rectangle that does not fit reads as
  `None`.
- `Kept`: the native window handle and class name, all any reader of a
  kept element reads, covered by every shape whose elements are kept.
  `FocusInput`: control type and native window handle, what the remote
  focus query reads of its input.
- `RecordedEvent`: what `verbatim-event-record` writes of an event's
  element: name, control type, class, automation id, framework, native
  window, process, keyboard focus and runtime id, the last read from the
  cache by a read kind of its own, so that a delivery makes no call.
- The event shapes: `ListenerEvent` (NVDA's twelve base properties,
  `IsDialog` and `IsTogglePatternAvailable`, with the Text pattern;
  `parts(runtime_id)`; `lacked_keyboard_focus()`, true unless its cached
  `HasKeyboardFocus` is true, since a provider that answers nothing and
  one whose answer fails leave the same default), `ListenerProgress`,
  a `ListenerEvent` with the range value, minimum and maximum and its
  `Place`, for the listener's desktop-wide progress bar subscription, so
  that a bar is told with no call, `ListenerSelection`
  (the listener's element selected: a `ListenerEvent` with what Core
  speaks of an item selected in a focused list, `ValueSet`, `States`,
  `Description`, `Shortcut`, `Position`, `Cell` and the level, 40
  properties, a `Node`'s without its `Place`; `parts(runtime_id)`),
  `PropertyEvent`
  (`RoleCore`, name, `ValueSet`, `States`, the process id, the Text
  pattern's availability and the automation id, which with the Text
  pattern tell a suggestions field; `parts(runtime_id)`), and `TextEvent` (process id, native window handle
  and class name). All four cover `Kept`, `ListenerEvent` covers
  `FocusInput` and `TextAreaPattern`, and `ListenerSelection` covers
  `ListenerEvent` and both of those.
- The fetch shapes: `Node` (`RoleCore`, `ValueSet`, `States`, name, four
  gated details, the `Description`, `Shortcut` and `Position` groups and
  the level, and the gated `Place` and `Cell`: 22 to 34 properties;
  `parts(runtime_id)`, and on `Cached<Node>` `snapshot(registry)`, which
  keeps the element), covering `Kept` and `FocusInput`; `Ancestor` (a
  `Node`, its own ungated `Description`, the content and control flags,
  and its automation id: 27 to 37; `is_control_and_content()`,
  `layout_description()`, and `snapshot` and `ancestor_snapshot` on
  `Cached<Ancestor>`), covering
  `Kept`; `DialogText` (role, value, states, name and description), a
  dialog's child; `SelectionContainer` (`SelectionPattern2`'s first
  selected item, read as an `ElementValue`, and the `Selection` pattern);
  `SelectedItem` (name and keyboard focus; `name()`), an item found among
  a focused combo box's children; `SuggestionsRefresh` (Text pattern
  availability, automation id, and whether `ControllerFor` names any
  element; `reports_suggestions()`, `controls_any`), what the outpost
  reads for Core's request of a node's `Suggestions` property;
  `ComboBoxRefresh` (control type, framework, provider description,
  native window handle, and the `Value` and `Selection` patterns'
  availability; `is_net_framework_win_forms()`, NVDA's test of a classic
  .NET Framework Windows Forms combo box), what it reads for a node's
  `HasValuePattern` and `ComboBoxList` properties; `WindowLookup` (native window handle); `TextAreaPattern`
  (the Text pattern of an event's sender), the held console check's; and
  `ShellButton` (native window handle, control type, name, and whether it
  is off the screen), what File Explorer's outpost reads of each of the
  shell's buttons.
- `Request<S>`: a shape's cache request, keeping its gates (`gates()`);
  `with_process()` is a copy that also caches the element's process, for
  the outpost's read of the focused element, which checks it before
  anything else is read.
- `Cached<S>`: an element whose cache `S`'s request filled, made only by
  this crate: by a fill from a `Request<S>`, a registration's part,
  `Agile::resolve`, `narrow`, or `Fill::claim`. `read()` reads the shape
  locally; `live()` gives the `Live` element; `gates()`; `runtime_id()`;
  `agile()` makes the `Agile<S>`; `narrow::<T>()` reads the same element
  as a shape it covers; `cached_process()` reads the process a
  `with_process()` request cached (`ProcessOrigin`, a crate-internal
  shape), `None` when it holds none; `observe_cached(property,
  ignore_default)` gives the raw cached value, for tests only.
- `Agile<S>`: a `Cached<S>` for another thread, `Send` and `Sync` with no
  `unsafe`; `resolve()` gives the `Cached<S>` back, and `reference()` the
  untyped agile reference a `Scope::Elements` takes.
- `Live`: an element for calls into its application, with no cached
  read: `new`, `element()`, `runtime_id()`, `refresh(request)`
  (`BuildUpdatedCache` into a shape), `find_first(scope, condition,
  request)`, `walk(walker, direction, request)` (one step, `Direction`
  naming the neighbour, the last child among them, into a shape), `step(walker, direction)` (the same
  step with no cache, for a walk that compares runtime ids alone) and
  `normalize(walker, request)`.
- `Fill<S>`: the token `verbatim-uia-rops` fills a remote program's
  caches with: `properties()` and `patterns()`, `request()` for its
  classic fallback, and `claim(element, absent)`, hidden from the
  documentation, which wraps an element the program returned as a
  `Cached<S>`. Neither `Clone` nor `Copy`. That a program fills its caches
  from the token's list is reviewed code, not something the compiler
  proves.
- `Absent` and `LEFT_OUT_WHEN_UNSUPPORTED`: the record a remote program
  returns of the properties (`IsDataValidForForm` and `IsEnabled`) it left
  out of an element's cache because the element does not support them, so
  a read of one answers "not supported" without asking UIA (decision 3 of
  `books/dev/src/explanation/design/uia-shapes.md`). A local fill's record is empty. `IsEnabled`
  is read ignoring UIA's default, and an element that does not support it
  is enabled, as NVDA reads it.

The shape module's reader is the only cached read in the workspace.
`cargo xtask ci` rejects a raw cached read anywhere but the shape module
and `Uia::children`'s read of cached children, a raw cache refill outside
this crate, and `Fill::claim` outside `verbatim-uia-rops`
(`xtask/src/shapes.rs`; `books/dev/src/explanation/design/uia-shapes.md`, section 3.5).

## The node registry

`NodeIdRegistry` maps UIA runtime ids to stable `NodeId`s and keeps the
live element behind each as an `Agile<Kept>` (decision 2 of
`books/dev/src/explanation/design/uia-shapes.md`), one record per kept
node holding its runtime id and its element, with an index of the
records by runtime id. `new(counter)` takes a shared counter so
the UIA and MSAA registries in one outpost never hand out the same id.
`id_for(runtime_id)` and `id_for_element(runtime_id, element)` mint or
look up a node, the second keeping a `Cached<Kept>`, which a keeper of
any shape covering `Kept` makes with `narrow`, its agile reference made
before the lock; `keep(runtime_id, agile)` does the same from an agile
reference made already, returning the element it replaced; `existing_id`,
`holds`, `ids`, and `runtime_id_of` look up; `element_of(node)` gives the
`Agile<Kept>` back, which a reader refreshes into a declared shape when
it needs more; `evict_element` takes a node's element out, returning it.
The walks (`Uia::ancestors`, `ancestors_from`, `selected_node`,
the shapes' `snapshot`, and `verbatim-uia-rops`'s tree dump)
take an `Interning` (`&dyn Interning`: `id_for`, `id_for_element`) rather
than the registry, which the outpost's object store implements to tag
each node issued or looked up with the request that named it, and the
registry implements untagged. Nodes stay until the outpost
releases them with `retain`, which returns them as `Released`, to be
dropped once no lock is held, since releasing an element can call into
its process. They are not dropped when their window is destroyed, since a
runtime id has no documented structure naming its window, so a node Core
still holds after its window closed is the node for any new element
given the same runtime id; NVDA has the same exposure. A runtime id is
unique only among live elements (File Explorer gives a dead element's id
to a new one); the node keeps its id, and `evict_element_if` takes the
kept element out, only if it is still the one kept, compared by agile
reference (`Agile::same_as`), when the focus listener read that the
element the id stood for lost the focus or is gone.
