# UI Automation performance

Core says in a batch what it needs, and the outpost chooses how to read it. This phase makes that choice for every step by measurement, inside the outpost, with no change to what Core asks or to what is said (Dickson, 2026-12-30). Until then feature work reads by classic calls.

The usual text steps, such as reading a line, run as [remote programs](../../crates/deterministic/verbatim-reader-rules/src/programs/mod.rs) already. The steps that walk between controls are made of calls.

## The work

- [ ] A list of every step of the batch (`steps!` in `crates/deterministic/verbatim-protocol/src/peer/batch.rs`): how it reads UI Automation today, and which features and rules ask for it.
- [ ] The slow ones timed in programs people use, idle and busy: File Explorer, Windows Terminal, Settings and Windows Forms. Chrome, Edge and Visual Studio Code are read through IAccessible2 by then. [When a program is worth it](../../experiments/when-a-program-is-worth-it/readme.md) has the first figures.
- [ ] For each step the quickest way that gives the same answer: calls, UI Automation's own find, a cache of a whole branch, or a remote program. Known to belong here:
  - long rows of children, which the rules' `child`, `child-count` and `active-child` ask for: today one call that lists them all, however few the rule needs, then one for each child looked at;
  - the text of a dialog;
  - a control's ancestors, where a program gained most in busy applications and lost in some idle ones.
- [ ] One answer, for all walks, to a remote program that [ends early at another thread's child window](../../experiments/a-program-ends-its-walk-at-another-threads-child-window/readme.md) without an error. [The extension system](../design/extensions.md), "Rows of siblings by a remote program", has two rules for it.
- [ ] Each step that gets a second way has its case in the contract suite (`crates/verbatim-api-matrix/src/contract/`), which holds the two to the same answer.

## Elsewhere

Two features stay with their phases. Word's sentences need a remote operation to work at all ([Word and Outlook](office-word-outlook.md)). Finding the focused element inside a larger window may be built as one, or by UI Automation's own find, as a measurement there decides ([focus and announcements](focus.md)).
