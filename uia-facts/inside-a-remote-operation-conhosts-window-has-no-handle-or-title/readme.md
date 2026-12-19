# Inside a remote operation, conhost's window has no handle or title

## Fact

Read inside a remote operation, the window element above a focus in conhost's text area has no native window handle and no name; only the client side's window proxy supplies them (`books/dev/src/reference/uia-bugs.md`, the fault of that name).

## The fault

### Trigger

A remote operation reads the ancestors of a focus in conhost's text area, which has no window of its own, up to conhost's window element (runtime id `[42, hwnd]`).

### Symptoms

Read inside the operation, the window element has no native window handle and no name; only the client side's window proxy supplies them. The outpost reported the focus with no window, so it was never treated as a terminal, which is decided by the console window's class, and Core ignored it (3f4dbb44); with the handle supplied, the window still had no name, so the outpost took it for layout and dropped it, and only "terminal" was spoken (`conhost_short_output`, 1b2e5420). Whether the fault is conhost's provider's or UIA's is not established.

### Not affected

- mockapp's window elements, whose root provider names its host (`UiaHostProviderFromHwnd`): UIA merges the host's title and handle into a read inside the provider too (1b2e5420).
- The client side's read of the same window, through the proxy.

### Workarounds that worked

- Verbatim's choice: the readers read every focus's ancestry by calls, through the client side, so its ancestors come through the window proxy; their remote programs read only a text's steps, never ancestry ([verbatim-live](../../books/dev/src/reference/crates/verbatim-live.md), "Remote programs"). A read of ancestry inside a remote operation, as `verbatim-uia-rops`' focus program makes, reads again through the window's proxy any ancestor that is a window's own element (runtime id `[42, handle]`) read without its handle, one `ElementFromHandleBuildCache`. Without it, such a read in `conhost_two_windows`'s second window reported the terminal with no ancestors, so the window went unannounced; a probe against a real console host showed the operation's window element nameless, with handle 0 and the disabled state, and the proxy's read of it named, with its handle, as the classic walk reads it.

### Workarounds that didn't work

None was tried.

### NVDA

NVDA reads the raw-view parent through the proxy (`nvda/source/NVDAObjects/UIA/__init__.py`, lines 2136 to 2141), so it is inferred not to meet it.

### Reproduction test

No test reproduces it yet: mockapp's provider cannot produce an in-provider window element without its host's properties, and a root with no host provider fails UIA's own search of the window (1b2e5420). The read again is tested by its choice of ancestor (`a_window_element_read_without_its_handle_is_named_by_its_runtime_id` in legacy:crates/verbatim-uia-rops/src/batch/focus.rs). The fact program in [`uia-facts/inside-a-remote-operation-conhosts-window-has-no-handle-or-title/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/inside-a-remote-operation-conhosts-window-has-no-handle-or-title/readme.md) shows the fault in a console host started directly: inside an operation the window element has handle 0 and no name, and the client side's read has both.

### Evidence

Commits 3f4dbb44 and 1b2e5420.

## What Verbatim relies on

The outpost reading again through the window's proxy any ancestor that is a window's own element read without its handle, one `ElementFromHandleBuildCache` (legacy:old/verbatim-outpost/src/outpost/read.rs). The kept CI test `a_window_element_read_without_its_handle_is_named_by_its_runtime_id` in that file tests the workaround against a stand-in element; this program shows the fault in the real console host, which no stand-in can.

## Method

- `parent`: on a desktop of the program's own, a client there starts a console host directly (`conhost.exe cmd.exe`), finds its text area (the window element's descendant of the document control type), and reads the text area's raw-view parent's native window handle and name inside a remote operation that navigates to the parent there, and through the client side's raw view walker. Judged: inside, the handle 0 and the name empty; through the walker, the console window's handle and a name (deterministic).

The console host is the target because the claim is about its windows.

## Recorded results

| Figure | Date | Machine | Source | Threshold |
|---|---|---|---|---|
| Inside the outpost's operation conhost's window element had no handle (3f4dbb44), then with the handle supplied no name (1b2e5420); a probe against a real console host showed the operation's window element nameless with handle 0 and the proxy's read named, with its handle | 2026-10-06 and 2026-10-11 | Build 26200 | Commits 3f4dbb44 and 1b2e5420; the probe was not kept | Deterministic |
| First uia-facts run: inside, no handle and no name; through the walker, the window's handle and title | 2026-11-06 | Build 26200.9711, `UIAutomationCore.dll` 7.2.26100.9549, AMD Ryzen 7 5700G | fdfb63ae | Pass |

## How to rerun

`uia-facts/build.ps1`, then `target\debug\inside-a-remote-operation-conhosts-window-has-no-handle-or-title.exe`. It starts a console host on a desktop of its own, so nothing reaches the user's screen. The test: `cargo test -p verbatim-outpost -- --exact outpost::read::tests::a_window_element_read_without_its_handle_is_named_by_its_runtime_id`.

## Evidence kept

None: the program's output is the evidence.
