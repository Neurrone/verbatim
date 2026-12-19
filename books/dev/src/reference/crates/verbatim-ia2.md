# verbatim-ia2

The MSAA client calls of the rewrite's Windows `Platform`
([verbatim-live](verbatim-live.md)) and of the event recorder
([verbatim-event-record](verbatim-event-record.md)): the safe
`IAccessible` wrappers, the `WinEvent` hooks that deliver each event to
its own sink, the window messages with integer parameters and an edit
control's three typed sends, and Uniscribe's characters over a
line. Of
IAccessible2 it asks only whether an object has it: `Accessible::ia2`, a
`QueryInterface` for `IServiceProvider` and its `QueryService` for
`IAccessible2`, each counted, gives an `Ia2`, which holds the interface as
the `IUnknown` the service handed over, no IAccessible2 method being bound
yet.

Public API:

- `Accessible` — an `IAccessible` with the child id it is read at,
  `CHILDID_SELF` (zero) for the object itself. Each method that reaches
  the application holds one `IAccessible` or `oleacc` call and counts it
  as one MSAA call in `verbatim_win32::calls`' per-thread count
  ([verbatim-win32](verbatim-win32.md)), so a caller counts nothing
  itself; the count also runs the debug-build lock check
  (`verbatim_win32::held_locks::check`). Each answers `Call<T>`
  ([verbatim-windows-calls](verbatim-windows-calls.md), `failure`), so a
  gone object and a failed call are apart:
  `Accessible::of_event` (`AccessibleObjectFromEvent`, at the child id it
  answers), `text_field` (a `TextField`, empty for none), `role_value`,
  `state_value`, `location_read`, `parent` (`accParent`, then a counted
  `QueryInterface` for `IAccessible`), `child_count`, `children_reached`
  (`AccessibleChildren` from a place, for a count), `focus_reached` and
  `navigate_reached` (each answering a `Reached`, a query for
  `IAccessible` that failed for another reason than the object's being
  none failing the read), `window_read`, `identity_string` (a counted
  `QueryInterface` for `IAccIdentity`, whose `E_NOINTERFACE` is no
  identity and any other failure an error, then `GetIdentityString`),
  `has_identity`, that query alone, and `take_focus`. `with_child` and
  `child` build and inspect one without a call, and `canonical`, the
  `IUnknown` identity, is local and not counted. Each read is one call
  into the application, the query for `IAccessible` on an object the call
  answered being in this process
  (`books/dev/src/reference/performance.md`, "What counts as a call").
- `Ia2` — an object's `IAccessible2`, which only `Accessible::ia2` gives.
- `Reached` and `TextField` — `verbatim-windows-calls`' MSAA types, over
  `Accessible`.
- `address_of(identity)` — the window, object and child ids an identity
  string names, for one of oleacc's standard objects of a window, `None`
  for any other, failing only when oleacc's `IAccPropServices` cannot be
  made. In-process.
- `CHILDID_SELF` — the child id of the object itself.
- `sink_hook::set(event, process, sink)` — one out-of-context `WinEvent`
  hook of one event, scoped to one process or 0 for every process,
  delivering each to its own sink on the setting thread, which
  `verbatim-live` answers `WinEventApi`'s registration with; none when
  Windows refused it. The hook decides nothing: what it was set for is its
  sink's, and the filter runs there. The setting thread keeps each hook's
  sink by the hook's handle, since the hook procedure has no context of
  its own; dropping the `Hook` removes the hook and its sink.
- `sink_hook::HookThread::spawn(name, start)` — a thread that runs a
  message loop for the hooks its start sets, at `EVENT_THREAD_PRIORITY`;
  dropping it ends the loop, and the thread drops what its start made,
  removing its hooks there.
- `EVENT_THREAD_PRIORITY` — the `WinEvent` thread's priority, which the
  event recorder's `WinEvent` thread runs at too.
- `event_clock()` — the clock `WinEvent`s are stamped with,
  `GetTickCount`.
- `send_integers(hwnd, message, wparam, lparam)` — sends an
  `IntegerMessage`, a message whose parameters and answer are plain
  integers (the tree view's and list view's, and an edit control's line
  and length messages, as the enum lists them), so that no message sent
  carries a pointer into this process; `IntegerMessage::of` names one by
  its number. It is sent with
  `SMTO_BLOCK | SMTO_ERRORONEXIT` and no time limit of its own, the
  largest that `SendMessageTimeoutW` waits, so the send returns only once
  the window procedure has answered or its thread has ended. A failure is
  answered as the thread's last error, leaving the `Platform` to tell a
  gone window by `IsWindow`. A tree view item handle is sent back only to
  the control that produced it.
- `edit_selection(hwnd)`, `window_text(hwnd, length)` and
  `edit_line(hwnd, line, length)` — the three sends whose pointers name
  buffers of their own, locals of the send, which Windows marshals for
  these system messages: `EM_GETSEL` with two `DWORD`s, which carry the
  full 32-bit offsets; `WM_GETTEXT` into `length + 2` units, offering
  `length + 1`, as NVDA's `windowText` sizes it, answering the units
  copied, and `AppFailure::Unreadable` when that buffer cannot be
  allocated; and `EM_GETLINE` into `length` units, its first word holding
  that size, so at most 65,535, answering the units copied. Each is sent as `send_integers` sends, so
  its buffer outlives the send.
- `uniscribe::character_breaks(text, at)` — Uniscribe's character
  around an offset of a line, ported from NVDA's
  `nvdaHelper/local/textUtils.cpp`; `uniscribe::character` gives the
  span. A classic edit's words are `verbatim-text`'s, not Uniscribe's.

`unsafe` code lives only in the modules that wrap the platform:
`accessible`, the safe MSAA wrappers and the `VARIANT` union reads;
`window`, the window messages; `uniscribe`, Uniscribe's character breaks; `com`,
the child-id `VARIANT`s; and `sink_hook`, the hooks and their message
loop. Each block carries a
`SAFETY` comment.

Tests: `sink_hook`'s unit tests raise an event on a message-only window
and check that its hook's sink hears it; `uniscribe`'s check its spans at
every offset of texts against the spans NVDA's own helper gave for them.
