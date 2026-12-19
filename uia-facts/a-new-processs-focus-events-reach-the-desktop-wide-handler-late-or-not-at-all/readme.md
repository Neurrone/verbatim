# A new process's focus events reach the desktop-wide handler late or not at all

No program reproduces this fault; this readme is its record, and its evidence is named below.

## The fault

### Trigger

A newly started application, a File Explorer folder window in its own process or the Settings app, moves its focus while a desktop-wide `AddFocusChangedEventHandler` is registered in another process, Verbatim's listener.

### Symptoms

The listener's `WinEvent` hook sees the focus move, and UI Automation delivers the matching focus events late, or none of them: none of a new folder window's items, or none of its first 50 to 130, in some `measure_repeat_explorer` runs (`legacy:books/dev/src/explanation/design/listener-without-connections.md`, decision 2, risk 2); in `settings_system_page`, the `CoreWindow`'s focus `WinEvent`s (object ids -4 and 205) with no UIA focus in 14.5 seconds, where it usually follows within 1 to 35 ms. Delivered late, the events can arrive in a burst after their elements are gone, and every call on them fails with `UIA_E_ELEMENTNOTAVAILABLE` (risk 13). The cause is not known in general. In one case it is shown: in an `explorer_folder_window` run on 2026-11-07, a cold `explorer.exe` start brought its frame in front 2.7 seconds after the window opened, and UI Automation's own focus tracking for the frame's focus `WinEvent` held every UI Automation event delivered to the listener, from any process, for about 4.7 seconds ("A hung window named in a system focus event holds a process's UIA events"); the folder's focus arrived late by that hold.

### Not affected

Not established. In steady state a UIA focus follows its `WinEvent` in the same millisecond at the median in File Explorer, but a running process was affected too: the first folder window of `measure_focus_explorer` had its UIA focus about a second after its `WinEvent` focus each time it took the focus back after a new window closed.

### Workarounds that worked

None is kept: Verbatim speaks a focus UI Automation delivers late when it comes, and loses one it never delivers, as NVDA does. No recovery waits for the missing focus or reads it in its place.

### Workarounds that didn't work

An early connection to the new window from another process (decision 2's `watchnew` runs) did not prevent the burst; an outpost's connection at its first sight of the window lowered its rate without removing it.

### NVDA

By its source, NVDA loses these focuses: it drops a `WinEvent` focus in a native UIA window and a UIA focus whose element has no window (NVDA's `IAccessibleHandler/__init__.py` 577 and `UIAHandler/__init__.py` 887 and 1535 to 1537). Not captured.

### Reproduction test

None: the fault does not reproduce reliably, and no mockapp simulation is built for such a fault. No recovery is kept: a focus UI Automation delivers late is spoken when it comes, and one it never delivers is lost, as in NVDA. The fact program that counts late and missing focus over 11 starts of the provider program, a tree it controls, on the unlocked desktop, and met none, is in git at commit e29c8f3a ([uia-facts/a-new-processs-focus-events-reach-the-desktop-wide-handler-late-or-not-at-all/](https://github.com/Neurrone/verbatim/blob/e29c8f3a/uia-facts/a-new-processs-focus-events-reach-the-desktop-wide-handler-late-or-not-at-all/readme.md)).

### Evidence

None is kept in the repository; the fault was met in the end-to-end scenarios `measure_repeat_explorer`, `measure_focus_explorer` and `settings_system_page` (`legacy:books/dev/src/explanation/design/listener-without-connections.md`, decision 2, risks 2 and 13).
