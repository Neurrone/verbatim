# NVDA beside the recorder

The skeleton's disturbance experiment (`docs/roadmap/skeleton.md`, "Verification tooling"): whether NVDA speaks the same, and as soon, with the recorder reading the world beside it. It was run twice on 2026-12-07 on Dickson's x64 machine, Windows 11 build 26300, through the patched NVDA copy: with the recorder that read a snapshot at every event, at commit f8f9ff2c3, and with the light recorder, which listens as NVDA listens and reads only when the focus moves and at the events of what it read (`books/dev/src/reference/crates/verbatim-capture.md`, "What it listens for and reads"), at commit 9ccf0998b.

Results, judged by the two pass rules: the speech equal and each step's mean time to first speech within NVDA's own spread (`docs/roadmap/skeleton.md`), and Dickson's allowance of about 0.22 s of delay (Dickson, 2026-12-05; `docs/design/rewrite/design.md`, "World capture").

- The snapshot recorder: **fail** under both. File Explorer's speech and timing change with the recorder beside NVDA, by up to 963 ms in a step's mean, and Notepad's caret key is slower. The console's output passes.
- The light recorder: **fail** under the spread rule and **pass** under the 0.22 s allowance. File Explorer's speech is equal and its steps are 28 to 88 ms slower in the mean, 128 ms in the slowest run; Notepad and the console are within the spread.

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

The speech of NVDA beside the recorder in File Explorer is therefore not the speech a user hears, and its timing in File Explorer and Notepad is not NVDA's. What to do about it is Dickson's decision.

## The light recorder's results

The same three scenarios and commands, at commit 9ccf0998b: File Explorer's focus steps six runs of each kind, from three invocations, and the Notepad and console scenarios four runs of each kind, from two. Every run passed. The runs, `results.txt` and `reads.txt` are in [`light/`](light/), written by the same scripts with `python -I ../compare.py runs` and `python -I ../reads.py runs` there.

| Step | Speech equal | Alone | Spread | Beside the recorder | Slowest beside | Within the spread |
|---|---|---|---|---|---|---|
| Explorer, down arrow to alpha | yes | 91.4 | 20.0 | 128.2 | 140.5 | no |
| Explorer, down arrow to beta | yes | 89.0 | 40.3 | 117.3 | 127.0 | yes |
| Explorer, up arrow to alpha | yes | 79.4 | 14.1 | 124.0 | 136.9 | no |
| Explorer, up arrow to Inner | yes | 69.6 | 9.4 | 111.4 | 124.1 | no |
| Explorer, Enter into Inner | yes | 303.6 | 35.3 | 391.5 | 431.4 | no |
| Explorer, Backspace out of Inner | yes | 291.6 | 16.3 | 376.3 | 397.8 | no |
| Notepad, down arrow | yes | 42.4 | 43.7 | 53.3 | 71.1 | yes |
| Notepad, review current line | yes | 6.8 | 4.6 | 6.8 | 7.6 | yes |
| Terminal, typing a command | no | 63.8 | 28.3 | 63.4 | 77.6 | yes |
| Terminal, Enter and its output | yes | 74.5 | 64.1 | 61.8 | 68.5 | yes |

- File Explorer: every run said the same, "1 of 1" and "1 of 4" included, and none showed "Working on it...". The recorder made 6 to 18 element reads in each step, against 84 to 210 with the snapshot recorder, yet each step stayed 28 to 88 ms slower in the mean, the largest single run 128 ms past the alone runs' mean, in Enter's step. Those steps fail the spread rule and are within the 0.22 s allowance.
- Notepad: both steps are within the spread, and the caret step's slowest run beside the recorder, 71.1 ms, is under the 100 ms caret watch.
- Windows Terminal: the timing is within the spread. The typed characters' echo differs between runs, the alone runs included: one alone run said "e c h" and another "e c" before "echo hello", the rest of their echo cut by the next character, where three runs beside the recorder said every character and one all but the last. NVDA's own runs differ here as much as the recorder's do, so the step fails `compare.py`'s speech rule without showing that the recorder changed the speech.

Whether the light recorder's File Explorer delay passes is Dickson's choice of rule.
