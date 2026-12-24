# Performance: the readers

What the readers' work costs: an event a reader's callback hears, and the remote programs an outpost runs. What counts as a call is in [Performance](../performance.md).

## An event a reader's callback hears

A reader's callback (`verbatim-live`) makes no call into an application: its sender's properties come from the event's cache, and a follow's window is the one its registration was given ([verbatim-live's callbacks](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-live/src/reader/events.rs)). Each event of a followed element still makes these local calls, to Windows in this process or the kernel:

- Its API, `CallbackCalls`: the thread's join of the apartment, with no client and no lock.
- The follow's window's acceptance facts (`verbatim_reader_rules_rewrite::event::acceptance`): seven window reads (`WinPlatform::window`: `IsWindow`, the class, the owner thread and process with its top-level window and root owner, `IsWindowVisible`, a topmost read and a hidden-frame read) of the window, its parent, its top-level window and its root owner; three `GetAncestor` calls and the desktop window; and what is in front (`Front::read`: `GetForegroundWindow`, `GetAncestor` and `GetGUIThreadInfo`).
- The sender's own window's hang check (`verbatim_win32::window::hang_state`: the ghost lookup and `IsHungAppWindow`).
- Its process's read (`verbatim_process::run::read_process`: `OpenProcess`, `GetExitCodeProcess`, `GetProcessTimes`, `QueryFullProcessImageNameW` and `CloseHandle`).
- A window read of the nearest window for each nearest-window property its kind caches.

Measured on this machine on 2026-12-07 in a release build by `measure_a_followed_events_local_calls` (`crates/verbatim-live/src/reader/platform/tests.rs`, ignored, its comment giving the command), on Notepad's document window and process, each part the mean of 20,000 runs after 1,000 to warm up, over three runs: the acceptance facts 17.3 to 18.9 µs, the hang check 0.85 to 1.9 µs and the process read 29.2 to 30.2 µs, about 48 to 51 µs an event on the callback's thread. Making the API took 30 ns (2026-12-16, one run).

## Event caches

UI Automation fills an event registration's cache request inside the application for every event, so each request holds only what is read from it, by property id, and a read of any other id is refused (`crates/verbatim-uia/src/by_id.rs`). Every `verbatim_uia::Registration` registers its subscriptions as one event handler group, one `AddEventHandlerGroup` per element of its scope, as NVDA does.

## Remote programs and the instruction limit

UI Automation stops a remote program that executes too many instructions, with `InstructionLimitExceeded`; the limit is not published, and Verbatim keeps every program under 10,000 instructions (`LIMIT` in `crates/verbatim-reader-rules-rewrite/src/programs/table.rs`). Every program is one call into the application.

- The emitter table declares each kind of step's worst case in instructions executed; `crates/verbatim-live/src/program/tests.rs` holds each row to what its costliest shapes build, and a program of the most units a row allows to the limit.
- The contract suite (`crates/verbatim-api-matrix/src/contract/`) runs each kind of program against the real UI Automation core and mockapp's provider and fails when it executes more instructions than its steps declare; `cargo xtask ci` fails for a row with no case.
- `verbatim_uia_rops::counting` counts a program's instructions by running its counting form, which executes twice as many, so only programs under half the limit can be counted.

## MSAA calls and their cancellation

Every worker enables cancellation of its COM calls, so that a call stuck in an application can be cancelled ([containment's design](https://github.com/Neurrone/verbatim/blob/main/docs/design/containment.md), section 5.2). That adds about a fifth to each MSAA call through a proxy into an application, measured in a release build by `enabling_cancellation_costs_each_call_little` (`crates/verbatim-api-matrix/src/msaa/facts.rs`, ignored, its comment giving the command and the figures), which bounds it at half again. On UI Automation reads it costs nothing measurable (`enabling_cancellation_costs_each_ui_automation_read_little`, beside it).
