# The identity check of a repeated focus

Design for the item of that name under "Rules for corrections" in [events and objects](../roadmap/events-objects.md). Not reviewed and not built: Dickson decides its three open points, at the end, when that phase starts (Dickson, 2026-12-27). Read at main `16c2f7e8e`. Core paths are under `crates/verbatim-core-rewrite/src/`, NVDA's under `nvda/source/`.

## First: what does not hold up

- **The check is not needed before the rules are judged.** Without it a control marked `allow-repeat` is never a repeat, which is exactly what NVDA does. The matcher can be built without it.
- **Neither this check nor NVDA's Explorer rule is built,** as [the parity ledger](../parity/focus-events.md) says under "Duplicate focus suppression". A unit test pins today's behaviour (`a_focus_redirected_to_the_child_last_accepted_is_no_repeat`, `tests/msaa/repeats.rs`). If Explorer still raises two focuses, Verbatim says the item twice where NVDA says it once.
- **No recording shows a case.** None of the 16 has an item accepted twice at the same ids. The rewrite's own settings dialog has two, heard in live runs of 2026-12-28 and left out of its scenario for that reason ([the parity ledger](../parity/focus-events.md), "Duplicate focus suppression").
- **It does not change the Notepad case.** See "Notepad's text said twice".
- **ADR 0004's mechanism does not fit the rewrite.** It has the outpost compare against values Core names. No such request exists, and one is not needed. This design compares in Core, at the focus's own turn.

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

What ADR 0004 asks for beyond this, none of it built:

1. A later MSAA focus on an item held by a child id above 0 is a repeat when no key and no failed try came since, it has the last focus's ids, and it reads the same: states, role, position, set size, name and value.
2. The same for a control marked `allow-repeat`.

## The model

An MSAA focus on an item is queued as NVDA queues it. As it joins, Core notes whether it may repeat the focus queued just before. At its turn Core reads it as it does now. If it may be a repeat, that earlier focus is the committed one, and all six values are the same, the job ends there: nothing is cut, committed or said. Otherwise it is committed and said as today.

It may be a repeat only when all of these hold as it joins:

- it came from an MSAA focus event, or from the read after a menu closed with no focus (the two that use `processFocusNVDAEvent`);
- the last queued focus is an object Core read, whose job has not given up, held by a child id above 0, with the same ids;
- no key press reached Core between the two joins;
- no MSAA focus was tried and refused after its read between them.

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

**Recommended: never a repeat, in both interfaces, as in NVDA.** A marked control skips the test by ids or runtime id and never carries a possible repeat. It has one meaning and no difference from NVDA, and does not depend on this design. No recording shows any of the five sending a focus twice for one move.

**As the rules page has it now** (Claude, 2026-12-24, pending): an MSAA control so marked is judged as an item is. That costs one more condition as it joins. It can also silence something real: Word raises a focus for each new error, so two errors in a row with the same word, passed with the mouse, read the same and the second would go unsaid.

## Sequences

"Item" is an MSAA list item held by a child id above 0. The NVDA column follows from its source; only the settings dialog's eight of eight was heard live.

| Sequence | NVDA | Verbatim today | With the check |
| --- | --- | --- | --- |
| Item, then the same item by its list's own focus, no key | twice; desktop item once; once when it takes both in one pump, as in eight of eight in Verbatim's settings dialog | twice | once |
| Both in one drain | once | once | once |
| Item, a key, then an item at the same ids | twice; desktop item once | twice | twice |
| Item deleted with no key, the next item takes its ids | both; desktop: first only | both | both, unless all six values are the same |
| Item, another control, the item again | all three | all three | all three |
| Item, a focus refused after its read, the item again | twice; desktop item once | twice | twice, as ruled |
| Item's own read fails, then the item again | tried again | said | said |
| Item three times, no key | three times; desktop item once | three times | once |
| Text, its window focused, text (Notepad) | all three | all three | all three |

A key pressed after the second focus joined but before its turn: today that key already cuts what the second focus says, since the focus was queued before it. With the check it is not said at all, so the user hears the same.

## What this replaces

Nothing in the rewrite but the unit test named above, whose expectation changes. The old product's check was `FullUnlessSame` in the outpost and `LastFocus.since` in Core. Its tests are in `legacy:crates/verbatim-core/src/focus/identity_tests.rs`, listed in `docs/porting/regressions/rulings.tsv` at lines 331 to 347:

- same item, another item, a smaller set, after a key, child id 0, and a failed read ending the fence: the tests below;
- a run's own fence, and an answer during a desktop switch: gone with the separate identity request;
- newest first across programs, and the desktop window's object: not part of this check.

## Tables

**Facts**

| Fact | Owner | Writers | Readers |
| --- | --- | --- | --- |
| What a later item may repeat: the newest key as the focus joined, or that a try was refused since | `LastQueuedFocus` | the join; the drain, on a refusal after a read | the join |
| Which focus this one may repeat | the focus's job | the join | the job, at its turn |
| What was said of the committed focus | `Focus`, as today | as today | the check |
| Which focus the committed one stands for (`Instance`) | `Focus`, as today | the commit; now also a dropped repeat | as today, and the check |

The key is a stamp of a past moment. The newest key itself stays the queue's.

**Decisions:** none outside Core's running job and join. Readers report as before.

**Mechanisms:** none added to save time or calls.

**States:** the queued object gains one value with two variants, `Until(KeySeq)` and `Tried`. A focus that gave up and an element carry neither, since neither can be repeated this way. The job gains an optional `Instance`, where absent means "not a repeat of anything". It can hold an `Instance` that never commits; the comparison at the turn then fails and the focus is said.

**Order**

| Rule | Kept by |
| --- | --- |
| The key is stamped in the step that queues the focus | `join_focus`, the only writer |
| The comparison comes after the committed focus's waiting changes ran | its place in `read_and_commit`, after the watch's pump; a test |
| No wait between the comparison and the end of the job | one `cx.with` step |
| A third focus is compared with what the second kept | the drop gives the committed focus the second's `Instance`, as NVDA makes the new object its focus |

**Threads and lifetimes:** nothing new. The repeated focus's node is released as any finished job's is.

**Failures:** a value that was not answered is never the same as anything, so the focus is said. A read that fails gives up as today. A committed focus whose node is gone is not matched, so the item is committed anew and has a live node again.

**Test tools:** the unit rig can send two focuses on an item with no key between, which no recording of the rewrite shows. The old product's recordings and NVDA's issues 474 and 2988 are the evidence that it happens. The rig cannot show whether Windows 11 still does it.

## Tests

Unit tests in `tests/msaa/repeats.rs`, one for each row above but the first-drain and Notepad rows, which today's tests of the drain and of the two interfaces cover, and:

- each of the six values different, and each one unanswered: said;
- the committed focus's state changed and told between the two: once, after the change is said;
- a marked control, in whichever meaning is chosen.

One test in the protocol's `identity.rs` tests for the new comparison of an item's ids.

**Recordings:** none of the 16 changes, in speech or in requests. The items they accept are the desktop's Firefox item at startup, two tree items in `folder_options`, and the menu item in `verbatim_menu_exit`, each once. The tree items in the Explorer and Open dialog scenarios, and the items of the list of pages in `settings_dialog`, are refused as not focused.

**Scenario:** none shows it. One is worth having only if a live run does: arrows on the desktop's icons, and a return to the desktop from another window, with NVDA beside. I did not check whether the scenario format can bring the desktop forward.

## Files and size

- `machinery/queue/last_focus.rs`: the two-variant value, a join rule for an MSAA focus, the refused try.
- `machinery/drain.rs`, `machinery/cx.rs`, `machinery/focus/with_focus.rs`: pass that rule; report the refusal.
- `machinery/focus.rs`, `machinery/focus/candidate.rs`, `machinery/focus/reading.rs`: the job's field and the check. `focus.rs` is at 924 of 1,000 lines.
- `machinery/focus/record/commits.rs`: the comparison.
- `crates/verbatim-protocol/src/peer/identity.rs`: whether an item's ids are the same.
- Documents: ADR 0004, `focus-in-core.md`, the parity entry, the rules page, the roadmap.

My estimate is 100 to 130 lines of code and 150 to 200 of tests. NVDA's is about 10 lines for the test and 18 for Explorer's class.

## Limits

- An item that takes the ids with the same six values goes unsaid, as ADR 0004 accepts. Its note that a tree item's position is not compared no longer holds for the standard tree view, whose place the reader now gives.
- A list outside the list views gives no position, so there a twin is told only by name, value, role and states.
- A click that is refused with no read leaves the check open, as ruled.

## For Dickson

1. **When to build it.** Recommended: now. Verbatim's own settings dialog says its list's item twice, as Apply is kept and as the menu's item opens it.
2. **Where it compares.** Your ruling of 2026-11-18 puts it inside the duplicate test. Recommended: at the focus's turn, in Core. The rule and the speech stay as you ruled.
3. **What `allow-repeat` means in MSAA**, part of the published rule format. Recommended: never a repeat, as NVDA.

No new kind of request, reply or waiting request is needed.
