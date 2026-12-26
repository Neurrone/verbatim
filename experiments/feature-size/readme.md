# What a feature costs in lines

How many times NVDA's source lines three features of the skeleton cost, for the size goal of [ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), about two times (2026-12-26). They are counted at two commits: 69c73a00a, before Core's records and changes were redesigned, and fa16f3b9e, after. NVDA is counted at 732d1ce2f. `python -I count.py` in this folder prints every figure below, and `python -I count.py -v change` the lines counted, with their text.

## The rule

- A line counts when it holds something after comments, docs and docstrings are taken out. Attributes and lone brackets count. Imports, module declarations and tests do not.
- What a feature adds is code that only its behaviour uses, in every crate. Code that another feature runs today, and each process's infrastructure, is left out on both sides.
- Of what it adds, code that a later feature of its kind runs as it is, is shared and stands apart; the rest is its own, which the goal judges. A line that decides something of the behaviour stays its own even where a later feature runs it.
- What NVDA does not do, such as a remote program that compares in one crossing, is beyond NVDA and in no ratio.
- NVDA's lines for what Verbatim does not do yet are not counted.

## The figures

A ratio is to NVDA's lines for the same behaviour.

A change on a focused classic control, against 158 lines of NVDA's:

- Own: 798 lines, 5.1 times, at the first commit; 528, 3.3 times, at the second. Without lone brackets 2.8 times.
- Shared with later changes of a property: 377, then 363.
- Both together: 1,175, 7.4 times, then 891, 5.6 times. Nothing calls 156 of them yet at the first commit, and 94 at the second.
- Beyond NVDA: 4 and 4.

A selection's changes in an edit field, against 146:

- Own: 398 lines, 2.7 times, then 379, 2.6 times. Without lone brackets 2.0 times.
- Shared with a selection in later kinds of text: 231, then 149.
- Both together: 629, 4.3 times, then 528, 3.6 times. Nothing calls 5 of them yet.
- Beyond NVDA: 356, then 354.

The table and headers of a focused cell, which are read and not spoken yet, against 71:

- Own: 227 lines, 3.2 times, then 220, 3.1 times. Without lone brackets 2.5 times.
- Shared: none, since no later feature is known to run any of it as it is.
- Beyond NVDA: 212 and 212.

No feature meets the goal with every line counted. The selection's changes meet it without lone brackets.

## What the lines above two times are for

The behaviour's own logic is within two times in all three: 200, 159 and 65 lines. The rest, own and shared, at the second commit:

- A change on a classic control: 283 declare the change, its kinds, lists, events and properties; 195 are the language's form, 186 of them lone brackets; 143 find and update what Core keeps of a control, because it holds no live object; 52 ask for the property that changed; 18 handle a failure.
- A selection's changes: 161 are the language's form, 111 of them lone brackets; 81 declare the parts of a changed selection and their words; 59 ask; 58 keep the selection from one event to the next; 10 handle a failure.
- The table and headers: 57 are the language's form, 47 of them lone brackets; 51 ask; 33 declare the properties; 9 find the cell; 5 handle a failure.

## What one more adds

The first two are applied to each commit by the patches here; the last is the lines of the command that opens Verbatim's menu.

- A property's change: 106 lines, then 45, of them 3 and 7 imports and exports of names.
- An event that carries nothing: 19, one of them an import, then 3.
- The first global command of a new home: 47, then 20, of which 3 are its places in lists that every feature adds to.

## Limits

- Which lines are a feature's, and which of them are shared, was decided by reading, line by line; the lists hold each decision. That a later feature will run the shared lines as they are is expected, not shown.
- Moving lines to shared helps Verbatim's ratio, as NVDA's side stays whole. NVDA's table of live objects, 23 of its 158 lines, serves every event too: without it the first feature's own lines are 3.9 times.
- Leaving out what Verbatim does not do makes the ratio worse. Those lines of NVDA's are 67, 23 and 67.
- The patches are formatted and not compiled. The property's change is the automation id's, which Core already reads; it says no words of its own and borrows the description's last-said value, so a real one costs a few lines more.
