# NVDA beside the recorder

The skeleton's disturbance experiment (`docs/roadmap/skeleton.md`, "Verification tooling"): whether NVDA speaks the same, and as soon, with the recorder reading the world beside it. It was run twice on 2026-12-07 on Dickson's x64 machine, Windows 11 build 26300, through the patched NVDA copy: with the recorder that read a snapshot at every event, at commit f8f9ff2c3, and with the light recorder, which listens as NVDA listens and reads only when the focus moves and at the events of what it read (`books/dev/src/reference/crates/verbatim-capture.md`, "What it listens for and reads"), at commit 10c174eed.

Each step is judged by two pass rules. The 0.22 s rule is the experiment's (Dickson, 2026-12-07); the spread rule, the roadmap item's first, is kept for comparison:

- The spread rule (`docs/roadmap/skeleton.md`): the speech is equal in every run, and the step's mean time to first speech beside the recorder differs from the alone runs' mean by less than the alone runs' spread (slowest less fastest). This is `compare.py`'s verdict.
- The 0.22 s rule (Dickson, 2026-12-05 and 2026-12-07; `docs/design/rewrite/design.md`, "World capture"): the speech is equal in every run, and NVDA's first speech of the step is no more than about 0.22 s later beside the recorder than alone.

Results:

- The snapshot recorder fails both. File Explorer's speech changes with the recorder beside NVDA, and its steps' means are up to 963 ms later. Notepad's caret key is slower than the spread allows. The console's two steps pass both.
- The light recorder passes the 0.22 s rule, and so the experiment, in every step either rule can judge, while failing the spread rule in five of File Explorer's six steps: File Explorer's speech is equal, its steps' means are 28 to 88 ms later and its slowest run 128 ms past the alone mean; Notepad's two steps and the console's Enter pass both. The console's typing step is judged by neither, because NVDA's own runs alone differ in its speech.
- The recorder that reads an element's children without `IsOffscreen` passes the 0.22 s rule in every step: Notepad's Open dialog, File Explorer's focus steps, the console, and Notepad's caret and review keys ("The Open dialog, with children read without `IsOffscreen`").

## Setup

Each scenario ran through `cargo xtask scenario nvda <name>`, whose runs are NVDA alone (`alone-1`, `alone-2`) and NVDA beside the recorder (`1`, `2`). In an alone run the recorder is started with `--nothing` and reads nothing, so the two kinds differ only in the recorder's reading. The recorder is the scenario runner's, `verbatim-recorder` from `crates/verbatim-capture`, in place of the `verbatim-event-record` the roadmap item names, because its worlds are the ones replay uses (Claude, 2026-12-07); `verbatim-event-record` was not run.

- `explorer_focus`: File Explorer's focus steps, five runs of each kind, from three invocations (a, b and c), since an invocation stops at its first failed run.
- `caret_and_review_in_notepad`: a caret key in Notepad, then the review key that reads the line, four runs of each kind. The scenario, [`caret_and_review_in_notepad.scenario`](caret_and_review_in_notepad.scenario), was written for this experiment and is not in the scenario folders.
- `terminal_output`: a command typed in Windows Terminal and its output, four runs of each kind.

[`compare.py`](compare.py) reads each run's helper log and timeline, kept under `runs/` with each recorded run's step lines (`steps.jsonl`), and wrote [`results.txt`](results.txt) with `python -I compare.py runs`. Its docstring defines each measure. [`reads.py`](reads.py) counted the recorder's element reads in each step of each recorded run's world into [`reads.txt`](reads.txt); the worlds themselves, about 8 MB each in File Explorer, are not kept. The time to first speech runs from the step's first key reaching NVDA's keyboard hook to NVDA's first request to speak. NVDA logs its caret watch's timeout only at debug level, which the runs do not use, so a caret step is counted as timed out when its speech was asked for 100 ms (`caretMoveTimeoutMs`) or more after NVDA sent its key on.

## The snapshot recorder's results

Means of the time to first speech, in milliseconds; the spread is the alone runs' slowest less their fastest.

| Step | Speech equal | Alone | Spread | Beside the recorder | Within the spread |
|---|---|---|---|---|---|
| Explorer, down arrow to alpha | yes | 88.1 | 17.7 | 632.5 | no |
| Explorer, down arrow to beta | yes | 78.6 | 13.7 | 402.0 | no |
| Explorer, up arrow to alpha | yes | 81.6 | 21.3 | 382.1 | no |
| Explorer, up arrow to Inner | yes | 79.2 | 16.4 | 346.2 | no |
| Explorer, Enter into Inner | no | 313.2 | 51.5 | 1276.5 | no |
| Explorer, Backspace out of Inner | no | 271.3 | 39.9 | 1148.3 | no |
| Notepad, down arrow | yes | 15.8 | 5.8 | 31.8 | no |
| Notepad, review current line | yes | 6.9 | 5.4 | 5.6 | yes |
| Terminal, typing a command | yes | 61.0 | 17.3 | 46.5 | yes |
| Terminal, Enter and its output | yes | 58.2 | 30.9 | 74.5 | yes |

- File Explorer: every alone run passed and said the same. Of the five runs beside the recorder, three failed: after Enter or Backspace, File Explorer showed its "Working on it..." placeholder, NVDA said it, and the focus did not reach the folder's item within the scenario's wait. In the runs that went on, NVDA said "delta not selected" without "1 of 1", once after "Working on it...", and "Inner" without "1 of 4". Beside the recorder, the arrow keys' mean times to first speech were 346 to 633 ms against 79 to 88 ms alone (the 633 ms mean holds one run's 1734 ms), and Enter's and Backspace's were 1277 and 1148 ms against 313 and 271 ms. The recorder made 84 to 210 element reads in each File Explorer step of its runs, against 0 to 22 in Notepad's and 4 to 11 in the terminal's (`reads.txt`), and UI Automation serves those reads on File Explorer's thread (`docs/design/rewrite/scenarios.md`, "Limits").
- Notepad: the speech was equal, and the caret key's speech came 16 ms later on average, outside the alone runs' 6 ms spread. No caret watch timed out in any run: the longest time from NVDA sending the key on to its request to speak was 50.9 ms, in run b-1, whose time to first speech was 56.4 ms.
- Windows Terminal: the speech was equal, and both steps' differences were within the spread.

The speech of NVDA beside the recorder in File Explorer is therefore not the speech a user hears, and its timing in File Explorer and Notepad is not NVDA's, so the snapshot recorder fails.

## The light recorder's results

The same three scenarios and commands, at commit 10c174eed: File Explorer's focus steps six runs of each kind, from three invocations, and the Notepad and console scenarios four runs of each kind, from two. Every run passed. The runs, `results.txt` and `reads.txt` are in [`light/`](light/), written by the same scripts with `python -I ../compare.py runs` and `python -I ../reads.py runs` there. [`light/counts.py`](light/counts.py) counted, in each step of each recorded run, the UI Automation events and their senders, the `WinEvent`s, and the MSAA objects and elements read, into [`light/counts.txt`](light/counts.txt). As in the first run, the worlds are not kept.

| Step | Speech equal | Alone | Spread | Beside the recorder | Slowest beside | Spread rule | 0.22 s rule |
|---|---|---|---|---|---|---|---|
| Explorer, down arrow to alpha | yes | 91.4 | 20.0 | 128.2 | 140.5 | fail | pass |
| Explorer, down arrow to beta | yes | 89.0 | 40.3 | 117.3 | 127.0 | pass | pass |
| Explorer, up arrow to alpha | yes | 79.4 | 14.1 | 124.0 | 136.9 | fail | pass |
| Explorer, up arrow to Inner | yes | 69.6 | 9.4 | 111.4 | 124.1 | fail | pass |
| Explorer, Enter into Inner | yes | 303.6 | 35.3 | 391.5 | 431.4 | fail | pass |
| Explorer, Backspace out of Inner | yes | 291.6 | 16.3 | 376.3 | 397.8 | fail | pass |
| Notepad, down arrow | yes | 42.4 | 43.7 | 53.3 | 71.1 | pass | pass |
| Notepad, review current line | yes | 6.8 | 4.6 | 6.8 | 7.6 | pass | pass |
| Terminal, typing a command | no | 63.8 | 28.3 | 63.4 | 77.6 | not judged | not judged |
| Terminal, Enter and its output | yes | 74.5 | 64.1 | 61.8 | 68.5 | pass | pass |

- File Explorer: every run said the same, "1 of 1" and "1 of 4" included, and none showed "Working on it...". In each step the recorder heard 4 or 5 UI Automation events from 2 or 3 senders, and read 6 to 18 elements and 2 to 5 MSAA objects (`light/counts.txt`), against 84 to 210 element reads with the snapshot recorder. Yet each step stayed 28 to 88 ms slower in the mean, and the slowest single run was 128 ms past the alone runs' mean, in Enter's step. Nothing here separates what the reads cost from what listening costs, nor measures the MSAA reads the provider gate removed, since the first run counted element reads only.
- Notepad: both steps are within the spread, and the caret step's slowest run beside the recorder, 71.1 ms, is under the 100 ms caret watch. The caret step passes the spread rule only because the alone runs' spread is wide: one alone run took 12.9 ms and the others 49 to 57 ms. Its mean beside the recorder, 53.3 ms, is above the snapshot recorder's 31.8 ms, and its alone mean, 42.4 ms, is above the first run's 15.8 ms, so the two runs' Notepad figures cannot be compared, and they do not show the light recorder to be better in Notepad.
- Windows Terminal: the typing step's speech differs between runs (`speech equal: False`), and NVDA's runs alone differ in it as much as its runs beside the recorder: alone, run b-alone-1 said "e c h" and run b-alone-2 "e c" before "echo hello", the rest of their echo cut by the next character, while a-alone-1 and a-alone-2 said every character; beside the recorder, three runs said every character and run b-1 all but the last "o". That variation is the terminal's own, so the step is judged by neither rule. Its timing is within the spread. The Enter step passes both rules.

Under the 0.22 s rule the light recorder passes.

The experiment departs from the plan its design set: no world is kept, as in the first run, and no measurement isolates the provider gate.

## The Open dialog, with children read without `IsOffscreen`

A later run of `dialog_in_notepad` beside the light recorder, before this change, found its step 1, Ctrl+O, at 2.30 and 3.35 s to first speech against 0.80 and 0.81 s alone ([`open-dialog/before/results.txt`](open-dialog/before/results.txt), from the runs beside it). The recorder's read of the Open dialog's title bar, made in a second call with the dialog's other children, took 1.37 and 2.18 s in those runs, and 2.42 s in a run with the dialog rule off ([`open-dialog/titlebar.txt`](open-dialog/titlebar.txt), each read from the start of its call to its end, taken from the runs' worlds by [`open-dialog/titlebar.py`](open-dialog/titlebar.py); the worlds were not kept). Two probes then read each of the title bar's properties alone, in forward order and in reverse: its first `IsOffscreen` took 1.60 and 2.01 s, and every other property at most 1.2 ms ([`open-dialog/probe-1.txt`](open-dialog/probe-1.txt) and [`probe-2.txt`](open-dialog/probe-2.txt), each line a time in microseconds on the recording's clock, the call's length in microseconds, the property and whether it was read; made by the experiment build in [`open-dialog/probe.diff`](open-dialog/probe.diff)). NVDA never asks for it there. The recorder now reads an element that comes only in a children list without `IsOffscreen`, which its line names as unread and the world answers from the element's read that ended before it (`books/dev/src/reference/crates/verbatim-capture.md`). The runs below were made on 2026-12-07 with that recorder, as above, with no other build running; they are in [`siblings/`](siblings/). That recorder judged a child's read against both the line in force and the last line written rather than writing it as unread; the reads differ only in what is written, and the runs measure the reads.

`dialog_in_notepad`, two invocations of two runs of each kind, timed by [`siblings/first.py`](siblings/first.py) into [`siblings/dialog.txt`](siblings/dialog.txt), since `compare.py` cannot parse this scenario's speech. Step 1's speech was the same in all eight runs ("Open dialog File name:", "File name: combo box collapsed", "edit Alt+ n blank"). Times to first speech, in milliseconds:

| Invocation | Alone | Beside the recorder | Later by |
|---|---|---|---|
| d | 871.1, 760.4 | 1092.4, 1004.4 | 232.6 |
| d2 | 793.6, 842.5 | 1007.8, 988.5 | 180.1 |
| Both | mean 816.9 | mean 1023.3 | 206.4 |

The title bar's read, with the dialog's other children, took 49 to 91 ms ([`open-dialog/titlebar.txt`](open-dialog/titlebar.txt)). Step 1 passes the 0.22 s rule over the eight runs, by the mean difference; the first invocation alone was 13 ms over it. NVDA's time from the dialog's foreground event to its speech stays longer beside the recorder, 359 to 442 ms against 181 to 288 ms alone, which these runs do not explain.

File Explorer's focus steps and the console, once each, and `caret_and_review_in_notepad` on 2026-12-08 at commit 4b7a6c2e9, which writes a child's read as unread, in two invocations (e and f) of two runs of each kind. `compare.py` read the three scenarios' runs, without `dialog_in_notepad`'s, into [`siblings/results.txt`](siblings/results.txt). In File Explorer and the console every step's speech was equal, and each step was 2 to 100 ms later in the mean beside the recorder, within the 0.22 s rule; File Explorer's Enter and Backspace were the slowest, at 84.5 and 99.7 ms. Notepad's two steps, in milliseconds:

| Step | Speech equal | Alone | Spread | Beside the recorder | Slowest beside | Spread rule | 0.22 s rule |
|---|---|---|---|---|---|---|---|
| Notepad, down arrow | yes | 25.4 | 40.4 | 42.1 | 70.0 | pass | pass |
| Notepad, review current line | yes | 5.7 | 1.7 | 6.8 | 8.1 | pass | pass |

No caret watch timed out: the longest time from NVDA sending the key on to its request to speak was 64.8 ms, in run f-1. As in the light recorder's runs, the caret step's times fall in two groups, 13 to 19 ms and 53 to 70 ms, in the alone runs as beside the recorder, so its spread is wide. Every step of the three scenarios passes the 0.22 s rule with this recorder, which completes the experiment.

The worlds of `explorer_focus` and `terminal_output` recorded in these runs name recorder commit ae7fe56c2 in their headers. That commit was rebased onto main as 769b93223 before it landed, and the two differ in no crate but `verbatim-reader-windows`'s outpost, so the recorder is the same. That recorder judged a child's read against the last line written as well, a rule since removed, so a child's read it skipped has no line in these worlds; they are recorded again at the next desktop booking.
