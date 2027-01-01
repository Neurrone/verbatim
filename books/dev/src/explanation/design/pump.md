# Core's pump, drain and waits

Core runs NVDA's event pump whole: MSAA events wait unsorted, as in NVDA's limiter, until a pump drains them into the event queue, judging each on the way with the calls NVDA makes there. Any job may drain inside its own turn, sleep, or ask for work after a delay, so each of NVDA's loops on its main thread is written as NVDA writes it. The caret key's wait is one of those loops. The mechanism's details are in [verbatim-jobs](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-jobs/src/lib.rs), which decides what runs next, and [Core's queue](https://github.com/Neurrone/verbatim/blob/main/crates/deterministic/verbatim-core/src/machinery/jobs/queue.rs), what it runs; the decisions are in [ADR 0007](../../reference/adr/0007-the-rewrite.md), "How a feature's control flow is written", and the caret wait's in [ADR 0003](../../reference/adr/0003-readers-tell-core-asks.md).

NVDA's citations here are to the pinned source under `nvda/source/`.

## Why a pump

NVDA keeps MSAA events in buffers apart from its event queue and decides at a pump, over the whole batch and with calls into applications, which become events. A focus that fails its test falls back to the next older one. Judging each event as it arrived, with a rule per feature, missed the batch's edges: a foreground and a focus in one batch, a menu's end with no valid focus, a show cancelling a hide. Core calls applications only from the running job, so the batch is judged in a job, the pump job, at the front of the queue.

## The pump

- An MSAA tell joins the unsorted events (`Unsorted` in `machinery/commands_and_events/pump.rs`), inside NVDA's limiter, `OrderedWinEventLimiter`: newest of each key kept, a show and a hide of one key cancelling, the newest menu event in one slot, at most four focus events and ten others per thread at the flush (`machinery/commands_and_events/msaa_events/ordered_win_event_limiter.rs`).
- A focus, a key or a key's speech cut asks for a pump at once; anything else within 10 ms (`PUMP_MAX_DELAY`), counted from the request when Core is idle and from the round's end when it is busy, as NVDA's `requestPump` and `CorePump.Notify` (`core.py` 990 to 1048).
- A round, the entries one pump runs, starts only at a pump. While the pump job is the front the round is `Round::Pumping`; it closes at the pump job's end, holding what the drain queued and what joined meanwhile. Entries that join while nothing runs are claimed for the coming round, so none is replaced before it.
- The whole pump is delayed, not only the drain: with Core idle, a UI Automation name change at 0 ms, an MSAA show at 5 ms and a UI Automation focus at 12 ms run in that order, as in NVDA.

## The drain

`cx.drain(Drain::Only)` and `cx.drain(Drain::Flush(may))` are NVDA's `processPendingEvents(False)` and `(True)`. `Flush` then runs what waits in the queue, and needs a `MayFlush`, which only a command's job holds, so the focus job and the pump job cannot. The drain, as NVDA's `pumpAll` (`IAccessibleHandler/__init__.py` 1019 to 1103):

1. Defers, NVDA's issue 3831: a foreground whose window is not yet in front is left unsorted for up to two pumps, counted once for every caller.
2. Flushes the limiter.
3. Judges each event's acceptance from window facts Core's shell reads then (`Shell::Acceptance`, user32 reads of window handles that send no application a message), read again after each run of calls, as NVDA reads them event by event.
4. Gathers focus and foreground events into runs, and tries each run newest first with NVDA's calls, falling back to the next older on false. A repeat of the last queued focus is valid, ends the run and queues nothing.
5. Handles a desktop switch in its place: its entry joins at the front of the queue, ahead of every waiting entry, as NVDA handles it inside the drain.
6. Sends an MSAA caret event to the last queued focus, or refuses it when that focus is a UI Automation Word document (`CaretTarget` in `machinery/focus/last_queued_focus.rs`). The IAccessible2 exclusion waits until a reader reads IAccessible2.
7. After the loop, the menu start, or, when a menu or switch end found no valid focus, NVDA's fake focus: a read of the object with the focus 50 ms later, its ticket kept in the committed focus.

The drain's sequences come from captures: [a list view raising its focus then its item's](https://github.com/Neurrone/verbatim/blob/main/experiments/a-list-view-raises-its-focus-then-its-items/readme.md), one batch tried newest first; [the Start menu opening](https://github.com/Neurrone/verbatim/blob/main/experiments/the-start-menu-opens-with-its-search-box-focused/readme.md), the taskbar's focus that drains and stays silent; and [a caret key in a classic control](https://github.com/Neurrone/verbatim/blob/main/experiments/a-caret-key-in-a-classic-control-raises-no-repeated-focus/readme.md), which raises no repeated focus during the key.

A drain carries its own chain of requests from its start, as NVDA's watchdog is told the core is alive at each drain. Every tell that enters the unsorted events ends in one logged decision (`Decision` in `machinery/reducer/decisions.rs`): refused, replaced, capped, skipped, a repeat, dropped with its window or its listener generation, or chosen. The log alone tells these fates; the control plane's event stream tells only of entries that run.

## Waits and delayed work

- `cx.sleep(d)` is NVDA's `time.sleep` on its main thread: the job stays the front and nothing else of the queue runs, while the reducer keeps taking inputs. It waits on a high-resolution waitable timer of its own, as Python's `time.sleep` does on Windows 10 and later, so a 10 ms sleep is about 10 ms; Core's other timers keep the completion port's millisecond timeout.
- `cx.now()` is the time stamped on the input whose step resumed the job, so a replay gives each pass the elapsed time the live run had.
- `cx.queue_after(delay, job)` is NVDA's `core.callLater`: the job joins the back of the queue after the delay. `cx.run_ahead_after(delay, job)` is `wx.CallLater`: the job runs once no job runs, ahead of what waits, or inside the next drain.

## The caret wait

A caret key's job, once the key is sent, runs `_hasCaretMoved` (`editableText.py` 70 to 162) in `machinery/commands_and_events/caret.rs`. Each pass:

1. A waiting command ends the wait, and the key says nothing.
2. Drain, without running the queue.
3. A desktop switch drained ends the wait with no unit said, by Dickson's ruling; a waiting focus ends it as "moved, no position", and the feature reads the caret and says the unit there unless a command waits, as NVDA's `_caretScriptPostMovedHelper`.
4. Within 60 ms of the key, in a control whose caret events are trusted, a waiting caret or text-change event of any object ends it, the caret then read.
5. Ask the outpost for one read: the caret compared with the starting read, which the outpost holds, the selection's far end, and the caret's line.
6. A move ends it with this read.
7. At or past the bound, NVDA's `caretMoveTimeoutMs` of 100 ms, it ends with this read. NVDA's multipliers of the bound, 3 in Windows Terminal, wait for the terminals phase.
8. From the fourth pass, sleep 10 ms.

A pass the application cannot answer finds nothing, and the loop goes on to its bound. A pass refused as hung or past its due ends the wait silently, as does the outpost's end, since the starting read dies with it. A command that joins while a pass's ask is out cancels the ask at once, and the key is silent, where NVDA waits on the call; the words are the same.

Each pass costs a round trip to the outpost, which NVDA does not pay: 12 or 13 passes for a key that moves nothing in Notepad. Dickson's bound is about 1 to 2 ms a round trip; if it is exceeded the sleep between later passes is tuned, not the port dropped.

## Limits

- Which pump or pass an event falls into is decided by when it reaches Core through the listener's pipe, not when NVDA's thread would take its message.
- A hung application: NVDA's watchdog cancels every call after 0.5 s or 10 s; Core ends one chain's requests at its due, and a left window's at half a second ([ADR 0003](../../reference/adr/0003-readers-tell-core-asks.md), "A frozen window").
- Not ported yet, each with its phase: the Java bridge's queue, the mouse's move, braille's update and the rest of NVDA's cycle after the queue; Excel's cell-edit redirect, which needs the last UI Automation focus as a Core fact; and acceptance's UI Automation rule 13.
- UI Automation's own rate limiter is stood for by replacing entries past an open round, not ported. Which place the newer takes is `Kind::stands` (`machinery/commands_and_events/job_kinds.rs`).
- The differences from NVDA's speech are in the parity entries for [focus events](https://github.com/Neurrone/verbatim/blob/main/docs/parity/focus-events.md) and [text](https://github.com/Neurrone/verbatim/blob/main/docs/parity/text.md).

## The measurements

Release build, NVDA not running, at most 20 runs of a scenario at the `detailed` recording level, minimum, P50, P95, P99 and maximum in milliseconds.

### Notepad

Measured with an uncommitted scenario, `measure_caret_keys_notepad`, on 2026-12-19, so nothing in the tree pins these figures: 39 presses a run of Left, Right, Up, Down, Home, End, Control+Home, Control+End, Delete and Backspace, each also where it moves nothing; 11 runs counted, 429 caret presses. Delete and Backspace have no caret job yet, so Core sends them at once and they say nothing; the figures are of the other keys. A pass makes one call into Notepad, its remote program.

The pipe's round trip, from Core's `send` of a request to the step that takes its answer, the outpost worker's job within it, and the rest, the transport:

| Request | Part | Min | P50 | P95 | P99 | Max |
|---|---|---|---|---|---|---|
| A key's first pass (319) | Round trip | 0.8 | 1.6 | 3.9 | 4.5 | 4.9 |
| | The worker's job | 0.6 | 1.3 | 3.5 | 4.2 | 4.7 |
| | Transport | 0.1 | 0.3 | 0.5 | 1.0 | 2.6 |
| A later pass (1,306) | Round trip | 0.7 | 1.0 | 1.6 | 2.1 | 6.3 |
| | The worker's job | 0.5 | 0.8 | 1.2 | 1.5 | 5.2 |
| | Transport | 0.1 | 0.2 | 0.4 | 0.6 | 2.5 |
| A starting read, or the caret read after a caret event (341) | Round trip | 0.6 | 1.6 | 3.5 | 10.4 | 18.9 |
| | The worker's job | 0.5 | 0.9 | 1.8 | 8.9 | 17.4 |
| | Transport | 0.1 | 0.4 | 2.5 | 2.7 | 2.9 |

A later pass is inside the bound to its 99th percentile. A key's first pass passes it from its 95th percentile, an overrun Dickson accepted on 2026-12-19: the first pass is sent as Notepad handles the key, and its one call waits for it.

- A key that moves the caret is found at its first pass, 3.5 to 9.1 ms after its press. A key that moves nothing makes 12 or 13 passes and is answered at the bound, P50 108.6 to 112.2 ms, at most 129.0. Up Arrow on the first line is the exception: Notepad raises a caret event, which the event test finds, 4.2 to 9.1 ms.
- Key to first sound, 319 keys: 6.3, 30.9, 138.1, 139.9, 152.5. The P95 and above come from the third of the keys that move nothing.
- Core's lateness on its 10 ms caret sleeps, 884 sleeps: 0.0, 0.1, 0.4, 1.1, 8.9.

### The Windows Forms text box

2026-12-19, 5 runs of each size, all counted, each key's step waiting until the caret is where the key puts it: lines of 78 characters, the caret at the end; Control+End, six rounds of Down Arrow that moves nothing, Up Arrow and Down Arrow, then Up Arrow held for 20 presses and Down Arrow held for 20 twice. Two sizes: 31,998 UTF-16 units, under a classic edit control's default limit of 32,767 characters, and 999,998 units. A pass and a starting read each read the caret's line by itself (`EM_GETLINE`), 9 sends and no whole text ([classic edit text](classic-edit.md)). The text box raises the system caret's event at every key, so almost every key is answered at its first pass: of 395 keys, 6 at 32,000 units took a second or third pass, all held but one, and 9 at 1,000,000, all held.

| Request | Size | Part | Min | P50 | P95 | P99 | Max |
|---|---|---|---|---|---|---|---|
| A starting read | 32,000 | Round trip (530) | 0.2 | 0.8 | 1.2 | 2.8 | 4.9 |
| | | The worker's job | 0.1 | 0.6 | 0.8 | 1.3 | 2.1 |
| A key's first pass | 32,000 | Round trip (395) | 0.5 | 1.8 | 5.1 | 5.5 | 6.0 |
| | | The worker's job | 0.4 | 1.5 | 4.8 | 5.3 | 5.8 |
| A later pass | 32,000 | Round trip (7) | 0.5 | 0.8 | 1.6 | 1.6 | 1.6 |
| A starting read | 1,000,000 | Round trip (531) | 0.2 | 0.9 | 1.2 | 1.4 | 2.0 |
| | | The worker's job | 0.1 | 0.6 | 0.9 | 1.1 | 1.7 |
| A key's first pass | 1,000,000 | Round trip (395) | 0.6 | 2.2 | 5.5 | 6.3 | 6.8 |
| | | The worker's job | 0.4 | 1.7 | 5.2 | 6.1 | 6.5 |
| A later pass | 1,000,000 | Round trip (17) | 0.5 | 0.7 | 0.8 | 0.8 | 0.8 |

- A later pass is inside the bound at both sizes. A key's first pass is sent as the text box handles the key, and its sends wait for it, as in Notepad.
- The end-to-end agent checks the caret after each single key, and after a held key's last press, from the caret's line alone: `EM_GETSEL`, `EM_LINEFROMCHAR`, `EM_LINEINDEX` and that line's text before the caret (`EM_GETLINE`) (`crates/verbatim-agent/src/focus/edit.rs`), so it copies no more of the text box at 1,000,000 units than at 32,000. The 32,000-unit runs were taken while it still copied the text before the caret, about 64 KB. Single keys at 32,000 and 1,000,000 units: a starting read 0.2, 0.7, 2.3, 2.8, 2.8 and 0.2, 0.7, 1.3, 1.6, 2.0; a pass 0.6, 0.7, 3.0, 3.9, 4.0 and 0.6, 0.8, 3.6, 4.4, 4.8. Held keys: a starting read 0.2, 0.9, 1.1, 1.2, 4.9 and 0.2, 0.9, 1.2, 1.3, 1.4; a pass 0.5, 2.9, 5.2, 5.5, 6.0 and 0.5, 3.1, 5.6, 6.3, 6.8.
- A job's hand-off to the outpost's worker took at most 1.3 ms at 1,000,000 units but once, of 4,551 jobs: a release no request waited on, started 4.6 ms after it; at 32,000 units one release waited 2.4 ms. A CPU trace of the scenario shows why: the worker is readied, at priority 9 to 12 with its boost, on the processor where its waker runs, and waits there behind the agent, the harness, the text box and Core's hook, while the processors the Balanced power plan has parked stay idle; its longest ready wait over 15 traced seconds was 2.1 ms.
- Key to speech queued and to first sound, recorded `detailed`: at 32,000 units, 392 utterances, queued 3.4, 5.7, 8.1, 11.5, 12.3, first sound 4.9, 27.9, 31.7, 33.3, 40.1; at 1,000,000 units, 390 utterances, queued 3.7, 6.2, 8.4, 10.0, 11.9, first sound 5.7, 28.7, 32.0, 33.3, 37.3. Queued over the single keys is 3.7, 7.0, 9.6, 11.6, 12.3 at 32,000 units and 4.1, 6.7, 8.9, 11.8, 11.9 at 1,000,000; over the held keys 3.4, 5.4, 7.4, 7.9, 12.0 and 3.7, 5.9, 8.2, 9.1, 9.7.

NVDA's poll sends only `EM_GETSEL` (`editableText.py` 70 to 163, `edit.py` 422 to 432) and reads the whole text once per key, to say the line; Verbatim's starting read and pass each read the line alone, 9 sends, and no whole text, so their time stays the same at a million units.
