# Performance: the readers

What the readers' work costs: an event a reader's callback hears, and the remote programs an outpost runs. What counts as a call is in [Performance](../performance.md).

## An event a reader's callback hears

A reader's callback (`verbatim-live`) makes no call into an application: its sender's properties come from the event's cache, and a follow's window is the one its registration was given ([verbatim-live's callbacks](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-live/src/reader/events.rs)). Each event of a followed element still makes these local calls, to Windows in this process or the kernel:

- Its API, `CallbackCalls`: the thread's join of the apartment, with no client and no lock.
- The follow's window's acceptance facts (`verbatim_reader_rules::event::acceptance`): seven window reads (`WinPlatform::window`: `IsWindow`, the class, the owner thread and process with its top-level window and root owner, `IsWindowVisible`, a topmost read and a hidden-frame read) of the window, its parent, its top-level window and its root owner; three `GetAncestor` calls and the desktop window; and what is in front (`Front::read`: `GetForegroundWindow`, `GetAncestor` and `GetGUIThreadInfo`).
- The sender's own window's hang check (`verbatim_win32::window::hang_state`: the ghost lookup and `IsHungAppWindow`).
- Its process's read (`verbatim_process::run::read_process`: `OpenProcess`, `GetExitCodeProcess`, `GetProcessTimes`, `QueryFullProcessImageNameW` and `CloseHandle`).
- A window read of the nearest window for each nearest-window property its kind caches.

Measured on this machine on 2026-12-07 in a release build by `measure_a_followed_events_local_calls` (`crates/verbatim-live/src/reader/platform/tests.rs`, ignored, its comment giving the command), on Notepad's document window and process, each part the mean of 20,000 runs after 1,000 to warm up, over three runs: the acceptance facts 17.3 to 18.9 µs, the hang check 0.85 to 1.9 µs and the process read 29.2 to 30.2 µs, about 48 to 51 µs an event on the callback's thread. Making the API took 30 ns (2026-12-16, one run).

## A notification before a focus

The check of a UI Automation notification runs ahead of a focus raised after it, and delays it by a few milliseconds at most. As Windows Terminal opens its command palette it answers no call for about 60 to 120 ms, with or without notifications, and the first call made then waits, whichever event it is for. In ten openings a side right after a listing of 5,000 lines (2026-12-25), speech followed the end of that wait by a median of 16 ms without notifications and 19 ms with them, and followed the focus's event by 92 to 132 ms without and 96 to 140 ms with. In File Explorer, none of the desktop-wide events delayed a focus past 20 ms.

The rules refuse a terminal's own notifications in the event's check, which makes no call for one: 14 µs at the median and 44 at most, over 316 of them in a release build (2026-12-29). In 20 openings of the palette, ten right after a listing of 5,000 lines and ten with its key sent straight after the one that began the listing, none of them stood ahead of the palette's focus. It waited behind the palette's own notification and selection, whose checks do call Windows Terminal. Nothing in the tree pins these figures.

## Event caches

UI Automation fills an event registration's cache request inside the application for every event, so each request holds only what is read from it, by property id, and a read of any other id is refused (`crates/verbatim-uia/src/by_id.rs`). A reader registers its subscriptions on an element as one event handler group, in one `AddEventHandlerGroup` call, as NVDA does (`Registrar` in `crates/verbatim-reader-rules/src/registration.rs`).

## Remote programs and the instruction limit

UI Automation stops a remote program that executes too many instructions, with `InstructionLimitExceeded`; the limit is not published, and Verbatim keeps every program under 10,000 instructions (`LIMIT` in `crates/verbatim-reader-rules/src/programs/table.rs`). Every program is one call into the application.

- The emitter table declares each kind of step's worst case in instructions executed; `crates/verbatim-live/src/program/tests.rs` holds each row to what its costliest shapes build, and a program of the most units a row allows to the limit.
- The contract suite (`crates/verbatim-api-matrix/src/contract/`) runs each kind of program against the real UI Automation core and mockapp's provider and fails when it executes more instructions than its steps declare; `cargo xtask ci` fails for a row with no case.
- `verbatim_uia_rops::counting` counts a program's instructions by running its counting form, which executes twice as many, so only programs under half the limit can be counted.

## MSAA calls and their cancellation

Every worker enables cancellation of its COM calls, so that a call stuck in an application can be cancelled ([containment](../../explanation/design/containment.md), "A reader's clean shutdown"). That adds about a fifth to each MSAA call through a proxy into an application, measured in a release build by `enabling_cancellation_costs_each_call_little` (`crates/verbatim-api-matrix/src/msaa/facts.rs`, ignored, its comment giving the command and the figures). On UI Automation reads it cost nothing measurable.

## IAccessible2's basic reads

The role, states, attributes, group position and unique id read of a focus and its ancestors that have IAccessible2 add 13 calls to a focus at the median: 1.9 ms in Firefox, over 24 focuses, and 1.4 ms in Chrome, over 19 (2026-12-25, a debug build). An object without IAccessible2 is asked nothing more.
