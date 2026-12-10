# The Start menu opens with its search box focused

What Windows raises when the Windows key opens the Start menu, for the rig test of the taskbar's drain ([the jobs and pump design](../../docs/design/jobs-and-pump.md), "Tests", the row "The taskbar drains, then stays silent"; [the live focus design](../../docs/design/live-focus.md), section 8.3).

Made with `verbatim-event-record` on 2026-12-10, Windows 11 26H2 (10.0.26300.9974), with no screen reader running. Three runs, each with Character Map in front and the steps file `start.steps` (the Windows key after 1.5 s, then 3 s); the recorder takes MSAA focus events and UI Automation focus events from every process, and every other event from its target's process only, so each run has another target. After each, with the Start menu checked to be in front, Escape closed it, after the recording had ended. Print one with `verbatim-event-record print <file>`.

| File | Target | MSAA focus | UI Automation focus |
| --- | --- | --- | --- |
| `start-menu-host.jsonl` | `StartMenuExperienceHost` | 1.556 s, `SearchHost`'s window `Windows.UI.Core.CoreWindow` ("Search"), object -4, child 0 | 1.586 s and 1.679 s, the Edit "Search box" in `SearchHost` |
| `search-host.jsonl` | `SearchHost` | 1.572 s, the same window, 30 µs after its MSAA foreground event | 1.706 s and 1.733 s, the same Edit |
| `shell.jsonl` | `explorer` (the taskbar's process) | 1.652 s, the same window | 1.722 s and 1.767 s, the same Edit |

- The one MSAA focus of each run is on `SearchHost`'s window. No MSAA focus comes from the taskbar (`explorer`), in any run, and none from `StartMenuExperienceHost`.
- In `shell.jsonl` the taskbar raises name and state changes in its XAML island and the Start button's toggle state changes to 1 (1.746 s), with no focus.
- In `start-menu-host.jsonl` `StartMenuExperienceHost`'s own window, a `Windows.UI.Core.CoreWindow`, is uncloaked (event 32792) 98 ms after the focus, and its UI Automation Window "Start" opens at 1.753 s.
- The UI Automation focus on the taskbar at the start of each run is the recorder's registration, before any input.

The design's sequence, the taskbar's MSAA focus running while an MSAA focus on the Start menu waits, is not shown: opening the Start menu with the Windows key from an application window raises no focus on the taskbar on this build.
