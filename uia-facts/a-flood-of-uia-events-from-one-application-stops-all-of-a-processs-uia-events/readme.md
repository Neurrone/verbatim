# A flood of UIA events from one application stops all of a process's UIA events

## Fact

When one application raises UIA events at about 10,000 a second, name changes, or text changed events with event coalescing off, a client process registered for them delivers the first 83 to 110 and then no event to any of its handlers, the other applications' included, for at least 90 seconds, its work-item thread using one processor core throughout. Another process's handlers are not affected. Text changed events with coalescing on kept being delivered, 2,529 and 2,641 of 30,000. At 2,000 a second for 3 seconds every event is delivered, the flood's and another application's, the flood's last 2.3 to 2.9 s after it ends. Whether the worker's work grows with the square of its backlog is not known; that selective registration keeps a flood from the worker, while a flood of desktop-wide events such as notifications still fills it, is inferred (`books/dev/src/reference/uia-bugs.md`, the fault of that name; `books/dev/src/explanation/windows/uia.md`, "Events into the client", "Predicting outcomes" and "Not known").

## The fault

### Trigger

One application raises UIA events at about 10,000 a second, name changes with event coalescing on or off, or text changed events with coalescing off, while a client process holds registrations for them. Tested with mockapp's `flood` command and a client that registers for the flooding application's name and text changes and another application's name changes, on one client object, with handlers that only copy and queue (`q2`, `q2long`).

### Symptoms

After the first 83 to 110 events, delivered within about the first 110 ms, the process's UIA work-item thread delivers no further event to any of its handlers, the other application's included, and uses one processor core continuously: 90 seconds after a 3-second flood it had delivered none of the 349 name changes the other application raised meanwhile, and its processor time had grown by about 2 seconds every 2 seconds throughout (`q2long`, coalescing on; with coalescing off the 9 probes made before the run was cut short were not delivered either).

Below that rate the queue drains, at a cost to every other application's events in the process. At 1,000 name changes a second the other application's name changes in the same process were delayed 16 ms at the median (at most 43) with coalescing off and 41 ms (at most 100) with it on, against 1.8 and 3.8 ms for text changes at the same rate; at 2,000 to 5,000 a second, with coalescing on, every one of its events was delivered, and mockapp's flooding application's last event arrived 2.9 to 10.4 seconds after the flood ended (`q2`, `q2_thr`, the deliveries counted). At 2,000 a second the provider program's flood behaved the same; at 5,000 a second it stopped its client, which heard 272 to 279 of 15,000. At 100 a second nothing was delayed (1.2 to 1.4 ms).

A thread dump about 2 seconds after the flood, one with coalescing on and one with it off, caught the work-item thread in `WorkItemQueue::GetDuplicatedEventWorkItemCount`, `SavedEvent::GetWorkItemInfo`, `ProtobufHelper::GetEventArgs`, decoding a saved event's arguments (`q2long`). That this count decodes every queued event at each dequeue, so that the work grows with the square of the backlog, is inferred from the function names and the processor time, not shown.

### Not affected

- Another process's handlers: with the other application's registration in a second client process, its name changes arrived in 1.4 to 1.8 ms at the median at every rate, while the flooded process stopped (`q2`, layout two).
- Text changed events at about 10,000 a second with coalescing on did not stop the thread in the one run of each layout: 2,529 and 2,641 of 30,000 delivered (`q2`).

### Workarounds that worked

- Holding the flooding application's registrations in a process of their own, as above. Verbatim's choice: each application's event registrations are held by its own outpost (`books/dev/src/explanation/architecture.md`, D9), so a flood is inferred to stop only that application's outpost; the listener's desktop-wide registrations, focus, element selected, menu opened and notifications, are inferred to be exposed to a flood of those events from any application. Neither is measured.

### Workarounds that didn't work

- Event coalescing (`IUIAutomation6::CoalesceEvents`) on: name changes stopped the thread with it on as with it off (`q2`, `q2long`).

### NVDA

NVDA is one process holding UIA registrations for every application, so it is inferred to lose all its UIA events to such a flood; whether the reports below share this cause is not established, but they match its symptoms. [NVDA #11002](https://github.com/nvaccess/nvda/issues/11002) (2020): with UIA in the Windows console, printing in a loop made every UIA application inaccessible until NVDA was restarted; the reporter had also tried turning off coalescing and connection recovery. [NVDA #14888](https://github.com/nvaccess/nvda/pull/14888), merged on 2023-11-27, moved NVDA's UIA event handlers into C++, storing events for its main thread and merging duplicates, because a flood such as a console's text changes could make NVDA seem frozen or stop its UIA focus tracking. [NVDA #15850](https://github.com/nvaccess/nvda/issues/15850) (2023-11-28), "not fixed by #14888": large output in a console stopped all UIA in NVDA for one to five minutes. [NVDA #17602](https://github.com/nvaccess/nvda/issues/17602) (2025): busy web pages in Chrome, with NVDA's enhanced UIA event processing, broke focus tracking system-wide.

### Reproduction test

No test reproduces it: it takes 90 seconds. mockapp's `flood` command (cb90020e) raises the flood; `uia_flood_raises_each_name_change` in legacy:crates/mockapp/tests/events.rs tests only the command. The fact binary in [`uia-facts/a-flood-of-uia-events-from-one-application-stops-all-of-a-processs-uia-events/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-flood-of-uia-events-from-one-application-stops-all-of-a-processs-uia-events/readme.md) reproduces it.

### Evidence

[`uia-facts/a-flood-of-uia-events-from-one-application-stops-all-of-a-processs-uia-events/`](https://github.com/Neurrone/verbatim/blob/main/uia-facts/a-flood-of-uia-events-from-one-application-stops-all-of-a-processs-uia-events/readme.md): experiments `q2`, `q2_thr` and `q2long`, their outputs and logs, and the two thread dumps, with the binary that judges them.

## What Verbatim relies on

D9 as amended on 2026-11-02 (`books/dev/src/explanation/architecture.md`) and each outpost holding its own application's registrations. If the flood stopped, D9's reason would be wrong; if a flood began stopping other processes, the per-application isolation would fail.

## Method

Flooding windows are UIA windows of the provider program raising events on their UI thread at a set pace. B is a UIA window whose node 1 is renamed `P<k>` as a probe. Each client is a listening process of its own, its registrations on one client object, warmed with one event of each flood before it starts, as `q2` warmed its handlers. A client's sender names are read by its worker when it takes the event from its queue, so probes are counted, not told apart.

- `stops`: on a desktop of its own, where the notification flood's window can be shown, since a desktop-wide registration hears only shown windows' events. Three windows each flood 30,000 events at 10,000 a second for 3 s: name changes, text changes and notifications. Four clients: one registered for the name flood and B, one for the text flood and B, one for desktop-wide notifications and B, and one for B alone. B is renamed every 250 ms until 10 s after the flood. Judged: the name-flooded client hears nothing from the flood's end to 10 s after (a relation) and uses at least 0.8 of a core over those 10 s (a relation); `q2long` watched 90 s, and the program watches 10 s to keep its run short, which narrows the claim it checks to 10 s; the text-flooded client the same with coalescing off, and keeps hearing with it on; B's own client hears every probe. The flood events heard, for trends; the notification-flooded client, new.
- `rates`: one client registered for a window's name changes and B's, flooded at 2,000 a second for 3 s, as `q2_thr` flooded; B renamed every 100 ms until the flood has drained, every flood event heard or none for 2 s, or 15 s after the flood. Probes are counted, not named, since the worker reads a sender's name when it takes the event, so probes queued together carry the latest probe's name. Judged at 2,000 a second: every probe heard (a relation), only beside a client that heard every flood event, and inconclusive otherwise, since a stopped client leaves probes unheard for that reason. `rate-5000`, run only when named: the same at 5,000 a second, where the provider program's flood stops the client and mockapp's at that rate was delivered in full; it is printed for trends, its claim kept here and in the documents.
- `backlog`: bursts of 250, 500, 1,000 and 2,000 name changes raised back to back, each at a client of its own: the events it hears, until it has heard the whole burst or for up to 1.5 s, and its processor time until then. New.

## Client settings

With event coalescing on, as Verbatim's client has it, a client flooded with text changes keeps hearing events: `target\debug\a-flood-of-uia-events-from-one-application-stops-all-of-a-processs-uia-events.exe --coalescing --case stops`.

## Recorded results

| Figure | Date | Machine | Source | Threshold |
|---|---|---|---|---|
| `q2`: at about 10,000 a second, 83 to 110 of 30,000 delivered; the other process's probes 1.5 to 1.6 ms; text with coalescing on 2,529 and 2,641 of 30,000 | 2026-11-01 | Build 26200 | `recorded/q2_m_*.out` and `.log` | The relations; the counts for trends |
| `q2_thr`: with coalescing on, at 2,000, 3,000 and 5,000 a second every flood event delivered, the last 2.9, 5.2 and 10.4 s after; 28, 50 and 103 probes named by no delivery | 2026-11-01 | Build 26200 | `recorded/q2_thr_one_c1.out` and `.log` | Every probe heard, counted |
| `q2long`: 95 and 96 delivered; none of 349 probes in 90 s; processor time 3.2 s at the flood's end and 90.1 s 88.7 s later | 2026-11-01 | Build 26200 | `recorded/q2long_*.out` and `.log` | None heard for 90 s; at least 0.8 of a core |
| The work-item thread about 2 s after the flood in `WorkItemQueue::GetDuplicatedEventWorkItemCount`, `SavedEvent::GetWorkItemInfo`, `ProtobufHelper::GetEventArgs` | 2026-11-01 | Build 26200 | `recorded/stacks/` | The frames, by the guide below |
| First uia-facts run, `stops`, coalescing off: the name-flooded client heard 95 flood events, then nothing for 10 s, 10.0 s of processor time; the text-flooded client nothing; B's own client every probe; the notification-flooded client kept hearing events | 2026-11-06 | Build 26200.9711, `UIAutomationCore.dll` 7.2.26100.9549, AMD Ryzen 7 5700G | 132b6af4 | Pass; the notifications the answer |
| First uia-facts run, `stops`, coalescing on: the text-flooded client kept hearing events, the name-flooded client heard 98 and stopped | 2026-11-06 | As above | As above | Pass |
| First uia-facts run, `rates`: 2,000 a second for 1 s, every flood event heard and no probe lost, with coalescing off and on; 5,000 a second, 263 to 293 of 5,000 heard and 29 probes unheard, the client stopping, with coalescing off and on | 2026-11-06 | As above | As above | 2,000 for trends; 5,000 pass with coalescing on, the answer with it off |
| `rates` with 3 s floods, probes counted: at 2,000 a second every flood event and every probe heard, the last flood event 2.3 s after, with coalescing off and on; at 5,000 a second 272 to 279 of 15,000 heard, the client stopping | 2026-11-06 | As above | 93fed1a0 | 2,000 pass; 5,000 for trends |
| `q2_thr`'s probes counted rather than named: 304 deliveries for 304 probes | 2026-11-06 | Build 26200.9711 | `recorded/q2_thr_one_c1.log` | Every probe delivered |
| First uia-facts run, `backlog`: every burst heard in 1.5 s, 250 to 2,000 events | 2026-11-06 | As above | As above | The answer |
| uia-facts run of the cut program: `stops` the name-flooded client heard 93 to 98 flood events, then nothing for 10 s, 9.9 to 10.0 s of processor time; the text-flooded client nothing with coalescing off, and kept hearing with it on; B's own client every probe; the notification-flooded client kept hearing; `rates` at 2,000 a second every flood event and probe heard; `backlog` every burst heard; named, `rate-5000` 276 of 15,000 heard and 49 probes unheard | 2026-11-06 | Build 26200.9711, `UIAutomationCore.dll` 7.2.26100.9549, AMD Ryzen 7 5700G | 3bda30b6 | Pass; the rest the answers or for trends |
| `stops` flooding 10,000 events for 1 s: the text-flooded client, coalescing off, kept hearing after the flood's end in 3 of 13 runs, so the case floods 30,000 as `q2` did | 2026-11-06 | As above | ff23f81a | Not used |
| `backlog` on 26H2: the bursts of 250, 500 and 1,000 heard in full; of the burst of 2,000, 869 to 899 heard in 1.5 s in 6 runs, and 704 to 796 in 3 runs of the program at 3bda30b6, about 1 s of processor time each; the two runs on 25H2 heard it in full. Whether the Windows version or variation between runs explains the difference is not known | 2026-11-06 | Build 26300.9711, `UIAutomationCore.dll` 7.2.26100.9549, AMD Ryzen 7 5700G | 266fa88b and 3bda30b6 | The answer: a burst of 2,000 is not always heard within 1.5 s |

## How to rerun

`uia-facts/build.ps1`, then `target\debug\a-flood-of-uia-events-from-one-application-stops-all-of-a-processs-uia-events.exe`, or one case with `--case`. No desktop or application; `stops` keeps four processor cores busy, each stopped client spinning one until the run ends.

## Debugger guide

The work-item thread's dumps (`q2long`'s `stacks/`):

1. Run `--case stops --pause`. It prints each client's process id and waits for Enter.
2. Press Enter; about 2 s after the flood ends, take the name-flooded client's stacks with a non-invasive attach: `cdb -pv -p <name changes> -y srv*C:\symbols*https://msdl.microsoft.com/download/symbols -c "~*k 30; qd"` (the Windows SDK's `cdb.exe` or the WinDbg app's `cdbX64.exe`).
3. Expect the thread started at `WorkItemQueue::StaticThreadProc` in `WorkItemQueue::ThreadProc`, `WorkItemQueue::GetDuplicatedEventWorkItemCount`, `SavedEvent::GetWorkItemInfo` and `ProtobufHelper::GetEventArgs`, with `ProtobufHelper::GetObj`, or `GetAutomationId` and `GetWstring`, below.

## Evidence kept

- `recorded/q2_m_*.out` and `.log`, `recorded/q2_thr_one_c1.out` and `.log`, `recorded/q2long_*.out` and `.log`: the raw outputs and logs. Cited: the counts delivered, the probes' delays and losses, and the processor time.
- `recorded/stacks/`: the two thread dumps. Cited: the work-item thread's frames.
