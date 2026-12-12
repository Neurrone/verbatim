# verbatim-win32

The local window and process queries more than one of Verbatim's
processes makes: the readers, Core's shell, the MSAA and UIA clients and
the recording. All but one are local: `window::combo_box_list` sends
the combo box a message (`GetComboBoxInfo`), a call into its application;
every other query is safe on any thread, a hung application's windows
included, and none is counted (`books/dev/src/reference/performance.md`, "What
counts as a call"). Window handles are `isize`. A query that may find no
window or thread answers `None`, and a thread is a `ThreadId`, which cannot
be 0. A few forms answer 0 for none: `provider::parent_window`,
`outermost_nearest_window` and `plain_windows_start`, the raw reads
`window::ancestor_raw`, `ancestor_by_flag` and `owner_raw`, and
`window_facts`' `WindowReads` (`parent`, `root`, `root_owner`,
`foreground`, `active_window`).
`window::window_class_name` and `WindowReads::class` answer an empty string
for no window. It is a
Windows-specific crate and depends on `verbatim-model`,
`verbatim-recording`, `verbatim-windows-calls` and the Windows bindings.

Public API:

- `segment` — a run recording's log segment (`docs/design/recording.md`,
  section 8.2): `create_new(path)` makes a 64 MiB file, refusing one that
  exists, and `NewSegment::map` maps it and touches every page before
  handing it over, so no writer makes a page's first touch; `Mapped`
  takes a line's bytes, says the room left, and unmaps at its drop;
  `rename_new(from, to)` renames a file, refusing a name that exists
  (`AlreadyExists`), for the blob store.
- `machine` — `windows_facts()`, the build, revision and display version
  from the registry and the UI Automation core's file version, for a
  recording's header.
- `duplication` — `Duplication`, DXGI Desktop Duplication of the first
  output on a plain Direct3D 11 device, its frames copied into a buffer
  of raw BGRA pixels: `take_newest` copies the newest frame presented,
  giving its present time on the performance counter, duplicates again
  when access is lost, and refuses a frame of another size. The recording
  process's video and the agent's `capture-desktop` use it.
- `token` — `Token`, a recording folder's `recorder.jsonl.part`, opened
  with no sharing so one finalizer holds the folder, written whole and
  renamed through its own handle (`SetFileInformationByHandle` with
  `FileRenameInfo`), so the token is never let go before the account is
  in place.
- `threads` — proofs of what a thread is, each not `Send` and made only by
  what makes the thread so. `MayBlock` says that work that may block is
  allowed on the thread: only `MayBlock::spawn(name, body)` makes one,
  inside the thread it starts, and hands `body` a reference. Two kinds of
  work that may block ask for one, so they do not compile on a thread that
  must stay responsive: opening a reader's element on its way to a worker
  (`UnopenedElement::open`), and `verbatim-process`'s `Contained::kill`.
  A UI Automation registration's close, which waits for its callbacks, does
  not ask for one, and the drop of an application's COM object held some
  other way is caught only in debug builds, by the abort on a thread
  `forbid_com` marks. A clone stays on its thread, so a worker may keep
  one. `Mta::join()` joins the multithreaded
  apartment and gives the thread a token, which `Mta::leave` takes back.
  It does not hold the apartment for the process; UI Automation's setup
  does, before any client is made (`verbatim-uia`'s `InMta`).
- `calls` — the one per-thread count of the calls the MSAA and UIA
  clients make: `count(kind)` counts one once `check()` lets it through,
  and runs the debug-build lock check first; `count_connection()` marks
  the call just counted as a connection to a window by its handle;
  `take()` returns the thread's `CallCounts` since the last take and
  resets them, and `peek()` returns them without resetting. Beside the
  count is a call gate a thread may install, bound to its charge
  (`calls::install`, the `calls::Charge` trait), and uninstall
  (`calls::uninstall`): `check()` fails with `CallError::Abandoned` once
  the charge is abandoned, so the call is not made, its error `E_ABORT`
  (`ABANDONED`, `is_abandoned`) never read as a fact about the
  application, and `abandoned()` says whether this thread's gate is dead.
  A thread with no gate makes every call. The rewrite's readers gate and
  count in their `Platform` (`verbatim-reader-rules-rewrite`'s crate
  guide, "The platform").
  `forbid_com()` marks the calling thread, for its life, as one that
  must stay responsive and so releases no COM object of an
  application's; `com_forbidden()` reads the mark, which
  `verbatim-uia`'s `InMta` checks as it is dropped.
- `held_locks` — the debug-build lock check: `hold(location)` records in
  the calling thread's eight slots that it holds a lock taken there,
  returning a `Held` whose drop empties that slot, so the record is right
  whatever order guards drop in; `CheckedLock<T>` is a lock that records
  itself so as it is taken, the one the rewrite's locks use (UI
  Automation's setup and registering thread, a registration's commands,
  and a reader's shared client); `check(what)` fails when any slot is
  filled, writing a message naming `what`, its place and every lock's
  place to standard error and the log, then panicking with a
  `LockHeldAcrossCall` payload; a ninth lock held at once fails the same
  way. `abort_if_lock_check(payload)` ends the process when a panic caught
  around application calls carries that payload, so no catch hides it.
  In release builds `hold` and `check` do nothing. Every counted call and
  agile reference is checked. The check panics, and in
  debug builds aborts where a panic around application calls would be
  caught (a worker and UIA's event callbacks), after writing its message
 . An object released under a lock that is not a
  `CheckedLock` is not checked. It costs about 60 ns per acquisition in
  debug builds, measured on 2026-11-01, and nothing in release builds.

- `window` — queries by window handle, and `hwnd` and `handle_value`, which turn a handle value into an `HWND` and back. The general ones: `window_exists`,
  `window_is_visible`, `is_enabled`, `is_child`, `desktop_window`,
  `window_class_name`, `combo_box_list` (a combo box's drop-down list by
  `GetComboBoxInfo`, a message to its application), `window_thread`, `style`, `rect`, `parent`,
  `top_child`, `related` and `is_multiline_edit`; `top_level_of`,
  `root_owner_of` (the top of the owner chain, `GA_ROOTOWNER`),
  `foreground_window_handle`,
  `focus_window` (the window with the keyboard focus, else the active
  window), `thread_focus_window(of)` (a thread's focus window alone,
  as NVDA's reads of the focus take it), `gui_thread(of)` (a thread's
  active and focus windows in one `GetGUIThreadInfo`), each of a
  `GuiOf::{Foreground, Thread(ThreadId)}`, so that NVDA's read of thread 0
  as the foreground's is a choice the caller writes.
  `window_is_hidden_frame` and `window_belongs_to_hidden_frame` recognize
  Core's hidden frame by its marker property and its owner, Core being
  the calling process's parent. `readability(hwnd)` is whether a window
  can be read, by Windows' own state, a `Readability`: `Gone` for no
  window, or one no longer, which is never judged hung; `Ghosted` when a
  ghost window stands in for it, which counts as hung (`is_hung`); `Hung`
  when the system reports its application hung; `Readable` otherwise, in
  NVDA's order, all local calls. `event_window_unreadable(hwnd)` is why an
  event's window cannot be read, if it cannot (`Readability::reason`).
  `hung_window_from_ghost(hwnd)` is the hung window a ghost window stands
  in for, by user32's undocumented `HungWindowFromGhostWindow`, the
  converse of the `GhostWindowFromHungWindow` NVDA uses; `None` for any
  other window: the Windows `Platform` maps a ghost through it, since a
  ghost's own process is the desktop window manager's.
  `input_desktop_opens()` is NVDA's test after a desktop switch, whether
  `OpenInputDesktop` opens the input desktop now: it does on the user's
  desktop and not on the secure desktop; local calls.
  `top_level_windows(pid)` judges a
  window's application by the process that serves its UIA
  (`provider::served_by`). `is_topmost(hwnd)` and `active_window()` are the
  local reads the window facts take for Core's acceptance.
- `provider` — the process that serves a window's UI Automation
  (`books/dev/src/explanation/design/listener-without-connections.md`, section 4.3):
  `serving(reads, hwnd, raised_by)`, `served_by`,
  `is_top_level_window`, `parent_across_process_boundary`,
  `raw_view_parent_window`, `parent_window`, `outermost_nearest_window`
  and `plain_windows_start`.
  `served_by(hwnd, pid)` is whether `pid` serves the window, for a console
  window by whether it is one of `pid`'s threads' windows, so a console
  host's reader still recognizes its own console window.
  `is_top_level_window(hwnd)` is whether `hwnd` is its own root
  (`GetAncestor` with `GA_ROOT`). `parent_across_process_boundary(hwnd)`
  is the window above `hwnd` in UIA's raw view when another process
  serves it: its parent, or, for a top-level window, its owner while the
  owner is visible; `None` for a top-level window with no visible owner
  (the boundary is defined in
  `books/dev/src/explanation/design/listener-without-connections.md`).
  `raw_view_parent_window(hwnd)` is that window whatever process serves
  it. All are local calls.
- The process serving a window is decided by one rule,
  `window_facts::Owner::serving(class, reads, raised_by)`, which
  `provider::serving(reads, hwnd, raised_by)` reads the window's class and
  owner for: the owner by `GetWindowThreadProcessId`, except a console
  window, whose owner is its client and whose provider is its console
  host: given an event raised on the window (`Raised`), a `WinEvent`'s
  raising thread, which for a console window is the host's own, by the
  thread's process (`GetProcessIdOfThread`), or a UI Automation event's
  provider process, named directly, the most direct evidence; with no
  event, the host read from the client with `NtQueryInformationProcess`'s
  `ProcessConsoleHostProcess` (`console_host_of`). It answers
  `window_facts::Serving`: `Process(pid)`, `UnreadConsole` for a console
  whose host cannot be read, as for a client that runs as another user,
  never the client nor 0, and `NoWindow`. `Serving::same_process` answers
  `Same::{Yes, No, Unknown}`, so that two misses never compare equal;
  `Serving::window` gives it as `verbatim_model::window::ServingProcess`,
  `None` for no window, which the rewrite's window facts carry; and
  `Serving::process` gives the process when it was read, `None` for a
  console whose host could not be read and for no window. `Owner`'s
  process is private to this crate and `window_owner` is crate-private,
  so no other crate can take a window's owning process for the one that
  serves it; a window's thread is `window::window_thread`.
- `window_facts` — the reads of Windows' own state that decide which
  process serves a window, every one a call to Windows and none into an
  application: `WindowReads`, the reads (class, owner as an `Owner`, a
  console client's console host, a thread's process, parent, root, root
  owner, `IsChild`, topmost, the desktop, the foreground, the foreground
  thread's active window and the hidden frame), with `SystemReads` making
  them; `Owner`, `Raised` and `Serving`, above. The rule is pure over
  `WindowReads`, so every case is a unit test.
- `integrity` — `process_integrity(pid)` and `own_integrity()`, a
  process's mandatory integrity level.
- `process` — `Live`, kernel32's process calls as `ProcessApi`, each one
  call deciding nothing, with a `QueryHandle` as its process (made `From`
  an `OwnedHandle` with `SYNCHRONIZE` and query rights), whose `wait` and
  `integrity` are `Live`'s `ProcessApi` calls; the rule for "ended" over
  these calls is the readers' own, applied by `verbatim_process::run`
  ([verbatim-process](verbatim-process.md));
  `Exiting::new(process)`, a handle the caller holds already, such as a
  child's from its launch, to wait on; and
  `ExitWait::start(process, told)`, a wait on
  Windows' thread pool (`CreateThreadpoolWait`) that calls `told` once at
  the exit, on a pool thread; its drop disarms the wait, waits out its
  callbacks and cancels those not begun, then closes it and frees `told`,
  so nothing is told after the drop returns (`docs/design/protocol.md`,
  change 17). The readers tell a
  process whose read failed as one they cannot open
  (`verbatim_protocol::peer::ProcessKey::Unopenable`), whose exit is never told.

Tests: the window queries against message-only windows this test
process makes, on one thread and on two, and the console tests against a
console from `verbatim-test-console`: a console window is its console
host's, never its client's, and a console window and its client's own
window are not one application.
