# A caret key in a classic control raises no repeated focus

What a classic MSAA control raises while a caret key is handled, for the rig tests of the caret job's drain ([the jobs and pump design](../../docs/design/jobs-and-pump.md), "Tests", the two caret key rows; [the live focus design](../../docs/design/live-focus.md), section 8.3).

Made with `verbatim-event-record` on 2026-12-10, Windows 11 26H2 (10.0.26300.9974), with no screen reader running, each run through the end-to-end agent with `--window` and the steps file beside its recording. Print either with `verbatim-event-record print <file>`.

## A plain edit control

`edit-control.jsonl`, steps `edit-control.steps`: Character Map, its Advanced view turned on with Alt+V, Alt+E into the "Search for" field (class `Edit`), "abc def" typed, then Left, Left, Right, Home, End, Down, Up and Backspace half a second apart, then Alt+V to turn Advanced view off again.

- Alt+E: one MSAA focus on the edit control, object -4 (client), child 0, at 1.057 s, then its UI Automation focus, a Document named "Search for :".
- Left, Left, Right, Home and End, at 2.675, 3.183, 3.689, 4.201 and 4.705 s: each the caret's hide, its location change, a text selection change on the client object and the caret's show, all within 1 ms.
- Down and Up, which move nothing in a one-line field, at 5.211 and 5.718 s: a capture start and end (events 8 and 9) on the edit window with the caret's hide and show, and no location change.
- Backspace at 6.227 s: the caret's hide, location change and show, and a value change.
- No MSAA focus arrives from the first caret key to Alt+V at 6.732 s, when the focus moves to the Advanced view check box.

## A list view

`list-view.jsonl`, steps `list-view.steps`: the Sound control panel (`control mmsys.cpl`), Shift+Tab to its tabs, Tab into the Playback list (`SysListView32`, no item focused yet), then Down, Down and Up, then Ctrl+Tab to the Recording tab, Tab, and Down.

| Time (s) | Key | MSAA focus | Then |
| --- | --- | --- | --- |
| 2.087 | Tab | the list, child 0 | nothing: no item had the focus |
| 3.097 | Down | the list, child 1 | selection, child 1, 14 µs later |
| 3.699 | Down | the list, child 2 | selection, child 2, 21 µs later |
| 4.301 | Up | the list, child 1 | selection, child 1, 8 µs later |

Each arrow key raises exactly one MSAA focus, on the item it moves to; none re-fires the focus on the list window at child 0 or on the item already focused.

## What this shows against the designs

The jobs and pump design's rows "The caret key while the application re-fires its focus" and "The caret key while an MSAA focus without the focused state arrives" assume the edit control raises an MSAA focus during the key; this edit control raises none, so neither sequence is shown here. In the list, an arrow key's focus is a move to another item, not a repeat of the last focus.
