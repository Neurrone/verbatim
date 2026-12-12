# Subagent briefs and reports

Every brief the parent writes to a research, implementation, or review
subagent has the parts below, each as a heading. The subagent starts with
nothing but the brief, so the brief carries everything it needs.

## The task and its end condition

What the task delivers, stated so that a reader can tell when it is done.
An end condition says what the code must do, never a sentence for the
subagent to copy into a document, and the brief never tells a subagent to keep
text that the task may need to change, because trial builders copied a
too-broad end condition into a guide and kept a stale ruling the brief
protected. Each end condition is one the code at the start can meet, checked
by its writer, and the brief names the neighbouring behaviour the change must
keep or report, because builders treated a list naming one key effect as the
whole task and dropped another.

## Done so far and what remains

What earlier steps or subagents finished, with commit hashes, and what this
subagent is to do. The subagent does the work itself and starts no agents of
its own, because part 2 of the typed protocol's builder handed its slices to
helpers one at a time and sat idle for 226 of its 258 minutes.

How it works, stated in every implementation brief: read a file whole once
rather than in windows; make one file's changes in one edit; change a type
across many files by changing it and working through the compiler's errors in
one pass; find a definition with the language-server tool or the code map
(`cargo xtask map`, once it exists) rather than repeated searches; keep search
output short; run the full check once, after the fast check passes. Each
slice of part 2 took 300 to 440 turns of small reads and edits, each turn
re-reading about 210,000 tokens of context.

## What to read

The exact documents and the named sections in them: a parity entry by its
name, a heading in a `docs/nvda/` file, a numbered section of a design
document. Not "read the roadmap", because an open-ended reading list fills
the subagent's context with what it does not need. Read parity entries and
NVDA or design sections with
`python -I tools/entry.py <file> "<name>"`.

The brief also says: make independent read-only calls (greps, reads, listings) together in one turn, never one after another, because every turn re-reads the whole context, and a session's read-only turns one after another re-read 462 M tokens (Dickson, 2026-12-07).

## Steps 1 to 4

`CLAUDE.md`, "How work is done", for this task, each answered in a line or
two, "does not apply" with its reason included:

1. The rulings, ADRs and parity entries that apply, by name.
   Where the work replaces old code, the old entry points to follow (gesture, command or event), so the subagent lists the old behaviour across every crate it touches and the old tests that cover it; a review brief asks the reviewer to follow them independently.
2. If it copies what NVDA does: the NVDA functions under `nvda/` that
   produce it, which it is ported from, in both layers: the functions that
   decide the output, and the NVDAObject class methods that compute each
   value it reads ([the tracing page](../../../../docs/porting/research.md)).
   A review brief names the same two layers.
3. If that step calls for a design: the reviewed design.
4. The kinds of test it gets, from the verification strategy.

A message that gives an agent new work answers them again, because steps
were missed when they were left to memory.

## Standing rulings

The brief carries, quoted, every standing ruling of Dickson's that its work
can reach, not only the rulings its own item names (Dickson, 2026-12-10). At
least:

- The terminal reading rules are closed to changes (Dickson, 2026-10-26): a
  terminal failure becomes a recorded limit, or a question for Dickson with
  its evidence, never an edit to the rules.
- No existing feature is removed without Dickson's yes; a study or a design
  that would drop one asks.

## How work is done

Point to the "How work is done" section of `CLAUDE.md`.

## Build and test policy

The "How work is done" section of `CLAUDE.md` covers building, test runs and
pushing. The brief adds only what is specific to this task: the target
directory this subagent builds into, which end-to-end scenarios are the
related ones, what it may or may not run live, and that it does not push
unless the brief says so.

It names the repository's checks that the change could break, which the
subagent runs before it commits, beside its crates' tests and Clippy,
because a change that passed its own tests failed a repository check in every
run of a trial:

- `cargo xtask ownership` when the change adds or removes a field or static
  of shared state (an atomic, a cell, a lock), and `cargo xtask ownership
  --update-baseline` to record it, with a `# reason` line for a new handle.
- `cargo xtask docs` when the change edits a document.

## Commit rule

Leave a change that needed a design uncommitted, for its review (`CLAUDE.md`,
"How work is done"). Commit any other on main without signing
(`git commit --no-gpg-sign`), because signing needs a YubiKey touch. End the
message with the two attribution lines given here in the brief.

## Cleanup

The "How work is done" section of `CLAUDE.md` covers cleanup. The brief adds
only what is specific to this task, such as a worktree or a process this
subagent is to leave in place.

## Report structure

Report only these, in this order:

1. Outcome: what works and what does not.
2. Commits made, with hashes.
3. Every failure, with its root cause or, if the cause is unknown, the
   evidence so far.
4. Open decisions for Dickson, each with a recommendation.
5. Evidence: which tests and scenarios ran, with their results.
6. Anything else the parent needs.

Cut nothing material to fit a length. Leave out narration of the steps
taken, because the parent does not need it. The order is fixed because the
parent reads the outcome first to decide whether to act at all.
