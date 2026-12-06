# NVDA beside the recorder

The skeleton's disturbance experiment (`docs/roadmap/skeleton.md`, "Verification tooling"): whether NVDA speaks the same, and as soon, with the recorder reading the world beside it. Run on 2026-12-07 on Dickson's x64 machine, Windows 11 build 26300, through the patched NVDA copy, at commit f8f9ff2c3.

Result: **fail.** File Explorer's speech and timing change with the recorder beside NVDA, and Notepad's caret key is slower. The console's output passes.

## Setup

Each scenario ran through `cargo xtask scenario nvda <name>`, whose runs are NVDA alone (`alone-1`, `alone-2`) and NVDA beside the recorder (`1`, `2`). In an alone run the recorder is started with `--nothing` and reads nothing, so the two kinds differ only in the recorder's reading. The recorder is the scenario runner's, `verbatim-recorder` from `crates/verbatim-capture`, in place of the `verbatim-event-record` the roadmap item names, because its worlds are the ones replay uses (Claude, 2026-12-07); `verbatim-event-record` was not run.

- `explorer_focus`: File Explorer's focus steps, five runs of each kind, from three invocations (a, b and c), since an invocation stops at its first failed run.
- `caret_and_review_in_notepad`: a caret key in Notepad, then the review key that reads the line, four runs of each kind. The scenario, [`caret_and_review_in_notepad.scenario`](caret_and_review_in_notepad.scenario), was written for this experiment and is not in the scenario folders.
- `terminal_output`: a command typed in Windows Terminal and its output, four runs of each kind.

[`compare.py`](compare.py) reads each run's helper log and timeline, kept under `runs/` with each recorded run's step lines (`steps.jsonl`), and wrote [`results.txt`](results.txt) with `python -I compare.py runs`. Its docstring defines each measure. [`reads.py`](reads.py) counted the recorder's element reads in each step of each recorded run's world into [`reads.txt`](reads.txt); the worlds themselves, about 8 MB each in File Explorer, are not kept. The time to first speech runs from the step's first key reaching NVDA's keyboard hook to NVDA's first request to speak. NVDA logs its caret watch's timeout only at debug level, which the runs do not use, so a caret step is counted as timed out when its speech was asked for 100 ms (`caretMoveTimeoutMs`) or more after NVDA sent its key on.

## Results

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

The speech of NVDA beside the recorder in File Explorer is therefore not the speech a user hears, and its timing in File Explorer and Notepad is not NVDA's. What to do about it is Dickson's decision.
