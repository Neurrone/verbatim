# Desktop-wide focus handlers in a second process deliver late

No program reproduces this fault; this readme is its record, and its evidence is named below.

## The fault

### Trigger

Two or more processes each hold a desktop-wide `AddFocusChangedEventHandler`, and focus changes come from a window UIA proxies (mockapp's MSAA backend, a focus every 150 ms).

### Symptoms

In most runs one process receives the focus events on time and every other process late, not always the first to register. With one process, at most 9 to 10 ms after the raise; with two, the second process at most 682 and 1,112 ms (two runs of two); with four, 670 to 2,677 ms for processes 2 to 4 (`p2c`, two runs of two). At a 500 ms pace the late processes showed waits of about 1,000, 1,500 and 2,000 ms, and some events had not arrived 0.5 s after the last raise (`p2b`); P2b's script, rerun five times at its commit on 2026-11-06, met that in 4 runs, and in the fourth (`p2b_rerun4.out`) two processes were on time. The cause is not known.

### Not affected

The same number of handlers in one process were never late: 2 and 4 handlers, at most 9 to 11 ms.

### Workarounds that worked

None was tried. Verbatim holds a desktop-wide focus handler in the listener only, so it is inferred not to meet this with itself; beside another screen reader, which holds one too, it is inferred to be exposed.

### Workarounds that didn't work

None was tried.

### NVDA

Not known. Whether it happens with a real Win32 application is not shown: focus WinEvents raised for a real window without the keyboard focus reached no desktop-wide handler at all (`p2d_real_win32.py`), so the real-application case needs real keyboard focus.

### Reproduction test

No test reproduces it. The fact program that judges P2c's late processes as rates of runs and reproduces P2d is in git at commit e29c8f3a, since nothing in Verbatim rests on the fault ([uia-facts/desktop-wide-focus-handlers-in-a-second-process-deliver-late/](https://github.com/Neurrone/verbatim/blob/e29c8f3a/uia-facts/desktop-wide-focus-handlers-in-a-second-process-deliver-late/readme.md)).

### Evidence

[uia-facts/desktop-wide-focus-handlers-in-a-second-process-deliver-late/](https://github.com/Neurrone/verbatim/blob/e29c8f3a/uia-facts/desktop-wide-focus-handlers-in-a-second-process-deliver-late/readme.md), in git at commit e29c8f3a: experiment P2's delivery timings, `p2b`, `p2c` and `p2d`, with the program that reproduces them.
