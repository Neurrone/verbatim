# Experiment: a stuck hook skips the hooks installed before it

Evidence for `books/dev/src/explanation/design/containment.md`, "Keys another hook skips": a low-level keyboard hook of another process, installed after Verbatim's and stuck, makes Windows skip Verbatim's hook for each key while leaving it installed; and a window on the hook thread registered for raw input receives it. Run on Dickson's x64 machine (Windows 11) on 2026-12-19, with Notepad in front.

## The test program

`LlExp.cs`, built with the .NET Framework's compiler (`C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe LlExp.cs`). Its modes:

- `LlExp hook <log> [slow]` installs a low-level keyboard hook (`SetWindowsHookExW`, `WH_KEYBOARD_LL`) and pumps messages for `LLEXP_SECONDS` (60 by default), logging each call of its procedure with the transition (`msg=0x100` a press, `0x101` a release), the key and its extra information. With `slow`, the procedure sleeps 2 seconds before passing on a key whose extra information is 700 or more.
- `LlExp send <Notepad's pid> <extra> [vk]` sends one key, press and release, with that extra information, refusing unless Notepad is in front.
- `LlExp loop <pid> <count> <pause ms>` sends F24 (`vk=135`) `count` times with extra information 1000, 1001 and on, refusing once the foreground window is not that process's, and prints only the sends that took more than 30 ms.

## Files

- `a.log` and `b.log`: hook A (`hook a.log`) installed first, then hook B (`hook b.log slow`). For key 701, B, the later hook, was called first, and A was called 2 seconds later, once B's procedure passed the key on; both were called for the next key, 3, so neither was removed.
- `a3.log`, `loop3.out` and `guardian-tests.out`: the measurement that section cites. Hook A3 (`hook a3.log`) was installed first, then `loop` sent keys 1000 to 2283 while the guardian's integration tests ran beside it (`guardian-tests.out`, their 29 tests), whose Cores each installed a hook, some suspended or frozen while dumped. `loop3.out` shows keys 1036 to 1070, the 35 sent while the tests ran, taking 141 to 703 ms to send, most 560 to 700. In `a3.log`, A3 was called for neither transition of 26 of those keys, for one of 3 more (1047, 1059, 1070), and for both transitions of every key after 1070, so it had not been removed.
- `probe-runs/`: the 20 runs of the Notepad caret measurement with a probe build of Verbatim's hook thread, which registered a window on that thread (a `Static` window) for raw input and wrote one file per Core. A `HOOK` line is a call of the hook procedure, with `result=1` when it swallowed the key; a `msg 0xff` line is a `WM_INPUT` the window received, with the raw key. In 19 runs the procedure was called 165 times, swallowing 81, and raw input reported 84 transitions; in one (`core-13556-…`), both counts were 84 and it swallowed none.
