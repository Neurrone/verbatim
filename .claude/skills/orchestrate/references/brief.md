# Subagent briefs

A subagent starts with its own agent file, `CLAUDE.md`, and nothing of this conversation or the memory. The brief repeats nothing from `CLAUDE.md`, `.claude/agents/` or [the page every subagent reads](subagent.md), and carries everything else, under the headings below.

Write the brief to a file in the session's scratchpad and start the agent with its path, so that the agent can read it again after a compaction.

## The task and its end condition

What the task delivers, as things the code must do, each one the code at the start can meet, checked by the brief's writer. Name the neighbouring behaviour the change must keep or report: builders took a list naming one key effect as the whole task and dropped another. Never ask for a sentence to copy into a document, or protect text the task may need to change.

A design's brief opens with the skill's first question under "Design".

## Done so far and what remains

What earlier steps finished, with commit hashes, what this subagent does, and its worktree. A review's brief carries the builder's evidence: the tests, timings and comparisons made, with results, because one comparison of recordings was made four times.

## What to read

- The exact ranges: a parity entry by name, a heading, a function with its file and lines, read as parallel calls in the first turn. Never "read the roadmap", a whole document or a whole design; the brief holds the page or two of the design its step builds.
- The writer does the search for what matters, since an agent told to read little cannot know what it was not told. Name the callers, the tests that pin the behaviour, the rules and sequences the change could break, and the function beside the change that answers the question the change raises, with its tests: that was the commonest gap.
- Size: the brief and all it names to read first come to at most 28,000 tokens, about 110,000 characters (`wc -c` over the ranges), because the system prompt and `CLAUDE.md` take 22,000 and an agent starts its work under 50,000 (Dickson, 2026-12-24). A step that needs more is split: a session's median builder made its first edit at 150,000, carried by every later request.
- About three items, which change the same few functions; others go to another agent. A step reaches at most about four crates or 40 files.

## Steps 1 to 4

`CLAUDE.md`'s steps for this task, each answered in a line or two, or "does not apply" with its reason. A message that gives an agent new work answers them again.

1. The rulings, ADRs and parity entries that apply, by name. Where the work replaces old code, the old entry points to follow (gesture, command or event), so the subagent lists the old behaviour and its tests across every crate; a reviewer is asked to follow them independently.
2. For NVDA behaviour, the functions under `nvda/` it is ported from, in both layers: those that decide the output, and the NVDAObject class methods that compute each value it reads ([the tracing page](../../../../docs/porting/research.md)). A review's brief names the same two.
3. The reviewed design, where the step calls for one. A step that starts a thread or holds a resource quotes the design's Threads and Lifetimes rows for it, and asks for a test of how each such thread ends when its process exits, and for any departure from those rows to be reported as a gap: a dump thread was killed mid-write at Core's quit and nobody said so. A step adding work at every turn or wake asks for a test that its failure path does not run again at the next turn: a failed checkpoint was retried at every turn, each error sound waking the next.
4. The kinds of test it gets.

## Standing rulings

Every ruling of Dickson's the work can reach, quoted. At least:

- The terminal reading rules are closed to changes: a terminal failure becomes a recorded limit, or a question for Dickson with its evidence, never an edit to the rules.
- No existing feature is removed without Dickson's yes; a study or a design that would drop one asks.
- An expectation, assertion or filter is never loosened to make a test pass: an unexplained miss or departure is reported with its evidence, because a replay test once filtered two departures that a one-line fix removed.

## Build and test policy

What `builder.md`'s list leaves open:

- The tests in other crates that the change can reach, such as the guardian's, which `cargo xtask check` leaves out.
- Which end-to-end scenarios it runs, if any, with the desktop time they take, and whether it holds the desktop, under [the landing guide](main-session.md)'s "The desktop".
- For a change that starts to use an event, a read or an act: its cell of the real-API matrix is supported, with its tests, at the same landing ([the testing standard](../../../../books/dev/src/reference/testing.md#three-kinds-of-test)), because an audit found 27 cells in use and still planned.
- For a live check of what a reader says: the command, from `CLAUDE.md`'s "How work is done", and the minutes expected, never a leftover script.

## Commits and cleanup

The two attribution lines; a new folder in the scratchpad for temporary files; and anything to leave in place, such as a worktree or a process.
