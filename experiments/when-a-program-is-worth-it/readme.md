# When a program is worth it

When a remote program reads controls faster than calls do, in the programs people use, idle and busy (2026-12-25). `cargo xtask recording batches` estimates by its rule. It continues [what a program costs beside calls](../what-a-program-costs-beside-calls/readme.md), which imported each control it read; here a program steps to them itself, as Verbatim would.

## The rule

- **One control is read by a call.** A program takes about twice as long, 0.2 to 0.4 ms more, and in a Windows Forms window three times. In a busy one it also takes twice as long.
- **Steps from control to control are worth a program from two or three (reckoned from ten),** in Edge, Visual Studio Code and a folder's list: a step with its 28 properties costs 0.4 to 0.5 ms by a call and 0.2 to 0.3 in a program, which costs about 0.3 ms before its first. From ten steps it takes about half the time.
- **Where the application answers on a busy thread, it is worth it from the first or second step.** Each step by calls waited for that thread six or seven times, and each in a program three times.

The estimate is therefore half the calls' time, less 0.3 ms. It is too high where the application's own work is most of the time, which a program does not save: the ancestors of a file in a folder, of a button in Windows Terminal, and everything in an idle Windows Forms window.

## Method

Each control was read for the 28 properties the outpost asks of a focus, as the committed recordings hold them. Three reads were made by calls that fill a cache and by one program, as `verbatim_reader_live`'s `Elements` makes it: the control alone; its ancestors up to its window; and the ten siblings after it. All ways alternated, their order turned each round, with 20 rounds after 2 left out unless said. Both ways found as many controls. Verbatim's crates were built with optimisation. Windows 11 build 26300, 12 processors.

[`experiment.rs.txt`](experiment.rs.txt) is an example of `verbatim-reader-live`, with that crate's `program` module made public to it. It is started as `worth <name> <control type> <program> <arguments>`, by the `desk` tool of the earlier experiment, on a desktop of its own. [`host.cs.txt`](host.cs.txt) is the folder and the Windows Forms window.

- **Edge**, a new profile, `--force-renderer-accessibility`: a page of 3,000 headings and paragraphs with links, 300 tables and a list of 60 links, at an item of that list. Busy in two ways: the page always in tasks of 20 ms, and the page changing its paragraphs' text all the time.
- **Folder**: File Explorer's own view (`IExplorerBrowser`) of 3,000 files, in a window of the experiment's, at a file. Loading: it went to another folder of 3,000 every 0.7 seconds, over 60 rounds; 43 to 50 of each read count, since a control can go.
- **Visual Studio Code**, a new profile, at a file in its tree of 40.
- **Windows Terminal**, the one already open, minimised, at a button with 4 siblings.
- **Windows Forms**, at the first of 14 buttons in a panel. Busy: its thread always in a task of 5 or 20 ms, a message handled between two.

## Reads

Median and worst, in milliseconds. The load is the processor's just before.

| Program | Load | One control: call | One control: program | Ancestors | By calls | By a program | Ten siblings by calls | By a program |
|---|---|---|---|---|---|---|---|---|
| Edge, idle | 7% | 0.29, 0.45 | 0.53, 0.79 | 17 | 7.99, 12.43 | 4.52, 9.09 | 4.55, 5.40 | 2.26, 3.07 |
| Edge, page in tasks | 7% | 0.29, 0.43 | 0.52, 0.71 | 17 | 8.06, 10.07 | 4.49, 5.63 | 4.45, 5.16 | 2.30, 2.73 |
| Edge, page changing | 1% | 0.52, 2.57 | 0.83, 1.20 | 17 | 12.02, 15.41 | 7.85, 10.08 | 7.19, 28.41 | 4.24, 5.01 |
| Folder, idle | 13% | 0.34, 0.48 | 0.68, 0.93 | 7 | 6.93, 12.38 | 7.54, 10.77 | 5.28, 6.45 | 3.32, 4.63 |
| Folder, loading | 6% | 0.38, 0.62 | 0.77, 1.23 | 7 | 5.70, 12.33 | 6.21, 15.29 | 4.26, 5.36 | 2.46, 5.01 |
| Visual Studio Code, idle | 3% | 0.26, 0.34 | 0.51, 0.65 | 25 | 11.78, 13.73 | 5.93, 8.87 | 4.03, 4.80 | 2.07, 3.75 |
| Windows Terminal, idle | not taken | 0.36, 0.72 | 0.75, 2.17 | 6 | 5.11, 7.49 | 4.79, 5.52 | 2.73, 3.20 (4) | 1.78, 2.46 (4) |
| Windows Forms, idle | 11% | 0.49, 0.68 | 1.69, 3.96 | 3 | 4.18, 9.15 | 6.02, 7.63 | 13.39, 16.97 | 15.96, 22.05 |
| Windows Forms, tasks of 5 ms | 28% | 10.34, 15.37 | 21.97, 29.31 | 3 | 94.02, 161.58 | 55.38, 68.69 | 361.40, 405.06 | 173.31, 188.35 |
| Windows Forms, tasks of 20 ms (8 rounds) | 10% | 40.32, 40.63 | 81.67, 82.91 | 3 | 363.48, 378.87 | 204.68, 210.35 | 1410.86, 1416.90 | 634.15, 641.66 |

A busy page did not hold either way: only one that changes all the time slowed both.

One call for all the children of the parent, with the same properties, took longer for each than a step in a program: in Edge 16.79 ms for 60, in Visual Studio Code 8.51 for 33, in the folder 15.08 for 33.

## The parts of the cost

- **Starting:** one property took 0.17 ms by a call and 0.24 by a program in Edge, 0.11 and 0.22 in Visual Studio Code, 0.16 and 0.57 in Windows Forms.
- **Work inside:** 100 more reads of one property added 0.3 to 0.5 ms.
- **A busy thread:** in tasks of 20 ms, one property took 20 ms by either way. The control alone took 2 tasks by a call and 4 by a program; three ancestors 18 and 10; ten siblings 70 and 32.
- **The answer:** in Edge, answering the ten controls with their caches took 1.1 ms of a program's 2.1, and answering 1,000 texts of 18 characters 1.4 ms.

## Not measured

- Settings: its window was minimised and it answered nothing; opening another takes the foreground.
- Windows Terminal started for the experiment, and so a busy one: it showed no window on a desktop of its own.
- Word: not installed.
- File Explorer's own window: starting one can bring it up on the user's desktop.
