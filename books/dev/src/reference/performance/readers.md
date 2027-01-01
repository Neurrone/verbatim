# Performance: the readers

What the readers' work costs: an event a reader's callback hears, and the remote programs an outpost runs. What counts as a call is in [Performance](../performance.md).

## An event a reader's callback hears

A reader's callback (`verbatim-reader-live`) makes no call into an application: its sender's properties come from the event's cache, and a follow's window is the one its registration was given ([verbatim-reader-live's callbacks](https://github.com/Neurrone/verbatim/blob/main/crates/verbatim-reader-live/src/reader/events.rs)). Each event of a followed element still makes these local calls, to Windows in this process or the kernel:

- Its API, `CallbackCalls`: the thread's join of the apartment, with no client and no lock.
- The follow's window's acceptance facts (`verbatim_window_facts::acceptance`): seven window reads (`WinPlatform::window`: `IsWindow`, the class, the owner thread and process with its top-level window and root owner, `IsWindowVisible`, a topmost read and a hidden-frame read) of the window, its parent, its top-level window and its root owner; three `GetAncestor` calls and the desktop window; and what is in front (`GetForegroundWindow`, `GetAncestor` and `GetGUIThreadInfo`).
- The sender's own window's hang check (`verbatim_window_facts::answers::hang_state`: the ghost lookup and `IsHungAppWindow`).
- Its process's read (`verbatim_process::run::read_process`: `OpenProcess`, `GetExitCodeProcess`, `GetProcessTimes`, `QueryFullProcessImageNameW` and `CloseHandle`).
- A window read of the nearest window for each nearest-window property its kind caches.

Measured on this machine on 2026-12-07 in a release build by `measure_a_followed_events_local_calls` (`crates/verbatim-reader-live/src/reader/platform/tests.rs`, ignored, its comment giving the command), on Notepad's document window and process, each part the mean of 20,000 runs after 1,000 to warm up, over three runs: the acceptance facts 17.3 to 18.9 µs, the hang check 0.85 to 1.9 µs and the process read 29.2 to 30.2 µs, about 48 to 51 µs an event on the callback's thread. Making the API took 30 ns (2026-12-16, one run).

## A notification before a focus

The check of a UI Automation notification runs ahead of a focus raised after it, and delays it by a few milliseconds at most. As Windows Terminal opens its command palette it answers no call for about 60 to 120 ms, with or without notifications, and the first call made then waits, whichever event it is for. In ten openings a side right after a listing of 5,000 lines (2026-12-25), speech followed the end of that wait by a median of 16 ms without notifications and 19 ms with them, and followed the focus's event by 92 to 132 ms without and 96 to 140 ms with. In File Explorer, none of the desktop-wide events delayed a focus past 20 ms.

The rules refuse a terminal's own notifications in the event's check, which makes no call for one: 14 µs at the median and 44 at most, over 316 of them in a release build (2026-12-29). In 20 openings of the palette, ten right after a listing of 5,000 lines and ten with its key sent straight after the one that began the listing, none of them stood ahead of the palette's focus. It waited behind the palette's own notification and selection, whose checks do call Windows Terminal. Nothing in the tree pins these figures.

## A flood of WinEvents before a focus

How long after a focus is raised its speech reaches the sound output, where the focus comes in the middle of 10,000 value changes. Release builds, 2026-12-29, 10 runs a case unless said, each a median with its least and most. With no flood it is 6.2 ms (5.0 to 26.8).

Events that a rule refuses, at full speed, by where they are refused:

- Dropped in the hook's callback by a check written in code, as before the rules: 32.6 ms (8.2 to 46.6).
- Judged by the rules on the hook's thread, as today: 33.6 ms (25.6 to 42.1).
- Judged at the listener's root, handed there in batches of up to 64: 41.7 ms (34.1 to 47.7).

Events that no rule refuses, each told to Core:

- At 7,300 a second, the busiest moment of any recording: 7.4 ms (7.0 to 8.6).
- At 33,000 a second, over five runs: 10.4 ms (8.1 to 14.7).
- At full speed: 52.6 ms (20.7 to 82.0) where each is of another child, and 67.2 ms (14.3 to 80.2) where all are of one control.

Nearly all of the delay at full speed is spent before the hook's thread hears the focus. Handing one event from that thread to the root costs it about 5 µs, which a refused event does not pay. Core was not behind: in the run checked, an event reached it at most 1.7 ms after the hook heard it.

The runs spread widely. Three cases that ran the same code had medians of 27.7, 34.0 and 40.8 ms, so 10 runs do not show a difference under about 10 ms: the first two ways of refusing are not told apart, and the third is likely slower but not shown to be. The three were compared in one trial build, whose hook thread waits for its messages differently from the shipped one.

A reload in the middle of a flood, in a debug build (2026-12-29, five runs): "Reloaded" is given to the synthesizer within 55 ms of the command. At 7,300 refused events a second the hook's thread takes the new refusals within 1 ms of the listener taking the new rules (three runs). A flood that keeps that thread's queue full, there 10,000 to 12,000 a second, holds them until it ends: 4 and 18 seconds in the two such runs. Until then the old refusals judge, and each event names them. Nothing in the tree pins the figures of this section.

### A flood that goes on

How long after a key Verbatim asks for the speech of the control the key moved the focus to, while the scripted provider `mockapp`, in the background, raises events for 3 to 4 seconds. Release builds, 2026-12-31, on 26H2, 20 keys a case, median and worst; nothing in the tree pins them.

By MSAA, value changes, with Tab in a Win32 dialog:

- No flood: 7.3 ms, 13.3 at worst.
- 1,000 a second: 7.0 ms, 19.2 at worst. 3,000: 7.4 and 9.0. 7,000: 10.6 and 13.0, with the listener at 32 to 39 per cent of a processor and Core at 24 to 26.
- As fast as `mockapp` raises them, 9,000 to 12,000 a second: no focus is said while the flood lasts, whether or not a rule refuses the events. The hook's thread, though not busy, hears only 5,000 to 6,000 a second while they are raised, so each waits longer than the last, up to 1.6 s in the run looked at. Windows then drops events: 9,537 value changes waited at once, against its limit of 10,000 messages for a thread, and 2,199 of 33,029 were never heard. The last focus was among those lost, and it stayed unsaid after the flood until the focus moved again.

By UI Automation, notifications, with Tab in a WPF window:

- No flood: 15.7 ms, 34.1 at worst.
- 100 a second: 16.1 ms, 35.6 at worst. 1,000: 25.1 and 33.5, or 17.2 and 30.8 where a rule refuses them. 3,000: 26.4 and 44.9, or 20.2 and 38.8 refused.
- At 1,000 a second the listener takes 68 per cent of a processor, and 26 to 34 where a rule refuses them, most of which is UI Automation's delivery.
- As fast as `mockapp` raises them, about 22,000 a second: no focus that UI Automation tells is said while the flood lasts, refused or not. One that MSAA tells is said as fast as with no flood.

No program measured comes near these rates. VLC 3 raises at most 16 events a second as it plays a file with its window in front, and Acrobat Reader at most 28 as it opens a document of 200 pages, all by MSAA; Acrobat Reader's prompt at its start covered the page a few seconds after it was drawn, so reading on in the document was not measured (`verbatim-event-record`, 2026-12-31).

## Event caches

UI Automation fills an event registration's cache request inside the application for every event, so each request holds only what is read from it, by property id, and a read of any other id is refused (`crates/verbatim-uia/src/by_id.rs`). A reader registers its subscriptions on an element as one event handler group, in one `AddEventHandlerGroup` call, as NVDA does (`Registrar` in `crates/deterministic/verbatim-reader-rules/src/registration.rs`).

## Remote programs and the instruction limit

UI Automation stops a remote program that executes too many instructions, with `InstructionLimitExceeded`; the limit is not published, and Verbatim keeps every program under 10,000 instructions (`LIMIT` in `crates/deterministic/verbatim-reader-rules/src/programs/table.rs`). Every program is one call into the application.

- The emitter table declares each kind of step's worst case in instructions executed; `crates/verbatim-reader-live/src/program/tests.rs` holds each row to what its costliest shapes build, and a program of the most units a row allows to the limit.
- The contract suite (`crates/verbatim-api-matrix/src/contract/`) runs each kind of program against the real UI Automation core and mockapp's provider and fails when it executes more instructions than its steps declare; `cargo xtask ci` fails for a row with no case.
- `verbatim_uia_rops::counting` counts a program's instructions by running its counting form, which executes twice as many, so only programs under half the limit can be counted.

## MSAA calls and their cancellation

Every worker enables cancellation of its COM calls, so that a call stuck in an application can be cancelled ([containment](../../explanation/design/containment.md), "A reader's clean shutdown"). That adds about a fifth to each MSAA call through a proxy into an application, measured in a release build by `enabling_cancellation_costs_each_call_little` (`crates/verbatim-api-matrix/src/msaa/facts.rs`, ignored, its comment giving the command and the figures). On UI Automation reads it cost nothing measurable.

## IAccessible2's basic reads

The role, states, attributes, group position and unique id read of a focus and its ancestors that have IAccessible2 add 13 calls to a focus at the median: 1.9 ms in Firefox, over 24 focuses, and 1.4 ms in Chrome, over 19 (2026-12-25, a debug build). An object without IAccessible2 is asked nothing more.
