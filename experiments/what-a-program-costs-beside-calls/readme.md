# What a program costs beside calls

Whether reading controls by a remote program is faster than by calls, and how long a run holds an application (2026-12-25).

## Method

Each control was read for 30 properties: by a call that fills its cache (`BuildUpdatedCache`), and by one program that fills the caches of all of them and reads each a last time for what it lacks, as `verbatim_reader_live::elements` does. The two ways alternated, 20 rounds after 2 left out. mockapp, a Windows Forms window, a WPF window and Character Map ran on a desktop of their own. Verbatim's crates were built with optimisation; the processor was 7 to 12 percent busy.

[`experiment.rs.txt`](experiment.rs.txt) is the test module, put into `crates/verbatim-api-matrix/src/contract/`, with `by_program` of `defaults.rs` made visible to it; [`forms.cs.txt`](forms.cs.txt) the two .NET windows; [`desk.cs.txt`](desk.cs.txt) starts a program on a desktop of its own and ends it at a limit.

## Reads

Median and worst, in milliseconds.

| Application | Controls | By calls | By one program |
|---|---|---|---|
| mockapp | 1 | 0.27, 0.36 | 0.82, 1.08 |
| mockapp | 2 | 0.57, 0.63 | 1.16, 1.35 |
| mockapp | 5 | 1.32, 1.48 | 1.59, 1.69 |
| mockapp | 10 | 2.65, 3.03 | 2.49, 2.86 |
| Windows Forms | 1 | 0.54, 0.79 | 1.57, 2.15 |
| Windows Forms | 2 | 1.44, 2.00 | 2.42, 4.00 |
| Windows Forms | 5 | 3.51, 4.35 | 3.70, 4.69 |
| Windows Forms | 10 | 6.25, 17.36 | 5.19, 7.77 |
| WPF | 1 | 3.73, 4.19 | 6.01, 6.96 |
| WPF | 2 | 6.93, 8.55 | 10.51, 12.45 |
| WPF | 5 | 18.81, 20.56 | 25.41, 27.26 |
| WPF | 10 | 35.44, 39.13 | 42.72, 86.09 |
| Character Map | 1 | 0.29, 0.39 | 0.82, 1.16 |
| Character Map | 2 | 0.66, 0.75 | 1.12, 1.28 |
| Character Map | 5 | 1.84, 2.15 | 1.87, 2.34 |
| Character Map | 10 | 3.55, 3.74 | 3.56, 3.85 |

Character Map had 5 controls that run together, so its 10 are those read twice.

The walk up from the deepest element, with the same properties of each ancestor. By calls it includes the last step, to the desktop, which a program cannot make:

| Application | Ancestors by calls | By calls | By one program |
|---|---|---|---|
| mockapp | 6 | 3.6, 4.2 | 1.7, 9.3 |
| Windows Forms | 3 | 4.0, 5.2 | 3.6, 4.5 |
| WPF | 5 | 20.8, 27.4 | 22.5, 27.8 |
| Character Map | 3 | 2.4, 2.9 | 1.6, 2.0 |

## How long a run holds an application

A run of 320 property reads, one by one, took 1.2 ms in mockapp, 2.9 in Windows Forms, 1.9 in Character Map and 26 in WPF, at worst 32. Filling caches with as many took WPF 24 ms, at worst 58. In a run of the unoptimised build, 640 reads took WPF 47 ms, at worst 57.

Another process read the window's name all the while: 0.12 ms when nothing ran, and up to the length of the run when one did, 32 and 56 ms at worst for the two runs of 320 in WPF.
