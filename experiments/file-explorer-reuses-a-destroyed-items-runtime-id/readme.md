# File Explorer reuses a destroyed item's runtime id

How often File Explorer gives a new item the runtime id of one it destroyed, cited by the UI Automation bug list ([uia-bugs.md](../../books/dev/src/reference/uia-bugs.md)).

`reuse.py` opens a folder of four items, goes into its subfolder with Enter and back with Backspace 20 times, and looks at each item shown. `hold` keeps a reference to every item seen, and `free` keeps none. It takes the desktop and closes what it opened. Run it with `uv run --no-project --with comtypes python reuse.py free`.

## The fault

### Trigger

Going back from a subfolder in File Explorer.

### Symptoms

A new element took the runtime id of one File Explorer had destroyed: the parent folder's item Inner took the runtime id of the subfolder's item delta.txt. The outpost mapped it to delta.txt's node, Core took the focus for the one it already had and stayed silent, and the selection that followed spoke only "selected" (c67806c5). Of 100 items shown on going into a folder and back, 29 had a destroyed item's runtime id, and 47 in a run that kept references to the items. `CompareElements` says the two are the same element.

### Not affected

A read of the destroyed element fails as unavailable, and never answers for the new one (77 of 77).

### Workarounds that worked

- Verbatim's choice, as NVDA judges a duplicate: as it checks a UIA focus event, the listener's worker reads, with a plain property read, whether each element it keeps for Core from a focus event, but one its own check found without the keyboard focus, still has it: focused, not focused, or failed when the read fails (`crates/verbatim-reader-rules-rewrite/src/event/check.rs`, `EventCheck::run`). The tell carries those answers to Core, which takes the focus as a repeat only when the last focus accepted is still focused (`crates/verbatim-core-rewrite/src/machinery/focus.rs`, `drops`). The kept element is not replaced under the reused id, and Core keeps the node's caret and terminal state.


### Workarounds that didn't work

Keeping a reference to the element does not keep its runtime id from being reused.

### NVDA

NVDA treats a focus event as a duplicate only while the last focus still has the keyboard focus, read live, so it does not meet it.

### Reproduction test

No test reproduces File Explorer's fault. mockapp's `take-runtime-id` command imitates it, and `share-runtime-id` gives a live element's runtime id to another. `a_focus_event_answers_for_each_kept_element_with_its_runtime_id` in `crates/verbatim-listener-logic-rewrite/tests/integration/protocol/keeping.rs` tests the listener's read of each kept element, and `a_return_to_the_last_focus_accepted_behind_a_newer_focus_is_said` in `crates/verbatim-core-rewrite/src/tests/focus.rs` Core's judgement of a repeat.

### Evidence

Commit c67806c5, and for the counts [the experiment](https://github.com/Neurrone/verbatim/blob/main/experiments/file-explorer-reuses-a-destroyed-items-runtime-id/readme.md).

## Results

2026-12-05, Windows 11 26H2 (10.0.26300), 100 items shown in each run:

| | `free` | `hold` |
| --- | --- | --- |
| Items with a destroyed item's runtime id | 29 | 47 |
| Of these, with the destroyed item's name too | 8 | 9 |
| Of these, in the list the destroyed item was in | 0 | 0 |

- A destroyed item's id was reused while references to it were held, so holding one does not prevent it.
- All 77 reads of a destroyed item whose id was reused failed with `UIA_E_ELEMENTNOTAVAILABLE`. None answered for the new item.
- `CompareElements` said all 77 times that the destroyed item and the new one are the same, since it compares their runtime ids.
