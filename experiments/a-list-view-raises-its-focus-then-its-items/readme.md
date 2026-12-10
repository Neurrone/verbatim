# A list view raises its focus, then its item's

What a `SysListView32` list raises when the focus moves into it with an item focused, for the rig test of a list's focus and its item's in one batch ([the jobs and pump design](../../docs/design/jobs-and-pump.md), "Tests", the row "A list's focus, then its item's"; [the live focus design](../../docs/design/live-focus.md), section 8.3).

Made with `verbatim-event-record` on 2026-12-10, Windows 11 26H2 (10.0.26300.9974), with no screen reader running, through the end-to-end agent with `--window` and the steps file `tab-into-the-list.steps`. Print it with `verbatim-event-record print tab-into-the-list.jsonl`.

`tab-into-the-list.jsonl`: the Sound control panel (`control mmsys.cpl`), its Playback list's first item ("Speakers") focused and selected by an earlier run; Ctrl+Shift+Tab back to the Playback tab, which put the focus in the list, then Shift+Tab to the tabs and Tab into the list, twice.

| Time (µs) | Event | Window | Object | Child |
| --- | --- | --- | --- | --- |
| 1,093,407 | MSAA focus | the list, `SysListView32` | -4 | 0 |
| 1,093,416 | MSAA focus | the list | -4 | 1 |
| 3,094,023 | MSAA focus | the list | -4 | 0 |
| 3,094,138 | MSAA focus | the list | -4 | 1 |
| 5,120,734 | MSAA focus | the list | -4 | 0 |
| 5,120,760 | MSAA focus | the list | -4 | 1 |

Each time the list gains the focus it raises its own focus at child 0 and then its focused item's at child 1, 9 to 115 µs apart, followed by UI Automation focuses on the item ("Speakers") only, the first 5 to 44 ms later. The tab control does the same when it gains the focus: its window at child 0, then its selected tab at child 1, 25 to 33 µs apart.

This is the design's sequence F1 on the list at child 0, then F2 on its item, with the two closer together than the design's 1 ms; the item here is child 1, not 3.
