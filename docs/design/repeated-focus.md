# The identity check of a repeated focus

Design for the item of that name under "Rules for corrections" in [events and objects](../roadmap/events-objects.md). Reviewed, and decided by Dickson (2026-12-28): built now, compared at the focus's own turn in Core, and a control marked `allow-repeat` is never a repeat. Core paths are under `crates/verbatim-core-rewrite/src/`, NVDA's under `nvda/source/`.

## Why it is built

Verbatim's own settings dialog says its list's item twice, heard in live runs of 2026-12-28 in two places: as the menu's item opens the dialog, where the focus read after the menu closed comes beside the list's own, and as Apply is kept. `settings_dialog` leaves out both steps for that reason, and [the parity ledger](../parity/focus-events.md), "Duplicate focus suppression", says so. ADR 0004 rules that such an item is said once, by a comparison in the outpost; no such request exists in the rewrite and none is needed, since Core compares at the focus's own turn. It does not change the Notepad case: see "Notepad's text said twice".

## What NVDA drops

As an event is gathered: the limiter keeps one focus per window, object, child and thread, the newest, and a foreground removes a waiting focus at the same ids (`IAccessibleHandler/orderedWinEventLimiter.py` 59 to 67). In one pump the newest valid focus is taken and the older ones are never tried (`IAccessibleHandler/__init__.py` 1061 to 1092).

As it is queued, against `lastQueuedFocusObject`, the one last focus queued by either interface:

- **MSAA focus** (`processFocusNVDAEvent`, 762 to 783): dropped, but counted valid, when the last one is also MSAA, is held by child id 0, and has the same window, object and child ids (`isDuplicateIAccessibleEvent`, `NVDAObjects/IAccessible/__init__.py` 863 to 872). An item held by a child id above 0 is never a repeat, because a list gives a deleted item's id to the next.
- **MSAA foreground** (843 to 867): dropped when the last focus is in that window, or has the same ids.
- **UI Automation focus** (`UIAHandler/__init__.py` 902 to 922): dropped when the last one is UI Automation, `compareElements` says they are the same, and that earlier element still has the keyboard focus. A failed call drops nothing.
- **A plain window**: no test. NVDA makes one only when it reads the focus itself.
- **The two interfaces are never compared with each other.**
- **Overrides:** File Explorer drops a second focus at the same ids on desktop items and list view menu items, whatever came between (`appModules/explorer.py` 56 to 72). Internet Explorer's engine also compares the objects (`MSHTML.py` 669). Those that lift the test are under "What `allow-repeat` does".

As it is taken: nothing. `executeEvent` and `doPreGainFocus` (`eventHandler.py` 312 to 419) say a queued focus even when it equals the current one. `NVDAObject.__eq__` only decides which ancestors are new and which waiting speech is stale.

## What Verbatim does today

`LastQueuedFocus` (`machinery/queue/last_focus.rs`) is NVDA's fact, written as each focus joins.

- **UI Automation: complete**, but for the `TODO(port)` for Excel's cells. `uia_repeat` uses the listener's answer whether the kept element still has the focus. For an object Core read itself, it uses the runtime id, the tell's keyboard focus, and the committed role and name.
- **MSAA: NVDA's test by ids only**, for child id 0 (`repeated_by`, `Identity::repeats`).
- **Foreground:** NVDA's two rules, asked again as it joins.

What ADR 0004 asks for beyond this, not built: a later MSAA focus on an item held by a child id above 0 is a repeat when no key and no failed try came since, it has the last focus's ids, and it reads the same: states, role, position, set size, name and value.

## The model

An MSAA focus on an item is queued as NVDA queues it. As it joins, Core notes whether it may repeat the focus queued just before. At its turn Core reads it as it does now. If it may be a repeat, that earlier focus is the committed one, and all six values are the same, the job ends there: nothing is cut, committed or said. A property answered as none equals another answered as none, such as an item's value, or its position outside a list view. A failed one equals nothing. The drop, in one step, gives the committed focus the second's `Instance` and drops the late results a commit of the same control would drop, the waiting read after a menu among them. Otherwise it is committed and said as today.

It may be a repeat only when all of these hold as it joins:

- it came from an MSAA focus event, or from the read after a menu closed with no focus (the two that use `processFocusNVDAEvent`);
- the last queued focus is an object Core read, whose job has not given up, held by a child id above 0, with the same ids;
- no key press reached Core between the two joins;
- no failed try came between them, as follows.

An MSAA focus event, or the read after a menu, whose object's read failed or which was read and found not focused ends the check. One refused before its object is asked for leaves it open: a hung window, a UI Automation window, the SDM rule, the drain's due. A repeat does too. A foreground of another top-level window than the last queued focus's ends it whatever becomes of that foreground, a hung window's included: the user was elsewhere, so the item is a return. One that the last queued focus drops, by `FocusWithin` or `SameIds`, leaves it open.

The key is the newest as the focus *joined*, the same one its speech is cut by. So a second is unsaid only where no key since could have cut the first. A key that came after the first was raised but before it joined does not count as between, which differs from the old product; the item is still heard after that key (Claude, 2026-12-28).

Nothing here is a guess or a time window. The keys are in order: the hook hands a key to Core's thread before it lets the program have it. In `folder_options` Core took Tab before the focus Tab caused, though the focus had reached the process first.

Why at the turn and not in the drain:

- The record of what was said exists only once the first focus is committed. A drain can run before that, while a key waits.
- The six values are already in the read made at the turn (`FocusedRead`), so no request is added or widened.
- ADR 0004 already rules that the check is not applied to the pending judgement. Queuing both, as NVDA does, gives that with no extra rule.

## Notepad's text said twice

That run's recording was not kept, so this is traced from the order reported, the code, and the committed recording of the same scenario. There, Notepad's window raised its own MSAA focus twice, 8.5 ms apart, between focuses of its text; the first UI Automation focus on the text came 34 ms after the second of those, and six more followed.

**Verbatim, with the window's focus judged after the text's first focus was queued:**

1. The text's focus joins. The last queued focus is the text's element.
2. The window's focus is read. `repeated_by` answers no, since an element's focus is never compared with an MSAA one. If the window answered that it is focused, it joins. The last queued focus is now the window.
3. The text's second focus arrives. `uia_repeat` compares it with the window, finds no repeat, and queues it. The text is said again.

Had the window not answered that it is focused, step 2 would refuse it, and step 3 would be a repeat.

**NVDA, given the same order, says it twice too.** Its MSAA test needs an MSAA last focus and its UI Automation test needs a UI Automation one, so neither holds across the two. It reads the window's state as it builds the object, before the repeat test (`_get_role`, 1062 to 1071), so it can hold the same out-of-date "focused". NVDA meets the order less often, because it queues the text only once it has built the text's object. In the kept recording the window's focuses were tried first, and each repeated the window's foreground.

This is already ruled: [the parity ledger](../parity/focus-events.md), "A window's own focus after a focus inside it", approved by Dickson on 2026-12-17, with 2 of 20 openings that day, 1 of 20 on 2026-12-20, and NVDA in none of 20.

**The identity check does not change it.** The check compares a focus with the one queued just before, and here that is the window. Comparing with an earlier focus would silence a return to a control after a real focus elsewhere, which must be heard.

## Cost

Calls into the application, on the focus path:

- **A focus that is no repeat:** none added. No message or property changes.
- **A repeated item:** the same two requests as today, then nothing. Today it is also committed, watched and said. In `folder_options` the first read of a tree item took 4 to 6 calls and 2.1 to 8.1 ms, and the second, with its ancestors, 17 to 22 calls and about 3 ms.
- **NVDA** also reads the repeated item in full, and says it.
- **The ADR's form** would add one request for each focus at the same ids with no key between, and save the second read when it is a repeat. No measurement asks for that.

In Core: one comparison as a focus joins, and one of six values at the turn of a possible repeat. No timer, lock or wake-up.

## What `allow-repeat` does

NVDA lifts the test in five places. Four are MSAA: Outlook's message list, calendar and date picker (`appModules/outlook.py` 287, 450, 790) and Word's spelling window (`winword.py` 561). One is UI Automation: Excel's cells (`NVDAObjects/UIA/excel.py` 114). All five have rules under `docs/porting/rules/`. Explorer's rule needs none.

**Never a repeat, in both interfaces, as in NVDA** (Dickson, 2026-12-28). A marked control skips the test by ids or runtime id and never carries a possible repeat. It has one meaning and no difference from NVDA. No recording shows any of the five sending a focus twice for one move. Nothing judges the rule yet, so the join has a `TODO(port)` and no test.

## Sequences

"Item" is an MSAA list item held by a child id above 0. The NVDA column follows from its source; only the settings dialog's eight of eight was heard live.

| Sequence | NVDA | Verbatim today | With the check |
| --- | --- | --- | --- |
| Item, then the same item by its list's own focus, no key | twice; desktop item once; once when it takes both in one pump, as in eight of eight in Verbatim's settings dialog | twice | once |
| Both in one drain | once | once | once |
| A menu closes; the focus read 50 ms later joins; the list's or the item's own focus joins; no key | by its source, twice when both are queued; once each time as heard | twice | once |
| The same, the event's focus joining first | the same | twice | once |
| Position or set size changed between the reads | twice | twice | twice, the second with the new numbers |
| Item's state changed and told before the second focus | the item, the change, the item | the same | the item, the change |
| Item's state changed and told behind the second focus | twice, the second with its new state | the same | the same |
| Item's focus raised, a key, the focus joins, the key's effect raises the same item | twice | twice | once, heard after the key |
| Item in one window, a foreground of another refused, the item again | twice | twice | twice |
| A mouse-raised secure desktop and back | twice | twice: the item's own focus, then the read 200 ms later | once: the own focus is unsaid, the read says it; nothing if that read finds nothing |
| Item, a key, then an item at the same ids | twice; desktop item once | twice | twice |
| Item deleted with no key, the next item takes its ids | both; desktop: first only | both | both, unless all six values are the same |
| Item, another control, the item again | all three | all three | all three |
| Item, a focus whose read failed or that was not focused, the item again | twice; desktop item once | twice | twice, as ruled |
| Item's own read fails, then the item again | tried again | said | said |
| Item three times, no key | three times; desktop item once | three times | once |
| Text, its window focused, text (Notepad) | all three | all three | all three |

A key pressed after the second focus joined but before its turn: today that key already cuts what the second focus says, since the focus was queued before it. With the check it is not said at all, so the user hears the same.

## What this replaces

Nothing in the rewrite but the unit test named above, whose expectation changes. The old product's check was `FullUnlessSame` in the outpost and `LastFocus.since` in Core. Its tests are in `legacy:crates/verbatim-core/src/focus/identity_tests.rs`, listed in `docs/porting/regressions/rulings.tsv` at lines 331 to 347:

- same item, another item, a smaller set, after a key, child id 0, a failed read ending the fence, and an unrelated foreground: the tests below;
- a UI Automation focus's own fence (`a_uia_focus_sets_its_fence`): an element has no key, since no MSAA focus repeats it;
- `a_menu_opening_after_a_failed_read_leaves_the_fence_ended`: a menu's own focus replaces the last queued one, so nothing is left to end;
- `an_own_focus_committed_leaves_the_fence_and_names_no_identity`: a focus executed inside an event writes no last queued focus, and the committed focus is then not the one marked;
- `with_position_reporting_off_the_read_asks_the_position_and_speech_leaves_it_out`: every focus read asks both, whatever the setting;
- a run's own fence: a changed result, the row of a key before the join above;
- an answer during a desktop switch: gone with the separate identity request;
- newest first across programs, and the desktop window's object: not part of this check.

## Tables

**Facts**

| Fact | Owner | Writers | Readers |
| --- | --- | --- | --- |
| Whether a later item may repeat the last queued focus: the newest key as it joined, or that the check ended | `LastQueuedFocus` | the join; a failed try; a foreground elsewhere; a listener's end; the retake | the join |
| Which focus this one may repeat | the focus's job | the join | the job, at its turn |
| What the committed focus reads as, as last read (`Control::read`) | `Focus`, as today | as today, a told change among them | the check |
| Which focus the committed one stands for (`Instance`) | `Focus`, as today | the commit; now also a dropped repeat | as today, and the check |

The key is a stamp of a past moment. The newest key itself stays the queue's.

**Decisions:** none outside Core's running job and join. Readers report as before.

**Mechanisms:** none added to save time or calls.

**States:** the value belongs to `QueuedFocus::Object`, beside the `QueuedObject`, so only `last_focus.rs` makes it: `Until(KeySeq)`, written by every join of an object Core read, whatever its rule; or `Ended`, written by a failed try, by a foreground elsewhere, by `listener_ended` and by `retaken`. `GaveUp` and `Element` have none. Only an MSAA focus event and the read after a menu may *be* a repeat, by a join rule of their own beside `Foreground` and `Unjudged`. The job gains an optional `Instance`, where absent means "not a repeat of anything". It can hold an `Instance` that never commits; the comparison at the turn then fails and the focus is said.

**Order**

| Rule | Kept by |
| --- | --- |
| The key is stamped in the step that queues the focus | `join_focus`, the only writer |
| No wait between the comparison and the drop | one `cx.with` step |
| A third focus is compared with what the second kept | the drop gives the committed focus the second's `Instance`, as NVDA makes the new object its focus |

**Threads and lifetimes:** nothing new. The repeated focus's node is released as any finished job's is.

**Failures:** a value that was not answered is never the same as anything, so the focus is said. A read that fails gives up as today. A committed focus whose node is gone is not matched, so the item is committed anew and has a live node again.

**Test tools:** the unit rig sends two focuses on an item with no key between, which `settings_dialog` shows once recorded with its two steps.

## Tests

Unit tests in `tests/msaa/repeats.rs`, one for each row above but the first-drain and Notepad rows, which today's tests of the drain and of the two interfaces cover, and:

- each of the six values different, and each one unanswered: said;
- a change queued before the second focus: the change, then nothing;
- a change queued behind it: the item again, with its new state;
- a drop cancels the waiting read after a menu.

One test in the protocol's `identity.rs` tests for the new comparison of an item's ids.

**Recordings:** none of the others changes, in speech or in requests. The items they accept are the desktop's Firefox item at startup, two tree items in `folder_options`, and the menu item in `verbatim_menu_exit`, each once. The tree items in the Explorer and Open dialog scenarios, and the items of the list of pages in `settings_dialog`, are refused as not focused.

**Scenario:** `settings_dialog` opens by the menu's item as well, and presses Apply. Both said the item once or twice before the check. It is recorded again, and its header and the ledger's entry drop the reason they were left out. Closing with Enter or Escape stays out, for another reason.

## Limits

- An item that takes the ids with the same six values goes unsaid, as ADR 0004 accepts. Its note that a tree item's position is not compared no longer holds for the standard tree view, whose place the reader now gives.
- A list outside the list views gives no position, so there a twin is told only by name, value, role and states.
- A click on another control that is refused with no read, and brings no other window to the front, leaves the check open, as ruled.
