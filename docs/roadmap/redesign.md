# The redesign of Core and the crates around it

Core's types, owners and layers made sound before the phases that build on them, and the crates around Core with it. It comes before the rest of [events and objects](events-objects.md) (Dickson, 2027-01-01).

## The cause

- The focus is the only owner of what Core knows of a control. Review, say-all, terminals and browse mode each need a control, its text, or what was last said of it without the focus.
- Many types allow states that cannot be right, and code elsewhere checks for each.
- Most of Core's modules use each other in loops, so that no part can be understood or searched alone.
- A focus whose ancestors are not read in time is dropped with nothing said, and the same focus told again is then refused.

## Decided

Each by Dickson on 2027-01-01.

- A healthy codebase matters more than a count of tokens or a date. No date binds the redesign.
- Core may be rewritten whole, and crates renamed, merged and split. It is replaced part by part where it stands, with no second Core beside it. A part whose design changes is written new, and replaces the old in one change.
- States that cannot be right are made impossible to write: the main test of each step.
- The queue and its jobs are a folder in Core, not a crate. A crate for controls is decided once its types settle, when the table of controls is built with the navigator. Core's machinery is in six folders, with no compiler check of their order ([ADR 0007](../../books/dev/src/reference/adr/0007-the-rewrite.md), "How the source is organized"). Facts about a control leave the focus.
- Events and objects, focus and announcements, text, and review wait until the table of controls is built. The GUI, synthesizers and rule files may go on beside it.
- A focus whose ancestors are not read in time is committed, and said without them.
- Every fault found on the way is mended in the redesign, in the step that changes the code it is in, and none before it.
- The synthesizers' interface is not changed, since the synthesizers become extensions.
- The tests are part of it: fewer, or easier to write, with no weaker coverage.

## Waiting for Dickson

- The layers of the crates around Core, and what goes in each crate, after a detailed walkthrough. Nothing that depends on them is built before.
- Each change to the messages between processes, one message at a time.
- Whether a UI Automation text that cannot be read counts as empty wherever a rule asks of it, as [the rules' design](../design/extension-rules.md) says, and whether `any-of` goes on past a part that cannot be judged. Two shipped rules, of Calculator and of the touch keyboard, can fail to silence a change today.

## The work

The steps in outline. The walkthrough may change them, and each is split into items once it is approved.

- [ ] Guards: what the replay compares has pinned names; the replay checks for facts carried over a wait; tests compare values rather than the debug text of internal types.
- [x] Core's machinery in six folders that say what they hold, each file moved whole.
- [ ] `jobs`: its files split by what they do, such as `queue.rs`.
- [ ] `requests` and `processes`: the requests to the readers, and the links to them, split the same way.
- [ ] Two cures of the settings and the rules.
- [ ] Exact types for a job's wait, a request and a reader's life.
- [ ] One proposal of a focus with one named ending, which mends the dropped focus.
- [ ] Exact types for where a control came from, for who told an event, and for a fact that is lacking, failed or not asked; a follow belongs to who asked for it.
- [ ] The table of controls, with a navigator as its second user.
- [ ] Announcements, commands and settings, with typed messages for the settings dialog.
- [ ] The readers, the protocol, the rules, the shells and the crates below them.
- [ ] One window for every change of the recordings' format, after which each scenario is recorded again.

### Faults to mend on the way

Found by reading the code, and not reproduced (Claude, 2027-01-01).

- [ ] A focus whose ancestors are not read in time is dropped with nothing said.
- [ ] An MSAA edit field whose parent is missing or cannot be read loses its name: `in_named_combo_box` (`crates/deterministic/verbatim-reader-rules/src/facts/name.rs`) gives up, where NVDA's `accParent` takes it as no parent and reads the field's own name.
- [ ] A rule's `any-of` stops at a part that cannot be judged (`some`, `crates/deterministic/verbatim-rule-matcher/src/truth.rs`), so a later part that holds is not asked.

## Exit

Each step's states that could not be right are impossible to write, every scenario replays, and nothing is heard that was not decided. Real changes of the next phase are then measured against the same kinds of change before it.
